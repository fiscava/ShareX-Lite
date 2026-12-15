//! Values legacy ShareX saved encrypted in `UploadersConfig.json` (`JsonEncrypt`, `DPAPIEncryptedStringValueProvider`).
//!
//! ShareX on Windows saves every `[JsonEncrypt]` field of `UploadersConfig` (FTP passwords, API keys, OAuth tokens and
//! others) as `$DPAPIEncrypted$` followed by the base64 of `ProtectedData.Protect(UTF-8 value, no entropy,
//! CurrentUser)`. Loading such a file:
//!
//! - On Windows the value is decrypted with the same call, as ShareX does.
//! - When it cannot be decrypted (another user or computer, or not Windows), it is emptied in memory, as ShareX sets
//!   it to null, so an encrypted blob is never sent as a credential. An upload to a destination whose credential this
//!   is fails with a message that asks for it again ([`refusal`]).
//!
//! Saving puts the original encrypted value back for every value the user did not change ([`LegacySecrets`]), so the
//! file stays readable by ShareX on Windows and a password is not written in plain text where it was encrypted.
//! Neither the values nor the encrypted blobs are logged.
//!
//! On Windows the values C# marks `[JsonEncrypt]` are encrypted again when they are saved ([`protect`]), so a
//! password or a token that the user entered in the destination settings is never written in plain text. Elsewhere
//! there is no DPAPI, so the values stay as they are and the file's permissions keep them private.

use crate::UploadersConfig;
use base64::Engine as _;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The tag `DPAPIEncryptedStringValueProvider` puts before the base64 of the encrypted value.
pub const PREFIX: &str = "$DPAPIEncrypted$";

/// The members of `UploadersConfig.json` that C# saves encrypted (`[JsonEncrypt]`), as the paths to them in the
/// file. `*` is every item of a list of accounts.
///
/// The list is the C# attributes, not a guess from the names: `legacy/ShareX.UploadersLib/UploadersConfig.cs` (the
/// members of `UploadersConfig` itself), `FileUploaders/AmazonS3Settings.cs` (`SecretAccessKey`),
/// `FileUploaders/FTPAccount.cs` (`Password`, `Passphrase`), `FileUploaders/ImgFish.cs` (`APIKey`),
/// `FileUploaders/Lambda.cs` (`UserAPIKey`), `FileUploaders/LobFile.cs` (`UserAPIKey`),
/// `FileUploaders/LocalhostAccount.cs` (`Password`), `FileUploaders/PlikSettings.cs` (`APIKey`, `Password`),
/// `FileUploaders/Pushbullet.cs` (`UserAPIKey`), `ImageUploaders/CheveretoUploader.cs` (`APIKey`),
/// `ImageUploaders/ImageShackUploader.cs` (`Password`), `OAuth/OAuth2Token.cs` (`access_token`, `refresh_token`),
/// `OAuth/OAuthInfo.cs` (`AuthSecret`, `AuthVerifier`, `UserSecret`), `TextUploaders/Pastebin.cs` (`Password`,
/// `UserKey`), `TextUploaders/PrivateBin.cs` (`Password`, `PastePassword`) and
/// `URLShorteners/KuttURLShortener.cs` (`APIKey`, `Password`).
pub(crate) const ENCRYPTED_MEMBERS: &[&[&str]] = &[
    &["AmazonS3Settings", "SecretAccessKey"],
    &["ImgFishSettings", "APIKey"],
];

/// The tag of a value kept in the system's secret store (Keychain on macOS, the Secret Service on Linux), followed by
/// the id of its entry there (#1282). C# has no DPAPI off Windows and writes these values in plain text; ShareX keeps
/// them out of `UploadersConfig.json`, which `Documents/ShareX` puts in cloud sync and backups.
pub const STORE_PREFIX: &str = "$ShareXSecretStore$";

/// The secret store's service and the account an entry is kept under.
const STORE_SERVICE: &str = crate::secrets::DEFAULT_SERVICE_NAME;

/// The account a value of the settings file is kept under in the secret store.
pub fn store_account(id: &str) -> String {
    format!("UploadersConfig:{id}")
}

/// Whether saving puts the values in the secret store: off until a run asks for it ([`set_up_secret_store`]), so a
/// test that saves the settings never writes to the user's Keychain.
static STORE_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set in the sandbox, which leaves the store off on purpose.
static STORE_LEFT_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a run with these paths keeps its secrets in the system's secret store: every run but the sandbox.
pub fn uses_secret_store(paths: &sharex_core::paths::AppPaths) -> bool {
    !paths.sandbox
}

/// Called by whatever loads the settings and may save them (the app and the `sharex` verbs), before it does. Off
/// Windows, keeps the `[JsonEncrypt]` values in the system's secret store when they are saved. The store is first
/// asked at the first save, not at start: where it does not answer (a Linux session without a Secret Service), the
/// values stay in the file, readable by its owner only, as before. Windows encrypts them with DPAPI instead.
pub fn set_up_secret_store(paths: &sharex_core::paths::AppPaths) {
    if uses_secret_store(paths) {
        STORE_REQUESTED.store(!crate::sys::HAS_DPAPI, std::sync::atomic::Ordering::Relaxed);
    } else {
        STORE_LEFT_OFF.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether the secret store was asked for and answers (asked once).
fn store_available() -> bool {
    // The tests set a store of their own: it answers, and the probe of the operating system's store is not made.
    if crate::sys::has_test_secret_store() {
        return STORE_REQUESTED.load(std::sync::atomic::Ordering::Relaxed);
    }
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    STORE_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
        && *AVAILABLE.get_or_init(|| crate::sys::os_secret_get(STORE_SERVICE, &store_account("probe")).is_ok())
}

/// Whether saving may encrypt the `[JsonEncrypt]` values: DPAPI on Windows, the secret store where it was asked for.
pub(crate) fn protects() -> bool {
    crate::sys::HAS_DPAPI || STORE_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The id of a [`STORE_PREFIX`] value, when it is one this writes (32 lower-case hex digits).
fn store_id(value: &str) -> Option<&str> {
    value.strip_prefix(STORE_PREFIX).filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// Puts `text` in the secret store under a new id and returns the value the file holds instead.
fn store_protect_value(text: &str) -> Option<String> {
    let mut id = [0u8; 16];
    crate::sys::os_random(&mut id).ok()?;
    let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
    crate::sys::os_secret_set(STORE_SERVICE, &store_account(&id), text).ok()?;
    Some(format!("{STORE_PREFIX}{id}"))
}

/// Removes the secret store entries of the values `before` held that `after` no longer holds (a value the user
/// changed is stored under a new id). A failure only leaves an entry behind.
pub(crate) fn forget_replaced(before: &LegacySecrets, after: &LegacySecrets) {
    for id in replaced_store_ids(before, after) {
        let _ = crate::sys::os_secret_delete(STORE_SERVICE, &store_account(&id));
    }
}

/// The secret store ids `before` held, or had retired, that `after` does not hold.
fn replaced_store_ids(before: &LegacySecrets, after: &LegacySecrets) -> Vec<String> {
    let kept: BTreeSet<&str> = after.entries.iter().filter_map(|e| store_id(&e.blob)).collect();
    let held = before.entries.iter().filter_map(|e| store_id(&e.blob));
    let gone: BTreeSet<&str> = held.chain(before.retired.iter().map(String::as_str)).filter(|id| !kept.contains(id)).collect();
    gone.into_iter().map(str::to_string).collect()
}

/// Whether a settings value is one legacy ShareX saved encrypted, or one ShareX keeps in the secret store.
pub fn is_protected(value: &str) -> bool {
    value.starts_with(PREFIX) || value.starts_with(STORE_PREFIX)
}

/// The encrypted bytes of a protected value: the base64 after [`PREFIX`] (`Convert.FromBase64String`, which skips
/// white space). `None` when the value is not protected, the base64 is invalid or there is nothing after the tag.
pub fn payload(value: &str) -> Option<Vec<u8>> {
    let encoded: String = value.strip_prefix(PREFIX)?.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
    (!bytes.is_empty()).then_some(bytes)
}

/// The text of a protected value (`DPAPI.Decrypt`), on Windows for the user that saved it. `None` when it cannot be
/// read here: not Windows, another user or computer, or a damaged value.
pub fn unprotect(value: &str) -> Option<String> {
    if value.starts_with(STORE_PREFIX) {
        return crate::sys::os_secret_get(STORE_SERVICE, &store_account(store_id(value)?)).ok().flatten();
    }
    let blob = payload(value)?;
    String::from_utf8(crate::sys::dpapi_unprotect(&blob)?).ok()
}

/// The value as C# writes it: the tag and the base64 of the encrypted bytes
/// (`DPAPIEncryptedStringValueProvider.GetValue`). `None` when the value cannot be encrypted.
pub(crate) fn protect_value(text: &str) -> Option<String> {
    let blob = crate::sys::dpapi_protect(text.as_bytes())?;
    Some(format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(blob)))
}

/// Encrypts the values of the members C# saves encrypted ([`ENCRYPTED_MEMBERS`]), as
/// `DPAPIEncryptedStringValueProvider` does: the value becomes the tag and the base64 of the encrypted bytes.
///
/// A value that cannot be encrypted is never written in plain text: the encrypted value from the file is kept when
/// there is one, else the value is written empty. `old_blob` gives the encrypted value of the file for a path.
/// Returns the paths of the values that could not be encrypted.
fn protect_tree(
    value: &mut Value,
    restored: &BTreeSet<String>,
    protect: &dyn Fn(&str) -> Option<String>,
    old_blob: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut failed = Vec::new();
    for path in ENCRYPTED_MEMBERS {
        let mut pointer = String::new();
        protect_path(value, path, &mut pointer, restored, protect, old_blob, &mut failed);
    }
    failed
}

/// Encrypts the value at `path` in `value`, which is at `pointer` in the file.
fn protect_path(
    value: &mut Value,
    path: &[&str],
    pointer: &mut String,
    restored: &BTreeSet<String>,
    protect: &dyn Fn(&str) -> Option<String>,
    old_blob: &dyn Fn(&str) -> Option<String>,
    failed: &mut Vec<String>,
) {
    let Some((head, rest)) = path.split_first() else { return };
    match value {
        Value::Object(map) => {
            let Some(slot) = map.get_mut(*head) else { return };
            let len = pointer.len();
            pointer.push('/');
            pointer.push_str(head);
            if rest.is_empty() {
                protect_at(slot, pointer, restored, protect, old_blob, failed);
            } else {
                protect_path(slot, rest, pointer, restored, protect, old_blob, failed);
            }
            pointer.truncate(len);
        }
        // `*` is every item of a list of accounts.
        Value::Array(items) if *head == "*" => {
            for (i, item) in items.iter_mut().enumerate() {
                let len = pointer.len();
                pointer.push('/');
                pointer.push_str(&i.to_string());
                if rest.is_empty() {
                    protect_at(item, pointer, restored, protect, old_blob, failed);
                } else {
                    protect_path(item, rest, pointer, restored, protect, old_blob, failed);
                }
                pointer.truncate(len);
            }
        }
        _ => {}
    }
}

/// Encrypts the value at `pointer`, unless it is empty or was restored unchanged from [`LegacySecrets`].
fn protect_at(
    slot: &mut Value,
    pointer: &str,
    restored: &BTreeSet<String>,
    protect: &dyn Fn(&str) -> Option<String>,
    old_blob: &dyn Fn(&str) -> Option<String>,
    failed: &mut Vec<String>,
) {
    let Some(text) = slot.as_str() else { return };
    // C# writes an empty value as it is; only blobs restored by `LegacySecrets::restore` stay as they are so a
    // user-entered or server-returned `$DPAPIEncrypted$` string still gets DPAPI-encrypted on Windows.
    if text.is_empty() || restored.contains(pointer) {
        return;
    }
    match protect(text) {
        Some(encrypted) => *slot = Value::String(encrypted),
        None => {
            failed.push(pointer.to_string());
            // The value is never written in plain text: the encrypted value of the file is kept, or the value is
            // written empty when there is none.
            *slot = Value::String(old_blob(pointer).unwrap_or_default());
        }
    }
}

/// A protected value found in a settings file.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// The JSON pointer of the value.
    pub pointer: String,
    /// The value as it is in the file, tag included.
    pub blob: String,
    /// Whether it was decrypted (else it was emptied).
    pub readable: bool,
}

/// Replaces every protected string at an [`ENCRYPTED_MEMBERS`] path in `value` with its text from `unprotect`, or
/// with an empty string when that gives none, and lists them. Strings outside [`ENCRYPTED_MEMBERS`] are never touched.
pub(crate) fn unprotect_tree(value: &mut Value, unprotect: &dyn Fn(&str) -> Option<String>) -> Vec<Found> {
    let mut found = Vec::new();
    for path in ENCRYPTED_MEMBERS {
        let mut pointer = String::new();
        unprotect_path(value, path, &mut pointer, unprotect, &mut found);
    }
    found
}

fn unprotect_path(
    value: &mut Value,
    path: &[&str],
    pointer: &mut String,
    unprotect: &dyn Fn(&str) -> Option<String>,
    found: &mut Vec<Found>,
) {
    let Some((head, rest)) = path.split_first() else { return };
    match value {
        Value::Object(map) => {
            let Some(slot) = map.get_mut(*head) else { return };
            let len = pointer.len();
            pointer.push('/');
            pointer.push_str(head);
            if rest.is_empty() {
                unprotect_at(slot, pointer, unprotect, found);
            } else {
                unprotect_path(slot, rest, pointer, unprotect, found);
            }
            pointer.truncate(len);
        }
        Value::Array(items) if *head == "*" => {
            for (i, item) in items.iter_mut().enumerate() {
                let len = pointer.len();
                pointer.push('/');
                pointer.push_str(&i.to_string());
                if rest.is_empty() {
                    unprotect_at(item, pointer, unprotect, found);
                } else {
                    unprotect_path(item, rest, pointer, unprotect, found);
                }
                pointer.truncate(len);
            }
        }
        _ => {}
    }
}

fn unprotect_at(slot: &mut Value, pointer: &str, unprotect: &dyn Fn(&str) -> Option<String>, found: &mut Vec<Found>) {
    let Value::String(s) = slot else { return };
    if !is_protected(s) {
        return;
    }
    let text = unprotect(s);
    let readable = text.is_some();
    let blob = std::mem::replace(s, text.unwrap_or_default());
    found.push(Found { pointer: pointer.to_string(), blob, readable });
}

/// Collects JSON pointers of every string starting with [`PREFIX`] in `value` without mutating it.
fn collect_protected_pointers(value: &Value, pointer: &mut String, out: &mut Vec<String>) {
    match value {
        Value::String(s) if is_protected(s) => out.push(pointer.clone()),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                let len = pointer.len();
                pointer.push('/');
                pointer.push_str(&i.to_string());
                collect_protected_pointers(item, pointer, out);
                pointer.truncate(len);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                let len = pointer.len();
                pointer.push('/');
                pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
                collect_protected_pointers(item, pointer, out);
                pointer.truncate(len);
            }
        }
        _ => {}
    }
}

/// The settings as `UploadersConfig.json` holds them.
pub(crate) fn legacy_value(config: &UploadersConfig) -> serde_json::Result<Value> {
    serde_json::to_value(config)
}

/// The encrypted values of the loaded `UploadersConfig.json`, kept so that saving writes them back unchanged. Holds
/// the encrypted blobs and digests of the values, never the values; its `Debug` shows neither.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LegacySecrets {
    entries: Vec<Entry>,
    /// Pointers where the user explicitly entered a [`PREFIX`]-prefixed secret on a DPAPI platform,
    /// stored as `(pointer, sha256(value))` so [`refusal`] does not block uploads before save/restart.
    entered: Vec<(String, [u8; 32])>,
    /// Secret store ids of entries that an edit, a sign-out or a removed account dropped, so that the next save can
    /// remove them from the store.
    retired: Vec<String>,
    /// The pointers of the values the user cleared (an edit, a sign-out, a removed account): they are not taken back
    /// from the file when another process wrote there in the meantime (#1817).
    cleared: Vec<String>,
    /// The prefixes of values the user cleared via [`Self::forget_prefix`], remembered even when `entries` was
    /// empty (e.g. plaintext / no secret store) (#1817).
    cleared_prefixes: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct Entry {
    pointer: String,
    blob: String,
    readable: bool,
    /// The digest of the value as loaded (the decrypted text, or empty).
    value: [u8; 32],
    /// For a value inside a list (an FTP account), the digest of what identifies its list item ([`item_digest`]), so
    /// that a blob is never put back into another account after the list changed.
    item: Option<[u8; 32]>,
}

impl std::fmt::Debug for LegacySecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LegacySecrets")
            .field("protected", &self.entries.len())
            .field("unreadable", &self.unreadable().collect::<Vec<_>>())
            .finish()
    }
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The pointer of the parent of `pointer` and its last token (unescaped).
fn split_pointer(pointer: &str) -> Option<(&str, String)> {
    let (parent, last) = pointer.rsplit_once('/')?;
    Some((parent, last.replace("~1", "/").replace("~0", "~")))
}

/// The fields that identify an account of a list of accounts: where it connects and as whom. Renaming the account
/// or changing its other settings keeps its encrypted password; a different server or user name does not get it.
fn identity_keys(list: &str) -> Option<&'static [&'static str]> {
    match list {
        "FTPAccountList" => Some(&["Protocol", "Host", "Port", "Username"]),
        "LocalhostAccountList" => Some(&["LocalhostRoot", "Port", "UserName"]),
        _ => None,
    }
}

/// The digest of what identifies the list item that holds `pointer`, when the value is inside a list: its
/// [`identity_keys`] for a list of accounts, otherwise the whole item without the value.
fn item_digest(normalized: &Value, pointer: &str) -> Option<[u8; 32]> {
    let tokens: Vec<&str> = pointer.split('/').skip(1).collect();
    // The deepest array on the path: the item is the element of it the value is in.
    let mut current = normalized;
    let mut item_end = None;
    for (i, token) in tokens.iter().enumerate() {
        let is_array = current.is_array();
        current = match current {
            Value::Array(items) => items.get(token.parse::<usize>().ok()?)?,
            Value::Object(map) => map.get(&token.replace("~1", "/").replace("~0", "~"))?,
            _ => return None,
        };
        if is_array {
            item_end = Some(i + 1);
        }
    }
    let end = item_end?;
    let item_pointer: String = tokens[..end].iter().map(|t| format!("/{t}")).collect();
    let mut item = normalized.pointer(&item_pointer)?.clone();
    if let Some(keys) = end.checked_sub(2).and_then(|i| tokens.get(i)).and_then(|list| identity_keys(list)) {
        let identity: Vec<&Value> = keys.iter().map(|k| item.get(*k).unwrap_or(&Value::Null)).collect();
        return Some(digest(&serde_json::to_vec(&identity).ok()?));
    }
    let rest = &tokens[end..];
    if rest.is_empty() {
        // The value is the list item itself.
        return Some(digest(b""));
    }
    let inner = format!("/{}", rest.join("/"));
    let (parent, key) = split_pointer(&inner)?;
    let target = if parent.is_empty() { Some(&mut item) } else { item.pointer_mut(parent) };
    match target {
        Some(Value::Object(map)) => {
            map.remove(&key);
        }
        Some(Value::Array(items)) => {
            if let Some(slot) = key.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                *slot = Value::Null;
            }
        }
        _ => return None,
    }
    Some(digest(&serde_json::to_vec(&item).ok()?))
}

impl LegacySecrets {
    /// Records the values `found` in the file, from the loaded settings serialized as they are saved
    /// (`normalized`). A value the settings did not keep is dropped: it cannot be written back.
    pub(crate) fn build(normalized: &Value, found: Vec<Found>) -> Self {
        let entries = found
            .into_iter()
            .filter_map(|f| {
                let value = normalized.pointer(&f.pointer)?.as_str()?;
                Some(Entry {
                    value: digest(value.as_bytes()),
                    item: item_digest(normalized, &f.pointer),
                    pointer: f.pointer,
                    blob: f.blob,
                    readable: f.readable,
                })
            })
            .collect();
        Self { entries, entered: Vec::new(), retired: Vec::new(), cleared: Vec::new(), cleared_prefixes: Vec::new() }
    }

    /// Whether the loaded file had no encrypted value.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether a value that was loaded, or dropped since, is kept in the secret store.
    fn holds_store_ids(&self) -> bool {
        !self.retired.is_empty() || self.entries.iter().any(|e| store_id(&e.blob).is_some())
    }

    /// How many encrypted values were loaded, and how many of them could not be read here.
    pub fn counts(&self) -> (usize, usize) {
        (self.entries.len(), self.entries.iter().filter(|e| !e.readable).count())
    }

    /// The JSON pointers of the encrypted values that could not be read here (emptied in memory).
    pub fn unreadable(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter(|e| !e.readable).map(|e| e.pointer.as_str())
    }

    /// Puts the encrypted value back into `normalized` (the settings about to be saved) wherever the value is still
    /// the one that was loaded, in the same list item, and returns the JSON pointers that were restored.
    /// A value the user changed is saved as it is now.
    pub(crate) fn restore(&self, normalized: &mut Value) -> BTreeSet<String> {
        self.restore_where(normalized, |_| true)
    }

    /// [`Self::restore`] for the entries `keep` accepts.
    fn restore_where(&self, normalized: &mut Value, keep: impl Fn(&Entry) -> bool) -> BTreeSet<String> {
        let mut restored = BTreeSet::new();
        for e in self.entries.iter().filter(|e| keep(e)) {
            let unchanged = normalized.pointer(&e.pointer).and_then(Value::as_str).is_some_and(|v| digest(v.as_bytes()) == e.value);
            if !unchanged || item_digest(normalized, &e.pointer) != e.item {
                continue;
            }
            if let Some(slot) = normalized.pointer_mut(&e.pointer) {
                *slot = Value::String(e.blob.clone());
                restored.insert(e.pointer.clone());
            }
        }
        restored
    }

    /// Keeps the entries whose pointer `keep` accepts.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.entries.retain(|e| keep(&e.pointer));
        self.entered.retain(|(p, _)| keep(p));
    }

    /// Drops any remembered encrypted value at `pointer` (for example `"/MegaPassword"`), so an explicit clear or edit
    /// does not restore the old encrypted blob or keep refusing uploads.
    pub fn forget_pointer(&mut self, pointer: &str) {
        self.retire_where(|e| e.pointer == pointer);
        self.entered.retain(|(p, _)| p != pointer);
        self.clear_pointer(pointer);
    }

    /// Drops every remembered encrypted value whose pointer equals `prefix` or starts with `prefix`
    /// (for example `"/FlickrOAuthInfo/"` or `"/Mega"`).
    pub fn forget_prefix(&mut self, prefix: &str) {
        let dropped: Vec<String> = self.entries.iter().filter(|e| e.pointer.starts_with(prefix)).map(|e| e.pointer.clone()).collect();
        self.retire_where(|e| e.pointer.starts_with(prefix));
        self.entered.retain(|(p, _)| !p.starts_with(prefix));
        for pointer in dropped {
            self.clear_pointer(&pointer);
        }
        if !prefix.is_empty() && !self.cleared_prefixes.iter().any(|p| p == prefix) {
            self.cleared_prefixes.push(prefix.to_string());
        }
    }

    /// Remembers that the value at `pointer` was cleared by the user, so that the merge with the file on disk does not
    /// take it back from there (#1817).
    fn clear_pointer(&mut self, pointer: &str) {
        if !self.cleared.iter().any(|p| p == pointer) {
            self.cleared.push(pointer.to_string());
        }
    }

    /// Whether the value at `pointer` was cleared by the user.
    fn is_cleared(&self, pointer: &str) -> bool {
        self.cleared.iter().any(|p| p == pointer)
            || self.cleared_prefixes.iter().any(|prefix| pointer.starts_with(prefix))
    }

    /// The entry of the value at `pointer`, when the file had one.
    fn entry(&self, pointer: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.pointer == pointer)
    }

    /// Whether the file holds the secret store entry `id`.
    fn holds_store_id(&self, id: &str) -> bool {
        self.entries.iter().any(|e| store_id(&e.blob) == Some(id))
    }

    /// Takes the value another process wrote at `pointer`: the blob of the file and the text it holds (#1817).
    fn adopt(&mut self, pointer: &str, blob: &str, text: &str, item: Option<[u8; 32]>) {
        let value = digest(text.as_bytes());
        match self.entries.iter_mut().find(|e| e.pointer == pointer) {
            Some(entry) => {
                entry.blob = blob.to_string();
                entry.value = value;
                entry.readable = true;
                entry.item = item;
            }
            None => self.entries.push(Entry {
                pointer: pointer.to_string(),
                blob: blob.to_string(),
                readable: true,
                value,
                item,
            }),
        }
    }

    /// Drops the entry at `pointer`, so that its value is stored again under a new id instead of pointing at an entry
    /// that is gone (#1817).
    fn drop_entry(&mut self, pointer: &str) {
        let retired = &mut self.retired;
        self.entries.retain(|e| {
            if e.pointer == pointer {
                retired.extend(store_id(&e.blob).map(str::to_string));
                return false;
            }
            true
        });
    }

    /// Drops the entries `gone` accepts and remembers their secret store ids for the next save.
    fn retire_where(&mut self, gone: impl Fn(&Entry) -> bool) {
        let retired = &mut self.retired;
        self.entries.retain(|e| {
            let drop = gone(e);
            if drop {
                retired.extend(store_id(&e.blob).map(str::to_string));
            }
            !drop
        });
    }

    /// Records that `value` at `pointer` was explicitly entered by the user (e.g. a literal password starting with
    /// [`PREFIX`] on Windows), so [`refusal`] allows it until it is DPAPI-encrypted on save.
    pub fn mark_entered(&mut self, pointer: &str, value: &str) {
        self.entered.retain(|(p, _)| p != pointer);
        if !value.is_empty() {
            self.entered.push((pointer.to_string(), digest(value.as_bytes())));
        }
    }

    /// Whether the current in-memory value at `pointer` is a known decrypted or user-entered secret rather than an
    /// unreadable or smuggled encrypted blob.
    fn is_readable_in_memory(&self, normalized: &Value, pointer: &str) -> bool {
        let Some(in_memory) = normalized.pointer(pointer).and_then(Value::as_str) else {
            return false;
        };
        let d = digest(in_memory.as_bytes());
        self.entered.iter().any(|(p, h)| p == pointer && *h == d)
            || self.entries.iter().any(|e| {
                e.pointer == pointer && e.readable && e.value == d && item_digest(normalized, pointer) == e.item
            })
    }

    /// Updates remembered pointers when item `index` is removed from the array at `list_key`
    /// (for example `"FTPAccountList"` or `"LocalhostAccountList"`): drops `/{list_key}/{index}/...` and shifts every
    /// `/{list_key}/{k}/...` with `k > index` down to `k - 1`.
    pub fn remove_list_item(&mut self, list_key: &str, index: usize) {
        let list_key = list_key.trim_start_matches('/');
        let head = format!("/{list_key}/");
        let retired = &mut self.retired;
        let mut dropped: Vec<String> = Vec::new();
        self.entries.retain_mut(|e| {
            let keep = shift_list_pointer(&mut e.pointer, &head, list_key, index);
            if !keep {
                retired.extend(store_id(&e.blob).map(str::to_string));
                dropped.push(e.pointer.clone());
            }
            keep
        });
        self.entered.retain_mut(|(p, _)| shift_list_pointer(p, &head, list_key, index));
        for pointer in dropped {
            self.clear_pointer(&pointer);
        }
    }

    /// Copies remembered secret provenance from `source_index` to `dest_index` under `list_key`
    /// when an account is duplicated.
    pub fn duplicate_list_item(&mut self, list_key: &str, source_index: usize, dest_index: usize) {
        if source_index == dest_index {
            return;
        }
        let list_key = list_key.trim_start_matches('/');
        let cloned_entries: Vec<Entry> = self
            .entries
            .iter()
            .filter_map(|e| {
                remap_list_index(&e.pointer, list_key, source_index, dest_index).map(|pointer| Entry {
                    pointer,
                    blob: e.blob.clone(),
                    readable: e.readable,
                    value: e.value,
                    item: e.item,
                })
            })
            .collect();
        self.entries
            .retain(|e| remap_list_index(&e.pointer, list_key, dest_index, dest_index).is_none());
        self.entries.extend(cloned_entries);

        let cloned_entered: Vec<(String, [u8; 32])> = self
            .entered
            .iter()
            .filter_map(|(p, d)| remap_list_index(p, list_key, source_index, dest_index).map(|np| (np, *d)))
            .collect();
        self.entered
            .retain(|(p, _)| remap_list_index(p, list_key, dest_index, dest_index).is_none());
        self.entered.extend(cloned_entered);
    }

    /// Rebuilds the remembered entries after `saved_value` is written for `normalized` (the in-memory settings).
    fn refreshed(&self, normalized: &Value, saved_value: &Value, restored: &BTreeSet<String>) -> Self {
        let mut scan = saved_value.clone();
        let found_in_saved = unprotect_tree(&mut scan, &|_| None);
        let found = found_in_saved
            .into_iter()
            .map(|mut f| {
                let in_memory = normalized.pointer(&f.pointer).and_then(Value::as_str).unwrap_or("");
                let protected_on_save = !restored.contains(&f.pointer) && f.blob != in_memory;
                f.readable = if !in_memory.is_empty() && (!is_protected(in_memory) || protected_on_save) {
                    true
                } else {
                    self.entries
                        .iter()
                        .find(|e| e.pointer == f.pointer && e.blob == f.blob)
                        .is_some_and(|e| e.readable)
                };
                f
            })
            .collect();
        Self::build(normalized, found)
    }

    /// The encrypted values of the file, as the path to them and the value, for the entries that still belong to
    /// the list item they were in: an account that was renamed keeps its encrypted value, an account that now points
    /// at another server does not get the value of the old one.
    fn blobs(&self, normalized: &Value) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter(|e| e.item == item_digest(normalized, &e.pointer))
            .map(|e| (e.pointer.clone(), e.blob.clone()))
            .collect()
    }
}

/// Drops pointers for item `index` under `/{list_key}/` and decrements indices above `index`.
fn shift_list_pointer(pointer: &mut String, head: &str, list_key: &str, index: usize) -> bool {
    let Some(rest) = pointer.strip_prefix(head) else {
        return true;
    };
    let (idx_str, tail) = match rest.split_once('/') {
        Some((idx, tail)) => (idx, Some(tail)),
        None => (rest, None),
    };
    let Ok(k) = idx_str.parse::<usize>() else {
        return true;
    };
    if k == index {
        return false;
    }
    if k > index {
        *pointer = match tail {
            Some(tail) => format!("/{list_key}/{}/{tail}", k - 1),
            None => format!("/{list_key}/{}", k - 1),
        };
    }
    true
}

fn remap_list_index(pointer: &str, list_key: &str, from: usize, to: usize) -> Option<String> {
    let prefix = format!("/{list_key}/{from}/");
    if let Some(tail) = pointer.strip_prefix(&prefix) {
        return Some(format!("/{list_key}/{to}/{tail}"));
    }
    (pointer == format!("/{list_key}/{from}")).then(|| format!("/{list_key}/{to}"))
}

/// Builds the saved `UploadersConfig` and refreshed `LegacySecrets` (`UploadersConfig::save` and settings export).
pub(crate) fn prepare_save(config: &UploadersConfig) -> serde_json::Result<(UploadersConfig, LegacySecrets)> {
    let normalized = legacy_value(config)?;
    let mut saved_value = normalized.clone();
    let restored = config.legacy_secrets.restore(&mut saved_value);
    protect(&mut saved_value, &config.legacy_secrets, &restored).map_err(serde::ser::Error::custom)?;
    let refreshed = config.legacy_secrets.refreshed(&normalized, &saved_value, &restored);
    let file = from_legacy_free_value(saved_value)?;
    Ok((file, refreshed))
}

/// `config` as it is saved: every encrypted value the user did not change is the blob from the file again
/// (`UploadersConfig.json` and the settings export).
pub(crate) fn as_saved(config: &UploadersConfig) -> serde_json::Result<UploadersConfig> {
    prepare_save(config).map(|(file, _)| file)
}

/// The settings file as it is on disk, with the protected values still the blobs they are stored as. `None` when the
/// file is not there or cannot be read.
pub(crate) fn read_disk_value(path: &std::path::Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(sharex_core::settings::strip_bom(&text)).ok()
}

/// What the merge with the file on disk changed.
#[derive(Default)]
pub(crate) struct DiskMerge {
    /// The secret store ids the file on disk held at the values this copy replaced: they are not in the file any more
    /// once it is written, so they go.
    pub(crate) replaced: Vec<String>,
}

/// Merges the values another process wrote into the settings in memory, so that a save never writes back a value that
/// is older than the file on disk (#1817).
///
/// The command line and the app both save `UploadersConfig.json`, and a save removes the secret store entries it
/// replaced. A copy that is older than the file would write the id of an entry that is gone, and the file would point
/// at a secret that is not there any more: the next load reads an empty value there and the upload is refused. So for
/// every protected value this copy did not change, the value on disk wins: the other process may have replaced it (a
/// refreshed OAuth token, a new password) and stored it under a new id.
pub(crate) fn merge_disk_values(config: &mut UploadersConfig, disk: &Value) -> DiskMerge {
    let mut merge = DiskMerge::default();
    // The protected values the file on disk holds.
    let mut scan = disk.clone();
    let found = unprotect_tree(&mut scan, &|_| None);
    let mut normalized = match legacy_value(config) {
        Ok(value) => value,
        Err(e) => {
            log::warn!("uploaders settings: the values could not be read for the merge: {e}");
            return merge;
        }
    };
    let mut secrets = config.legacy_secrets.clone();
    // Whether the merge changed anything: the settings in memory are then the ones that are written.
    let mut changed = false;
    for found in &found {
        let pointer = found.pointer.as_str();
        let blob = found.blob.as_str();
        // The user cleared this value: it stays cleared.
        if secrets.is_cleared(pointer) {
            continue;
        }
        let our_value = normalized.pointer(pointer).and_then(Value::as_str).unwrap_or_default();
        let our_entry = secrets.entry(pointer).cloned();
        if let Some(ours) = &our_entry {
            if ours.blob == blob {
                // The same value: there is nothing to merge.
                continue;
            }
            if digest(our_value.as_bytes()) != ours.value {
                // This copy changed the value: it wins, and the id on disk goes with it.
                if ours.item == item_digest(disk, pointer)
                    && let Some(id) = store_id(blob)
                {
                    merge.replaced.push(id.to_string());
                }
                continue;
            }
            // A value in a list of accounts belongs to the account it was in: another account at the same place is
            // not it.
            if ours.item.is_some() && ours.item != item_digest(disk, pointer) {
                continue;
            }
        } else if item_digest(&normalized, pointer).is_some() {
            // A value in a list of accounts, and this copy does not know the account it belongs to: it is not taken.
            continue;
        }
        match unprotect(blob) {
            Some(text) => {
                // The value is only taken when it fits in the settings: a value that cannot be placed there is not
                // adopted, or the secret store entry it names would be deleted as one that was replaced (#1817).
                if let Some(slot) = normalized.pointer_mut(pointer) {
                    *slot = Value::String(text.clone());
                    let item = item_digest(&normalized, pointer);
                    secrets.adopt(pointer, blob, &text, item);
                    changed = true;
                }
            }
            None => {
                // The value on disk cannot be read here: this copy's value is stored again under a new id, so that the
                // file does not point at an entry that is not there.
                if our_entry.is_some() {
                    secrets.drop_entry(pointer);
                    changed = true;
                }
            }
        }
    }
    // Protected values that another process explicitly cleared on disk (empty string): if this copy did not change
    // the value, drop it here too so a stale copy never resurrects a cleared secret (both DPAPI on Windows and the
    // OS secret store on Linux/macOS).
    for entry in secrets.entries.clone() {
        let pointer = entry.pointer.as_str();
        let our_value = normalized.pointer(pointer).and_then(Value::as_str).unwrap_or_default();
        if digest(our_value.as_bytes()) != entry.value {
            continue;
        }
        if entry.item.is_some() && entry.item != item_digest(disk, pointer) {
            continue;
        }
        if disk.pointer(pointer).and_then(Value::as_str) == Some("") {
            if let Some(slot) = normalized.pointer_mut(pointer) {
                *slot = Value::String(String::new());
            }
            secrets.drop_entry(pointer);
            secrets.clear_pointer(pointer);
            changed = true;
        }
    }

    // The values whose secret store entry is gone: the file must not point at a secret that is not there any more
    // (#1817). A value this copy changed is stored again under a new id anyway, so only the values it did not change
    // are looked at. Where the values are not in the secret store (DPAPI on Windows, or a store that is not there),
    // there is no entry that can be gone.
    if store_available() {
        for entry in secrets.entries.clone() {
            let pointer = entry.pointer.as_str();
            let Some(id) = store_id(&entry.blob) else {
                // The value is not in the secret store (DPAPI on Windows): the file keeps the encrypted value of the
                // file, which is not a reference to something that can be gone.
                continue;
            };
            let our_value = normalized.pointer(pointer).and_then(Value::as_str).unwrap_or_default();
            if digest(our_value.as_bytes()) != entry.value {
                // This copy changed the value: it wins and is stored under a new id.
                continue;
            }
            if crate::sys::os_secret_get(STORE_SERVICE, &store_account(id)).ok().flatten().is_some() {
                // The secret is still there: the file can point at it.
                continue;
            }
            if disk.pointer(pointer).and_then(Value::as_str) == Some(entry.blob.as_str()) {
                // The file on disk still wants this value: it is stored again under a new id, so that the file does not
                // point at a secret that is gone.
                secrets.drop_entry(pointer);
                changed = true;
                continue;
            }
            // Another process removed the value (a sign-out, an account removal): it is dropped here too.
            if let Some(slot) = normalized.pointer_mut(pointer) {
                *slot = Value::String(String::new());
            }
            secrets.drop_entry(pointer);
            secrets.clear_pointer(pointer);
            changed = true;
        }
    }

    if !changed {
        // Nothing was taken from the file: the settings in memory stay as they are.
        return merge;
    }
    // The settings in memory are the ones that are written: what another process wrote is in them now.
    let task_text_format = config.task_text_format.clone();
    match from_legacy_free_value(normalized) {
        Ok(merged) => {
            *config = merged;
            config.legacy_secrets = secrets;
            config.task_text_format = task_text_format;
        }
        Err(e) => log::warn!("uploaders settings: the values could not be merged: {e}"),
    }
    merge
}

/// Removes the secret store entries of `ids`, which the file does not hold any more. An entry the file still holds is
/// left alone: the file must never point at a secret that is gone (#1817).
pub(crate) fn forget_store_ids(ids: &[String], kept: &LegacySecrets) {
    for id in ids {
        if kept.holds_store_id(id) {
            continue;
        }
        let _ = crate::sys::os_secret_delete(STORE_SERVICE, &store_account(id));
    }
}

/// Takes the lock of the settings file, so that two processes do not write it at the same time (#1817). The lock is
/// not there when the file cannot be locked (a folder that cannot be written to): the settings are then written
/// without it, which the merge with the file on disk still protects.
pub(crate) fn lock_settings(path: &std::path::Path) -> Option<crate::sys::lock::FileLock> {
    match crate::sys::lock::FileLock::acquire(path) {
        Ok(lock) => Some(lock),
        Err(e) => {
            log::warn!("uploaders settings: {} could not be locked: {e}", path.display());
            None
        }
    }
}

/// Encrypts the values of the members C# saves encrypted, on Windows: the file must stay readable by C# ShareX,
/// which decrypts them with DPAPI, and a password or a token the user entered must never be written in plain text.
/// Elsewhere there is no DPAPI, so the values stay as they are and the file's permissions keep them private.
pub(crate) fn protect(value: &mut Value, legacy: &LegacySecrets, restored: &BTreeSet<String>) -> Result<(), String> {
    if crate::sys::HAS_DPAPI {
        return protect_with(value, legacy, restored, &protect_value);
    }
    if store_available() {
        return protect_with(value, legacy, restored, &store_protect_value);
    }
    let set_up = STORE_REQUESTED.load(std::sync::atomic::Ordering::Relaxed)
        || STORE_LEFT_OFF.load(std::sync::atomic::Ordering::Relaxed);
    // A run that skipped [`set_up_secret_store`] would save a changed value outside the store and delete its entry.
    if !set_up && legacy.holds_store_ids() {
        return Err("the secret store was not set up, so settings that use it are not saved".into());
    }
    Ok(())
}

/// [`protect`] with the encryption to use, so the path can be checked where there is no DPAPI.
fn protect_with(
    value: &mut Value,
    legacy: &LegacySecrets,
    restored: &BTreeSet<String>,
    protect: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let blobs = legacy.blobs(value);
    let failed = protect_tree(
        value,
        restored,
        protect,
        &|pointer| blobs.iter().find(|(p, _)| p == pointer).map(|(_, blob)| blob.clone()),
    );
    if failed.is_empty() {
        return Ok(());
    }
    for pointer in &failed {
        // The setting is named, never its value.
        log::warn!("uploaders settings: the value at {pointer} could not be encrypted and is not written in plain text");
    }
    Err(format!(
        "could not encrypt {} uploaders setting(s): {}",
        failed.len(),
        failed.join(", ")
    ))
}

/// `config` with the blob back in every unreadable value that is still empty, except OAuth tokens (an account whose
/// tokens cannot be read is signed out). For migrating to destination instances: the instance keeps the encrypted
/// value, so it refuses to upload until the value is entered again instead of sending an empty one.
pub(crate) fn with_unreadable_blobs(config: &UploadersConfig) -> serde_json::Result<UploadersConfig> {
    let mut value = legacy_value(config)?;
    config.legacy_secrets.restore_where(&mut value, |e| !e.readable);
    from_legacy_free_value(value)
}

fn from_legacy_free_value(value: Value) -> serde_json::Result<UploadersConfig> {
    serde_json::from_value(value)
}

/// The destination a pointer into `UploadersConfig` belongs to ([`destination_of_key`] of its top-level key).
pub(crate) fn destination_of_pointer(pointer: &str) -> Option<&'static str> {
    pointer.split('/').nth(1).and_then(destination_of_key)
}

/// The names of what could not be read, for the migration report.
pub(crate) fn unreadable_report(config: &UploadersConfig) -> Vec<String> {
    config
        .legacy_secrets
        .unreadable()
        .map(|p| {
            let field = split_pointer(p).map_or_else(String::new, |(_, last)| last);
            let what = destination_of_pointer(p).unwrap_or("Settings");
            format!("{what}: the saved {field} was stored encrypted by ShareX and cannot be read here. Enter it again in the destination settings.")
        })
        .collect()
}

/// The destination a top-level `UploadersConfig` key holding a `[JsonEncrypt]` value belongs to.
fn destination_of_key(key: &str) -> Option<&'static str> {
    match key {
        "AmazonS3Settings" => Some("AmazonS3"),
        "ImgFishSettings" => Some("ImgFish"),
        _ => None,
    }
}

/// Whether the value at `pointer` is one `destination` sends.
fn belongs_to(_config: &UploadersConfig, pointer: &str, destination: &str) -> bool {
    let Some(key) = pointer.split('/').nth(1) else { return false };
    destination_of_key(key).is_some_and(|d| d.eq_ignore_ascii_case(destination))
}

/// Whether `pointer` addresses one of the `[JsonEncrypt]` fields in [`ENCRYPTED_MEMBERS`].
pub fn is_encrypted_pointer(pointer: &str) -> bool {
    let tokens: Vec<&str> = pointer.split('/').skip(1).collect();
    ENCRYPTED_MEMBERS.iter().any(|path| {
        path.len() == tokens.len()
            && path.iter().zip(&tokens).all(|(pat, tok)| (*pat == "*" && tok.parse::<usize>().is_ok()) || *pat == *tok)
    })
}

/// Why an upload to `destination` with `config` must not start: a credential of it is still encrypted (a blob
/// that reached the settings some other way, such as an instance sealed by an earlier build) or was encrypted and
/// could not be read here and has not been entered again. The message names the setting, never its value.
pub fn refusal(config: &UploadersConfig, destination: &str) -> Option<String> {
    let mut pending: Vec<&str> = config.legacy_secrets.unreadable().filter(|p| belongs_to(config, p, destination)).collect();
    let value = legacy_value(config).ok()?;
    let mut blobs = Vec::new();
    for (key, item) in value.as_object()? {
        if destination_of_key(key).is_some_and(|d| d.eq_ignore_ascii_case(destination)) {
            let mut pointer = format!("/{key}");
            collect_protected_pointers(item, &mut pointer, &mut blobs);
        }
    }
    let blob = blobs
        .into_iter()
        .find(|p| belongs_to(config, p, destination) && !config.legacy_secrets.is_readable_in_memory(&value, p));
    pending.retain(|p| value.pointer(p).and_then(Value::as_str).is_some_and(str::is_empty));
    let pointer = blob.as_deref().or(pending.first().copied())?;
    let field = split_pointer(pointer).map_or_else(String::new, |(_, last)| last);
    Some(format!(
        "The saved {field} of this destination was stored encrypted by ShareX and cannot be read here. Enter it again in the destination settings."
    ))
}

/// [`refusal`] as a failed upload.
pub(crate) fn refuse(config: &UploadersConfig, destination: &str) -> Option<crate::UploadResult> {
    refusal(config, destination).map(|m| crate::UploadResult::error(format!("{m} Nothing was sent.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fake(value: &str) -> Option<String> {
        (payload(value)? == b"secret").then(|| "secret".to_string())
    }

    fn fake_protect(text: &str) -> Option<String> {
        Some(format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(text.as_bytes())))
    }

    fn saved_and_refreshed_with(
        config: &UploadersConfig,
        protect: &dyn Fn(&str) -> Option<String>,
    ) -> Result<(UploadersConfig, LegacySecrets), String> {
        let normalized = legacy_value(config).unwrap();
        let mut value = normalized.clone();
        let restored = config.legacy_secrets.restore(&mut value);
        protect_with(&mut value, &config.legacy_secrets, &restored, protect)?;
        let refreshed = config.legacy_secrets.refreshed(&normalized, &value, &restored);
        Ok((from_legacy_free_value(value).unwrap(), refreshed))
    }

    #[test]
    fn the_prefix_and_its_base64_are_read_like_dpapi_decrypt() {
        assert!(is_protected("$DPAPIEncrypted$AQAAANCMnd8BFdERjHoAwE"));
        assert!(!is_protected("password"));
        assert!(!is_protected(" $DPAPIEncrypted$AQAA"));
        assert_eq!(payload("$DPAPIEncrypted$c2VjcmV0"), Some(b"secret".to_vec()));
        assert_eq!(payload("$DPAPIEncrypted$c2Vj\r\ncmV0"), Some(b"secret".to_vec()));
        assert_eq!(payload("$DPAPIEncrypted$"), None);
        assert_eq!(payload("$DPAPIEncrypted$not base64!"), None);
        assert_eq!(payload("c2VjcmV0"), None);
        assert_eq!(unprotect("$DPAPIEncrypted$!!!"), None);
        if !cfg!(windows) {
            assert_eq!(unprotect("$DPAPIEncrypted$AQAAANCMnd8BFdERjHoAwE="), None);
        }
    }

    #[test]
    fn protected_s3_and_imgfish_values_are_decrypted_or_emptied_and_listed() {
        let mut v = json!({
            "AmazonS3Settings": {"Bucket": "b", "SecretAccessKey": "$DPAPIEncrypted$c2VjcmV0"},
            "ImgFishSettings": {"APIKey": "$DPAPIEncrypted$AAAA", "FileIDLength": 12},
            "MegaPassword": "$DPAPIEncrypted$AAAA"
        });
        let found = unprotect_tree(&mut v, &fake);
        assert_eq!(v["AmazonS3Settings"]["SecretAccessKey"], "secret");
        assert_eq!(v["ImgFishSettings"]["APIKey"], "");
        // Unknown/removed uploader keys stay untouched as encrypted blobs in `other`.
        assert_eq!(v["MegaPassword"], "$DPAPIEncrypted$AAAA");
        let mut pointers: Vec<(&str, bool)> = found.iter().map(|f| (f.pointer.as_str(), f.readable)).collect();
        pointers.sort();
        assert_eq!(
            pointers,
            [("/AmazonS3Settings/SecretAccessKey", true), ("/ImgFishSettings/APIKey", false)]
        );
    }

    #[test]
    fn saving_puts_back_only_values_that_did_not_change() {
        let file = json!({
            "AmazonS3Settings": {"Bucket": "b", "SecretAccessKey": "$DPAPIEncrypted$c2VjcmV0"},
            "ImgFishSettings": {"APIKey": "$DPAPIEncrypted$AAAA", "FileIDLength": 12}
        });
        let mut loaded = file.clone();
        let found = unprotect_tree(&mut loaded, &fake);
        let record = LegacySecrets::build(&loaded, found);
        assert_eq!(record.counts(), (2, 1));

        let mut same = loaded.clone();
        record.restore(&mut same);
        assert_eq!(same, file);

        let mut edited = loaded.clone();
        edited["ImgFishSettings"]["APIKey"] = json!("new-key");
        record.restore(&mut edited);
        assert_eq!(edited["ImgFishSettings"]["APIKey"], "new-key");
        assert_eq!(edited["AmazonS3Settings"]["SecretAccessKey"], file["AmazonS3Settings"]["SecretAccessKey"]);
    }

    #[test]
    fn its_debug_shows_no_blob() {
        let mut v = json!({"ImgFishSettings": {"APIKey": "$DPAPIEncrypted$AAAA"}});
        let found = unprotect_tree(&mut v, &fake);
        let text = format!("{:?}", LegacySecrets::build(&v, found));
        assert!(!text.contains("AAAA") && !text.contains(PREFIX), "{text}");
        assert!(text.contains("/ImgFishSettings/APIKey"), "{text}");
    }

    #[test]
    fn keys_map_to_s3_and_imgfish_only() {
        assert_eq!(destination_of_key("AmazonS3Settings"), Some("AmazonS3"));
        assert_eq!(destination_of_key("ImgFishSettings"), Some("ImgFish"));
        assert_eq!(destination_of_key("DropboxOAuth2Info"), None);
        assert_eq!(destination_of_key("CustomUploadersList"), None);
    }

    #[test]
    fn a_destination_with_an_unreadable_credential_refuses_to_upload() {
        let file = json!({
            "AmazonS3Settings": {"AccessKeyID": "AK", "SecretAccessKey": "$DPAPIEncrypted$AQAAANCMnd8BFdERjHoAwE=", "Bucket": "b"},
            "ImgFishSettings": {"APIKey": "plain", "FileIDLength": 12}
        });
        let mut raw = file.clone();
        let found = unprotect_tree(&mut raw, &|_| None);
        let mut config: UploadersConfig = serde_json::from_value(raw).unwrap();
        config.legacy_secrets = LegacySecrets::build(&legacy_value(&config).unwrap(), found);

        let message = refusal(&config, "AmazonS3").expect("AmazonS3 must refuse");
        assert!(message.contains("SecretAccessKey") && message.contains("again"), "{message}");
        assert!(!message.contains("AQAA"), "{message}");
        assert_eq!(refusal(&config, "ImgFish"), None);

        // Entering the secret again lifts the refusal.
        config.amazon_s3_settings.secret_access_key = Some("entered".into());
        assert_eq!(refusal(&config, "AmazonS3"), None);
    }

    #[test]
    fn a_blob_that_reached_the_settings_otherwise_is_never_sent() {
        let mut config = UploadersConfig::default();
        config.img_fish_settings.api_key = "$DPAPIEncrypted$AQAA".into();
        let message = refusal(&config, "ImgFish").expect("ImgFish must refuse");
        assert!(message.contains("APIKey"), "{message}");
        assert!(refuse(&config, "imgfish").is_some(), "destination names are matched without case");
        assert_eq!(refusal(&config, "AmazonS3"), None);
    }

    #[test]
    fn protect_encrypts_entered_s3_and_imgfish_secrets() {
        let mut config = UploadersConfig::default();
        config.amazon_s3_settings.secret_access_key = Some("s3-secret".into());
        config.img_fish_settings.api_key = "fish-secret".into();
        let (saved, refreshed) = saved_and_refreshed_with(&config, &fake_protect).unwrap();
        assert!(saved.amazon_s3_settings.secret_access_key.as_deref().unwrap().starts_with(PREFIX));
        assert!(saved.img_fish_settings.api_key.starts_with(PREFIX));
        assert_eq!(refreshed.counts(), (2, 0));
    }

    #[test]
    fn is_encrypted_pointer_matches_s3_and_imgfish() {
        assert!(is_encrypted_pointer("/AmazonS3Settings/SecretAccessKey"));
        assert!(is_encrypted_pointer("/ImgFishSettings/APIKey"));
        assert!(!is_encrypted_pointer("/AmazonS3Settings/Bucket"));
        assert!(!is_encrypted_pointer("/MegaPassword"));
    }
}

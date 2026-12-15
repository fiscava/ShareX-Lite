//! Secret isolation for destination instances (R008 §3.9): credentials are moved out of
//! `FileTypeRoutes.json` into a [`SecretStore`] and put back in memory only while an upload runs.

use crate::config::UploadersConfig;
use crate::instances::DestinationInstance;
use crate::secrets::{SecretError, SecretStore};
use serde_json::Value;
use std::collections::BTreeMap;

/// Setting names that hold a credential, matched at any depth of an instance's settings.
pub const SECRET_KEYS: &[&str] = &["SecretAccessKey", "APIKey"];

/// What a sealed instance's settings show in place of a stored credential, so the settings can be edited and saved:
/// leave it to keep the credential, type a value to replace it, empty it to clear it. It is never sent as a credential.
pub const SEALED_MARKER: &str = "<stored securely>";

/// Removes every credential from `settings` and returns them by path (non-empty ones only).
pub fn extract_instance_secrets(settings: &mut Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    walk(settings, "", false, &mut out);
    out
}

fn walk(value: &mut Value, prefix: &str, blank: bool, out: &mut BTreeMap<String, String>) {
    let Value::Object(map) = value else { return };
    let keys: Vec<String> = map.keys().cloned().collect();
    for k in keys {
        let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        let secret = !k.contains('.') && SECRET_KEYS.contains(&k.as_str());
        let Some(v) = map.get_mut(&k) else { continue };
        if secret {
            if let Value::String(text) = v {
                let text = std::mem::take(text);
                if !text.is_empty() && text != SEALED_MARKER {
                    out.insert(path, text);
                }
                if blank {
                    map.insert(k.clone(), Value::String(String::new()));
                } else {
                    map.remove(&k);
                }
            }
        } else if v.is_object() {
            walk(v, &path, blank, out);
        } else if let Value::Array(items) = v {
            for (i, item) in items.iter_mut().enumerate() {
                walk(item, &format!("{path}.{i}"), blank, out);
            }
        }
    }
}

const ID_SUFFIX: &str = "#id";

fn element_fingerprint(element: &Value) -> String {
    let Value::Object(map) = element else { return String::new() };
    let mut parts: Vec<String> = map
        .iter()
        .filter(|(k, v)| !SECRET_KEYS.contains(&k.as_str()) && !v.is_object() && !v.is_array())
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    parts.sort();
    crate::crypto::sha256_hex(parts.join("\n").as_bytes())
}

fn element_of(settings: &Value, path: &str) -> Option<String> {
    let mut cur = settings;
    let mut done = Vec::new();
    for part in path.split('.') {
        done.push(part);
        cur = match cur {
            Value::Array(items) => {
                let item = items.get(part.parse::<usize>().ok()?)?;
                return item.is_object().then(|| done.join("."));
            }
            Value::Object(map) => map.get(part)?,
            _ => return None,
        };
    }
    None
}

fn element_at<'a>(settings: &'a Value, element: &str) -> Option<&'a Value> {
    element.split('.').try_fold(settings, |cur, part| match cur {
        Value::Array(items) => items.get(part.parse::<usize>().ok()?),
        Value::Object(map) => map.get(part),
        _ => None,
    })
}

fn set_path(settings: &mut Value, path: &str, value: String) {
    let mut cur = settings;
    let mut parts = path.split('.').peekable();
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none();
        if let Value::Array(items) = cur {
            let Some(item) = part.parse::<usize>().ok().and_then(|i| items.get_mut(i)) else { return };
            if last {
                *item = Value::String(value);
                return;
            }
            cur = item;
            continue;
        }
        if !cur.is_object() {
            return;
        }
        let map = cur.as_object_mut().unwrap();
        if last {
            map.insert(part.to_string(), Value::String(value));
            return;
        }
        if !map.contains_key(part) && parts.peek().is_some_and(|next| next.parse::<usize>().is_ok()) {
            return;
        }
        cur = map.entry(part.to_string()).or_insert_with(|| Value::Object(Default::default()));
    }
}

/// The current settings of `uploader` with its credentials still inline.
pub fn snapshot_with_secrets_from_config(uploader: &str, config: &UploadersConfig) -> (Value, BTreeMap<String, String>) {
    (crate::instances::snapshot_settings_from_config(uploader, config), BTreeMap::new())
}

/// Drops every credential from `settings`.
pub fn strip_secrets(settings: &mut Value) {
    extract_instance_secrets(settings);
}

/// The secret-store key of an instance.
pub fn instance_secret_key(uploader: &str, instance_id: &str) -> String {
    format!("instance:{}:{instance_id}", uploader.to_ascii_lowercase())
}

/// Stores `secrets` for an instance; `None` when there are none.
pub fn save_instance_secrets(
    store: &dyn SecretStore,
    uploader: &str,
    instance_id: &str,
    secrets: &BTreeMap<String, String>,
) -> Result<Option<String>, SecretError> {
    if secrets.is_empty() {
        return Ok(None);
    }
    let key = instance_secret_key(uploader, instance_id);
    let json = serde_json::to_string(secrets).map_err(|e| SecretError::Backend(e.to_string()))?;
    store.set(&key, &json)?;
    Ok(Some(key))
}

/// Loads an instance's secrets; entries that are not strings are read as their JSON text.
pub fn load_instance_secrets(store: &dyn SecretStore, secret_ref: Option<&str>) -> Result<BTreeMap<String, String>, SecretError> {
    let Some(key) = secret_ref else { return Ok(BTreeMap::new()) };
    let Some(raw) = store.get(key)? else { return Ok(BTreeMap::new()) };
    let value: Value = serde_json::from_str(&raw).map_err(|e| SecretError::Corrupted(e.to_string()))?;
    let Value::Object(map) = value else { return Ok(BTreeMap::new()) };
    Ok(map
        .into_iter()
        .map(|(k, v)| match v {
            Value::String(s) => (k, s),
            other => (k, other.to_string()),
        })
        .collect())
}

/// Moves the credentials of `settings` into the store and returns its key.
pub fn store_settings_secrets(
    store: &dyn SecretStore,
    uploader: &str,
    instance_id: &str,
    existing_ref: Option<&str>,
    settings: &mut Value,
    extra: Option<&BTreeMap<String, String>>,
) -> Result<Option<String>, SecretError> {
    let mut all = load_instance_secrets(store, existing_ref)?;
    let mut seen = std::collections::BTreeSet::new();
    seal_walk(settings, "", &mut all, &mut seen);
    all.retain(|path, _| seen.contains(path));
    if let Some(extra) = extra {
        all.extend(extra.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    all.retain(|_, v| !v.is_empty());
    if all.is_empty() {
        return match existing_ref {
            Some(key) => {
                store.set(key, "{}")?;
                Ok(Some(key.to_string()))
            }
            None => Ok(None),
        };
    }
    save_instance_secrets(store, uploader, instance_id, &all)
}

fn seal_walk(
    value: &mut Value,
    prefix: &str,
    all: &mut BTreeMap<String, String>,
    seen: &mut std::collections::BTreeSet<String>,
) {
    let Value::Object(map) = value else { return };
    let keys: Vec<String> = map.keys().cloned().collect();
    for k in keys {
        let path = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        let secret = !k.contains('.') && SECRET_KEYS.contains(&k.as_str());
        let Some(v) = map.get_mut(&k) else { continue };
        if secret {
            let text = match v {
                Value::String(t) => std::mem::take(t),
                Value::Null => String::new(),
                _ => {
                    seen.insert(path);
                    continue;
                }
            };
            seen.insert(path.clone());
            let shown = if text == SEALED_MARKER {
                if all.contains_key(&path) { SEALED_MARKER } else { "" }
            } else if text.is_empty() {
                all.remove(&path);
                ""
            } else {
                all.insert(path, text);
                SEALED_MARKER
            };
            *v = Value::String(shown.to_string());
        } else if v.is_object() {
            seal_walk(v, &path, all, seen);
        } else if let Value::Array(items) = v {
            for (i, item) in items.iter_mut().enumerate() {
                let element = format!("{path}.{i}");
                let id_key = format!("{element}{ID_SUFFIX}");
                let fp = element_fingerprint(item);
                if all.get(&id_key) != Some(&fp) {
                    let owned = format!("{element}.");
                    all.retain(|k, _| !k.starts_with(&owned));
                    all.remove(&id_key);
                }
                seal_walk(item, &element, all, seen);
                let owned = format!("{element}.");
                if all.keys().any(|k| k.starts_with(&owned)) {
                    all.insert(id_key.clone(), fp);
                    seen.insert(id_key);
                } else {
                    all.remove(&id_key);
                }
            }
        }
    }
}

/// Clears every [`SEALED_MARKER`] left in `value`, so a marker whose credential is missing is never sent.
fn scrub_markers(value: &mut Value) {
    match value {
        Value::String(s) if s == SEALED_MARKER => s.clear(),
        Value::Object(map) => map.values_mut().for_each(scrub_markers),
        Value::Array(items) => items.iter_mut().for_each(scrub_markers),
        _ => {}
    }
}

/// Applies a destination instance on top of `base`, hydrating its secrets from `store` in memory only.
///
/// Fails closed: an instance with a `secret_ref` whose credentials cannot be read gives an error.
pub fn try_apply_instance_to_config_with_secrets(
    base: &UploadersConfig,
    instance: &DestinationInstance,
    store: Option<&dyn SecretStore>,
) -> Result<UploadersConfig, String> {
    let sealed = instance.secret_ref.is_some();
    let secrets = match (instance.secret_ref.as_deref(), store) {
        (None, _) => BTreeMap::new(),
        (Some(_), None) => {
            return Err(format!("The credentials of '{}' are in a secure store that is not available.", instance.name));
        }
        (Some(key), Some(store)) => match store.get(key) {
            Ok(Some(_)) => load_instance_secrets(store, Some(key))
                .map_err(|e| format!("The credentials of '{}' could not be read: {e}", instance.name))?,
            Ok(None) => return Err(format!("The credentials of '{}' are missing from the secure store.", instance.name)),
            Err(e) => return Err(format!("The credentials of '{}' could not be read: {e}", instance.name)),
        },
    };
    let mut inst = instance.clone();
    let all = secrets.clone();
    for (path, value) in secrets {
        if path.ends_with(ID_SUFFIX) {
            continue;
        }
        if let Some(element) = element_of(&inst.settings, &path) {
            let fp = element_at(&inst.settings, &element).map(element_fingerprint);
            if fp.is_some() && all.get(&format!("{element}{ID_SUFFIX}")) == fp.as_ref() {
                set_path(&mut inst.settings, &path, value);
            }
        } else {
            set_path(&mut inst.settings, &path, value);
        }
    }
    scrub_markers(&mut inst.settings);
    let mut cfg = crate::instances::apply_instance_settings(base, &inst);
    cfg.legacy_secrets = if sealed { Default::default() } else { base.legacy_secrets.clone() };
    let own_keys: Vec<String> = inst.settings.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
    let whole = !uses_flat_merge(&inst.uploader);
    cfg.legacy_secrets.retain(|pointer| {
        let ours = crate::legacy_secrets::destination_of_pointer(pointer)
            .is_some_and(|d| d.eq_ignore_ascii_case(&inst.uploader));
        let key = pointer.split('/').nth(1).unwrap_or_default();
        !(ours && (whole || own_keys.iter().any(|k| k == key)))
    });
    if let Some(reason) = crate::legacy_secrets::refusal(&cfg, &inst.uploader) {
        return Err(format!("'{}': {reason}", instance.name));
    }
    Ok(cfg)
}

/// [`try_apply_instance_to_config_with_secrets`] for callers that cannot report an error.
pub fn apply_instance_to_config_with_secrets(
    base: &UploadersConfig,
    instance: &DestinationInstance,
    store: Option<&dyn SecretStore>,
) -> UploadersConfig {
    match try_apply_instance_to_config_with_secrets(base, instance, store) {
        Ok(applied) => applied,
        Err(e) => {
            log::warn!("{e}");
            base.clone()
        }
    }
}

/// Moves an instance's credentials out of its settings into `store` and points `secret_ref` at them.
pub fn seal_instance(
    store: &dyn SecretStore,
    instance: &mut DestinationInstance,
    extra: Option<&BTreeMap<String, String>>,
) -> Result<(), SecretError> {
    let existing = instance.secret_ref.clone();
    let mut settings = instance.settings.clone();
    let secret_ref = store_settings_secrets(store, &instance.uploader, &instance.id, existing.as_deref(), &mut settings, extra)?;
    instance.settings = settings;
    instance.secret_ref = secret_ref;
    Ok(())
}

/// Whether any credential is still inline (non-empty) in `settings`.
pub fn has_inline_secrets(settings: &Value) -> bool {
    let mut copy = settings.clone();
    !extract_instance_secrets(&mut copy).is_empty()
}

const WHOLE_SETTINGS_UPLOADERS: &[&str] = &["AmazonS3", "ImgFish"];

fn uses_flat_merge(uploader: &str) -> bool {
    !WHOLE_SETTINGS_UPLOADERS.iter().any(|u| u.eq_ignore_ascii_case(uploader))
}

//! The pages of the Destination settings window, as data: Amazon S3 and img.fish.
//!
//! No window and no GPUI here; [`crate::destination_settings`] draws it.

use crate::destination_fields as fields;
use crate::destination_form::format_label;
use serde_json::Value;
use sharex_icons::app as i;
use sharex_l10n::uploaders as s;
use sharex_uploaders::UploadersConfig;
use sharex_uploaders::legacy_secrets as legacy;

/// What a property holds, which decides its editor.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// A check box.
    Bool,
    /// A text box.
    Text,
    /// A number box for an `int`.
    Int { min: i64, max: i64 },
    /// A number box for a `decimal`.
    #[allow(dead_code)]
    Float,
    /// A drop-down of an enum's values.
    Choice(&'static Choices),
    /// A class: a card of its simple members.
    Object(&'static [Member]),
}

/// An enum of the settings: its name and its values, each with its description.
#[derive(Debug, PartialEq, Eq)]
pub struct Choices {
    pub type_name: &'static str,
    pub values: &'static [(&'static str, &'static str)],
}

impl Choices {
    /// `GetLocalizedDescription`: the string `<type>_<value>`, else the description.
    pub fn labels(&self) -> Vec<String> {
        self.values
            .iter()
            .map(|(value, description)| {
                sharex_l10n::tr_name(s::CATALOG, &format!("{}_{value}", self.type_name)).unwrap_or(description).to_string()
            })
            .collect()
    }

    /// The position of `value`; the first one when the settings hold another.
    pub fn index_of(&self, value: &str) -> usize {
        self.values.iter().position(|(v, _)| *v == value).unwrap_or(0)
    }
}

/// One property of `UploadersConfig` or of a class it holds.
#[derive(Debug)]
pub struct Member {
    pub name: &'static str,
    pub kind: Kind,
    /// `[JsonEncrypt]`.
    pub encrypted: bool,
    /// `[Description]`, shown as the row's tooltip.
    pub description: Option<&'static str>,
}

const fn m(name: &'static str, kind: Kind) -> Member {
    Member { name, kind, encrypted: false, description: None }
}

/// A `[JsonEncrypt]` string.
const fn enc(name: &'static str) -> Member {
    Member { name, kind: Kind::Text, encrypted: true, description: None }
}

pub static S3_STORAGE_CLASS: Choices = Choices {
    type_name: "AmazonS3StorageClass",
    values: &[
        ("STANDARD", "Amazon S3 Standard"),
        ("STANDARD_IA", "Amazon S3 Standard-Infrequent Access"),
        ("ONEZONE_IA", "Amazon S3 One Zone-Infrequent Access"),
        ("INTELLIGENT_TIERING", "Amazon S3 Intelligent-Tiering"),
    ],
};

static IMG_FISH: &[Member] = &[enc("APIKey"), m("FileIDLength", Kind::Int { min: 8, max: 32 })];

static AMAZON_S3: &[Member] = &[
    m("AccessKeyID", Kind::Text),
    enc("SecretAccessKey"),
    m("Endpoint", Kind::Text),
    m("Region", Kind::Text),
    m("UsePathStyle", Kind::Bool),
    m("Bucket", Kind::Text),
    m("ObjectPrefix", Kind::Text),
    m("UseCustomCNAME", Kind::Bool),
    m("CustomDomain", Kind::Text),
    m("StorageClass", Kind::Choice(&S3_STORAGE_CLASS)),
    m("SetPublicACL", Kind::Bool),
    m("SignedPayload", Kind::Bool),
    m("UseMultipartUpload", Kind::Bool),
    m("MultipartConcurrency", Kind::Int { min: 1, max: 16 }),
    m("RemoveExtensionImage", Kind::Bool),
    m("RemoveExtensionVideo", Kind::Bool),
    m("RemoveExtensionText", Kind::Bool),
];

/// The properties `UploadersConfig` exposes in ShareX-Lite.
pub static CONFIG: &[Member] = &[
    m("AmazonS3Settings", Kind::Object(AMAZON_S3)),
    m("ImgFishSettings", Kind::Object(IMG_FISH)),
];

/// A page title: either fixed (a service name) or from the uploaders catalog.
#[derive(Clone, Copy)]
pub enum Title {
    Fixed(&'static str),
}

impl Title {
    pub fn text(self) -> &'static str {
        match self {
            Title::Fixed(s) => s,
        }
    }
}

/// One uploader page in the left navigation.
pub struct PageDef {
    pub id: &'static str,
    pub title: Title,
    pub prefixes: &'static [&'static str],
}

/// One group of pages in the left navigation.
pub struct CategoryDef {
    pub id: &'static str,
    pub title: sharex_l10n::Key,
    pub icon: &'static str,
    pub pages: &'static [PageDef],
}

macro_rules! page {
    ($id:literal, $title:literal, $($prefix:literal),+) => {
        PageDef { id: $id, title: Title::Fixed($title), prefixes: &[$($prefix),+] }
    };
}

pub static CATEGORIES: &[CategoryDef] = &[CategoryDef {
    id: "file-uploaders",
    title: s::DestinationSettings_Category_File_uploaders,
    icon: i::FILE_UPLOAD,
    pages: &[
        page!("amazon-s3", "Amazon S3", "AmazonS3"),
        page!("img-fish", "img.fish", "ImgFish"),
    ],
}];

/// The page `id` and its category.
#[cfg(test)]
pub fn page(id: &str) -> Option<(&'static CategoryDef, &'static PageDef)> {
    CATEGORIES.iter().find_map(|c| c.pages.iter().find(|p| p.id == id).map(|p| (c, p)))
}

/// Maps a `DestinationInstance::uploader` identifier to its page prefixes and ordered [`Member`] schema.
pub fn uploader_form_schema(uploader: &str) -> (&'static [&'static str], Vec<&'static Member>) {
    let whole: Option<&'static [Member]> = match uploader {
        "AmazonS3" => Some(AMAZON_S3),
        "ImgFish" => Some(IMG_FISH),
        _ => None,
    };
    match whole {
        Some(members) => (&[], members.iter().collect()),
        None => (&[], Vec::new()),
    }
}

/// One step of a path into the settings' JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Key(&'static str),
    #[allow(dead_code)]
    Index(usize),
}

/// One editor of a card: its label, where its value is and what it holds.
#[derive(Clone, Debug)]
pub struct Editor {
    pub label: String,
    pub path: Vec<Step>,
    pub member: &'static Member,
}

/// One card the settings give a page.
#[derive(Clone, Debug)]
pub enum Section {
    /// A titled card of editors.
    Card { title: String, editors: Vec<Editor> },
}

/// `IsAuthenticationMember`.
pub fn is_authentication(member: &Member) -> bool {
    let name = member.name.to_ascii_lowercase();
    name.contains("oauth") || name == "auth_token" || name == "userkey"
}

/// `IsSecret`: the box is masked.
pub fn is_secret(member: &Member) -> bool {
    let name = member.name.to_ascii_lowercase();
    member.encrypted
        || name.contains("password")
        || name.contains("secret")
        || name.ends_with("token")
        || name.ends_with("apikey")
        || name.ends_with("accesskey")
}

/// The properties a page leaves to its own controls (`ShouldSkipMember`).
fn page_skips(page: &str, name: &str) -> bool {
    page == "amazon-s3" && name == "AmazonS3Settings"
}

/// The properties of `UploadersConfig` that page `def` takes, in declaration order.
pub fn page_members(def: &PageDef) -> impl Iterator<Item = &'static Member> {
    let prefixes = def.prefixes;
    CONFIG.iter().filter(move |member| {
        prefixes.iter().any(|p| member.name.len() >= p.len() && member.name[..p.len()].eq_ignore_ascii_case(p))
    })
}

/// `GetTopLevelLabel`: the property's name without the page's prefix.
pub fn top_level_label(name: &str, prefixes: &[&str]) -> String {
    let prefix = prefixes
        .iter()
        .filter(|p| name.len() >= p.len() && name[..p.len()].eq_ignore_ascii_case(p))
        .map(|p| p.len())
        .max();
    match &name[prefix.unwrap_or(0)..] {
        "" => sharex_l10n::tr(s::DestinationSettings_Settings).into(),
        rest => format_label(rest),
    }
}

/// The cards page `def` builds from the settings' properties.
pub fn sections(def: &PageDef) -> Vec<Section> {
    let settings: String = sharex_l10n::tr(s::DestinationSettings_Settings).into();
    let mut cards = Vec::new();
    let mut simple = Vec::new();
    for member in page_members(def) {
        if is_authentication(member) || page_skips(def.id, member.name) {
            continue;
        }
        let label = top_level_label(member.name, def.prefixes);
        match member.kind {
            Kind::Object(members) => {
                let editors: Vec<Editor> = members
                    .iter()
                    .filter(|child| !is_authentication(child))
                    .map(|child| Editor {
                        label: format_label(child.name),
                        path: vec![Step::Key(member.name), Step::Key(child.name)],
                        member: child,
                    })
                    .collect();
                if !editors.is_empty() {
                    let title = if label == "Settings" || label == "Uploader" { settings.clone() } else { label };
                    cards.push(Section::Card { title, editors });
                }
            }
            _ => simple.push(Editor { label, path: vec![Step::Key(member.name)], member }),
        }
    }
    if !simple.is_empty() {
        cards.push(Section::Card { title: settings, editors: simple });
    }
    cards
}

pub(crate) use fields::{get, get_bool, get_number, get_text};
#[cfg(test)]
use fields::at_value as at;

fn json_pointer(path: &[Step]) -> String {
    let mut out = String::new();
    for step in path {
        out.push('/');
        match step {
            Step::Key(key) => out.push_str(key),
            Step::Index(index) => out.push_str(&index.to_string()),
        }
    }
    out
}

/// Writes `value` directly into the typed field at `path`, refusing wrong types and invalid paths without mutating
/// `config`. Untouched encrypted values from the loaded file stay, while the edited field's remembered pointer is
/// dropped so clearing an unreadable `$DPAPIEncrypted$` field never resurrects it.
pub fn set(config: &mut UploadersConfig, path: &[Step], value: Value) -> Result<(), String> {
    set_with(config, path, value, sharex_uploaders::sys::HAS_DPAPI)
}

fn set_with(config: &mut UploadersConfig, path: &[Step], value: Value, has_dpapi: bool) -> Result<(), String> {
    let pointer = json_pointer(path);
    let entered_protected = match &value {
        Value::String(s) if legacy::is_protected(s) => {
            if !has_dpapi || !legacy::is_encrypted_pointer(&pointer) {
                return Err("Values starting with $DPAPIEncrypted$ cannot be stored here.".into());
            }
            Some(s.clone())
        }
        _ => None,
    };
    fields::set(config, path, value)?;
    config.legacy_secrets.forget_pointer(&pointer);
    if let Some(entered) = entered_protected {
        config.legacy_secrets.mark_entered(&pointer, &entered);
    }
    Ok(())
}

/// Writes a number box's value, whole for an `int`.
pub fn set_number(config: &mut UploadersConfig, editor_kind: Kind, path: &[Step], number: f64) -> Result<(), String> {
    let value = match editor_kind {
        Kind::Float => serde_json::Number::from_f64(number).map(Value::Number).ok_or("not a finite number")?,
        Kind::Int { min, max } => Value::from((number.round() as i64).clamp(min, max)),
        _ => return Err("not a number setting".into()),
    };
    set(config, path, value)
}

/// Applies the Amazon S3 endpoint preset at `index`, setting both `Endpoint` and `Region`.
pub fn apply_s3_endpoint(config: &mut UploadersConfig, index: usize) -> Result<(), String> {
    let endpoint = sharex_uploaders::s3::S3_ENDPOINTS
        .get(index)
        .ok_or_else(|| format!("unknown Amazon S3 endpoint index {index}"))?;
    set(config, &[Step::Key("AmazonS3Settings"), Step::Key("Endpoint")], Value::String(endpoint.endpoint.into()))?;
    set(config, &[Step::Key("AmazonS3Settings"), Step::Key("Region")], Value::String(endpoint.region.into()))
}

#[cfg(test)]
#[path = "destination_pages_tests.rs"]
mod tests;

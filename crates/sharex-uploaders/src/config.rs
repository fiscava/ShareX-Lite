//! `UploadersConfig.json` (`ShareX.UploadersLib/UploadersConfig.cs`), stripped for ShareX-Lite to
//! Amazon S3 and img.fish.
//!
//! Unknown JSON keys from full ShareX configs are preserved via `#[serde(flatten)] pub other` so
//! existing `UploadersConfig.json` files load without error and round-trip safely.
#![allow(non_camel_case_types)]

use crate::secrets::redact_str;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sharex_core::named_enum;

fn redact_opt(s: &Option<String>) -> &'static str {
    match s.as_deref() {
        Some(v) if !v.is_empty() => "<redacted>",
        _ => "",
    }
}

/// Deserializes a JSON `null` as `T::default()`. C# writes `null` for uninitialized strings.
pub(crate) fn de_null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

named_enum! {
    pub enum AmazonS3StorageClass { STANDARD, STANDARD_IA, ONEZONE_IA, INTELLIGENT_TIERING }
}

/// `AmazonS3Settings`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AmazonS3Settings {
    #[serde(rename = "AccessKeyID")]
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
    pub endpoint: Option<String>,
    pub region: Option<String>,
    pub use_path_style: bool,
    pub bucket: Option<String>,
    pub object_prefix: Option<String>,
    #[serde(rename = "UseCustomCNAME")]
    pub use_custom_cname: bool,
    pub custom_domain: Option<String>,
    pub storage_class: AmazonS3StorageClass,
    #[serde(rename = "SetPublicACL")]
    pub set_public_acl: bool,
    pub signed_payload: bool,
    pub use_multipart_upload: bool,
    pub multipart_concurrency: i32,
    pub remove_extension_image: bool,
    pub remove_extension_video: bool,
    pub remove_extension_text: bool,
}

impl std::fmt::Debug for AmazonS3Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AmazonS3Settings")
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &redact_opt(&self.secret_access_key))
            .field("endpoint", &self.endpoint)
            .field("region", &self.region)
            .field("use_path_style", &self.use_path_style)
            .field("bucket", &self.bucket)
            .field("object_prefix", &self.object_prefix)
            .field("use_custom_cname", &self.use_custom_cname)
            .field("custom_domain", &self.custom_domain)
            .field("storage_class", &self.storage_class)
            .field("set_public_acl", &self.set_public_acl)
            .field("signed_payload", &self.signed_payload)
            .field("use_multipart_upload", &self.use_multipart_upload)
            .field("multipart_concurrency", &self.multipart_concurrency)
            .field("remove_extension_image", &self.remove_extension_image)
            .field("remove_extension_video", &self.remove_extension_video)
            .field("remove_extension_text", &self.remove_extension_text)
            .finish()
    }
}

impl Default for AmazonS3Settings {
    fn default() -> Self {
        Self {
            access_key_id: None,
            secret_access_key: None,
            endpoint: None,
            region: None,
            use_path_style: false,
            bucket: None,
            object_prefix: Some("ShareX/%y/%mo".into()),
            use_custom_cname: false,
            custom_domain: None,
            storage_class: AmazonS3StorageClass::STANDARD,
            set_public_acl: true,
            signed_payload: false,
            use_multipart_upload: false,
            multipart_concurrency: 4,
            remove_extension_image: false,
            remove_extension_video: false,
            remove_extension_text: false,
        }
    }
}

/// `ImgFishSettings` (`ImgFish.cs`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ImgFishSettings {
    #[serde(rename = "APIKey", deserialize_with = "de_null_default")]
    pub api_key: String,
    #[serde(rename = "FileIDLength")]
    pub file_id_length: i32,
}

impl std::fmt::Debug for ImgFishSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImgFishSettings")
            .field("api_key", &redact_str(&self.api_key))
            .field("file_id_length", &self.file_id_length)
            .finish()
    }
}

impl ImgFishSettings {
    pub const MIN_FILE_ID_LENGTH: i32 = 8;
    pub const MAX_FILE_ID_LENGTH: i32 = 32;
}

impl Default for ImgFishSettings {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            file_id_length: Self::MIN_FILE_ID_LENGTH,
        }
    }
}

/// `UploadersConfig.json`. Keeps Amazon S3 and img.fish settings explicitly typed and preserves
/// any unknown legacy uploader fields in `other` so existing configs load without crashing.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UploadersConfig {
    #[serde(deserialize_with = "de_null_default")]
    pub amazon_s3_settings: AmazonS3Settings,
    #[serde(deserialize_with = "de_null_default")]
    pub img_fish_settings: ImgFishSettings,
    #[serde(deserialize_with = "de_null_default")]
    pub application_version: String,
    /// Unknown keys from legacy ShareX `UploadersConfig.json` files stay intact on round-trip.
    #[serde(flatten)]
    pub other: Map<String, Value>,
    /// Values the file held encrypted by legacy ShareX (`$DPAPIEncrypted$`), remembered so saving writes them back.
    #[serde(skip)]
    pub legacy_secrets: crate::legacy_secrets::LegacySecrets,
    /// The upload task's `AdvancedSettings.TextFormat` (`WorkerTask.CreateTaskReferenceHelper`).
    #[serde(skip)]
    pub task_text_format: String,
}

impl std::fmt::Debug for UploadersConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadersConfig")
            .field("amazon_s3_settings", &self.amazon_s3_settings)
            .field("img_fish_settings", &self.img_fish_settings)
            .field("application_version", &self.application_version)
            .field("other_len", &self.other.len())
            .field("legacy_secrets", &self.legacy_secrets)
            .field("task_text_format", &self.task_text_format)
            .finish()
    }
}

impl Default for UploadersConfig {
    fn default() -> Self {
        Self {
            amazon_s3_settings: AmazonS3Settings::default(),
            img_fish_settings: ImgFishSettings::default(),
            application_version: String::new(),
            other: Map::new(),
            legacy_secrets: Default::default(),
            task_text_format: "text".into(),
        }
    }
}

impl UploadersConfig {
    /// Kept as a compatibility no-op for callers running startup config migrations.
    pub fn backward_compatibility(&mut self) {}

    /// Loads `UploadersConfig.json` (with the fallbacks of `SettingsBase`), reading the values legacy ShareX saved
    /// encrypted ([`crate::legacy_secrets`]).
    pub fn load(path: &std::path::Path, backup_folder: Option<&std::path::Path>) -> Self {
        Self::load_reported(path, backup_folder).0
    }

    /// [`Self::load`], also saying whether the file itself could be read
    /// ([`sharex_core::settings::LoadReport`]).
    pub fn load_reported(
        path: &std::path::Path,
        backup_folder: Option<&std::path::Path>,
    ) -> (Self, sharex_core::settings::LoadReport) {
        sharex_core::settings::load_with_reported(path, backup_folder, |raw| Ok(Self::from_legacy_value(raw)?))
    }

    /// The settings of an `UploadersConfig.json` text, reading the values legacy ShareX saved encrypted.
    pub fn from_legacy_json(text: &str) -> serde_json::Result<Self> {
        Self::from_legacy_value(serde_json::from_str(sharex_core::settings::strip_bom(text))?)
    }

    /// The settings of an `UploadersConfig.json` value: every `$DPAPIEncrypted$` value at an
    /// [`crate::legacy_secrets::ENCRYPTED_MEMBERS`] (`[JsonEncrypt]`) path is decrypted (Windows, the user that
    /// saved it) or emptied, and remembered so that [`Self::save`] writes it back unchanged.
    pub fn from_legacy_value(mut raw: Value) -> serde_json::Result<Self> {
        let found = crate::legacy_secrets::unprotect_tree(&mut raw, &crate::legacy_secrets::unprotect);
        let mut config: Self = serde_json::from_value(raw)?;
        if !found.is_empty() {
            let normalized = crate::legacy_secrets::legacy_value(&config)?;
            config.legacy_secrets = crate::legacy_secrets::LegacySecrets::build(&normalized, found);
            let (total, unreadable) = config.legacy_secrets.counts();
            log::info!("uploaders settings: {total} encrypted value(s), {unreadable} cannot be read here and must be entered again");
            for pointer in config.legacy_secrets.unreadable() {
                log::warn!("uploaders settings: the encrypted value at {pointer} cannot be read here");
            }
        }
        Ok(config)
    }

    /// Saves the settings to `path`.
    ///
    /// The file is locked while it is written, so that the command line and the app do not write it at the same time,
    /// and what another process wrote meanwhile is merged in.
    pub fn save(&mut self, path: &std::path::Path, backup_folder: Option<&std::path::Path>) -> anyhow::Result<()> {
        self.application_version = sharex_core::settings::SHAREX_VERSION.into();
        let _lock = crate::legacy_secrets::lock_settings(path);
        let merge = match crate::legacy_secrets::read_disk_value(path) {
            Some(disk) => crate::legacy_secrets::merge_disk_values(self, &disk),
            None => Default::default(),
        };
        if self.legacy_secrets.is_empty() && !crate::legacy_secrets::protects() {
            return sharex_core::settings::save_private(self, path, backup_folder);
        }
        let (file, refreshed) = crate::legacy_secrets::prepare_save(self)?;
        sharex_core::settings::save_private(&file, path, backup_folder)?;
        crate::legacy_secrets::forget_replaced(&self.legacy_secrets, &refreshed);
        crate::legacy_secrets::forget_store_ids(&merge.replaced, &refreshed);
        self.legacy_secrets = refreshed;
        Ok(())
    }

    /// The settings as `UploadersConfig.json` holds them: encrypted values stay encrypted unless changed.
    pub fn as_saved(&self) -> serde_json::Result<Self> {
        if self.legacy_secrets.is_empty() && !crate::legacy_secrets::protects() {
            return Ok(self.clone());
        }
        crate::legacy_secrets::as_saved(self)
    }
}

/// Reads the settings file, changes it with `edit` and writes it back, with the file locked the whole time.
pub fn edit_uploaders_config(
    path: &std::path::Path,
    backup_folder: Option<&std::path::Path>,
    edit: impl FnOnce(&mut UploadersConfig, &sharex_core::settings::LoadReport) -> bool,
) -> anyhow::Result<()> {
    let _lock = crate::legacy_secrets::lock_settings(path);
    let (mut config, report) = UploadersConfig::load_reported(path, backup_folder);
    if !edit(&mut config, &report) {
        return Ok(());
    }
    config.save(path, backup_folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_encrypted_values_loads_without_them_and_saves_them_back() {
        let dir = std::env::temp_dir().join(format!("sharex-uploaders-dpapi-{}-{}", std::process::id(), fastrand::u64(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("UploadersConfig.json");
        let blob = "$DPAPIEncrypted$AQAAANCMnd8BFdERjHoAwE/Cl+sBAAAA";
        let text = format!(
            r#"{{"AmazonS3Settings":{{"Bucket":"b","SecretAccessKey":"{blob}"}},"ImgFishSettings":{{"APIKey":"{blob}","FileIDLength":12}},"DropboxOAuth2Info":{{"Client_ID":"legacy"}}}}"#
        );
        std::fs::write(&path, &text).unwrap();
        let mut cfg = UploadersConfig::load(&path, None);
        if !cfg!(windows) {
            assert_eq!(cfg.amazon_s3_settings.secret_access_key.as_deref(), Some(""));
            assert_eq!(cfg.img_fish_settings.api_key, "");
            assert_eq!(cfg.legacy_secrets.counts(), (2, 2));
            assert!(!format!("{cfg:?}").contains("AQAAANCM"));
        }
        assert_eq!(UploadersConfig::from_legacy_json(&text).unwrap(), cfg);
        assert!(cfg.other.contains_key("DropboxOAuth2Info"));
        cfg.img_fish_settings.api_key = "entered again".into();
        cfg.save(&path, None).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["AmazonS3Settings"]["SecretAccessKey"], blob);
        assert_eq!(saved["DropboxOAuth2Info"]["Client_ID"], "legacy");
        if cfg!(windows) {
            let written = saved["ImgFishSettings"]["APIKey"].as_str().unwrap();
            assert!(written.starts_with("$DPAPIEncrypted$"), "{written}");
            assert!(!written.contains("entered again"), "{written}");
        } else {
            assert_eq!(saved["ImgFishSettings"]["APIKey"], "entered again");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_uploaders_config_with_unknown_fields_loads_cleanly() {
        let legacy = r#"{
            "ImgurAccountType": "Anonymous",
            "FTPAccountList": [{"Name": "srv", "Host": "example.com"}],
            "CustomUploadersList": [{"Name": "MyHost", "RequestURL": "https://example.com"}],
            "AmazonS3Settings": {"Bucket": "my-bucket", "Region": "us-west-2"},
            "ImgFishSettings": {"FileIDLength": 16}
        }"#;
        let cfg = UploadersConfig::from_legacy_json(legacy).unwrap();
        assert_eq!(cfg.amazon_s3_settings.bucket.as_deref(), Some("my-bucket"));
        assert_eq!(cfg.amazon_s3_settings.region.as_deref(), Some("us-west-2"));
        assert_eq!(cfg.img_fish_settings.file_id_length, 16);
        assert!(cfg.other.contains_key("ImgurAccountType"));
        assert!(cfg.other.contains_key("FTPAccountList"));
        assert!(cfg.other.contains_key("CustomUploadersList"));
    }

    #[test]
    fn debug_output_redacts_legacy_other_values() {
        let legacy = r#"{
            "FTPAccountList": [{"Name": "srv", "Password": "super-secret-legacy-password"}],
            "DropboxOAuth2Info": {"Token": {"access_token": "tok_secret_999"}}
        }"#;
        let cfg = UploadersConfig::from_legacy_json(legacy).unwrap();
        let dbg = format!("{cfg:?}");
        assert!(dbg.contains("other_len: 2"), "{dbg}");
        assert!(!dbg.contains("super-secret-legacy-password"), "{dbg}");
        assert!(!dbg.contains("tok_secret_999"), "{dbg}");
    }

    /// The file that holds the passwords and tokens is readable by its owner only.
    #[cfg(unix)]
    #[test]
    fn the_uploaders_config_file_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("sharex-uploaders-mode-{}-{}", std::process::id(), fastrand::u64(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("UploadersConfig.json");
        let mut cfg = UploadersConfig::default();
        cfg.save(&path, None).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "UploadersConfig.json should be mode 0600, got {mode:o}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

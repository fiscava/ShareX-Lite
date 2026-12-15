//! A legacy ShareX `UploadersConfig.json` reads and writes back unchanged, preserving unknown
//! keys from uploaders removed in ShareX-Lite.

use crate::support::assert_same;
use serde_json::Value;
use sharex_core::settings::{ApplicationConfig, HotkeysConfig};

pub const APPLICATION_CONFIG: &str = include_str!("../fixtures/ApplicationConfig.json");
pub const HOTKEYS_CONFIG: &str = include_str!("../fixtures/HotkeysConfig.json");
pub const UPLOADERS_ACCOUNTS: &str = include_str!("../fixtures/UploadersConfig.accounts.json");

fn value(text: &str) -> Value {
    assert!(text.starts_with('\u{feff}'), "fixture lost its UTF-8 BOM");
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap()
}

#[test]
fn reference_config_round_trips() {
    let text = include_str!("../fixtures/UploadersConfig.json");
    let original: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
    let config: sharex_uploaders::UploadersConfig = serde_json::from_value(original.clone()).unwrap();
    let written = serde_json::to_value(&config).unwrap();
    let (a, b) = (original.as_object().unwrap(), written.as_object().unwrap());
    for (k, v) in a {
        assert_eq!(Some(v), b.get(k), "{k}");
    }
    assert_eq!(a.len(), b.len());
}

#[test]
fn application_config_fixture_round_trips_with_unknown_fields() {
    let original = value(APPLICATION_CONFIG);
    let config: ApplicationConfig = serde_json::from_value(original.clone()).unwrap();
    assert_eq!(config.default_task_settings.image_destination, "Dropbox");
    assert_eq!(config.application_version, "18.0.1");
    assert!(config.other.contains_key("ProxySettings"), "unmodelled top-level field was dropped on load");
    assert_same("ApplicationConfig.json", &original, &serde_json::to_value(&config).unwrap());
}

#[test]
fn hotkeys_config_fixture_round_trips_with_per_hotkey_task_settings() {
    let original = value(HOTKEYS_CONFIG);
    let config: HotkeysConfig = serde_json::from_value(original.clone()).unwrap();
    assert_eq!(config.hotkeys.len(), 8);
    assert!(!config.hotkeys[1].task_settings.use_default_destinations);
    assert_eq!(config.hotkeys[2].task_settings.image_destination, "AmazonS3");
    assert!(config.hotkeys[2].task_settings.override_custom_uploader);
    assert_same("HotkeysConfig.json", &original, &serde_json::to_value(&config).unwrap());
}

#[test]
fn populated_uploaders_config_round_trips_preserving_legacy_keys() {
    let original = value(UPLOADERS_ACCOUNTS);
    let config: sharex_uploaders::UploadersConfig = serde_json::from_value(original.clone()).unwrap();
    assert!(config.other.contains_key("CustomUploadersList"));
    assert!(config.other.contains_key("LocalhostAccountList"));
    assert!(config.other.contains_key("FutureUploadersSetting"));
    let written = serde_json::to_value(&config).unwrap();
    assert_same("UploadersConfig.accounts.json", &original, &written);
}

//! R008 §3.9 (credentials stay out of `FileTypeRoutes.json`) and §3.3 (no dead end, no silent redirect)
//! for ShareX-Lite's Amazon S3 and img.fish uploaders.

use serde_json::json;
use sharex_core::settings::{ApplicationConfig, HotkeysConfig};
use sharex_uploaders::config::{AmazonS3Settings, ImgFishSettings, UploadersConfig};
use sharex_uploaders::instances::{
    FileTypeRef, PremadeFileType, has_inline_secrets, migrate_from_legacy_with_secrets,
    try_apply_instance_to_config_with_secrets, validate_target_config,
};
use sharex_uploaders::interaction::InstancePickerPrompt;
use sharex_uploaders::routes::{FileTypeRouteTable, RouteTarget, upload_with_routes_for_task_with_secrets};
use sharex_uploaders::secrets::{MemorySecretStore, SecretError, SecretStore};
use sharex_uploaders::{DataKind, Destinations, Interaction, Job, NoInteraction};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const SECRETS: &[&str] = &["S3-SECRET-VALUE", "IMGFISH-API-KEY-VALUE"];

fn dests() -> Destinations {
    Destinations {
        image: "FileUploader".into(),
        image_file: "ImgFish".into(),
        text: "FileUploader".into(),
        text_file: "ImgFish".into(),
        file: "ImgFish".into(),
        url_shortener: String::new(),
    }
}

fn legacy_config() -> UploadersConfig {
    let mut cfg = UploadersConfig::default();
    cfg.amazon_s3_settings = AmazonS3Settings {
        access_key_id: Some("AKID".into()),
        secret_access_key: Some("S3-SECRET-VALUE".into()),
        bucket: Some("bucket".into()),
        region: Some("us-east-1".into()),
        ..Default::default()
    };
    cfg.img_fish_settings = ImgFishSettings {
        api_key: "IMGFISH-API-KEY-VALUE".into(),
        file_id_length: 12,
    };
    cfg
}

#[test]
fn migration_leaves_zero_secrets_in_file_type_routes_and_hydrates_in_memory() {
    let store = MemorySecretStore::new();
    let cfg = legacy_config();
    let mut app = ApplicationConfig::default();
    app.default_task_settings.file_destination = "AmazonS3".into();
    let migrated = migrate_from_legacy_with_secrets(&app, &HotkeysConfig::default(), &cfg, Some(&store));
    let json_text = serde_json::to_string_pretty(&migrated.table).unwrap();

    for secret in SECRETS {
        assert!(!json_text.contains(secret), "secret '{secret}' leaked into FileTypeRoutes.json");
    }
    for inst in &migrated.table.instances {
        assert!(!has_inline_secrets(&inst.settings), "inline secret left in {}", inst.name);
        assert!(inst.secret_ref.is_some(), "{} should be sealed", inst.name);
    }

    let empty_base = UploadersConfig::default();
    let s3 = migrated.table.instances.iter().find(|i| i.uploader == "AmazonS3").unwrap();
    let applied_s3 = try_apply_instance_to_config_with_secrets(&empty_base, s3, Some(&store)).unwrap();
    assert_eq!(applied_s3.amazon_s3_settings.secret_access_key.as_deref(), Some("S3-SECRET-VALUE"));

    let fish = migrated.table.instances.iter().find(|i| i.uploader == "ImgFish").unwrap();
    let applied_fish = try_apply_instance_to_config_with_secrets(&empty_base, fish, Some(&store)).unwrap();
    assert_eq!(applied_fish.img_fish_settings.api_key, "IMGFISH-API-KEY-VALUE");

    // Failing closed: missing secret store refuses rather than uploading unauthenticated.
    assert!(try_apply_instance_to_config_with_secrets(&empty_base, s3, None).is_err());
    store.delete(s3.secret_ref.as_deref().unwrap()).unwrap();
    assert!(try_apply_instance_to_config_with_secrets(&empty_base, s3, Some(&store)).is_err());
}

struct FailingStore;
impl SecretStore for FailingStore {
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Err(SecretError::Backend("locked".into()))
    }
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Backend("locked".into()))
    }
    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError::Backend("locked".into()))
    }
}

#[test]
fn failing_secret_store_never_writes_inline_secrets() {
    let cfg = legacy_config();
    let mut table = FileTypeRouteTable::default();
    let err = table.add_instance_from_config("S3", "AmazonS3", &cfg, None, Some(&FailingStore));
    assert!(err.is_err());
    assert!(table.instances.is_empty());
}

struct CountingPicker {
    pick: Option<String>,
    calls: Arc<AtomicUsize>,
}

impl Interaction for CountingPicker {
    fn pick_instance(&self, _: &InstancePickerPrompt) -> Option<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.pick.clone()
    }
}

#[test]
fn invalid_routed_instance_stops_before_sending_and_picker_can_swap() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(Mutex::new(String::new()));
    let rec = recorded.clone();
    thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else { return };
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        *rec.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });

    let store = MemorySecretStore::new();
    let mut good_cfg = UploadersConfig::default();
    good_cfg.amazon_s3_settings = AmazonS3Settings {
        access_key_id: Some("AK".into()),
        secret_access_key: Some("SK".into()),
        endpoint: Some(format!("http://{addr}")),
        region: Some("us-east-1".into()),
        use_path_style: true,
        bucket: Some("good".into()),
        object_prefix: None,
        ..Default::default()
    };

    let mut table = FileTypeRouteTable::default();
    let bad = table.add_instance("S3 Broken", "AmazonS3", json!({}), None).unwrap();
    let good = table.add_instance_from_config("S3 Good", "AmazonS3", &good_cfg, None, Some(&store)).unwrap();
    table.set_destination_route(FileTypeRef::Premade(PremadeFileType::Images), &bad.id).unwrap();

    let bad_target = RouteTarget::Instance { id: bad.id.clone(), name: bad.name.clone(), uploader: bad.uploader.clone() };
    assert!(validate_target_config(&UploadersConfig::default(), &table, Some(&store), &bad_target).is_err());

    // Without UI, stops before sending.
    let no_ui: Arc<dyn Interaction> = Arc::new(NoInteraction);
    let stopped = upload_with_routes_for_task_with_secrets(
        &Job::default(), &UploadersConfig::default(), &dests(), &table, Some(&store), &[], &[], None, DataKind::Image, Arc::from(b"x".to_vec()), "a.png", &no_ui,
    );
    assert!(stopped.is_error());
    assert!(stopped.errors_text().contains("S3 Broken"));

    // With picker choosing S3 Good, uploads cleanly.
    let calls = Arc::new(AtomicUsize::new(0));
    let picker: Arc<dyn Interaction> = Arc::new(CountingPicker { pick: Some(good.id.clone()), calls: calls.clone() });
    let swapped = upload_with_routes_for_task_with_secrets(
        &Job::default(), &UploadersConfig::default(), &dests(), &table, Some(&store), &[], &[], None, DataKind::Image, Arc::from(b"x".to_vec()), "a.png", &picker,
    );
    assert!(swapped.is_success, "errors: {:?}", swapped.errors);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(recorded.lock().unwrap().starts_with("PUT /good/a.png HTTP/1.1"));
}

//! Concurrent save safety for `UploadersConfig.json` with S3 and img.fish secrets kept in the secret store.

use sharex_core::paths::AppPaths;
use sharex_uploaders::config::UploadersConfig;
use sharex_uploaders::sys::{OsSecretError, OsSecrets};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct TestSecrets {
    entries: Mutex<BTreeMap<(String, String), String>>,
}

impl OsSecrets for TestSecrets {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, OsSecretError> {
        Ok(self.entries.lock().unwrap().get(&(service.to_string(), account.to_string())).cloned())
    }

    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), OsSecretError> {
        self.entries.lock().unwrap().insert((service.to_string(), account.to_string()), secret.to_string());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), OsSecretError> {
        self.entries.lock().unwrap().remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

fn store() -> Arc<TestSecrets> {
    static STORE: OnceLock<Arc<TestSecrets>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            let store = Arc::new(TestSecrets::default());
            sharex_uploaders::sys::set_test_secret_store(Some(store.clone()));
            store
        })
        .clone()
}

fn folder(label: &str) -> (AppPaths, PathBuf) {
    let _ = store();
    let dir = std::env::temp_dir().join(format!("sharex-uploaders-race-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let paths = AppPaths { personal_folder: dir.clone(), portable: false, sandbox: false };
    sharex_uploaders::legacy_secrets::set_up_secret_store(&paths);
    let file = dir.join("UploadersConfig.json");
    (paths, file)
}

#[test]
fn concurrent_edit_and_save_preserves_updated_s3_secret() {
    let (paths, file) = folder("s3-merge");
    let mut initial = UploadersConfig::default();
    initial.amazon_s3_settings.bucket = Some("shots".into());
    initial.amazon_s3_settings.secret_access_key = Some("secret-v1".into());
    initial.save(&file, None).unwrap();

    // App holds the v1 copy while CLI updates S3 secret to v2 on disk.
    let mut app_copy = UploadersConfig::load(&file, None);
    let mut cli_copy = UploadersConfig::load(&file, None);
    cli_copy.amazon_s3_settings.secret_access_key = Some("secret-v2".into());
    cli_copy.save(&file, None).unwrap();

    // App edits an unrelated field (img.fish file_id_length) and saves: v2 secret survives.
    app_copy.img_fish_settings.file_id_length = 16;
    app_copy.save(&file, None).unwrap();

    let reloaded = UploadersConfig::load(&file, None);
    assert_eq!(reloaded.amazon_s3_settings.secret_access_key.as_deref(), Some("secret-v2"));
    assert_eq!(reloaded.img_fish_settings.file_id_length, 16);
    assert_eq!(sharex_uploaders::legacy_secrets::refusal(&reloaded, "AmazonS3"), None);
    let _ = std::fs::remove_dir_all(&paths.personal_folder);
}

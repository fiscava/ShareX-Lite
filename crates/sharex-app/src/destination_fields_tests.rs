use super::*;
use crate::destination_pages::{self as pages, Section};
use serde_json::json;

#[test]
fn top_level_names_cover_lite_uploaders_config() {
    assert!(TOP_LEVEL_NAMES.contains(&"AmazonS3Settings"));
    assert!(TOP_LEVEL_NAMES.contains(&"ImgFishSettings"));
    assert!(TOP_LEVEL_NAMES.contains(&"ApplicationVersion"));
}

#[test]
fn every_page_editor_path_resolves_and_round_trips() {
    let mut config = UploadersConfig::default();
    let json = serde_json::to_value(&config).unwrap();
    for category in pages::CATEGORIES {
        for def in category.pages {
            for section in pages::sections(def) {
                let Section::Card { editors, .. } = section;
                for editor in editors {
                    let expected = at_value(&json, &editor.path).cloned().unwrap_or(Value::Null);
                    assert_eq!(get(&config, &editor.path), expected, "get mismatch on {} at {:?}", def.id, editor.path);
                    set(&mut config, &editor.path, expected.clone())
                        .unwrap_or_else(|e| panic!("set failed on {} at {:?}: {e}", def.id, editor.path));
                    assert_eq!(get(&config, &editor.path), expected);
                }
            }
        }
    }
}

#[test]
fn s3_and_imgfish_fields_read_and_write_directly() {
    let mut config = UploadersConfig::default();

    set(&mut config, &[Step::Key("AmazonS3Settings"), Step::Key("Bucket")], json!("my-bucket")).unwrap();
    assert_eq!(config.amazon_s3_settings.bucket.as_deref(), Some("my-bucket"));
    assert_eq!(get_text(&config, &[Step::Key("AmazonS3Settings"), Step::Key("Bucket")]), "my-bucket");

    set(&mut config, &[Step::Key("AmazonS3Settings"), Step::Key("UsePathStyle")], json!(true)).unwrap();
    assert!(config.amazon_s3_settings.use_path_style);
    assert!(get_bool(&config, &[Step::Key("AmazonS3Settings"), Step::Key("UsePathStyle")]));

    set(&mut config, &[Step::Key("AmazonS3Settings"), Step::Key("StorageClass")], json!("STANDARD_IA")).unwrap();
    assert_eq!(config.amazon_s3_settings.storage_class, AmazonS3StorageClass::STANDARD_IA);

    set(&mut config, &[Step::Key("AmazonS3Settings"), Step::Key("MultipartConcurrency")], json!(8)).unwrap();
    assert_eq!(config.amazon_s3_settings.multipart_concurrency, 8);
    assert_eq!(get_number(&config, &[Step::Key("AmazonS3Settings"), Step::Key("MultipartConcurrency")]), 8.0);

    set(&mut config, &[Step::Key("ImgFishSettings"), Step::Key("APIKey")], json!("fish-key")).unwrap();
    assert_eq!(config.img_fish_settings.api_key, "fish-key");
    set(&mut config, &[Step::Key("ImgFishSettings"), Step::Key("APIKey")], Value::Null).unwrap();
    assert_eq!(config.img_fish_settings.api_key, "");

    set(&mut config, &[Step::Key("ImgFishSettings"), Step::Key("FileIDLength")], json!(16)).unwrap();
    assert_eq!(config.img_fish_settings.file_id_length, 16);
}

#[test]
fn wrong_types_and_invalid_paths_are_rejected_without_mutating() {
    let mut config = UploadersConfig::default();
    config.amazon_s3_settings.bucket = Some("keep".into());
    config.img_fish_settings.file_id_length = 12;

    assert!(set(&mut config, &[], json!("x")).is_err());
    assert!(set(&mut config, &[Step::Key("AmazonS3Settings"), Step::Key("Bucket")], json!(42)).is_err());
    assert!(set(&mut config, &[Step::Key("ImgFishSettings"), Step::Key("FileIDLength")], json!("not-an-int")).is_err());
    assert!(set(&mut config, &[Step::Key("ImgFishSettings"), Step::Key("UnknownKey")], json!("x")).is_err());

    assert_eq!(config.amazon_s3_settings.bucket.as_deref(), Some("keep"));
    assert_eq!(config.img_fish_settings.file_id_length, 12);
}

#[test]
fn unknown_top_level_other_keys_remain_accessible() {
    let mut config = UploadersConfig::default();
    set(&mut config, &[Step::Key("LegacyKey")], json!("preserved")).unwrap();
    assert_eq!(get_text(&config, &[Step::Key("LegacyKey")]), "preserved");
}

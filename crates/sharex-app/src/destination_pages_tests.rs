use super::*;
use serde_json::json;

#[test]
fn categories_expose_only_amazon_s3_and_img_fish() {
    assert_eq!(CATEGORIES.len(), 1);
    assert_eq!(CATEGORIES[0].id, "file-uploaders");
    let ids: Vec<&str> = CATEGORIES[0].pages.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec!["amazon-s3", "img-fish"]);
}

#[test]
fn img_fish_page_has_api_key_and_file_id_length() {
    let (_, def) = page("img-fish").expect("img-fish page");
    let secs = sections(def);
    assert_eq!(secs.len(), 1);
    let Section::Card { editors, .. } = &secs[0];
    let names: Vec<&str> = editors.iter().map(|e| e.member.name).collect();
    assert_eq!(names, vec!["APIKey", "FileIDLength"]);
    assert!(is_secret(editors[0].member));
    assert!(!is_secret(editors[1].member));
    match editors[1].member.kind {
        Kind::Int { min, max } => assert_eq!((min, max), (8, 32)),
        other => panic!("expected Int(8..=32), got {other:?}"),
    }
}

#[test]
fn amazon_s3_page_skips_generic_section_and_has_form_schema() {
    let (_, def) = page("amazon-s3").expect("amazon-s3 page");
    assert!(sections(def).is_empty(), "amazon-s3 renders its own S3 cards");
    let (prefixes, schema) = uploader_form_schema("AmazonS3");
    assert!(prefixes.is_empty());
    let names: Vec<&str> = schema.iter().map(|m| m.name).collect();
    assert!(names.contains(&"AccessKeyID"));
    assert!(names.contains(&"SecretAccessKey"));
    assert!(names.contains(&"Bucket"));
    assert!(names.contains(&"StorageClass"));
    assert!(names.contains(&"MultipartConcurrency"));

    let (_, fish_schema) = uploader_form_schema("ImgFish");
    let fish_names: Vec<&str> = fish_schema.iter().map(|m| m.name).collect();
    assert_eq!(fish_names, vec!["APIKey", "FileIDLength"]);

    assert!(uploader_form_schema("Dropbox").1.is_empty());
}

#[test]
fn apply_s3_endpoint_sets_endpoint_and_region() {
    let mut config = UploadersConfig::default();
    let idx = sharex_uploaders::s3::S3_ENDPOINTS
        .iter()
        .position(|e| e.endpoint == "s3.ap-southeast-2.amazonaws.com")
        .unwrap();
    apply_s3_endpoint(&mut config, idx).unwrap();
    assert_eq!(config.amazon_s3_settings.endpoint.as_deref(), Some("s3.ap-southeast-2.amazonaws.com"));
    assert_eq!(config.amazon_s3_settings.region.as_deref(), Some("ap-southeast-2"));
    assert!(apply_s3_endpoint(&mut config, 9999).is_err());
}

#[test]
fn set_number_clamps_int_range() {
    let mut config = UploadersConfig::default();
    let path = [Step::Key("ImgFishSettings"), Step::Key("FileIDLength")];
    set_number(&mut config, Kind::Int { min: 8, max: 32 }, &path, 2.0).unwrap();
    assert_eq!(config.img_fish_settings.file_id_length, 8);
    set_number(&mut config, Kind::Int { min: 8, max: 32 }, &path, 99.0).unwrap();
    assert_eq!(config.img_fish_settings.file_id_length, 32);
    set_number(&mut config, Kind::Int { min: 8, max: 32 }, &path, 16.4).unwrap();
    assert_eq!(config.img_fish_settings.file_id_length, 16);
}

#[test]
fn protected_dpapi_prefix_rejected_off_dpapi_or_non_encrypted_fields() {
    let mut config = UploadersConfig::default();
    let secret_path = [Step::Key("AmazonS3Settings"), Step::Key("SecretAccessKey")];
    let bucket_path = [Step::Key("AmazonS3Settings"), Step::Key("Bucket")];
    assert!(set_with(&mut config, &secret_path, json!("$DPAPIEncrypted$abc"), false).is_err());
    assert!(set_with(&mut config, &bucket_path, json!("$DPAPIEncrypted$abc"), true).is_err());
    assert!(set_with(&mut config, &secret_path, json!("$DPAPIEncrypted$abc"), true).is_ok());
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(at(&json, &secret_path), Some(&json!("$DPAPIEncrypted$abc")));
}

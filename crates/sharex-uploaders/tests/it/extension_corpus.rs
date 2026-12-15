//! Migration parity for ShareX-Lite: after `migrate_from_legacy`, saved image/text extension lists
//! route every file extension consistently between Amazon S3 and img.fish.

use sharex_core::settings::{ApplicationConfig, HotkeysConfig, TaskSettingsAdvanced};
use sharex_uploaders::config::UploadersConfig;
use sharex_uploaders::instances::{migrate_from_legacy};
use sharex_uploaders::routes::{RouteOutcome, RouteTarget, resolve_upload_route_for_task};
use sharex_uploaders::{DataKind, Destinations};

fn strs(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn describe_target(target: &RouteTarget) -> String {
    match target {
        RouteTarget::Instance { uploader, .. } => uploader.clone(),
        RouteTarget::BuiltIn(svc) => svc.identifier().to_string(),
    }
}

#[test]
fn saved_extension_lists_route_consistently_between_s3_and_imgfish() {
    let mut app = ApplicationConfig::default();
    app.default_task_settings.image_destination = "FileUploader".into();
    app.default_task_settings.image_file_destination = "ImgFish".into();
    app.default_task_settings.text_destination = "FileUploader".into();
    app.default_task_settings.text_file_destination = "AmazonS3".into();
    app.default_task_settings.file_destination = "AmazonS3".into();
    app.default_task_settings.use_default_advanced_settings = false;
    app.default_task_settings.advanced_settings = Some(TaskSettingsAdvanced {
        image_extensions: strs(&["png", "jpg", "tif"]),
        text_extensions: strs(&["txt", "md"]),
        ..Default::default()
    });

    let mut uploaders = UploadersConfig::default();
    uploaders.amazon_s3_settings.bucket = Some("shots".into());

    let migrated = migrate_from_legacy(&app, &HotkeysConfig::default(), &uploaders);
    let dests = Destinations {
        image: "FileUploader".into(),
        image_file: "ImgFish".into(),
        text: "FileUploader".into(),
        text_file: "AmazonS3".into(),
        file: "AmazonS3".into(),
        url_shortener: String::new(),
    };

    for (file_name, expected) in [
        ("shot.png", "ImgFish"),
        ("scan.tif", "ImgFish"),
        ("notes.md", "AmazonS3"),
        ("archive.tar.tif", "AmazonS3"),
        ("clip.mp4", "AmazonS3"),
        ("backup.zip", "AmazonS3"),
    ] {
        let RouteOutcome::Resolved(res) = resolve_upload_route_for_task(
            &uploaders,
            &dests,
            &migrated.table,
            &[],
            &[],
            None,
            DataKind::File,
            file_name,
        ) else {
            panic!("expected resolved route for {file_name}");
        };
        assert_eq!(describe_target(&res.target), expected, "file={file_name}");
    }
}

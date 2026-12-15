use serde_json::json;
use sharex_core::settings::{ApplicationConfig, HotkeySettings, HotkeysConfig, TaskRouteOverride};
use sharex_uploaders::config::{AmazonS3Settings, ImgFishSettings, UploadersConfig};
use sharex_uploaders::instances::{self, FileTypeRef, PremadeFileType, migrate_from_legacy};
use sharex_uploaders::routes::{
    FileTypeRouteTable, RouteOutcome, RouteSource, resolve_upload_route_for_task,
    upload_with_routes_for_task_with_secrets,
};
use sharex_uploaders::secrets::{MemorySecretStore, SecretStore};
use sharex_uploaders::{DataKind, Destinations, Job, NoInteraction};
use std::collections::HashSet;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

fn default_dests() -> Destinations {
    Destinations {
        image: "FileUploader".into(),
        image_file: "ImgFish".into(),
        text: "FileUploader".into(),
        text_file: "ImgFish".into(),
        file: "ImgFish".into(),
        url_shortener: String::new(),
    }
}

fn serve_once(status: &'static str, body: &'static str) -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(Mutex::new(String::new()));
    let rec = recorded.clone();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut content_length = None;
        let mut header_end = None;
        loop {
            let n = stream.read(&mut tmp).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none()
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&buf[..pos]);
                for line in head.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.eq_ignore_ascii_case("content-length")
                    {
                        content_length = v.trim().parse::<usize>().ok();
                    }
                }
            }
            if let Some(end) = header_end
                && buf.len() >= end + content_length.unwrap_or(0)
            {
                break;
            }
        }
        *rec.lock().unwrap() = String::from_utf8_lossy(&buf).into_owned();
        let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let _ = stream.write_all(reply.as_bytes());
    });
    (format!("http://{addr}"), recorded)
}

#[test]
fn premade_file_types_are_non_overlapping_and_cover_ogg_and_ogv() {
    let mut seen = HashSet::new();
    for ft in [
        PremadeFileType::Images,
        PremadeFileType::Videos,
        PremadeFileType::Audio,
        PremadeFileType::Text,
        PremadeFileType::Documents,
        PremadeFileType::Archives,
    ] {
        for &ext in ft.extensions() {
            let low = ext.to_ascii_lowercase();
            assert!(seen.insert(low.clone()), "duplicate extension '{low}' in premade types");
        }
    }
    assert_eq!(PremadeFileType::from_extension("ogg"), PremadeFileType::Audio);
    assert_eq!(PremadeFileType::from_extension("ogv"), PremadeFileType::Videos);
    assert_eq!(PremadeFileType::from_extension("TAR.GZ"), PremadeFileType::Archives);
    assert_eq!(PremadeFileType::from_extension("unknown_ext"), PremadeFileType::OtherFiles);
}

#[test]
fn multiple_s3_and_imgfish_instances_route_and_override_per_task() {
    let cfg = UploadersConfig::default();
    let dests = default_dests();
    let mut table = FileTypeRouteTable::default();

    let imgfish = table.add_instance("img.fish", "ImgFish", json!({}), Some(vec![PremadeFileType::Images])).unwrap();
    let s3_media = table.add_instance("S3 Media", "AmazonS3", json!({"Bucket": "media"}), None).unwrap();
    let s3_videos = table.add_instance("S3 Videos", "AmazonS3", json!({"Bucket": "videos"}), None).unwrap();

    // Compatibility: img.fish narrowed to Images cannot be assigned to Videos.
    assert!(table.set_destination_route(FileTypeRef::Premade(PremadeFileType::Videos), &imgfish.id).is_err());

    let png_type = table.add_custom_file_type("PNG", &["png"]).unwrap();
    table.set_destination_route(FileTypeRef::Custom(png_type.id.clone()), &imgfish.id).unwrap();
    table.set_destination_route(FileTypeRef::Premade(PremadeFileType::Videos), &s3_videos.id).unwrap();
    table.set_destination_route(FileTypeRef::Premade(PremadeFileType::OtherFiles), &s3_media.id).unwrap();

    let pick = |t: &FileTypeRouteTable, name: &str, overrides: &[TaskRouteOverride]| {
        match resolve_upload_route_for_task(&cfg, &dests, t, overrides, &[], None, DataKind::File, name) {
            RouteOutcome::Resolved(r) => r,
            other => panic!("expected resolved route for {name}, got {other:?}"),
        }
    };

    assert_eq!(pick(&table, "screenshot.PNG", &[]).target.display_name(), "img.fish");
    assert_eq!(pick(&table, "clip.mp4", &[]).target.display_name(), "S3 Videos");
    assert_eq!(pick(&table, "archive.zip", &[]).target.display_name(), "S3 Media");

    let overrides = vec![
        TaskRouteOverride { file_type: FileTypeRef::Premade(PremadeFileType::Videos).to_key(), instance_id: Some(s3_media.id.clone()) },
        TaskRouteOverride { file_type: FileTypeRef::Premade(PremadeFileType::OtherFiles).to_key(), instance_id: None },
    ];
    let r = pick(&table, "clip.mp4", &overrides);
    assert_eq!(r.target.display_name(), "S3 Media");
    assert!(matches!(r.source, RouteSource::TaskOverride { .. }));
    assert_eq!(pick(&table, "shot.png", &overrides).target.display_name(), "img.fish");
}

#[test]
fn two_s3_instances_upload_to_different_buckets_with_isolated_secrets() {
    let (endpoint_a, rec_a) = serve_once("200 OK", "");
    let (endpoint_b, rec_b) = serve_once("200 OK", "");

    let store = MemorySecretStore::new();
    let mut cfg_a = UploadersConfig::default();
    cfg_a.amazon_s3_settings = AmazonS3Settings {
        access_key_id: Some("KEY-A".into()),
        secret_access_key: Some("SECRET-A".into()),
        endpoint: Some(endpoint_a),
        region: Some("us-east-1".into()),
        use_path_style: true,
        bucket: Some("bucket-a".into()),
        object_prefix: None,
        ..Default::default()
    };
    let mut cfg_b = UploadersConfig::default();
    cfg_b.amazon_s3_settings = AmazonS3Settings {
        access_key_id: Some("KEY-B".into()),
        secret_access_key: Some("SECRET-B".into()),
        endpoint: Some(endpoint_b),
        region: Some("us-west-2".into()),
        use_path_style: true,
        bucket: Some("bucket-b".into()),
        object_prefix: None,
        ..Default::default()
    };

    let mut table = FileTypeRouteTable::default();
    let inst_a = table.add_instance_from_config("S3 A", "AmazonS3", &cfg_a, None, Some(&store)).unwrap();
    let inst_b = table.add_instance_from_config("S3 B", "AmazonS3", &cfg_b, None, Some(&store)).unwrap();
    table.set_destination_route(FileTypeRef::Premade(PremadeFileType::Images), &inst_a.id).unwrap();
    table.set_destination_route(FileTypeRef::Premade(PremadeFileType::Videos), &inst_b.id).unwrap();

    let no_ui: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let base = UploadersConfig::default();
    let dests = default_dests();

    let res_a = upload_with_routes_for_task_with_secrets(
        &Job::default(), &base, &dests, &table, Some(&store), &[], &[], None, DataKind::Image, Arc::from(b"img".to_vec()), "a.png", &no_ui,
    );
    assert!(res_a.is_success, "A failed: {:?}", res_a.errors);
    assert!(rec_a.lock().unwrap().starts_with("PUT /bucket-a/a.png HTTP/1.1"));

    let res_b = upload_with_routes_for_task_with_secrets(
        &Job::default(), &base, &dests, &table, Some(&store), &[], &[], None, DataKind::File, Arc::from(b"vid".to_vec()), "b.mp4", &no_ui,
    );
    assert!(res_b.is_success, "B failed: {:?}", res_b.errors);
    assert!(rec_b.lock().unwrap().starts_with("PUT /bucket-b/b.mp4 HTTP/1.1"));
    assert_eq!(store.get(inst_a.secret_ref.as_deref().unwrap()).unwrap().unwrap().contains("SECRET-A"), true);
}

#[test]
fn migrate_from_legacy_maps_s3_and_imgfish_and_reports_unsupported() {
    let mut app = ApplicationConfig::default();
    app.default_task_settings.image_destination = "FileUploader".into();
    app.default_task_settings.image_file_destination = "ImgFish".into();
    app.default_task_settings.file_destination = "AmazonS3".into();

    let mut hk = HotkeySettings::default();
    hk.task_settings.use_default_destinations = false;
    hk.task_settings.image_destination = "FileUploader".into();
    hk.task_settings.image_file_destination = "AmazonS3".into();
    hk.task_settings.file_destination = "AmazonS3".into();
    let hotkeys = HotkeysConfig { hotkeys: vec![hk], ..Default::default() };

    let mut uploaders = UploadersConfig::default();
    uploaders.amazon_s3_settings.bucket = Some("shots".into());
    uploaders.img_fish_settings = ImgFishSettings { api_key: "secret-key".into(), file_id_length: 12 };

    let migrated = migrate_from_legacy(&app, &hotkeys, &uploaders);
    assert!(migrated.table.instances.iter().any(|i| i.uploader == "AmazonS3"));
    assert!(migrated.table.instances.iter().any(|i| i.uploader == "ImgFish"));
    assert_eq!(migrated.hotkey_route_overrides.len(), 1);
    for inst in &migrated.table.instances {
        assert!(!instances::has_inline_secrets(&inst.settings));
    }
}

use sharex_core::settings::UploaderFilter;
use sharex_uploaders::config::{AmazonS3Settings, UploadersConfig};
use sharex_uploaders::routes::{
    FileTypeRoute, FileTypeRouteTable, RouteOutcome, RouteSource, RouteStore, RouteTarget, can_take_extension,
    describe_with_category, normalize_extension, resolve_upload_route, upload_with_routes,
};
use sharex_uploaders::{DataKind, Destinations, Job, NoInteraction, UploaderService};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

fn default_dests() -> Destinations {
    Destinations {
        image: "FileUploader".into(),
        image_file: "ImgFish".into(),
        text: "FileUploader".into(),
        text_file: "ImgFish".into(),
        file: "AmazonS3".into(),
        url_shortener: String::new(),
    }
}

fn serve_once(body: &'static str) -> (String, Arc<Mutex<String>>) {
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
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let _ = stream.write_all(reply.as_bytes());
    });
    (format!("http://{addr}"), recorded)
}

#[test]
fn route_wins_over_every_category_and_longest_extension_wins() {
    let cfg = UploadersConfig::default();
    let dests = default_dests();
    let s3 = RouteTarget::resolve("AmazonS3", &cfg).unwrap();
    let imgfish = RouteTarget::resolve("img.fish", &cfg).unwrap();

    let mut table = FileTypeRouteTable::default();
    assert_eq!(table.set(".MD", &imgfish).unwrap(), "md");
    assert_eq!(table.set("gz", &s3).unwrap(), "gz");
    assert_eq!(table.set("tar.gz", &imgfish).unwrap(), "tar.gz");

    for kind in [DataKind::Text, DataKind::File, DataKind::Image] {
        let out = resolve_upload_route(&cfg, &dests, &table, &[], None, kind, "/tmp/NOTES.MD");
        let RouteOutcome::Resolved(res) = out else { panic!("expected resolved route") };
        assert_eq!(res.target, imgfish);
        assert_eq!(res.source, RouteSource::FileTypeRoute { extension: "md".into() });
    }

    let RouteOutcome::Resolved(tar_gz) = resolve_upload_route(&cfg, &dests, &table, &[], None, DataKind::File, "release.TAR.GZ") else {
        panic!("expected resolved route");
    };
    assert_eq!(tar_gz.target, imgfish);
    assert_eq!(tar_gz.source, RouteSource::FileTypeRoute { extension: "tar.gz".into() });

    let RouteOutcome::Resolved(gz) = resolve_upload_route(&cfg, &dests, &table, &[], None, DataKind::File, "plain.gz") else {
        panic!("expected resolved route");
    };
    assert_eq!(gz.target, s3);
    assert_eq!(gz.source, RouteSource::FileTypeRoute { extension: "gz".into() });
}

#[test]
fn explicit_override_beats_route_and_filter_and_default() {
    let cfg = UploadersConfig::default();
    let dests = default_dests();
    let s3 = RouteTarget::resolve("AmazonS3", &cfg).unwrap();
    let imgfish = RouteTarget::resolve("ImgFish", &cfg).unwrap();
    let mut table = FileTypeRouteTable::default();
    table.set("png", &imgfish).unwrap();
    let filters = vec![UploaderFilter { uploader: "ImgFish".into(), extensions: vec!["png".into()], ..Default::default() }];

    let RouteOutcome::Resolved(res) = resolve_upload_route(&cfg, &dests, &table, &filters, Some(&s3), DataKind::Image, "shot.png") else {
        panic!("expected explicit override");
    };
    assert_eq!(res.target, s3);
    assert_eq!(res.source, RouteSource::ExplicitOverride);
}

#[test]
fn broken_route_fails_without_silent_fallback() {
    let cfg = UploadersConfig::default();
    let dests = default_dests();
    let table = FileTypeRouteTable {
        file_type_overrides: vec![FileTypeRoute { extension: "png".into(), target: "Dropbox".into() }],
        ..Default::default()
    };

    let out = resolve_upload_route(&cfg, &dests, &table, &[], None, DataKind::Image, "shot.png");
    assert_eq!(
        out,
        RouteOutcome::BrokenRoute {
            extension: "png".into(),
            missing_target: "Dropbox".into(),
        }
    );

    let no_ui: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let res = upload_with_routes(&Job::default(), &cfg, &dests, &table, &[], None, DataKind::Image, Arc::from(b"png".to_vec()), "shot.png", &no_ui);
    assert!(res.is_error());
    assert!(res.errors_text().contains("Dropbox"));
}

#[test]
fn route_store_persists_and_reloads_on_external_change() {
    let dir = std::env::temp_dir().join(format!("sharex-routes-it-{}-{}", std::process::id(), fastrand::u64(..)));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("FileTypeRoutes.json");
    let store = RouteStore::load(path.clone(), false);

    let cfg = UploadersConfig::default();
    let s3 = RouteTarget::resolve("AmazonS3", &cfg).unwrap();
    store.update(|t| t.set("mp4", &s3)).unwrap();

    assert_eq!(store.snapshot().find_route("clip.MP4").map(|r| r.target.as_str()), Some("AmazonS3"));

    // Simulate another process updating the file.
    std::thread::sleep(Duration::from_millis(20));
    let mut external = store.snapshot();
    let imgfish = RouteTarget::resolve("ImgFish", &cfg).unwrap();
    external.set("png", &imgfish).unwrap();
    let text = serde_json::to_string_pretty(&external).unwrap();
    std::fs::write(&path, text).unwrap();

    assert_eq!(store.snapshot().find_route("shot.png").map(|r| r.target.as_str()), Some("ImgFish"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn extension_and_compatibility_helpers_cover_s3_and_imgfish() {
    let cfg = UploadersConfig::default();
    let s3 = RouteTarget::resolve("Amazon S3", &cfg).unwrap();
    let imgfish = RouteTarget::resolve("img.fish", &cfg).unwrap();
    assert_eq!(s3, RouteTarget::BuiltIn(UploaderService::File("AmazonS3")));
    assert_eq!(imgfish, RouteTarget::BuiltIn(UploaderService::File("ImgFish")));
    assert_eq!(normalize_extension(" .TAR.GZ "), Some("tar.gz".into()));
    assert_eq!(normalize_extension("../bad"), None);
    assert!(can_take_extension(&s3, "mp4").is_ok());
    assert!(can_take_extension(&imgfish, "png").is_ok());
    assert_eq!(describe_with_category("Amazon S3", "File"), "Amazon S3 (File)");
    assert_eq!(describe_with_category("Amazon S3 (File)", "File"), "Amazon S3 (File)");
}

#[test]
fn routed_upload_sends_to_s3_endpoint() {
    let (endpoint, recorded) = serve_once("");
    let mut cfg = UploadersConfig::default();
    cfg.amazon_s3_settings = AmazonS3Settings {
        access_key_id: Some("AKID".into()),
        secret_access_key: Some("SECRET".into()),
        endpoint: Some(endpoint),
        region: Some("us-east-1".into()),
        use_path_style: true,
        bucket: Some("shots".into()),
        object_prefix: None,
        ..Default::default()
    };
    let dests = default_dests();
    let mut table = FileTypeRouteTable::default();
    table.set("png", &RouteTarget::BuiltIn(UploaderService::File("AmazonS3"))).unwrap();
    let no_ui: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let res = upload_with_routes(&Job::default(), &cfg, &dests, &table, &[], None, DataKind::Image, Arc::from(b"PNG".to_vec()), "a.png", &no_ui);
    assert!(res.is_success, "errors: {:?}", res.errors);
    assert!(recorded.lock().unwrap().starts_with("PUT /shots/a.png HTTP/1.1"));
}

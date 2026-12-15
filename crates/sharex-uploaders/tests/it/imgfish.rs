//! Mock HTTP server tests for the img.fish uploader and ShareX-Lite destination dispatch.

use serde_json::{Value, json};
use sharex_uploaders::config::{ImgFishSettings, UploadersConfig};
use sharex_uploaders::{Job, NoInteraction, imgfish, upload_file_to};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
struct RecordedReq {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl RecordedReq {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

struct MockResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockResp {
    fn ok_json(v: Value) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: v.to_string().into_bytes(),
        }
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> RecordedReq {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).unwrap();
        assert!(n > 0, "unexpected EOF before headers");
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end - 4]);
    let mut lines = head.split("\r\n");
    let _first = lines.next().unwrap();
    let mut headers = Vec::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            let v = v.trim().to_string();
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.parse().unwrap_or(0);
            }
            headers.push((k, v));
        }
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).unwrap();
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);
    RecordedReq { headers, body }
}

fn spawn_server<F>(count: usize, handler: F) -> (String, Arc<Mutex<Vec<RecordedReq>>>, std::thread::JoinHandle<()>)
where
    F: Fn(usize, &RecordedReq) -> MockResp + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rec_clone = recorded.clone();
    let handle = std::thread::spawn(move || {
        for idx in 0..count {
            let (mut stream, _) = listener.accept().unwrap();
            let req = read_http_request(&mut stream);
            let resp = handler(idx, &req);
            rec_clone.lock().unwrap().push(req);
            let mut raw = format!("HTTP/1.1 {} OK\r\nContent-Length: {}\r\nConnection: close\r\n", resp.status, resp.body.len());
            for (k, v) in resp.headers {
                raw.push_str(&format!("{k}: {v}\r\n"));
            }
            raw.push_str("\r\n");
            stream.write_all(raw.as_bytes()).unwrap();
            stream.write_all(&resp.body).unwrap();
            let _ = stream.flush();
        }
    });
    (format!("http://127.0.0.1:{port}"), recorded, handle)
}

#[test]
fn imgfish_upload_and_error() {
    let (base, recorded, handle) = spawn_server(2, |idx, _| match idx {
        0 => MockResp::ok_json(json!({
            "link": "https://img.fish/abcdefgh",
            "destroy": "https://img.fish/del/xyz"
        })),
        _ => MockResp::ok_json(json!({ "error": "rate limited" })),
    });

    let job = Job::default();
    let settings = ImgFishSettings { api_key: "fish-key".into(), file_id_length: 12 };
    let res = imgfish::imgfish_at(&job, &settings, Arc::from(b"IMG".to_vec()), "cat.png", &base);
    assert!(res.is_success);
    assert_eq!(res.url, "https://img.fish/abcdefgh");
    assert_eq!(res.deletion_url, "https://img.fish/del/xyz");

    let err = imgfish::imgfish_at(&job, &settings, Arc::from(b"IMG".to_vec()), "cat.png", &base);
    assert!(!err.is_success);
    assert_eq!(err.errors, vec!["rate limited"]);

    // Invalid FileIDLength rejected before HTTP
    let invalid = ImgFishSettings { api_key: String::new(), file_id_length: 4 };
    let inv_res = imgfish::imgfish_at(&job, &invalid, Arc::from(b"IMG".to_vec()), "cat.png", &base);
    assert!(!inv_res.is_success);
    assert!(!inv_res.errors.is_empty());

    handle.join().unwrap();
    let reqs = recorded.lock().unwrap();
    assert_eq!(reqs[0].header("x-api-key"), Some("fish-key"));
    assert_eq!(reqs[0].header("accept"), Some("application/json"));
    assert!(reqs[0].body_str().contains("name=\"length\"\r\n\r\n12"));
}

#[test]
fn removed_uploaders_are_rejected_without_crashing() {
    let cfg = UploadersConfig::default();
    let job = Job::default();
    let no_ui: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    for removed in ["Dropbox", "Imgur", "FTP", "CustomFileUploader", "BackblazeB2"] {
        let res = upload_file_to(&job, &cfg, removed, Arc::from(b"x".to_vec()), "a.png", &no_ui);
        assert!(res.is_error(), "{removed} should fail cleanly");
        assert!(res.errors_text().contains(removed), "{}", res.errors_text());
    }
}

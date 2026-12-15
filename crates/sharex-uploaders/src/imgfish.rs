//! img.fish file uploader (`ShareX.UploadersLib/FileUploaders/ImgFish.cs`).

use crate::config::{ImgFishSettings, UploadersConfig};
use crate::http::{self, Body, Job, Method, Multipart};
use crate::invalid_config;
use crate::result::UploadResult;
use serde_json::Value;
use sharex_l10n::{tr, uploaders as s};
use std::sync::Arc;

pub const IMGFISH_UPLOAD_URL: &str = "https://img.fish/up";

#[allow(clippy::too_many_arguments)]
fn send_file(
    job: &Job,
    result: &mut UploadResult,
    url: &str,
    headers: &[(String, String)],
    form_name: &str,
    file_name: &str,
    data: Arc<[u8]>,
    args: Vec<(String, String)>,
) -> bool {
    let body = Body::Multipart(Multipart::new(args).file(form_name, file_name, data));
    match http::request(job, &mut result.errors, Method::Post, url, headers, body) {
        Some(r) => {
            result.is_success = result.record_response(r);
            result.is_success
        }
        None => false,
    }
}

fn json_str_ci<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for &k in keys {
        if let Some(s) = v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            return Some(s);
        }
    }
    None
}

pub fn imgfish(job: &Job, config: &UploadersConfig, data: Arc<[u8]>, file_name: &str) -> UploadResult {
    imgfish_at(job, &config.img_fish_settings, data, file_name, IMGFISH_UPLOAD_URL)
}

pub fn imgfish_at(
    job: &Job,
    settings: &ImgFishSettings,
    data: Arc<[u8]>,
    file_name: &str,
    upload_url: &str,
) -> UploadResult {
    let mut result = UploadResult::default();
    if !(ImgFishSettings::MIN_FILE_ID_LENGTH..=ImgFishSettings::MAX_FILE_ID_LENGTH).contains(&settings.file_id_length) {
        result.errors.push(invalid_config(sharex_core::destinations::FILE_DESTINATIONS.describe("ImgFish")));
        return result;
    }
    let args = vec![("length".to_string(), settings.file_id_length.to_string())];
    let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
    if !settings.api_key.trim().is_empty() {
        headers.push(("x-api-key".to_string(), settings.api_key.clone()));
    }
    if !send_file(job, &mut result, upload_url, &headers, "file", file_name, data, args) {
        return result;
    }
    match serde_json::from_str::<Value>(&result.response) {
        Ok(v) => {
            if let Some(err) = json_str_ci(&v, &["error"]) {
                result.errors.push(err.to_string());
                result.is_success = false;
            } else if let Some(link) = json_str_ci(&v, &["link"]) {
                result.url = link.to_string();
                if let Some(destroy) = json_str_ci(&v, &["destroy"]) {
                    result.deletion_url = destroy.to_string();
                }
            } else {
                result.errors.push(tr(s::Common_Unknown_error).into());
                result.is_success = false;
            }
        }
        Err(_) => {
            result.errors.push(tr(s::Common_Unknown_error).into());
            result.is_success = false;
        }
    }
    result
}

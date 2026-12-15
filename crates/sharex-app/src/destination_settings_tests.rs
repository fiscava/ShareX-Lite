use super::*;

#[test]
fn escape_closes_open_combo_unless_blocked() {
    assert!(should_close_combo_on_escape("escape", false, true));
    assert!(!should_close_combo_on_escape("escape", true, true));
    assert!(!should_close_combo_on_escape("escape", false, false));
    assert!(!should_close_combo_on_escape("enter", false, true));
}

#[test]
fn s3_enable_rules_follow_settings_flags() {
    let mut s = sharex_uploaders::config::AmazonS3Settings::default();
    assert!(!s3_custom_domain_enabled(&s));
    s.use_custom_cname = true;
    assert!(s3_custom_domain_enabled(&s));

    s.use_multipart_upload = false;
    assert!(!s3_multipart_concurrency_enabled(&s));
    s.use_multipart_upload = true;
    assert!(s3_multipart_concurrency_enabled(&s));
}

#[test]
fn s3_endpoint_selection_initializes_once_and_updates_explicitly() {
    let mut ui = DestinationUiState::default();
    let sydney = sharex_uploaders::s3::S3_ENDPOINTS
        .iter()
        .position(|e| e.endpoint == "s3.ap-southeast-2.amazonaws.com")
        .unwrap();
    assert_eq!(ui.s3_endpoint_selected("s3.ap-southeast-2.amazonaws.com"), Some(sydney));
    // Manual edits keep the cached combo selection until explicitly updated.
    assert_eq!(ui.s3_endpoint_selected("custom.endpoint.example"), Some(sydney));
    ui.set_s3_endpoint_selected(Some(0));
    assert_eq!(ui.s3_endpoint_selected("custom.endpoint.example"), Some(0));
    ui.close();
    assert_eq!(ui.s3_endpoint_selected("unknown.example"), None);
}

#[test]
fn first_page_of_category_redirects_to_amazon_s3() {
    assert_eq!(first_page_of("file-uploaders"), "amazon-s3");
    assert_eq!(first_page_of("img-fish"), "img-fish");
}

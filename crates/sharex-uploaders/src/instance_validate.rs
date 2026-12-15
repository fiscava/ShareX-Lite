//! Pre-flight checks of destination instances (R008 §3.3): an upload to an instance whose settings are missing or
//! invalid must stop before any bytes are sent, name the instance, and offer a picker.

use crate::config::UploadersConfig;
use crate::instance_secrets::try_apply_instance_to_config_with_secrets;
use crate::invalid_config;
use crate::routes::{FileTypeRouteTable, RouteTarget};
use crate::secrets::SecretStore;

fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

fn opt_blank(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(blank)
}

/// Checks that the settings `uploader` needs are present in `config` (`IUploaderService.CheckConfig`).
pub fn validate_uploader_config(uploader: &str, config: &UploadersConfig) -> Result<(), String> {
    let ok = match uploader {
        "AmazonS3" => {
            let s = &config.amazon_s3_settings;
            !opt_blank(&s.access_key_id)
                && !opt_blank(&s.secret_access_key)
                && !opt_blank(&s.bucket)
                && (!opt_blank(&s.endpoint) || !opt_blank(&s.region))
        }
        // Legacy `ImgFish.CheckConfig` only checks the file ID length; the API key is optional.
        "ImgFish" => (8..=32).contains(&config.img_fish_settings.file_id_length),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        let name = crate::UploaderService::from_identifier(uploader)
            .map(|s| s.service_name())
            .unwrap_or(uploader);
        Err(invalid_config(name))
    }
}

/// Checks a resolved target before an upload sends anything. Instances are applied with their stored secrets.
pub fn validate_target_config(
    config: &UploadersConfig,
    routes: &FileTypeRouteTable,
    secret_store: Option<&dyn SecretStore>,
    target: &RouteTarget,
) -> Result<(), String> {
    match target {
        RouteTarget::BuiltIn(svc) => validate_uploader_config(svc.identifier(), config),
        RouteTarget::Instance { id, name, uploader } => {
            let inst = routes
                .instance_by_id(id)
                .ok_or_else(|| format!("Destination instance '{name}' ({id}) was removed."))?;
            let applied = try_apply_instance_to_config_with_secrets(config, inst, secret_store)?;
            validate_uploader_config(uploader, &applied)
                .map_err(|e| format!("Destination instance '{name}': {e}"))
        }
    }
}

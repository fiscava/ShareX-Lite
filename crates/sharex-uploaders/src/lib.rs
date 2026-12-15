//! ShareX-Lite uploaders: Amazon S3 and img.fish, plus the shared HTTP, proxy, routing,
//! configuration, and secret storage modules.
//!
//! Uploads block; run them on a background thread. Progress and cancellation go through [`Job`].

pub mod config;
pub mod crypto;
pub mod emoji;
pub mod http;
pub mod imgfish;
pub mod instance_secrets;
pub mod instance_validate;
pub mod instances;
pub mod interaction;
pub mod legacy_secrets;
mod proxy_auth;
mod proxy_relay;
pub mod result;
pub mod routes;
pub mod s3;
pub mod secrets;
pub mod sys;
pub mod system_proxy;
pub mod url;

pub use config::{UploadersConfig, edit_uploaders_config};
pub use http::{Job, Progress, ProxySettings};
pub use instances::{
    CustomFileType, DestinationInstance, DestinationRoute, FileTypeRef, MigrationReport, MigrationResult,
    PremadeFileType, migrate_from_legacy,
};
pub use interaction::{InstancePickerOption, InstancePickerPrompt, Interaction, NoInteraction};
pub use result::UploadResult;
pub use routes::{
    FileTypeRoute, FileTypeRouteTable, RouteOutcome, RouteResolution, RouteSource, RouteStore, RouteTarget,
    RoutedUpload, resolve_upload_route, resolve_upload_route_for_task, upload_resolved_with_secrets,
    upload_routed_for_task_with_secrets, upload_with_routes, upload_with_routes_for_task,
    upload_with_routes_for_task_with_secrets,
};
pub use secrets::{FileSecretStore, MemorySecretStore, PlatformSecretStore, SecretError, SecretStore};

use sharex_core::destinations::{FILE_DESTINATIONS, IMAGE_DESTINATIONS, TEXT_DESTINATIONS};
use sharex_core::settings::UploaderFilter;
use sharex_l10n::tr;
use std::sync::Arc;

/// `GetInvalidConfigResult`.
pub fn invalid_config(service: &str) -> String {
    tr(sharex_l10n::main::WorkerTask_GetInvalidConfigResult__0__configuration_is_invalid_or_missing__Please_check__Destination_settings__window_to_configure_it_)
        .replace("{0}", service)
}

/// Where to upload, from the task settings.
#[derive(Clone, Debug)]
pub struct Destinations {
    pub image: String,
    pub image_file: String,
    pub text: String,
    pub text_file: String,
    pub file: String,
    pub url_shortener: String,
}

/// What is uploaded (`EDataType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataKind {
    Image,
    Text,
    File,
}

/// A concrete generic upload service (`IGenericUploaderService` in `UploaderFactory.AllGenericUploaderServices`),
/// resolved by its enum `ServiceIdentifier` for `UploaderFilter`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploaderService {
    Image(&'static str),
    Text(&'static str),
    File(&'static str),
}

impl UploaderService {
    /// Resolves a `ServiceIdentifier` (`UploaderFilter.GetUploaderService`), matching case-insensitively
    /// across image, text and file uploader services.
    pub fn from_identifier(identifier: &str) -> Option<Self> {
        if identifier.is_empty() {
            return None;
        }
        if let Some(name) = IMAGE_DESTINATIONS
            .names()
            .find(|n| *n != "FileUploader" && n.eq_ignore_ascii_case(identifier))
        {
            return Some(Self::Image(name));
        }
        if let Some(name) = TEXT_DESTINATIONS
            .names()
            .find(|n| *n != "FileUploader" && n.eq_ignore_ascii_case(identifier))
        {
            return Some(Self::Text(name));
        }
        if let Some(name) = FILE_DESTINATIONS.names().find(|n| n.eq_ignore_ascii_case(identifier)) {
            return Some(Self::File(name));
        }
        None
    }

    /// Canonical enum identifier (`IUploaderService.ServiceIdentifier`).
    pub fn identifier(self) -> &'static str {
        match self {
            Self::Image(n) | Self::Text(n) | Self::File(n) => n,
        }
    }

    /// Localized display name (`IUploaderService.ServiceName`).
    pub fn service_name(self) -> &'static str {
        match self {
            Self::Image(n) => IMAGE_DESTINATIONS.describe(n),
            Self::Text(n) => TEXT_DESTINATIONS.describe(n),
            Self::File(n) => FILE_DESTINATIONS.describe(n),
        }
    }

    /// All generic uploader services, for settings UIs.
    pub fn all() -> Vec<Self> {
        IMAGE_DESTINATIONS
            .names()
            .filter(|n| *n != "FileUploader")
            .map(Self::Image)
            .chain(TEXT_DESTINATIONS.names().filter(|n| *n != "FileUploader").map(Self::Text))
            .chain(FILE_DESTINATIONS.names().map(Self::File))
            .collect()
    }
}

/// Evaluates `TaskSettingsUpload.UploaderFilters` against `file_name` (`WorkerTask.CheckUploadFilters`).
pub fn match_filter(filters: &[UploaderFilter], file_name: &str) -> Option<UploaderService> {
    if file_name.is_empty() {
        return None;
    }
    let filter = filters.iter().find(|f| f.is_valid_filter(file_name))?;
    UploaderService::from_identifier(&filter.uploader)
}

/// The display name of the uploader that handles a kind of data (`ServiceName`), for errors and history.
pub fn host_name(destinations: &Destinations, kind: DataKind) -> String {
    match kind {
        DataKind::Image if destinations.image != "FileUploader" => {
            if IMAGE_DESTINATIONS.names().any(|n| n == destinations.image) {
                IMAGE_DESTINATIONS.describe(&destinations.image).into()
            } else {
                destinations.image.clone()
            }
        }
        DataKind::Image => describe_file_destination(&destinations.image_file),
        DataKind::Text if destinations.text != "FileUploader" => {
            if TEXT_DESTINATIONS.names().any(|n| n == destinations.text) {
                TEXT_DESTINATIONS.describe(&destinations.text).into()
            } else {
                destinations.text.clone()
            }
        }
        DataKind::Text => describe_file_destination(&destinations.text_file),
        DataKind::File => describe_file_destination(&destinations.file),
    }
}

fn describe_file_destination(name: &str) -> String {
    if FILE_DESTINATIONS.names().any(|n| n == name) {
        FILE_DESTINATIONS.describe(name).into()
    } else {
        name.to_string()
    }
}

/// The display name of the uploader that handles `file_name`, applying `UploaderFilters` first.
pub fn host_name_for(destinations: &Destinations, filters: &[UploaderFilter], kind: DataKind, file_name: &str) -> String {
    match match_filter(filters, file_name) {
        Some(service) => service.service_name().into(),
        None => host_name(destinations, kind),
    }
}

fn not_available(name: &str) -> UploadResult {
    UploadResult::error(format!("{name}: this uploader is not available in ShareX-Lite."))
}

/// Uploads with a file uploader (`FileDestination`).
pub fn upload_file_to(
    job: &Job,
    config: &UploadersConfig,
    destination: &str,
    data: Arc<[u8]>,
    file_name: &str,
    interaction: &Arc<dyn Interaction>,
) -> UploadResult {
    upload_file_to_kind(job, config, destination, DataKind::File, data, file_name, interaction)
}

/// [`upload_file_to`] for data of `kind`.
pub fn upload_file_to_kind(
    job: &Job,
    config: &UploadersConfig,
    destination: &str,
    _kind: DataKind,
    data: Arc<[u8]>,
    file_name: &str,
    _interaction: &Arc<dyn Interaction>,
) -> UploadResult {
    if let Some(refused) = legacy_secrets::refuse(config, destination) {
        return refused;
    }
    match destination {
        "AmazonS3" => s3::upload(job, config, data, file_name),
        "ImgFish" => imgfish::imgfish(job, config, data, file_name),
        other => not_available(other),
    }
}

/// Uploads directly to a resolved [`UploaderService`] (`WorkerTask.UploadData`).
pub fn upload_to_service(
    job: &Job,
    config: &UploadersConfig,
    service: UploaderService,
    data: Arc<[u8]>,
    file_name: &str,
    interaction: &Arc<dyn Interaction>,
) -> UploadResult {
    match service {
        UploaderService::File(dest) => upload_file_to(job, config, dest, data, file_name, interaction),
        UploaderService::Image(other) | UploaderService::Text(other) => not_available(other),
    }
}

/// Uploads data of a kind with the destinations of the task (`WorkerTask.UploadImage`, `UploadText`, `UploadFile`).
pub fn upload(
    job: &Job,
    config: &UploadersConfig,
    destinations: &Destinations,
    kind: DataKind,
    data: Arc<[u8]>,
    file_name: &str,
    interaction: &Arc<dyn Interaction>,
) -> UploadResult {
    upload_with_filters(job, config, destinations, &[], kind, data, file_name, interaction)
}

/// Uploads data of a kind, checking `UploaderFilters` before falling back to `destinations` (`WorkerTask.DoUpload`).
#[allow(clippy::too_many_arguments)]
pub fn upload_with_filters(
    job: &Job,
    config: &UploadersConfig,
    destinations: &Destinations,
    filters: &[UploaderFilter],
    kind: DataKind,
    data: Arc<[u8]>,
    file_name: &str,
    interaction: &Arc<dyn Interaction>,
) -> UploadResult {
    let (mut result, host) = if let Some(service) = match_filter(filters, file_name) {
        (upload_to_service(job, config, service, data, file_name, interaction), service.service_name().to_string())
    } else {
        let res = match kind {
            DataKind::Image => match destinations.image.as_str() {
                "FileUploader" => upload_file_to_kind(job, config, &destinations.image_file, kind, data, file_name, interaction),
                other => not_available(other),
            },
            DataKind::Text => match destinations.text.as_str() {
                "FileUploader" => upload_file_to_kind(job, config, &destinations.text_file, kind, data, file_name, interaction),
                other => not_available(other),
            },
            DataKind::File => upload_file_to_kind(job, config, &destinations.file, kind, data, file_name, interaction),
        };
        (res, host_name(destinations, kind))
    };
    if result.is_error() && result.error_title.is_empty() {
        result.error_title = format!("{host} error");
    }
    result
}

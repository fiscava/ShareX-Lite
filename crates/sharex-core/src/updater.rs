//! A/B slot self-updater and release checker for ShareX-Lite.
//!
//! Layout under `<personal_folder>/updater/`:
//! - `slots.json` — active slot (`A` or `B`), staged slot + version, rollback skiplist, and boot counter.
//! - `slots/a/` and `slots/b/` — isolated binary slots so upgrades never overwrite the running binary in place.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/fiscava/ShareX-Lite/releases/latest";
pub const GITHUB_RELEASES_PAGE: &str = "https://github.com/fiscava/ShareX-Lite/releases";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Slot {
    #[default]
    A,
    B,
}

impl Slot {
    pub fn inactive(self) -> Self {
        match self {
            Slot::A => Slot::B,
            Slot::B => Slot::A,
        }
    }

    pub fn dir_name(self) -> &'static str {
        match self {
            Slot::A => "a",
            Slot::B => "b",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Slot::A => "Slot A",
            Slot::B => "Slot B",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Restarting,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub current_version: String,
    pub active_slot: Slot,
    pub staged_slot: Option<Slot>,
    pub available: Option<ReleaseInfo>,
    pub staged_version: Option<String>,
    pub message: Option<String>,
    pub progress: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlotManifest {
    pub active_slot: Slot,
    pub active_version: String,
    pub staged_slot: Option<Slot>,
    pub staged_version: Option<String>,
    pub staged_binary: Option<PathBuf>,
    pub skiplist: Vec<String>,
    pub pending_boot_attempts: u8,
    pub updated_at_unix: u64,
}

impl SlotManifest {
    pub fn new(current_version: &str) -> Self {
        Self {
            active_slot: Slot::A,
            active_version: current_version.to_owned(),
            staged_slot: None,
            staged_version: None,
            staged_binary: None,
            skiplist: Vec::new(),
            pending_boot_attempts: 0,
            updated_at_unix: now_unix(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SlotStore {
    root: PathBuf,
    current_version: String,
}

impl SlotStore {
    pub fn new(personal_folder: &Path, current_version: impl Into<String>) -> Self {
        Self {
            root: personal_folder.join("updater"),
            current_version: current_version.into(),
        }
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join("slots.json")
    }

    pub fn slot_dir(&self, slot: Slot) -> PathBuf {
        self.root.join("slots").join(slot.dir_name())
    }

    pub fn load_manifest(&self) -> SlotManifest {
        let path = self.manifest_path();
        if let Ok(bytes) = fs::read(&path)
            && let Ok(mut m) = serde_json::from_slice::<SlotManifest>(&bytes)
        {
            if m.active_version.is_empty() {
                m.active_version = self.current_version.clone();
            }
            return m;
        }
        SlotManifest::new(&self.current_version)
    }

    pub fn save_manifest(&self, manifest: &SlotManifest) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|e| format!("create updater dir: {e}"))?;
        let path = self.manifest_path();
        let tmp = self.root.join("slots.json.tmp");
        let bytes =
            serde_json::to_vec_pretty(manifest).map_err(|e| format!("serialize manifest: {e}"))?;
        fs::write(&tmp, bytes).map_err(|e| format!("write tmp manifest: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| format!("commit manifest: {e}"))?;
        Ok(())
    }

    /// Stage a payload into the inactive A/B slot atomically.
    pub fn stage_payload(&self, version: &str, payload: &[u8]) -> Result<SlotManifest, String> {
        let mut manifest = self.load_manifest();
        if manifest.skiplist.iter().any(|v| v == version) {
            return Err(format!(
                "version {version} is on the rollback skiplist and will not be re-staged"
            ));
        }
        let target_slot = manifest.active_slot.inactive();
        let dir = self.slot_dir(target_slot);
        fs::create_dir_all(&dir).map_err(|e| format!("create slot dir: {e}"))?;
        let bin_name = if cfg!(windows) {
            "ShareX-Lite.exe"
        } else {
            "sharex-nsh"
        };
        let target_bin = dir.join(bin_name);
        let tmp_bin = dir.join(format!("{bin_name}.part"));
        fs::write(&tmp_bin, payload).map_err(|e| format!("write staged payload: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp_bin, fs::Permissions::from_mode(0o755));
        }
        fs::rename(&tmp_bin, &target_bin).map_err(|e| format!("commit staged payload: {e}"))?;

        manifest.staged_slot = Some(target_slot);
        manifest.staged_version = Some(version.to_owned());
        manifest.staged_binary = Some(target_bin);
        manifest.updated_at_unix = now_unix();
        self.save_manifest(&manifest)?;
        Ok(manifest)
    }

    /// Stage a local preview into the inactive A/B slot (without modifying the running binary)
    /// so the Restart transition and slot promotion can be exercised safely.
    pub fn stage_preview(&self, preview_version: &str) -> Result<SlotManifest, String> {
        let mut manifest = self.load_manifest();
        let target_slot = manifest.active_slot.inactive();
        let dir = self.slot_dir(target_slot);
        fs::create_dir_all(&dir).map_err(|e| format!("create preview slot dir: {e}"))?;
        let marker = dir.join("preview.txt");
        let _ = fs::write(&marker, format!("preview={preview_version}\n"));
        manifest.staged_slot = Some(target_slot);
        manifest.staged_version = Some(preview_version.to_owned());
        manifest.staged_binary = std::env::current_exe().ok();
        manifest.updated_at_unix = now_unix();
        self.save_manifest(&manifest)?;
        Ok(manifest)
    }

    /// Flip the active slot pointer to the staged slot and arm boot-health verification.
    pub fn promote_staged(&self) -> Result<(SlotManifest, Option<PathBuf>), String> {
        let mut manifest = self.load_manifest();
        let target = manifest
            .staged_slot
            .ok_or_else(|| "no staged update to promote".to_owned())?;
        let version = manifest
            .staged_version
            .clone()
            .unwrap_or_else(|| self.current_version.clone());
        let binary = manifest.staged_binary.clone();

        manifest.active_slot = target;
        manifest.active_version = version;
        manifest.staged_slot = None;
        manifest.staged_version = None;
        manifest.pending_boot_attempts = 1;
        manifest.updated_at_unix = now_unix();
        self.save_manifest(&manifest)?;
        Ok((manifest, binary))
    }

    /// Called after startup succeeds: clears pending boot counter.
    pub fn mark_boot_healthy(&self) -> Result<SlotManifest, String> {
        let mut manifest = self.load_manifest();
        if manifest.pending_boot_attempts > 0 {
            manifest.pending_boot_attempts = 0;
            manifest.updated_at_unix = now_unix();
            self.save_manifest(&manifest)?;
        }
        Ok(manifest)
    }

    /// Roll back to the opposite slot and add the bad version to the skiplist.
    pub fn rollback(&self, bad_version: &str) -> Result<SlotManifest, String> {
        let mut manifest = self.load_manifest();
        manifest.active_slot = manifest.active_slot.inactive();
        manifest.pending_boot_attempts = 0;
        if !manifest.skiplist.iter().any(|v| v == bad_version) {
            manifest.skiplist.push(bad_version.to_owned());
        }
        manifest.updated_at_unix = now_unix();
        self.save_manifest(&manifest)?;
        Ok(manifest)
    }

    pub fn initial_status(&self) -> UpdateStatus {
        let m = self.load_manifest();
        let has_staged = m.staged_slot.is_some() && m.staged_version.is_some();
        UpdateStatus {
            phase: if has_staged {
                UpdatePhase::Ready
            } else {
                UpdatePhase::Idle
            },
            current_version: self.current_version.clone(),
            active_slot: m.active_slot,
            staged_slot: m.staged_slot,
            available: None,
            staged_version: m.staged_version,
            message: if has_staged {
                Some("Update staged — ready to restart".to_owned())
            } else {
                None
            },
            progress: if has_staged { 100 } else { 0 },
        }
    }
}

/// Compare semantic versions `a` and `b` (ignoring leading `v` and `-prerelease` suffix).
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    parse_semver(candidate) > parse_semver(current)
}

fn parse_semver(s: &str) -> (u64, u64, u64) {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut parts = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Parse a GitHub `/releases/latest` JSON payload into [`ReleaseInfo`].
pub fn parse_github_release(json_body: &str) -> Result<ReleaseInfo, String> {
    let val: serde_json::Value =
        serde_json::from_str(json_body).map_err(|e| format!("invalid release JSON: {e}"))?;
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "release JSON missing tag_name".to_owned())?
        .to_owned();
    let version = tag.trim_start_matches(['v', 'V']).to_owned();
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or(GITHUB_RELEASES_PAGE)
        .to_owned();
    let notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();

    let os_hint = std::env::consts::OS;
    let arch_hint = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };

    let mut asset_name = None;
    let mut asset_url = None;
    if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let lower = name.to_ascii_lowercase();
            let matches_os = match os_hint {
                "linux" => lower.contains("linux") || lower.ends_with(".appimage") || lower.ends_with(".tar.gz"),
                "macos" => lower.contains("macos") || lower.contains("darwin") || lower.ends_with(".dmg"),
                "windows" => lower.contains("windows") || lower.contains("win") || lower.ends_with(".exe") || lower.ends_with(".zip"),
                _ => false,
            };
            let matches_arch = lower.contains(arch_hint)
                || lower.contains(std::env::consts::ARCH)
                || !lower.contains("arm64") && arch_hint == "x64";
            if matches_os && matches_arch && !url.is_empty() {
                asset_name = Some(name.to_owned());
                asset_url = Some(url.to_owned());
                break;
            }
        }
    }

    Ok(ReleaseInfo {
        version,
        tag_name: tag,
        html_url,
        asset_name,
        asset_url,
        notes,
    })
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_and_release_parsing() {
        assert!(is_newer_version("v0.2.2", "0.2.1"));
        assert!(is_newer_version("0.3.0", "0.2.9"));
        assert!(!is_newer_version("v0.2.1", "0.2.1"));
        assert!(!is_newer_version("0.1.9", "0.2.1"));

        let sample = r#"{
            "tag_name": "v0.3.0",
            "html_url": "https://github.com/fiscava/ShareX-Lite/releases/tag/v0.3.0",
            "body": "A/B updater and prism shutter effect",
            "assets": [
                {
                    "name": "ShareX-Lite-linux-x86_64.tar.gz",
                    "browser_download_url": "https://example.com/ShareX-Lite-linux-x86_64.tar.gz"
                },
                {
                    "name": "ShareX-Lite-windows-arm64.zip",
                    "browser_download_url": "https://example.com/ShareX-Lite-windows-arm64.zip"
                }
            ]
        }"#;
        let rel = parse_github_release(sample).expect("parse release");
        assert_eq!(rel.version, "0.3.0");
        assert_eq!(rel.tag_name, "v0.3.0");
    }

    #[test]
    fn ab_slot_stage_promote_and_rollback_skiplist() {
        let dir = std::env::temp_dir().join(format!(
            "sharex-lite-updater-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let store = SlotStore::new(&dir, "0.2.1");

        let m0 = store.load_manifest();
        assert_eq!(m0.active_slot, Slot::A);

        let m1 = store.stage_payload("0.2.2", b"fake-binary").expect("stage");
        assert_eq!(m1.staged_slot, Some(Slot::B));
        assert_eq!(m1.staged_version.as_deref(), Some("0.2.2"));

        let (m2, bin) = store.promote_staged().expect("promote");
        assert_eq!(m2.active_slot, Slot::B);
        assert_eq!(m2.pending_boot_attempts, 1);
        assert!(bin.is_some());

        let m3 = store.mark_boot_healthy().expect("healthy");
        assert_eq!(m3.pending_boot_attempts, 0);

        let m4 = store.rollback("0.2.2").expect("rollback");
        assert_eq!(m4.active_slot, Slot::A);
        assert!(m4.skiplist.contains(&"0.2.2".to_owned()));
        assert!(store.stage_payload("0.2.2", b"again").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}

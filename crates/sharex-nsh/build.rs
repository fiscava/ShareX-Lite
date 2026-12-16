//! Captures exact dependency and compiler versions from `Cargo.lock` and `rustc` at build time
//! so the About window always reflects the shipped build without manual updates.

use std::path::Path;
use std::process::Command;

fn main() {
    let lock_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock_path.display());

    let lock = std::fs::read_to_string(&lock_path).unwrap_or_default();

    let (nsh_ver, nsh_src) = package_info(&lock, "nsh-core");
    let nsh_rev = nsh_src
        .as_deref()
        .and_then(|s| s.split('#').nth(1))
        .map(|h| &h[..h.len().min(8)])
        .unwrap_or("unknown");

    println!("cargo:rustc-env=SHAREX_NSH_VERSION={}", nsh_ver.unwrap_or_else(|| "unknown".into()));
    println!("cargo:rustc-env=SHAREX_NSH_REV={nsh_rev}");

    for (pkg, env_key) in [
        ("image", "SHAREX_DEP_IMAGE"),
        ("tiny-skia", "SHAREX_DEP_TINY_SKIA"),
        ("resvg", "SHAREX_DEP_RESVG"),
        ("xcap", "SHAREX_DEP_XCAP"),
        ("rusqlite", "SHAREX_DEP_RUSQLITE"),
        ("ureq", "SHAREX_DEP_UREQ"),
    ] {
        let ver = package_info(&lock, pkg).0.unwrap_or_else(|| "unknown".into());
        println!("cargo:rustc-env={env_key}={ver}");
    }

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let rustc_ver = Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=SHAREX_RUSTC_VERSION={rustc_ver}");
}

fn package_info(lock: &str, name: &str) -> (Option<String>, Option<String>) {
    let target = format!("name = \"{name}\"");
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line.trim() == target {
            let mut version = None;
            let mut source = None;
            for next in lines.by_ref() {
                let next = next.trim();
                if next.is_empty() || next == "[[package]]" {
                    break;
                }
                if let Some(v) = next.strip_prefix("version = \"") {
                    version = Some(v.trim_end_matches('"').to_owned());
                } else if let Some(s) = next.strip_prefix("source = \"") {
                    source = Some(s.trim_end_matches('"').to_owned());
                }
            }
            return (version, source);
        }
    }
    (None, None)
}

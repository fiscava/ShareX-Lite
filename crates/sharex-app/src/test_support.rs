//! Helpers shared by the unit tests.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// A new, empty folder under the system temp folder for one test, unique to this process and call
/// (`sharex-test-<label>-<pid>-<n>`).
pub(crate) fn temp_dir(label: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("sharex-test-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A file of the C# app's sources under `legacy/` (the path relative to it), read at run time so the build never needs
/// that folder. The repository does not track `legacy/`; `scripts/fetch-legacy.sh` puts it next to the workspace.
/// `None` (the test skips) when it is not there, unless `SHAREX_REQUIRE_LEGACY` is set (CI sets it where it fetches
/// `legacy/`), so a missing folder cannot pass for a passing test there.
pub(crate) fn legacy_source(path: &str) -> Option<String> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../legacy").join(path);
    match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(e) if std::env::var_os("SHAREX_REQUIRE_LEGACY").is_some() => panic!("{}: {e}", file.display()),
        Err(_) => {
            eprintln!("SKIPPED: no legacy/{path} (run scripts/fetch-legacy.sh)");
            None
        }
    }
}

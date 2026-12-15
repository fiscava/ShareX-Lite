//! Proves the Native Shell crates the product builds are the KovaForge fork's copy, not the crates.io
//! one (the `grow-together` rule: a patch the product does not build is not a fix).

use std::path::Path;

/// The fork and the commit the product pins.
const FORK: &str = "github.com/KovaForge/nsh.git";
const PIN: &str = "e41af5300bb72cd0c862c2b25a0a4c492adefb1b";

/// The Native Shell crates that must come from the fork.
const FORKED: [&str; 5] = [
    "nsh-core",
    "nsh-base",
    "nsh-platform-linux",
    "nsh-platform-macos",
    "nsh-platform-windows",
];

fn lock_text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// The `source` line of the package `name` in the lockfile.
fn source_of(lock: &str, name: &str) -> Option<String> {
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line.trim() == format!("name = \"{name}\"") {
            for next in lines.by_ref() {
                let next = next.trim();
                if let Some(rest) = next.strip_prefix("source = \"") {
                    return Some(rest.trim_end_matches('"').to_owned());
                }
                if next == "version = ..." || next.starts_with("version = ") {
                    continue;
                }
                if next.is_empty() {
                    break;
                }
            }
        }
    }
    None
}

#[test]
fn native_shell_crates_come_from_the_pinned_fork_commit() {
    let lock = lock_text();
    for name in FORKED {
        let source = source_of(&lock, name).unwrap_or_else(|| panic!("{name} is not in Cargo.lock"));
        assert!(
            source.contains(FORK),
            "{name} builds from {source}, not from the {FORK} fork"
        );
        assert!(
            source.contains(PIN),
            "{name} builds from {source}, not from the pinned commit {PIN}"
        );
    }
}

#[test]
fn the_lockfile_does_not_drift_to_another_revision() {
    let lock = lock_text();
    let revisions: Vec<&str> = lock
        .lines()
        .filter(|line| line.contains(FORK))
        .map(|line| {
            let after = line.split("rev=").nth(1).unwrap_or_default();
            after.split('#').next().unwrap_or_default()
        })
        .collect();
    assert!(!revisions.is_empty(), "the lockfile has no {FORK} entry");
    for rev in revisions {
        assert_eq!(rev, PIN, "the lockfile points at {rev}, not at the pinned commit {PIN}");
    }
}

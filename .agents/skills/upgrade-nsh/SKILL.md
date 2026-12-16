---
name: upgrade-nsh
description: Upgrade ShareX-Lite and the ShareX/nsh fork to a new upstream longbridge/nsh release, drop upstreamed fork patches, adopt newly added NSH controls/APIs to replace local workarounds, verify tests and About window metadata, and update CHANGELOG.md. Use when a new longbridge/nsh version is released or when asked to bump NSH.
---

# Upgrade Native Shell (NSH)

Repeatable workflow for moving `ShareX/nsh` (`sharex-lite`) and `fiscava/ShareX-Lite` (`main`) onto a new `longbridge/nsh` release tag while following the `grow-together` rules in `AGENTS.md`.

## 1. Sync both repositories

1. In `ShareX-Lite`:
   - Check `git status -sb`, `git branch -vv`, and `git remote -v`.
   - Sync with `origin/main` (`git pull --no-rebase --ff-only origin main`; if local commits exist, merge with `--no-rebase`). Never force-push or auto-stash.
2. In the local `ShareX/nsh` checkout (e.g. `../ShareX/nsh` or `C:\Users\famil\Work\ShareX\nsh`):
   - Confirm branch `sharex-lite` tracks `origin/sharex-lite` and pull cleanly.
   - Ensure `upstream` remote points to `https://github.com/longbridge/nsh.git`, then run `git fetch --all --tags`.
   - Identify the current base tag from `PATCHES.md` and the latest release tag (`git tag --sort=-v:refname`).

## 2. Audit what changed upstream

From the `ShareX/nsh` checkout, compare `<old-tag>..<new-tag>`:

1. **Check upstreamed fork patches**: read `PATCHES.md` and verify whether any patch's upstream PR commit is now an ancestor of `<new-tag>` (`git merge-base --is-ancestor <sha> <new-tag>`). Plan to drop every merged patch.
2. **Inspect new `nsh-base` controls and `nsh-core` / platform APIs**:
   - `git diff <old-tag>..<new-tag> -- crates/nsh-base/src/lib.rs`
   - `git log --oneline <old-tag>..<new-tag> -- crates/nsh-base/src/ crates/nsh-core/src/element/desktop.rs crates/nsh-platform-windows/src/ crates/nsh-platform-linux/src/ crates/nsh-platform-macos/src/`
3. Note any breaking API changes that affect `PATCHES.md` watch-list items (such as `CanvasImage {` literals, `Drawing` wrapper types, or `window.rs` open paths).

## 3. Merge `<new-tag>` into `ShareX/nsh` (`sharex-lite`)

Never rebase/force-push `sharex-lite`; merge `<new-tag>` cleanly:

1. Run `git merge --no-commit --no-ff <new-tag>`.
2. Resolve conflicts:
   - For dropped/upstreamed patches, take upstream (`git checkout --theirs <file>`).
   - For files carrying both a dropped patch and an active fork patch, keep only the active `FORK PATCH` hunks.
   - Set `[workspace.package] version` in `Cargo.toml` to `<X.Y.Z>+kovaforge.1`.
   - Take upstream lockfiles (`Cargo.lock`, `crates/gpui/Cargo.lock`) and let `cargo check` refresh them for the new version suffix.
3. Audit watch-list items across the whole repo (including test files):
   - e.g. `git grep -n "CanvasImage {" crates/` to ensure every literal initializes `data: None`.
4. Update `PATCHES.md`:
   - Update `Base:` to `<new-tag>` and add `<X.Y.Z>+kovaforge.1` to the version suffix line.
   - Mark dropped patches as merged upstream (with commit/PR link).
5. Verify in `ShareX/nsh`:
   - Run `cargo check -p nsh-core -p nsh-base -p nsh-platform-<host-os>`.
   - Run fork patch tests (e.g. `cargo test -p nsh-core --lib painter_image` and `cargo test -p nsh-core --lib a_canvas_keeps_the_pixels_of_an_in_memory_image_under_a_grant`).
6. Commit on `sharex-lite` (no `Co-Authored-By` or AI mentions), push `origin sharex-lite`, and capture the full 40-character commit hash (`git rev-parse HEAD`).

## 4. Pin the new fork commit in `ShareX-Lite`

1. Update root `Cargo.toml`:
   - Bump `nsh-core`, `nsh-base`, `nsh-platform-linux`, `nsh-platform-macos`, and `nsh-platform-windows` versions in `[workspace.dependencies]` to `<X.Y.Z>`.
   - Update all 5 `[patch.crates-io]` `rev` entries (and the comment above them) to the new full 40-char commit hash. Never pin a branch name.
2. Update `PIN` in `crates/sharex-nsh/tests/fork_pin.rs` to the same full commit hash.
3. Update `about_window::tests::build_time_dependency_versions_are_populated` in `crates/sharex-nsh/src/about_window.rs` if it asserts the minor version prefix (`starts_with("<X.Y.Z>")`).
4. Run `cargo check -p sharex-nsh` and `cargo test -p sharex-nsh --test fork_pin` to refresh `Cargo.lock` and verify the pin.
5. Commit the pin upgrade as one logical commit:
   `build(nsh): upgrade fork pin to <X.Y.Z>+kovaforge.1`

## 5. Adopt new controls and retire local workarounds

1. Audit `crates/sharex-nsh/src/` (especially `ui.rs`, `settings_window.rs`, `editor.rs`, `main_window.rs`, `region.rs`, `about_window.rs`) for hand-rolled controls or limited workarounds that `<new-tag>` now provides natively in `nsh-base` or `nsh-core`.
2. Re-implement those areas with the native controls cleanly.
3. Verify the About window (`crates/sharex-nsh/build.rs` + `about_window.rs`) still surfaces the new NSH version, commit hash, and dependency versions accurately.
4. Commit UI control upgrades as separate logical commits (`feat(nsh): ...`).

## 6. Final verification, changelog, and reporting

1. If a running `sharex` binary locks the output file on Windows, stop only the process matching this checkout's target path (never touch an installed `C:\Program Files\ShareX\sharex.exe`).
2. On Windows ARM64, ensure `C:\Program Files\LLVM\bin` is on `PATH` so `ring` can find `clang`.
3. Run incremental verification (never run `cargo clean`, never pass `--target-dir`, and never set `CARGO_TARGET_DIR`):
   - `cargo test -p sharex-nsh`
   - `cargo build`
   - `cargo check --workspace`
4. Update `CHANGELOG.md` under `## Unreleased` in plain, user-friendly language covering the NSH version bump, any dropped patches, and any user-visible UI control improvements.
5. Commit all remaining changes on `main` using Conventional Commits 1.0.0 (no `Co-Authored-By` or AI mentions).
6. In the final summary, list:
   - The new `ShareX/nsh` version and full pinned commit hash.
   - Any fork patches dropped or adjusted.
   - What upstream `vX.Y.Z` features/controls were adopted.
   - Which platforms (Linux, Windows, macOS) were built/tested and which were not.

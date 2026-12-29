---
name: publish-release
description: Publish a requested ShareX-Lite release from fiscava/ShareX-Lite: update CHANGELOG.md, bump Cargo.toml version, tag vX.Y.Z, monitor CI, verify ShareX-Lite release assets, and apply channel policy. Local builds or packaging do not authorize publishing.
---

# ShareX-Lite Publish Release

Use this skill only when explicitly asked to publish a ShareX-Lite release. Local builds or packaging requests do not authorize bumping versions, pushing tags, or publishing GitHub releases.

Release asset names, titles, and release-body format are documented in [references/artifact-naming.md](references/artifact-naming.md).

> [!NOTE]
> `.github/workflows/build.yml` (`name: Release`) builds, mechanically verifies unpacked bundle contents (executables, icons/PNG logos, bundled DLLs/dylibs, license files including `FFmpeg_license.txt`, and matching version strings), and packages Windows, macOS ARM64 (on hosted `macos-latest`, ad-hoc signed unless Apple Developer secrets are configured, passing `API_KEYS: ${{ secrets.API_KEYS }}`), and Linux release assets on `v*` tags (matching `--workflow Release` by default) with explicit short artifact retention (`3` days for unsigned Windows handoff builds, `7` days for packaged artifacts). `.github/workflows/rust.yml` keeps day-to-day hosted macOS CI optional (`continue-on-error: true`). For manual dispatch testing without publishing a GitHub release, run `build.yml` with `dry_run=true`.

## Overview

Run the release sequence in strict order. Write the changelog section in `CHANGELOG.md` **before** passing `--assume-changelog-done` to `run-release-sequence.sh`; the script refuses to bump or tag until `CHANGELOG.md` contains the `vX.Y.Z` section.

One clear owner "ship it" (with any known-issue disclosure already stated) covers the full prepare, tag, watch, verify, and publish loop without re-prompting unless a new defect or unexpected risk appears.

1. **Step 1: Maintenance & git safety:** Verify HEAD is not detached, checkout is on the release branch (`main` by default), working tree is clean (refuses dirty trees unless `--auto-commit` is passed), fetch tags from `origin`, and fast-forward pull (`git pull --ff-only`).
2. **Step 2: Changelog (`CHANGELOG.md`):**
   - Resolve the target release version (`Cargo.toml` `[workspace.package] version` + `--bump auto|x|y|z`, `--version X.Y.Z`, or `--no-bump`). Under [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/#specification), `--bump auto` infers `x` (major) on `!` or uppercase `BREAKING CHANGE:` / `BREAKING-CHANGE:`, `y` (minor) on `feat`, and `z` (patch) otherwise.
   - Insert `## [ShareX-Lite X.Y.Z](https://github.com/fiscava/ShareX-Lite/releases/tag/vX.Y.Z) - YYYY-MM-DD` into `CHANGELOG.md` (override with `--changelog-path`).
   - `run-release-sequence.sh` checks `CHANGELOG.md` for `ShareX-Lite X.Y.Z` / `vX.Y.Z` and aborts if missing (pass `--skip-changelog` only for an explicit bypass).
3. **Step 3: Lock target SHA, storage check, pre-checks, manual gate notice, bump, and tag:**
   - **Lock exact 40-char commit SHA:** `run-release-sequence.sh` runs `git fetch --tags` immediately before pre-checks, locks the exact 40-char `HEAD` SHA (validating `--expected-sha <40-hex>` if passed and confirming `origin/main` has not moved ahead), and re-verifies before tagging, aborting on any unexpected local or remote drift.
   - **Pre-tag Actions artifact storage check:** Query active non-expired Actions artifacts across `fiscava/ShareX-Lite` and `ShareX` private repos via `gh api` before tagging (aborting if private org storage hits `--storage-limit-mb`, default `450` MiB; bypass only with `--skip-storage-check`).
   - **Early Windows portable dry-run (UI, hotkey, or tray changes):** Before tagging a release that changes UI, hotkeys, or tray behavior, run one Windows dry-run portable build on `SHAREX-NB1` (`packaging/windows/package-windows.ps1 -Arch x64 -SkipSetup`) and smoke-test the extracted portable folder.
   - **Build & test pre-check:** Run `cargo test --workspace --lib --tests --bins --locked --profile ci`, `cargo check --release -p sharex -p sharex-trigger --locked`, and `python3 scripts/third-party-notices.py --check` (skip with `--skip-precheck`).
   - **Upfront manual gate warning:** Before tagging, surface that `windows-package` deploys to the protected GitHub Environment `windows-signing` and requires Mike's manual approval click in GitHub Actions ~20 minutes after tag push.
   - **Bump, commit, and tag (`bump-version-commit-tag.sh`):** Update `[workspace.package] version = "X.Y.Z"` in root `Cargo.toml`, sync `Cargo.lock`, verify `vX.Y.Z` does not already exist locally or remotely, commit with `chore(release): vX.Y.Z`, push `main`, and create + push annotated tag `vX.Y.Z`.
4. **Step 4: Monitor tag workflow (`--monitor`), hosted macOS outage retries, and wedged sibling-job recovery:**
   - Locate the tag-triggered run for `vX.Y.Z` and poll every 120 seconds (`--monitor-interval`) until completion.
   - **Hosted macOS runner outage retries:** If the run fails strictly because a hosted macOS job hit a transient GitHub runner acquisition outage (the run's own conclusion is not `cancelled`, no non-macOS job failed/cancelled/timed out, and every bad macOS job had no runner assigned or zero steps executed with zero failed steps), `run-release-sequence.sh` automatically waits `--macos-retry-backoff` seconds (default `60`), runs `gh run rerun <run-id> --failed`, waits for the run attempt to advance, and retries until macOS succeeds (capped only if `--max-macos-retries` > `0`).
   - **Wedged runner sibling-job rule:** Compare sibling jobs on the same runner type (for example `Windows package (arm64)` vs `Windows package (x64)` on `windows-latest`). If one architecture's packaging job sits on `actions/checkout` or startup for >10 minutes (`--wedged-timeout-min`) while its sibling on the same runner type finishes in <2 minutes (excluding `waiting` environment-approval states), cancel and rerun that single job immediately (`gh run cancel` once no healthy peer job is actively running, then `gh run rerun <run-id> --job <job-id>`) instead of waiting 30 minutes (capped by `--max-wedged-reruns`, default `2`).
5. **Step 5: Failure recovery:**
   - On a non-retryable workflow failure (any Windows/Linux failure, manual cancellation, or real macOS build/test/packaging failure), `run-release-sequence.sh` downloads the first failing job's log to `release-run-<run-id>-job-<job-id>.log` and exits non-zero.
   - Fix the root cause in code or workflow, commit and push the fix, and retry with the **next patch version** (`--bump z`). Never reuse a failed tag.
6. **Step 6: Verify release assets & release body:**
   - Wait for GitHub release `vX.Y.Z` (`--release-wait 30` minutes).
   - Verify all expected `ShareX-Lite-X.Y.Z-*` assets for the requested target set (`--assets all|windows|windows-x64|linux|macos`, default `all`).
   - Ensure the release title is `ShareX-Lite X.Y.Z` and the body contains the changelog link, the ad-hoc/unsigned macOS signing note (whenever macOS builds are ad-hoc signed), and the sorted `| File | SHA256 |` checksum table.
7. **Step 7: Apply release channel policy:**
   - `fiscava/ShareX-Lite` -> **Release / latest** for a stable tag `vX.Y.Z` (`--prerelease=false --latest`).
   - A tag that names a pre-release (`vX.Y.Z-rc1`, `vX.Y.Z-alpha2`, `vX.Y.Z-beta1`) -> **Pre-release** (`--prerelease --latest=false`).
   - Override with `--set-prerelease` or `--no-prerelease`. Publishes draft releases (`--draft=false`) unless `--keep-draft` is passed.

## Windows Dry-Run & Live Upgrade Checklist

- **Before tagging UI, hotkey, or tray changes:** Run one Windows dry-run portable build on `SHAREX-NB1` (`pwsh -File packaging/windows/package-windows.ps1 -Arch x64 -SkipSetup`), extract the resulting portable zip to a throwaway folder, and smoke-test launch, tray icon, and hotkeys before pushing a release tag.
- **During live Windows upgrades:** Before overwriting binaries or launching the newly installed/extracted `sharex.exe`, ask the existing `sharex.exe` to exit cleanly, wait for a short grace timeout (5 to 10 seconds), verify no target `sharex.exe` process remains running, force-stop any lingering process (`Stop-Process -Force` or `taskkill /F /IM sharex.exe`), and only then launch the upgraded binary.

## Primary Command

From the `ShareX-Lite` repository root, after adding the release entry to `CHANGELOG.md` and committing pending work:

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh \
  --assume-changelog-done \
  --monitor \
  --bump auto \
  --yes
```

Explicit version (e.g. initial `v0.1.0`):

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh \
  --assume-changelog-done \
  --monitor \
  --version 0.1.0 \
  --yes
```

Dry-run preview (makes no edits, commits, tags, or GitHub pushes):

```bash
./.agents/skills/publish-release/scripts/run-release-sequence.sh \
  --skip-maintenance \
  --skip-changelog \
  --skip-precheck \
  --version 0.1.0 \
  --dry-run \
  --yes
```

## Useful Flags

- `--bump <auto|x|y|z|major|minor|patch>` / `--version <X.Y.Z>` / `--no-bump`: choose how the release version is determined from root `Cargo.toml`.
- `--branch <name>`: required branch name (default: `main`).
- `--repo <owner/name>` / `--push-remote <name>`: override GitHub target repo (resolved from `origin` URL by default) and git push remote (`origin`).
- `--assume-changelog-done` / `--skip-changelog` / `--changelog-path <path>` / `--no-changelog-push`: control changelog verification.
- `--skip-maintenance` / `--auto-commit`: skip git pull/fetch prep, or auto-commit pending tree changes before pulling.
- `--expected-sha <40-hex>`: assert `HEAD` matches this exact 40-char commit SHA when locking before pre-checks.
- `--skip-storage-check` / `--storage-org <org>` / `--storage-limit-mb <mb>`: control or bypass the pre-tag Actions artifact storage check across the target repo and private org repos (default org `ShareX`, limit `450` MiB).
- `--skip-precheck`: skip `cargo test`, `cargo check --release`, and `third-party-notices.py --check` before bumping.
- `--monitor` / `--monitor-interval <sec>` / `--macos-retry-backoff <sec>` / `--max-macos-retries <n>` / `--wedged-timeout-min <min>` / `--max-wedged-reruns <n>` / `--release-wait <min>` / `--workflow <name>`: control tag-workflow polling, hosted macOS runner outage retries (default 60s backoff, unlimited retries), wedged sibling-job recovery (default 10 min threshold, max 2 reruns), and release wait timeout.
- `--assets <all|windows|windows-x64|linux|macos>`: select which asset matrix to require.
- `--set-prerelease` / `--no-prerelease` / `--keep-draft`: override channel policy or leave the release as a draft.
- `--no-tag` / `--no-push` / `--allow-empty` / `--dry-run` / `--yes`: partial or preview execution.

## Guardrails

- Never run `publish-release` unless the user explicitly asked to publish a release. One explicit owner "ship it" covers the full release loop once started.
- Never modify dependency versions in `Cargo.toml`: `bump-version-commit-tag.sh` updates only `[workspace.package] version`.
- Never use bare `gh repo view` without `--repo` to infer the target repository; `resolve-github-repo.sh` resolves from the `origin` remote URL first.
- Abort on detached HEAD, unexpected commit drift after locking the 40-char SHA, non-`X.Y.Z` versions, private Actions storage limit breaches, or existing local/remote `vX.Y.Z` tags.
- Report the final version, locked commit hash, branch/tag push status, workflow run URL, release URL, verified asset count, and release channel.

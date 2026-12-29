---
name: publish-release
description: Publish a requested ShareX-Lite release from fiscava/ShareX-Lite: update CHANGELOG.md, bump Cargo.toml version, tag vX.Y.Z, monitor CI, verify ShareX-Lite release assets, and apply channel policy. Local builds or packaging do not authorize publishing.
---

# ShareX-Lite Publish Release

Use this skill only when explicitly asked to publish a ShareX-Lite release. Local builds or packaging requests do not authorize bumping versions, pushing tags, or publishing GitHub releases.

Release asset names, titles, and release-body format are documented in [references/artifact-naming.md](references/artifact-naming.md).

> [!NOTE]
> `.github/workflows/build.yml` (`name: Release`) builds and packages Windows and Linux release assets on `v*` tags (matching `--workflow Release` by default). macOS ARM64 packages are built in private `ShareX/macos-builder` (`sharex-lite-macos.yml`) and attached to the draft release with `scripts/upload-macos-release-assets.sh` before publishing. For manual dispatch testing without publishing a GitHub release, run `build.yml` with `dry_run=true`.

## Overview

Run the release sequence in strict order. Write the changelog section in `CHANGELOG.md` **before** passing `--assume-changelog-done` to `run-release-sequence.sh`; the script refuses to bump or tag until `CHANGELOG.md` contains the `vX.Y.Z` section.

1. **Step 1 — Maintenance & git safety:** Verify HEAD is not detached, checkout is on the release branch (`main` by default), working tree is clean (refuses dirty trees unless `--auto-commit` is passed), fetch tags from `origin`, and fast-forward pull (`git pull --ff-only`).
2. **Step 2 — Changelog (`CHANGELOG.md`):**
   - Resolve the target release version (`Cargo.toml` `[workspace.package] version` + `--bump auto|x|y|z`, `--version X.Y.Z`, or `--no-bump`). Under [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/#specification), `--bump auto` infers `x` (major) on `!` or uppercase `BREAKING CHANGE:` / `BREAKING-CHANGE:`, `y` (minor) on `feat`, and `z` (patch) otherwise.
   - Insert `## [ShareX-Lite X.Y.Z](https://github.com/fiscava/ShareX-Lite/releases/tag/vX.Y.Z) - YYYY-MM-DD` into `CHANGELOG.md` (override with `--changelog-path`).
   - `run-release-sequence.sh` checks `CHANGELOG.md` for `ShareX-Lite X.Y.Z` / `vX.Y.Z` and aborts if missing (pass `--skip-changelog` only for an explicit bypass).
3. **Step 3 — Build pre-check, version bump, commit, and tag (`bump-version-commit-tag.sh`):**
   - Run pre-checks (`cargo test --workspace --lib --tests --bins --locked --profile ci`, `cargo check --release -p sharex -p sharex-trigger --locked`, and `python3 scripts/third-party-notices.py --check`, skip with `--skip-precheck`).
   - Update `[workspace.package] version = "X.Y.Z"` in root `Cargo.toml` and sync `Cargo.lock`.
   - Verify `vX.Y.Z` does not already exist locally or on the push remote.
   - Commit `Cargo.toml`, `Cargo.lock` (and `CHANGELOG.md` if modified) with `chore(release): vX.Y.Z`, push `main`, and create + push annotated tag `vX.Y.Z`.
4. **Step 4 — Monitor tag workflow (`--monitor`):**
   - Locate the tag-triggered run for `vX.Y.Z` and poll every 120 seconds (`--monitor-interval`) until completion.
5. **Step 5 — Failure recovery:**
   - On workflow failure, `run-release-sequence.sh` downloads the first failing job's log to `release-run-<run-id>-job-<job-id>.log`.
   - Fix the root cause in code or workflow, commit and push the fix, and retry with the **next patch version** (`--bump z`). Never reuse a failed tag.
6. **Step 6 — Verify release assets & release body:**
   - Wait for GitHub release `vX.Y.Z` (`--release-wait 30` minutes).
   - Verify all expected `ShareX-Lite-X.Y.Z-*` assets for the requested target set (`--assets all|windows|windows-x64|linux|macos`, default `all`).
   - Ensure the release title is `ShareX-Lite X.Y.Z` and the body contains the changelog link and sorted `| File | SHA256 |` checksum table.
7. **Step 7 — Apply release channel policy:**
   - `fiscava/ShareX-Lite` → **Release / latest** for a stable tag `vX.Y.Z` (`--prerelease=false --latest`).
   - A tag that names a pre-release (`vX.Y.Z-rc1`, `vX.Y.Z-alpha2`, `vX.Y.Z-beta1`) → **Pre-release** (`--prerelease --latest=false`).
   - Override with `--set-prerelease` or `--no-prerelease`. Publishes draft releases (`--draft=false`) unless `--keep-draft` is passed.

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
- `--skip-precheck`: skip `cargo test`, `cargo check --release`, and `third-party-notices.py --check` before bumping.
- `--monitor` / `--monitor-interval <sec>` / `--release-wait <min>` / `--workflow <name>`: control tag-workflow polling and release wait timeout.
- `--assets <all|windows|windows-x64|linux|macos>`: select which asset matrix to require.
- `--set-prerelease` / `--no-prerelease` / `--keep-draft`: override channel policy or leave the release as a draft.
- `--no-tag` / `--no-push` / `--allow-empty` / `--dry-run` / `--yes`: partial or preview execution.

## Guardrails

- Never run `publish-release` unless the user explicitly asked to publish a release.
- Never modify dependency versions in `Cargo.toml` — `bump-version-commit-tag.sh` updates only `[workspace.package] version`.
- Never use bare `gh repo view` without `--repo` to infer the target repository; `resolve-github-repo.sh` resolves from the `origin` remote URL first.
- Abort on detached HEAD, non-`X.Y.Z` versions, or existing local/remote `vX.Y.Z` tags.
- Report the final version, commit hash, branch/tag push status, workflow run URL, release URL, verified asset count, and release channel.

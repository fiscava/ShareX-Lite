# AGENTS.md

## Start every session

In each checkout, check `git status -sb`, `git branch -vv` and `git remote -v`. Confirm you are on `main` and check its upstream (`origin/main`).

Pull with `git pull --no-rebase --ff-only origin main` before starting work. Check that the second count in `git rev-list --left-right --count HEAD...@{upstream}` is zero. If another writer is active, tracking is unclear or the pull fails, preserve local work and resolve the problem before editing. Never auto-stash, reset or force a pull.

## Development

- ShareX-Lite is English-only. Do not translate UI strings into other language files; keep user-visible text in English (`crates/sharex-l10n/locales/*/en.yml` while catalogs remain, or plain English strings).
- Commit your changes automatically on `main` when a task is done; don't wait to be asked. Keep each commit to one logical change.
- Keep `CHANGELOG.md` updated in plain, user-friendly language whenever a task adds or changes user-visible behavior or fixes a noticeable bug.
- Commit messages follow Conventional Commits 1.0.0: `<type>[optional scope][!]: <description>`, for example `feat(region): add layer-shell overlay surface` or `fix(uploaders): respect Retry-After header`. Put issue references in footers (`Fixes: #123`, `Refs: #123`), not in the header. Do not add `Co-Authored-By` trailers or AI mentions.
- Never force-push to any branch (including `--force-with-lease`).
- When a task is complete, verify with an incremental `cargo build` and `cargo check --workspace` across all target platforms you are touching (never run `cargo clean`, never pass `--target-dir`, and never set `CARGO_TARGET_DIR`). If a running `sharex` binary locks the output file (for example on Windows), stop only the process matching this checkout's target path.

## Native Shell: grow together with the fork

ShareX-Lite follows the [grow-together](https://github.com/BriarForge/skills/tree/main/grow-together) skill for Native Shell (`longbridge/nsh`). Load it before touching anything NSH does.

- A limitation, bug or slow path whose cause is inside NSH is fixed in the fork, [ShareX/nsh](https://github.com/ShareX/nsh) branch `sharex-lite`, not worked around in `crates/sharex-nsh`. One fix per commit with tests, `FORK PATCH: #<issue>` comments in upstream files, and a row in the fork's `PATCHES.md`.
- Move the `[patch.crates-io]` pin in the root `Cargo.toml` to the new full commit hash in the same round. Never pin a branch name.
- Build and run the result on Linux, Windows (`ssh sharex-nb1`) and macOS (LSM `lsm-default` VM via `lsm shell` / `lsm`), and say which you did not.
- A fix for a genuine NSH limitation that others can use goes upstream once it is fully tested: a PR to `longbridge/nsh` from a `ShareX/nsh` branch cut from upstream main, with a test that fails without the fix. ShareX org rules apply to those commits and PRs: McoreD only, no `Co-Authored-By` or AI mentions.

# AGENTS.md

## Start every session

In each checkout, check `git status -sb`, `git branch -vv` and `git remote -v`. Confirm you are on `main` and check its upstream (`origin/main`).

Pull with `git pull --no-rebase --ff-only origin main` before starting work. Check that the second count in `git rev-list --left-right --count HEAD...@{upstream}` is zero. If another writer is active, tracking is unclear or the pull fails, preserve local work and resolve the problem before editing. Never auto-stash, reset or force a pull.

## Development

- ShareX-Lite is English-only. Do not translate UI strings into other language files; keep user-visible text in English (`crates/sharex-l10n/locales/*/en.yml` while catalogs remain, or plain English strings).
- Commit your changes automatically on `main` when a task is done; don't wait to be asked. Keep each commit to one logical change.
- Commit messages follow Conventional Commits 1.0.0: `<type>[optional scope][!]: <description>`, for example `feat(region): add layer-shell overlay surface` or `fix(uploaders): respect Retry-After header`. Put issue references in footers (`Fixes: #123`, `Refs: #123`), not in the header. Do not add `Co-Authored-By` trailers or AI mentions.
- Never force-push to any branch (including `--force-with-lease`).
- When a task is complete, verify with an incremental `cargo build` and `cargo check --workspace` across all target platforms you are touching (never run `cargo clean`, never pass `--target-dir`, and never set `CARGO_TARGET_DIR`). If a running `sharex` binary locks the output file (for example on Windows), stop only the process matching this checkout's target path.

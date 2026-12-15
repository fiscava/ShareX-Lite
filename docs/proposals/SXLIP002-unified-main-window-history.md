# SXLIP002: Unified main window history

Status: Approved, 15 December 2026

## Why

ShareX currently splits captures across three separate places:

1. **Main window**: an ephemeral in-memory session list (`AppState::tasks`) that clears on restart.
2. **History window**: a separate table window backed by SQLite (`History.db`).
3. **Image history window**: a second separate thumbnail-grid window backed by the same `History.db`.

For ShareX-Lite, three places for the same screenshots and recordings is unnecessary friction. Users should open one window and immediately see what they just captured alongside everything they captured earlier.

## Goal

Consolidate the main window, History, and Image history into a single persistent view inside the main window. Remove the separate History, Image history, and Stats windows completely.

## Design

### One timeline: live tasks plus persisted history
- **Newest first** at the top of the main window.
- In-flight tasks (capturing, encoding, uploading) appear immediately at the top with live status and progress.
- When a task finishes saving to disk or uploading (S3 or `img.fish`), it persists to `History.db` and stays in place with no duplicate row and no disappearing on restart.
- Clipboard-only captures that are neither saved to a folder nor uploaded stay visible in memory for the current session only and disappear on restart (not written as broken paths into `History.db`).

### Two views in one window (no extra windows)
The main window already has both layouts needed to replace the two old windows:
- **Thumbnail grid (default)**: replaces Image history. Uses virtualized scrolling, off-thread thumbnail decoding, hover animation for GIFs, and a bounded LRU thumbnail cache (similar to the old `image_grid.rs` limit) so large histories stay fast and low-memory.
- **List view + preview pane**: replaces the History table window, reachable with a one-click toggle in the main window toolbar.

### Lightweight search and filtering
Add a compact toolbar inside the main window instead of History's separate filter dialogs:
- Single search input matching file name, URL, host, window title, tag, and future OCR text.
- Simple filter toggles: **All / Images / Videos & GIFs** and **Favorites**.
- No Advanced filter modal, no Stats dashboard, no History import/export dialog.

### Unified item actions and safe deletion
Right-click / keyboard actions work identically on fresh and historical items:
- Open file, Open folder, Copy image, Copy file, Copy URL, Annotate in Image Editor, Upload (S3 / `img.fish`), Toggle favorite.
- **Remove from history** deletes the `History.db` row only.
- **Delete file** is an explicit, separate action with confirmation so cleaning up the list never silently deletes files on disk.
- If a local file was moved or deleted externally, keep the entry readable with a missing-file indicator while preserving remote URL actions (S3 / `img.fish`) and allowing stale-entry removal.

### Performance and startup (TTIO)
- Do not read `History.db` on app startup or block capture hotkeys.
- Load `History.db` asynchronously when the main window opens, in pages (newest batch first, fetching older items on scroll).

### Storage compatibility
- Keep the existing `History.db` SQLite schema in `sharex-history` so existing ShareX history databases open without migration.
- Keep the `Tags` map (including `Favorite`, `Tag`, `WindowTitle`, `ProcessName`, and `OCR`) so future OCR plumbing plugs straight into search.

## Crate impact (updates SXLIP001)

- **`sharex-history-ui`**: **Remove** (separate History, Image history, and Stats windows are gone; move `resize_preview` to `sharex-imaging` for toast notifications).
- **`sharex-history`**: **Keep (trimmed)** instead of removing. Keep SQLite `History.db` storage (`lib.rs`) and query/filter helpers (`filter.rs`); remove `dashboard.rs` and `stats.rs`.

## Approach

Note: To avoid building a throwaway GPUI implementation, SXLIP002's UI is built directly in Native Shell ([SXLIP003](SXLIP003-native-shell-ui.md)) immediately after completing the UI-agnostic `sharex-history` backend.

1. Finish Phase 1 and Phase 2 crate stripping (removing `sharex-history-ui` while keeping `sharex-history`).
2. Trim `sharex-history` (`dashboard.rs`, `stats.rs`) and add paged query support (`limit`/`offset` or keyset pagination ordered newest-first).
3. Back the main window's Thumbnail and List views with a merged model: in-flight session tasks + paged `History.db` entries.
4. Add the compact search bar, media-type filter, favorites toggle, and bounded LRU thumbnail cache to the main window.
5. Remove all remaining History / Image History / Stats hotkeys, menus, and standalone window settings.

## Resolved decisions

1. **Default ordering:** Most recent item at the top (newest first).
2. **Default view:** Thumbnail grid by default (with 1-click toggle to List + Preview).
3. **Unsaved clipboard-only captures:** Show in the main window in memory for the current session only; disappear on next application start (not written to `History.db`).

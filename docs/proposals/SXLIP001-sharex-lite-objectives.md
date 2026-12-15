# SXLIP001: ShareX-Lite objectives

Status: Approved, 15 December 2026

## Why

Most people use a small fraction of ShareX: region captures, scrolling captures, and video as GIF or MP4, saved to a folder and copied to the clipboard. ShareX-Lite is that fraction. Strip out everything else and focus on the things that are wanted.

## Keep

- Region capture (with annotations: keep `sharex-editor`, `sharex-annotate`, `sharex-render`)
- Scrolling capture
- Video recording, GIF and MP4
- Save to a specified folder
- Copy to clipboard
- S3 support
- img.fish upload
- All current target platforms (Windows, macOS, Linux X11 and Wayland; keep `sharex-trigger`)

## Strip

Everything not needed for the above, including uploaders other than S3 and img.fish, OCR (`sharex-ocr` and `sharex-onnx`, keeping `HotkeyType::OCR`, `OcrOptions` / `OcrServiceLink`, and a minimal hook in `sharex-app` so OCR can be re-added later if needed), background remover, photo editor, image effects, media player/trimmer, updater/launcher, native messaging host, visual parity benchmark, tools, separate history windows (`sharex-history-ui`, while keeping `sharex-history` to be trimmed for unified main window history per `SXLIP002`), and non-English translations, subject to dependency analysis. A crate is only removed once nothing kept depends on it, or that dependency is cut first.

## Approach

1. Map dependencies from the kept features down through the workspace crates.
2. Remove leaf crates first, building after each removal.
3. Remove UI surfaces, settings, hotkeys and unused localisation strings/locales for removed features (English-only going forward).
4. Keep the app building and the kept captures working at every step.

## Resolved decisions

- **OCR:** Strip `sharex-ocr` and `sharex-onnx`, but keep the OCR plumbing (`HotkeyType::OCR`, `OcrOptions` / `OcrServiceLink` in `sharex-core`, and a clean stub hook in `sharex-app`) so OCR can be re-added later if needed.
- **Region capture annotations:** Keep in-region annotations (`sharex-editor`, `sharex-annotate`, `sharex-render`).
- **Target platforms:** Keep all current target platforms, including `sharex-trigger` for Linux/Wayland compositor hotkeys.
- **Translations:** No translations needed; ShareX-Lite is English-only going forward.
- **History:** Remove separate History, Image History, and Stats windows (`sharex-history-ui`), while keeping `sharex-history` (to be trimmed) to back unified main window history per [SXLIP002](SXLIP002-unified-main-window-history.md).

## Hotkeys

Start with the bare minimum hotkey configuration: region capture, scrolling capture and screen recording only. No other default hotkeys.

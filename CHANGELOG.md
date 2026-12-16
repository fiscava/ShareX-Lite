# Changelog

## Unreleased

- Fixed multi-monitor region selection on mixed-DPI Windows setups so all monitors receive an overlay.

## [ShareX-Lite 0.1.0](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.1.0) - 2026-12-16

Initial release of ShareX-Lite, a fast, cross-platform screen capture, annotation, and upload tool built in Rust with Native Shell (NSH).

### Highlights
- **Native Shell (NSH) UI** across Windows (Win32 + Direct2D/DirectWrite), macOS (AppKit), and Linux (GTK 4 + `gtk4-layer-shell` on Wayland).
- **Capture & recording:** fullscreen region capture overlay with pointer magnifier, scrolling capture, and MP4/GIF screen recording.
- **Annotation editor:** rectangle, ellipse, line, arrow, pen, text, step numbers, highlight, blur, pixelate, spotlight, and crop with live drag previews and undo/redo.
- **Unified history main window:** search, media filters, favorites, grid and list+preview views, Copy File Path, and background thumbnail decoding.
- **Uploads:** Amazon S3 (and S3-compatible storage) and img.fish with named destination instances and per-file-type routing.
- **Tray & global hotkeys:** tray-resident workflow with configurable global shortcuts and manual hotkey chord entry.

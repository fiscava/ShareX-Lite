# Changelog

Human-friendly release notes for ShareX-Lite. User-visible changes only—features, behavior changes, noticeable performance improvements, and fixes that affect everyday use.

## Unreleased

### 2026-12-16

* Switched the desktop UI from GPUI to [Native Shell](https://github.com/longbridge/nsh) (NSH) for native rendering on Windows (Direct2D / DirectWrite), macOS (AppKit), and Linux (GTK 4 / Wayland).
* Replaced the multi-window layout with a single unified History main window featuring search, image and video/GIF filters, favorites, grid view, and a list view with a large preview.
* Focused ShareX-Lite on the core capture-edit-share workflow:
    * Kept region capture, full-screen capture, active-window capture, scrolling capture, MP4/GIF screen recording, the annotation editor, system tray, and global hotkeys.
    * Narrowed upload destinations to Amazon S3 (and S3-compatible storage) and [img.fish](https://img.fish), with named destination instances and per-file-type routing.
    * Removed non-Lite tools and extras (photo editor, image effects, OCR, background remover, ONNX runtime, updater, launcher, native messaging host, stats/dashboard, and non-English translation catalogs).
* Region capture improvements:
    * Brought back the pointer magnifier on the region capture overlay.
    * Added Wayland layer-shell overlay support so the capture overlay covers panels and docks.
    * Fixed multi-monitor region selection on mixed-DPI Windows setups so all monitors receive an overlay.
* Annotation editor improvements:
    * Moved annotation drawing onto the NSH canvas for smoother interactive editing.
    * Added live drag previews for the Step, Blur, and Highlight tools.
* History improvements:
    * Added "Copy File Path" to the history detail panel and context menu.
    * Decoded history thumbnails on a background worker pool for faster startup and smoother scrolling.
* Hotkeys and settings improvements:
    * Added a redesigned Hotkeys and Settings dialog with manual shortcut entry and conflict reasons.
    * Fixed global hotkeys registered from the Hotkeys dialog not firing after closing the dialog.
    * Added Hyprland global shortcut support through the Native Shell fork.
* Platform and desktop polish:
    * Restored the embedded Rust ShareX icon for the Windows executable and windows.
    * Resolved `%pn` active process names on Linux and macOS.

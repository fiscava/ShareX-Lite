# Changelog

## [ShareX-Lite 0.3.0](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.3.0) - 2026-12-28

### Highlights
- **New ShareX-Lite feather logo:** Replaced the rusted ShareX icon with the new satin-finish ShareX-Lite ring topped with a feather across the main window header, system tray, About window, Windows executable (`ShareX.ico`), Linux desktop icon, and macOS app bundle (`assets/icon.png`).
- **Native Shell (NSH) `v0.11.1`:** Upgraded from `0.10.0+kovaforge.1` to `0.11.1+sharex.1` (`ShareX/nsh` branch `fork/v0.11.1-r2`), picking up upstream crash, memory, SVG, Wayland focus, and transparent-window fixes and dropping local fork Patch #8 (now fixed upstream).
- **Windows installer picks the right folder:** Setup now asks whether to install for everyone or just you, and installs to `Program Files` (all users, with an admin prompt) or your own `Programs` folder (no admin needed) to match. Silent installs can choose with `/ALLUSERS` or `/CURRENTUSER`.
- **No console window when checking for updates:** On Windows, checking for and downloading updates no longer flashes a command prompt window, and works on Windows 10 versions that do not include `curl`.
- **Portable mode works for the bare macOS program:** Running `sharex -portable` outside `ShareX-Lite.app` now keeps its data next to the program, in a `ShareX-Data` folder, instead of showing an error and using `Documents/ShareX`.

## [ShareX-Lite 0.2.2](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.2.2) - 2026-12-18

### Highlights
- **Digitally signed Windows builds:** The Windows setup installers, portable executables and FFmpeg are now signed with a trusted code signing certificate, so Windows shows a verified publisher instead of an unknown one.
- **A/B slot self-updater & GPU Restart UI effect:** Added atomic A/B slot staging (`slots.json` + rollback skiplist) with GitHub Releases update checking in the About window (`Updates (A/B Slots)`), a header `Update` / `Restart` pill in the Unified Main Window, and a signature WGSL GPU **Optical Aperture & Prism Shutter Pulse** overlay that radiates across the main window on restart.

## [ShareX-Lite 0.2.1](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.2.1) - 2026-12-17

### Highlights
- **macOS Apple Silicon release packages restored:** Pinned the macOS CI runner to `macos-15` so `ShareX-Lite-0.2.1-macos-arm64.dmg` and `.zip` build and publish alongside Windows and Linux.

## [ShareX-Lite 0.2.0](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.2.0) - 2026-12-16

### Highlights
- **Native Shell (NSH) `v0.10.0`:** Upgraded to `0.10.0+kovaforge.1`, dropping the local Print Screen patch now merged upstream and inheriting Windows per-window focus/IME fixes and `CF_DIB` clipboard support.
- **Transparent window capture (on by default):** Wired transparent rounded-corner and drop-shadow capture into Region Capture and Active Window capture, with **Capture window transparency** and **Capture window shadow** switches in Settings -> Image -> Capture.
- **Redesigned About window:** Two-column layout with embedded ShareX Rust logo, clickable team and project links, build-time runtime and dependency versions (NSH, Rust compiler, and core crates), data folder shortcut, and Copy System Info button.
- **Native `nsh-base` controls:** Replaced hand-rolled toggles and numeric/preset inputs with native switches and sliders in Settings (JPEG quality) and the Annotation Editor (stroke thickness slider and active color swatch ring).
- **Multi-monitor Windows fix:** Fixed mixed-DPI monitor matching so all displays receive a region capture overlay.

## [ShareX-Lite 0.1.0](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.1.0) - 2026-12-16

Initial release of ShareX-Lite, a fast, cross-platform screen capture, annotation, and upload tool built in Rust with Native Shell (NSH).

### Highlights
- **Native Shell (NSH) UI** across Windows (Win32 + Direct2D/DirectWrite), macOS (AppKit), and Linux (GTK 4 + `gtk4-layer-shell` on Wayland).
- **Capture & recording:** fullscreen region capture overlay with pointer magnifier, scrolling capture, and MP4/GIF screen recording.
- **Annotation editor:** rectangle, ellipse, line, arrow, pen, text, step numbers, highlight, blur, pixelate, spotlight, and crop with live drag previews and undo/redo.
- **Unified history main window:** search, media filters, favorites, grid and list+preview views, Copy File Path, and background thumbnail decoding.
- **Uploads:** Amazon S3 (and S3-compatible storage) and img.fish with named destination instances and per-file-type routing.
- **Tray & global hotkeys:** tray-resident workflow with configurable global shortcuts and manual hotkey chord entry.

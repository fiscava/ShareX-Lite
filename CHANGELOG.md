# Changelog

## [ShareX-Lite 0.4.0](https://github.com/fiscava/ShareX-Lite/releases/tag/v0.4.0) - 2026-12-29

Includes all changes prepared for unpublished `0.3.0`, plus upstream improvements from ShareX and Apple Silicon macOS release packaging via private CI.

### Added
- **KDE Plasma Wayland window capture & activation:** List, snap to, and activate native Wayland windows on KDE Plasma via KWin D-Bus (`kwin_windows`), alongside improved Hyprland monitor-name fallback and pinned/floating window stacking order.
- **Fast lossless PNG helper:** Added `encode_fast_png` and atomic `save_image_fast` in `sharex-imaging` using fast deflate without adaptive row filtering for lower-latency screenshot saving.
- **Combined pointer state API:** Added `sharex_capture::pointer_state()` to read cursor coordinates and pressed mouse buttons in one platform call.
- **Shared upload-policy helper:** Added `sharex_core::upload_policy::disabled_upload_message_for` and wired it into `sharex upload` so system-admin `DisableUpload` policy is enforced before user settings.

### Changed
- **Performance & memory:**
  - Enabled SQLite WAL mode, `synchronous = NORMAL`, `temp_store = MEMORY`, and a `(DateTime DESC, Id DESC)` index on `History.db` (and only assign appended row IDs after commit succeeds).
  - Bounded FFmpeg stderr retention to the last 8 lines in a ring buffer instead of growing unboundedly during long recordings.
  - Optimized `TaskSettings::get_path` and added `TaskSettings::resolved_path` to serialize only the addressed section instead of the entire task (including large image-effect lists).
  - Avoided per-frame `String` formatting allocations when hashing effect annotation cache keys in `sharex-render`.
  - Optimized `sharex-capture` at `opt-level = 2` in local `dev` builds (keeping `opt-level = 0` in `ci`) for faster 4K region-capture frame grabs.
- **Quieter logs:** Log repeated settings reads at `debug` level instead of `info`, and filter chatty `zbus`, `libwayshot_xcap`, and `tracing::span` info logs by default (`RUST_LOG=info` still shows them).
- **Window snapping parity:** Include ShareX-Lite's own windows in `xcap_windows` and Hyprland window lists (matching Windows `visible_windows`), since the overlay is not yet open when the list is captured.

### Fixed
- **History filtering & DST timestamps:** Combine the favorites filter with search and other history filters instead of replacing them, and preserve ambiguous DST fall-back local timestamps using the earliest offset.
- **Screen recording robustness:** Fix multi-monitor `ddagrab` output selection and local offsets on Windows, support aborting during FFmpeg segment concatenation, validate resume regions on `FfmpegRecorder`, and kill stalled `parec` processes on Linux audio stop.
- **Upload routing & URL safety:** Enforce `accepts` compatibility on catch-all `OtherFiles` route fallbacks, trim all boundary slashes in `url::combine`, and avoid panicking on non-ASCII proxy Digest algorithm headers.
- **Core reliability:** Wrap `NameParser` auto-increment numbers instead of overflowing, reject signed/overflowing numeric suffixes in `unique_file_path`, reset watch-folder stability counts on size changes or locks, and add `sharex_core::sys::hidden_command` (`CREATE_NO_WINDOW`) for Windows background tools.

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

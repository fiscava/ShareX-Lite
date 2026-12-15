# SXLIP003: Adopt Native Shell (NSH) for the UI layer

Status: Approved, 15 December 2026
Depends on: [SXLIP001](SXLIP001-sharex-lite-objectives.md), [SXLIP002](SXLIP002-unified-main-window-history.md)

## Why

ShareX-Lite currently renders every window through a heavily customized GPUI stack: `gpui-kit` plus a 15-patch `ShareX/gpui-fast` fork (9 `[patch.crates-io]` git pins across Linux, macOS, core, and AccessKit) and ~55 custom UI widget and window-management modules in `sharex-ui`. On Linux, GPUI also requires a Vulkan driver even for simple windows.

[Native Shell (`longbridge/nsh`)](https://github.com/longbridge/nsh) is a Rust-native UI framework (Apache-2.0, compatible with ShareX-Lite's GPL-3.0-or-later license) that renders with each desktop's own stack (Win32 + Direct2D/DirectWrite on Windows, AppKit + Core Animation + CoreText on macOS, GTK 4.14+ + Pango on Linux) while sharing one reactive layout engine, GPUI-like geometry types (`Points`, `Point`, `Size`, `Bounds`, `Edges`), and built-in desktop primitives (multi-window scenes, system tray, global shortcuts, notifications, native menus, file dialogs, login items, and file drag-and-drop).

Moving ShareX-Lite's UI layer to NSH lets us:
- Replace the patched GPUI fork and most of `sharex-ui` with native platform rendering and system text/accessibility.
- Drop the Linux Vulkan requirement for standard windows.
- Keep all 14 core non-UI Rust crates untouched because `gpui` only lives in 5 UI crates.

## Goal

Migrate ShareX-Lite's 5 UI crates (`sharex`, `sharex-ui`, `sharex-app`, `sharex-region`, `sharex-editor`) from `gpui-kit` / `gpui-fast` to Native Shell (`longbridge/nsh` 0.9.0) using NSH's native desktop backends (`nsh-platform-windows`, `nsh-platform-macos`, `nsh-platform-linux`) in pure Rust mode (no JavaScript VM), preserving region capture speed (TTIO), scrolling capture, screen recording, in-region annotations, unified main window history (SXLIP002), and S3 / `img.fish` uploads across Windows, macOS, and Linux (X11 and Wayland).

## Sequencing (Zero Redo)

SXLIP001 crate and feature stripping is complete. To avoid building SXLIP002's unified main window in GPUI only to rewrite it in Native Shell:
1. Build the 100% UI-agnostic SXLIP002 backend in `sharex-history` (trimmed SQLite queries, paged newest-first search/filter, safe deletion, and the in-memory + persisted unified timeline model).
2. Stand up the pure-Rust `crates/sharex-nsh` (`nsh-* 0.9.0`) scaffold alongside the existing GPUI crates so builds stay green throughout migration.
3. Build SXLIP002's Unified Main Window and the stripped ShareX-Lite shell directly in Native Shell, then port region capture, recording, and annotation surfaces, and finally cut over `crates/sharex` and remove the retired GPUI crates and all 9 `[patch.crates-io]` GPUI pins.

## Architecture and Design

### Pure Rust runtime (no QuickJS)
Use NSH's pure-Rust mode (`default-features = false`, omitting `js`, `webview`, `editor`, `rich-editor`, `term`, `math`, `highlight`, `plot`, `updater`, `websocket`, `crypto`, and `sound`):
- Single native Rust binary with no embedded QuickJS engine and no JS bundling step.
- Direct in-process calls from NSH components to ShareX-Lite's 14 core crates (`sharex-core`, `sharex-capture`, `sharex-record`, `sharex-imaging`, `sharex-annotate`, `sharex-render`, `sharex-history`, `sharex-uploaders`, `sharex-ipc`, `sharex-session`, `sharex-trigger`, `sharex-l10n`, `sharex-theme`, `sharex-icons`).
- Leaner binary size and faster startup (TTIO).

*(Toolchain note: NSH 0.9.0 requires Rust 1.97+ and edition 2024; ShareX-Lite already builds on edition 2024.)*

### Native desktop backends (not `nsh-platform-gpui`)
Target NSH's three native desktop backends directly:
- **Windows:** `nsh-platform-windows` (Win32, Direct2D, DirectWrite, Windows 10 1809+)
- **macOS:** `nsh-platform-macos` (AppKit, Core Animation, CoreText, macOS 14+)
- **Linux:** `nsh-platform-linux` (GTK 4.14+, Pango, GSK)

Do not use `nsh-platform-gpui` as the end-state runtime; NSH scopes its GPUI backend strictly to embedding inside existing GPUI apps and excludes standalone packaging, tray icons, global shortcuts, notifications, and GPU views.

### Mapping ShareX-Lite surfaces to NSH Window Model v2
- **App lifecycle:** `QuitMode::Explicit` so ShareX-Lite stays resident in the system tray with no visible windows open.
- **Unified Main Window (SXLIP002):** `WindowKind::Normal` with virtualized thumbnail grid (default), list + preview view toggle, compact search/filter toolbar, and native context menus.
- **Settings, About, Upload/Error dialogs:** `WindowKind::Dialog` using `nsh-base` controls (inputs, switches, checkboxes, selects, dialogs) instead of custom `sharex-ui` widgets.
- **System tray, global shortcuts, file dialogs, login item, file drop:** Adopt NSH's built-in desktop modules across Windows, macOS, and Linux, while keeping `sharex-trigger` on Linux Wayland for compositor-bound hotkeys.
- **Region capture overlay and recording region border:** `WindowKind::Overlay` / `WindowKind::Popup` on Windows and macOS, plus a GTK 4 / `gtk4-layer-shell` or thin native Wayland layer-shell (`zwlr_layer_shell_v1`) bridge isolated behind `sharex-region` on Linux Wayland so multi-monitor overlays cover panels and docks cleanly.
- **Annotation editor (`sharex-editor`):** `WindowKind::Normal` hosting an NSH `Canvas` / `GpuView` rendering bitmaps produced by the unchanged `sharex-annotate` and `sharex-render` crates, with native toolbars and menus.
- **Toast notifications:** Compact non-activating NSH `Popup` / `Overlay` toast with live thumbnail preview and quick-action buttons.

### Crate impact

| Category | Crates | Impact |
|---|---|---|
| **Unchanged (14 crates)** | `sharex-core`, `sharex-capture`, `sharex-record`, `sharex-imaging`, `sharex-annotate`, `sharex-render`, `sharex-history`, `sharex-uploaders`, `sharex-ipc`, `sharex-session`, `sharex-trigger`, `sharex-l10n`, `sharex-theme`, `sharex-icons` | Zero `gpui` dependency; keep as-is. |
| **New migration crate** | `sharex-nsh` | Pure-Rust NSH 0.9.0 UI implementation built side-by-side until cutover. |
| **Retire / shrink (1 crate)** | `sharex-ui` | Replace custom controls, focus/dismiss/scroll/menu/dialog plumbing with `nsh-core` + `nsh-base`; retire once GPUI callers are migrated. |
| **Migrate / retire (4 crates)** | `sharex`, `sharex-app`, `sharex-region`, `sharex-editor` | Port views, event wiring, and overlay/canvas surfaces from GPUI to NSH; remove all 9 `[patch.crates-io]` GPUI pins from root `Cargo.toml`. |

## Risks and Verification Gates

1. **Linux Wayland fullscreen region overlay (`zwlr_layer_shell_v1`):**
   `nsh-platform-linux` relies on GTK 4 windows and does not expose `zwlr_layer_shell_v1` directly. On Wayland compositors (Hyprland, Sway, Niri, KDE), a plain fullscreen GTK window can sit below panels/docks or fail to span monitors cleanly with exclusive keyboard grab. Isolate `gtk4-layer-shell` or a thin native Wayland layer-shell bridge behind `sharex-region` and verify on Hyprland before retiring GPUI.
2. **Region overlay TTIO and interactive canvas smoothness:**
   Verify overlay time-to-interactive (TTIO) and smooth drag/magnifier/annotation rendering on NSH `Canvas` / `GpuView` across Windows, macOS, and Linux (X11 + Wayland) before cutover.
3. **NSH Window Model v2 maturity (`0.9.0`):**
   Pin exact tested `nsh-*` 0.9.0 versions and verify multi-window open/close, tray hide/restore, and non-activating popup focus behavior on all three desktop OSes.
4. **Linux runtime dependency change:**
   Moves Linux runtime requirement from Vulkan + X11/Wayland/AccessKit-fork to GTK 4.14+ and Pango (standard on modern Linux desktops including Omarchy/Arch, Fedora, Ubuntu 24.04+).

## Approach

1. **Stage 1 - Foundations:** Approve SXLIP003, build the UI-agnostic SXLIP002 backend in `sharex-history`, and stand up + compile-verify the pure-Rust `crates/sharex-nsh` (`nsh-* 0.9.0`) scaffold while auditing NSH APIs and Wayland layer-shell compatibility.
2. **Stage 2 - Unified Main Window and Lite Shell (`sharex-nsh`):** Build the tray-resident `QuitMode::Explicit` shell, SXLIP002 Unified Main Window (thumbnail grid + list/preview + search/filter + unified actions), Settings / Uploader (S3 + `img.fish`) / About / Error dialogs, and non-activating capture toast popups directly in NSH.
3. **Stage 3 - Capture, Recording, and Annotation Surfaces:** Port region capture overlay (with Wayland layer-shell bridge on Linux), scrolling capture window, screen recording setup bar / border, and annotation editor canvas (`sharex-annotate` + `sharex-render`).
4. **Stage 4 - Cutover and Cleanup:** Switch `crates/sharex` to `sharex-nsh`, retire GPUI crates (`sharex-ui` and legacy GPUI views) and drop all 9 `[patch.crates-io]` GPUI pins from root `Cargo.toml`, and verify end-to-end capture, upload, recording, and unified history on Linux, Windows, and macOS.

## Resolved decisions

1. **Runtime:** Pure Rust (`default-features = false`, zero QuickJS VM, single native Rust binary calling all 14 core crates directly).
2. **Wayland region overlay (`zwlr_layer_shell_v1`):** Use GTK 4 / `gtk4-layer-shell` (installed on Linux) or a thin native Wayland layer-shell bridge isolated behind `sharex-region` so multi-monitor Wayland capture covers panels/docks cleanly while the rest of the app stays pure NSH.
3. **Capture toast notifications:** Compact non-activating NSH `Popup` / `Overlay` toast with live thumbnail preview and quick-action buttons.

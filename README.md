# ShareX-Lite

A small, fast, cross-platform screen capture tool written in Rust. ShareX-Lite is a stripped-down fork of
[ShareX](https://github.com/ShareX/ShareX)'s Rust rewrite: it keeps the capture-edit-share loop and drops the rest.
It lives in the tray, keeps every capture in one history window, and runs on Windows, macOS and Linux (X11 and
Wayland) with a native look on each.

![ShareX-Lite main window, grid view](docs/images/main-grid.png)

## Features

- **Region and screen capture** with a fullscreen overlay.
- **Scrolling capture** for long pages and windows.
- **Screen recording** to MP4 or GIF.
- **Annotation editor**: rectangle, ellipse, line, arrow, pen, text, step numbers, highlight, blur, pixelate,
  spotlight and crop, with undo and redo.
- **Uploads** to Amazon S3 (and S3-compatible storage) and [img.fish](https://img.fish), with per-file-type routes
  and named destination instances.
- **One unified main window** of history (see [SXLIP002](docs/proposals/SXLIP002-unified-main-window-history.md)):
  search, filter by images or videos and GIFs, favorites, a grid view and a list with a large preview.
- **Tray-resident**, with global hotkeys for the capture jobs.
- English only. No accounts, no ads.

Scope and what was removed from upstream are explained in
[SXLIP001](docs/proposals/SXLIP001-sharex-lite-objectives.md).

| List with preview | Annotation editor |
| --- | --- |
| ![List and preview view](docs/images/main-list-preview.png) | ![Annotation editor toolbar](docs/images/editor-toolbar.png) |

| Hotkeys | Settings |
| --- | --- |
| ![Hotkeys window](docs/images/settings-hotkeys.png) | ![Settings window](docs/images/settings.png) |

An image annotated in the editor and saved:

![Annotated capture](docs/images/annotated-result.png)

## Platforms and requirements

| Platform | UI backend | Requirements |
| --- | --- | --- |
| Windows | Win32 + Direct2D / DirectWrite | A current Windows |
| macOS | AppKit + Core Animation + CoreText | A current macOS |
| Linux | GTK 4 + Pango | GTK 4.14 or newer; `gtk4-layer-shell` on Wayland for the region overlay |

On Linux, the Wayland region overlay uses `gtk4-layer-shell` (`zwlr_layer_shell_v1`) and falls back to a normal
NSH overlay window when the compositor lacks it. Global hotkeys go through compositor IPC on Hyprland-type
compositors and through NSH's global shortcuts (XDG portal on Wayland, X11 grabs) elsewhere.

## Build and run

You need a recent stable Rust toolchain. On Linux, install the GTK 4 development packages (and
`gtk4-layer-shell` for Wayland) first.

```sh
cargo build                          # builds the `sharex` binary
cargo run -- -portable               # settings and history next to the executable
cargo run -- -portable -RectangleRegion   # start with a region capture
cargo test --workspace
```

Without `-portable` or `-sandbox`, ShareX-Lite uses `Documents/ShareX`. `-portable` keeps everything in a `ShareX`
folder next to the executable (`ShareX-Data` on macOS when `sharex` runs outside `ShareX-Lite.app`), which is the safe
choice while developing; `-sandbox` saves nothing.

## Command line

```text
sharex [-portable|-p] [-sandbox] [-silent] [-<Job>]   Start ShareX-Lite; `-RectangleRegion`, `-PrintScreen`, ... run a job
sharex --image-editor [FILE]                           Open the standalone annotation editor
sharex instance list|add|duplicate|rename|remove ...   Manage named destination instances
sharex route list|set|remove|explain|migrate ...       Manage, explain or migrate file type routes
sharex upload [--as-file] [--explain] [--instance X] F Upload a file, or explain its route without uploading
```

Other flags: `-multi` allows a second instance, `-nohotkeys` skips global hotkey registration, `-NoTray`
disables the tray icon. A second launch hands its arguments to the running instance.

## Architecture

The UI is [Native Shell](https://github.com/longbridge/nsh) (NSH) 0.9.0 in pure-Rust mode, pinned to the
[KovaForge/nsh](https://github.com/KovaForge/nsh) fork, with native backends on each OS. The earlier GPUI UI has been
removed entirely ([SXLIP003](docs/proposals/SXLIP003-native-shell-ui.md)).

```text
crates/sharex        the binary: startup, command line, single instance
  -> crates/sharex-nsh   every window: main window, region overlay, editor, settings, tray, hotkeys
       -> 14 UI-agnostic core crates: capture, annotate, render, imaging, record, uploaders,
          history, core (settings, paths, task pipeline), ipc, session, theme, icons, l10n, trigger
```

See [docs/rust/ARCHITECTURE.md](docs/rust/ARCHITECTURE.md) for the crate layout and
[docs/rust/PLATFORMS.md](docs/rust/PLATFORMS.md) for per-platform capture and recording backends.

## License

[GPL-3.0-or-later](LICENSE.txt). NSH is Apache-2.0, which is compatible.

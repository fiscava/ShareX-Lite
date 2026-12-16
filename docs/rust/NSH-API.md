# Native Shell (NSH) API cheat sheet

What ShareX-Lite needs from [longbridge/nsh](https://github.com/longbridge/nsh) 0.9.0, checked against the
pinned fork commit (`KovaForge/nsh`, branch `kovaforge/sharex-lite`, base upstream `v0.9.0`). Paths are in
the fork's checkout. Every signature below was read in the source and compiles in `crates/sharex-nsh`.

## 1. The app entry point

`crates/nsh-platform-linux/src/app.rs` (`run_app`, `AppOptions`, `AppSource`), mirrored on macOS and Windows.

```rust
platform::run_app(
    platform::AppSource::Rust(platform::Root::of::<sharex_nsh::App>()),
    platform::AppOptions { title: "ShareX-Lite".to_owned(), app_id: "com.kovaforge.sharex-lite".to_owned(), size: (960, 640), ..Default::default() },
)
```

`AppOptions` has `app_id` on Linux and Windows only (macOS has no application id). `Root::of::<C>()` is
`nsh_core::element::component::Root::of` (`crates/nsh-core/src/element/component.rs`), the app's root
component. `run_app` returns the platform's exit code.

## 2. The root component and its window

`crates/nsh-core/src/element/desktop.rs`, `crates/nsh-core/src/desktop/window.rs`.

```rust
#[component]
pub fn App() -> impl IntoElement {
    desktop::window().id("main").kind(WindowKind::Normal).content(main_content)
}
```

`window()` is `nsh_core::element::desktop::window`. The builder takes `.id`, `.kind`, `.parent`, `.modal`,
`.title`, `.default_size(size(px(960.), px(640.)))`, `.restore_bounds`, `.content`, `.open`, `.on_open_change`.
`WindowKind` is `nsh_core::desktop::WindowKind`: `Normal`, `Dialog`, `Panel`, `Popup`, `Overlay`. `Overlay`
defaults to `WindowLevel::AboveDock`, `transparent: true`, `activate: false`, `focusable: false`, and
`pointer_events: WindowPointerEvents::None` (click-through). That matches a recording region border or a
non-activating capture toast (override `pointer_events: WindowPointerEvents::BoxNone` so toast buttons take
clicks without activating the window). An interactive region capture overlay needs `WindowPointerEvents::Auto`
and `focusable: true` so pointer drags and Escape/shortcuts work. A window opens with
`desktop::open_window(window)` and is driven afterwards through `desktop::main_window()` (`show`, `hide`,
`focus`, `close`, `set_bounds`, `on_bounds_change`).

## 3. Staying in the tray, and the tray itself

`crates/nsh-core/src/element/desktop.rs` (`set_quit_mode`, `set_tray`, `tray`, `MenuItem`).

```rust
set_quit_mode(QuitMode::Explicit);            // nsh_core::desktop::QuitMode
set_tray(tray().tooltip("ShareX-Lite").menu([
    MenuItem::new("Open ShareX-Lite").on_select(open_main_window),
    MenuItem::separator(),
    MenuItem::new("Quit").on_select(desktop::quit),
]));
```

`set_quit_mode` posts a desktop command, so it must run inside the app (the root component's body or an
effect), not before `run_app`. On Linux the GTK backend ignores the command and stays resident anyway; on
Windows and macOS it is what keeps the app alive with no window open. The tray icon itself is
`tray().icon(src)` (an SVG is a template on macOS); `Tray::on_click` gets the icon's bounds, which is
`None` on Linux.

## 4. Layout and text

`crates/nsh-core/src/element/builder.rs` (`view`, `text`, `image`), `crates/nsh-base/src/theme.rs` (`theme`).

```rust
view().flex_1().bg(move || theme().background)
    .child(text("ShareX-Lite").font_weight(FontWeight::SEMIBOLD).text_color(move || theme().foreground))
```

`view()` is the plain container. The style methods are GPUI-like: `.flex_row()`, `.flex_col()`,
`.flex_wrap()`, `.items_center()`, `.justify_between()`, `.gap_2()`, `.p_3()`, `.m_2()`, `.w_full()`,
`.h_full()`, `.flex_1()`, `.border_b_1()`, `.rounded_2()`, `.bg(closure)`, `.text_color(closure)`. Values
are `px(12.)`, `rem(1.)`, `percent(50.)`. `theme()` gives the design tokens (`background`, `foreground`,
`card`, `border`, `primary`, `muted_foreground`, `destructive`).

## 5. Lists, rows and virtualization

`crates/nsh-core/src/element/virtual_list.rs` (`list`), `crates/nsh-core/src/element/flow.rs` (`each`).

```rust
list(count_signal, move |at| row(at.index()))   // virtualized: only the visible rows are made
each(items_signal, |item| item.id, move |item, _index| cell(item))
```

`list` is the history grid's friend: it makes only the rows on screen, so a thousand captures cost a
screenful of views. `each` is the simpler form and keeps every row's nodes and bindings alive.

## 6. State, effects and background work

`nsh_core::prelude` (`signal`, `signal_with`, `stored`, `effect`, `computed`, `spawn`, `timer`).

```rust
let query = signal(String::new());
effect(move || { let text = query.get(); /* ... */ });
```

`signal` is a read and write value, `stored` keeps a value between rebuilds, `effect` runs again when the
signals it reads change, `spawn` runs work off the UI thread and reports back through a signal. The
history database is read on a worker thread and handed to the UI as a signal value.

## 7. Images and thumbnails

`crates/nsh-core/src/element/builder.rs` (`image`), `crates/nsh-core/src/element/asset.rs` (`ImageSrc`),
`crates/nsh-core/src/image/loader.rs` (the loader).

`image(src)` takes an `ImageSrc` (built from any `Into<SharedString>` URI or directly from in-memory bytes).
The loader resolves `file://`, an absolute path, `http(s)://`, `asset:/...`, and `data:` URIs. For in-memory
pixel buffers (such as decoded thumbnails from `sharex-imaging` or rendered frames from `sharex-render`),
`ImageSrc::rgba(width, height, pixels)` passes raw RGBA bytes directly with no base64 PNG encoding overhead.
For inline icons from `sharex-icons`, `ImageSrc::svg_markup(markup)` works directly with `svg(...)` or
`image(...)`. `Image` takes `.fit(...)`, `.object_fit(...)`, and a `.w_32().h_32()` style. A missing file shows
nothing, so the unified timeline flags `file_missing` itself.

## 8. Clipboard, dialogs and notifications

`crates/nsh-core/src/element/ambient.rs` (`clipboard_text`, `clipboard_image`, `clipboard_files`,
`show_notification`, `dialog`), `crates/nsh-core/src/file_dialog.rs` (`OpenDialog`, `SaveDialog`,
`FileFilter`), `crates/nsh-core/src/notifications.rs` (`Notification`).

```rust
show_notification(Notification::new("capture-1", "Captured", "Saved to the captures folder"));
let files = OpenDialog::files().filter(FileFilter::new("Images", &["png", "jpg"])).open();
```

The clipboard calls answer with `Answer<T>`, a value the caller awaits. `Notification::new(id, title, body)`
takes an id so a later notification replaces the earlier one, which is what a capture toast wants.

## 9. Global shortcuts, menus and the canvas

`crates/nsh-core/src/element/desktop.rs` (`register_global_shortcut`, `popup_menu`, `set_application_menu`),
`crates/nsh-core/src/element/host.rs` (`canvas`).

```rust
register_global_shortcut("ctrl+print", move || start_region_capture());
```

`register_global_shortcut` returns `Answer<bool>` (whether the shortcut was taken). The keystroke is a
string like `"ctrl+shift+s"`. `popup_menu(items)` shows a menu at the pointer, `set_application_menu(items)`
sets the application menu.

`canvas(painter)` takes a `Painter` (HTML Canvas 2D operations recorded as a `Drawing`, or a closure that returns
one and re-runs when the signals it reads change) and every native backend draws it (`nsh-platform-linux`,
`nsh-platform-macos`, `nsh-platform-windows`). `GpuView` needs `nsh-gpu` (wgpu), which ShareX-Lite does not link, so
the editor does not use it. `Painter::draw_image` takes a URI; a canvas draws a pixel buffer the app rendered with
`Painter::draw_image_src(&ImageSrc, dest)` and `draw_image_part_src(&ImageSrc, source, dest)` (fork patch #4, source
rectangle in the buffer's pixels). Build the `ImageSrc::rgba(..)` once and clone it into every frame's painter: the
canvas keeps the upload by its key, so a redraw costs no new upload (the region overlay's magnifier does this). The
image is filtered bilinearly when scaled; there is no smoothing switch.

The annotation editor (`crates/sharex-nsh/src/editor.rs`) is two stacked layers in one fixed-aspect box:

1. **Base layer**, an `image(ImageSrc::rgba(..))` of the capture with every committed annotation baked in by
   `sharex-render`. It is rebuilt and uploaded only when the committed document changes (press on an existing shape,
   release, undo/redo, delete, clear, crop, text commit, option change on the selection), never per pointer move.
   Its binding reads only `editor_tick`, which is bumped only on a re-bake.
2. **Overlay**, a `canvas(painter)` with `pointer_events(None)` above it, drawn in image pixels scaled to the box. It
   draws the shape being drawn, moved or resized, the selection outline and the crop rectangle. A pointer move only
   bumps a local `overlay_tick`; no image is rebuilt, copied or uploaded.

Live shapes drawn as vectors: rectangle (rounded, dashed, filled), ellipse, line, arrow, freehand, highlight and
step. Kinds that need pixels (blur, pixelate, magnify, spotlight, smart eraser) or font layout (text, speech balloon,
image, emoji) show a tinted dashed outline of their bounds while the gesture is in progress; the renderer bakes them
into the base layer on release. Copy and Done & Save flatten the whole document once through `sharex-render`, so the
exported pixels are the renderer's.

## 10. The platform backends and what they cost

| Backend | Crate | Runtime |
| --- | --- | --- |
| Linux | `nsh-platform-linux` | GTK 4.14+ and Pango (GTK 4.24.2 on this machine). Wayland and X11 both work; the tests run on X11 only. |
| macOS | `nsh-platform-macos` | AppKit, Core Animation, CoreText, macOS 14+. |
| Windows | `nsh-platform-windows` | Win32, Direct2D, DirectWrite, Windows 10 1809+. |

The heavy features are off in our dependency list (`js`, `webview`, `editor`, `rich-editor`, `term`, `math`,
`highlight`, `plot`, `updater`, `websocket`, `crypto`, `sound`): no QuickJS is linked, so the binary is one
native Rust program.

## Gaps and risks found while checking

1. **No Wayland layer shell in NSH itself.** `nsh-platform-linux` has no `zwlr_layer_shell_v1` support, so a
   fullscreen region overlay is an ordinary GTK window and can sit under panels and docks on Wayland
   compositors (Hyprland, Sway, Niri, KDE). On this host, `gtk4-layer-shell-0` 1.3.0 is fully installed
   (`/usr/lib/pkgconfig/gtk4-layer-shell-0.pc`, `/usr/include/gtk4-layer-shell/gtk4-layer-shell.h`, and
   `/usr/lib/libgtk4-layer-shell.so.0`), and `nsh-platform-linux` publicly re-exports `pub use gtk4;`.
   Behind `sharex-region`, we can either link against `gtk4-layer-shell-0` directly or `dlopen`
   `libgtk4-layer-shell.so.0` at run time via `libloading` (`gtk_layer_init_for_window`,
   `gtk_layer_set_layer`, `gtk_layer_set_namespace`, `gtk_layer_set_exclusive_zone`,
   `gtk_layer_set_keyboard_mode`) so distros without the library still run cleanly while the rest of the app
   stays pure NSH.
2. **The quit mode is a desktop command, not an option.** `AppOptions` has no quit mode field, and the
   command is ignored by the Linux backend (the GTK app stays resident anyway). It matters on Windows and
   macOS, where the app must not quit when the last window closes.
3. **The tray icon has no bounds on Linux**, so a popover cannot be placed under the icon; the menu opens
   where the system puts it.
4. **Linux tests run on X11 only.** They need `xvfb-run -a` on a Wayland desktop without Xwayland, so the
   NSH crates' own tests are not part of our test run.
5. **The upstream `main` is 728 commits ahead of `v0.9.0` and currently does not compile** (type error in
   `nsh-engine`) and has renamed some crates (`nsh-platform-apple` sits beside `nsh-platform-macos`). Pinning
   our fork branch `kovaforge/sharex-lite` to tag `v0.9.0` keeps the API stable and compiling. Native GTK 4 /
   Pango rendering on Wayland/Hyprland (including crisp text and inputs) is verified working on `v0.9.0`.

//! ShareX-Lite's Native Shell (NSH) UI layer (SXLIP003).
//!
//! Pure Rust: no JavaScript VM, one native binary that calls ShareX-Lite's core crates directly. The
//! shell stays in the system tray with no window open, and the unified main window (SXLIP002) shows the
//! capture history as a thumbnail grid, with a list and preview view on the same data.

use nsh_base::theme;
use nsh_core::{
    desktop::{QuitMode, WindowKind},
    element::desktop::{self, MenuItem, set_quit_mode, set_tray, tray},
    prelude::*,
};

/// The app's root: the shell's main window.
#[component]
pub fn App() -> impl IntoElement {
    // The app stays in the tray when its last window closes.
    set_quit_mode(QuitMode::Explicit);
    set_tray(tray_menu());
    desktop::window()
        .id("main")
        .kind(WindowKind::Normal)
        .content(main_content)
}

/// The tray icon's menu.
fn tray_menu() -> desktop::Tray {
    tray()
        .tooltip("ShareX-Lite")
        .menu([
            MenuItem::new("Open ShareX-Lite").on_select(open_main_window),
            MenuItem::separator(),
            MenuItem::new("Quit").on_select(desktop::quit),
        ])
}

/// Brings the main window up.
fn open_main_window() {
    let window = desktop::main_window();
    window.show();
    window.focus();
}

/// The main window's content.
///
/// The unified history grid (SXLIP002) goes here, over the `sharex-history` backend: the paged
/// newest-first query, the merged in-memory and persisted timeline, and the thumbnail grid with the
/// list and preview toggle.
fn main_content() -> impl IntoElement {
    view()
        .flex_1()
        .bg(move || theme().background)
        .child(
            text("ShareX-Lite")
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
}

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

/// Desktop application identifier for Linux and Windows.
pub const APP_ID: &str = "com.kovaforge.sharex-lite";

/// Window title for the Unified Main Window.
pub const APP_TITLE: &str = "ShareX-Lite";

/// The app's UI set (`nsh.json` `"rust"`).
#[native_module("sharex/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The app's root: the tray-resident shell and main window.
#[component]
pub fn App() -> impl IntoElement {
    // ShareX-Lite stays resident in the system tray when its last window closes.
    set_quit_mode(QuitMode::Explicit);
    set_tray(tray_menu());
    desktop::window()
        .id("main")
        .kind(WindowKind::Normal)
        .title(APP_TITLE)
        .content(main_content)
}

/// The tray icon's menu.
fn tray_menu() -> desktop::Tray {
    tray()
        .tooltip(APP_TITLE)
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
/// Stage 2 builds SXLIP002's Unified Main Window here over `sharex-history`: newest-first paged
/// queries, merged in-memory + persisted timeline, and thumbnail grid with list + preview toggle.
fn main_content() -> impl IntoElement {
    view()
        .flex_1()
        .p_6()
        .gap_2()
        .bg(move || theme().background)
        .child(
            text(APP_TITLE)
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
        .child(
            text("Native Shell UI ready for SXLIP002 Unified Main Window")
                .text_sm()
                .text_color(move || theme().muted_foreground),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_component_and_tray_metadata_are_configured() {
        assert_eq!(APP_ID, "com.kovaforge.sharex-lite");
        assert_eq!(APP_TITLE, "ShareX-Lite");
        let _tray = tray_menu();
    }
}

//! ShareX-Lite's Native Shell (NSH) UI layer (SXLIP002 + SXLIP003).
//!
//! Pure Rust: no JavaScript VM, one native binary that calls ShareX-Lite's core crates directly.

pub mod editor;
pub mod hotkeys;
pub mod main_window;
pub mod recording;
pub mod region;
#[cfg(all(target_os = "linux", has_gtk4_layer_shell))]
pub mod region_layer;
pub mod scrolling;
pub mod settings_window;
pub mod state;
pub mod tasks;
pub mod thumbs;
pub mod toast;
pub mod ui;

use nsh_core::{
    desktop::QuitMode,
    element::desktop::{self, MenuItem, on_reopen, set_quit_mode, set_tray, tray},
    prelude::*,
};
use sharex_core::enums::HotkeyType;
use state::{AppController, controller};

/// Desktop application identifier for Linux and Windows.
pub const APP_ID: &str = "com.kovaforge.sharex-lite";

/// Window title for the Unified Main Window.
pub const APP_TITLE: &str = "ShareX-Lite";

/// The app's UI set (`nsh.json` `"rust"`).
#[native_module("sharex/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The app's root: tray-resident shell, SXLIP002 Unified Main Window, dialogs, and toast overlay.
#[component]
pub fn App() -> impl IntoElement {
    let ctrl = controller();
    let _ = ctrl.init_ui();
    ctrl.start_ui_pump();
    // ShareX-Lite stays resident in the system tray when its last window closes.
    set_quit_mode(QuitMode::Explicit);
    set_tray(tray_menu(ctrl.clone()));
    hotkeys::sync_global_shortcuts(&ctrl);

    let ctrl_reopen = ctrl.clone();
    on_reopen(move || ctrl_reopen.open_main_window());

    // Run initial CLI job or file upload once the NSH loop is up.
    let launch = state::launch_options();
    if launch.initial_job.is_some() || !launch.files.is_empty() {
        let ctrl_boot = ctrl.clone();
        set_timeout(
            std::time::Duration::from_millis(20),
            move || {
                if let Some(job) = launch.initial_job {
                    tasks::run_job(job, &ctrl_boot);
                }
                for file in &launch.files {
                    tasks::upload_local_file(file.clone(), None, &ctrl_boot);
                }
            },
        );
    }

    view()
        .child(main_window::main_window(ctrl.clone()))
        .child(settings_window::settings_dialog(ctrl.clone()))
        .child(settings_window::hotkeys_dialog(ctrl.clone()))
        .child(settings_window::about_dialog(ctrl.clone()))
        .child(region::region_fallback_window(ctrl.clone()))
        .child(scrolling::scrolling_dialog(ctrl.clone()))
        .child(recording::recording_hud_window(ctrl.clone()))
        .child(recording::recording_border_window(ctrl.clone()))
        .child(editor::editor_window(ctrl.clone()))
        .child(toast::toast_window(ctrl))
}

/// Builds the tray icon and its Lite menu.
fn tray_menu(ctrl: AppController) -> desktop::Tray {
    let c_open = ctrl.clone();
    let c_reg = ctrl.clone();
    let c_scroll = ctrl.clone();
    let c_rec = ctrl.clone();
    let c_gif = ctrl.clone();
    let c_up = ctrl.clone();
    let c_folder = ctrl.clone();
    let c_settings = ctrl.clone();
    let c_hotkeys = ctrl;

    tray()
        .tooltip(APP_TITLE)
        .icon(ui::icon_src(sharex_icons::app::CAMERA))
        .menu([
            MenuItem::new("Open ShareX-Lite").on_select(move || c_open.open_main_window()),
            MenuItem::separator(),
            MenuItem::new("Capture Region").on_select(move || tasks::run_job(HotkeyType::RectangleRegion, &c_reg)),
            MenuItem::new("Scrolling Capture").on_select(move || tasks::run_job(HotkeyType::ScrollingCapture, &c_scroll)),
            MenuItem::new("Screen Recording (MP4)").on_select(move || tasks::run_job(HotkeyType::ScreenRecorder, &c_rec)),
            MenuItem::new("Screen Recording (GIF)").on_select(move || tasks::run_job(HotkeyType::ScreenRecorderGIF, &c_gif)),
            MenuItem::new("Upload File...").on_select(move || tasks::upload_file_picker(&c_up)),
            MenuItem::separator(),
            MenuItem::new("Screenshots Folder").on_select(move || tasks::run_job(HotkeyType::OpenScreenshotsFolder, &c_folder)),
            MenuItem::new("Settings...").on_select(move || {
                if let Some(ui) = c_settings.try_ui() {
                    ui.settings_open.set(true);
                }
            }),
            MenuItem::new("Hotkeys...").on_select(move || {
                if let Some(ui) = c_hotkeys.try_ui() {
                    ui.hotkeys_open.set(true);
                }
            }),
            MenuItem::separator(),
            MenuItem::new("Quit").on_select(desktop::quit),
        ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_metadata_launch_options_and_hotkeys_are_configured() {
        assert_eq!(APP_ID, "com.kovaforge.sharex-lite");
        assert_eq!(APP_TITLE, "ShareX-Lite");
        let opts = state::LaunchOptions::parse(vec![
            "-portable".into(),
            "-silent".into(),
            "-RectangleRegion".into(),
        ]);
        assert!(opts.portable);
        assert!(opts.silent);
        assert_eq!(opts.initial_job, Some(HotkeyType::RectangleRegion));

        let exe_path = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let proc_opts = state::LaunchOptions::parse_process_args(vec![exe_path, "-sandbox".into()]);
        assert!(proc_opts.sandbox);
        assert!(proc_opts.files.is_empty());

        use sharex_core::input_key::{HotkeyInfo, InputKey};
        let mut list = Vec::new();
        hotkeys::ensure_lite_hotkey_slots(&mut list);
        assert_eq!(list.len(), 3);
        assert_eq!(hotkeys::to_nsh_keystroke(list[0].hotkey_info), None);
        assert_eq!(
            hotkeys::to_nsh_keystroke(HotkeyInfo::new(InputKey::new(120, true, true, false))).as_deref(),
            Some("ctrl+shift+f9")
        );
        assert_eq!(hotkeys::format_hotkey(list[0].hotkey_info), "Ctrl+PrintScreen");
        assert_eq!(hotkeys::format_hotkey(list[2].hotkey_info), "Shift+PrintScreen");
    }
}

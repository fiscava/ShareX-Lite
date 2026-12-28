//! ShareX-Lite's Native Shell (NSH) UI layer (SXLIP002 + SXLIP003).
//!
//! Pure Rust: no JavaScript VM, one native binary that calls ShareX-Lite's core crates directly.

pub mod about_window;
mod editor;
pub mod hotkeys;
pub mod hotkeys_wayland;
pub mod main_window;
pub mod recording;
pub mod region;
pub mod scrolling;
pub mod settings_window;
pub mod state;
pub mod tasks;
pub mod thumbs;
pub mod toast;
pub mod ui;
pub mod update_fx;

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

use nsh_core::{
    desktop::QuitMode,
    element::desktop::{self, MenuItem, on_reopen, set_quit_mode, set_tray, tray},
    prelude::*,
};
use sharex_core::enums::HotkeyType;
use sharex_ipc as single_instance;
use state::{AppController, controller};
use std::sync::Arc;

/// Desktop application identifier for Linux and Windows.
pub const APP_ID: &str = "com.kovaforge.sharex-lite";

/// Window title for the Unified Main Window.
pub const APP_TITLE: &str = "ShareX-Lite";

/// The app's UI set (`nsh.json` `"rust"`).
#[native_module("sharex/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// Starts ShareX-Lite's Native Shell runtime with pre-parsed options and an optional
/// already-claimed single-instance IPC listener.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub fn run_app(opts: state::LaunchOptions, listener: Option<single_instance::sys::Listener>) -> std::process::ExitCode {
    state::set_launch_options(opts.clone());
    let _ipc_cleanup = listener.as_ref().map(single_instance::sys::Listener::cleanup);
    let ctrl = state::init_controller();
    if let Some(listener) = listener {
        single_instance::serve(
            listener,
            Arc::new(move |req: single_instance::Request| {
                hotkeys::validate_forwarded(&req.args)?;
                hotkeys::handle_ipc_args(req.args, &ctrl);
                Ok(())
            }),
        );
    }

    let app_id = if opts.multi {
        format!("{APP_ID}.multi-{}", std::process::id())
    } else {
        APP_ID.to_owned()
    };
    #[cfg(target_os = "linux")]
    let desktop_entry = linux_desktop_entry::ensure(&app_id, opts.multi);
    let code: std::process::ExitCode = platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<App>().tokens(ui::sharex_tokens())),
        platform::AppOptions {
            title: APP_TITLE.to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id,
            size: (980, 660),
            ..Default::default()
        },
    )
    .into();
    hotkeys::shutdown_hotkeys();
    #[cfg(target_os = "linux")]
    if let Some(path) = desktop_entry.filter(|_| opts.multi) {
        let _ = std::fs::remove_file(path);
    }
    code
}

/// The desktop entry xdg-desktop-portal needs to know the app (it refuses a global shortcuts session for an app id with
/// no `<app id>.desktop`).
#[cfg(target_os = "linux")]
mod linux_desktop_entry {
    use std::path::PathBuf;

    /// Writes `~/.local/share/applications/<app id>.desktop` when there is none, returning its path when this call made it.
    pub fn ensure(app_id: &str, multi: bool) -> Option<PathBuf> {
        let dir = dirs::data_dir()?.join("applications");
        let path = dir.join(format!("{app_id}.desktop"));
        if path.exists() {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let exec = exe.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        let flags = if multi { " -multi" } else { "" };
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={}\nComment=Screen capture and upload\nExec=\"{exec}\"{flags}\nIcon=sharex\nTerminal=false\nNoDisplay=true\nCategories=Utility;\n",
            crate::APP_TITLE
        );
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, text).ok()?;
        Some(path)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn run_app(_opts: state::LaunchOptions, _listener: Option<single_instance::sys::Listener>) -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}

/// The app's root: tray-resident shell, SXLIP002 Unified Main Window, dialogs, and toast overlay.
#[component]
pub fn App() -> impl IntoElement {
    let ctrl = controller();
    let _ = ctrl.init_ui();
    ctrl.start_ui_pump();
    {
        let theme_opts = ctrl.core.lock().unwrap().config.theme_options.clone();
        let appearance = if theme_opts.use_system_theme {
            nsh_core::platform::Appearance::System
        } else if !theme_opts.is_dark() {
            nsh_core::platform::Appearance::Light
        } else {
            nsh_core::platform::Appearance::Dark
        };
        set_color_scheme(appearance);
    }
    let launch = state::launch_options();
    if launch.editor_only.is_none() {
        // ShareX-Lite stays resident in the system tray when its last window closes.
        set_quit_mode(QuitMode::Explicit);
        if !launch.no_tray {
            set_tray(tray_menu(ctrl.clone()));
        }
        if !launch.no_hotkeys {
            hotkeys::sync_global_shortcuts(&ctrl);
        }
    }

    let ctrl_reopen = ctrl.clone();
    on_reopen(move || ctrl_reopen.open_main_window());

    // Run initial CLI job, standalone editor, or file upload once the NSH loop is up.
    if let Some(editor_path) = launch.editor_only {
        let ctrl_boot = ctrl.clone();
        set_timeout(std::time::Duration::from_millis(20), move || {
            match editor_path {
                Some(path) => editor::open_editor_for_file(path, &ctrl_boot),
                None => {
                    let blank = image::RgbaImage::from_pixel(800, 600, image::Rgba([255, 255, 255, 255]));
                    let task = ctrl_boot.core.lock().unwrap().resolve_task(None, HotkeyType::ImageEditor);
                    editor::open_editor_for_capture(
                        blank,
                        sharex_core::task_helpers::TaskMetadata::default(),
                        task,
                        &ctrl_boot,
                    );
                }
            }
        });
    } else if launch.initial_job.is_some() || !launch.files.is_empty() {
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
        .child(about_window::about_dialog(ctrl.clone()))
        .child(region::region_windows(ctrl.clone()))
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
        .icon(about_window::logo_src().unwrap_or_else(|| ui::icon_src(sharex_icons::app::CAMERA)))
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
            MenuItem::new("Quit").on_select(|| {
                hotkeys::unregister_all_active_hotkeys();
                desktop::quit();
            }),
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
        // Print Screen is a key of an NSH shortcut (fork patch #2).
        assert_eq!(hotkeys::to_nsh_keystroke(list[0].hotkey_info).as_deref(), Some("ctrl+print"));
        assert_eq!(
            hotkeys::to_nsh_keystroke(HotkeyInfo::new(InputKey::new(120, true, true, false))).as_deref(),
            Some("ctrl+shift+f9")
        );
        assert_eq!(hotkeys::format_hotkey(list[0].hotkey_info), "Ctrl+PrintScreen");
        assert_eq!(hotkeys::format_hotkey(list[2].hotkey_info), "Shift+PrintScreen");
    }
}

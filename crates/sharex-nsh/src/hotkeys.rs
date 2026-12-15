//! Global hotkeys registration (bare-minimum Lite scope) and single-instance IPC dispatch.

use crate::state::{AppController, LaunchOptions};
use crate::tasks;
use nsh_core::{
    element::desktop::{register_global_shortcut, unregister_all_global_shortcuts},
    prelude::*,
};
use sharex_core::enums::HotkeyType;
use sharex_core::input_key::{HotkeyInfo, InputKey};
use sharex_core::settings::HotkeySettings;
use std::path::PathBuf;

/// Converts a ShareX `HotkeyInfo` into an NSH keystroke string (e.g. `"ctrl+print"`).
pub fn to_nsh_keystroke(info: HotkeyInfo) -> Option<String> {
    let key_code = info.hotkey.key_code();
    if key_code == 0 {
        return None;
    }
    let key_name = match key_code {
        // NSH 0.9.0 `desktop::Key` does not expose `PrintScreen` yet; skip OS registration cleanly
        // (Wayland compositors bind PrintScreen directly to `sharex-trigger`).
        44 => return None,
        27 => "escape".to_string(),
        32 => "space".to_string(),
        13 => "enter".to_string(),
        9 => "tab".to_string(),
        8 => "backspace".to_string(),
        45 => "insert".to_string(),
        46 => "delete".to_string(),
        36 => "home".to_string(),
        35 => "end".to_string(),
        33 => "pageup".to_string(),
        34 => "pagedown".to_string(),
        37 => "left".to_string(),
        38 => "up".to_string(),
        39 => "right".to_string(),
        40 => "down".to_string(),
        48..=57 => ((key_code as u8) as char).to_string(),
        65..=90 => ((key_code as u8).to_ascii_lowercase() as char).to_string(),
        112..=123 => format!("f{}", key_code - 111),
        _ => return None,
    };

    let mut parts = Vec::new();
    if info.hotkey.control() {
        parts.push("ctrl");
    }
    if info.hotkey.shift() {
        parts.push("shift");
    }
    if info.hotkey.alt() {
        parts.push("alt");
    }
    if info.win {
        parts.push("super");
    }
    parts.push(&key_name);
    Some(parts.join("+"))
}

/// Human-readable label for a ShareX `HotkeyInfo`.
pub fn format_hotkey(info: HotkeyInfo) -> String {
    if info.hotkey.key_code() == 0 {
        return "Unbound".into();
    }
    let mut parts: Vec<String> = Vec::new();
    if info.hotkey.control() {
        parts.push("Ctrl".into());
    }
    if info.hotkey.shift() {
        parts.push("Shift".into());
    }
    if info.hotkey.alt() {
        parts.push("Alt".into());
    }
    if info.win {
        parts.push("Super".into());
    }
    let code = info.hotkey.key_code();
    let key_label = match code {
        44 => "PrintScreen".into(),
        112..=123 => format!("F{}", code - 111),
        48..=57 | 65..=90 => ((code as u8) as char).to_string(),
        _ => format!("Key({code})"),
    };
    parts.push(key_label);
    parts.join("+")
}

/// Registers configured global shortcuts via NSH (`Windows`, `macOS`, `X11`).
/// On Wayland, compositor bindings invoke `sharex-trigger -<Job>` over `sharex-ipc`.
pub fn sync_global_shortcuts(ctrl: &AppController) {
    unregister_all_global_shortcuts();
    let (disabled, hotkeys) = {
        let guard = ctrl.core.lock().unwrap();
        (guard.config.disable_hotkeys, guard.hotkeys.hotkeys.clone())
    };
    if disabled {
        return;
    }
    for hk in hotkeys {
        if !is_lite_hotkey_job(hk.task_settings.job) {
            continue;
        }
        let Some(stroke) = to_nsh_keystroke(hk.hotkey_info) else {
            continue;
        };
        let job = hk.task_settings.job;
        let ctrl_c = ctrl.clone();
        let stroke_log = stroke.clone();
        let answer = register_global_shortcut(&stroke, move || {
            let disabled_fullscreen = ctrl_c.core.lock().unwrap().config.disable_hotkeys_on_fullscreen;
            if disabled_fullscreen && sharex_capture::is_active_window_fullscreen() {
                log::info!("suppressed hotkey {} while fullscreen window active", job.name());
                return;
            }
            tasks::run_job(job, &ctrl_c);
        });
        spawn(async move {
            if answer.await {
                log::debug!("registered global shortcut {stroke_log}");
            } else {
                log::info!("global shortcut not claimed by OS/compositor: {stroke_log}");
            }
        });
    }
}

pub fn is_lite_hotkey_job(job: HotkeyType) -> bool {
    matches!(
        job,
        HotkeyType::RectangleRegion
            | HotkeyType::ScrollingCapture
            | HotkeyType::ScreenRecorder
            | HotkeyType::ScreenRecorderGIF
    )
}

/// Ensures the hotkeys config contains the 3 bare-minimum Lite workflow slots if missing.
pub fn ensure_lite_hotkey_slots(hotkeys: &mut Vec<HotkeySettings>) {
    let required = [
        (HotkeyType::RectangleRegion, InputKey::new(InputKey::PRINT_SCREEN, true, false, false)),
        (HotkeyType::ScrollingCapture, InputKey::NONE),
        (HotkeyType::ScreenRecorder, InputKey::new(InputKey::PRINT_SCREEN, false, true, false)),
    ];
    for (job, default_key) in required {
        if !hotkeys.iter().any(|h| h.task_settings.job == job) {
            hotkeys.push(HotkeySettings::new(job, default_key));
        }
    }
}

/// Rejects process-startup flags and standalone CLI verbs over the single-instance IPC socket.
pub fn validate_forwarded(args: &[String]) -> Result<(), String> {
    let mut name_follows = false;
    for arg in args {
        if std::mem::take(&mut name_follows) {
            continue;
        }
        if arg.starts_with('-') || arg.starts_with('/') {
            let name = arg.trim_start_matches(['-', '/']);
            if name.eq_ignore_ascii_case("task") || name.eq_ignore_ascii_case("workflow") {
                name_follows = true;
                continue;
            }
            if crate::state::is_process_setup_flag(name)
                || ["diagnose", "export-profile", "help", "h", "?", "version"]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n))
            {
                return Err(format!("-{name} cannot be sent to a running ShareX"));
            }
        } else if matches!(arg.as_str(), "instance" | "route" | "upload") {
            return Err(format!("`{arg}` runs on its own, not in a running ShareX"));
        }
    }
    Ok(())
}

/// Handles forwarded IPC arguments from `sharex-trigger` or a second CLI launch.
pub fn handle_ipc_args(args: Vec<String>, ctrl: &AppController) {
    let opts = LaunchOptions::parse(args);
    ctrl.on_ui(move |ctrl| {
        if let Some(job) = opts.initial_job {
            tasks::run_job(job, ctrl);
            return;
        }
        if !opts.files.is_empty() {
            for path in opts.files {
                tasks::upload_local_file(PathBuf::from(path), None, ctrl);
            }
            return;
        }
        if !opts.silent {
            ctrl.open_main_window();
        }
    });
}

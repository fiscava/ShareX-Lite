//! Global hotkeys registration (bare-minimum Lite scope), key capture mapping,
//! and single-instance IPC dispatch.

use crate::hotkeys_wayland;
use crate::state::{AppController, HotkeyRegStatus, LaunchOptions};
use crate::tasks;
use nsh_core::{
    element::desktop::{register_global_shortcut, unregister_all_global_shortcuts},
    prelude::*,
};
use sharex_core::enums::HotkeyType;
use sharex_core::input_key::{HotkeyInfo, InputKey};
use sharex_core::settings::HotkeySettings;
use std::collections::HashMap;
use std::path::PathBuf;

/// Checks if a `KeyEvent` is strictly a modifier key press (`Ctrl`, `Shift`, `Alt`, `Meta`/`Super`).
pub fn is_modifier_key(key: &str, code: &str) -> bool {
    matches!(
        code,
        "ControlLeft"
            | "ControlRight"
            | "ShiftLeft"
            | "ShiftRight"
            | "AltLeft"
            | "AltRight"
            | "MetaLeft"
            | "MetaRight"
    ) || matches!(key, "Control" | "Shift" | "Alt" | "Meta" | "AltGraph")
}

/// Maps an NSH `KeyEvent` (`ev.key`, `ev.code`) to a Windows Forms virtual key code.
/// Prefers physical `code` when present so `Shift+<digit/punctuation>` stays layout-consistent.
pub fn nsh_key_to_vk(key: &str, code: &str) -> Option<i32> {
    if is_modifier_key(key, code) {
        return None;
    }

    if let Some(vk) = vk_from_dom_code(code) {
        return Some(vk);
    }

    vk_from_logical_key(key)
}

fn vk_from_dom_code(code: &str) -> Option<i32> {
    if let Some(rest) = code.strip_prefix("Key")
        && rest.len() == 1
    {
        let ch = rest.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase() as i32);
        }
    }
    if let Some(rest) = code.strip_prefix("Digit")
        && rest.len() == 1
    {
        let ch = rest.chars().next()?;
        if ch.is_ascii_digit() {
            return Some(ch as i32);
        }
    }
    if let Some(rest) = code.strip_prefix("Numpad") {
        if rest.len() == 1
            && let Some(ch) = rest.chars().next()
            && ch.is_ascii_digit()
        {
            return Some(96 + (ch as i32 - '0' as i32));
        }
        return match rest {
            "Multiply" => Some(106),
            "Add" => Some(107),
            "Subtract" => Some(109),
            "Decimal" => Some(110),
            "Divide" => Some(111),
            "Enter" => Some(13),
            _ => None,
        };
    }
    if let Some(rest) = code.strip_prefix('F')
        && let Ok(n) = rest.parse::<i32>()
        && (1..=24).contains(&n)
    {
        return Some(111 + n);
    }

    Some(match code {
        "Escape" => 27,
        "Space" => 32,
        "Enter" => 13,
        "Tab" => 9,
        "Backspace" => 8,
        "Insert" => 45,
        "Delete" => 46,
        "Home" => 36,
        "End" => 35,
        "PageUp" => 33,
        "PageDown" => 34,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "PrintScreen" => 44,
        "Pause" => 19,
        "CapsLock" => 20,
        "NumLock" => 144,
        "ScrollLock" => 145,
        "Semicolon" => 186,
        "Equal" => 187,
        "Comma" => 188,
        "Minus" => 189,
        "Period" => 190,
        "Slash" => 191,
        "Backquote" => 192,
        "BracketLeft" => 219,
        "Backslash" => 220,
        "BracketRight" => 221,
        "Quote" => 222,
        "IntlBackslash" => 226,
        "AudioVolumeMute" => 173,
        "AudioVolumeDown" => 174,
        "AudioVolumeUp" => 175,
        "MediaTrackNext" => 176,
        "MediaTrackPrevious" => 177,
        "MediaStop" => 178,
        "MediaPlayPause" => 179,
        _ => return None,
    })
}

fn vk_from_logical_key(key: &str) -> Option<i32> {
    if let Some(rest) = key.strip_prefix('F')
        && let Ok(n) = rest.parse::<i32>()
        && (1..=24).contains(&n)
    {
        return Some(111 + n);
    }
    match key {
        "Escape" => return Some(27),
        " " | "Space" => return Some(32),
        "Enter" => return Some(13),
        "Tab" => return Some(9),
        "Backspace" => return Some(8),
        "Insert" => return Some(45),
        "Delete" => return Some(46),
        "Home" => return Some(36),
        "End" => return Some(35),
        "PageUp" => return Some(33),
        "PageDown" => return Some(34),
        "ArrowLeft" => return Some(37),
        "ArrowUp" => return Some(38),
        "ArrowRight" => return Some(39),
        "ArrowDown" => return Some(40),
        "PrintScreen" | "Print" => return Some(44),
        "Pause" => return Some(19),
        "CapsLock" => return Some(20),
        "NumLock" => return Some(144),
        "ScrollLock" => return Some(145),
        "AudioVolumeMute" => return Some(173),
        "AudioVolumeDown" => return Some(174),
        "AudioVolumeUp" => return Some(175),
        "MediaTrackNext" => return Some(176),
        "MediaTrackPrevious" => return Some(177),
        "MediaStop" => return Some(178),
        "MediaPlayPause" => return Some(179),
        _ => {}
    }

    let mut chars = key.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return None;
    };
    Some(match ch {
        'a'..='z' | 'A'..='Z' => ch.to_ascii_uppercase() as i32,
        '0'..='9' => ch as i32,
        ';' | ':' => 186,
        '=' | '+' => 187,
        ',' | '<' => 188,
        '-' | '_' => 189,
        '.' | '>' => 190,
        '/' | '?' => 191,
        '`' | '~' => 192,
        '[' | '{' => 219,
        '\\' | '|' => 220,
        ']' | '}' => 221,
        '\'' | '"' => 222,
        _ => return None,
    })
}

/// Converts an NSH `KeyEvent` into `(HotkeyInfo, completed)`.
/// Modifier-only presses return `(HotkeyInfo { ..., win }, false)` so the UI can show live preview.
pub fn hotkey_from_nsh_event(ev: &KeyEvent) -> (HotkeyInfo, bool) {
    let ctrl = ev.modifiers.ctrl;
    let shift = ev.modifiers.shift;
    let alt = ev.modifiers.alt;
    let win = ev.modifiers.cmd;

    if let Some(vk) = nsh_key_to_vk(ev.key.as_str(), ev.code.as_str()) {
        let info = HotkeyInfo {
            hotkey: InputKey::new(vk, ctrl, shift, alt),
            win,
        };
        return (info, info.is_valid());
    }

    let mod_vk = if ctrl {
        InputKey::CONTROL_KEY
    } else if shift {
        InputKey::SHIFT_KEY
    } else if alt {
        InputKey::MENU
    } else {
        0
    };
    let info = HotkeyInfo {
        hotkey: InputKey::new(mod_vk, ctrl, shift, alt),
        win,
    };
    (info, false)
}

/// Converts a ShareX `HotkeyInfo` into an NSH keystroke string (e.g. `"ctrl+shift+f9"`).
pub fn to_nsh_keystroke(info: HotkeyInfo) -> Option<String> {
    if !info.is_valid() {
        return None;
    }
    let key_code = info.hotkey.key_code();
    let key_name = match key_code {
        // NSH 0.9.0 `desktop::Key` does not expose `PrintScreen` yet; skip OS registration cleanly
        // (Hyprland IPC or Wayland compositor snippets handle PrintScreen directly).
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
        112..=135 => format!("f{}", key_code - 111),
        186 => ";".to_string(),
        187 => "plus".to_string(),
        188 => ",".to_string(),
        189 => "minus".to_string(),
        190 => ".".to_string(),
        191 => "/".to_string(),
        192 => "`".to_string(),
        219 => "[".to_string(),
        220 => "\\".to_string(),
        221 => "]".to_string(),
        222 => "'".to_string(),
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
    let code = info.hotkey.key_code();
    if code == 0 && !info.win {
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
    if info.is_only_modifiers() {
        parts.push("...".into());
        return parts.join("+");
    }
    let key_label = match code {
        8 => "Backspace".into(),
        9 => "Tab".into(),
        13 => "Enter".into(),
        19 => "Pause".into(),
        20 => "CapsLock".into(),
        27 => "Escape".into(),
        32 => "Space".into(),
        33 => "PageUp".into(),
        34 => "PageDown".into(),
        35 => "End".into(),
        36 => "Home".into(),
        37 => "Left".into(),
        38 => "Up".into(),
        39 => "Right".into(),
        40 => "Down".into(),
        44 => "PrintScreen".into(),
        45 => "Insert".into(),
        46 => "Delete".into(),
        48..=57 | 65..=90 => ((code as u8) as char).to_string(),
        96..=105 => format!("NumPad{}", code - 96),
        106 => "NumPad*".into(),
        107 => "NumPad+".into(),
        109 => "NumPad-".into(),
        110 => "NumPad.".into(),
        111 => "NumPad/".into(),
        112..=135 => format!("F{}", code - 111),
        144 => "NumLock".into(),
        145 => "ScrollLock".into(),
        173 => "VolumeMute".into(),
        174 => "VolumeDown".into(),
        175 => "VolumeUp".into(),
        176 => "MediaNext".into(),
        177 => "MediaPrev".into(),
        178 => "MediaStop".into(),
        179 => "MediaPlayPause".into(),
        186 => ";".into(),
        187 => "=".into(),
        188 => ",".into(),
        189 => "-".into(),
        190 => ".".into(),
        191 => "/".into(),
        192 => "`".into(),
        219 => "[".into(),
        220 => "\\".into(),
        221 => "]".into(),
        222 => "'".into(),
        _ => InputKey::key_name(code)
            .map(str::to_string)
            .unwrap_or_else(|| format!("Key({code})")),
    };
    parts.push(key_label);
    parts.join("+")
}

fn vk_from_manual_token(token: &str) -> Option<i32> {
    let lower = token.to_ascii_lowercase();
    let named = match lower.as_str() {
        "print" | "printscreen" | "prtsc" | "prtscr" | "prntscrn" | "sysrq" => Some(44),
        "esc" | "escape" => Some(27),
        "space" | "spacebar" => Some(32),
        "enter" | "return" | "ret" => Some(13),
        "tab" => Some(9),
        "backspace" | "bksp" => Some(8),
        "ins" | "insert" => Some(45),
        "del" | "delete" => Some(46),
        "home" => Some(36),
        "end" => Some(35),
        "pgup" | "pageup" | "page_up" => Some(33),
        "pgdn" | "pagedown" | "page_down" => Some(34),
        "left" | "arrowleft" => Some(37),
        "up" | "arrowup" => Some(38),
        "right" | "arrowright" => Some(39),
        "down" | "arrowdown" => Some(40),
        "pause" | "break" => Some(19),
        "capslock" | "caps_lock" | "caps" => Some(20),
        "numlock" | "num_lock" => Some(144),
        "scrolllock" | "scroll_lock" | "scroll" => Some(145),
        "plus" | "=" | "equal" => Some(187),
        "minus" | "-" => Some(189),
        "comma" | "," => Some(188),
        "period" | "dot" | "." => Some(190),
        "slash" | "/" => Some(191),
        "backslash" | "\\" => Some(220),
        "semicolon" | ";" => Some(186),
        "quote" | "apostrophe" | "'" => Some(222),
        "grave" | "backquote" | "`" | "~" => Some(192),
        "bracketleft" | "[" => Some(219),
        "bracketright" | "]" => Some(221),
        "numpad*" | "kp_multiply" => Some(106),
        "numpad+" | "kp_add" => Some(107),
        "numpad-" | "kp_subtract" => Some(109),
        "numpad." | "kp_decimal" => Some(110),
        "numpad/" | "kp_divide" => Some(111),
        "volumemute" | "mute" => Some(173),
        "volumedown" => Some(174),
        "volumeup" => Some(175),
        "medianext" => Some(176),
        "mediaprev" | "mediaprevious" => Some(177),
        "mediastop" => Some(178),
        "mediaplaypause" | "playpause" => Some(179),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(n) = rest.parse::<i32>()
        && (1..=24).contains(&n)
    {
        return Some(111 + n);
    }
    if let Some(rest) = lower.strip_prefix("numpad").or_else(|| lower.strip_prefix("num"))
        && rest.len() == 1
        && let Some(ch) = rest.chars().next()
        && ch.is_ascii_digit()
    {
        return Some(96 + (ch as i32 - '0' as i32));
    }
    if token.len() == 1 {
        let ch = token.chars().next()?;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase() as i32);
        }
        if ch.is_ascii_digit() {
            return Some(ch as i32);
        }
    }
    InputKey::key_from_name(token).filter(|&vk| {
        vk != 0
            && vk != InputKey::CONTROL_KEY
            && vk != InputKey::SHIFT_KEY
            && vk != InputKey::MENU
    })
}

/// Parses a human-written shortcut chord such as `"Ctrl+Shift+F1"`, `"CTRL SHIFT, Print"`,
/// or `"Super+Space"` into a valid [`HotkeyInfo`].
pub fn parse_hotkey_str(raw: &str) -> Option<HotkeyInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Support trailing `+` key (e.g. `Ctrl++` or `Ctrl + +`).
    let (body, trailing_plus) = if let Some(prefix) = trimmed.strip_suffix("++") {
        (prefix, true)
    } else if let Some(prefix) = trimmed.strip_suffix(" +") {
        (prefix, true)
    } else {
        (trimmed, false)
    };

    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut win = false;
    let mut key_vk: Option<i32> = if trailing_plus { Some(187) } else { None };

    for part in body.split(['+', ',', ' ', '\t']).map(str::trim).filter(|s| !s.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "shift" => shift = true,
            "alt" | "option" | "opt" => alt = true,
            "super" | "win" | "windows" | "meta" | "cmd" | "command" => win = true,
            _ => {
                if key_vk.is_some() {
                    return None;
                }
                key_vk = Some(vk_from_manual_token(part)?);
            }
        }
    }

    let vk = key_vk?;
    let info = HotkeyInfo {
        hotkey: InputKey::new(vk, ctrl, shift, alt),
        win,
    };
    info.is_valid().then_some(info)
}

/// Unregisters all OS/compositor shortcuts (used while capturing a new hotkey or shutting down).
pub fn unregister_all_active_hotkeys() {
    unregister_all_global_shortcuts();
    #[cfg(target_os = "linux")]
    hotkeys_wayland::unbind_hyprland_owned();
}

/// Releases OS/compositor bindings that live outside NSH after the NSH event loop exits.
pub fn shutdown_hotkeys() {
    #[cfg(target_os = "linux")]
    hotkeys_wayland::unbind_hyprland_owned();
}

/// Registers configured global shortcuts via Hyprland IPC (when running under Hyprland)
/// or NSH (`register_global_shortcut` for Windows, macOS, X11, and XDG portal desktops).
pub fn sync_global_shortcuts(ctrl: &AppController) {
    unregister_all_active_hotkeys();
    let (disabled, hotkeys, launch) = {
        let guard = ctrl.core.lock().unwrap();
        let list: Vec<(usize, HotkeySettings)> = guard
            .hotkeys
            .hotkeys
            .iter()
            .enumerate()
            .filter(|(_, h)| is_lite_hotkey_job(h.task_settings.job))
            .map(|(i, h)| (i, h.clone()))
            .collect();
        (guard.config.disable_hotkeys, list, guard.launch.clone())
    };

    #[cfg(target_os = "linux")]
    if hotkeys_wayland::is_hyprland_ipc_available() {
        let (statuses, reasons) = hotkeys_wayland::sync_hyprland_hotkeys(&hotkeys, disabled, &launch);
        if let Some(ui) = ctrl.try_ui() {
            ui.hotkey_statuses.set(statuses);
            ui.hotkey_conflict_reasons.set(reasons);
        }
        return;
    }

    let wayland = hotkeys_wayland::is_wayland_session();
    let mut initial_statuses = HashMap::new();
    let initial_reasons = HashMap::new();
    if disabled {
        for (idx, _) in &hotkeys {
            initial_statuses.insert(*idx, HotkeyRegStatus::NotConfigured);
        }
        if let Some(ui) = ctrl.try_ui() {
            ui.hotkey_statuses.set(initial_statuses);
            ui.hotkey_conflict_reasons.set(initial_reasons);
        }
        return;
    }

    let mut pending = Vec::new();
    for (idx, hk) in hotkeys {
        if !hk.hotkey_info.is_valid() {
            initial_statuses.insert(idx, HotkeyRegStatus::NotConfigured);
            continue;
        }
        let Some(stroke) = to_nsh_keystroke(hk.hotkey_info) else {
            initial_statuses.insert(
                idx,
                if wayland {
                    HotkeyRegStatus::WaylandManual
                } else {
                    HotkeyRegStatus::Failed
                },
            );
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
        pending.push((idx, stroke_log, answer));
    }

    if let Some(ui) = ctrl.try_ui() {
        ui.hotkey_statuses.set(initial_statuses);
        ui.hotkey_conflict_reasons.set(initial_reasons);
    }

    for (idx, stroke_log, answer) in pending {
        let ctrl_status = ctrl.clone();
        spawn(async move {
            let ok = answer.await;
            if ok {
                log::debug!("registered global shortcut {stroke_log}");
            } else {
                log::info!("global shortcut not claimed by OS/compositor: {stroke_log}");
            }
            let status = if ok {
                HotkeyRegStatus::Registered
            } else if wayland {
                HotkeyRegStatus::WaylandManual
            } else {
                HotkeyRegStatus::Failed
            };
            ctrl_status.on_ui(move |ctrl| {
                if let Some(ui) = ctrl.try_ui() {
                    ui.hotkey_statuses.update(|map| {
                        map.insert(idx, status);
                    });
                    ui.hotkey_conflict_reasons.update(|map| {
                        if status == HotkeyRegStatus::Failed {
                            map.insert(idx, "In use by another shortcut or app".to_string());
                        } else {
                            map.remove(&idx);
                        }
                    });
                }
            });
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
    if !hotkeys
        .iter()
        .any(|h| h.task_settings.job == HotkeyType::RectangleRegion)
    {
        hotkeys.push(HotkeySettings::new(
            HotkeyType::RectangleRegion,
            InputKey::new(InputKey::PRINT_SCREEN, true, false, false),
        ));
    }
    if !hotkeys
        .iter()
        .any(|h| h.task_settings.job == HotkeyType::ScrollingCapture)
    {
        hotkeys.push(HotkeySettings::new(
            HotkeyType::ScrollingCapture,
            InputKey::NONE,
        ));
    }
    if !hotkeys.iter().any(|h| {
        matches!(
            h.task_settings.job,
            HotkeyType::ScreenRecorder | HotkeyType::ScreenRecorderGIF
        )
    }) {
        hotkeys.push(HotkeySettings::new(
            HotkeyType::ScreenRecorder,
            InputKey::new(InputKey::PRINT_SCREEN, false, true, false),
        ));
    }
}

/// Default Lite hotkey for a job when clicking Reset.
pub fn default_input_key_for_job(job: HotkeyType) -> InputKey {
    match job {
        HotkeyType::RectangleRegion => InputKey::new(InputKey::PRINT_SCREEN, true, false, false),
        HotkeyType::ScreenRecorder | HotkeyType::ScreenRecorderGIF => {
            InputKey::new(InputKey::PRINT_SCREEN, false, true, false)
        }
        _ => InputKey::NONE,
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

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::keymap::Modifiers;

    fn key_event(key: &str, code: &str, ctrl: bool, shift: bool, alt: bool, cmd: bool) -> KeyEvent {
        let mut ev = KeyEvent::default();
        ev.key = SharedString::from(key.to_string());
        ev.code = SharedString::from(code.to_string());
        ev.modifiers = Modifiers {
            ctrl,
            shift,
            alt,
            cmd,
            alt_graph: false,
        };
        ev
    }

    #[test]
    fn captures_nsh_key_events_and_modifier_previews() {
        let (mod_only, done) = hotkey_from_nsh_event(&key_event("Control", "ControlLeft", true, false, false, false));
        assert!(!done);
        assert_eq!(format_hotkey(mod_only), "Ctrl+...");

        let (print, done) = hotkey_from_nsh_event(&key_event("PrintScreen", "PrintScreen", true, true, false, false));
        assert!(done);
        assert_eq!(format_hotkey(print), "Ctrl+Shift+PrintScreen");

        let (f9, done) = hotkey_from_nsh_event(&key_event("F9", "F9", true, false, true, false));
        assert!(done);
        assert_eq!(to_nsh_keystroke(f9).as_deref(), Some("ctrl+alt+f9"));

        let (shifted_digit, done) = hotkey_from_nsh_event(&key_event("!", "Digit1", true, true, false, false));
        assert!(done);
        assert_eq!(format_hotkey(shifted_digit), "Ctrl+Shift+1");
        assert_eq!(to_nsh_keystroke(shifted_digit).as_deref(), Some("ctrl+shift+1"));

        let (minus, done) = hotkey_from_nsh_event(&key_event("-", "Minus", true, false, false, false));
        assert!(done);
        assert_eq!(format_hotkey(minus), "Ctrl+-");
        assert_eq!(to_nsh_keystroke(minus).as_deref(), Some("ctrl+minus"));
    }

    #[test]
    fn toggling_recorder_gif_does_not_duplicate_default_slot() {
        let mut slots = Vec::new();
        ensure_lite_hotkey_slots(&mut slots);
        assert_eq!(slots.len(), 3);
        slots[2].task_settings.job = HotkeyType::ScreenRecorderGIF;
        ensure_lite_hotkey_slots(&mut slots);
        assert_eq!(slots.len(), 3);
    }

    #[test]
    fn parses_manual_hotkey_chords() {
        let f1 = parse_hotkey_str("Ctrl+Shift+F1").unwrap();
        assert_eq!(format_hotkey(f1), "Ctrl+Shift+F1");
        assert_eq!(to_nsh_keystroke(f1).as_deref(), Some("ctrl+shift+f1"));

        let f1_ws = parse_hotkey_str("ctrl + shift + f1").unwrap();
        assert_eq!(f1, f1_ws);

        let hypr_style = parse_hotkey_str("CTRL SHIFT, Print").unwrap();
        assert_eq!(format_hotkey(hypr_style), "Ctrl+Shift+PrintScreen");

        let plus = parse_hotkey_str("Ctrl++").unwrap();
        assert_eq!(format_hotkey(plus), "Ctrl+=");
        assert_eq!(to_nsh_keystroke(plus).as_deref(), Some("ctrl+plus"));

        let minus = parse_hotkey_str("Ctrl+-").unwrap();
        assert_eq!(format_hotkey(minus), "Ctrl+-");

        let super_space = parse_hotkey_str("Super+Alt+Space").unwrap();
        assert_eq!(format_hotkey(super_space), "Alt+Super+Space");

        assert!(parse_hotkey_str("").is_none());
        assert!(parse_hotkey_str("Ctrl+Shift").is_none());
        assert!(parse_hotkey_str("Ctrl+NotAKey").is_none());
    }
}

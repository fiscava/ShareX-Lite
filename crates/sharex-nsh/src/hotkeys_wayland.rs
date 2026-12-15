//! Wayland compositor hotkey snippet helpers and live Hyprland IPC binding support.
//!
//! On Wayland, NSH's `register_global_shortcut` uses the XDG `GlobalShortcuts` portal
//! (which cannot bind `PrintScreen` in NSH 0.9.0 and requires an installed `.desktop` entry).
//! When running directly under Hyprland, `HyprIpc` binds configured chords cleanly over
//! Hyprland's UNIX socket without overwriting existing user/desktop bindings.

use crate::state::{HotkeyRegStatus, LaunchOptions};
use sharex_core::enums::HotkeyType;
use sharex_core::input_key::HotkeyInfo;
use sharex_core::settings::HotkeySettings;
use sharex_session::{Compositor, SessionProfile, SessionType};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

const SHAREX_LITE_TAG: &str = "(ShareX-Lite)";

/// Maps a Windows Forms key code to an XKB keysym name (without `XKB_KEY_`).
pub fn xkb_keysym(key: i32) -> Option<&'static str> {
    Some(match key {
        8 => "BackSpace",
        9 => "Tab",
        13 => "Return",
        19 => "Pause",
        20 => "Caps_Lock",
        27 => "Escape",
        32 => "space",
        33 => "Page_Up",
        34 => "Page_Down",
        35 => "End",
        36 => "Home",
        37 => "Left",
        38 => "Up",
        39 => "Right",
        40 => "Down",
        44 => "Print",
        45 => "Insert",
        46 => "Delete",
        48 => "0",
        49 => "1",
        50 => "2",
        51 => "3",
        52 => "4",
        53 => "5",
        54 => "6",
        55 => "7",
        56 => "8",
        57 => "9",
        65 => "a",
        66 => "b",
        67 => "c",
        68 => "d",
        69 => "e",
        70 => "f",
        71 => "g",
        72 => "h",
        73 => "i",
        74 => "j",
        75 => "k",
        76 => "l",
        77 => "m",
        78 => "n",
        79 => "o",
        80 => "p",
        81 => "q",
        82 => "r",
        83 => "s",
        84 => "t",
        85 => "u",
        86 => "v",
        87 => "w",
        88 => "x",
        89 => "y",
        90 => "z",
        96 => "KP_0",
        97 => "KP_1",
        98 => "KP_2",
        99 => "KP_3",
        100 => "KP_4",
        101 => "KP_5",
        102 => "KP_6",
        103 => "KP_7",
        104 => "KP_8",
        105 => "KP_9",
        106 => "KP_Multiply",
        107 => "KP_Add",
        109 => "KP_Subtract",
        110 => "KP_Decimal",
        111 => "KP_Divide",
        112 => "F1",
        113 => "F2",
        114 => "F3",
        115 => "F4",
        116 => "F5",
        117 => "F6",
        118 => "F7",
        119 => "F8",
        120 => "F9",
        121 => "F10",
        122 => "F11",
        123 => "F12",
        124 => "F13",
        125 => "F14",
        126 => "F15",
        127 => "F16",
        128 => "F17",
        129 => "F18",
        130 => "F19",
        131 => "F20",
        132 => "F21",
        133 => "F22",
        134 => "F23",
        135 => "F24",
        144 => "Num_Lock",
        145 => "Scroll_Lock",
        173 => "XF86AudioMute",
        174 => "XF86AudioLowerVolume",
        175 => "XF86AudioRaiseVolume",
        176 => "XF86AudioNext",
        177 => "XF86AudioPrev",
        178 => "XF86AudioStop",
        179 => "XF86AudioPlay",
        186 => "semicolon",
        187 => "equal",
        188 => "comma",
        189 => "minus",
        190 => "period",
        191 => "slash",
        192 => "grave",
        219 => "bracketleft",
        220 => "backslash",
        221 => "bracketright",
        222 => "apostrophe",
        226 => "less",
        _ => return None,
    })
}

pub const HYPR_MOD_SHIFT: u32 = 1;
pub const HYPR_MOD_CTRL: u32 = 4;
pub const HYPR_MOD_ALT: u32 = 8;
pub const HYPR_MOD_SUPER: u32 = 64;

pub fn hypr_modmask(info: &HotkeyInfo) -> u32 {
    let mut mask = 0;
    if info.hotkey.shift() {
        mask |= HYPR_MOD_SHIFT;
    }
    if info.hotkey.control() {
        mask |= HYPR_MOD_CTRL;
    }
    if info.hotkey.alt() {
        mask |= HYPR_MOD_ALT;
    }
    if info.win {
        mask |= HYPR_MOD_SUPER;
    }
    mask
}

pub fn hypr_mods_string(info: &HotkeyInfo) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(4);
    if info.hotkey.control() {
        parts.push("CTRL");
    }
    if info.hotkey.shift() {
        parts.push("SHIFT");
    }
    if info.hotkey.alt() {
        parts.push("ALT");
    }
    if info.win {
        parts.push("SUPER");
    }
    parts.join(" ")
}

pub fn hypr_lua_chord(info: &HotkeyInfo) -> Option<String> {
    if !info.is_valid() {
        return None;
    }
    let key = xkb_keysym(info.hotkey.key_code())?;
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if info.hotkey.control() {
        parts.push("CTRL");
    }
    if info.hotkey.shift() {
        parts.push("SHIFT");
    }
    if info.hotkey.alt() {
        parts.push("ALT");
    }
    if info.win {
        parts.push("SUPER");
    }
    parts.push(key);
    Some(parts.join(" + "))
}

pub fn lua_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => out.push(' '),
            c if c.is_control() => {}
            other => out.push(other),
        }
    }
    out
}

pub fn sanitize_hypr_description(desc: &str) -> String {
    let clean: String = desc
        .chars()
        .map(|c| match c {
            ',' => ';',
            '\r' | '\n' => ' ',
            other => other,
        })
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        format!("ShareX-Lite {SHAREX_LITE_TAG}")
    } else {
        format!("{trimmed} {SHAREX_LITE_TAG}")
    }
}

pub fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/')) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

pub fn trigger_command_for_job(job: HotkeyType, launch: &LaunchOptions) -> String {
    let exe = std::env::current_exe().ok();
    let trigger_bin = exe
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.join("sharex-trigger")))
        .filter(|p| p.is_file());
    let bin_path = trigger_bin
        .or(exe)
        .map(|p| shell_quote(&p.to_string_lossy()))
        .unwrap_or_else(|| "sharex-trigger".to_string());

    let mut args = vec![bin_path];
    if launch.portable {
        args.push("-portable".to_string());
    }
    if launch.sandbox {
        args.push("-sandbox".to_string());
    }
    args.push(format!("-{}", job.name()));
    args.join(" ")
}

fn sway_combo(info: &HotkeyInfo) -> Option<String> {
    if !info.is_valid() {
        return None;
    }
    let key = xkb_keysym(info.hotkey.key_code())?;
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if info.hotkey.control() {
        parts.push("Ctrl");
    }
    if info.hotkey.shift() {
        parts.push("Shift");
    }
    if info.hotkey.alt() {
        parts.push("Mod1");
    }
    if info.win {
        parts.push("Mod4");
    }
    parts.push(key);
    Some(parts.join("+"))
}

pub fn is_wayland_session() -> bool {
    SessionProfile::detect().session_type == SessionType::Wayland
}

pub fn current_compositor() -> Compositor {
    SessionProfile::detect().compositor
}

/// Builds a copyable compositor keybinding snippet for all configured Lite hotkeys.
pub fn build_wayland_snippet(hotkeys: &[HotkeySettings], compositor: &Compositor) -> String {
    let entries: Vec<&HotkeySettings> = hotkeys
        .iter()
        .filter(|hk| {
            crate::hotkeys::is_lite_hotkey_job(hk.task_settings.job)
                && hk.hotkey_info.is_valid()
                && xkb_keysym(hk.hotkey_info.hotkey.key_code()).is_some()
        })
        .collect();

    let mut lines = Vec::new();
    match compositor {
        Compositor::Hyprland => {
            lines.push("# Hyprland (~/.config/hypr/bindings.conf or bindings.lua)".to_string());
            if entries.is_empty() {
                lines.push("# bind = CTRL, Print, exec, sharex-trigger -RectangleRegion".to_string());
            } else {
                for hk in entries {
                    if let Some(key) = xkb_keysym(hk.hotkey_info.hotkey.key_code()) {
                        let mods = hypr_mods_string(&hk.hotkey_info);
                        lines.push(format!(
                            "bind = {mods}, {key}, exec, sharex-trigger -{}",
                            hk.task_settings.job.name()
                        ));
                    }
                }
            }
        }
        Compositor::Sway => {
            lines.push("# Sway (~/.config/sway/config)".to_string());
            if entries.is_empty() {
                lines.push("# bindsym Ctrl+Print exec sharex-trigger -RectangleRegion".to_string());
            } else {
                for hk in entries {
                    if let Some(combo) = sway_combo(&hk.hotkey_info) {
                        lines.push(format!(
                            "bindsym {combo} exec sharex-trigger -{}",
                            hk.task_settings.job.name()
                        ));
                    }
                }
            }
        }
        Compositor::Gnome | Compositor::Kde => {
            let title = if *compositor == Compositor::Gnome {
                "# GNOME Settings -> Keyboard -> Custom Shortcuts"
            } else {
                "# KDE System Settings -> Shortcuts -> Add New -> Command or Script"
            };
            lines.push(title.to_string());
            if entries.is_empty() {
                lines.push("# Command: sharex-trigger -RectangleRegion".to_string());
            } else {
                for hk in entries {
                    lines.push(format!(
                        "{}: sharex-trigger -{}  [{}]",
                        hk.task_settings.display_name(),
                        hk.task_settings.job.name(),
                        crate::hotkeys::format_hotkey(hk.hotkey_info)
                    ));
                }
            }
        }
        other => {
            lines.push(format!("# Wayland ({}) compositor shortcuts", other.name()));
            if entries.is_empty() {
                lines.push("# sharex-trigger -RectangleRegion".to_string());
            } else {
                for hk in entries {
                    lines.push(format!(
                        "{} -> sharex-trigger -{}",
                        crate::hotkeys::format_hotkey(hk.hotkey_info),
                        hk.task_settings.job.name()
                    ));
                }
            }
        }
    }
    lines.join("\n")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HyprBind {
    pub modmask: u32,
    pub key: String,
    pub dispatcher: String,
    pub arg: String,
    pub description: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyprKeyState {
    TakenByOther,
    LeftBehind,
    Free,
}

pub fn parse_hypr_binds(json: &str) -> Vec<HyprBind> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            Some(HyprBind {
                modmask: obj.get("modmask")?.as_u64()? as u32,
                key: obj.get("key")?.as_str()?.to_string(),
                dispatcher: obj.get("dispatcher").and_then(|d| d.as_str()).unwrap_or_default().to_string(),
                arg: obj.get("arg").and_then(|a| a.as_str()).unwrap_or_default().to_string(),
                description: obj.get("description").and_then(|d| d.as_str()).unwrap_or_default().to_string(),
            })
        })
        .collect()
}

pub fn classify_hypr_key(existing_binds: &[HyprBind], modmask: u32, key: &str, description: &str) -> HyprKeyState {
    let on_chord: Vec<&HyprBind> = existing_binds
        .iter()
        .filter(|b| b.modmask == modmask && b.key.eq_ignore_ascii_case(key))
        .collect();
    if on_chord.is_empty() {
        return HyprKeyState::Free;
    }
    let ours = |b: &&HyprBind| {
        b.description.ends_with(SHAREX_LITE_TAG)
            && (b.description == description || b.dispatcher.contains("exec"))
    };
    if on_chord.iter().all(ours) {
        HyprKeyState::LeftBehind
    } else {
        HyprKeyState::TakenByOther
    }
}

pub fn conflict_owner(existing_binds: &[HyprBind], modmask: u32, key: &str) -> Option<String> {
    existing_binds
        .iter()
        .find(|b| {
            b.modmask == modmask
                && b.key.eq_ignore_ascii_case(key)
                && !b.description.ends_with(SHAREX_LITE_TAG)
        })
        .map(|b| {
            let desc = b.description.trim();
            if !desc.is_empty() {
                desc.to_string()
            } else {
                format!("{} {}", b.dispatcher, b.arg).trim().to_string()
            }
        })
        .filter(|s| !s.is_empty())
}

#[derive(Clone, Debug)]
enum OwnedHyprBind {
    Keyword { mods: String, key: String },
    Lua { chord: String },
}

#[derive(Default)]
struct HyprBindStore {
    owned: Vec<OwnedHyprBind>,
}

static HYPR_STORE: Mutex<HyprBindStore> = Mutex::new(HyprBindStore { owned: Vec::new() });

fn hypr_socket_path() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok()?;
    if sig.trim().is_empty() || runtime.trim().is_empty() {
        return None;
    }
    let sock = PathBuf::from(runtime).join("hypr").join(sig).join(".socket.sock");
    sock.exists().then_some(sock)
}

fn hypr_send(sock: &PathBuf, request: &str) -> Option<String> {
    let mut stream = UnixStream::connect(sock).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    stream.write_all(request.as_bytes()).ok()?;
    let mut out = String::new();
    stream.read_to_string(&mut out).ok()?;
    Some(out)
}

pub fn is_hyprland_ipc_available() -> bool {
    hypr_socket_path().is_some()
}

pub fn unbind_hyprland_owned() {
    let owned = {
        let mut store = HYPR_STORE.lock().unwrap();
        std::mem::take(&mut store.owned)
    };
    if owned.is_empty() {
        return;
    }
    let Some(sock) = hypr_socket_path() else {
        return;
    };
    for bind in owned {
        let req = match bind {
            OwnedHyprBind::Keyword { mods, key } => format!("/keyword unbind {mods}, {key}"),
            OwnedHyprBind::Lua { chord } => format!("/eval hl.unbind(\"{}\")", lua_escape(&chord)),
        };
        let _ = hypr_send(&sock, &req);
    }
}

pub fn sync_hyprland_hotkeys(
    hotkeys: &[(usize, HotkeySettings)],
    disabled: bool,
    launch: &LaunchOptions,
) -> (HashMap<usize, HotkeyRegStatus>, HashMap<usize, String>) {
    unbind_hyprland_owned();
    let mut statuses = HashMap::new();
    let mut reasons = HashMap::new();
    if disabled {
        for (idx, _) in hotkeys {
            statuses.insert(*idx, HotkeyRegStatus::NotConfigured);
        }
        return (statuses, reasons);
    }
    let Some(sock) = hypr_socket_path() else {
        for (idx, hk) in hotkeys {
            let st = if hk.hotkey_info.is_valid() {
                HotkeyRegStatus::WaylandManual
            } else {
                HotkeyRegStatus::NotConfigured
            };
            statuses.insert(*idx, st);
        }
        return (statuses, reasons);
    };

    let mut known_binds = hypr_send(&sock, "j/binds")
        .map(|j| parse_hypr_binds(&j))
        .unwrap_or_default();
    let mut held: Vec<(u32, String)> = Vec::new();
    let mut newly_owned = Vec::new();

    for (idx, hk) in hotkeys {
        if !hk.hotkey_info.is_valid() {
            statuses.insert(*idx, HotkeyRegStatus::NotConfigured);
            continue;
        }
        let Some(key) = xkb_keysym(hk.hotkey_info.hotkey.key_code()) else {
            statuses.insert(*idx, HotkeyRegStatus::Failed);
            reasons.insert(*idx, "Unsupported key for Hyprland IPC".to_string());
            continue;
        };
        let modmask = hypr_modmask(&hk.hotkey_info);
        if held.iter().any(|(m, k)| *m == modmask && k.eq_ignore_ascii_case(key)) {
            statuses.insert(*idx, HotkeyRegStatus::Failed);
            reasons.insert(*idx, "Duplicate shortcut in ShareX-Lite".to_string());
            continue;
        }
        let desc = sanitize_hypr_description(&hk.task_settings.display_name());
        let mods = hypr_mods_string(&hk.hotkey_info);
        let chord = hypr_lua_chord(&hk.hotkey_info).unwrap_or_else(|| key.to_string());

        let state = classify_hypr_key(&known_binds, modmask, key, &desc);
        if state == HyprKeyState::LeftBehind {
            let _ = hypr_send(&sock, &format!("/keyword unbind {mods}, {key}"));
            let _ = hypr_send(&sock, &format!("/eval hl.unbind(\"{}\")", lua_escape(&chord)));
            known_binds.retain(|b| !(b.modmask == modmask && b.key.eq_ignore_ascii_case(key)));
        } else if state == HyprKeyState::TakenByOther {
            let owner = conflict_owner(&known_binds, modmask, key);
            log::warn!(
                "hotkey {} not bound: chord already in use by Hyprland{}",
                crate::hotkeys::format_hotkey(hk.hotkey_info),
                owner.as_deref().map(|o| format!(" ({o})")).unwrap_or_default(),
            );
            statuses.insert(*idx, HotkeyRegStatus::Failed);
            reasons.insert(
                *idx,
                owner
                    .map(|o| format!("In use by: {o}"))
                    .unwrap_or_else(|| "Already in use by Hyprland".to_string()),
            );
            continue;
        }

        let cmd = trigger_command_for_job(hk.task_settings.job, launch);
        let kw_req = format!("/keyword bindd {mods}, {key}, {desc}, exec, {cmd}");
        let lua_req = format!(
            "/eval hl.bind(\"{}\", hl.dsp.exec_cmd(\"{}\"), {{ description = \"{}\" }})",
            lua_escape(&chord),
            lua_escape(&cmd),
            lua_escape(&desc),
        );

        let bound_as = if hypr_send(&sock, &kw_req).is_some_and(|r| r.trim() == "ok") {
            Some(OwnedHyprBind::Keyword { mods, key: key.to_string() })
        } else if hypr_send(&sock, &lua_req).is_some_and(|r| r.trim() == "ok") {
            Some(OwnedHyprBind::Lua { chord })
        } else {
            None
        };

        if let Some(owned) = bound_as {
            log::info!(
                "bound Hyprland hotkey {} -> {}",
                crate::hotkeys::format_hotkey(hk.hotkey_info),
                hk.task_settings.job.name()
            );
            newly_owned.push(owned);
            held.push((modmask, key.to_string()));
            known_binds.push(HyprBind {
                modmask,
                key: key.to_string(),
                dispatcher: "exec".to_string(),
                arg: cmd,
                description: desc,
            });
            statuses.insert(*idx, HotkeyRegStatus::Registered);
        } else {
            statuses.insert(*idx, HotkeyRegStatus::Failed);
            reasons.insert(*idx, "Hyprland rejected binding".to_string());
        }
    }

    HYPR_STORE.lock().unwrap().owned.extend(newly_owned);
    (statuses, reasons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_core::input_key::InputKey;

    #[test]
    fn snippet_and_collision_detection_work() {
        let hks = vec![
            HotkeySettings::new(
                HotkeyType::RectangleRegion,
                InputKey::new(InputKey::PRINT_SCREEN, true, false, false),
            ),
            HotkeySettings::new(
                HotkeyType::ScrollingCapture,
                InputKey::new(120, true, true, false),
            ),
        ];
        let hypr = build_wayland_snippet(&hks, &Compositor::Hyprland);
        assert!(hypr.contains("bind = CTRL, Print, exec, sharex-trigger -RectangleRegion"));
        assert!(hypr.contains("bind = CTRL SHIFT, F9, exec, sharex-trigger -ScrollingCapture"));

        let sway = build_wayland_snippet(&hks, &Compositor::Sway);
        assert!(sway.contains("bindsym Ctrl+Print exec sharex-trigger -RectangleRegion"));

        let binds_json = r#"[
            {"modmask": 1, "key": "Print", "dispatcher": "HL.Dispatcher(exec_cmd)", "arg": "1", "description": "Omarchy screenshot"},
            {"modmask": 4, "key": "F9", "dispatcher": "exec", "arg": "sharex", "description": "Capture region (ShareX-Lite)"}
        ]"#;
        let binds = parse_hypr_binds(binds_json);
        assert_eq!(
            classify_hypr_key(&binds, HYPR_MOD_SHIFT, "Print", "Screen recording (ShareX-Lite)"),
            HyprKeyState::TakenByOther
        );
        assert_eq!(
            conflict_owner(&binds, HYPR_MOD_SHIFT, "Print").as_deref(),
            Some("Omarchy screenshot")
        );
        assert_eq!(
            classify_hypr_key(&binds, HYPR_MOD_CTRL, "F9", "Capture region (ShareX-Lite)"),
            HyprKeyState::LeftBehind
        );
        assert_eq!(
            classify_hypr_key(&binds, HYPR_MOD_CTRL, "Print", "Capture region (ShareX-Lite)"),
            HyprKeyState::Free
        );
    }
}

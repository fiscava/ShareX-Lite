//! Wayland compositor keybinding snippets for the Settings window.
//!
//! The shortcuts themselves are registered through NSH's `register_global_shortcut`: the desktop portal, and on Hyprland
//! the fork's `global` binds (see `hotkeys.rs`). These helpers only write the static `sharex-trigger` bindings a user can
//! paste into a compositor config.

use crate::state::LaunchOptions;
use sharex_core::enums::HotkeyType;
use sharex_core::input_key::HotkeyInfo;
use sharex_core::settings::HotkeySettings;
use sharex_session::{Compositor, SessionProfile, SessionType};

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

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_core::input_key::InputKey;

    #[test]
    fn snippets_name_the_trigger_for_each_compositor() {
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
    }
}

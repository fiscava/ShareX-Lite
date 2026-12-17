//! Polished two-column About window for ShareX-Lite, modelled on upstream ShareX's AboutWindow
//! with build-time runtime and dependency versions (Native Shell, Rust compiler, core crates).

use crate::state::AppController;
use crate::ui;
use nsh_base::{button, theme};
use nsh_core::{
    desktop::{WindowAttributes, WindowKind},
    element::{
        ImageSrc,
        desktop::{self},
        open_url, set_clipboard_text,
    },
    prelude::*,
};
use sharex_core::settings::SHAREX_VERSION;
use sharex_core::updater::UpdatePhase;
use std::sync::OnceLock;

const LOGO_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

const NSH_VERSION: &str = env!("SHAREX_NSH_VERSION");
const NSH_REV: &str = env!("SHAREX_NSH_REV");
const RUSTC_VERSION: &str = env!("SHAREX_RUSTC_VERSION");
const DEP_IMAGE: &str = env!("SHAREX_DEP_IMAGE");
const DEP_TINY_SKIA: &str = env!("SHAREX_DEP_TINY_SKIA");
const DEP_RESVG: &str = env!("SHAREX_DEP_RESVG");
const DEP_XCAP: &str = env!("SHAREX_DEP_XCAP");
const DEP_RUSQLITE: &str = env!("SHAREX_DEP_RUSQLITE");
const DEP_UREQ: &str = env!("SHAREX_DEP_UREQ");

struct AboutLink {
    label: &'static str,
    url: &'static str,
}

const TEAM_LINKS: &[AboutLink] = &[
    AboutLink { label: "Jaex", url: "https://github.com/Jaex" },
    AboutLink { label: "McoreD", url: "https://github.com/McoreD" },
];

const PROJECT_LINKS: &[AboutLink] = &[
    AboutLink { label: "ShareX-Lite", url: "https://github.com/fiscava/ShareX-Lite" },
    AboutLink { label: "Changelog", url: "https://github.com/fiscava/ShareX-Lite/blob/main/CHANGELOG.md" },
    AboutLink { label: "Native Shell Fork", url: "https://github.com/ShareX/nsh" },
    AboutLink { label: "Upstream ShareX", url: "https://github.com/ShareX/ShareX" },
    AboutLink { label: "Website", url: "https://getsharex.com" },
    AboutLink { label: "Discord", url: "https://discord.gg/ShareX" },
    AboutLink { label: "X", url: "https://x.com/ShareX" },
];

fn ui_backend_label() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Win32 + Direct2D / DirectWrite"
    }
    #[cfg(target_os = "macos")]
    {
        "AppKit + Core Animation / CoreText"
    }
    #[cfg(target_os = "linux")]
    {
        "GTK 4 + Pango (Wayland layer-shell)"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        "Native Shell"
    }
}

fn platform_label() -> String {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    format!("{os} ({})", std::env::consts::ARCH)
}

fn logo_src() -> Option<ImageSrc> {
    static DECODED: OnceLock<Option<(u32, u32, Vec<u8>)>> = OnceLock::new();
    let data = DECODED.get_or_init(|| {
        image::load_from_memory(LOGO_PNG)
            .ok()
            .map(|img| {
                let rgba = img.into_rgba8();
                let (w, h) = rgba.dimensions();
                (w, h, rgba.into_raw())
            })
    });
    data.as_ref()
        .map(|(w, h, bytes)| ImageSrc::rgba(*w, *h, bytes.clone()))
}

fn system_info_text(personal_folder: &str) -> String {
    format!(
        "\
ShareX-Lite v{app_ver} (Core {SHAREX_VERSION})
Platform: {platform}
UI Backend: {backend}
Native Shell (NSH): {NSH_VERSION} ({NSH_REV})
Rust Compiler: {RUSTC_VERSION}
Dependencies: xcap {DEP_XCAP}, image {DEP_IMAGE}, tiny-skia {DEP_TINY_SKIA}, resvg {DEP_RESVG}, rusqlite {DEP_RUSQLITE}, ureq {DEP_UREQ}
Data Folder: {personal_folder}",
        app_ver = env!("CARGO_PKG_VERSION"),
        platform = platform_label(),
        backend = ui_backend_label(),
    )
}

fn link_row(label: &'static str, url: &'static str) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .py(px(2.0))
        .child(
            text(label)
                .w(px(145.0))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground),
        )
        .child(
            button()
                .on_press(move || {
                    let _ = open_url(url);
                })
                .flex_1()
                .min_w_0()
                .py(px(1.0))
                .hover(|s| s.opacity(0.8))
                .child(
                    text(url)
                        .text_xs()
                        .underline()
                        .text_color(move || theme().primary)
                        .truncate(),
                ),
        )
}

fn dep_row(label: &'static str, value: impl Into<SharedString>, url: Option<&'static str>) -> impl IntoElement {
    let value: SharedString = value.into();
    let val_el: AnyElement = if let Some(href) = url {
        button()
            .on_press(move || {
                let _ = open_url(href);
            })
            .flex_1()
            .min_w_0()
            .py(px(1.0))
            .hover(|s| s.opacity(0.8))
            .child(
                text(value)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .underline()
                    .text_color(move || theme().primary)
                    .truncate(),
            )
            .into_element()
    } else {
        text(value)
            .flex_1()
            .min_w_0()
            .text_xs()
            .text_color(move || theme().foreground)
            .truncate()
            .into_element()
    };

    view()
        .flex_row()
        .items_center()
        .gap_3()
        .py(px(2.0))
        .child(
            text(label)
                .w(px(145.0))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground),
        )
        .child(val_el)
}

pub fn about_dialog(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let mut attrs = WindowAttributes::for_kind(WindowKind::Dialog);
    attrs.resizable = Some(true);
    attrs.close_on_escape = Some(true);
    attrs.min_size = Some(Some(size(px(640.0), px(460.0))));

    desktop::window()
        .id("about")
        .parent("main")
        .kind(WindowKind::Dialog)
        .title("About ShareX-Lite")
        .default_size(size(px(780.0), px(540.0)))
        .attributes(attrs)
        .open(move || ui_sig.about_open.get())
        .on_open_change(move |ev| ui_sig.about_open.set(ev.open))
        .content(move || {
            let personal_path = ctrl.core.lock().unwrap().paths.personal_folder.clone();
            let personal = personal_path.display().to_string();
            let personal_open = personal_path.clone();
            let sys_info = system_info_text(&personal);
            let copied = signal(false);
            let ctrl_check = ctrl.clone();
            let ctrl_stage = ctrl.clone();
            let ctrl_restart = ctrl.clone();

            view()
                .flex_1()
                .flex_row()
                .bg(move || theme().background)
                .on_key_down(move |ev: &KeyEvent| {
                    if ev.key == "Escape" {
                        ui_sig.about_open.set(false);
                    }
                })
                // Left brand sidebar (matching upstream ShareX AboutWindow side panel)
                .child(
                    view()
                        .w(px(240.0))
                        .p_5()
                        .gap_3()
                        .border_r_1()
                        .border_color(move || theme().border)
                        .bg(move || theme().card)
                        .items_center()
                        .justify_between()
                        .child(
                            view()
                                .items_center()
                                .gap_2p5()
                                .pt_3()
                                .when_some(logo_src(), |v, src| {
                                    v.child(
                                        image(src)
                                            .w(px(108.0))
                                            .h(px(108.0))
                                            .object_fit(ResizeMode::Contain),
                                    )
                                })
                                .child(
                                    text("ShareX-Lite")
                                        .text_xl()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(move || theme().foreground),
                                )
                                .child(
                                    view()
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded(px(99.0))
                                        .border_1()
                                        .border_color(move || theme().border)
                                        .bg(move || theme().muted)
                                        .child(
                                            text(format!("v{}", env!("CARGO_PKG_VERSION")))
                                                .text_xs()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme().primary),
                                        ),
                                )
                                .child(
                                    text(platform_label())
                                        .text_xs()
                                        .text_color(move || theme().muted_foreground),
                                )
                                .child(
                                    text("Fast, native screen capture, recording, annotation, and upload.")
                                        .text_xs()
                                        .text_center()
                                        .text_color(move || theme().muted_foreground),
                                ),
                        )
                        .child(
                            view()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .child(
                                    button()
                                        .on_press(move || {
                                            let _ = set_clipboard_text(sys_info.clone());
                                            copied.set(true);
                                            set_timeout(std::time::Duration::from_secs(2), move || {
                                                copied.set(false);
                                            });
                                        })
                                        .h(px(28.0))
                                        .px(px(12.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(move || theme().border)
                                        .bg(move || theme().secondary)
                                        .hover(|s| s.opacity(0.9))
                                        .active(|s| s.opacity(0.75))
                                        .flex_row()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            text(move || if copied.get() { "Copied!" } else { "Copy System Info" })
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || theme().secondary_foreground),
                                        ),
                                )
                                .child(
                                    text("GPL-3.0-or-later")
                                        .text_xs()
                                        .text_color(move || theme().muted_foreground),
                                )
                                .child(
                                    text("© ShareX Team & Contributors")
                                        .text_xs()
                                        .text_color(move || theme().muted_foreground),
                                ),
                        ),
                )
                // Right scrollable details & links
                .child(
                    view()
                        .flex_1()
                        .min_w_0()
                        .child(
                            scroll()
                                .flex_1()
                                .p_5()
                                .child(
                                    view()
                                        .gap_3p5()
                                        .child(
                                            ui::section_card("Updates (A/B Slots)")
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_3()
                                                        .py(px(2.0))
                                                        .child(
                                                            text("Active Slot")
                                                                .w(px(145.0))
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(move || theme().muted_foreground),
                                                        )
                                                        .child(
                                                            text(move || {
                                                                let u = ui_sig.update_status.get();
                                                                format!(
                                                                    "{} · v{}",
                                                                    u.active_slot.label(),
                                                                    env!("CARGO_PKG_VERSION")
                                                                )
                                                            })
                                                            .text_xs()
                                                            .text_color(move || theme().foreground),
                                                        ),
                                                )
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_3()
                                                        .py(px(2.0))
                                                        .child(
                                                            text("Status")
                                                                .w(px(145.0))
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(move || theme().muted_foreground),
                                                        )
                                                        .child(
                                                            text(move || {
                                                                let u = ui_sig.update_status.get();
                                                                u.message.unwrap_or_else(|| {
                                                                    format!(
                                                                        "Up to date (v{})",
                                                                        env!("CARGO_PKG_VERSION")
                                                                    )
                                                                })
                                                            })
                                                            .flex_1()
                                                            .text_xs()
                                                            .text_color(move || theme().muted_foreground),
                                                        ),
                                                )
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_2()
                                                        .pt_1()
                                                        .child(
                                                            button()
                                                                .on_press(move || ctrl_check.check_for_updates())
                                                                .h(px(28.0))
                                                                .px(px(12.0))
                                                                .rounded(px(6.0))
                                                                .bg(move || theme().primary)
                                                                .hover(|s| s.opacity(0.9))
                                                                .active(|s| s.opacity(0.8))
                                                                .flex_row()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(
                                                                    text(move || {
                                                                        if ui_sig.update_status.get().phase
                                                                            == UpdatePhase::Checking
                                                                        {
                                                                            "Checking…"
                                                                        } else {
                                                                            "Check for Updates"
                                                                        }
                                                                    })
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(move || theme().primary_foreground),
                                                                ),
                                                        )
                                                        .child(
                                                            button()
                                                                .on_press(move || ctrl_stage.stage_preview_update())
                                                                .h(px(28.0))
                                                                .px(px(12.0))
                                                                .rounded(px(6.0))
                                                                .border_1()
                                                                .border_color(move || theme().border)
                                                                .bg(move || theme().secondary)
                                                                .hover(|s| s.opacity(0.9))
                                                                .active(|s| s.opacity(0.75))
                                                                .flex_row()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(
                                                                    text("Stage & Preview Restart Effect")
                                                                        .text_xs()
                                                                        .font_weight(FontWeight::MEDIUM)
                                                                        .text_color(move || theme().secondary_foreground),
                                                                ),
                                                        )
                                                        .child(when(
                                                            move || {
                                                                ui_sig.update_status.get().phase
                                                                    == UpdatePhase::Ready
                                                            },
                                                            move || {
                                                                let c_now = ctrl_restart.clone();
                                                                button()
                                                                    .on_press(move || c_now.download_or_restart_update())
                                                                    .h(px(28.0))
                                                                    .px(px(12.0))
                                                                    .rounded(px(6.0))
                                                                    .bg(move || theme().primary)
                                                                    .hover(|s| s.opacity(0.9))
                                                                    .active(|s| s.opacity(0.8))
                                                                    .flex_row()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .child(
                                                                        text("Restart Now")
                                                                            .text_xs()
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                            .text_color(move || theme().primary_foreground),
                                                                    )
                                                            },
                                                        )),
                                                ),
                                        )
                                        .child(
                                            ui::section_card("Dependencies & Runtime")
                                                .child(dep_row(
                                                    "Native Shell (NSH)",
                                                    format!("v{NSH_VERSION} ({NSH_REV})"),
                                                    Some("https://github.com/ShareX/nsh"),
                                                ))
                                                .child(dep_row("UI Backend", ui_backend_label(), None))
                                                .child(dep_row("Rust Compiler", RUSTC_VERSION, None))
                                                .child(dep_row("ShareX Core", format!("v{SHAREX_VERSION}"), None))
                                                .child(dep_row("Screen Capture", format!("xcap {DEP_XCAP}"), None))
                                                .child(dep_row(
                                                    "Imaging & SVG",
                                                    format!("image {DEP_IMAGE} · tiny-skia {DEP_TINY_SKIA} · resvg {DEP_RESVG}"),
                                                    None,
                                                ))
                                                .child(dep_row(
                                                    "History & HTTP",
                                                    format!("rusqlite {DEP_RUSQLITE} · ureq {DEP_UREQ}"),
                                                    None,
                                                )),
                                        )
                                        .child(
                                            ui::section_card("Team")
                                                .children(TEAM_LINKS.iter().map(|l| link_row(l.label, l.url))),
                                        )
                                        .child(
                                            ui::section_card("Links")
                                                .children(PROJECT_LINKS.iter().map(|l| link_row(l.label, l.url))),
                                        )
                                        .child(
                                            ui::section_card("Storage").child(
                                                view()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        text("Data folder")
                                                            .w(px(145.0))
                                                            .text_xs()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(move || theme().muted_foreground),
                                                    )
                                                    .child(
                                                        text(personal)
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_xs()
                                                            .text_color(move || theme().foreground)
                                                            .truncate(),
                                                    )
                                                    .child(ui::secondary_btn("Open", move || {
                                                        let _ = open_path(&personal_open);
                                                    })),
                                            ),
                                        ),
                                ),
                        )
                        // Footer bar
                        .child(
                            view()
                                .px_5()
                                .py_3()
                                .border_t_1()
                                .border_color(move || theme().border)
                                .flex_row()
                                .justify_end()
                                .child(ui::primary_btn("Close", move || {
                                    ui_sig.about_open.set(false);
                                })),
                        ),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_time_dependency_versions_are_populated() {
        assert!(!NSH_VERSION.is_empty() && NSH_VERSION != "unknown", "NSH_VERSION={NSH_VERSION}");
        assert!(!NSH_REV.is_empty() && NSH_REV != "unknown", "NSH_REV={NSH_REV}");
        assert!(NSH_VERSION.starts_with("0.10.0"), "expected NSH 0.10.0, got {NSH_VERSION}");
        assert!(!DEP_IMAGE.is_empty() && DEP_IMAGE != "unknown");
        assert!(!DEP_XCAP.is_empty() && DEP_XCAP != "unknown");
        assert!(!DEP_RUSQLITE.is_empty() && DEP_RUSQLITE != "unknown");
    }

    #[test]
    fn logo_decodes_from_embedded_png() {
        assert!(logo_src().is_some());
    }
}

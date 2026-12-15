//! Non-activating capture/upload toast overlay (SXLIP003).

use crate::state::{AppController, ToastItem};
use crate::tasks;
use crate::ui;
use nsh_base::theme;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind, WindowPointerEvents, WindowPosition},
    element::desktop::{self, displays},
    prelude::*,
};

const TOAST_WIDTH: f32 = 360.0;
const TOAST_HEIGHT: f32 = 112.0;
const TOAST_MARGIN: f32 = 16.0;

fn toast_position() -> WindowPosition {
    let list = displays();
    let target = list.iter().find(|d| d.primary).or_else(|| list.first());
    if let Some(d) = target {
        let vb = d.visible_bounds;
        let x = (vb.origin.x.0 + vb.size.width.0 - TOAST_WIDTH - TOAST_MARGIN).max(vb.origin.x.0);
        let y = (vb.origin.y.0 + vb.size.height.0 - TOAST_HEIGHT - TOAST_MARGIN).max(vb.origin.y.0);
        WindowPosition::At(point(px(x), px(y)))
    } else {
        WindowPosition::Center
    }
}

pub fn show_toast(ctrl: &AppController, item: ToastItem, duration_secs: f32) {
    if ctrl.try_ui().is_none() {
        return;
    }
    let toast_id = item.id;
    ctrl.on_ui(move |ctrl| {
        let Some(ui_sig) = ctrl.try_ui() else {
            return;
        };
        ui_sig.toast.set(Some(item));
        if duration_secs > 0.0 {
            let ms = (duration_secs.clamp(1.5, 30.0) * 1000.0) as u64;
            set_timeout(
                std::time::Duration::from_millis(ms),
                move || {
                    if ui_sig.toast.get_untracked().is_some_and(|t| t.id == toast_id) {
                        ui_sig.toast.set(None);
                    }
                },
            );
        }
    });
}

/// Declarative non-activating `WindowKind::Overlay` toast mounted by `App`.
pub fn toast_window(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let is_open = move || ui_sig.toast.get().is_some();

    let mut attrs = WindowAttributes::for_kind(WindowKind::Overlay);
    attrs.pointer_events = Some(WindowPointerEvents::BoxNone);
    attrs.shadow = Some(true);

    desktop::window()
        .id("capture-toast")
        .kind(WindowKind::Overlay)
        .default_size(size(px(TOAST_WIDTH), px(TOAST_HEIGHT)))
        .default_position(toast_position())
        .attributes(attrs)
        .open(is_open)
        .on_open_change(move |ev| {
            if !ev.open {
                ui_sig.toast.set(None);
            }
        })
        .content(move || toast_content(ctrl.clone()))
}

fn toast_content(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_copy_img = ctrl.clone();
    let ctrl_copy_url = ctrl.clone();
    let ctrl_thumb = ctrl.clone();

    view()
        .flex_1()
        .p_3()
        .gap_2()
        .rounded(px(10.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .flex_row()
        .items_center()
        .child(
            view()
                .w(px(76.0))
                .h(px(76.0))
                .rounded(px(6.0))
                .overflow_hidden()
                .bg(move || theme().muted)
                .items_center()
                .justify_center()
                .child(dynamic(move || {
                    let _ = ui_sig.thumb_tick.get();
                    let Some(item) = ui_sig.toast.get() else {
                        return view().into_element();
                    };
                    if let Some(tid) = item.timeline_id
                        && let Some(thumb) = ctrl_thumb.thumbs.get_session_thumb(tid)
                    {
                        return image(thumb.to_image_src())
                            .w(px(76.0))
                            .h(px(76.0))
                            .object_fit(ResizeMode::Cover)
                            .into_element();
                    }
                    if let Some(path) = item.file_path.as_deref()
                        && path.exists()
                    {
                        let notify = ctrl_thumb.clone();
                        if let Some(thumb) = ctrl_thumb.thumbs.get_or_decode_file(path, move || notify.bump_thumbs()) {
                            return image(thumb.to_image_src())
                                .w(px(76.0))
                                .h(px(76.0))
                                .object_fit(ResizeMode::Cover)
                                .into_element();
                        }
                    }
                    ui::icon_svg(sharex_icons::app::IMAGE, 24.0).into_element()
                })),
        )
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(
                    text(move || ui_sig.toast.get().map(|t| t.title).unwrap_or_default())
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground)
                        .truncate(),
                )
                .child(
                    text(move || ui_sig.toast.get().map(|t| t.subtitle).unwrap_or_default())
                        .text_xs()
                        .text_color(move || theme().muted_foreground)
                        .truncate(),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .mt_1()
                        .child(when(
                            move || ui_sig.toast.get().and_then(|t| t.url).is_some(),
                            move || {
                                let ctrl = ctrl_copy_url.clone();
                                ui::pill_btn("Copy URL", || false, move || {
                                    if let Some(url) = ui_sig.toast.get_untracked().and_then(|t| t.url) {
                                        tasks::copy_text_value(&url, &ctrl);
                                    }
                                })
                            },
                        ))
                        .child(ui::pill_btn("Copy", || false, move || {
                            if let Some(item) = ui_sig.toast.get_untracked() {
                                tasks::copy_toast_image(&item, &ctrl_copy_img);
                            }
                        }))
                        .child(ui::pill_btn("Open", || false, move || {
                            if let Some(item) = ui_sig.toast.get_untracked() {
                                if let Some(url) = item.url.as_deref().filter(|u| !u.is_empty()) {
                                    let _ = open_url(url);
                                } else if let Some(path) = item.file_path {
                                    let _ = open_path(&path);
                                }
                            }
                        }))
                        .child(ui::pill_btn("Dismiss", || false, move || {
                            ui_sig.toast.set(None);
                        })),
                ),
        )
}

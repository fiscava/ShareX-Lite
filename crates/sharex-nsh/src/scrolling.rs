//! Scrolling capture workflow and live stitch preview dialog (Stage 3).

use crate::state::AppController;
use crate::tasks;
use crate::ui;
use image::RgbaImage;
use nsh_base::theme;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind},
    element::{ImageSrc, desktop},
    prelude::*,
};
use sharex_capture::PixelRect;
use sharex_capture::scrolling::{self, ScreenTarget, ScrollingOptions, ScrollingStatus};
use sharex_core::enums::HotkeyType;
use sharex_core::task_helpers::TaskMetadata;
use sharex_imaging::resize_preview;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

struct ScrollSession {
    stop: Arc<AtomicBool>,
    result: Option<RgbaImage>,
    status: ScrollingStatus,
}

static SCROLL_SESSION: Mutex<Option<ScrollSession>> = Mutex::new(None);

/// Starts scrolling capture for the selected desktop rectangle and optional native window handle.
pub fn start_scrolling_capture(ctrl: &AppController, rect: PixelRect, window_handle: u64) {
    stop_active_scroll();

    let stop = Arc::new(AtomicBool::new(false));
    *SCROLL_SESSION.lock().unwrap() = Some(ScrollSession {
        stop: Arc::clone(&stop),
        result: None,
        status: ScrollingStatus::Failed,
    });

    if let Some(ui_sig) = ctrl.try_ui() {
        ui_sig.scroll_status.set("Scrolling and stitching...".into());
        ui_sig.scroll_dims.set(format!("{} x {}", rect.width, rect.height));
        ui_sig.scroll_preview.set(None);
        ui_sig.scroll_done.set(false);
        ui_sig.scroll_open.set(true);
    }

    let ctrl_bg = ctrl.clone();
    std::thread::Builder::new()
        .name("sharex-scrolling-capture".into())
        .spawn(move || {
            let mut target = ScreenTarget { rect, window: window_handle };
            let options = ScrollingOptions::default();
            let mut frames = 0usize;
            let (status, final_img) = scrolling::run(&mut target, &options, &stop, |stitched| {
                frames += 1;
                let (w, h) = stitched.dimensions();
                let tw = w.min(420).max(1);
                let th = ((h as f32 * (tw as f32 / w.max(1) as f32)).round() as u32).max(1);
                let preview = resize_preview(stitched, tw, th);
                let src = ImageSrc::rgba(preview.width(), preview.height(), preview.into_raw());
                ctrl_bg.on_ui(move |c| {
                    if let Some(ui) = c.try_ui() {
                        ui.scroll_status.set(format!("Stitched frame {frames}..."));
                        ui.scroll_dims.set(format!("{w} x {h} px"));
                        ui.scroll_preview.set(Some(src));
                    }
                });
            });

            if let Some(ref img) = final_img {
                let (w, h) = img.dimensions();
                let tw = w.min(520).max(1);
                let th = ((h as f32 * (tw as f32 / w.max(1) as f32)).round() as u32).max(1);
                let preview = resize_preview(img, tw, th);
                let src = ImageSrc::rgba(preview.width(), preview.height(), preview.into_raw());
                if let Some(session) = SCROLL_SESSION.lock().unwrap().as_mut() {
                    session.result = Some(img.clone());
                    session.status = status;
                }
                ctrl_bg.on_ui(move |c| {
                    if let Some(ui) = c.try_ui() {
                        ui.scroll_done.set(true);
                        ui.scroll_dims.set(format!("{w} x {h} px"));
                        ui.scroll_preview.set(Some(src));
                        ui.scroll_status.set(match status {
                            ScrollingStatus::Successful => "Scrolling capture complete.".into(),
                            ScrollingStatus::PartiallySuccessful => "Scrolling capture stopped early (partial match).".into(),
                            ScrollingStatus::Failed => "Scrolling capture could not stitch further frames.".into(),
                        });
                    }
                });
            } else {
                ctrl_bg.on_ui(move |c| {
                    if let Some(ui) = c.try_ui() {
                        ui.scroll_done.set(true);
                        ui.scroll_status.set("Scrolling capture produced no stitched image.".into());
                    }
                });
            }
        })
        .ok();
}

fn stop_active_scroll() {
    if let Some(s) = SCROLL_SESSION.lock().unwrap().as_ref() {
        s.stop.store(true, Ordering::Relaxed);
    }
}

fn save_and_close(ctrl: &AppController) {
    stop_active_scroll();
    let img = SCROLL_SESSION.lock().unwrap().take().and_then(|s| s.result);
    if let Some(ui) = ctrl.try_ui() {
        ui.scroll_open.set(false);
    }
    if let Some(image) = img {
        let ctrl_bg = ctrl.clone();
        std::thread::Builder::new()
            .name("sharex-scroll-complete".into())
            .spawn(move || {
                let task = ctrl_bg.core.lock().unwrap().resolve_task(None, HotkeyType::ScrollingCapture);
                let meta = TaskMetadata {
                    image_size: Some(image.dimensions()),
                    window_title: None,
                    process_name: None,
                };
                tasks::complete_captured_image(image, meta, task, &ctrl_bg);
            })
            .ok();
    }
}

fn cancel_and_close(ctrl: &AppController) {
    stop_active_scroll();
    *SCROLL_SESSION.lock().unwrap() = None;
    if let Some(ui) = ctrl.try_ui() {
        ui.scroll_open.set(false);
    }
}

/// Floating dialog showing live stitched scrolling-capture progress and Save/Cancel controls.
pub fn scrolling_dialog(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let is_open = move || ui_sig.scroll_open.get();
    let attrs = WindowAttributes::for_kind(WindowKind::Dialog);

    let ctrl_close = ctrl.clone();
    let ctrl_body = ctrl;

    desktop::window()
        .id("scrolling-capture")
        .title("Scrolling Capture")
        .kind(WindowKind::Dialog)
        .default_size(size(px(460.0), px(520.0)))
        .attributes(attrs)
        .open(is_open)
        .on_open_change(move |ev| {
            if !ev.open {
                cancel_and_close(&ctrl_close);
            }
        })
        .content(move || render_scroll_body(ctrl_body.clone()))
}

fn render_scroll_body(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let c_stop = ctrl.clone();
    let c_save = ctrl.clone();
    let c_cancel = ctrl;

    view()
        .w_full()
        .h_full()
        .p_4()
        .gap_3()
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(move || ui_sig.scroll_status.get()).text_sm().font_weight(FontWeight::SEMIBOLD).text_color(move || theme().foreground))
                .child(text(move || ui_sig.scroll_dims.get()).text_xs().text_color(move || theme().muted_foreground)),
        )
        .child(
            view()
                .flex_1()
                .rounded(px(8.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .items_center()
                .justify_center()
                .p_2()
                .child(when(
                    move || ui_sig.scroll_preview.get().is_some(),
                    move || {
                        let src = ui_sig.scroll_preview.get().unwrap();
                        image(src).w_full().h_full().object_fit(ResizeMode::Contain)
                    },
                )),
        )
        .child(
            view()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(when(
                    move || !ui_sig.scroll_done.get(),
                    move || {
                        let stop = c_stop.clone();
                        ui::secondary_btn("Stop Scrolling", move || {
                            stop_active_scroll();
                            if let Some(ui) = stop.try_ui() {
                                ui.scroll_status.set("Stopping...".into());
                            }
                        })
                    },
                ))
                .child(ui::secondary_btn("Cancel", move || cancel_and_close(&c_cancel)))
                .child(ui::primary_btn("Save Capture", move || save_and_close(&c_save))),
        )
}

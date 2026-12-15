//! Cross-platform region capture coordinator and non-Wayland NSH overlay fallback (Stage 3).

use crate::editor;
use crate::recording;
use crate::scrolling;
use crate::state::AppController;
use crate::tasks;
use image::RgbaImage;
use nsh_core::{
    desktop::{WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowMode, WindowPosition},
    element::{ImageSrc, desktop::{self, displays}},
    prelude::*,
};
use sharex_capture::{PixelRect, Screenshot};
use sharex_core::enums::{AfterCaptureTasks, HotkeyType};
use sharex_core::task_helpers::TaskMetadata;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionPurpose {
    CaptureScreenshot,
    ScrollingCapture,
    ScreenRecord { is_gif: bool },
}

#[derive(Clone, Debug)]
pub enum RegionOutcome {
    Selected {
        rect: PixelRect,
        image: RgbaImage,
        window: Option<u64>,
    },
    Cancelled,
}

#[derive(Clone)]
pub struct FallbackRegionState {
    pub purpose: RegionPurpose,
    pub screenshot: Arc<Screenshot>,
    pub drag_start: Option<(f32, f32)>,
    pub pointer_pt: (f32, f32),
    pub disp_origin: (f32, f32),
    pub disp_size: (f32, f32),
    pub scale_x: f32,
    pub scale_y: f32,
    pub surface_src: Option<ImageSrc>,
}

static FALLBACK_SESSION: Mutex<Option<FallbackRegionState>> = Mutex::new(None);

/// Captures the frozen virtual screen off the UI thread, then opens either the Linux Wayland
/// `gtk4-layer-shell` multi-monitor overlay or the cross-platform NSH overlay window.
pub fn start_region_capture(ctrl: &AppController, purpose: RegionPurpose) {
    let ctrl = ctrl.clone();
    let include_cursor = ctrl.core.lock().unwrap().config.default_task_settings.capture().show_cursor;
    ctrl.set_status(Some("Preparing region capture...".into()));
    std::thread::Builder::new()
        .name("sharex-region-grab".into())
        .spawn(move || {
            match sharex_capture::capture_all_with_cursor(include_cursor) {
                Ok(shot) => {
                    let shot = Arc::new(shot);
                    ctrl.on_ui(move |c| {
                        c.set_status(None);
                        present_overlay(c, purpose, shot);
                    });
                }
                Err(e) => {
                    log::error!("region screenshot capture failed: {e:#}");
                    ctrl.set_status(Some(format!("Region capture failed: {e}")));
                }
            }
        })
        .ok();
}

fn present_overlay(ctrl: &AppController, purpose: RegionPurpose, screenshot: Arc<Screenshot>) {
    #[cfg(all(target_os = "linux", has_gtk4_layer_shell))]
    {
        let ctrl_fb = ctrl.clone();
        crate::region_layer::open_wayland_overlay(
            screenshot,
            ctrl.clone(),
            move |c, outcome| finish_region_outcome(c, purpose, outcome),
            move |c, ss| open_fallback_overlay(c, purpose, ss),
        );
        let _ = ctrl_fb;
    }
    #[cfg(not(all(target_os = "linux", has_gtk4_layer_shell)))]
    {
        open_fallback_overlay(ctrl, purpose, screenshot);
    }
}

fn open_fallback_overlay(ctrl: &AppController, purpose: RegionPurpose, screenshot: Arc<Screenshot>) {
    let list = displays();
    let target_disp = list.iter().find(|d| d.primary).or_else(|| list.first()).cloned();
    let (disp_x, disp_y, disp_w, disp_h) = target_disp
        .map(|d| {
            (
                d.bounds.origin.x.0,
                d.bounds.origin.y.0,
                d.bounds.size.width.0.max(640.0),
                d.bounds.size.height.0.max(480.0),
            )
        })
        .unwrap_or_else(|| {
            let b = screenshot.bounds();
            (0.0, 0.0, b.width.max(640) as f32, b.height.max(480) as f32)
        });

    let crop_rect = screenshot
        .monitors
        .iter()
        .find(|m| m.primary)
        .or_else(|| screenshot.monitors.first())
        .map(|m| m.bounds)
        .unwrap_or_else(|| screenshot.bounds());

    let crop = screenshot.crop(crop_rect).unwrap_or_else(|| screenshot.image.clone());
    let scale_x = crop.width().max(1) as f32 / disp_w;
    let scale_y = crop.height().max(1) as f32 / disp_h;
    let src = ImageSrc::rgba(crop.width(), crop.height(), crop.into_raw());

    *FALLBACK_SESSION.lock().unwrap() = Some(FallbackRegionState {
        purpose,
        screenshot,
        drag_start: None,
        pointer_pt: (disp_w * 0.5, disp_h * 0.5),
        disp_origin: (disp_x, disp_y),
        disp_size: (disp_w, disp_h),
        scale_x,
        scale_y,
        surface_src: Some(src),
    });
    if let Some(ui) = ctrl.try_ui() {
        ui.region_tick.update(|n| *n = n.wrapping_add(1));
        ui.region_open.set(true);
    }
}

pub fn finish_region_outcome(ctrl: &AppController, purpose: RegionPurpose, outcome: RegionOutcome) {
    let RegionOutcome::Selected { rect, image, window } = outcome else {
        return;
    };
    match purpose {
        RegionPurpose::CaptureScreenshot => {
            let (task, meta) = {
                let guard = ctrl.core.lock().unwrap();
                let task = guard.resolve_task(None, HotkeyType::RectangleRegion);
                let win_info = window.and_then(|h| {
                    sharex_capture::window_by_handle(h).map(|(w, _)| (w.title, sharex_capture::process_name(w.pid)))
                });
                let meta = TaskMetadata {
                    image_size: Some(image.dimensions()),
                    window_title: win_info.as_ref().map(|(t, _)| t.clone()),
                    process_name: win_info.as_ref().map(|(_, p)| p.clone()),
                };
                (task, meta)
            };
            if task.after_capture_job.contains(AfterCaptureTasks::AnnotateImage) {
                editor::open_editor_for_capture(image, meta, task, ctrl);
            } else {
                let ctrl_bg = ctrl.clone();
                std::thread::Builder::new()
                    .name("sharex-region-complete".into())
                    .spawn(move || tasks::complete_captured_image(image, meta, task, &ctrl_bg))
                    .ok();
            }
        }
        RegionPurpose::ScrollingCapture => {
            scrolling::start_scrolling_capture(ctrl, rect, window.unwrap_or(0));
        }
        RegionPurpose::ScreenRecord { is_gif } => {
            recording::start_screen_recording(ctrl, rect, is_gif);
        }
    }
}

/// Declarative cross-platform NSH fullscreen region overlay fallback (`Windows`, `macOS`, `X11`).
pub fn region_fallback_window(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let is_open = move || ui_sig.region_open.get();

    let mut attrs = WindowAttributes::for_kind(WindowKind::Panel);
    attrs.frame = Some(WindowFrameStyle::None);
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.resizable = Some(false);
    attrs.movable = Some(false);
    attrs.closable = Some(true);
    attrs.close_on_escape = Some(true);

    let ctrl_close = ctrl.clone();
    let ctrl_content = ctrl;

    desktop::window()
        .id("region-overlay")
        .title("Region Capture")
        .kind(WindowKind::Panel)
        .default_mode(WindowMode::FullScreen)
        .default_position(WindowPosition::At(point(px(0.0), px(0.0))))
        .attributes(attrs)
        .open(is_open)
        .on_open_change(move |ev| {
            if !ev.open {
                ui_sig.region_open.set(false);
                *FALLBACK_SESSION.lock().unwrap() = None;
            }
        })
        .on_close_press(move |_| {
            ui_sig.region_open.set(false);
            *FALLBACK_SESSION.lock().unwrap() = None;
        })
        .content(move || render_fallback_content(ctrl_content.clone(), ctrl_close.clone()))
}

fn render_fallback_content(ctrl: AppController, _ctrl_close: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let surface_src = FALLBACK_SESSION
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|s| s.surface_src.clone());

    let ctrl_down = ctrl.clone();
    let ctrl_move = ctrl.clone();
    let ctrl_up = ctrl.clone();
    let ctrl_key = ctrl;

    let sel_box = move || -> Option<(f32, f32, f32, f32)> {
        let _ = ui_sig.region_tick.get();
        let guard = FALLBACK_SESSION.lock().unwrap();
        let st = guard.as_ref()?;
        let a = st.drag_start?;
        let b = st.pointer_pt;
        let x = a.0.min(b.0);
        let y = a.1.min(b.1);
        let w = (a.0 - b.0).abs();
        let h = (a.1 - b.1).abs();
        (w > 2.0 && h > 2.0).then_some((x, y, w, h))
    };

    view()
        .w_full()
        .h_full()
        .relative()
        .focusable(true)
        .on_key_down(move |ev: &KeyEvent| {
            if ev.key == "Escape" {
                ui_sig.region_open.set(false);
                *FALLBACK_SESSION.lock().unwrap() = None;
            }
        })
        .on_press_down(move |ev: &PressEvent| {
            {
                let mut guard = FALLBACK_SESSION.lock().unwrap();
                if let Some(st) = guard.as_mut() {
                    let p = (ev.position.x.0, ev.position.y.0);
                    st.drag_start = Some(p);
                    st.pointer_pt = p;
                }
            }
            if let Some(ui) = ctrl_down.try_ui() {
                ui.region_tick.update(|n| *n = n.wrapping_add(1));
            }
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let changed = {
                let mut guard = FALLBACK_SESSION.lock().unwrap();
                if let Some(st) = guard.as_mut() {
                    st.pointer_pt = (ev.position.x.0, ev.position.y.0);
                    st.drag_start.is_some()
                } else {
                    false
                }
            };
            if changed {
                if let Some(ui) = ctrl_move.try_ui() {
                    ui.region_tick.update(|n| *n = n.wrapping_add(1));
                }
            }
        })
        .on_mouse_up(move |ev: &MouseEvent| {
            let end = (ev.position.x.0, ev.position.y.0);
            let taken = {
                let mut guard = FALLBACK_SESSION.lock().unwrap();
                let outcome = guard.as_mut().and_then(|st| {
                    let start = st.drag_start.take()?;
                    let lx = start.0.min(end.0);
                    let ly = start.1.min(end.1);
                    let lw = (start.0 - end.0).abs();
                    let lh = (start.1 - end.1).abs();
                    if lw < 6.0 || lh < 6.0 {
                        return None;
                    }
                    let origin = st.screenshot.origin;
                    let rect = PixelRect {
                        x: origin.0 + (lx * st.scale_x).round() as i32,
                        y: origin.1 + (ly * st.scale_y).round() as i32,
                        width: (lw * st.scale_x).round().max(1.0) as u32,
                        height: (lh * st.scale_y).round().max(1.0) as u32,
                    };
                    let image = st.screenshot.crop(rect)?;
                    Some((st.purpose, RegionOutcome::Selected { rect, image, window: None }))
                });
                if outcome.is_some() {
                    *guard = None;
                }
                outcome
            };
            if let Some((purpose, outcome)) = taken {
                if let Some(ui) = ctrl_up.try_ui() {
                    ui.region_open.set(false);
                }
                finish_region_outcome(&ctrl_up, purpose, outcome);
            }
        })
        .on_context_menu(move |_: &nsh_core::ContextMenuEvent| {
            if let Some(ui) = ctrl_key.try_ui() {
                ui.region_open.set(false);
            }
            *FALLBACK_SESSION.lock().unwrap() = None;
        })
        .when_some(surface_src, |el, src| {
            el.child(image(src).w_full().h_full().object_fit(ResizeMode::Contain))
        })
        .child(
            view()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000059)),
        )
        .child(when(
            move || sel_box().is_some(),
            move || {
                let (x, y, w, h) = sel_box().unwrap_or((0.0, 0.0, 0.0, 0.0));
                view()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border_2()
                    .border_color(rgb(0x22d3ee))
                    .bg(rgba(0x22d3ee14))
                    .child(
                        view()
                            .px_2()
                            .py_0p5()
                            .bg(rgba(0x0f172ad9))
                            .child(
                                text(format!("{} x {}", w.round() as i32, h.round() as i32))
                                    .text_xs()
                                    .text_color(white()),
                            ),
                    )
            },
        ))
        .child(
            view()
                .absolute()
                .left(px(16.0))
                .bottom(px(16.0))
                .px_3()
                .py_1()
                .rounded(px(6.0))
                .bg(rgba(0x0f172ad9))
                .child(text("Drag to select region • Right-click or Esc to cancel").text_xs().text_color(white())),
        )
}

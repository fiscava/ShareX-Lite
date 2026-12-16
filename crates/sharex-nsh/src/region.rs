//! Region capture coordinator and its overlay: one full-screen NSH window per monitor, frozen screen, drag to select.
//!
//! On Wayland the NSH fork puts a full-screen window at level `aboveDock` on the compositor's overlay layer (over panels
//! and docks, exclusive keyboard); elsewhere it is an ordinary full-screen window on that monitor.

use crate::editor;
use crate::recording;
use crate::scrolling;
use crate::state::AppController;
use crate::tasks;
use image::RgbaImage;
use nsh_core::geometry::ScaledPixels;
use nsh_core::{
    desktop::{DisplayId, WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowMode},
    element::{ImageSrc, desktop::{self, displays}},
    prelude::*,
};
use sharex_capture::{PixelRect, Screenshot, WindowInfo};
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

/// Captures the frozen virtual screen off the UI thread, then opens the per-monitor overlay windows.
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

/// One monitor's part of the frozen screen and the NSH display it is shown on.
#[derive(Clone)]
struct Slice {
    display: DisplayId,
    /// The monitor in capture pixels (desktop coordinates).
    bounds: PixelRect,
    /// The monitor in window points: what its overlay window measures.
    logical_w: f64,
    logical_h: f64,
    src: ImageSrc,
}

struct Session {
    purpose: RegionPurpose,
    screenshot: Arc<Screenshot>,
    windows: Vec<WindowInfo>,
    slices: Vec<Slice>,
    /// Where the drag began and where the pointer is, in desktop pixels.
    drag_start: Option<(f64, f64)>,
    pointer: (f64, f64),
    hovered: Option<(PixelRect, u64)>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// The most overlay windows mounted at once (one per monitor).
const MAX_MONITORS: usize = 8;

impl Slice {
    /// Desktop pixels of a point `(x, y)` of this monitor's overlay window.
    fn to_desktop(&self, x: f32, y: f32) -> (f64, f64) {
        let sx = self.bounds.width as f64 / self.logical_w;
        let sy = self.bounds.height as f64 / self.logical_h;
        (self.bounds.x as f64 + x as f64 * sx, self.bounds.y as f64 + y as f64 * sy)
    }

    /// A desktop-pixel rectangle in this window's points, if it touches the monitor.
    fn to_local(&self, r: PixelRect) -> Option<(f32, f32, f32, f32)> {
        let r = r.intersect(&self.bounds)?;
        let sx = self.bounds.width as f64 / self.logical_w;
        let sy = self.bounds.height as f64 / self.logical_h;
        Some((
            ((r.x - self.bounds.x) as f64 / sx) as f32,
            ((r.y - self.bounds.y) as f64 / sy) as f32,
            (r.width as f64 / sx) as f32,
            (r.height as f64 / sy) as f32,
        ))
    }
}

fn rect_from_points(a: (f64, f64), b: (f64, f64)) -> Option<PixelRect> {
    let left = a.0.min(b.0).round() as i32;
    let top = a.1.min(b.1).round() as i32;
    let w = (a.0.max(b.0).round() as i32 - left).max(0) as u32;
    let h = (a.1.max(b.1).round() as i32 - top).max(0) as u32;
    (w > 0 && h > 0).then_some(PixelRect { x: left, y: top, width: w, height: h })
}

fn hovered_window(windows: &[WindowInfo], at: (f64, f64)) -> Option<(PixelRect, u64)> {
    let (px, py) = (at.0.round() as i32, at.1.round() as i32);
    windows
        .iter()
        .find(|w| w.kind.is_window() && w.bounds.width > 12 && w.bounds.height > 12 && w.bounds.contains(px, py))
        .map(|w| (w.bounds, w.handle))
}

/// What a release or Enter would capture now: the drag, else the window under the pointer.
fn current_target(st: &Session) -> Option<(PixelRect, Option<u64>)> {
    st.drag_start
        .and_then(|start| rect_from_points(start, st.pointer))
        .filter(|r| r.width >= 6 && r.height >= 6)
        .map(|r| (r, None))
        .or_else(|| st.hovered.map(|(r, h)| (r, Some(h))))
}

/// The slices of `screenshot`'s monitors on the NSH displays they are on, matched by their origin in points.
fn slices_of(screenshot: &Screenshot) -> Vec<Slice> {
    let list = displays();
    let mut out = Vec::new();
    for info in &screenshot.monitors {
        let display = list
            .iter()
            .find(|d| {
                (d.bounds.origin.x.0 - info.logical.0).abs() <= 2.0 && (d.bounds.origin.y.0 - info.logical.1).abs() <= 2.0
            })
            .or_else(|| (list.len() == 1 && screenshot.monitors.len() == 1).then(|| &list[0]));
        let Some(display) = display else {
            log::warn!("region overlay: no display for monitor {}", info.name);
            continue;
        };
        let Some(crop) = screenshot.crop(info.bounds) else { continue };
        out.push(Slice {
            display: display.id,
            bounds: info.bounds,
            logical_w: (info.logical.2 as f64).max(1.0),
            logical_h: (info.logical.3 as f64).max(1.0),
            src: ImageSrc::rgba(crop.width(), crop.height(), crop.into_raw()),
        });
        if out.len() == MAX_MONITORS {
            break;
        }
    }
    out
}

fn present_overlay(ctrl: &AppController, purpose: RegionPurpose, screenshot: Arc<Screenshot>) {
    let slices = slices_of(&screenshot);
    if slices.is_empty() {
        ctrl.set_status(Some("Region capture failed: no display to cover".into()));
        return;
    }
    let pointer = screenshot.pointer().map(|(x, y)| (x as f64, y as f64)).unwrap_or_else(|| {
        let b = slices[0].bounds;
        ((b.x + b.width as i32 / 2) as f64, (b.y + b.height as i32 / 2) as f64)
    });
    let windows = screenshot.windows.clone();
    let hovered = hovered_window(&windows, pointer);
    *SESSION.lock().unwrap() = Some(Session { purpose, screenshot, windows, slices, drag_start: None, pointer, hovered });
    if let Some(ui) = ctrl.try_ui() {
        ui.region_tick.update(|n| *n = n.wrapping_add(1));
        ui.region_open.set(true);
    }
}

/// Closes the overlay without capturing.
fn cancel(ctrl: &AppController) {
    *SESSION.lock().unwrap() = None;
    if let Some(ui) = ctrl.try_ui() {
        ui.region_open.set(false);
    }
}

/// Closes the overlay and captures `target`, if any.
fn complete(ctrl: &AppController, target: Option<(PixelRect, Option<u64>)>) {
    let session = SESSION.lock().unwrap().take();
    if let Some(ui) = ctrl.try_ui() {
        ui.region_open.set(false);
    }
    let (Some(st), Some((rect, window))) = (session, target) else { return };
    if let Some(image) = st.screenshot.crop(rect) {
        finish_region_outcome(ctrl, st.purpose, RegionOutcome::Selected { rect, image, window });
    }
}

fn bump(ctrl: &AppController) {
    if let Some(ui) = ctrl.try_ui() {
        ui.region_tick.update(|n| *n = n.wrapping_add(1));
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

/// The overlay: one full-screen window per monitor of the frozen screen, open while a region capture is on.
pub fn region_windows(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    dynamic(move || {
        if !ui_sig.region_open.get() {
            return Vec::new();
        }
        let slices: Vec<Slice> = SESSION.lock().unwrap().as_ref().map(|s| s.slices.clone()).unwrap_or_default();
        slices
            .into_iter()
            .enumerate()
            .map(|(idx, slice)| overlay_window(ctrl.clone(), idx, slice))
            .collect::<Vec<_>>()
    })
}

fn overlay_window(ctrl: AppController, idx: usize, slice: Slice) -> AnyElement {
    let mut attrs = WindowAttributes::for_kind(WindowKind::Panel);
    attrs.frame = Some(WindowFrameStyle::None);
    // Full screen at this level is a Wayland overlay-layer surface in the fork of NSH.
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.resizable = Some(false);
    attrs.movable = Some(false);
    attrs.closable = Some(true);
    attrs.close_on_escape = Some(true);

    let ctrl_close = ctrl.clone();
    let ctrl_content = ctrl;
    let display = slice.display;
    desktop::window()
        .id(format!("region-overlay-{idx}"))
        .title("Region Capture")
        .kind(WindowKind::Panel)
        .display(display)
        .default_mode(WindowMode::FullScreen)
        .attributes(attrs)
        .on_close_press(move |_| cancel(&ctrl_close))
        .content(move || overlay_content(ctrl_content.clone(), slice.clone()))
        .into_element()
}

fn overlay_content(ctrl: AppController, slice: Slice) -> impl IntoElement {
    let tick = ctrl.ui().region_tick;
    let (c_key, c_down, c_move, c_up, c_menu) = (ctrl.clone(), ctrl.clone(), ctrl.clone(), ctrl.clone(), ctrl.clone());
    let (s_down, s_move, s_up) = (slice.clone(), slice.clone(), slice.clone());
    let src = slice.src.clone();
    let focus = element_ref();
    let focus_later = focus.clone();
    set_timeout(std::time::Duration::from_millis(30), move || focus_later.focus());

    view()
        .w_full()
        .h_full()
        .relative()
        .focusable(true)
        .element_ref(&focus)
        .on_key_down(move |ev: &KeyEvent| match ev.key.as_str() {
            "Escape" => cancel(&c_key),
            "Enter" => {
                let target = SESSION.lock().unwrap().as_ref().and_then(current_target);
                if target.is_some() {
                    complete(&c_key, target);
                }
            }
            _ => {}
        })
        .on_press_down(move |ev: &PressEvent| {
            let p = s_down.to_desktop(ev.position.x.0, ev.position.y.0);
            if let Some(st) = SESSION.lock().unwrap().as_mut() {
                st.drag_start = Some(p);
                st.pointer = p;
            }
            bump(&c_down);
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let p = s_move.to_desktop(ev.position.x.0, ev.position.y.0);
            if let Some(st) = SESSION.lock().unwrap().as_mut() {
                st.pointer = p;
                if st.drag_start.is_none() {
                    st.hovered = hovered_window(&st.windows, p);
                }
            }
            bump(&c_move);
        })
        .on_mouse_up(move |ev: &MouseEvent| {
            let p = s_up.to_desktop(ev.position.x.0, ev.position.y.0);
            let target = {
                let mut guard = SESSION.lock().unwrap();
                let Some(st) = guard.as_mut() else { return };
                st.pointer = p;
                let target = current_target(st);
                st.drag_start = None;
                target
            };
            if target.is_some() {
                complete(&c_up, target);
            } else {
                bump(&c_up);
            }
        })
        .on_context_menu(move |_: &nsh_core::ContextMenuEvent| {
            let dragging = SESSION.lock().unwrap().as_mut().is_some_and(|st| st.drag_start.take().is_some());
            if dragging {
                bump(&c_menu);
            } else {
                cancel(&c_menu);
            }
        })
        .child(image(src).w_full().h_full().object_fit(ResizeMode::Stretch))
        .child(dynamic(move || {
            let _ = tick.get();
            let guard = SESSION.lock().unwrap();
            guard.as_ref().map(|st| overlay_layer(st, &slice))
        }))
}

const DIM: u32 = 0x0000_0069;
const ACCENT: u32 = 0x22d3ee;

/// Dimming, the selection or hovered window cut out of it, the crosshair and the badges, over the frozen screen.
fn overlay_layer(st: &Session, slice: &Slice) -> AnyElement {
    let (w, h) = (slice.logical_w as f32, slice.logical_h as f32);
    let active = st
        .drag_start
        .and_then(|a| rect_from_points(a, st.pointer))
        .or_else(|| st.hovered.map(|(r, _)| r))
        .and_then(|r| slice.to_local(r).map(|l| (l, r)));
    let dim = |x: f32, y: f32, rw: f32, rh: f32| {
        view().absolute().left(px(x)).top(px(y)).w(px(rw.max(0.0))).h(px(rh.max(0.0))).bg(rgba(DIM))
    };

    let mut layer = view().absolute().inset_0();
    layer = match active {
        Some(((x, y, rw, rh), r)) => layer
            .child(dim(0.0, 0.0, w, y))
            .child(dim(0.0, y + rh, w, h - (y + rh)))
            .child(dim(0.0, y, x, rh))
            .child(dim(x + rw, y, w - (x + rw), rh))
            .child(
                view()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(rw))
                    .h(px(rh))
                    .border_2()
                    .border_color(rgb(ACCENT))
                    .child(
                        view()
                            .absolute()
                            .left(px(0.0))
                            .top(px(if y > 28.0 { -26.0 } else { 4.0 }))
                            .px_2()
                            .py_0p5()
                            .bg(rgba(0x0f172ad9))
                            .child(text(format!("{} x {}", r.width, r.height)).text_xs().text_color(white())),
                    ),
            ),
        None => layer.child(dim(0.0, 0.0, w, h)),
    };

    // The crosshair and the help badge on the monitor the pointer is on.
    let b = slice.bounds;
    let (ptx, pty) = st.pointer;
    let here = ptx >= b.x as f64 && ptx < b.right() as f64 && pty >= b.y as f64 && pty < b.bottom() as f64;
    if here {
        let lx = ((ptx - b.x as f64) * slice.logical_w / b.width as f64) as f32;
        let ly = ((pty - b.y as f64) * slice.logical_h / b.height as f64) as f32;
        let line = rgba(0xffffff73);
        layer = layer
            .child(view().absolute().left(px(lx)).top(px(0.0)).w(px(1.0)).h(px(h)).bg(line))
            .child(view().absolute().left(px(0.0)).top(px(ly)).w(px(w)).h(px(1.0)).bg(line))
            .child(
                view()
                    .absolute()
                    .left(px(16.0))
                    .bottom(px(16.0))
                    .px_3()
                    .py_1()
                    .rounded(px(6.0))
                    .bg(rgba(0x0f172ad9))
                    .child(
                        text(format!("({}, {})  Drag a region or click a window • Right-click or Esc to cancel", ptx as i32, pty as i32))
                            .text_xs()
                            .text_color(white()),
                    ),
            )
            .child(magnifier(slice, (ptx, pty), (lx, ly)));
    }
    layer.into_element()
}

/// Source pixels across the magnifier, and its points per source pixel.
const MAG_GRID: i32 = 11;
const MAG_CELL: f32 = 10.0;

/// A zoomed crop of the frozen screen around the pointer, with a pixel grid and the pixel under it outlined, near the
/// cursor and kept on the monitor. It is a canvas that draws part of the monitor's frozen `ImageSrc`, which was uploaded
/// once when the overlay opened: a pointer move records a few rectangles and one image part, and uploads nothing.
fn magnifier(slice: &Slice, pointer: (f64, f64), local: (f32, f32)) -> AnyElement {
    let side = MAG_GRID as f32 * MAG_CELL;
    let (w, h) = (slice.logical_w as f32, slice.logical_h as f32);
    let (lx, ly) = local;
    let ox = if lx + 24.0 + side < w { lx + 20.0 } else { lx - side - 20.0 }.clamp(0.0, (w - side).max(0.0));
    let oy = if ly + 24.0 + side < h { ly + 20.0 } else { ly - side - 20.0 }.clamp(0.0, (h - side).max(0.0));

    // The frozen pixel under the pointer, and the part of the grid around it that lies on this monitor.
    let b = slice.bounds;
    let (cx, cy) = ((pointer.0 - b.x as f64).floor() as i32, (pointer.1 - b.y as f64).floor() as i32);
    let half = MAG_GRID / 2;
    let (left, top) = (cx - half, cy - half);
    let (x0, y0) = (left.max(0), top.max(0));
    let (x1, y1) = ((left + MAG_GRID).min(b.width as i32), (top + MAG_GRID).min(b.height as i32));

    let rect = |x: f32, y: f32, rw: f32, rh: f32| Bounds { origin: point(px(x), px(y)), size: size(px(rw), px(rh)) };
    let mut p = Painter::new().fill_color(rgba(0x0f141cf2)).fill_rect(px(0.0), px(0.0), px(side), px(side));
    if x1 > x0 && y1 > y0 {
        let part = Bounds {
            origin: point(ScaledPixels(x0 as f32), ScaledPixels(y0 as f32)),
            size: size(ScaledPixels((x1 - x0) as f32), ScaledPixels((y1 - y0) as f32)),
        };
        let dest = rect(
            (x0 - left) as f32 * MAG_CELL,
            (y0 - top) as f32 * MAG_CELL,
            (x1 - x0) as f32 * MAG_CELL,
            (y1 - y0) as f32 * MAG_CELL,
        );
        p = p.draw_image_part_src(&slice.src, Some(part), dest);
    }
    // The pixel grid.
    p = p.fill_color(rgba(0x00000047));
    for i in 0..=MAG_GRID {
        let at = i as f32 * MAG_CELL - 0.5;
        p = p.fill_rect(px(at), px(0.0), px(1.0), px(side)).fill_rect(px(0.0), px(at), px(side), px(1.0));
    }
    // The crosshair through the pixel under the pointer, then that pixel outlined.
    let mid = half as f32 * MAG_CELL + MAG_CELL / 2.0;
    p = p
        .fill_color(rgba(0xffffff73))
        .fill_rect(px(mid - 0.5), px(0.0), px(1.0), px(side))
        .fill_rect(px(0.0), px(mid - 0.5), px(side), px(1.0))
        .stroke_color(rgb(ACCENT))
        .line_width(1.5)
        .stroke_rect(rect(half as f32 * MAG_CELL, half as f32 * MAG_CELL, MAG_CELL, MAG_CELL))
        .stroke_color(rgba(0xd9e6f5a6))
        .line_width(1.0)
        .stroke_rect(rect(0.5, 0.5, side - 1.0, side - 1.0));

    canvas(p)
        .absolute()
        .left(px(ox))
        .top(px(oy))
        .w(px(side))
        .h(px(side))
        .pointer_events(PointerEvents::None)
        .into_element()
}

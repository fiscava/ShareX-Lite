//! Linux Wayland per-monitor region capture overlay powered by `gtk4-layer-shell` (`zwlr_layer_shell_v1`).

use crate::region::RegionOutcome;
use crate::state::AppController;
use nsh_core::prelude::run_on_main_thread;
use nsh_platform_linux::gtk4::{
    self as gtk, cairo, gdk,
    glib::{self},
    prelude::*,
};
use sharex_capture::{MonitorInfo, PixelRect, Screenshot, WindowInfo};
use std::cell::RefCell;
use std::ffi::{CString, c_char, c_int, c_uint, c_void};
use std::rc::Rc;
use std::sync::Arc;

const LAYER_OVERLAY: c_int = 3;
const EDGE_LEFT: c_int = 0;
const EDGE_RIGHT: c_int = 1;
const EDGE_TOP: c_int = 2;
const EDGE_BOTTOM: c_int = 3;
const KEYBOARD_EXCLUSIVE: c_int = 1;

#[allow(dead_code)]
unsafe extern "C" {
    fn gtk_layer_is_supported() -> c_int;
    fn gtk_layer_init_for_window(window: *mut c_void);
    fn gtk_layer_set_namespace(window: *mut c_void, name_space: *const c_char);
    fn gtk_layer_set_layer(window: *mut c_void, layer: c_int);
    fn gtk_layer_set_monitor(window: *mut c_void, monitor: *mut c_void);
    fn gtk_layer_set_anchor(window: *mut c_void, edge: c_int, anchor_to_edge: c_int);
    fn gtk_layer_set_exclusive_zone(window: *mut c_void, exclusive_zone: c_int);
    fn gtk_layer_set_keyboard_mode(window: *mut c_void, mode: c_int);
}

struct MonitorSlice {
    info: MonitorInfo,
    logical_w: f64,
    logical_h: f64,
    surface: cairo::ImageSurface,
}

struct LayerState {
    screenshot: Arc<Screenshot>,
    windows_list: Vec<WindowInfo>,
    slices: Vec<MonitorSlice>,
    gtk_windows: Vec<(gtk::Window, gtk::DrawingArea)>,
    drag_start: Option<(f64, f64)>,
    pointer_desktop: (f64, f64),
    hovered_window: Option<(PixelRect, u64)>,
    finished: bool,
    on_done: Box<dyn FnOnce(RegionOutcome)>,
}

/// Attempts to open the frozen-screen per-monitor Wayland layer-shell overlay.
/// Calls `fallback` on the engine thread if `zwlr_layer_shell_v1` is not available (e.g. X11 or GNOME Wayland).
pub fn open_wayland_overlay<F, B>(
    screenshot: Arc<Screenshot>,
    ctrl: AppController,
    on_done: F,
    on_unsupported: B,
) where
    F: FnOnce(&AppController, RegionOutcome) + Send + 'static,
    B: FnOnce(&AppController, Arc<Screenshot>) + Send + 'static,
{
    let ctrl_fallback = ctrl.clone();
    run_on_main_thread(move || {
        // SAFETY: safe query in `gtk4-layer-shell` once GDK/GTK is initialized on the main thread.
        let supported = unsafe { gtk_layer_is_supported() != 0 };
        if !supported {
            let ss = Arc::clone(&screenshot);
            ctrl_fallback.on_ui(move |c| on_unsupported(c, ss));
            return;
        }
        present_layer_windows(screenshot, ctrl_fallback, on_done);
    });
}

fn present_layer_windows<F>(screenshot: Arc<Screenshot>, ctrl: AppController, on_done: F)
where
    F: FnOnce(&AppController, RegionOutcome) + Send + 'static,
{
    let Some(display) = gdk::Display::default() else {
        ctrl.on_ui(|c| on_done(c, RegionOutcome::Cancelled));
        return;
    };
    let gdk_monitors_list = display.monitors();
    let mut gdk_monitors: Vec<gdk::Monitor> = Vec::new();
    for i in 0..gdk_monitors_list.n_items() {
        if let Some(m) = gdk_monitors_list.item(i).and_downcast::<gdk::Monitor>() {
            gdk_monitors.push(m);
        }
    }
    if gdk_monitors.is_empty() || screenshot.monitors.is_empty() {
        ctrl.on_ui(|c| on_done(c, RegionOutcome::Cancelled));
        return;
    }

    let initial_ptr = screenshot
        .pointer()
        .map(|(x, y)| (x as f64, y as f64))
        .unwrap_or_else(|| {
            let b = screenshot.monitors[0].bounds;
            ((b.x + b.width as i32 / 2) as f64, (b.y + b.height as i32 / 2) as f64)
        });

    let mut matched: Vec<(gdk::Monitor, MonitorSlice)> = Vec::new();
    for (idx, gdk_mon) in gdk_monitors.iter().enumerate() {
        let g = gdk_mon.geometry();
        let conn = gdk_mon.connector().map(|s| s.to_string());
        let info = screenshot
            .monitors
            .iter()
            .find(|m| conn.as_deref() == Some(m.name.as_str()))
            .or_else(|| {
                screenshot.monitors.iter().find(|m| {
                    (m.logical.0.round() as i32 - g.x()).abs() <= 2
                        && (m.logical.1.round() as i32 - g.y()).abs() <= 2
                })
            })
            .or_else(|| screenshot.monitors.get(idx))
            .unwrap_or(&screenshot.monitors[0])
            .clone();

        let crop = screenshot.crop(info.bounds).unwrap_or_else(|| screenshot.image.clone());
        let logical_w = (g.width() as f64).max(info.logical.2 as f64).max(1.0);
        let logical_h = (g.height() as f64).max(info.logical.3 as f64).max(1.0);
        let Some(surface) = rgba_to_cairo_surface(&crop, logical_w, logical_h) else {
            continue;
        };
        matched.push((
            gdk_mon.clone(),
            MonitorSlice { info, logical_w, logical_h, surface },
        ));
    }

    if matched.is_empty() {
        ctrl.on_ui(|c| on_done(c, RegionOutcome::Cancelled));
        return;
    }

    let app = gio_app();
    let windows_list = screenshot.windows.clone();
    let ctrl_cb = ctrl.clone();
    let state = Rc::new(RefCell::new(LayerState {
        screenshot,
        windows_list,
        slices: Vec::with_capacity(matched.len()),
        gtk_windows: Vec::with_capacity(matched.len()),
        drag_start: None,
        pointer_desktop: initial_ptr,
        hovered_window: None,
        finished: false,
        on_done: Box::new(move |outcome| {
            ctrl_cb.on_ui(move |c| on_done(c, outcome));
        }),
    }));

    update_hovered_window(&mut state.borrow_mut());

    let ns = CString::new("sharex-region").unwrap();
    for (slice_idx, (gdk_mon, slice)) in matched.into_iter().enumerate() {
        let bounds = slice.info.bounds;
        let logical_w = slice.logical_w;
        let logical_h = slice.logical_h;
        state.borrow_mut().slices.push(slice);

        let win = match &app {
            Some(a) => gtk::Window::builder().application(a).decorated(false).build(),
            None => gtk::Window::builder().decorated(false).build(),
        };
        win.set_can_focus(true);
        if let Some(cursor) = gdk::Cursor::from_name("crosshair", None) {
            win.set_cursor(Some(&cursor));
        }

        // SAFETY: `win` is an unrealized `GtkWindow`, `gdk_mon` is a live `GdkMonitor`.
        unsafe {
            let win_ptr: *mut c_void = win.as_ptr() as *mut c_void;
            let mon_ptr: *mut c_void = gdk_mon.as_ptr() as *mut c_void;
            gtk_layer_init_for_window(win_ptr);
            gtk_layer_set_namespace(win_ptr, ns.as_ptr());
            gtk_layer_set_layer(win_ptr, LAYER_OVERLAY);
            gtk_layer_set_monitor(win_ptr, mon_ptr);
            for edge in [EDGE_LEFT, EDGE_RIGHT, EDGE_TOP, EDGE_BOTTOM] {
                gtk_layer_set_anchor(win_ptr, edge, 1);
            }
            gtk_layer_set_exclusive_zone(win_ptr, -1);
            gtk_layer_set_keyboard_mode(win_ptr, KEYBOARD_EXCLUSIVE);
        }

        let area = gtk::DrawingArea::new();
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_can_focus(true);
        area.set_focusable(true);

        let state_draw = Rc::clone(&state);
        area.set_draw_func(move |_area, cr, width, height| {
            let st = state_draw.borrow();
            if let Some(slice) = st.slices.get(slice_idx) {
                draw_monitor_overlay(cr, width as f64, height as f64, slice, &st);
            }
        });

        let to_desktop = move |lx: f64, ly: f64| -> (f64, f64) {
            let sx = bounds.width as f64 / logical_w;
            let sy = bounds.height as f64 / logical_h;
            (bounds.x as f64 + lx * sx, bounds.y as f64 + ly * sy)
        };

        let motion = gtk::EventControllerMotion::new();
        let state_motion = Rc::clone(&state);
        motion.connect_motion(move |_, x, y| {
            let mut st = state_motion.borrow_mut();
            st.pointer_desktop = to_desktop(x, y);
            if st.drag_start.is_none() {
                update_hovered_window(&mut st);
            }
            queue_redraw_all(&st);
        });
        area.add_controller(motion);

        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        let state_beg = Rc::clone(&state);
        drag.connect_drag_begin(move |_, x, y| {
            let mut st = state_beg.borrow_mut();
            let pt = to_desktop(x, y);
            st.pointer_desktop = pt;
            st.drag_start = Some(pt);
            queue_redraw_all(&st);
        });
        let state_upd = Rc::clone(&state);
        drag.connect_drag_update(move |gesture, dx, dy| {
            if let Some((sx, sy)) = gesture.start_point() {
                let mut st = state_upd.borrow_mut();
                st.pointer_desktop = to_desktop(sx + dx, sy + dy);
                queue_redraw_all(&st);
            }
        });
        let state_end = Rc::clone(&state);
        drag.connect_drag_end(move |gesture, dx, dy| {
            let Some((sx, sy)) = gesture.start_point() else {
                return;
            };
            let end_pt = to_desktop(sx + dx, sy + dy);
            let selected = {
                let mut st = state_end.borrow_mut();
                st.pointer_desktop = end_pt;
                let drag_rect = st.drag_start.take().and_then(|start| rect_from_points(start, end_pt));
                if let Some(rect) = drag_rect.filter(|r| r.width >= 6 && r.height >= 6) {
                    Some((rect, None))
                } else {
                    st.hovered_window.map(|(r, h)| (r, Some(h)))
                }
            };
            if let Some((rect, win_handle)) = selected {
                finish_selection(&state_end, Some((rect, win_handle)));
            } else {
                queue_redraw_all(&state_end.borrow());
            }
        });
        area.add_controller(drag);

        let right_click = gtk::GestureClick::new();
        right_click.set_button(3);
        let state_rc = Rc::clone(&state);
        right_click.connect_pressed(move |_, _, _, _| {
            let has_drag = state_rc.borrow().drag_start.is_some();
            if has_drag {
                let mut st = state_rc.borrow_mut();
                st.drag_start = None;
                update_hovered_window(&mut st);
                queue_redraw_all(&st);
            } else {
                finish_selection(&state_rc, None);
            }
        });
        area.add_controller(right_click);

        let keys = gtk::EventControllerKey::new();
        let state_key = Rc::clone(&state);
        keys.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Escape => {
                finish_selection(&state_key, None);
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter => {
                let target = {
                    let st = state_key.borrow();
                    current_selection_rect(&st)
                        .map(|r| (r, None))
                        .or_else(|| st.hovered_window.map(|(r, h)| (r, Some(h))))
                };
                if let Some(sel) = target {
                    finish_selection(&state_key, Some(sel));
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        win.add_controller(keys);

        win.set_child(Some(&area));
        win.present();
        state.borrow_mut().gtk_windows.push((win, area));
    }
}

fn gio_app() -> Option<gtk::Application> {
    gtk::gio::Application::default().and_then(|a| a.downcast::<gtk::Application>().ok())
}

fn rgba_to_cairo_surface(
    crop: &image::RgbaImage,
    logical_w: f64,
    logical_h: f64,
) -> Option<cairo::ImageSurface> {
    let w = crop.width() as i32;
    let h = crop.height() as i32;
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut surface = cairo::ImageSurface::create(cairo::Format::Rgb24, w, h).ok()?;
    {
        let mut data = surface.data().ok()?;
        let raw = crop.as_raw();
        let stride = (w as usize) * 4;
        for row in 0..h as usize {
            let src = &raw[row * (crop.width() as usize) * 4..][..(crop.width() as usize) * 4];
            let dst = &mut data[row * stride..][..stride];
            for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
    }
    surface.set_device_scale((w as f64) / logical_w, (h as f64) / logical_h);
    Some(surface)
}

fn update_hovered_window(st: &mut LayerState) {
    let (px, py) = (st.pointer_desktop.0.round() as i32, st.pointer_desktop.1.round() as i32);
    st.hovered_window = st
        .windows_list
        .iter()
        .find(|w| w.kind.is_window() && w.bounds.width > 12 && w.bounds.height > 12 && w.bounds.contains(px, py))
        .map(|w| (w.bounds, w.handle));
}

fn rect_from_points(a: (f64, f64), b: (f64, f64)) -> Option<PixelRect> {
    let left = a.0.min(b.0).round() as i32;
    let top = a.1.min(b.1).round() as i32;
    let right = a.0.max(b.0).round() as i32;
    let bottom = a.1.max(b.1).round() as i32;
    let w = (right - left).max(0) as u32;
    let h = (bottom - top).max(0) as u32;
    (w > 0 && h > 0).then_some(PixelRect { x: left, y: top, width: w, height: h })
}

fn current_selection_rect(st: &LayerState) -> Option<PixelRect> {
    st.drag_start.and_then(|start| rect_from_points(start, st.pointer_desktop))
}

fn queue_redraw_all(st: &LayerState) {
    for (_, area) in &st.gtk_windows {
        area.queue_draw();
    }
}

fn finish_selection(state: &Rc<RefCell<LayerState>>, selected: Option<(PixelRect, Option<u64>)>) {
    let (windows, outcome, on_done) = {
        let mut st = state.borrow_mut();
        if st.finished {
            return;
        }
        st.finished = true;
        let wins = std::mem::take(&mut st.gtk_windows);
        let outcome = match selected {
            Some((rect, win_handle)) => match st.screenshot.crop(rect) {
                Some(image) => RegionOutcome::Selected { rect, image, window: win_handle },
                None => RegionOutcome::Cancelled,
            },
            None => RegionOutcome::Cancelled,
        };
        let cb = std::mem::replace(&mut st.on_done, Box::new(|_| {}));
        (wins, outcome, cb)
    };
    for (win, _) in windows {
        win.close();
    }
    on_done(outcome);
}

fn draw_monitor_overlay(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    slice: &MonitorSlice,
    st: &LayerState,
) {
    let b = slice.info.bounds;
    let sx = b.width as f64 / slice.logical_w;
    let sy = b.height as f64 / slice.logical_h;

    let _ = cr.set_source_surface(&slice.surface, 0.0, 0.0);
    let _ = cr.paint();

    let active_rect = current_selection_rect(st).or_else(|| st.hovered_window.map(|(r, _)| r));

    // Dim the screen outside the active region / hovered window.
    cr.save().ok();
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.42);
    if let Some(r) = active_rect.and_then(|r| r.intersect(&b)) {
        let lx = (r.x - b.x) as f64 / sx;
        let ly = (r.y - b.y) as f64 / sy;
        let lw = r.width as f64 / sx;
        let lh = r.height as f64 / sy;
        cr.rectangle(0.0, 0.0, width, height);
        cr.rectangle(lx, ly, lw, lh);
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        let _ = cr.fill();

        // Selection frame.
        cr.set_source_rgba(0.13, 0.83, 0.93, 0.98);
        cr.set_line_width(2.0);
        cr.rectangle(lx, ly, lw, lh);
        let _ = cr.stroke();

        // Dimension pill near top-left of selection.
        let label = format!("{} x {}", r.width, r.height);
        draw_badge(cr, lx, (ly - 26.0).max(6.0), &label);
    } else {
        cr.rectangle(0.0, 0.0, width, height);
        let _ = cr.fill();
    }
    cr.restore().ok();

    // Crosshair + magnifier on the monitor where the pointer lives.
    let (px, py) = st.pointer_desktop;
    if px >= b.x as f64
        && px < b.right() as f64
        && py >= b.y as f64
        && py < b.bottom() as f64
    {
        let lx = (px - b.x as f64) / sx;
        let ly = (py - b.y as f64) / sy;

        cr.set_source_rgba(1.0, 1.0, 1.0, 0.45);
        cr.set_line_width(1.0);
        cr.move_to(lx, 0.0);
        cr.line_to(lx, height);
        cr.move_to(0.0, ly);
        cr.line_to(width, ly);
        let _ = cr.stroke();

        draw_magnifier(cr, width, height, lx, ly, px as i32, py as i32, &st.screenshot);
        let help = format!("({}, {})  Drag region or click window • Esc cancel", px as i32, py as i32);
        draw_badge(cr, 14.0, height - 34.0, &help);
    }
}

fn draw_badge(cr: &cairo::Context, x: f64, y: f64, label: &str) {
    cr.set_font_size(12.0);
    let ext = cr.text_extents(label).ok();
    let tw = ext.map(|e| e.width()).unwrap_or(80.0);
    let pad_x = 8.0;
    let bw = tw + pad_x * 2.0;
    let bh = 22.0;

    cr.set_source_rgba(0.07, 0.09, 0.12, 0.88);
    cr.rectangle(x, y, bw, bh);
    let _ = cr.fill();

    cr.set_source_rgba(0.95, 0.97, 1.0, 0.95);
    cr.move_to(x + pad_x, y + 15.0);
    let _ = cr.show_text(label);
}

fn draw_magnifier(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    lx: f64,
    ly: f64,
    px: i32,
    py: i32,
    screenshot: &Screenshot,
) {
    const GRID: i32 = 11;
    const CELL: f64 = 10.0;
    let box_sz = GRID as f64 * CELL;
    let ox = if lx + 24.0 + box_sz < w { lx + 20.0 } else { lx - box_sz - 20.0 };
    let oy = if ly + 24.0 + box_sz < h { ly + 20.0 } else { ly - box_sz - 20.0 };

    let half = GRID / 2;
    let img_w = screenshot.image.width() as i32;
    let img_h = screenshot.image.height() as i32;

    cr.set_source_rgba(0.06, 0.08, 0.11, 0.95);
    cr.rectangle(ox - 2.0, oy - 2.0, box_sz + 4.0, box_sz + 4.0);
    let _ = cr.fill();

    for dy in -half..=half {
        for dx in -half..=half {
            let ix = px - screenshot.origin.0 + dx;
            let iy = py - screenshot.origin.1 + dy;
            if ix >= 0 && iy >= 0 && ix < img_w && iy < img_h {
                let p = screenshot.image.get_pixel(ix as u32, iy as u32);
                cr.set_source_rgb(p[0] as f64 / 255.0, p[1] as f64 / 255.0, p[2] as f64 / 255.0);
            } else {
                cr.set_source_rgb(0.08, 0.08, 0.10);
            }
            let cx = ox + (dx + half) as f64 * CELL;
            let cy = oy + (dy + half) as f64 * CELL;
            cr.rectangle(cx, cy, CELL, CELL);
            let _ = cr.fill();
        }
    }

    // Center pixel highlight.
    let cx = ox + half as f64 * CELL;
    let cy = oy + half as f64 * CELL;
    cr.set_source_rgba(0.13, 0.83, 0.93, 0.95);
    cr.set_line_width(1.5);
    cr.rectangle(cx, cy, CELL, CELL);
    let _ = cr.stroke();

    // Outer border.
    cr.set_source_rgba(0.85, 0.9, 0.96, 0.65);
    cr.set_line_width(1.0);
    cr.rectangle(ox - 1.0, oy - 1.0, box_sz + 2.0, box_sz + 2.0);
    let _ = cr.stroke();
}

#[allow(dead_code)]
fn _unused_c_uint_check(_: c_uint) {}

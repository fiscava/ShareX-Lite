//! Monitor rectangles, coordinate conversion, window placement on a target display, and tooltip placement.

use gpui::{point, px, App, Bounds, Pixels};

/// Vertical gap between a target rect and its tooltip (`ToolTip.VerticalOffset="-4"`).
const TOOLTIP_OFFSET: f32 = 4.0;

/// A rectangle in desktop pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { x, y, width, height }
    }

    fn right(&self) -> i32 {
        self.x + self.width
    }

    fn bottom(&self) -> i32 {
        self.y + self.height
    }

    /// `PixelRect.ContainsExclusive`, as `Screens.ScreenFromPoint` uses it.
    fn contains_exclusive(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// A monitor: its bounds, its work area, and its scale in desktop pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub bounds: Rect,
    pub work: Rect,
    pub scale: f32,
    pub primary: bool,
}

/// `Screens.ScreenFromPoint(point) ?? Screens.Primary`.
pub(crate) fn screen_at(screens: &[Screen], p: (i32, i32)) -> Option<&Screen> {
    screens
        .iter()
        .find(|s| s.bounds.contains_exclusive(p))
        .or_else(|| screens.iter().find(|s| s.primary))
        .or(screens.first())
}

/// Where a tooltip of `size` goes for a target at `anchor` (4px above it, centred on it), kept
/// inside `area` and below the target when there is no room above. Any unit, as long as all three use the same.
pub fn tooltip_origin(anchor: (f32, f32, f32, f32), size: (f32, f32), area: (f32, f32, f32, f32)) -> (f32, f32) {
    let (ax, ay, aw, ah) = anchor;
    let (w, h) = size;
    let (x0, y0, x1, y1) = (area.0, area.1, area.0 + area.2, area.1 + area.3);
    let mut y = ay - TOOLTIP_OFFSET - h;
    if y < y0 {
        y = ay + ah + TOOLTIP_OFFSET;
    }
    let x = (ax + (aw - w) / 2.0).min(x1 - w).max(x0);
    (x, y.min(y1 - h).max(y0))
}

/// The monitors in desktop pixels, with their work areas where the system reports them.
pub(crate) fn screens() -> Vec<Screen> {
    let work_areas = crate::sys::monitor_work_areas();
    sharex_region::overlay::gpui_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let bounds = Rect::new(m.bounds.x, m.bounds.y, m.bounds.width as i32, m.bounds.height as i32);
            let work = work_areas
                .iter()
                .find(|(b, _)| *b == (bounds.x, bounds.y, bounds.width, bounds.height))
                .map_or(bounds, |(_, w)| Rect::new(w.0, w.1, w.2, w.3));
            Screen { bounds, work, scale: m.scale_factor.max(0.1), primary: m.primary }
        })
        .collect()
}

/// Global logical coordinates to desktop pixels, through the monitor that holds the point.
pub(crate) fn to_physical(p: gpui::Point<Pixels>) -> Option<(i32, i32)> {
    let (x, y) = (f32::from(p.x), f32::from(p.y));
    let monitors = sharex_region::overlay::gpui_monitors().unwrap_or_default();
    let m = monitors
        .iter()
        .find(|m| x >= m.logical.0 && x < m.logical.0 + m.logical.2 && y >= m.logical.1 && y < m.logical.1 + m.logical.3)
        .or(monitors.first())?;
    let scale = m.scale_factor.max(0.1);
    Some((
        m.bounds.x + ((x - m.logical.0) * scale).round() as i32,
        m.bounds.y + ((y - m.logical.1) * scale).round() as i32,
    ))
}

/// Where a window of `size` (logical pixels) opens with its top left corner at the desktop pixel `physical`: the GPUI
/// display of the monitor there, and bounds in that display's logical pixels. GPUI then creates the window on that
/// monitor; a window created elsewhere and moved there by hand while GPUI is busy makes it panic (its display changed
/// in the middle of an event).
pub(crate) fn placement(physical: (i32, i32), size: gpui::Size<Pixels>, cx: &App) -> Option<(Bounds<Pixels>, Option<gpui::DisplayId>)> {
    let monitors = sharex_region::overlay::gpui_monitors().unwrap_or_default();
    let m = monitors.iter().find(|m| m.bounds.contains(physical.0, physical.1)).or(monitors.first())?;
    Some(placement_on(m, physical, size, cx))
}

/// [`placement`] on the monitor `m`, which need not hold `physical` (a window that mostly lies on `m`).
pub(crate) fn placement_on(m: &sharex_capture::MonitorInfo, physical: (i32, i32), size: gpui::Size<Pixels>, cx: &App) -> (Bounds<Pixels>, Option<gpui::DisplayId>) {
    let scale = crate::notification::desktop_scale(m);
    let displays = cx.displays();
    let all: Vec<Bounds<Pixels>> = displays.iter().map(|d| d.bounds()).collect();
    let ids: Vec<u64> = displays.iter().map(|d| u64::from(d.id())).collect();
    let display = crate::notification::display_by_id(m.id, &ids, crate::sys::DISPLAY_IDS_ARE_CAPTURE_IDS)
        .or_else(|| crate::notification::match_display(m.logical, &all))
        .map(|i| displays[i].clone());
    let base = display.as_ref().map_or(point(px(m.logical.0), px(m.logical.1)), |d| d.bounds().origin);
    let origin = point(
        base.x + px((physical.0 - m.bounds.x) as f32 / scale),
        base.y + px((physical.1 - m.bounds.y) as f32 / scale),
    );
    (Bounds::new(origin, size), display.map(|d| d.id()))
}

//! Window placement and focus helpers shared by `sharex-editor` entry points.

use gpui::App;

/// `PlaceOnMainWindowScreen`: the main window's screen while it is shown, else the one under the pointer (on X11 its
/// monitor, where GPUI has one display for all of them).
pub(crate) fn target_screen(cx: &mut App) -> Option<sharex_ui::window_place::TargetScreen> {
    crate::main_window::visible_screen(cx).or_else(|| sharex_ui::window_place::pointer_screen(cx)).or_else(|| {
        let cursor = sharex_capture::cursor_position()?;
        let display = crate::window_placement::placement(cursor, gpui::size(gpui::px(1.0), gpui::px(1.0)), cx).and_then(|(_, display)| display)?;
        Some(sharex_ui::window_place::TargetScreen { display: Some(display), monitor: None })
    })
}

/// After an editor window opens: on macOS ShareX becomes the active app (`Window.Activate`), so the editor takes the
/// keyboard when it was opened from another process or a hotkey over another app; a window macOS orders in doesn't
/// activate its app. The other systems activate the new window themselves.
pub(crate) fn bring_app_forward(cx: &mut App) {
    crate::sys::bring_app_forward(cx);
}

/// Runs `open`, which opens an editor for a task, then, once its window has opened, brings that window to the front and
/// ShareX forward ([`bring_app_forward`]). A capture started from the main window shows that window again as it ends,
/// and GPUI activates a window once the current update has returned: without this the main window came back over the
/// editor (#1543). Activating the editor's window, after it opened, queues it after the main window's.
pub(crate) fn open_in_front(cx: &mut App, open: impl FnOnce(&mut App) -> gpui::Task<anyhow::Result<gpui::AnyWindowHandle>>) {
    let opening = open(cx);
    sharex_ui::when_open(opening, cx, |opened, cx| {
        // A window that could not open was logged where it was opened.
        if let Ok(window) = opened {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
        bring_app_forward(cx);
    });
}

/// Runs `open` with [`target_screen`] once the current update returns: the Tools menu, the task list, the thumbnails
/// and their shortcuts run inside the main window's update, where its screen can't be read.
pub(crate) fn on_target_screen(cx: &mut App, open: impl FnOnce(Option<sharex_ui::window_place::TargetScreen>, &mut App) + 'static) {
    cx.defer(move |cx| {
        let screen = target_screen(cx);
        open(screen, cx);
    });
}

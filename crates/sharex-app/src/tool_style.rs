//! Shared panel and header styles for dialogs.

use gpui::{div, px, ParentElement, Styled};
use sharex_theme::Palette;
use sharex_ui::border::ScaledBorder;
use sharex_ui::hsla;

/// `Border.panel-card`: the panel background, a 1px border and radius 6.
pub(crate) fn panel_card(p: &Palette) -> gpui::Div {
    div().bg(hsla(p.background_panel)).scaled_border(1.0).border_color(hsla(p.border)).rounded(px(6.0))
}

/// A [`panel_card`] with padding 12 that stacks its rows.
#[cfg(feature = "routes-ui")]
pub(crate) fn card(p: &Palette) -> gpui::Div {
    panel_card(p).p(px(12.0)).flex().flex_col()
}

/// A [`card`]'s title: 14px semibold.
#[cfg(feature = "routes-ui")]
pub(crate) fn card_title(text: impl Into<gpui::SharedString>, p: &Palette) -> gpui::Div {
    div().text_size(px(14.0)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(p.text)).child(text.into())
}

/// A dialog header's icon: `key` at 20px in the accent icon color, centred in a 40px tile of the panel background with
/// radius 6.
pub(crate) fn header_icon_tile(key: &'static str, p: &Palette) -> gpui::Div {
    div()
        .size(px(40.0))
        .flex_none()
        .rounded(px(6.0))
        .bg(hsla(p.background_panel))
        .flex()
        .items_center()
        .justify_center()
        .child(sharex_ui::icon(key, 20.0, p.accent_icon))
}

//! Shared NSH UI helpers for ShareX-Lite (buttons, switches, inputs, SVG icons, cards).

use nsh_base::{button, input, theme};
use nsh_core::{
    element::{ImageSrc, Input},
    prelude::*,
};

/// Resolves a ShareX SVG icon key as an `ImageSrc` for the current theme brightness.
pub fn icon_src(key: &str) -> ImageSrc {
    let dark_bg = dark();
    let pack = sharex_icons::IconPack::Modern;
    let bytes = sharex_icons::svg_source(key, pack, dark_bg).unwrap_or(b"");
    let markup = std::str::from_utf8(bytes).unwrap_or("");
    ImageSrc::svg_markup(markup)
}

/// Renders a ShareX SVG icon tinted with `currentColor` / theme foreground.
pub fn icon_svg(key: &str, size_px: f32) -> impl IntoElement {
    svg(icon_src(key)).w(px(size_px)).h(px(size_px))
}

/// Standard secondary button.
pub fn secondary_btn(label: impl Into<SharedString>, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .child(
            text(label.into())
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().secondary_foreground),
        )
}

/// Primary accent button.
pub fn primary_btn(label: impl Into<SharedString>, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .bg(move || theme().primary)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .child(
            text(label.into())
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().primary_foreground),
        )
}

/// Destructive button (e.g. Delete File).
pub fn danger_btn(label: impl Into<SharedString>, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .bg(move || theme().destructive)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .child(
            text(label.into())
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || white()),
        )
}

/// Filter / segmented pill button whose active styling tracks `active`.
pub fn pill_btn(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .selected(active)
        .on_press(on_press)
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || if active() { theme().primary } else { theme().border })
        .bg(move || if active() { theme().primary } else { theme().secondary })
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        theme().primary_foreground
                    } else {
                        theme().secondary_foreground
                    }
                }),
        )
}

/// Compact themed single-line input box.
pub fn styled_input(
    value: impl Fn() -> String + 'static,
    placeholder: &'static str,
    on_change: impl Fn(&str) + 'static,
) -> Input {
    input()
        .value(value)
        .placeholder(placeholder)
        .on_change(on_change)
        .px_2()
        .py_1()
        .h(px(30.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().input)
        .bg(move || theme().background)
        .text_sm()
        .text_color(move || theme().foreground)
}

/// A settings card container with a section title.
pub fn section_card(title: &'static str) -> View {
    view()
        .p_4()
        .gap_3()
        .rounded(px(8.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .child(
            text(title)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
}

/// Labelled boolean switch row.
pub fn toggle_row(
    label: &'static str,
    subtitle: Option<&'static str>,
    checked: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(text(label).text_sm().text_color(move || theme().foreground))
                .when_some(subtitle, |v, sub| {
                    v.child(text(sub).text_xs().text_color(move || theme().muted_foreground))
                }),
        )
        .child(
            button()
                .selected(checked)
                .on_press(move || on_change(!checked()))
                .w(px(36.0))
                .h(px(20.0))
                .p(px(2.0))
                .rounded(px(10.0))
                .flex_row()
                .items_center()
                .bg(move || if checked() { theme().primary } else { theme().muted })
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(8.0))
                        .bg(move || theme().background)
                        .ml(move || if checked() { px(16.0) } else { px(0.0) }),
                ),
        )
}

/// Labelled horizontal form field row.
pub fn field_row(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_3()
        .child(
            text(label)
                .w(px(165.0))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground),
        )
        .child(view().flex_1().child(control))
}

//! Shared NSH theme tokens and desktop-native UI helpers for ShareX-Lite.

use nsh_base::{SliderValue, button, input, slider, switch, theme};
use nsh_core::{
    element::{AdaptiveColor, ImageSrc, Input, Tokens},
    prelude::*,
};

/// ShareX-Lite design tokens: balanced slate-charcoal dark surface (avoiding stark `#0a0a0a` black),
/// crisp daylight light surface, and ShareX signature sky-blue (`#09AAFF` / `#0086CE`) accent.
const SHAREX_THEME_JSON: &str = r##"{
  "cssVars": {
    "theme": {
      "radius": "0.5rem"
    },
    "light": {
      "background": "#F3F5F8",
      "foreground": "#1A1D24",
      "card": "#FFFFFF",
      "card-foreground": "#1A1D24",
      "popover": "#FFFFFF",
      "popover-foreground": "#1A1D24",
      "primary": "#0086CE",
      "primary-foreground": "#FFFFFF",
      "secondary": "#E9EDF3",
      "secondary-foreground": "#1F242D",
      "muted": "#EAEEF4",
      "muted-foreground": "#5C6473",
      "accent": "#E1F2FC",
      "accent-foreground": "#0B4D73",
      "destructive": "#DC2626",
      "border": "#D8DEE8",
      "input": "#CFD6E2",
      "ring": "#0086CE"
    },
    "dark": {
      "background": "#1E2127",
      "foreground": "#ECEFF4",
      "card": "#272B33",
      "card-foreground": "#ECEFF4",
      "popover": "#2E333D",
      "popover-foreground": "#ECEFF4",
      "primary": "#09AAFF",
      "primary-foreground": "#FFFFFF",
      "secondary": "#323742",
      "secondary-foreground": "#E5E9F0",
      "muted": "#242830",
      "muted-foreground": "#9AA3B2",
      "accent": "#2C3B4B",
      "accent-foreground": "#E8F5FE",
      "destructive": "#E05252",
      "border": "#383D49",
      "input": "#414755",
      "ring": "#09AAFF"
    }
  }
}"##;

/// Builds the ShareX-Lite NSH token table (`nsh-base` defaults merged with `SHAREX_THEME_JSON`).
pub fn sharex_tokens() -> Tokens {
    nsh_base::tokens_of(Some(SHAREX_THEME_JSON)).unwrap_or_default()
}

fn adaptive_to_hex(color: AdaptiveColor) -> String {
    let hsla = if dark() { color.dark } else { color.light };
    hsla.to_hex()
}

/// Resolves a ShareX SVG icon key as an `ImageSrc` for the current theme brightness.
pub fn icon_src(key: &str) -> ImageSrc {
    let hex = if dark() { "#ECEFF4" } else { "#1A1D24" };
    icon_src_hex(key, hex)
}

/// Resolves a ShareX SVG icon key with `currentColor` replaced by `hex` (`#RRGGBB`).
pub fn icon_src_hex(key: &str, hex: &str) -> ImageSrc {
    let dark_bg = dark();
    let pack = sharex_icons::IconPack::Modern;
    let bytes = sharex_icons::svg_source(key, pack, dark_bg).unwrap_or(b"");
    let raw = std::str::from_utf8(bytes).unwrap_or("");
    if raw.contains("currentColor") {
        let tinted = raw.replace("currentColor", hex);
        ImageSrc::svg_markup(&tinted)
    } else {
        ImageSrc::svg_markup(raw)
    }
}

/// Renders a ShareX SVG icon tinted with the theme foreground color.
pub fn icon_svg(key: impl Into<SharedString>, size_px: f32) -> impl IntoElement {
    icon_svg_colored(key, size_px, move || theme().foreground)
}

/// Renders a ShareX SVG icon reactively tinted by `color_fn`.
pub fn icon_svg_colored(
    key: impl Into<SharedString>,
    size_px: f32,
    color_fn: impl Fn() -> AdaptiveColor + 'static,
) -> impl IntoElement {
    let key: SharedString = key.into();
    svg(move || {
        let hex = adaptive_to_hex(color_fn());
        icon_src_hex(&key, &hex)
    })
    .w(px(size_px))
    .h(px(size_px))
}

/// Standard secondary desktop button (28px height).
pub fn secondary_btn(label: impl Into<SharedString>, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().secondary_foreground),
        )
}

/// Secondary desktop button with leading ShareX vector icon.
pub fn secondary_icon_btn(
    icon_key: &'static str,
    label: impl Into<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .h(px(28.0))
        .px(px(10.0))
        .gap(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon_svg_colored(icon_key, 14.0, move || theme().secondary_foreground))
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().secondary_foreground),
        )
}

/// Quiet ghost button for tertiary header utilities (`Hotkeys`, `Settings`, `About`).
pub fn ghost_icon_btn(
    icon_key: &'static str,
    label: impl Into<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .h(px(28.0))
        .px(px(8.0))
        .gap(px(5.0))
        .rounded(px(6.0))
        .bg(move || theme().card)
        .hover(|s| s.bg(move || theme().secondary))
        .active(|s| s.opacity(0.75))
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon_svg_colored(icon_key, 14.0, move || theme().muted_foreground))
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().foreground),
        )
}

/// Primary ShareX accent button (28px height).
pub fn primary_btn(label: impl Into<SharedString>, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .bg(move || theme().primary)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().primary_foreground),
        )
}

/// Primary ShareX accent button with leading icon.
pub fn primary_icon_btn(
    icon_key: &'static str,
    label: impl Into<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .h(px(28.0))
        .px(px(11.0))
        .gap(px(6.0))
        .rounded(px(6.0))
        .bg(move || theme().primary)
        .hover(|s| s.opacity(0.92))
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon_svg_colored(icon_key, 14.0, move || theme().primary_foreground))
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().primary_foreground),
        )
}

/// Destructive button (e.g. Delete File).
pub fn danger_btn(label: impl Into<SharedString>, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .on_press(on_press)
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .bg(move || theme().destructive)
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(label.into())
                .text_xs()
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
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(move || if active() { theme().primary } else { theme().border })
        .bg(move || if active() { theme().primary } else { theme().secondary })
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .flex_row()
        .items_center()
        .justify_center()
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

/// Segmented-control tab button meant to live inside [`segmented_group`].
pub fn segment_btn(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .selected(active)
        .on_press(on_press)
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(5.0))
        .bg(move || if active() { theme().card } else { theme().muted })
        .hover(|s| s.opacity(0.92))
        .active(|s| s.opacity(0.78))
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            text(label.into())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if active() {
                        theme().foreground
                    } else {
                        theme().muted_foreground
                    }
                }),
        )
}

/// Recessed segmented control container.
pub fn segmented_group() -> View {
    view()
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().muted)
        .flex_row()
        .items_center()
}

/// Vertical hairline separator for toolbars.
pub fn toolbar_divider() -> View {
    view()
        .w(px(1.0))
        .h(px(18.0))
        .mx(px(4.0))
        .bg(move || theme().border)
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
        .h(px(28.0))
        .rounded(px(5.0))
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

/// Labelled boolean switch row backed by `nsh_base::switch` (accessible role, Space/Return activation).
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
            switch()
                .checked(checked)
                .on_change(move |v: &bool| on_change(*v))
                .accessibility_label(label)
                .track_class("w-9 h-5 p-0.5 rounded-full flex-row items-center bg-input checked:bg-primary transition-colors")
                .thumb_class("size-4 rounded-full bg-white checked:translate-x-4 transition-transform"),
        )
}

/// Themed continuous/stepped slider backed by `nsh_base::slider`.
pub fn styled_slider(
    value: impl Fn() -> f64 + 'static,
    min: f64,
    max: f64,
    step: f64,
    on_change: impl Fn(f64) + 'static,
    on_change_end: impl Fn(f64) + 'static,
) -> impl IntoElement {
    slider()
        .value(move || Some(SliderValue::Single(value())))
        .min(min)
        .max(max)
        .step(step)
        .on_change(move |v: &SliderValue| on_change(v.end()))
        .on_change_end(move |v: &SliderValue| on_change_end(v.end()))
        .flex_1()
        .track_class("h-6 justify-center")
        .indicator_class("h-1.5 rounded-full bg-input")
        .range_class("rounded-full bg-primary")
        .thumb_class("size-3.5 rounded-full bg-primary border-2 border-background")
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

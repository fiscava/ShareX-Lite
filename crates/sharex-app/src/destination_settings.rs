//! The Destination settings window for ShareX-Lite: Amazon S3 and img.fish.
//!
//! The window edits `AppState::uploaders` (`UploadersConfig`) as it is typed into, and saves `UploadersConfig.json` when
//! it closes.

use crate::destination_pages::{self as pages, Editor, Kind, Section, Step};
use crate::state::AppState;
use gpui::{
    App, AppContext, Entity, FontWeight, Global, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WindowHandle, div, prelude::FluentBuilder, px,
};
use serde_json::Value;
use sharex_l10n::{tr, uploaders as s};
use sharex_ui::settings::{Card, Page, Row, SettingsView};
use sharex_ui::text_undo::SetText as _;
use sharex_ui::Theme;
use std::collections::HashMap;
use std::rc::Rc;

/// The label column of a row (`Grid ColumnDefinitions="210,*"`).
pub(crate) const LABEL_WIDTH: f32 = 210.0;
/// The page's `MaxWidth`.
const PAGE_MAX_WIDTH: f32 = 780.0;

/// Fixed metrics for Destination settings, independent of the Theme spacing slider.
pub(crate) fn window_density() -> sharex_theme::Density {
    sharex_theme::Density::default()
}

/// Whether an open custom dropdown should consume Escape before `SettingsView::key_down` closes the window.
fn should_close_combo_on_escape(key: &str, blocked: bool, combo_open: bool) -> bool {
    key == "escape" && !blocked && combo_open
}

const AWS_IAM_CREDENTIALS_URL: &str = "https://console.aws.amazon.com/iam/home?#security_credential";
const AWS_S3_CONSOLE_URL: &str = "https://console.aws.amazon.com/s3/home";
const AWS_S3_STORAGE_CLASSES_URL: &str = "https://aws.amazon.com/s3/storage-classes/";

/// What the window keeps besides the settings.
#[derive(Default)]
pub(crate) struct DestinationUiState {
    /// Text inputs managed by custom Amazon S3 rows that include a trailing link button.
    s3_inputs: HashMap<&'static str, (Entity<gpui::component::input::InputState>, gpui::Subscription)>,
    /// Last stored values shown by [`DestinationUiState::s3_inputs`] for external sync.
    s3_synced: HashMap<&'static str, String>,
    /// Initialized-once `Endpoints:` preset index, retained across manual `Endpoint:` edits.
    s3_endpoint_choice: Option<Option<usize>>,
    /// Which custom combo (`Endpoints`, `StorageClass`) is currently dropped down.
    pub(crate) open_combo: Option<&'static str>,
}

impl DestinationUiState {
    /// The window closed: clear transient UI state.
    pub(crate) fn close(&mut self) {
        self.s3_inputs.clear();
        self.s3_synced.clear();
        self.s3_endpoint_choice = None;
        self.open_combo = None;
    }

    pub(crate) fn s3_endpoint_selected(&mut self, endpoint: &str) -> Option<usize> {
        *self.s3_endpoint_choice.get_or_insert_with(|| {
            let matched = sharex_uploaders::s3::s3_endpoint_for(endpoint)?;
            sharex_uploaders::s3::S3_ENDPOINTS.iter().position(|e| e == matched)
        })
    }

    pub(crate) fn set_s3_endpoint_selected(&mut self, index: Option<usize>) {
        self.s3_endpoint_choice = Some(index);
    }
}

fn write(path: &[Step], value: Value, cx: &mut App) {
    if let Err(e) = pages::set(&mut AppState::get_mut(cx).uploaders, path, value) {
        log::warn!("destination settings: {e}");
    }
}

/// The row of one editor: a check box with the label, or the label and a colon beside the editor.
fn editor_row(editor: &Editor) -> Option<Row> {
    let label = format!("{}:", editor.label);
    let path = editor.path.clone();
    let kind = editor.member.kind;
    let row = match kind {
        Kind::Bool => {
            let get_path = path.clone();
            Row::check(
                editor.label.clone(),
                move |cx| pages::get_bool(&AppState::get(cx).uploaders, &get_path),
                move |value, cx| write(&path, Value::Bool(value), cx),
            )
        }
        Kind::Text => {
            let get_path = path.clone();
            let row = Row::text(
                label,
                move |cx| pages::get_text(&AppState::get(cx).uploaders, &get_path),
                move |value, cx| write(&path, Value::String(value), cx),
            );
            if pages::is_secret(editor.member) { row.password() } else { row }
        }
        Kind::Int { min, max } => number_row(label, min as f64, max as f64, kind, path),
        Kind::Float => number_row(label, -1_000_000_000.0, 1_000_000_000.0, kind, path),
        Kind::Choice(choices) => {
            let get_path = path.clone();
            Row::combo(
                label,
                choices.labels().into_iter().map(SharedString::from).collect(),
                move |cx| {
                    let value = pages::get(&AppState::get(cx).uploaders, &get_path);
                    choices.index_of(value.as_str().unwrap_or(""))
                },
                move |index, cx| {
                    if let Some((value, _)) = choices.values.get(index) {
                        write(&path, Value::String((*value).into()), cx);
                    }
                },
            )
        }
        Kind::Object(_) => return None,
    };
    Some(match editor.member.description {
        Some(description) => row.tooltip(description),
        None => row,
    })
}

fn number_row(label: String, min: f64, max: f64, kind: Kind, path: Vec<Step>) -> Row {
    let get_path = path.clone();
    Row::number(
        label,
        min,
        max,
        move |cx| pages::get_number(&AppState::get(cx).uploaders, &get_path),
        move |value, cx| {
            if let Err(e) = pages::set_number(&mut AppState::get_mut(cx).uploaders, kind, &path, value) {
                log::warn!("destination settings: {e}");
            }
        },
    )
    .default_increment()
}

pub(crate) fn hint_line(text: String, cx: &App) -> gpui::Div {
    let p = Theme::get(cx).palette.clone();
    sharex_ui::form::hint(SharedString::from(text), &p)
        .flex_1()
        .min_w_0()
        .whitespace_normal()
        .font_weight(FontWeight::NORMAL)
}

fn preview_hint(text: String, cx: &App) -> gpui::AnyElement {
    hint_line(text, cx).my(px(6.0)).into_any_element()
}

fn s3_path(key: &'static str) -> Vec<Step> {
    vec![Step::Key("AmazonS3Settings"), Step::Key(key)]
}

fn s3_label(key: &'static str) -> String {
    format!("{}:", crate::destination_form::format_label(key))
}

fn s3_read_text(key: &'static str, cx: &App) -> String {
    pages::get_text(&AppState::get(cx).uploaders, &s3_path(key))
}

fn s3_text_row(key: &'static str, secret: bool) -> Row {
    let row = Row::text(
        s3_label(key),
        move |cx| s3_read_text(key, cx),
        move |value, cx| write(&s3_path(key), Value::String(value), cx),
    );
    if secret { row.password() } else { row }
}

fn s3_check_row(key: &'static str) -> Row {
    Row::check(
        crate::destination_form::format_label(key),
        move |cx| pages::get_bool(&AppState::get(cx).uploaders, &s3_path(key)),
        move |value, cx| write(&s3_path(key), Value::Bool(value), cx),
    )
}

fn ensure_s3_input(
    ui: &Entity<DestinationUiState>,
    key: &'static str,
    window: &mut gpui::Window,
    cx: &mut App,
) -> Entity<gpui::component::input::InputState> {
    if let Some((state, _)) = ui.read(cx).s3_inputs.get(key) {
        return state.clone();
    }
    let initial = s3_read_text(key, cx);
    let state = cx.new(|cx| gpui::component::input::InputState::new(window, cx).default_value(initial.clone()));
    let ui_cb = ui.clone();
    let sub = cx.subscribe(&state, move |state, event: &gpui::component::input::InputEvent, cx| {
        if matches!(event, gpui::component::input::InputEvent::Change) {
            let value = state.read(cx).value().to_string();
            write(&s3_path(key), Value::String(value), cx);
            let stored = s3_read_text(key, cx);
            ui_cb.update(cx, |ui, _| {
                ui.s3_synced.insert(key, stored);
            });
            crate::main_window::refresh(cx);
            cx.refresh_windows();
        }
    });
    ui.update(cx, |ui, _| {
        ui.s3_synced.insert(key, initial);
        ui.s3_inputs.insert(key, (state.clone(), sub));
    });
    state
}

fn s3_text_with_button_row(ui: &Entity<DestinationUiState>, key: &'static str, button_label: &'static str, url: &'static str) -> Row {
    let ui = ui.clone();
    let label = s3_label(key);
    let row_label = label.clone();
    Row::labeled(label, move |window, cx| {
        let p = Theme::get(cx).palette.clone();
        let d = window_density();
        let state = ensure_s3_input(&ui, key, window, cx);
        let current = s3_read_text(key, cx);
        let editing = window.is_window_active() && gpui::Focusable::focus_handle(&state, cx).is_focused(window);
        let changed = ui.update(cx, |ui, _| {
            let shown = ui.s3_synced.entry(key).or_insert_with(|| current.clone());
            if *shown == current || editing {
                false
            } else {
                *shown = current.clone();
                true
            }
        });
        if changed && state.read(cx).value().as_ref() != current.as_str() {
            state.set_text(current, window, cx);
        }
        let focus = gpui::Focusable::focus_handle(&state, cx);
        let input = sharex_ui::text_menu::input(
            sharex_ui::a11y::text_input(sharex_ui::form::frame_input(&state), row_label.clone()),
            &state,
        );
        let text_box = sharex_ui::form::settings_text_box_for(&focus, true, &p, &d)
            .min_w(px(300.0))
            .flex_1()
            .child(input)
            .child(sharex_ui::focus::reveal(&focus));
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(text_box)
            .child(sharex_ui::settings::settings_button(
                SharedString::from(format!("s3-link-{key}")),
                button_label,
                &p,
                &d,
                move |_, _| sharex_core::shell::open_url(url),
            ))
            .into_any_element()
    })
    .search_text([button_label])
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn custom_combo_row(
    ui: &Entity<DestinationUiState>,
    combo_key: &'static str,
    label: String,
    get_options: impl Fn(&App) -> Vec<SharedString> + 'static,
    get_selected: impl Fn(&mut App) -> Option<usize> + 'static,
    on_select: impl Fn(usize, &mut App) + 'static,
    trailing_link: Option<(&'static str, &'static str)>,
    mut search: Vec<SharedString>,
) -> Row {
    let ui = ui.clone();
    let get_options = Rc::new(get_options);
    let get_selected = Rc::new(get_selected);
    let on_select = Rc::new(on_select);
    if let Some((btn, _)) = trailing_link {
        search.push(SharedString::from(btn));
    }
    let a11y_label = label.clone();
    Row::labeled(label, move |window, cx| {
        let p = Theme::get(cx).palette.clone();
        let d = window_density();
        let labels = get_options(cx);
        let selected = get_selected(cx).filter(|&i| i < labels.len());
        let is_open = ui.read(cx).open_combo == Some(combo_key);
        let current_text = selected.and_then(|i| labels.get(i)).cloned().unwrap_or_default();
        let dismiss_key = format!("dest-{combo_key}");

        let ui_open = ui.clone();
        let set_open = move |open: bool, _: &mut gpui::Window, cx: &mut App| {
            ui_open.update(cx, |ui, cx| {
                if open {
                    ui.open_combo = Some(combo_key);
                } else if ui.open_combo == Some(combo_key) {
                    ui.open_combo = None;
                }
                cx.notify();
            });
            cx.refresh_windows();
        };

        let ui_select = ui.clone();
        let on_select_cb = on_select.clone();
        let select = Rc::new(move |idx: usize, _: &mut gpui::Window, cx: &mut App| {
            on_select_cb(idx, cx);
            ui_select.update(cx, |ui, cx| {
                if ui.open_combo == Some(combo_key) {
                    ui.open_combo = None;
                }
                cx.notify();
            });
            crate::main_window::refresh(cx);
            cx.refresh_windows();
        });

        let nav = sharex_ui::combo::state(SharedString::from(format!("dest-{combo_key}-box")), window, cx);
        let keys = sharex_ui::combo::ComboKeys::new(is_open, labels.clone(), selected, set_open, {
            let select = select.clone();
            move |idx, w, cx| select(idx, w, cx)
        })
        .enabled(true);

        let ui_click = ui.clone();
        let dismiss_click = dismiss_key.clone();
        let trigger = sharex_ui::form::fluent_combo_box_with(
            SharedString::from(format!("dest-{combo_key}-box")),
            None,
            current_text,
            250.0,
            true,
            is_open,
            &p,
        )
        .map(|el| sharex_ui::a11y::name(el, a11y_label.clone()))
        .h(px(d.settings_control_min_height))
        .pl(px(d.settings_control_padding.left - sharex_ui::form::combo_border()))
        .pr(px(d.settings_control_padding.right - sharex_ui::form::combo_border()))
        .on_click(move |e, _, cx| {
            if sharex_ui::dismiss::just_closed(&dismiss_click, e) {
                return;
            }
            ui_click.update(cx, |ui, cx| {
                ui.open_combo = if ui.open_combo == Some(combo_key) { None } else { Some(combo_key) };
                cx.notify();
            });
            cx.refresh_windows();
        });

        let mut wrapper = div()
            .relative()
            .child(sharex_ui::combo::keyboard(trigger, &nav, keys, &p, window, cx));

        if is_open {
            let ui_out = ui.clone();
            let list = sharex_ui::form::combo_list(
                SharedString::from(format!("dest-{combo_key}-list")),
                labels,
                selected.unwrap_or(usize::MAX),
                250.0,
                nav.read(cx).list(),
                &p,
                move |idx, w, cx| select(idx, w, cx),
            );
            let popup = sharex_ui::combo::shrinkable(div())
                .id(SharedString::from(format!("dest-{combo_key}-popup")))
                .on_mouse_down_out(move |e, _, cx| {
                    sharex_ui::dismiss::closed_by_press(dismiss_key.clone(), e.position);
                    ui_out.update(cx, |ui, cx| {
                        if ui.open_combo == Some(combo_key) {
                            ui.open_combo = None;
                            cx.notify();
                        }
                    });
                    cx.refresh_windows();
                })
                .child(list);
            wrapper = sharex_ui::combo::with_drop_down(wrapper, popup, 2);
        }

        match trailing_link {
            Some((btn_label, url)) => div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(wrapper)
                .child(sharex_ui::settings::settings_button(
                    SharedString::from(format!("s3-link-{combo_key}")),
                    btn_label,
                    &p,
                    &d,
                    move |_, _| sharex_core::shell::open_url(url),
                ))
                .into_any_element(),
            None => wrapper.into_any_element(),
        }
    })
    .search_text(search)
}

fn s3_endpoints_row(ui: &Entity<DestinationUiState>) -> Row {
    let options: Vec<SharedString> = sharex_uploaders::s3::S3_ENDPOINTS
        .iter()
        .map(|ep| SharedString::from(ep.name))
        .collect();
    let search = options.clone();
    let (get_ui, set_ui) = (ui.clone(), ui.clone());
    custom_combo_row(
        ui,
        "Endpoints",
        s3_label("Endpoints"),
        move |_| options.clone(),
        move |cx| {
            let current = AppState::get(cx).uploaders.amazon_s3_settings.endpoint.clone().unwrap_or_default();
            get_ui.update(cx, |ui, _| ui.s3_endpoint_selected(&current))
        },
        move |idx, cx| {
            if let Err(e) = pages::apply_s3_endpoint(&mut AppState::get_mut(cx).uploaders, idx) {
                log::warn!("destination settings: {e}");
            } else {
                set_ui.update(cx, |ui, _| ui.set_s3_endpoint_selected(Some(idx)));
            }
        },
        None,
        search,
    )
}

fn s3_storage_class_row(ui: &Entity<DestinationUiState>) -> Row {
    let options: Vec<SharedString> = pages::S3_STORAGE_CLASS
        .labels()
        .into_iter()
        .map(SharedString::from)
        .collect();
    let search = options.clone();
    custom_combo_row(
        ui,
        "StorageClass",
        s3_label("StorageClass"),
        move |_| options.clone(),
        |cx| Some(pages::S3_STORAGE_CLASS.index_of(AppState::get(cx).uploaders.amazon_s3_settings.storage_class.name())),
        move |idx, cx| {
            if let Some((value, _)) = pages::S3_STORAGE_CLASS.values.get(idx) {
                write(&s3_path("StorageClass"), Value::String((*value).into()), cx);
            }
        },
        Some(("?", AWS_S3_STORAGE_CLASSES_URL)),
        search,
    )
}

fn s3_preview_row() -> Row {
    Row::labeled(s3_label("URLPreview"), move |_, cx| {
        let text = sharex_uploaders::s3::preview_url(&AppState::get(cx).uploaders.amazon_s3_settings);
        preview_hint(text, cx)
    })
}

fn s3_remove_extensions_row() -> Row {
    const EXTENSIONS: [(&str, &str); 3] = [
        ("RemoveExtensionImage", "Image"),
        ("RemoveExtensionVideo", "Video"),
        ("RemoveExtensionText", "Text"),
    ];
    let labels: Vec<String> = EXTENSIONS.iter().map(|(_, l)| crate::destination_form::format_label(l)).collect();
    Row::labeled(s3_label("RemoveFileExtensionOn"), move |_, cx| {
        let p = Theme::get(cx).palette.clone();
        let d = window_density();
        let mut boxes = div().flex().items_center().gap(px(12.0));
        for (i, (key, _)) in EXTENSIONS.iter().enumerate() {
            let checked = pages::get_bool(&AppState::get(cx).uploaders, &s3_path(key));
            boxes = boxes.child(
                sharex_ui::form::check_box(
                    SharedString::from(format!("s3-{key}")),
                    labels[i].clone(),
                    checked,
                    true,
                    &p,
                    move |value, window, cx| {
                        write(&s3_path(key), Value::Bool(value), cx);
                        crate::main_window::refresh(cx);
                        window.refresh();
                    },
                )
                .min_h(px(d.settings_check_box_min_height)),
            );
        }
        boxes.into_any_element()
    })
    .search_text(EXTENSIONS.iter().map(|(_, l)| crate::destination_form::format_label(l)))
}

fn s3_custom_domain_enabled(settings: &sharex_uploaders::config::AmazonS3Settings) -> bool {
    settings.use_custom_cname
}

fn s3_multipart_concurrency_enabled(settings: &sharex_uploaders::config::AmazonS3Settings) -> bool {
    settings.use_multipart_upload
}

fn s3_cards(ui: &Entity<DestinationUiState>) -> Vec<Card> {
    let settings = Card::new(
        tr(s::DestinationSettings_Settings),
        vec![
            s3_text_with_button_row(ui, "AccessKeyID", "...", AWS_IAM_CREDENTIALS_URL),
            s3_text_row("SecretAccessKey", true),
            s3_endpoints_row(ui),
            s3_text_row("Endpoint", false),
            s3_text_row("Region", false),
            s3_text_with_button_row(ui, "Bucket", "...", AWS_S3_CONSOLE_URL),
            s3_text_row("ObjectPrefix", false),
            s3_check_row("UseCustomCNAME"),
            s3_text_row("CustomDomain", false)
                .enabled_when(|cx| s3_custom_domain_enabled(&AppState::get(cx).uploaders.amazon_s3_settings)),
            s3_preview_row(),
        ],
    );
    let advanced = Card::new(
        crate::destination_form::format_label("Advanced"),
        vec![
            s3_storage_class_row(ui),
            s3_check_row("SignedPayload"),
            s3_check_row("UseMultipartUpload"),
            Row::number(
                s3_label("MultipartConcurrency"),
                1.0,
                16.0,
                |cx| pages::get_number(&AppState::get(cx).uploaders, &s3_path("MultipartConcurrency")),
                move |value, cx| {
                    if let Err(e) = pages::set_number(
                        &mut AppState::get_mut(cx).uploaders,
                        Kind::Int { min: 1, max: 16 },
                        &s3_path("MultipartConcurrency"),
                        value,
                    ) {
                        log::warn!("destination settings: {e}");
                    }
                },
            )
            .default_increment()
            .enabled_when(|cx| s3_multipart_concurrency_enabled(&AppState::get(cx).uploaders.amazon_s3_settings)),
            s3_check_row("SetPublicACL"),
            s3_check_row("UsePathStyle"),
            s3_remove_extensions_row(),
        ],
    );
    vec![settings, advanced]
}

/// The cards of page `def`.
fn page_cards(def: &pages::PageDef, ui: &Entity<DestinationUiState>) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    if def.id == "amazon-s3" {
        cards.extend(s3_cards(ui));
    } else {
        for section in pages::sections(def) {
            cards.push(match section {
                Section::Card { title, editors } => Card::new(title, editors.iter().filter_map(editor_row).collect()),
            });
        }
    }
    if cards.is_empty() {
        cards.push(Card::new(tr(s::DestinationSettings_Settings), vec![Row::hint(tr(s::DestinationSettings_No_additional_configuration_required))]));
    }
    cards.into_iter().map(|c| c.label_width(LABEL_WIDTH)).collect()
}

/// The window's pages: each group, then its uploaders under it.
pub(crate) fn settings_pages(ui: &Entity<DestinationUiState>, _cx: &App) -> Vec<Page> {
    let mut all = Vec::new();
    for category in pages::CATEGORIES {
        all.push(Page { id: category.id, level: 0, icon: category.icon, title: tr(category.title).into(), cards: Vec::new() });
        for def in category.pages {
            all.push(Page { id: def.id, level: 1, icon: category.icon, title: def.title.text().into(), cards: page_cards(def, ui) });
        }
    }
    all
}

/// Selecting a group shows its first uploader.
fn first_page_of(id: &'static str) -> &'static str {
    pages::CATEGORIES.iter().find(|c| c.id == id).and_then(|c| c.pages.first()).map_or(id, |p| p.id)
}

struct DestinationSettingsRoot {
    view: Entity<SettingsView>,
    ui: Entity<DestinationUiState>,
}

impl gpui::Focusable for DestinationSettingsRoot {
    fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        gpui::Focusable::focus_handle(&self.view, cx)
    }
}

impl gpui::Render for DestinationSettingsRoot {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        sharex_ui::border::set_scale(window);
        div()
            .size_full()
            .capture_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, window, cx| {
                let open = this.ui.read(cx).open_combo.is_some();
                if should_close_combo_on_escape(&e.keystroke.key, sharex_ui::escape::blocked(window, cx), open) {
                    this.ui.update(cx, |ui, cx| {
                        ui.open_combo = None;
                        cx.notify();
                    });
                    cx.stop_propagation();
                    cx.refresh_windows();
                }
            }))
            .child(self.view.clone())
    }
}

#[derive(Default)]
struct OpenWindow(Option<WindowHandle<DestinationSettingsRoot>>);
impl Global for OpenWindow {}

/// Closing saves the uploader settings.
fn closing(ui: &Entity<DestinationUiState>, cx: &mut App) -> bool {
    ui.update(cx, |ui, _| ui.close());
    AppState::get_mut(cx).save_uploaders();
    cx.default_global::<OpenWindow>().0 = None;
    crate::main_window::refresh(cx);
    cx.refresh_windows();
    true
}

/// Opens the Destination settings window, or activates it if it is open.
pub fn open(cx: &mut App) {
    if !crate::upload::uploader_settings_enabled(cx) {
        return;
    }
    cx.default_global::<OpenWindow>();
    if let Some(handle) = cx.global::<OpenWindow>().0
        && handle.update(cx, |_, window, _| window.activate_window()).is_ok()
    {
        return;
    }
    let Some(opening) = sharex_ui::single_window::begin("destination settings", cx) else { return };
    let bounds = sharex_ui::window_place::centered(None, gpui::size(px(1100.0), px(760.0)), cx);
    let title = SharedString::from(tr(s::DestinationSettingsWindow_ShareX_Destination_settings));
    let options = gpui::WindowOptions {
        window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
        titlebar: Some(gpui::TitlebarOptions { title: Some(title.clone()), appears_transparent: false, traffic_light_position: None }),
        window_min_size: Some(gpui::size(px(880.0), px(620.0))),
        app_id: Some("ShareX".into()),
        ..Default::default()
    };
    let ui = cx.new(|_| DestinationUiState::default());
    let result = cx.open_window(options, move |window, cx| {
        window.set_window_title(&title);
        cx.global_mut::<OpenWindow>().0 = window.window_handle().downcast();
        let view = cx.new(|cx| {
            let (for_pages, for_select, for_close) = (ui.clone(), ui.clone(), ui.clone());
            let mut view = SettingsView::new(move |cx| settings_pages(&for_pages, cx), crate::main_window::refresh, window, cx);
            view.section_title_top = 1.0;
            view.button_spacing = 6.0;
            view.density = Some(window_density());
            view.max_page_width = Some(PAGE_MAX_WIDTH);
            view.nav_icons = false;
            view.redirect = Some(Rc::new(first_page_of));
            view.on_select = Some(Rc::new(move |_id, cx| {
                for_select.update(cx, |ui, _| ui.open_combo = None);
            }));
            view.on_close(window, cx, move |_, cx| closing(&for_close, cx));
            view
        });
        cx.new(|_| DestinationSettingsRoot { view, ui })
    });
    opening.detached(result, "destination settings window", cx);
}

#[cfg(test)]
#[path = "destination_settings_tests.rs"]
mod tests;

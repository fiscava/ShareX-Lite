//! SXLIP002 Unified Main Window in Native Shell: newest-first live + persisted timeline,
//! thumbnail grid (default) + list/preview toggle, compact search & media/favorites filters,
//! off-thread LRU thumbnails, and unified context/action handling.

use crate::state::{AppController, ViewMode};
use crate::tasks;
use crate::ui;
use nsh_base::{button, theme};
use nsh_core::{
    desktop::WindowKind,
    element::{
        ImageSrc, Position,
        desktop::{self, MenuItem, popup_menu_at},
    },
    prelude::*,
};
use sharex_core::enums::HotkeyType;
use sharex_core::updater::UpdatePhase;
use sharex_history::{MediaFilter, TimelineEntry, TimelineStatus};
use std::path::Path;

const CARD_TARGET_WIDTH: f32 = 210.0;

pub fn main_window(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_content = ctrl.clone();

    desktop::window()
        .id("main")
        .kind(WindowKind::Normal)
        .title(crate::APP_TITLE)
        .default_size(size(px(980.0), px(660.0)))
        .restore_bounds(true)
        .open(move || ui_sig.main_open.get())
        .on_open_change(move |ev| {
            ui_sig.main_open.set(ev.open);
        })
        .content(move || main_content(ctrl_content.clone()))
}

fn main_content(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let cols = signal(4u32);

    // Trigger lazy initial History.db load when main window renders for the first time.
    if !ctrl.core.lock().unwrap().history_loaded && !ui_sig.loading_history.get_untracked() {
        ctrl.load_history_async(None);
    }

    view()
        .flex_1()
        .relative()
        .bg(move || theme().background)
        .on_key_down(move |ev: &KeyEvent| {
            if ev.modifiers.ctrl && ev.key == "," {
                ui_sig.settings_open.set(true);
            }
        })
        .child(header_toolbar(ctrl.clone()))
        .child(filter_toolbar(ctrl.clone()))
        .child(when(move || ui_sig.status_banner.get().is_some(), move || {
            view()
                .px_4()
                .py_2()
                .flex_row()
                .items_center()
                .justify_between()
                .bg(move || theme().muted)
                .border_b_1()
                .border_color(move || theme().border)
                .child(
                    text(move || ui_sig.status_banner.get().unwrap_or_default())
                        .text_xs()
                        .text_color(move || theme().foreground),
                )
                .child(ui::pill_btn("Dismiss", || false, move || {
                    ui_sig.status_banner.set(None);
                }))
        }))
        .child(
            view()
                .flex_1()
                .on_layout(move |bounds: &Bounds<Points>| {
                    let w = (bounds.size.width.0 - 24.0).max(CARD_TARGET_WIDTH);
                    let count = (w / CARD_TARGET_WIDTH).floor().clamp(1.0, 8.0) as u32;
                    if cols.get_untracked() != count {
                        cols.set(count);
                    }
                })
                .child(dynamic(move || match ui_sig.view_mode.get() {
                    ViewMode::ThumbnailGrid => thumbnail_grid_view(ctrl.clone(), cols).into_element(),
                    ViewMode::ListPreview => list_preview_view(ctrl.clone()).into_element(),
                })),
        )
        .child(crate::update_fx::update_beam_overlay())
}

fn header_toolbar(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let c_cap = ctrl.clone();
    let c_scroll = ctrl.clone();
    let c_rec = ctrl.clone();
    let c_up = ctrl.clone();
    let c_upd = ctrl.clone();

    view()
        .px_4()
        .py_2()
        .gap_2()
        .flex_row()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .pr_2()
                        .child({
                            if let Some(src) = crate::about_window::logo_src() {
                                image(src)
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .object_fit(ResizeMode::Contain)
                                    .into_element()
                            } else {
                                ui::icon_svg_colored(
                                    sharex_icons::app::CAMERA,
                                    18.0,
                                    move || theme().primary,
                                )
                                .into_element()
                            }
                        })
                        .child(
                            text("ShareX-Lite")
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme().foreground),
                        ),
                )
                .child(ui::toolbar_divider())
                .child(ui::primary_icon_btn(sharex_icons::app::REGION, "Region", move || {
                    tasks::run_job(HotkeyType::RectangleRegion, &c_cap);
                }))
                .child(ui::secondary_icon_btn(
                    sharex_icons::app::SCROLLING_CAPTURE,
                    "Scrolling",
                    move || {
                        tasks::run_job(HotkeyType::ScrollingCapture, &c_scroll);
                    },
                ))
                .child(ui::secondary_icon_btn(
                    sharex_icons::app::SCREEN_RECORDING,
                    "Record",
                    move || {
                        tasks::run_job(HotkeyType::ScreenRecorder, &c_rec);
                    },
                ))
                .child(ui::secondary_icon_btn(
                    sharex_icons::app::UPLOAD,
                    "Upload",
                    move || {
                        tasks::upload_file_picker(&c_up);
                    },
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    ui::segmented_group()
                        .child(ui::segment_btn(
                            "Grid",
                            move || ui_sig.view_mode.get() == ViewMode::ThumbnailGrid,
                            move || ui_sig.view_mode.set(ViewMode::ThumbnailGrid),
                        ))
                        .child(ui::segment_btn(
                            "List + Preview",
                            move || ui_sig.view_mode.get() == ViewMode::ListPreview,
                            move || ui_sig.view_mode.set(ViewMode::ListPreview),
                        )),
                )
                .child(ui::toolbar_divider())
                .child(when(
                    move || {
                        matches!(
                            ui_sig.update_status.get().phase,
                            UpdatePhase::Available
                                | UpdatePhase::Downloading
                                | UpdatePhase::Ready
                                | UpdatePhase::Restarting
                        )
                    },
                    move || {
                        let c_action = c_upd.clone();
                        button()
                            .test_id("header-update-action")
                            .accessibility_label("Run update action")
                            .on_press(move || c_action.download_or_restart_update())
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(move || theme().primary)
                            .hover(|s| s.opacity(0.9))
                            .active(|s| s.opacity(0.8))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .child(
                                text(move || match ui_sig.update_status.get().phase {
                                    UpdatePhase::Available => {
                                        let v = ui_sig
                                            .update_status
                                            .get()
                                            .available
                                            .map(|r| r.version)
                                            .unwrap_or_default();
                                        format!("Update v{v}")
                                    }
                                    UpdatePhase::Downloading => "Downloading…".to_owned(),
                                    UpdatePhase::Ready => "Restart".to_owned(),
                                    UpdatePhase::Restarting => "Restarting…".to_owned(),
                                    _ => String::new(),
                                })
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().primary_foreground),
                            )
                    },
                ))
                .child(ui::ghost_icon_btn(
                    sharex_icons::app::KEYBOARD,
                    "Hotkeys",
                    move || ui_sig.hotkeys_open.set(true),
                ))
                .child(ui::ghost_icon_btn(
                    sharex_icons::app::SETTINGS,
                    "Settings",
                    move || ui_sig.settings_open.set(true),
                ))
                .child(ui::ghost_icon_btn(
                    sharex_icons::app::INFO,
                    "About",
                    move || ui_sig.about_open.set(true),
                )),
        )
}

fn filter_toolbar(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let c_search = ctrl.clone();
    let c_all = ctrl.clone();
    let c_img = ctrl.clone();
    let c_vid = ctrl.clone();
    let c_fav = ctrl.clone();
    let c_refresh = ctrl.clone();

    view()
        .px_4()
        .py_2()
        .gap_2()
        .flex_row()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(move || theme().border)
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_1()
                .child(
                    ui::styled_input(
                        move || ui_sig.search_query.get(),
                        "Search captures, URLs, hosts, tags...",
                        move |val| {
                            ui_sig.search_query.set(val.to_owned());
                            c_search.apply_filters();
                        },
                    )
                    .w(px(270.0)),
                )
                .child(
                    ui::segmented_group()
                        .child(ui::segment_btn(
                            "All",
                            move || ui_sig.media_filter.get() == MediaFilter::All,
                            move || {
                                ui_sig.media_filter.set(MediaFilter::All);
                                c_all.apply_filters();
                            },
                        ))
                        .child(ui::segment_btn(
                            "Images",
                            move || ui_sig.media_filter.get() == MediaFilter::Images,
                            move || {
                                ui_sig.media_filter.set(MediaFilter::Images);
                                c_img.apply_filters();
                            },
                        ))
                        .child(ui::segment_btn(
                            "Videos & GIFs",
                            move || ui_sig.media_filter.get() == MediaFilter::VideosAndGifs,
                            move || {
                                ui_sig.media_filter.set(MediaFilter::VideosAndGifs);
                                c_vid.apply_filters();
                            },
                        )),
                )
                .child(ui::pill_btn(
                    "Favorites",
                    move || ui_sig.favorites_only.get(),
                    move || {
                        ui_sig.favorites_only.update(|f| *f = !*f);
                        c_fav.apply_filters();
                    },
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(move || {
                        let shown = ui_sig.entries.with(|e| e.len());
                        let total = ui_sig.total_persisted.get();
                        if ui_sig.loading_history.get() {
                            format!("{shown} shown (loading...)")
                        } else if total > shown {
                            format!("{shown} / {total}")
                        } else {
                            format!("{shown} items")
                        }
                    })
                    .text_xs()
                    .text_color(move || theme().muted_foreground),
                )
                .child(ui::secondary_icon_btn(
                    sharex_icons::app::REFRESH,
                    "Refresh",
                    move || c_refresh.apply_filters(),
                )),
        )
}

fn thumbnail_grid_view(ctrl: AppController, cols: Signal<u32>) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_more = ctrl.clone();
    let ctrl_empty = ctrl.clone();

    list(
        move || ui_sig.entries.with(|e| e.len()),
        move |at: Position| thumbnail_card(at, ctrl.clone()),
    )
    .key_at(move |idx| {
        ui_sig.entries.with(|e| e.get(idx).map(|x| x.id))
    })
    .columns(move || cols.get())
    .estimated_item_size(px(195.0))
    .content_padding(px(12.0))
    .row_gap(px(10.0))
    .column_gap(px(10.0))
    .load_more_threshold(1.5)
    .on_load_more(move |_: &()| {
        ctrl_more.load_next_page_async();
    })
    .empty(empty_history_state(ctrl_empty))
    .flex_1()
}

fn thumbnail_card(at: Position, ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let entry_memo = computed(move || ui_sig.entries.with(|list| list.get(at.index()).cloned()));
    let ctrl_ctx = ctrl.clone();
    let ctrl_thumb = ctrl.clone();

    view()
        .flex_col()
        .p_2()
        .gap_2()
        .rounded(px(8.0))
        .border_1()
        .border_color(move || {
            let sel = ui_sig.selected_id.get();
            if entry_memo.get().is_some_and(|e| Some(e.id) == sel) {
                theme().primary
            } else {
                theme().border
            }
        })
        .bg(move || theme().card)
        .hover(|s| s.opacity(0.95))
        .on_press(move |ev: &PressEvent| {
            if let Some(entry) = entry_memo.get_untracked() {
                ui_sig.selected_id.set(Some(entry.id));
                if ev.clicks >= 2 {
                    if entry.can_open_local_file() {
                        tasks::open_entry_file(&entry);
                    } else if entry.has_remote_url() {
                        tasks::open_entry_url(&entry);
                    }
                }
            }
        })
        .on_context_menu(move |ev: &ContextMenuEvent| {
            if let Some(entry) = entry_memo.get_untracked() {
                ui_sig.selected_id.set(Some(entry.id));
                open_entry_context_menu(entry, ev.page_position, &ctrl_ctx);
            }
        })
        .child(
            view()
                .h(px(128.0))
                .w_full()
                .rounded(px(6.0))
                .overflow_hidden()
                .bg(move || theme().muted)
                .items_center()
                .justify_center()
                .child(dynamic(move || {
                    let _ = ui_sig.thumb_tick.get();
                    let Some(entry) = entry_memo.get() else {
                        return view().into_element();
                    };
                    entry_thumbnail(&entry, &ctrl_thumb, 128.0)
                })),
        )
        .child(
            view()
                .gap(px(2.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            text(move || {
                                entry_memo
                                    .get()
                                    .map(|e| display_title(&e))
                                    .unwrap_or_default()
                            })
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme().foreground)
                            .truncate()
                            .flex_1(),
                        )
                        .child(when(
                            move || entry_memo.get().is_some_and(|e| e.favorite()),
                            || text("*").text_xs().text_color(move || theme().primary),
                        )),
                )
                .child(
                    text(move || {
                        entry_memo
                            .get()
                            .map(|e| status_subtitle(&e))
                            .unwrap_or_default()
                    })
                    .text_xs()
                    .text_color(move || {
                        if entry_memo.get().is_some_and(|e| e.file_missing || matches!(e.status, TimelineStatus::Failed { .. })) {
                            theme().destructive
                        } else {
                            theme().muted_foreground
                        }
                    })
                    .truncate(),
                ),
        )
}

fn list_preview_view(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_more = ctrl.clone();
    let ctrl_row = ctrl.clone();
    let ctrl_preview = ctrl.clone();

    let ctrl_empty = ctrl.clone();

    view()
        .flex_1()
        .flex_row()
        .child(
            view()
                .w(px(390.0))
                .border_r_1()
                .border_color(move || theme().border)
                .child(
                    list(
                        move || ui_sig.entries.with(|e| e.len()),
                        move |at: Position| list_row(at, ctrl_row.clone()),
                    )
                    .key_at(move |idx| ui_sig.entries.with(|e| e.get(idx).map(|x| x.id)))
                    .estimated_item_size(px(58.0))
                    .content_padding(px(8.0))
                    .row_gap(px(4.0))
                    .load_more_threshold(1.5)
                    .on_load_more(move |_: &()| {
                        ctrl_more.load_next_page_async();
                    })
                    .empty(empty_history_state(ctrl_empty))
                    .flex_1(),
                ),
        )
        .child(
            view()
                .flex_1()
                .p_4()
                .child(dynamic(move || {
                    let _ = ui_sig.thumb_tick.get();
                    let sel = ui_sig.selected_id.get();
                    let entry = ui_sig
                        .entries
                        .with(|list| sel.and_then(|id| list.iter().find(|e| e.id == id).cloned()));
                    preview_pane(entry, ctrl_preview.clone()).into_element()
                })),
        )
}

fn list_row(at: Position, ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let entry_memo = computed(move || ui_sig.entries.with(|list| list.get(at.index()).cloned()));
    let ctrl_ctx = ctrl.clone();
    let ctrl_thumb = ctrl.clone();

    button()
        .flex_row()
        .items_center()
        .gap_2()
        .p_2()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || {
            let sel = ui_sig.selected_id.get();
            if entry_memo.get().is_some_and(|e| Some(e.id) == sel) {
                theme().primary
            } else {
                theme().border
            }
        })
        .bg(move || theme().card)
        .on_press(move || {
            if let Some(entry) = entry_memo.get_untracked() {
                ui_sig.selected_id.set(Some(entry.id));
            }
        })
        .on_context_menu(move |ev: &ContextMenuEvent| {
            if let Some(entry) = entry_memo.get_untracked() {
                ui_sig.selected_id.set(Some(entry.id));
                open_entry_context_menu(entry, ev.page_position, &ctrl_ctx);
            }
        })
        .child(
            view()
                .w(px(40.0))
                .h(px(40.0))
                .rounded(px(4.0))
                .overflow_hidden()
                .bg(move || theme().muted)
                .items_center()
                .justify_center()
                .child(dynamic(move || {
                    let _ = ui_sig.thumb_tick.get();
                    let Some(entry) = entry_memo.get() else {
                        return view().into_element();
                    };
                    entry_thumbnail(&entry, &ctrl_thumb, 40.0)
                })),
        )
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(
                    text(move || entry_memo.get().map(|e| display_title(&e)).unwrap_or_default())
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme().foreground)
                        .truncate(),
                )
                .child(
                    text(move || entry_memo.get().map(|e| status_subtitle(&e)).unwrap_or_default())
                        .text_xs()
                        .text_color(move || theme().muted_foreground)
                        .truncate(),
                ),
        )
        .child(when(
            move || entry_memo.get().is_some_and(|e| e.favorite()),
            || text("*").text_sm().text_color(move || theme().primary),
        ))
}

fn preview_pane(entry: Option<TimelineEntry>, ctrl: AppController) -> impl IntoElement {
    let Some(entry) = entry else {
        return view()
            .flex_1()
            .items_center()
            .justify_center()
            .child(
                text("Select an item to preview")
                    .text_sm()
                    .text_color(move || theme().muted_foreground),
            )
            .into_element();
    };

    let e_open = entry.clone();
    let e_reveal = entry.clone();
    let e_annotate = entry.clone();
    let e_url = entry.clone();
    let e_copy_img = entry.clone();
    let e_copy_path = entry.file_path.clone();
    let e_fav = entry.clone();
    let e_up = entry.clone();
    let e_rm = entry.clone();
    let e_del = entry.clone();

    let c_annotate = ctrl.clone();
    let c_copy_img = ctrl.clone();
    let c_copy_path = ctrl.clone();
    let c_copy_url = ctrl.clone();
    let c_fav = ctrl.clone();
    let c_up = ctrl.clone();
    let c_rm = ctrl.clone();
    let c_del = ctrl.clone();

    let is_fav = entry.favorite();
    let is_persisted = entry.is_persisted();
    let has_local = entry.can_open_local_file();
    let is_image = entry.matches_media(sharex_history::MediaFilter::Images);
    let has_url = entry.has_remote_url();
    let url_display = if !entry.shortened_url.is_empty() {
        entry.shortened_url.clone()
    } else {
        entry.url.clone()
    };

    view()
        .flex_1()
        .gap_3()
        .child(
            view()
                .flex_1()
                .rounded(px(8.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().muted)
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(preview_visual(&entry, &ctrl)),
        )
        .child(
            view()
                .p_3()
                .gap_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .child(
                    text(display_title(&entry))
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                )
                .when(entry.file_missing, |v| {
                    v.child(
                        text("Local file missing on disk (remote URL and removal remain available)")
                            .text_xs()
                            .text_color(move || theme().destructive),
                    )
                })
                .when(!entry.file_path.is_empty(), |v| {
                    v.child(
                        text(format!("Path: {}", entry.file_path))
                            .text_xs()
                            .text_color(move || theme().muted_foreground)
                            .truncate(),
                    )
                })
                .when(!url_display.is_empty(), |v| {
                    v.child(
                        text(format!("URL: {url_display}"))
                            .text_xs()
                            .text_color(move || theme().primary)
                            .truncate(),
                    )
                })
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .when(has_local, |v| {
                            v.child(ui::secondary_btn("Open File", move || tasks::open_entry_file(&e_open)))
                                .child(ui::secondary_btn("Open Folder", move || tasks::reveal_entry_folder(&e_reveal)))
                                .child(ui::secondary_btn("Copy Image", move || tasks::copy_entry_image(&e_copy_img, &c_copy_img)))
                        })
                        .when(!entry.file_path.is_empty(), |v| {
                            v.child(ui::secondary_btn("Copy File Path", move || tasks::copy_text_value(&e_copy_path, &c_copy_path)))
                        })
                        .when(has_local && is_image, |v| {
                            v.child(ui::secondary_btn("Annotate", move || {
                                crate::editor::open_editor_for_file(
                                    std::path::PathBuf::from(&e_annotate.file_path),
                                    &c_annotate,
                                );
                            }))
                        })
                        .when(has_url, |v| {
                            let u = url_display.clone();
                            v.child(ui::secondary_btn("Open URL", move || tasks::open_entry_url(&e_url)))
                                .child(ui::secondary_btn("Copy URL", move || tasks::copy_text_value(&u, &c_copy_url)))
                        })
                        .when(has_local || ctrl.thumbs.session_image(entry.id).is_some(), |v| {
                            v.child(ui::secondary_btn("Upload", move || {
                                let dest = c_up.core.lock().unwrap().config.default_task_settings.file_destination.clone();
                                let dest = if dest.is_empty() { "ImgFish".into() } else { dest };
                                tasks::upload_entry_to(&e_up, &dest, &c_up);
                            }))
                        })
                        .when(is_persisted, |v| {
                            v.child(ui::pill_btn(
                                if is_fav { "Unfavorite" } else { "Favorite" },
                                move || is_fav,
                                move || tasks::toggle_entry_favorite(&e_fav, &c_fav),
                            ))
                        })
                        .child(ui::secondary_btn("Remove from History", move || {
                            tasks::remove_from_history(&e_rm, &c_rm);
                        }))
                        .when(has_local, |v| {
                            v.child(ui::danger_btn("Delete File", move || {
                                tasks::delete_entry_file(e_del.clone(), &c_del);
                            }))
                        }),
                ),
        )
        .into_element()
}

fn preview_visual(entry: &TimelineEntry, ctrl: &AppController) -> AnyElement {
    if let Some(img) = ctrl.thumbs.session_image(entry.id) {
        let (w, h) = img.dimensions();
        let src = ImageSrc::rgba(w, h, img.as_raw().to_vec());
        return image(src).w_full().h_full().object_fit(ResizeMode::Contain).into_element();
    }
    if entry.can_open_local_file() && is_image_path(&entry.file_path) {
        return image(entry.file_path.clone())
            .w_full()
            .h_full()
            .object_fit(ResizeMode::Contain)
            .into_element();
    }
    if entry.file_missing {
        return text("Missing File")
            .text_sm()
            .text_color(move || theme().destructive)
            .into_element();
    }
    ui::icon_svg(sharex_icons::app::FILM, 42.0).into_element()
}

fn entry_thumbnail(entry: &TimelineEntry, ctrl: &AppController, box_h: f32) -> AnyElement {
    if let Some(thumb) = ctrl.thumbs.get_session_thumb(entry.id) {
        return image(thumb.to_image_src())
            .w_full()
            .h(px(box_h))
            .object_fit(ResizeMode::Cover)
            .into_element();
    }
    if entry.can_open_local_file() && is_image_path(&entry.file_path) {
        let notify = ctrl.clone();
        if let Some(thumb) = ctrl
            .thumbs
            .get_or_decode_file(Path::new(&entry.file_path), move || notify.bump_thumbs())
        {
            return image(thumb.to_image_src())
                .w_full()
                .h(px(box_h))
                .object_fit(ResizeMode::Cover)
                .into_element();
        }
    }
    if entry.file_missing {
        return text("Missing")
            .text_xs()
            .text_color(move || theme().destructive)
            .into_element();
    }
    if is_video_or_gif_path(&entry.file_name, &entry.file_path) {
        return ui::icon_svg(sharex_icons::app::FILM, (box_h * 0.45).min(28.0)).into_element();
    }
    ui::icon_svg(sharex_icons::app::IMAGE, (box_h * 0.45).min(28.0)).into_element()
}

fn open_entry_context_menu(entry: TimelineEntry, at: Point<Points>, ctrl: &AppController) {
    let has_local = entry.can_open_local_file();
    let has_path = !entry.file_path.is_empty();
    let has_url = entry.has_remote_url();
    let has_image = has_local || ctrl.thumbs.session_image(entry.id).is_some();
    let is_persisted = entry.is_persisted();
    let is_fav = entry.favorite();
    let path_str = entry.file_path.clone();
    let url_str = if !entry.shortened_url.is_empty() {
        entry.shortened_url.clone()
    } else {
        entry.url.clone()
    };

    let e1 = entry.clone();
    let e2 = entry.clone();
    let e3 = entry.clone();
    let e4 = entry.clone();
    let e5 = entry.clone();
    let e6 = entry.clone();
    let e7 = entry.clone();
    let e8 = entry.clone();
    let e9 = entry.clone();
    let e10 = entry.clone();

    let c1 = ctrl.clone();
    let c2 = ctrl.clone();
    let c3 = ctrl.clone();
    let c4 = ctrl.clone();
    let c5 = ctrl.clone();
    let c6 = ctrl.clone();
    let c7 = ctrl.clone();
    let c8 = ctrl.clone();
    let c9 = ctrl.clone();

    let items = vec![
        MenuItem::new("Open file")
            .disabled(!has_local)
            .on_select(move || tasks::open_entry_file(&e1)),
        MenuItem::new("Open folder")
            .disabled(!has_path)
            .on_select(move || tasks::reveal_entry_folder(&e2)),
        MenuItem::new("Open URL")
            .disabled(!has_url)
            .on_select(move || tasks::open_entry_url(&e3)),
        MenuItem::separator(),
        MenuItem::new("Copy image")
            .disabled(!has_image)
            .on_select(move || tasks::copy_entry_image(&e4, &c1)),
        MenuItem::new("Copy file")
            .disabled(!has_local)
            .on_select(move || tasks::copy_entry_file(&e5, &c2)),
        MenuItem::new("Copy file path")
            .disabled(!has_path)
            .on_select(move || tasks::copy_text_value(&path_str, &c9)),
        MenuItem::new("Copy URL")
            .disabled(!has_url)
            .on_select(move || tasks::copy_text_value(&url_str, &c3)),
        MenuItem::separator(),
        MenuItem::submenu(
            "Upload",
            [
                MenuItem::new("img.fish")
                    .disabled(!has_image)
                    .on_select(move || tasks::upload_entry_to(&e6, "ImgFish", &c4)),
                MenuItem::new("Amazon S3")
                    .disabled(!has_image)
                    .on_select(move || tasks::upload_entry_to(&e7, "AmazonS3", &c5)),
            ],
        ),
        MenuItem::new(if is_fav { "Remove favorite" } else { "Favorite" })
            .disabled(!is_persisted)
            .on_select(move || tasks::toggle_entry_favorite(&e8, &c6)),
        MenuItem::separator(),
        MenuItem::new("Remove from history")
            .on_select(move || tasks::remove_from_history(&e9, &c7)),
        MenuItem::new("Delete file...")
            .disabled(!has_local)
            .destructive(true)
            .on_select(move || tasks::delete_entry_file(e10.clone(), &c8)),
    ];
    let answer = popup_menu_at(items, at);
    spawn(async move {
        let _ = answer.await;
    });
}

fn empty_history_state(ctrl: AppController) -> impl IntoElement {
    view()
        .flex_1()
        .p_6()
        .items_center()
        .justify_center()
        .gap_3()
        .child(
            view()
                .w(px(48.0))
                .h(px(48.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .items_center()
                .justify_center()
                .child(ui::icon_svg_colored(
                    sharex_icons::app::CAMERA,
                    24.0,
                    move || theme().primary,
                )),
        )
        .child(
            text("No captures yet")
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
        .child(
            text("Use Region, Scrolling, Record, or Upload above. Captures saved to disk or uploaded persist in History.db.")
                .text_xs()
                .text_color(move || theme().muted_foreground),
        )
        .child(ui::primary_icon_btn(
            sharex_icons::app::REGION,
            "Capture Region",
            move || tasks::run_job(HotkeyType::RectangleRegion, &ctrl),
        ))
}

fn display_title(entry: &TimelineEntry) -> String {
    if !entry.file_name.is_empty() {
        entry.file_name.clone()
    } else if !entry.file_path.is_empty() {
        sharex_core::files::file_name(&entry.file_path)
    } else if !entry.url.is_empty() {
        entry.url.clone()
    } else {
        "Untitled".into()
    }
}

fn status_subtitle(entry: &TimelineEntry) -> String {
    match &entry.status {
        TimelineStatus::InProgress { label, progress } => match progress {
            Some(p) => format!("{label} ({:.0}%)", p * 100.0),
            None => label.clone(),
        },
        TimelineStatus::Failed { message } => format!("Failed: {message}"),
        TimelineStatus::SessionOnly => "Clipboard only (this session)".into(),
        TimelineStatus::Persisted => {
            if entry.file_missing {
                if !entry.host.is_empty() {
                    format!("Missing file | {}", entry.host)
                } else {
                    "Missing local file".into()
                }
            } else if !entry.host.is_empty() {
                entry.host.clone()
            } else if let Some(dt) = entry.date_time {
                dt.format("%Y-%m-%d %H:%M").to_string()
            } else {
                entry.kind.clone()
            }
        }
    }
}

fn is_image_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff"
            )
        })
}

fn is_video_or_gif_path(name: &str, path: &str) -> bool {
    [name, path].into_iter().any(|p| {
        Path::new(p)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "gif" | "mp4" | "webm" | "mkv" | "mov"))
    })
}

//! Settings, Hotkeys, and About NSH dialogs for ShareX-Lite.

use crate::hotkeys::{
    default_input_key_for_job, ensure_lite_hotkey_slots, format_hotkey, hotkey_from_nsh_event,
    is_lite_hotkey_job, parse_hotkey_str, sync_global_shortcuts, unregister_all_active_hotkeys,
};
use crate::hotkeys_wayland;
use crate::state::{AppController, HotkeyRegStatus};
use crate::ui;
use nsh_base::theme;
use nsh_core::{
    desktop::WindowKind,
    element::desktop,
    file_dialog::OpenDialog,
    platform::Appearance,
    prelude::*,
};
use sharex_core::enums::{HotkeyType, ImageFormat};
use sharex_core::input_key::{HotkeyInfo, InputKey};
use sharex_core::settings::{HotkeySettings, SHAREX_VERSION};
use sharex_uploaders::config::AmazonS3StorageClass;

pub fn settings_dialog(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_close = ctrl.clone();
    desktop::window()
        .id("settings")
        .parent("main")
        .kind(WindowKind::Dialog)
        .title("ShareX-Lite Settings")
        .default_size(size(px(660.0), px(540.0)))
        .open(move || ui_sig.settings_open.get())
        .on_open_change(move |ev| {
            ui_sig.settings_open.set(ev.open);
            if !ev.open {
                ctrl_close.core.lock().unwrap().save_all();
            }
        })
        .content(move || settings_content(ctrl.clone()))
}

fn settings_content(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_save = ctrl.clone();

    view()
        .flex_1()
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(move || theme().border)
                .child(
                    ui::segmented_group()
                        .child(ui::segment_btn("General & Paths", move || ui_sig.settings_tab.get() == 0, move || ui_sig.settings_tab.set(0)))
                        .child(ui::segment_btn("Image & Save", move || ui_sig.settings_tab.get() == 1, move || ui_sig.settings_tab.set(1)))
                        .child(ui::segment_btn("Amazon S3", move || ui_sig.settings_tab.get() == 2, move || ui_sig.settings_tab.set(2)))
                        .child(ui::segment_btn("img.fish", move || ui_sig.settings_tab.get() == 3, move || ui_sig.settings_tab.set(3))),
                )
                .child(ui::primary_btn("Done", move || {
                    ctrl_save.core.lock().unwrap().save_all();
                    ui_sig.settings_open.set(false);
                })),
        )
        .child(
            scroll()
                .flex_1()
                .p_4()
                .child(dynamic(move || {
                    let _ = ui_sig.config_rev.get();
                    match ui_sig.settings_tab.get() {
                        0 => general_tab(ctrl.clone()).into_element(),
                        1 => image_tab(ctrl.clone()).into_element(),
                        2 => s3_tab(ctrl.clone()).into_element(),
                        _ => imgfish_tab(ctrl.clone()).into_element(),
                    }
                })),
        )
}

fn bump_cfg(ctrl: &AppController) {
    if let Some(ui) = ctrl.try_ui() {
        ui.config_rev.update(|n| *n = n.wrapping_add(1));
    }
}

/// Mutates core settings, persists `ApplicationConfig`/`HotkeysConfig`, and drops the mutex
/// before bumping reactive UI signals (which synchronously re-evaluate `dynamic` closures).
fn update_config(ctrl: &AppController, refresh: bool, f: impl FnOnce(&mut crate::state::CoreState)) {
    {
        let mut g = ctrl.core.lock().unwrap();
        f(&mut g);
        g.save_all();
    }
    if refresh {
        bump_cfg(ctrl);
    }
}

/// Mutates uploader settings, persists `UploadersConfig`, and drops the mutex before bumping UI.
fn update_uploaders(ctrl: &AppController, refresh: bool, f: impl FnOnce(&mut crate::state::CoreState)) {
    {
        let mut g = ctrl.core.lock().unwrap();
        f(&mut g);
        g.save_uploaders();
    }
    if refresh {
        bump_cfg(ctrl);
    }
}

fn general_tab(ctrl: AppController) -> impl IntoElement {
    let ctrl_pick = ctrl.clone();
    let ctrl_theme_sys = ctrl.clone();
    let ctrl_theme_light = ctrl.clone();
    let ctrl_theme_dark = ctrl.clone();
    let ctrl_save_flag = ctrl.clone();
    let ctrl_clip_flag = ctrl.clone();
    let ctrl_upload_flag = ctrl.clone();
    let ctrl_dest = ctrl.clone();
    let ctrl_del = ctrl.clone();
    let ctrl_custom = ctrl.clone();
    let ctrl_path = ctrl.clone();
    let ctrl_sub = ctrl.clone();

    let (
        use_system_theme,
        theme_name,
        use_custom,
        custom_path,
        sub_pattern,
        save_to_file,
        copy_clip,
        upload_after,
        dest,
        confirm_delete,
    ) = {
        let g = ctrl.core.lock().unwrap();
        let ac = g.config.default_task_settings.after_capture_job;
        use sharex_core::enums::AfterCaptureTasks;
        (
            g.config.theme_options.use_system_theme,
            g.config.theme_options.theme.clone(),
            g.config.use_custom_screenshots_path,
            g.config.custom_screenshots_path.clone(),
            g.config.save_image_sub_folder_pattern.clone(),
            ac.contains(AfterCaptureTasks::SaveImageToFile),
            ac.contains(AfterCaptureTasks::CopyImageToClipboard),
            ac.contains(AfterCaptureTasks::UploadImageToHost),
            g.config.default_task_settings.image_file_destination.clone(),
            g.config.show_file_delete_confirmation,
        )
    };
    let is_light = !use_system_theme && theme_name.eq_ignore_ascii_case("Light");
    let is_dark = !use_system_theme && !is_light;

    view()
        .gap_3()
        .child(
            ui::section_card("Appearance")
                .child(ui::field_row(
                    "Theme mode",
                    ui::segmented_group()
                        .child(ui::segment_btn("System", move || use_system_theme, move || {
                            set_color_scheme(Appearance::System);
                            update_config(&ctrl_theme_sys, true, |g| {
                                g.config.theme_options.use_system_theme = true;
                            });
                        }))
                        .child(ui::segment_btn("Light", move || is_light, move || {
                            set_color_scheme(Appearance::Light);
                            update_config(&ctrl_theme_light, true, |g| {
                                g.config.theme_options.use_system_theme = false;
                                g.config.theme_options.theme = "Light".into();
                            });
                        }))
                        .child(ui::segment_btn("Dark", move || is_dark, move || {
                            set_color_scheme(Appearance::Dark);
                            update_config(&ctrl_theme_dark, true, |g| {
                                g.config.theme_options.use_system_theme = false;
                                g.config.theme_options.theme = "Dark".into();
                            });
                        })),
                )),
        )
        .child(
            ui::section_card("After Capture")
                .child(ui::toggle_row(
                    "Save captures to folder",
                    Some("Persist saved screenshots and recordings to History.db"),
                    move || save_to_file,
                    move |on| {
                        update_config(&ctrl_save_flag, true, |g| {
                            g.config.default_task_settings.after_capture_job.set(sharex_core::enums::AfterCaptureTasks::SaveImageToFile, on);
                        });
                    },
                ))
                .child(ui::toggle_row(
                    "Copy image to clipboard",
                    Some("Unsaved clipboard-only captures stay for this session only"),
                    move || copy_clip,
                    move |on| {
                        update_config(&ctrl_clip_flag, true, |g| {
                            g.config.default_task_settings.after_capture_job.set(sharex_core::enums::AfterCaptureTasks::CopyImageToClipboard, on);
                        });
                    },
                ))
                .child(ui::toggle_row(
                    "Upload automatically after capture",
                    Some("Uploads using the selected destination below"),
                    move || upload_after,
                    move |on| {
                        update_config(&ctrl_upload_flag, true, |g| {
                            g.config.default_task_settings.after_capture_job.set(sharex_core::enums::AfterCaptureTasks::UploadImageToHost, on);
                        });
                    },
                ))
                .child(ui::field_row(
                    "Upload destination",
                    {
                        let is_imgfish = dest.eq_ignore_ascii_case("ImgFish") || dest.is_empty();
                        let is_s3 = dest.eq_ignore_ascii_case("AmazonS3");
                        view()
                            .flex_row()
                            .gap_2()
                            .child(ui::pill_btn(
                                "img.fish",
                                move || is_imgfish,
                                {
                                    let ctrl = ctrl_dest.clone();
                                    move || {
                                        update_config(&ctrl, true, |g| {
                                            g.config.default_task_settings.image_file_destination = "ImgFish".into();
                                            g.config.default_task_settings.file_destination = "ImgFish".into();
                                        });
                                    }
                                },
                            ))
                            .child(ui::pill_btn(
                                "Amazon S3",
                                move || is_s3,
                                move || {
                                    update_config(&ctrl_dest, true, |g| {
                                        g.config.default_task_settings.image_file_destination = "AmazonS3".into();
                                        g.config.default_task_settings.file_destination = "AmazonS3".into();
                                    });
                                },
                            ))
                    },
                )),
        )
        .child(
            ui::section_card("Paths & History")
                .child(ui::toggle_row(
                    "Use custom screenshots folder",
                    None,
                    move || use_custom,
                    move |on| {
                        update_config(&ctrl_custom, true, |g| {
                            g.config.use_custom_screenshots_path = on;
                        });
                    },
                ))
                .child(ui::field_row(
                    "Screenshots folder",
                    view()
                        .flex_row()
                        .gap_2()
                        .items_center()
                        .child(
                            ui::styled_input(
                                move || custom_path.clone(),
                                "Default (Personal/Screenshots)",
                                move |val| {
                                    update_config(&ctrl_path, false, |g| {
                                        g.config.custom_screenshots_path = val.to_owned();
                                    });
                                },
                            )
                            .flex_1(),
                        )
                        .child(ui::secondary_btn("Browse", move || {
                            let ctrl = ctrl_pick.clone();
                            let answer = pick_paths(OpenDialog::folders().title("Select Screenshots Folder"));
                            spawn(async move {
                                if let Ok(Some(paths)) = answer.await
                                    && let Some(folder) = paths.into_iter().next()
                                {
                                    update_config(&ctrl, true, |g| {
                                        g.config.use_custom_screenshots_path = true;
                                        g.config.custom_screenshots_path = folder.to_string_lossy().into_owned();
                                    });
                                }
                            });
                        })),
                ))
                .child(ui::field_row(
                    "Subfolder pattern",
                    ui::styled_input(
                        move || sub_pattern.clone(),
                        "%y-%mo",
                        move |val| {
                            update_config(&ctrl_sub, false, |g| {
                                g.config.save_image_sub_folder_pattern = val.to_owned();
                            });
                        },
                    ),
                ))
                .child(ui::toggle_row(
                    "Confirm before deleting files",
                    Some("Show confirmation dialog when using Delete file"),
                    move || confirm_delete,
                    move |on| {
                        update_config(&ctrl_del, true, |g| {
                            g.config.show_file_delete_confirmation = on;
                        });
                    },
                )),
        )
}

fn image_tab(ctrl: AppController) -> impl IntoElement {
    let img = ctrl.core.lock().unwrap().config.default_task_settings.image();
    let current_fmt = img.image_format;
    let jpeg_quality = signal(img.image_jpeg_quality.clamp(0, 100) as f64);
    let auto_jpeg = img.image_auto_use_jpeg;
    let auto_limit = img.image_auto_use_jpeg_size.to_string();
    let webp_lossless = img.image_web_p_lossless;
    let show_cursor = ctrl.core.lock().unwrap().config.default_task_settings.capture().show_cursor;

    let ctrl_q = ctrl.clone();
    let ctrl_auto = ctrl.clone();
    let ctrl_limit = ctrl.clone();
    let ctrl_webp = ctrl.clone();
    let ctrl_cursor = ctrl.clone();

    let formats = [
        (ImageFormat::PNG, "PNG"),
        (ImageFormat::JPEG, "JPEG"),
        (ImageFormat::WEBP, "WebP"),
        (ImageFormat::GIF, "GIF"),
        (ImageFormat::BMP, "BMP"),
    ];

    view()
        .gap_3()
        .child(
            ui::section_card("Image Encoding").child(ui::field_row(
                "Output format",
                view().flex_row().gap_1().children(formats.into_iter().map(move |(fmt, label)| {
                    let ctrl = ctrl.clone();
                    ui::pill_btn(
                        label,
                        move || current_fmt == fmt,
                        move || {
                            update_config(&ctrl, true, |g| {
                                g.config
                                    .default_task_settings
                                    .image_settings
                                    .get_or_insert_with(Default::default)
                                    .image_format = fmt;
                            });
                        },
                    )
                })),
            ))
            .child(ui::field_row(
                "JPEG quality",
                view()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(ui::styled_slider(
                        move || jpeg_quality.get(),
                        0.0,
                        100.0,
                        1.0,
                        move |v| jpeg_quality.set(v.round().clamp(0.0, 100.0)),
                        move |v| {
                            let q = v.round().clamp(0.0, 100.0) as i32;
                            jpeg_quality.set(q as f64);
                            update_config(&ctrl_q, false, |g| {
                                g.config
                                    .default_task_settings
                                    .image_settings
                                    .get_or_insert_with(Default::default)
                                    .image_jpeg_quality = q;
                            });
                        },
                    ))
                    .child(
                        text(move || format!("{}%", jpeg_quality.get().round() as i32))
                            .w(px(36.0))
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme().foreground),
                    ),
            ))
            .child(ui::toggle_row(
                "Auto-switch large images to JPEG",
                None,
                move || auto_jpeg,
                move |on| {
                    update_config(&ctrl_auto, true, |g| {
                        g.config
                            .default_task_settings
                            .image_settings
                            .get_or_insert_with(Default::default)
                            .image_auto_use_jpeg = on;
                    });
                },
            ))
            .child(ui::field_row(
                "Auto-JPEG threshold (KB)",
                ui::styled_input(
                    move || auto_limit.clone(),
                    "2048",
                    move |val| {
                        if let Ok(kb) = val.trim().parse::<i32>() {
                            update_config(&ctrl_limit, false, |g| {
                                g.config
                                    .default_task_settings
                                    .image_settings
                                    .get_or_insert_with(Default::default)
                                    .image_auto_use_jpeg_size = kb.max(0);
                            });
                        }
                    },
                ),
            ))
            .child(ui::toggle_row(
                "Lossless WebP",
                None,
                move || webp_lossless,
                move |on| {
                    update_config(&ctrl_webp, true, |g| {
                        g.config
                            .default_task_settings
                            .image_settings
                            .get_or_insert_with(Default::default)
                            .image_web_p_lossless = on;
                    });
                },
            )),
        )
        .child(ui::section_card("Capture").child(ui::toggle_row(
            "Include mouse cursor in captures",
            None,
            move || show_cursor,
            move |on| {
                update_config(&ctrl_cursor, true, |g| {
                    g.config
                        .default_task_settings
                        .capture_settings
                        .get_or_insert_with(Default::default)
                        .show_cursor = on;
                });
            },
        )))
}

fn s3_tab(ctrl: AppController) -> impl IntoElement {
    let s3 = ctrl.core.lock().unwrap().uploaders.amazon_s3_settings.clone();
    let ak = s3.access_key_id.clone().unwrap_or_default();
    let sk = s3.secret_access_key.clone().unwrap_or_default();
    let endpoint = s3.endpoint.clone().unwrap_or_default();
    let region = s3.region.clone().unwrap_or_default();
    let bucket = s3.bucket.clone().unwrap_or_default();
    let prefix = s3.object_prefix.clone().unwrap_or_default();
    let domain = s3.custom_domain.clone().unwrap_or_default();

    let c1 = ctrl.clone();
    let c2 = ctrl.clone();
    let c3 = ctrl.clone();
    let c4 = ctrl.clone();
    let c5 = ctrl.clone();
    let c6 = ctrl.clone();
    let c7 = ctrl.clone();
    let c8 = ctrl.clone();
    let c9 = ctrl.clone();
    let c10 = ctrl.clone();

    view().gap_3().child(
        ui::section_card("Amazon S3 Uploader")
            .child(ui::field_row(
                "Access Key ID",
                ui::styled_input(move || ak.clone(), "AKIA...", move |v| {
                    let mut g = c1.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.access_key_id = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                }),
            ))
            .child(ui::field_row(
                "Secret Access Key",
                ui::styled_input(move || sk.clone(), "Secret key", move |v| {
                    let mut g = c2.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.secret_access_key = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                })
                .masked(true),
            ))
            .child(ui::field_row(
                "Endpoint",
                ui::styled_input(move || endpoint.clone(), "s3.amazonaws.com", move |v| {
                    let mut g = c3.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.endpoint = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                }),
            ))
            .child(ui::field_row(
                "Region",
                ui::styled_input(move || region.clone(), "us-east-1", move |v| {
                    let mut g = c4.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.region = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                }),
            ))
            .child(ui::field_row(
                "Bucket",
                ui::styled_input(move || bucket.clone(), "my-bucket", move |v| {
                    let mut g = c5.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.bucket = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                }),
            ))
            .child(ui::field_row(
                "Object prefix",
                ui::styled_input(move || prefix.clone(), "ShareX/%y/%mo", move |v| {
                    let mut g = c6.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.object_prefix = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                }),
            ))
            .child(ui::toggle_row(
                "Use custom domain (CNAME)",
                None,
                move || s3.use_custom_cname,
                move |on| {
                    update_uploaders(&c7, true, |g| {
                        g.uploaders.amazon_s3_settings.use_custom_cname = on;
                    });
                },
            ))
            .child(ui::field_row(
                "Custom domain",
                ui::styled_input(move || domain.clone(), "https://cdn.example.com", move |v| {
                    update_uploaders(&c8, false, |g| {
                        g.uploaders.amazon_s3_settings.custom_domain = (!v.is_empty()).then(|| v.to_owned());
                    });
                }),
            ))
            .child(ui::toggle_row(
                "Use path-style URLs",
                None,
                move || s3.use_path_style,
                move |on| {
                    update_uploaders(&c9, true, |g| {
                        g.uploaders.amazon_s3_settings.use_path_style = on;
                    });
                },
            ))
            .child(ui::toggle_row(
                "Set public-read ACL",
                None,
                move || s3.set_public_acl,
                move |on| {
                    update_uploaders(&c10, true, |g| {
                        g.uploaders.amazon_s3_settings.set_public_acl = on;
                    });
                },
            ))
            .child(ui::field_row(
                "Storage class",
                view().flex_row().gap_1().children(
                    [
                        (AmazonS3StorageClass::STANDARD, "Standard"),
                        (AmazonS3StorageClass::STANDARD_IA, "Standard-IA"),
                        (AmazonS3StorageClass::INTELLIGENT_TIERING, "Intelligent"),
                    ]
                    .into_iter()
                    .map(move |(sc, lbl)| {
                        let ctrl = ctrl.clone();
                        ui::pill_btn(
                            lbl,
                            move || s3.storage_class == sc,
                            move || {
                                update_uploaders(&ctrl, true, |g| {
                                    g.uploaders.amazon_s3_settings.storage_class = sc;
                                });
                            },
                        )
                    }),
                ),
            )),
    )
}

fn imgfish_tab(ctrl: AppController) -> impl IntoElement {
    let cfg = ctrl.core.lock().unwrap().uploaders.img_fish_settings.clone();
    let api_key = cfg.api_key.clone();
    let id_len = cfg.file_id_length.to_string();
    let c1 = ctrl.clone();
    let c2 = ctrl.clone();

    view().gap_3().child(
        ui::section_card("img.fish Uploader")
            .child(ui::field_row(
                "API Key (optional)",
                ui::styled_input(move || api_key.clone(), "Optional x-api-key", move |v| {
                    let mut g = c1.core.lock().unwrap();
                    g.uploaders.img_fish_settings.api_key = v.to_owned();
                    g.save_uploaders();
                })
                .masked(true),
            ))
            .child(ui::field_row(
                "File ID length (8-32)",
                ui::styled_input(move || id_len.clone(), "8", move |v| {
                    if let Ok(len) = v.trim().parse::<i32>() {
                        let mut g = c2.core.lock().unwrap();
                        g.uploaders.img_fish_settings.file_id_length = len.clamp(8, 32);
                        g.save_uploaders();
                    }
                }),
            )),
    )
}

pub fn hotkeys_dialog(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let ctrl_close = ctrl.clone();
    desktop::window()
        .id("hotkeys")
        .parent("main")
        .kind(WindowKind::Dialog)
        .title("ShareX-Lite Hotkeys")
        .default_size(size(px(680.0), px(500.0)))
        .open(move || ui_sig.hotkeys_open.get())
        .on_open_change(move |ev| {
            ui_sig.hotkeys_open.set(ev.open);
            if !ev.open {
                clear_capture_signals(ui_sig);
                ctrl_close.core.lock().unwrap().save_all();
                sync_global_shortcuts(&ctrl_close);
            }
        })
        .content(move || hotkeys_content(ctrl.clone()))
}

fn clear_capture_signals(ui_sig: crate::state::UiSignals) {
    ui_sig.hotkey_capture_idx.set(None);
    ui_sig.hotkey_capture_preview.set(None);
    ui_sig.hotkey_manual_error.set(None);
}

fn commit_hotkey_at(ctrl: &AppController, idx: usize, info: HotkeyInfo) {
    if let Some(ui_sig) = ctrl.try_ui() {
        clear_capture_signals(ui_sig);
    }
    update_config(ctrl, true, |g| {
        if let Some(h) = g.hotkeys.hotkeys.get_mut(idx) {
            h.hotkey_info = info;
        }
    });
    sync_global_shortcuts(ctrl);
}

fn apply_manual_hotkey(ctrl: &AppController, idx: usize) {
    let Some(ui_sig) = ctrl.try_ui() else {
        return;
    };
    let raw = ui_sig.hotkey_manual_text.get_untracked();
    if let Some(info) = parse_hotkey_str(&raw) {
        commit_hotkey_at(ctrl, idx, info);
    } else {
        ui_sig
            .hotkey_manual_error
            .set(Some("Enter a shortcut like Ctrl+Shift+F1, Shift+PrintScreen, or F9.".into()));
    }
}

fn cancel_capture(ctrl: &AppController) {
    let Some(ui_sig) = ctrl.try_ui() else {
        return;
    };
    if ui_sig.hotkey_capture_idx.get_untracked().is_some() {
        clear_capture_signals(ui_sig);
        sync_global_shortcuts(ctrl);
    }
}

fn status_badge(status: HotkeyRegStatus, disabled: bool) -> (&'static str, fn() -> nsh_core::element::AdaptiveColor) {
    if disabled {
        return ("Disabled", || theme().muted_foreground);
    }
    match status {
        HotkeyRegStatus::Registered => ("Registered", || nsh_core::element::AdaptiveColor::rgb(0x16A34A, 0x4ADE80)),
        HotkeyRegStatus::Failed => ("Conflict", || theme().destructive),
        HotkeyRegStatus::WaylandManual => ("Compositor", || nsh_core::element::AdaptiveColor::rgb(0xD97706, 0xFBBF24)),
        HotkeyRegStatus::NotConfigured => ("Unbound", || theme().muted_foreground),
    }
}

fn add_hotkey_slot(ctrl: &AppController, job: HotkeyType) {
    cancel_capture(ctrl);
    let new_idx = {
        let mut g = ctrl.core.lock().unwrap();
        g.hotkeys.hotkeys.push(HotkeySettings::new(job, InputKey::NONE));
        let idx = g.hotkeys.hotkeys.len() - 1;
        g.save_all();
        idx
    };
    bump_cfg(ctrl);
    sync_global_shortcuts(ctrl);
    let _ = new_idx;
}

fn hotkeys_content(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let capture_ref = element_ref();
    let is_wayland = hotkeys_wayland::is_wayland_session();
    let hypr_live = {
        #[cfg(target_os = "linux")]
        {
            hotkeys_wayland::current_compositor() == sharex_session::Compositor::Hyprland
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    };

    let ctrl_done = ctrl.clone();
    let ctrl_reset_all = ctrl.clone();
    let ctrl_key = ctrl.clone();
    let ctrl_key_up = ctrl.clone();
    let ctrl_add_reg = ctrl.clone();
    let ctrl_add_scroll = ctrl.clone();
    let ctrl_add_mp4 = ctrl.clone();
    let ctrl_add_gif = ctrl.clone();
    let ctrl_snippet = ctrl.clone();
    let ctrl_list = ctrl;

    view()
        .flex_1()
        .p_4()
        .gap_3()
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("ShareX-Lite Hotkeys")
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().foreground),
                        )
                        .child(
                            text("Click any shortcut button, then press your key combination (Esc clears).")
                                .text_xs()
                                .text_color(move || theme().muted_foreground),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .when(is_wayland, |v| {
                            v.child(ui::pill_btn(
                                "Snippet",
                                move || ui_sig.hotkey_snippet_open.get(),
                                move || {
                                    ui_sig.hotkey_snippet_open.update(|o| *o = !*o);
                                    ui_sig.hotkey_snippet_copied.set(false);
                                },
                            ))
                        })
                        .child(ui::secondary_btn("Reset Defaults", move || {
                            cancel_capture(&ctrl_reset_all);
                            update_config(&ctrl_reset_all, true, |g| {
                                g.hotkeys.hotkeys.retain(|h| !is_lite_hotkey_job(h.task_settings.job));
                                ensure_lite_hotkey_slots(&mut g.hotkeys.hotkeys);
                            });
                            sync_global_shortcuts(&ctrl_reset_all);
                        }))
                        .child(ui::primary_btn("Save", move || {
                            clear_capture_signals(ui_sig);
                            ctrl_done.core.lock().unwrap().save_all();
                            sync_global_shortcuts(&ctrl_done);
                            ui_sig.hotkeys_open.set(false);
                        })),
                ),
        )
        .child(
            // Dedicated focus target for live key capture so typing in the inline manual chord
            // input inside the scroll list never bubbles into `on_key_down`.
            view()
                .focusable(true)
                .element_ref(&capture_ref)
                .capture_keys(move || {
                    if ui_sig.hotkey_capture_idx.get().is_some() {
                        KeyCapture::All
                    } else {
                        KeyCapture::None
                    }
                })
                .on_key_down(move |ev: &KeyEvent| {
                    let Some(idx) = ui_sig.hotkey_capture_idx.get_untracked() else {
                        return;
                    };
                    if ev.key == "Escape" {
                        commit_hotkey_at(&ctrl_key, idx, HotkeyInfo::default());
                        return;
                    }
                    let (info, completed) = hotkey_from_nsh_event(ev);
                    if !completed {
                        ui_sig.hotkey_capture_preview.set(Some(info));
                        return;
                    }
                    commit_hotkey_at(&ctrl_key, idx, info);
                })
                .on_key_up(move |ev: &KeyEvent| {
                    if ui_sig.hotkey_capture_idx.get_untracked().is_none() {
                        return;
                    }
                    let (info, completed) = hotkey_from_nsh_event(ev);
                    if !completed {
                        let empty = info.hotkey.key_code() == 0 && !info.win;
                        ui_sig.hotkey_capture_preview.set((!empty).then_some(info));
                    }
                    let _ = &ctrl_key_up;
                })
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    text("Add hotkey:")
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_1()
                        .child(ui::secondary_icon_btn(sharex_icons::app::PLUS, "Region", move || {
                            add_hotkey_slot(&ctrl_add_reg, HotkeyType::RectangleRegion);
                        }))
                        .child(ui::secondary_icon_btn(sharex_icons::app::PLUS, "Scrolling", move || {
                            add_hotkey_slot(&ctrl_add_scroll, HotkeyType::ScrollingCapture);
                        }))
                        .child(ui::secondary_icon_btn(sharex_icons::app::PLUS, "Video (MP4)", move || {
                            add_hotkey_slot(&ctrl_add_mp4, HotkeyType::ScreenRecorder);
                        }))
                        .child(ui::secondary_icon_btn(sharex_icons::app::PLUS, "Video (GIF)", move || {
                            add_hotkey_slot(&ctrl_add_gif, HotkeyType::ScreenRecorderGIF);
                        })),
                ),
        )
        .child(when(
            move || is_wayland && ui_sig.hotkey_snippet_open.get(),
            move || {
                let _ = ui_sig.config_rev.get();
                let compositor = hotkeys_wayland::current_compositor();
                let snippet = {
                    let g = ctrl_snippet.core.lock().unwrap();
                    hotkeys_wayland::build_wayland_snippet(&g.hotkeys.hotkeys, &compositor)
                };
                let snippet_copy = snippet.clone();
                view()
                    .p_3()
                    .gap_2()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().card)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(if hypr_live {
                                    "Hyprland binds free shortcuts live through the portal; optional static bindings:"
                                } else {
                                    "Wayland compositor bindings (via sharex-trigger):"
                                })
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme().foreground),
                            )
                            .child(ui::secondary_btn(
                                if ui_sig.hotkey_snippet_copied.get() { "Copied" } else { "Copy" },
                                move || {
                                    let _ = set_clipboard_text(snippet_copy.clone());
                                    ui_sig.hotkey_snippet_copied.set(true);
                                },
                            )),
                    )
                    .child(
                        view()
                            .p_2()
                            .rounded(px(6.0))
                            .bg(move || theme().muted)
                            .child(
                                text(snippet)
                                    .text_xs()
                                    .text_color(move || theme().foreground),
                            ),
                    )
            },
        ))
        .child(
            scroll()
                .flex_1()
                .child(dynamic(move || {
                    let _ = ui_sig.config_rev.get();
                    let capturing = ui_sig.hotkey_capture_idx.get();
                    let preview = ui_sig.hotkey_capture_preview.get();
                    let statuses = ui_sig.hotkey_statuses.get();
                    let conflict_reasons = ui_sig.hotkey_conflict_reasons.get();

                    let ctrl_disable = ctrl_list.clone();
                    let ctrl_fs = ctrl_list.clone();
                    let (disable_all, disable_fs, rows) = {
                        let g = ctrl_list.core.lock().unwrap();
                        let list: Vec<(usize, String, HotkeyType, HotkeyInfo)> = g
                            .hotkeys
                            .hotkeys
                            .iter()
                            .enumerate()
                            .filter(|(_, h)| is_lite_hotkey_job(h.task_settings.job))
                            .map(|(idx, h)| {
                                (
                                    idx,
                                    h.task_settings.display_name(),
                                    h.task_settings.job,
                                    h.hotkey_info,
                                )
                            })
                            .collect();
                        (g.config.disable_hotkeys, g.config.disable_hotkeys_on_fullscreen, list)
                    };

                    view()
                        .gap_2()
                        .child(
                            view()
                                .p_3()
                                .gap_2()
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(move || theme().border)
                                .bg(move || theme().card)
                                .child(ui::toggle_row(
                                    "Disable all global hotkeys",
                                    None,
                                    move || disable_all,
                                    move |on| {
                                        cancel_capture(&ctrl_disable);
                                        update_config(&ctrl_disable, true, |g| {
                                            g.config.disable_hotkeys = on;
                                        });
                                        sync_global_shortcuts(&ctrl_disable);
                                    },
                                ))
                                .child(ui::toggle_row(
                                    "Suppress hotkeys when fullscreen app is active",
                                    None,
                                    move || disable_fs,
                                    move |on| {
                                        update_config(&ctrl_fs, true, |g| {
                                            g.config.disable_hotkeys_on_fullscreen = on;
                                        });
                                    },
                                )),
                        )
                        .when(rows.is_empty(), |v| {
                            v.child(
                                view()
                                    .p_4()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(move || theme().border)
                                    .bg(move || theme().card)
                                    .items_center()
                                    .child(
                                        text("No Lite hotkeys configured. Use the Add buttons above or Reset Defaults.")
                                            .text_xs()
                                            .text_color(move || theme().muted_foreground),
                                    ),
                            )
                        })
                        .children(rows.into_iter().map({
                            let ctrl_item = ctrl_list.clone();
                            move |(idx, label, job, info)| {
                                let ctrl_cap = ctrl_item.clone();
                                let ctrl_row = ctrl_item.clone();
                                let ctrl_clear = ctrl_item.clone();
                                let ctrl_remove = ctrl_item.clone();
                                let ctrl_gif = ctrl_item.clone();
                                let ctrl_apply = ctrl_item.clone();
                                let ctrl_submit = ctrl_item.clone();
                                let ctrl_cancel = ctrl_item.clone();
                                let is_capturing = capturing == Some(idx);

                                let button_label = if is_capturing {
                                    preview
                                        .map(format_hotkey)
                                        .unwrap_or_else(|| "Press a hotkey...".into())
                                } else {
                                    format_hotkey(info)
                                };

                                let reg_status = statuses.get(&idx).copied().unwrap_or_else(|| {
                                    if info.is_valid() {
                                        if is_wayland && !hypr_live {
                                            HotkeyRegStatus::WaylandManual
                                        } else {
                                            HotkeyRegStatus::Registered
                                        }
                                    } else {
                                        HotkeyRegStatus::NotConfigured
                                    }
                                });
                                let (badge_base, badge_color) = status_badge(reg_status, disable_all);
                                let badge_label = if !disable_all && reg_status == HotkeyRegStatus::Failed
                                    && let Some(reason) = conflict_reasons.get(&idx)
                                {
                                    format!("{badge_base} · {reason}")
                                } else {
                                    badge_base.to_string()
                                };

                                view()
                                    .p_3()
                                    .gap_2()
                                    .rounded(px(8.0))
                                    .border_1()
                                    .border_color(move || {
                                        if is_capturing { theme().primary } else { theme().border }
                                    })
                                    .bg(move || theme().card)
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .gap(px(2.0))
                                                    .child(
                                                        text(label)
                                                            .text_sm()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(move || theme().foreground),
                                                    )
                                                    .child(
                                                        text(badge_label)
                                                            .text_xs()
                                                            .text_color(badge_color),
                                                    ),
                                            )
                                            .when(
                                                matches!(job, HotkeyType::ScreenRecorder | HotkeyType::ScreenRecorderGIF),
                                                move |v| {
                                                    let is_gif = job == HotkeyType::ScreenRecorderGIF;
                                                    let c = ctrl_gif.clone();
                                                    v.child(ui::pill_btn(
                                                        if is_gif { "GIF" } else { "MP4" },
                                                        move || is_gif,
                                                        move || {
                                                            cancel_capture(&c);
                                                            update_config(&c, true, |g| {
                                                                if let Some(h) = g.hotkeys.hotkeys.get_mut(idx) {
                                                                    h.task_settings.job = if is_gif {
                                                                        HotkeyType::ScreenRecorder
                                                                    } else {
                                                                        HotkeyType::ScreenRecorderGIF
                                                                    };
                                                                }
                                                            });
                                                            sync_global_shortcuts(&c);
                                                        },
                                                    ))
                                                },
                                            )
                                            .child(
                                                nsh_base::button()
                                                    .selected(move || is_capturing)
                                                    .on_press(move || {
                                                        if ui_sig.hotkey_capture_idx.get_untracked() == Some(idx) {
                                                            clear_capture_signals(ui_sig);
                                                            sync_global_shortcuts(&ctrl_cap);
                                                        } else {
                                                            unregister_all_active_hotkeys();
                                                            ui_sig.hotkey_capture_preview.set(None);
                                                            ui_sig.hotkey_manual_error.set(None);
                                                            ui_sig.hotkey_manual_text.set(if info.is_valid() {
                                                                format_hotkey(info)
                                                            } else {
                                                                String::new()
                                                            });
                                                            ui_sig.hotkey_capture_idx.set(Some(idx));
                                                            capture_ref.focus();
                                                        }
                                                    })
                                                    .h(px(28.0))
                                                    .w(px(164.0))
                                                    .px_3()
                                                    .rounded(px(6.0))
                                                    .border_1()
                                                    .border_color(move || {
                                                        if is_capturing { theme().primary } else { theme().input }
                                                    })
                                                    .bg(move || {
                                                        if is_capturing { theme().accent } else { theme().background }
                                                    })
                                                    .hover(|s| s.opacity(0.92))
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(
                                                        text(button_label)
                                                            .text_xs()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(move || {
                                                                if is_capturing {
                                                                    theme().primary
                                                                } else if info.is_valid() {
                                                                    theme().foreground
                                                                } else {
                                                                    theme().muted_foreground
                                                                }
                                                            })
                                                            .truncate(),
                                                    ),
                                            )
                                            .child(ui::pill_btn("Reset", || false, move || {
                                                let default_key = default_input_key_for_job(job);
                                                commit_hotkey_at(&ctrl_row, idx, HotkeyInfo::new(default_key));
                                            }))
                                            .child(ui::pill_btn("Clear", || false, move || {
                                                commit_hotkey_at(&ctrl_clear, idx, HotkeyInfo::new(InputKey::NONE));
                                            }))
                                            .child(ui::pill_btn("Remove", || false, move || {
                                                clear_capture_signals(ui_sig);
                                                update_config(&ctrl_remove, true, |g| {
                                                    if idx < g.hotkeys.hotkeys.len() {
                                                        g.hotkeys.hotkeys.remove(idx);
                                                    }
                                                });
                                                sync_global_shortcuts(&ctrl_remove);
                                            })),
                                    )
                                    .when(is_capturing, move |v| {
                                        v.child(
                                            view()
                                                .pt_2()
                                                .gap_1()
                                                .border_t_1()
                                                .border_color(move || theme().border)
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            text("Or type chord (if desktop intercepts it):")
                                                                .text_xs()
                                                                .text_color(move || theme().muted_foreground),
                                                        )
                                                        .child(
                                                            ui::styled_input(
                                                                move || ui_sig.hotkey_manual_text.get(),
                                                                "Ctrl+Shift+F1",
                                                                move |val| {
                                                                    ui_sig.hotkey_manual_text.set(val.to_owned());
                                                                    ui_sig.hotkey_manual_error.set(None);
                                                                },
                                                            )
                                                            .on_submit(move |val: &str| {
                                                                ui_sig.hotkey_manual_text.set(val.to_owned());
                                                                apply_manual_hotkey(&ctrl_submit, idx);
                                                            })
                                                            .flex_1(),
                                                        )
                                                        .child(ui::primary_btn("Apply", move || {
                                                            apply_manual_hotkey(&ctrl_apply, idx);
                                                        }))
                                                        .child(ui::secondary_btn("Cancel", move || {
                                                            cancel_capture(&ctrl_cancel);
                                                        })),
                                                )
                                                .child(dynamic(move || {
                                                    if let Some(err) = ui_sig.hotkey_manual_error.get() {
                                                        text(err)
                                                            .text_xs()
                                                            .text_color(move || theme().destructive)
                                                            .into_element()
                                                    } else {
                                                        view().into_element()
                                                    }
                                                })),
                                        )
                                    })
                            }
                        }))
                })),
        )
}

pub fn about_dialog(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    desktop::window()
        .id("about")
        .parent("main")
        .kind(WindowKind::Dialog)
        .title("About ShareX-Lite")
        .default_size(size(px(420.0), px(250.0)))
        .open(move || ui_sig.about_open.get())
        .on_open_change(move |ev| ui_sig.about_open.set(ev.open))
        .content(move || {
            let personal = ctrl.core.lock().unwrap().paths.personal_folder.display().to_string();
            view()
                .flex_1()
                .p_5()
                .gap_3()
                .bg(move || theme().background)
                .child(
                    text("ShareX-Lite")
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme().foreground),
                )
                .child(
                    text(format!("Native Shell UI (SXLIP002 + SXLIP003) | Core {SHAREX_VERSION}"))
                        .text_sm()
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text("Scope: Region capture, scrolling capture, GIF/MP4 recording, save/clipboard, Amazon S3, img.fish.")
                        .text_xs()
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(format!("Data folder: {personal}"))
                        .text_xs()
                        .text_color(move || theme().muted_foreground),
                )
                .child(view().flex_row().justify_end().child(ui::primary_btn("Close", move || {
                    ui_sig.about_open.set(false);
                })))
        })
}

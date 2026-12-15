//! Settings, Hotkeys, and About NSH dialogs for ShareX-Lite.

use crate::hotkeys::{ensure_lite_hotkey_slots, format_hotkey, is_lite_hotkey_job, sync_global_shortcuts};
use crate::state::AppController;
use crate::ui;
use nsh_base::theme;
use nsh_core::{
    desktop::WindowKind,
    element::desktop,
    file_dialog::OpenDialog,
    prelude::*,
};
use sharex_core::enums::{HotkeyType, ImageFormat};
use sharex_core::input_key::{HotkeyInfo, InputKey};
use sharex_core::settings::SHAREX_VERSION;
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
                    view()
                        .flex_row()
                        .gap_1()
                        .child(ui::pill_btn("General & Paths", move || ui_sig.settings_tab.get() == 0, move || ui_sig.settings_tab.set(0)))
                        .child(ui::pill_btn("Image & Save", move || ui_sig.settings_tab.get() == 1, move || ui_sig.settings_tab.set(1)))
                        .child(ui::pill_btn("Amazon S3", move || ui_sig.settings_tab.get() == 2, move || ui_sig.settings_tab.set(2)))
                        .child(ui::pill_btn("img.fish", move || ui_sig.settings_tab.get() == 3, move || ui_sig.settings_tab.set(3))),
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

fn general_tab(ctrl: AppController) -> impl IntoElement {
    let ctrl_pick = ctrl.clone();
    let ctrl_save_flag = ctrl.clone();
    let ctrl_clip_flag = ctrl.clone();
    let ctrl_upload_flag = ctrl.clone();
    let ctrl_dest = ctrl.clone();
    let ctrl_del = ctrl.clone();
    let ctrl_custom = ctrl.clone();
    let ctrl_path = ctrl.clone();
    let ctrl_sub = ctrl.clone();

    let (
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

    view()
        .gap_3()
        .child(
            ui::section_card("After Capture")
                .child(ui::toggle_row(
                    "Save captures to folder",
                    Some("Persist saved screenshots and recordings to History.db"),
                    move || save_to_file,
                    move |on| {
                        let mut g = ctrl_save_flag.core.lock().unwrap();
                        g.config.default_task_settings.after_capture_job.set(sharex_core::enums::AfterCaptureTasks::SaveImageToFile, on);
                        g.save_all();
                        bump_cfg(&ctrl_save_flag);
                    },
                ))
                .child(ui::toggle_row(
                    "Copy image to clipboard",
                    Some("Unsaved clipboard-only captures stay for this session only"),
                    move || copy_clip,
                    move |on| {
                        let mut g = ctrl_clip_flag.core.lock().unwrap();
                        g.config.default_task_settings.after_capture_job.set(sharex_core::enums::AfterCaptureTasks::CopyImageToClipboard, on);
                        g.save_all();
                        bump_cfg(&ctrl_clip_flag);
                    },
                ))
                .child(ui::toggle_row(
                    "Upload automatically after capture",
                    Some("Uploads using the selected destination below"),
                    move || upload_after,
                    move |on| {
                        let mut g = ctrl_upload_flag.core.lock().unwrap();
                        g.config.default_task_settings.after_capture_job.set(sharex_core::enums::AfterCaptureTasks::UploadImageToHost, on);
                        g.save_all();
                        bump_cfg(&ctrl_upload_flag);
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
                                        let mut g = ctrl.core.lock().unwrap();
                                        g.config.default_task_settings.image_file_destination = "ImgFish".into();
                                        g.config.default_task_settings.file_destination = "ImgFish".into();
                                        g.save_all();
                                        bump_cfg(&ctrl);
                                    }
                                },
                            ))
                            .child(ui::pill_btn(
                                "Amazon S3",
                                move || is_s3,
                                move || {
                                    let mut g = ctrl_dest.core.lock().unwrap();
                                    g.config.default_task_settings.image_file_destination = "AmazonS3".into();
                                    g.config.default_task_settings.file_destination = "AmazonS3".into();
                                    g.save_all();
                                    bump_cfg(&ctrl_dest);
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
                        let mut g = ctrl_custom.core.lock().unwrap();
                        g.config.use_custom_screenshots_path = on;
                        g.save_all();
                        bump_cfg(&ctrl_custom);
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
                                    let mut g = ctrl_path.core.lock().unwrap();
                                    g.config.custom_screenshots_path = val.to_owned();
                                    g.save_all();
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
                                    let mut g = ctrl.core.lock().unwrap();
                                    g.config.use_custom_screenshots_path = true;
                                    g.config.custom_screenshots_path = folder.to_string_lossy().into_owned();
                                    g.save_all();
                                    bump_cfg(&ctrl);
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
                            let mut g = ctrl_sub.core.lock().unwrap();
                            g.config.save_image_sub_folder_pattern = val.to_owned();
                            g.save_all();
                        },
                    ),
                ))
                .child(ui::toggle_row(
                    "Confirm before deleting files",
                    Some("Show confirmation dialog when using Delete file"),
                    move || confirm_delete,
                    move |on| {
                        let mut g = ctrl_del.core.lock().unwrap();
                        g.config.show_file_delete_confirmation = on;
                        g.save_all();
                        bump_cfg(&ctrl_del);
                    },
                )),
        )
}

fn image_tab(ctrl: AppController) -> impl IntoElement {
    let img = ctrl.core.lock().unwrap().config.default_task_settings.image();
    let current_fmt = img.image_format;
    let jpeg_quality = img.image_jpeg_quality.to_string();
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
                            let mut g = ctrl.core.lock().unwrap();
                            g.config
                                .default_task_settings
                                .image_settings
                                .get_or_insert_with(Default::default)
                                .image_format = fmt;
                            g.save_all();
                            bump_cfg(&ctrl);
                        },
                    )
                })),
            ))
            .child(ui::field_row(
                "JPEG quality (0-100)",
                ui::styled_input(
                    move || jpeg_quality.clone(),
                    "90",
                    move |val| {
                        if let Ok(q) = val.trim().parse::<i32>() {
                            let mut g = ctrl_q.core.lock().unwrap();
                            g.config
                                .default_task_settings
                                .image_settings
                                .get_or_insert_with(Default::default)
                                .image_jpeg_quality = q.clamp(0, 100);
                            g.save_all();
                        }
                    },
                ),
            ))
            .child(ui::toggle_row(
                "Auto-switch large images to JPEG",
                None,
                move || auto_jpeg,
                move |on| {
                    let mut g = ctrl_auto.core.lock().unwrap();
                    g.config
                        .default_task_settings
                        .image_settings
                        .get_or_insert_with(Default::default)
                        .image_auto_use_jpeg = on;
                    g.save_all();
                    bump_cfg(&ctrl_auto);
                },
            ))
            .child(ui::field_row(
                "Auto-JPEG threshold (KB)",
                ui::styled_input(
                    move || auto_limit.clone(),
                    "2048",
                    move |val| {
                        if let Ok(kb) = val.trim().parse::<i32>() {
                            let mut g = ctrl_limit.core.lock().unwrap();
                            g.config
                                .default_task_settings
                                .image_settings
                                .get_or_insert_with(Default::default)
                                .image_auto_use_jpeg_size = kb.max(0);
                            g.save_all();
                        }
                    },
                ),
            ))
            .child(ui::toggle_row(
                "Lossless WebP",
                None,
                move || webp_lossless,
                move |on| {
                    let mut g = ctrl_webp.core.lock().unwrap();
                    g.config
                        .default_task_settings
                        .image_settings
                        .get_or_insert_with(Default::default)
                        .image_web_p_lossless = on;
                    g.save_all();
                    bump_cfg(&ctrl_webp);
                },
            )),
        )
        .child(ui::section_card("Capture").child(ui::toggle_row(
            "Include mouse cursor in captures",
            None,
            move || show_cursor,
            move |on| {
                let mut g = ctrl_cursor.core.lock().unwrap();
                g.config
                    .default_task_settings
                    .capture_settings
                    .get_or_insert_with(Default::default)
                    .show_cursor = on;
                g.save_all();
                bump_cfg(&ctrl_cursor);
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
                    let mut g = c7.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.use_custom_cname = on;
                    g.save_uploaders();
                    bump_cfg(&c7);
                },
            ))
            .child(ui::field_row(
                "Custom domain",
                ui::styled_input(move || domain.clone(), "https://cdn.example.com", move |v| {
                    let mut g = c8.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.custom_domain = (!v.is_empty()).then(|| v.to_owned());
                    g.save_uploaders();
                }),
            ))
            .child(ui::toggle_row(
                "Use path-style URLs",
                None,
                move || s3.use_path_style,
                move |on| {
                    let mut g = c9.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.use_path_style = on;
                    g.save_uploaders();
                    bump_cfg(&c9);
                },
            ))
            .child(ui::toggle_row(
                "Set public-read ACL",
                None,
                move || s3.set_public_acl,
                move |on| {
                    let mut g = c10.core.lock().unwrap();
                    g.uploaders.amazon_s3_settings.set_public_acl = on;
                    g.save_uploaders();
                    bump_cfg(&c10);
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
                                let mut g = ctrl.core.lock().unwrap();
                                g.uploaders.amazon_s3_settings.storage_class = sc;
                                g.save_uploaders();
                                bump_cfg(&ctrl);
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
        .default_size(size(px(560.0), px(400.0)))
        .open(move || ui_sig.hotkeys_open.get())
        .on_open_change(move |ev| {
            ui_sig.hotkeys_open.set(ev.open);
            if !ev.open {
                ctrl_close.core.lock().unwrap().save_all();
                sync_global_shortcuts(&ctrl_close);
            }
        })
        .content(move || hotkeys_content(ctrl.clone()))
}

fn hotkeys_content(ctrl: AppController) -> impl IntoElement {
    {
        let mut g = ctrl.core.lock().unwrap();
        ensure_lite_hotkey_slots(&mut g.hotkeys.hotkeys);
    }
    let ui_sig = ctrl.ui();
    let ctrl_done = ctrl.clone();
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
                .child(
                    text("Bare-minimum ShareX-Lite Hotkeys")
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                )
                .child(ui::primary_btn("Save", move || {
                    ctrl_done.core.lock().unwrap().save_all();
                    sync_global_shortcuts(&ctrl_done);
                    ui_sig.hotkeys_open.set(false);
                })),
        )
        .child(
            text("Wayland note: bind compositor shortcuts to `sharex-trigger -RectangleRegion`, `-ScrollingCapture`, or `-ScreenRecorder`.")
                .text_xs()
                .text_color(move || theme().muted_foreground),
        )
        .child(dynamic(move || {
            let _ = ui_sig.config_rev.get();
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
                .child(ui::toggle_row(
                    "Disable all global hotkeys",
                    None,
                    move || disable_all,
                    move |on| {
                        let mut g = ctrl_disable.core.lock().unwrap();
                        g.config.disable_hotkeys = on;
                        g.save_all();
                        drop(g);
                        sync_global_shortcuts(&ctrl_disable);
                        bump_cfg(&ctrl_disable);
                    },
                ))
                .child(ui::toggle_row(
                    "Suppress hotkeys when fullscreen app is active",
                    None,
                    move || disable_fs,
                    move |on| {
                        let mut g = ctrl_fs.core.lock().unwrap();
                        g.config.disable_hotkeys_on_fullscreen = on;
                        g.save_all();
                        bump_cfg(&ctrl_fs);
                    },
                ))
                .children(rows.into_iter().map({
                    let ctrl_item = ctrl_list.clone();
                    move |(idx, label, job, info)| {
                        let ctrl_row = ctrl_item.clone();
                        let ctrl_clear = ctrl_item.clone();
                        let ctrl_gif = ctrl_item.clone();
                    let stroke_label = format_hotkey(info);
                    view()
                        .p_3()
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(move || theme().border)
                        .bg(move || theme().card)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            view()
                                .flex_1()
                                .child(text(label).text_sm().font_weight(FontWeight::MEDIUM).text_color(move || theme().foreground)),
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
                                        let mut g = c.core.lock().unwrap();
                                        if let Some(h) = g.hotkeys.hotkeys.get_mut(idx) {
                                            h.task_settings.job = if is_gif {
                                                HotkeyType::ScreenRecorder
                                            } else {
                                                HotkeyType::ScreenRecorderGIF
                                            };
                                        }
                                        g.save_all();
                                        bump_cfg(&c);
                                    },
                                ))
                            },
                        )
                        .child(
                            text(stroke_label)
                                .text_xs()
                                .text_color(move || theme().muted_foreground)
                                .w(px(130.0)),
                        )
                        .child(ui::pill_btn("Reset", || false, move || {
                            let default_key = match job {
                                HotkeyType::RectangleRegion => InputKey::new(InputKey::PRINT_SCREEN, true, false, false),
                                HotkeyType::ScreenRecorder | HotkeyType::ScreenRecorderGIF => InputKey::new(InputKey::PRINT_SCREEN, false, true, false),
                                _ => InputKey::NONE,
                            };
                            let mut g = ctrl_row.core.lock().unwrap();
                            if let Some(h) = g.hotkeys.hotkeys.get_mut(idx) {
                                h.hotkey_info = HotkeyInfo::new(default_key);
                            }
                            g.save_all();
                            drop(g);
                            sync_global_shortcuts(&ctrl_row);
                            bump_cfg(&ctrl_row);
                        }))
                        .child(ui::pill_btn("Clear", || false, move || {
                            let mut g = ctrl_clear.core.lock().unwrap();
                            if let Some(h) = g.hotkeys.hotkeys.get_mut(idx) {
                                h.hotkey_info = HotkeyInfo::new(InputKey::NONE);
                            }
                            g.save_all();
                            drop(g);
                            sync_global_shortcuts(&ctrl_clear);
                            bump_cfg(&ctrl_clear);
                        }))
                }
                }))
        }))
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

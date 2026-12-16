//! Capture, save, clipboard, S3/img.fish upload, and unified history item actions.

use crate::state::{AppController, ToastItem};
use crate::toast::show_toast;
use image::RgbaImage;
use nsh_base::alert_dialog;
use nsh_core::{
    file_dialog::{FileFilter, OpenDialog},
    prelude::*,
};
use sharex_core::enums::{AfterCaptureTasks, AfterUploadTasks, HotkeyType, ImageFormat};
use sharex_core::files::file_name;
use sharex_core::settings::TaskSettings;
use sharex_core::task_helpers::{self, TaskMetadata};
use sharex_history::{HistoryItem, TimelineEntry, TimelineId, now};
use sharex_imaging::image_converter::{
    BmpBitDepth, ConvertOptions, GifQuality, ImageConverterOutputFormat as Out, JpegSubsampling,
    PngBitDepth, PngFilter, encode_to_vec,
};
use sharex_uploaders::{DataKind, Interaction, Job, NoInteraction, upload_file_to_kind};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

static TOAST_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_toast_id() -> u64 {
    TOAST_SEQ.fetch_add(1, Ordering::Relaxed)
}

pub fn run_job(job: HotkeyType, ctrl: &AppController) {
    log::info!("executing Lite job: {}", job.name());
    match job {
        HotkeyType::OpenMainWindow => ctrl.open_main_window(),
        HotkeyType::ExitShareX => nsh_core::element::desktop::quit(),
        HotkeyType::OpenScreenshotsFolder => {
            let folder = ctrl.core.lock().unwrap().screenshots_parent_folder();
            let _ = std::fs::create_dir_all(&folder);
            let _ = open_path(&folder);
        }
        HotkeyType::FileUpload => upload_file_picker(ctrl),
        HotkeyType::PrintScreen => capture_fullscreen(ctrl, None),
        HotkeyType::ActiveWindow => capture_active_window(ctrl, None),
        HotkeyType::RectangleRegion => {
            crate::region::start_region_capture(ctrl, crate::region::RegionPurpose::CaptureScreenshot);
        }
        HotkeyType::ScrollingCapture => {
            crate::region::start_region_capture(ctrl, crate::region::RegionPurpose::ScrollingCapture);
        }
        HotkeyType::ScreenRecorder => {
            if crate::recording::is_recording() {
                crate::recording::stop_recording();
            } else {
                crate::region::start_region_capture(ctrl, crate::region::RegionPurpose::ScreenRecord { is_gif: false });
            }
        }
        HotkeyType::ScreenRecorderGIF => {
            if crate::recording::is_recording() {
                crate::recording::stop_recording();
            } else {
                crate::region::start_region_capture(ctrl, crate::region::RegionPurpose::ScreenRecord { is_gif: true });
            }
        }
        HotkeyType::DisableHotkeys => {
            let disabled = {
                let mut guard = ctrl.core.lock().unwrap();
                guard.config.disable_hotkeys = !guard.config.disable_hotkeys;
                guard.save_all();
                guard.config.disable_hotkeys
            };
            ctrl.set_status(Some(if disabled {
                "Hotkeys disabled.".into()
            } else {
                "Hotkeys enabled.".into()
            }));
        }
        other => {
            log::debug!("ignored non-Lite hotkey job: {}", other.name());
        }
    }
}

pub fn upload_file_picker(ctrl: &AppController) {
    let ctrl = ctrl.clone();
    let start_dir = ctrl.core.lock().unwrap().screenshots_parent_folder();
    let mut dlg = OpenDialog::files()
        .multiple(true)
        .filter(FileFilter::new("Images & Videos", ["png", "jpg", "jpeg", "gif", "webp", "bmp", "mp4", "webm"]));
    if start_dir.is_dir() {
        dlg = dlg.directory(start_dir);
    }
    let answer = pick_paths(dlg);
    spawn(async move {
        if let Ok(Some(paths)) = answer.await {
            for path in paths {
                upload_local_file(path, None, &ctrl);
            }
        }
    });
}

fn capture_fullscreen(ctrl: &AppController, note: Option<String>) {
    let ctrl = ctrl.clone();
    if let Some(msg) = note {
        ctrl.set_status(Some(msg));
    }
    std::thread::Builder::new()
        .name("sharex-capture".into())
        .spawn(move || {
            let task = ctrl.core.lock().unwrap().resolve_task(None, HotkeyType::PrintScreen);
            let include_cursor = task.capture().show_cursor;
            match sharex_capture::capture_all_with_cursor(include_cursor) {
                Ok(shot) => {
                    let meta = TaskMetadata {
                        image_size: Some(shot.image.dimensions()),
                        window_title: None,
                        process_name: None,
                    };
                    complete_captured_image(shot.image, meta, task, &ctrl);
                }
                Err(e) => {
                    log::error!("fullscreen capture failed: {e:#}");
                    ctrl.set_status(Some(format!("Capture failed: {e}")));
                }
            }
        })
        .ok();
}

pub fn transparent_options(task: &TaskSettings, cursor: bool) -> sharex_capture::TransparentOptions {
    let c = task.capture();
    sharex_capture::TransparentOptions {
        shadow: c.capture_shadow,
        shadow_offset: c.capture_shadow_offset,
        cursor,
        auto_hide_taskbar: c.capture_auto_hide_taskbar,
        hdr: c.hdr_screenshot_color_correction,
    }
}

fn capture_active_window(ctrl: &AppController, note: Option<String>) {
    let ctrl = ctrl.clone();
    if let Some(msg) = note {
        ctrl.set_status(Some(msg));
    }
    std::thread::Builder::new()
        .name("sharex-capture-window".into())
        .spawn(move || {
            let task = ctrl.core.lock().unwrap().resolve_task(None, HotkeyType::ActiveWindow);
            if let Some((info, rect)) = sharex_capture::active_window() {
                let c = task.capture();
                let transparent = if c.capture_transparent && !c.capture_client_area {
                    let opts = transparent_options(&task, c.show_cursor);
                    sharex_capture::capture_window_transparent(info.handle, &opts).unwrap_or_else(|e| {
                        log::warn!("transparent window capture failed: {e:#}");
                        None
                    })
                } else {
                    None
                };
                let captured = match transparent {
                    Some(img) => Ok(img),
                    None => sharex_capture::capture_rect_with_cursor(rect, c.show_cursor),
                };
                match captured {
                    Ok(image) => {
                        let meta = TaskMetadata {
                            image_size: Some(image.dimensions()),
                            window_title: Some(info.title),
                            process_name: Some(sharex_capture::process_name(info.pid)),
                        };
                        complete_captured_image(image, meta, task, &ctrl);
                    }
                    Err(e) => {
                        ctrl.set_status(Some(format!("Active window capture failed: {e}")));
                    }
                }
            } else {
                ctrl.set_status(Some("No active window found to capture.".into()));
            }
        })
        .ok();
}

pub fn complete_captured_image(
    image: RgbaImage,
    meta: TaskMetadata,
    task: TaskSettings,
    ctrl: &AppController,
) {
    let image = Arc::new(image);
    let img_settings = task.image();
    let encoded = match encode_task_image(&image, &img_settings) {
        Ok(enc) => enc,
        Err(e) => {
            log::error!("image encoding failed: {e:#}");
            ctrl.set_status(Some(format!("Image encoding failed: {e}")));
            return;
        }
    };
    let ext = image_ext(encoded.format);

    let (file_name_str, folder, sandbox, should_save, should_copy, should_upload, dest, after_upload, toast_dur, show_toast_flag) = {
        let mut guard = ctrl.core.lock().unwrap();
        let name = task_helpers::get_file_name(&mut guard.config, &task, Some(ext), &meta);
        let folder = task_helpers::get_screenshots_folder(&guard.paths, &guard.config, &task, &meta);
        let sandbox = guard.paths.sandbox;
        let should_save = task.after_capture_job.contains(AfterCaptureTasks::SaveImageToFile);
        let should_copy = task.after_capture_job.contains(AfterCaptureTasks::CopyImageToClipboard);
        let should_upload = task.after_capture_job.contains(AfterCaptureTasks::UploadImageToHost)
            && !guard.config.disable_upload;
        let dest = if task.image_file_destination.is_empty() {
            "ImgFish".to_string()
        } else {
            task.image_file_destination.clone()
        };
        let general = task.general();
        (
            name,
            folder,
            sandbox,
            should_save,
            should_copy,
            should_upload,
            dest,
            task.after_upload_job,
            general.toast_window_duration,
            general.show_toast_notification_after_task_completed,
        )
    };

    let live_id = {
        let mut guard = ctrl.core.lock().unwrap();
        guard.timeline.start_live_task(&file_name_str, "Image", "Processing")
    };
    ctrl.thumbs.store_session_image(TimelineId::Live(live_id), image.clone());
    ctrl.publish_timeline();

    if should_copy {
        if let Err(e) = sharex_core::clipboard::copy_image_named(&image, Some(&file_name_str)) {
            log::warn!("copy image to clipboard failed: {e:#}");
        }
    }

    let mut saved_path: Option<PathBuf> = None;
    if should_save && !sandbox {
        if let Err(e) = std::fs::create_dir_all(&folder) {
            log::error!("failed to create screenshots folder {}: {e}", folder.display());
        } else {
            let target = task_helpers::unique_file_path(&folder.join(&file_name_str));
            match std::fs::write(&target, &encoded.bytes) {
                Ok(()) => saved_path = Some(target),
                Err(e) => log::error!("failed to save screenshot {}: {e}", target.display()),
            }
        }
    }

    let mut uploaded_url = String::new();
    let mut deletion_url = String::new();
    let mut host = String::new();

    if should_upload {
        {
            let mut guard = ctrl.core.lock().unwrap();
            guard.timeline.update_live_task(live_id, format!("Uploading to {dest}"), Some(0.15));
        }
        ctrl.publish_timeline();

        let uploaders_cfg = ctrl.core.lock().unwrap().uploaders.clone();
        let interaction: Arc<dyn Interaction> = Arc::new(NoInteraction);
        let job = Job::default();
        let data: Arc<[u8]> = Arc::from(encoded.bytes);
        let res = upload_file_to_kind(&job, &uploaders_cfg, &dest, DataKind::Image, data, &file_name_str, &interaction);
        if res.is_success && !res.url.is_empty() {
            uploaded_url = res.url.clone();
            deletion_url = res.deletion_url.clone();
            host = sharex_core::destinations::FILE_DESTINATIONS.describe(&dest).to_string();
            if after_upload.contains(AfterUploadTasks::CopyURLToClipboard) {
                let _ = sharex_core::clipboard::copy_text(&uploaded_url);
            }
            if after_upload.contains(AfterUploadTasks::OpenURL) {
                let _ = open_url(&uploaded_url);
            }
        } else if let Some(err) = res.errors.first() {
            let mut guard = ctrl.core.lock().unwrap();
            guard.timeline.fail_live_task(live_id, err.clone());
            drop(guard);
            ctrl.publish_timeline();
            ctrl.set_status(Some(format!("Upload failed: {err}")));
            return;
        }
    }

    // SXLIP002: Persist to History.db ONLY if saved to disk or uploaded; clipboard-only stays in memory for this session.
    let final_timeline_id = if saved_path.is_some() || !uploaded_url.is_empty() {
        let mut item = HistoryItem {
            file_name: saved_path.as_ref().map(|p| file_name(p)).unwrap_or_else(|| file_name_str.clone()),
            file_path: saved_path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            date_time: Some(now()),
            kind: "Image".into(),
            host: host.clone(),
            url: uploaded_url.clone(),
            deletion_url,
            ..Default::default()
        };
        if let Some(title) = meta.window_title.filter(|t| !t.is_empty()) {
            item.tags.insert("WindowTitle".into(), Some(title));
        }
        if let Some(proc_name) = meta.process_name.filter(|p| !p.is_empty()) {
            item.tags.insert("ProcessName".into(), Some(proc_name));
        }
        let persisted = {
            let mut guard = ctrl.core.lock().unwrap();
            match guard.open_history().and_then(|mut h| {
                h.append(std::slice::from_mut(&mut item))?;
                guard.timeline.promote_live_task(live_id, item.clone());
                Ok(TimelineId::Persisted(item.id))
            }) {
                Ok(id) => Some(id),
                Err(e) => {
                    log::error!("failed to persist history item: {e:#}");
                    None
                }
            }
        };
        if let Some(new_id) = persisted {
            ctrl.thumbs.promote_session_image(TimelineId::Live(live_id), new_id);
        }
        persisted
    } else {
        let session_id = {
            let mut guard = ctrl.core.lock().unwrap();
            guard.timeline.complete_as_clipboard_only(live_id, Some(file_name_str.clone()), meta.window_title)
        };
        if let Some(sid) = session_id {
            let new_id = TimelineId::Session(sid);
            ctrl.thumbs.promote_session_image(TimelineId::Live(live_id), new_id);
            Some(new_id)
        } else {
            None
        }
    };

    ctrl.publish_timeline();

    if show_toast_flag {
        let subtitle = if !uploaded_url.is_empty() {
            uploaded_url.clone()
        } else if let Some(ref p) = saved_path {
            p.to_string_lossy().into_owned()
        } else {
            "Copied to clipboard (session only)".into()
        };
        show_toast(
            ctrl,
            ToastItem {
                id: next_toast_id(),
                title: file_name_str,
                subtitle,
                file_path: saved_path,
                url: (!uploaded_url.is_empty()).then_some(uploaded_url),
                timeline_id: final_timeline_id,
            },
            toast_dur,
        );
    }
}

/// Records a saved file (e.g. a completed screen recording) into `History.db` and optionally uploads it.
pub fn record_completed_file(
    path: PathBuf,
    kind: &str,
    should_upload: bool,
    destination_override: Option<String>,
    task: &TaskSettings,
    ctrl: &AppController,
) {
    let fname = file_name(&path);
    let mut uploaded_url = String::new();
    let mut deletion_url = String::new();
    let mut host = String::new();

    if should_upload {
        let dest = destination_override.unwrap_or_else(|| {
            if task.file_destination.is_empty() { "ImgFish".into() } else { task.file_destination.clone() }
        });
        if let Ok(bytes) = std::fs::read(&path) {
            let uploaders_cfg = ctrl.core.lock().unwrap().uploaders.clone();
            let interaction: Arc<dyn Interaction> = Arc::new(NoInteraction);
            let job = Job::default();
            let res = upload_file_to_kind(&job, &uploaders_cfg, &dest, DataKind::File, Arc::from(bytes), &fname, &interaction);
            if res.is_success && !res.url.is_empty() {
                uploaded_url = res.url;
                deletion_url = res.deletion_url;
                host = sharex_core::destinations::FILE_DESTINATIONS.describe(&dest).into();
                if task.after_upload_job.contains(AfterUploadTasks::CopyURLToClipboard) {
                    let _ = sharex_core::clipboard::copy_text(&uploaded_url);
                }
            } else if let Some(err) = res.errors.first() {
                ctrl.set_status(Some(format!("Upload failed: {err}")));
            }
        }
    }

    let mut item = HistoryItem {
        file_name: fname.clone(),
        file_path: path.to_string_lossy().into_owned(),
        date_time: Some(now()),
        kind: kind.into(),
        host,
        url: uploaded_url.clone(),
        deletion_url,
        ..Default::default()
    };
    let tid = {
        let mut guard = ctrl.core.lock().unwrap();
        guard
            .open_history()
            .and_then(|mut h| {
                h.append(std::slice::from_mut(&mut item))?;
                let live_id = guard.timeline.start_live_task(&fname, kind, "Saving");
                guard.timeline.promote_live_task(live_id, item.clone());
                Ok(TimelineId::Persisted(item.id))
            })
            .ok()
    };
    ctrl.publish_timeline();
    let general = task.general();
    if general.show_toast_notification_after_task_completed {
        show_toast(
            ctrl,
            ToastItem {
                id: next_toast_id(),
                title: fname,
                subtitle: if !uploaded_url.is_empty() { uploaded_url.clone() } else { path.to_string_lossy().into_owned() },
                file_path: Some(path),
                url: (!uploaded_url.is_empty()).then_some(uploaded_url),
                timeline_id: tid,
            },
            general.toast_window_duration,
        );
    }
}

pub fn upload_local_file(path: PathBuf, destination_override: Option<String>, ctrl: &AppController) {
    let ctrl = ctrl.clone();
    std::thread::Builder::new()
        .name("sharex-upload-file".into())
        .spawn(move || {
            let fname = file_name(&path);
            let kind = infer_kind(&path);
            let (dest, after_upload, toast_dur, show_toast_flag, uploaders_cfg) = {
                let guard = ctrl.core.lock().unwrap();
                let d = destination_override.unwrap_or_else(|| {
                    let def = &guard.config.default_task_settings.file_destination;
                    if def.is_empty() { "ImgFish".into() } else { def.clone() }
                });
                (
                    d,
                    guard.config.default_task_settings.after_upload_job,
                    guard.config.default_task_settings.general().toast_window_duration,
                    guard.config.default_task_settings.general().show_toast_notification_after_task_completed,
                    guard.uploaders.clone(),
                )
            };

            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) => {
                    ctrl.set_status(Some(format!("Failed to read {}: {e}", path.display())));
                    return;
                }
            };

            let live_id = {
                let mut guard = ctrl.core.lock().unwrap();
                guard.timeline.start_live_task(&fname, kind, format!("Uploading to {dest}"))
            };
            ctrl.publish_timeline();

            let interaction: Arc<dyn Interaction> = Arc::new(NoInteraction);
            let job = Job::default();
            let res = upload_file_to_kind(
                &job,
                &uploaders_cfg,
                &dest,
                DataKind::File,
                Arc::from(bytes),
                &fname,
                &interaction,
            );
            if res.is_success && !res.url.is_empty() {
                if after_upload.contains(AfterUploadTasks::CopyURLToClipboard) {
                    let _ = sharex_core::clipboard::copy_text(&res.url);
                }
                let mut item = HistoryItem {
                    file_name: fname.clone(),
                    file_path: path.to_string_lossy().into_owned(),
                    date_time: Some(now()),
                    kind: kind.into(),
                    host: sharex_core::destinations::FILE_DESTINATIONS.describe(&dest).into(),
                    url: res.url.clone(),
                    deletion_url: res.deletion_url.clone(),
                    ..Default::default()
                };
                let tid = {
                    let mut guard = ctrl.core.lock().unwrap();
                    guard
                        .open_history()
                        .and_then(|mut h| {
                            h.append(std::slice::from_mut(&mut item))?;
                            guard.timeline.promote_live_task(live_id, item.clone());
                            Ok(TimelineId::Persisted(item.id))
                        })
                        .ok()
                };
                ctrl.publish_timeline();
                if show_toast_flag {
                    show_toast(
                        &ctrl,
                        ToastItem {
                            id: next_toast_id(),
                            title: fname,
                            subtitle: res.url.clone(),
                            file_path: Some(path),
                            url: Some(res.url),
                            timeline_id: tid,
                        },
                        toast_dur,
                    );
                }
            } else {
                let msg = res.errors.into_iter().next().unwrap_or_else(|| "Upload failed".into());
                {
                    let mut guard = ctrl.core.lock().unwrap();
                    guard.timeline.fail_live_task(live_id, msg.clone());
                }
                ctrl.publish_timeline();
                ctrl.set_status(Some(format!("Upload failed: {msg}")));
            }
        })
        .ok();
}

pub fn open_entry_file(entry: &TimelineEntry) {
    if entry.can_open_local_file() {
        let _ = open_path(Path::new(&entry.file_path));
    }
}

pub fn reveal_entry_folder(entry: &TimelineEntry) {
    if !entry.file_path.is_empty() {
        let p = Path::new(&entry.file_path);
        if p.exists() {
            let _ = reveal_path(p);
        } else if let Some(parent) = p.parent().filter(|d| d.exists()) {
            let _ = open_path(parent);
        }
    }
}

pub fn open_entry_url(entry: &TimelineEntry) {
    let url = if !entry.shortened_url.is_empty() {
        &entry.shortened_url
    } else {
        &entry.url
    };
    if !url.is_empty() {
        let _ = open_url(url);
    }
}

pub fn copy_text_value(value: &str, ctrl: &AppController) {
    if value.is_empty() {
        return;
    }
    let text = value.to_owned();
    let ctrl = ctrl.clone();
    std::thread::spawn(move || {
        if let Err(e) = sharex_core::clipboard::copy_text(&text) {
            ctrl.set_status(Some(format!("Clipboard copy failed: {e}")));
        }
    });
}

pub fn copy_entry_image(entry: &TimelineEntry, ctrl: &AppController) {
    let id = entry.id;
    let file_path = entry.file_path.clone();
    let file_name = entry.file_name.clone();
    let ctrl = ctrl.clone();
    std::thread::spawn(move || {
        if let Some(img) = ctrl.thumbs.session_image(id) {
            let _ = sharex_core::clipboard::copy_image_named(&img, Some(&file_name));
            return;
        }
        let path = Path::new(&file_path);
        if path.is_file() {
            match sharex_imaging::load_image(path) {
                Ok(img) => {
                    if let Err(e) = sharex_core::clipboard::copy_image_named(&img, Some(&file_name)) {
                        ctrl.set_status(Some(format!("Copy image failed: {e}")));
                    }
                }
                Err(e) => ctrl.set_status(Some(format!("Could not read image: {e}"))),
            }
        }
    });
}

pub fn copy_toast_image(item: &ToastItem, ctrl: &AppController) {
    let tid = item.timeline_id;
    let path = item.file_path.clone();
    let title = item.title.clone();
    let ctrl = ctrl.clone();
    std::thread::spawn(move || {
        if let Some(id) = tid
            && let Some(img) = ctrl.thumbs.session_image(id)
        {
            let _ = sharex_core::clipboard::copy_image_named(&img, Some(&title));
            return;
        }
        if let Some(p) = path
            && p.is_file()
            && let Ok(img) = sharex_imaging::load_image(&p)
        {
            let _ = sharex_core::clipboard::copy_image_named(&img, Some(&title));
        }
    });
}

pub fn copy_entry_file(entry: &TimelineEntry, ctrl: &AppController) {
    if !entry.can_open_local_file() {
        return;
    }
    let path = PathBuf::from(&entry.file_path);
    let ctrl = ctrl.clone();
    std::thread::spawn(move || {
        if let Err(e) = sharex_core::clipboard::copy_file(&path) {
            ctrl.set_status(Some(format!("Copy file failed: {e}")));
        }
    });
}

pub fn toggle_entry_favorite(entry: &TimelineEntry, ctrl: &AppController) {
    let id = entry.id;
    let ctrl = ctrl.clone();
    std::thread::spawn(move || {
        let res = {
            let mut guard = ctrl.core.lock().unwrap();
            guard.open_history().and_then(|mut h| guard.timeline.toggle_favorite(id, &mut h))
        };
        match res {
            Ok(_) => ctrl.publish_timeline(),
            Err(e) => ctrl.set_status(Some(format!("Favorite update failed: {e}"))),
        }
    });
}

pub fn remove_from_history(entry: &TimelineEntry, ctrl: &AppController) {
    let id = entry.id;
    let file_path = entry.file_path.clone();
    let ctrl = ctrl.clone();
    std::thread::spawn(move || {
        let res = {
            let mut guard = ctrl.core.lock().unwrap();
            guard.open_history().and_then(|mut h| guard.timeline.remove_entry(id, &mut h))
        };
        match res {
            Ok(_) => {
                ctrl.thumbs.forget_entry(id, &file_path);
                ctrl.publish_timeline();
            }
            Err(e) => ctrl.set_status(Some(format!("Remove from history failed: {e}"))),
        }
    });
}

pub fn delete_entry_file(entry: TimelineEntry, ctrl: &AppController) {
    let confirm = ctrl.core.lock().unwrap().config.show_file_delete_confirmation;
    let ctrl = ctrl.clone();
    if !confirm {
        perform_delete_file(entry, ctrl);
        return;
    }
    let name = if entry.file_name.is_empty() {
        entry.file_path.clone()
    } else {
        entry.file_name.clone()
    };
    let answer = alert_dialog()
        .title("Delete file from disk?")
        .description(format!("Permanently delete \"{name}\" and remove its history entry?"))
        .cancel("cancel", "Cancel")
        .destructive("delete", "Delete File")
        .show();
    spawn(async move {
        if let Ok(res) = answer.await
            && res.action.as_deref() == Some("delete")
        {
            perform_delete_file(entry, ctrl);
        }
    });
}

fn perform_delete_file(entry: TimelineEntry, ctrl: AppController) {
    std::thread::spawn(move || {
        let res: anyhow::Result<()> = (|| {
            let mut guard = ctrl.core.lock().unwrap();
            match entry.id {
                TimelineId::Persisted(_) => {
                    guard.open_history().and_then(|mut h| guard.timeline.delete_entry_and_file(entry.id, &mut h)).map(|_| ())
                }
                TimelineId::Live(_) | TimelineId::Session(_) => {
                    if !entry.file_path.is_empty() && Path::new(&entry.file_path).exists() {
                        std::fs::remove_file(&entry.file_path)?;
                    }
                    guard.open_history().and_then(|mut h| guard.timeline.remove_entry(entry.id, &mut h)).map(|_| ())
                }
            }
        })();
        match res {
            Ok(()) => {
                ctrl.thumbs.forget_entry(entry.id, &entry.file_path);
                ctrl.publish_timeline();
            }
            Err(e) => ctrl.set_status(Some(format!("Delete file failed: {e}"))),
        }
    });
}

pub fn upload_entry_to(entry: &TimelineEntry, dest: &str, ctrl: &AppController) {
    if entry.can_open_local_file() {
        upload_local_file(PathBuf::from(&entry.file_path), Some(dest.to_string()), ctrl);
        return;
    }
    if let Some(img) = ctrl.thumbs.session_image(entry.id) {
        let mut task = ctrl.core.lock().unwrap().resolve_task(None, HotkeyType::None);
        task.after_capture_job = AfterCaptureTasks::UploadImageToHost;
        task.image_file_destination = dest.to_string();
        let meta = TaskMetadata {
            image_size: Some(img.dimensions()),
            window_title: entry.window_title().map(str::to_string),
            process_name: None,
        };
        let ctrl = ctrl.clone();
        std::thread::spawn(move || {
            complete_captured_image((*img).clone(), meta, task, &ctrl);
        });
    }
}

fn encode_task_image(
    image: &RgbaImage,
    settings: &sharex_core::settings::TaskSettingsImage,
) -> anyhow::Result<sharex_imaging::Encoded> {
    use sharex_core::{BMPBitDepth, GIFQuality, PNGBitDepth, SKJpegEncoderDownsample, SKPngEncoderFilterFlags};
    let clamp = |v: i32| v.clamp(0, 100) as u8;
    let options = ConvertOptions {
        format: match settings.image_format {
            ImageFormat::JPEG => Out::Jpeg,
            ImageFormat::GIF => Out::Gif,
            ImageFormat::BMP => Out::Bmp,
            ImageFormat::WEBP => Out::Webp,
            ImageFormat::PNG => Out::Png,
        },
        quality: if settings.image_format == ImageFormat::WEBP {
            clamp(settings.image_web_p_quality)
        } else {
            clamp(settings.image_jpeg_quality)
        },
        webp_lossless: settings.image_web_p_lossless,
        webp_compression_effort: clamp(settings.image_web_p_compression_effort),
        png_filter: match settings.image_png_filter.single_filter() {
            Some(SKPngEncoderFilterFlags::None) => PngFilter::None,
            Some(SKPngEncoderFilterFlags::Sub) => PngFilter::Sub,
            Some(SKPngEncoderFilterFlags::Up) => PngFilter::Up,
            Some(SKPngEncoderFilterFlags::Avg) => PngFilter::Avg,
            Some(SKPngEncoderFilterFlags::Paeth) => PngFilter::Paeth,
            _ => PngFilter::AllFilters,
        },
        png_compression_level: settings.image_png_compression_level.clamp(0, 9) as u8,
        png_bit_depth: match settings.image_png_bit_depth {
            PNGBitDepth::Default => PngBitDepth::Default,
            PNGBitDepth::Automatic => PngBitDepth::Automatic,
            PNGBitDepth::Bit32 => PngBitDepth::Bit32,
            PNGBitDepth::Bit24 => PngBitDepth::Bit24,
        },
        bmp_bit_depth: match settings.image_bmp_bit_depth {
            BMPBitDepth::Automatic => BmpBitDepth::Automatic,
            BMPBitDepth::Bit32 => BmpBitDepth::Bit32,
            BMPBitDepth::Bit24 => BmpBitDepth::Bit24,
        },
        jpeg_subsampling: match settings.image_jpeg_subsampling {
            SKJpegEncoderDownsample::Downsample420 => JpegSubsampling::Downsample420,
            SKJpegEncoderDownsample::Downsample422 => JpegSubsampling::Downsample422,
            SKJpegEncoderDownsample::Downsample444 => JpegSubsampling::Downsample444,
        },
        gif_quality: match settings.image_gif_quality {
            GIFQuality::Default => GifQuality::Default,
            GIFQuality::Bit8 => GifQuality::Bit8,
            GIFQuality::Bit4 => GifQuality::Bit4,
            GIFQuality::Grayscale => GifQuality::Grayscale,
            GIFQuality::Adaptive => GifQuality::Adaptive,
        },
        background_color: image::Rgba([255, 255, 255, 255]),
    };

    let format = match settings.image_format {
        ImageFormat::JPEG => image::ImageFormat::Jpeg,
        ImageFormat::GIF => image::ImageFormat::Gif,
        ImageFormat::BMP => image::ImageFormat::Bmp,
        ImageFormat::WEBP => image::ImageFormat::WebP,
        ImageFormat::PNG => image::ImageFormat::Png,
    };
    let bytes = encode_to_vec(image, &options)?;
    let limit = u64::try_from(settings.image_auto_use_jpeg_size).unwrap_or(0) * 1000;
    if !(settings.image_auto_use_jpeg && settings.image_format != ImageFormat::JPEG && bytes.len() as u64 > limit) {
        return Ok(sharex_imaging::Encoded { bytes, format });
    }
    let jpeg = |quality: u8| {
        let opts = ConvertOptions { format: Out::Jpeg, quality, ..options };
        encode_to_vec(image, &opts)
    };
    let bytes = if settings.image_auto_jpeg_quality {
        let mut out = Vec::new();
        for quality in (70..=100u8).rev().step_by(2) {
            out = jpeg(quality)?;
            if out.len() as u64 <= limit {
                break;
            }
        }
        out
    } else {
        jpeg(settings.image_jpeg_quality.clamp(0, 100) as u8)?
    };
    Ok(sharex_imaging::Encoded { bytes, format: image::ImageFormat::Jpeg })
}

fn image_ext(format: image::ImageFormat) -> &'static str {
    match format {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Gif => "gif",
        image::ImageFormat::Bmp => "bmp",
        image::ImageFormat::WebP => "webp",
        _ => "png",
    }
}

fn infer_kind(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "mp4" | "webm" | "mkv" | "mov" | "avi") {
        "Video"
    } else if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") {
        "Image"
    } else {
        "File"
    }
}

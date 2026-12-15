//! MP4 & GIF screen recording HUD, non-activating region border, and `sharex-record` session runner (Stage 3).

use crate::state::AppController;
use crate::tasks;
use crate::ui;
use nsh_base::theme;
use nsh_core::{
    desktop::{
        WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowPointerEvents,
        WindowPosition,
    },
    element::desktop::{self, displays},
    prelude::*,
};
use sharex_capture::PixelRect;
use sharex_core::enums::{AfterCaptureTasks, HotkeyType};
use sharex_core::task_helpers::{self, TaskMetadata};
use sharex_record::{
    RecorderCallbacks, RecordingOptions, RecordingResult, RecordingTarget,
    create_ffmpeg_recorder, create_native_recorder,
};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Sender},
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
enum RecCmd {
    Pause,
    Resume,
    Stop,
    Abort,
}

static ACTIVE_CMD: Mutex<Option<Sender<RecCmd>>> = Mutex::new(None);
static TEMP_NONCE: AtomicU64 = AtomicU64::new(1);

pub fn is_recording() -> bool {
    ACTIVE_CMD.lock().unwrap().is_some()
}

pub fn stop_recording() {
    if let Some(tx) = ACTIVE_CMD.lock().unwrap().as_ref() {
        let _ = tx.send(RecCmd::Stop);
    }
}

pub fn abort_recording() {
    if let Some(tx) = ACTIVE_CMD.lock().unwrap().as_ref() {
        let _ = tx.send(RecCmd::Abort);
    }
}

pub fn toggle_pause(ctrl: &AppController) {
    let Some(ui_sig) = ctrl.try_ui() else {
        return;
    };
    let paused = ui_sig.rec_paused.get_untracked();
    let sent = {
        let guard = ACTIVE_CMD.lock().unwrap();
        guard
            .as_ref()
            .is_some_and(|tx| tx.send(if paused { RecCmd::Resume } else { RecCmd::Pause }).is_ok())
    };
    if sent {
        ui_sig.rec_paused.set(!paused);
    }
}

pub fn start_screen_recording(ctrl: &AppController, rect: PixelRect, is_gif: bool) {
    if is_recording() {
        stop_recording();
        return;
    }

    let (task, final_output_path, temp_path) = {
        let mut guard = ctrl.core.lock().unwrap();
        let job = if is_gif { HotkeyType::ScreenRecorderGIF } else { HotkeyType::ScreenRecorder };
        let task = guard.resolve_task(None, job);
        let ext = if is_gif { "gif" } else { "mp4" };
        let meta = TaskMetadata::default();
        let name = task_helpers::get_file_name(&mut guard.config, &task, Some(ext), &meta);
        let folder = if guard.paths.sandbox {
            std::env::temp_dir().join("sharex-lite-sandbox")
        } else {
            task_helpers::get_screenshots_folder(&guard.paths, &guard.config, &task, &meta)
        };
        let _ = std::fs::create_dir_all(&folder);
        let final_path = task_helpers::unique_file_path(&folder.join(&name));
        let n = TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
        let temp_path = folder.join(format!(".sharex-rec-{n}.{ext}"));
        (task, final_path, temp_path)
    };

    let (tx, rx) = mpsc::channel::<RecCmd>();
    *ACTIVE_CMD.lock().unwrap() = Some(tx);

    if let Some(ui_sig) = ctrl.try_ui() {
        ui_sig.rec_is_gif.set(is_gif);
        ui_sig.rec_paused.set(false);
        ui_sig.rec_elapsed_ms.set(0);
        ui_sig.rec_rect.set(Some(rect));
        ui_sig.rec_status.set("Preparing...".into());
        ui_sig.rec_open.set(true);
    }

    let ctrl_bg = ctrl.clone();
    std::thread::Builder::new()
        .name("sharex-screen-record".into())
        .spawn(move || {
            let capture = task.capture();
            let rec_rect = sharex_record::PixelRect::new(rect.x, rect.y, rect.width, rect.height);
            let mut opts = RecordingOptions::from_task_settings(
                &capture,
                &temp_path,
                RecordingTarget::Region(rec_rect),
            );
            if is_gif {
                opts.capture_system_audio = false;
                opts.capture_microphone = false;
            }

            let ctrl_cb = ctrl_bg.clone();
            let callbacks = RecorderCallbacks {
                on_diagnostic: Some(Arc::new(move |msg| {
                    log::info!("recorder: {msg}");
                    let m = msg;
                    ctrl_cb.on_ui(move |c| {
                        if let Some(ui) = c.try_ui() {
                            ui.rec_status.set(m);
                        }
                    });
                })),
                on_encoding_progress: Some({
                    let c_prog = ctrl_bg.clone();
                    Arc::new(move |pct| {
                        c_prog.on_ui(move |c| {
                            if let Some(ui) = c.try_ui() {
                                ui.rec_status.set(format!("Encoding {pct}%"));
                            }
                        });
                    })
                }),
            };

            let mut recorder = match create_native_recorder(opts.clone(), callbacks.clone()) {
                Ok(r) => r,
                Err(e) => {
                    log::info!("native recorder unavailable ({e:#}); falling back to FFmpeg recorder");
                    match create_ffmpeg_recorder(opts, capture.ffmpeg_options.clone(), callbacks) {
                        Ok(r) => r,
                        Err(e2) => {
                            finish_failed(&ctrl_bg, &temp_path, format!("Screen recording failed: {e2:#}"));
                            return;
                        }
                    }
                }
            };

            if let Err(e) = recorder.prepare().and_then(|()| recorder.start()) {
                finish_failed(&ctrl_bg, &temp_path, format!("Failed to start recording: {e:#}"));
                return;
            }

            ctrl_bg.on_ui(|c| {
                if let Some(ui) = c.try_ui() {
                    ui.rec_status.set("Recording".into());
                }
            });

            let mut aborted = false;
            let mut paused = false;
            let mut active_elapsed = Duration::ZERO;
            let mut seg_start = Some(Instant::now());
            let mut last_tick = Instant::now();

            loop {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(RecCmd::Pause) if !paused => {
                        let _ = recorder.pause();
                        if let Some(s) = seg_start.take() {
                            active_elapsed += s.elapsed();
                        }
                        paused = true;
                        ctrl_bg.on_ui(|c| {
                            if let Some(ui) = c.try_ui() {
                                ui.rec_status.set("Paused".into());
                            }
                        });
                    }
                    Ok(RecCmd::Resume) if paused => {
                        let _ = recorder.resume(None);
                        seg_start = Some(Instant::now());
                        paused = false;
                        ctrl_bg.on_ui(|c| {
                            if let Some(ui) = c.try_ui() {
                                ui.rec_status.set("Recording".into());
                            }
                        });
                    }
                    Ok(RecCmd::Stop) => {
                        recorder.request_stop();
                        break;
                    }
                    Ok(RecCmd::Abort) => {
                        aborted = true;
                        recorder.request_abort();
                        break;
                    }
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        recorder.request_stop();
                        break;
                    }
                }

                if last_tick.elapsed() >= Duration::from_millis(200) {
                    last_tick = Instant::now();
                    let cur = active_elapsed + seg_start.map(|s| s.elapsed()).unwrap_or(Duration::ZERO);
                    let ms = cur.as_millis() as u64;
                    ctrl_bg.on_ui(move |c| {
                        if let Some(ui) = c.try_ui() {
                            ui.rec_elapsed_ms.set(ms);
                        }
                    });
                }
            }

            if aborted {
                let _ = recorder.wait();
                let _ = std::fs::remove_file(&temp_path);
                clear_hud(&ctrl_bg);
                ctrl_bg.set_status(Some("Recording aborted.".into()));
                return;
            }

            ctrl_bg.on_ui(|c| {
                if let Some(ui) = c.try_ui() {
                    ui.rec_status.set("Finalizing...".into());
                    ui.rec_rect.set(None);
                }
            });

            match recorder.wait() {
                Ok(RecordingResult { output_path, .. }) => {
                    let final_path = if output_path != final_output_path {
                        if let Err(e) = std::fs::rename(&output_path, &final_output_path) {
                            log::warn!("rename {} -> {} failed ({e}); copying instead", output_path.display(), final_output_path.display());
                            if std::fs::copy(&output_path, &final_output_path).is_ok() {
                                let _ = std::fs::remove_file(&output_path);
                                final_output_path
                            } else {
                                output_path
                            }
                        } else {
                            final_output_path
                        }
                    } else {
                        final_output_path
                    };

                    clear_hud(&ctrl_bg);
                    let should_upload = task.after_capture_job.contains(AfterCaptureTasks::UploadImageToHost)
                        && !ctrl_bg.core.lock().unwrap().config.disable_upload;
                    let kind = if is_gif { "Image" } else { "Video" };
                    tasks::record_completed_file(final_path, kind, should_upload, None, &task, &ctrl_bg);
                }
                Err(e) => {
                    finish_failed(&ctrl_bg, &temp_path, format!("Recording finalization failed: {e:#}"));
                }
            }
        })
        .ok();
}

fn finish_failed(ctrl: &AppController, temp_path: &PathBuf, msg: String) {
    let _ = std::fs::remove_file(temp_path);
    clear_hud(ctrl);
    ctrl.set_status(Some(msg));
}

fn clear_hud(ctrl: &AppController) {
    *ACTIVE_CMD.lock().unwrap() = None;
    ctrl.on_ui(|c| {
        if let Some(ui) = c.try_ui() {
            ui.rec_open.set(false);
            ui.rec_rect.set(None);
        }
    });
}

fn format_ms(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

/// Non-activating HUD panel for controlling the active screen recording.
pub fn recording_hud_window(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let is_open = move || ui_sig.rec_open.get();

    let pos = {
        let list = displays();
        let d = list.iter().find(|d| d.primary).or_else(|| list.first());
        match d {
            Some(d) => WindowPosition::At(point(
                px((d.visible_bounds.origin.x.0 + d.visible_bounds.size.width.0 * 0.5 - 190.0).max(16.0)),
                px(d.visible_bounds.origin.y.0 + 20.0),
            )),
            None => WindowPosition::Center,
        }
    };

    let mut attrs = WindowAttributes::for_kind(WindowKind::Panel);
    attrs.frame = Some(WindowFrameStyle::None);
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.resizable = Some(false);

    let ctrl_body = ctrl.clone();
    desktop::window()
        .id("recording-hud")
        .title("Recording")
        .kind(WindowKind::Panel)
        .default_size(size(px(380.0), px(52.0)))
        .default_position(pos)
        .attributes(attrs)
        .open(is_open)
        .on_open_change(move |ev| {
            if !ev.open && is_recording() {
                stop_recording();
            }
        })
        .content(move || {
            let c_pause = ctrl_body.clone();
            view()
                .w_full()
                .h_full()
                .px_3()
                .py_2()
                .flex_row()
                .items_center()
                .gap_2()
                .rounded(px(10.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .child(
                    view()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded(px(99.0))
                        .bg(move || if ui_sig.rec_paused.get() { rgb(0xf59e0b) } else { rgb(0xef4444) }),
                )
                .child(
                    text(move || if ui_sig.rec_is_gif.get() { "GIF" } else { "MP4" })
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme().foreground),
                )
                .child(
                    text(move || format_ms(ui_sig.rec_elapsed_ms.get()))
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                )
                .child(
                    text(move || ui_sig.rec_status.get())
                        .text_xs()
                        .truncate()
                        .flex_1()
                        .text_color(move || theme().muted_foreground),
                )
                .child(ui::secondary_btn(
                    "Pause",
                    move || toggle_pause(&c_pause),
                ))
                .child(ui::primary_btn("Stop", stop_recording))
                .child(ui::danger_btn("Abort", abort_recording))
        })
}

/// Click-through `WindowKind::Overlay` recording region border shown during capture.
pub fn recording_border_window(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let is_open = move || ui_sig.rec_open.get() && ui_sig.rec_rect.get().is_some();

    let mut attrs = WindowAttributes::for_kind(WindowKind::Overlay);
    attrs.pointer_events = Some(WindowPointerEvents::None);
    attrs.transparent = Some(true);

    let (pos, sz) = if let Some(r) = ui_sig.rec_rect.get_untracked() {
        let list = displays();
        let m = list
            .iter()
            .find(|d| d.primary)
            .or_else(|| list.first())
            .map(|d| d.scale_factor.max(1.0))
            .unwrap_or(1.0);
        (
            WindowPosition::At(point(px((r.x as f32 / m) - 2.0), px((r.y as f32 / m) - 2.0))),
            size(px((r.width as f32 / m) + 4.0), px((r.height as f32 / m) + 4.0)),
        )
    } else {
        (WindowPosition::At(point(px(0.0), px(0.0))), size(px(120.0), px(120.0)))
    };

    desktop::window()
        .id("recording-border")
        .kind(WindowKind::Overlay)
        .default_position(pos)
        .default_size(sz)
        .attributes(attrs)
        .open(is_open)
        .content(move || {
            view()
                .w_full()
                .h_full()
                .border_2()
                .border_color(move || if ui_sig.rec_paused.get() { rgb(0xf59e0b) } else { rgb(0xef4444) })
                .bg(rgba(0x00000000))
        })
}

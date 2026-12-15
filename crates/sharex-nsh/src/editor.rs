//! Annotation Editor NSH window backed by `sharex-annotate` and `sharex-render` (Stage 3).

use crate::state::AppController;
use crate::tasks;
use crate::ui;
use image::RgbaImage;
use nsh_base::theme;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind},
    element::{ImageSrc, desktop},
    prelude::*,
};
use sharex_annotate::{Editor, EditorOptions, EditorTool, Modifiers, Point, Rgba8};
use sharex_core::enums::{AfterCaptureTasks, HotkeyType};
use sharex_core::settings::TaskSettings;
use sharex_core::task_helpers::TaskMetadata;
use sharex_render::{EngineMeasure, Renderer};
use std::cell::RefCell;
use std::path::PathBuf;

struct EditorSession {
    editor: Editor,
    renderer: Renderer,
    rendered_src: Option<ImageSrc>,
    rendered_dims: (u32, u32),
    capture_ctx: Option<(TaskMetadata, TaskSettings)>,
    file_ctx: Option<PathBuf>,
    canvas_disp: (f32, f32),
    dragging: bool,
}

thread_local! {
    static EDITOR_SESSION: RefCell<Option<EditorSession>> = const { RefCell::new(None) };
}

fn with_session<R>(f: impl FnOnce(&EditorSession) -> R) -> Option<R> {
    EDITOR_SESSION.with(|cell| cell.borrow().as_ref().map(f))
}

fn with_session_mut<R>(f: impl FnOnce(&mut EditorSession) -> R) -> Option<R> {
    EDITOR_SESSION.with(|cell| cell.borrow_mut().as_mut().map(f))
}

const TOOLS: &[(EditorTool, &str)] = &[
    (EditorTool::Select, "Select"),
    (EditorTool::Rectangle, "Rect"),
    (EditorTool::Ellipse, "Ellipse"),
    (EditorTool::Line, "Line"),
    (EditorTool::Arrow, "Arrow"),
    (EditorTool::Freehand, "Pen"),
    (EditorTool::Text, "Text"),
    (EditorTool::Step, "Step"),
    (EditorTool::Highlight, "Highlight"),
    (EditorTool::Blur, "Blur"),
    (EditorTool::Pixelate, "Pixelate"),
    (EditorTool::Spotlight, "Spotlight"),
    (EditorTool::Crop, "Crop"),
];

const SWATCHES: &[u32] = &[
    0xef4444,
    0xf97316,
    0xeab308,
    0x22c55e,
    0x22d3ee,
    0x3b82f6,
    0xffffff,
    0x0f172a,
];

/// Opens the Annotation Editor for a freshly captured image (from `AfterCaptureTasks::AnnotateImage`).
pub fn open_editor_for_capture(
    image: RgbaImage,
    meta: TaskMetadata,
    task: TaskSettings,
    ctrl: &AppController,
) {
    open_session(image, Some((meta, task)), None, ctrl);
}

/// Opens the Annotation Editor on an existing image file (from Unified Main Window).
pub fn open_editor_for_file(path: PathBuf, ctrl: &AppController) {
    let ctrl_bg = ctrl.clone();
    std::thread::Builder::new()
        .name("sharex-editor-load".into())
        .spawn(move || match sharex_imaging::load_image(&path) {
            Ok(img) => {
                let p = path.clone();
                ctrl_bg.on_ui(move |c| open_session(img, None, Some(p), c));
            }
            Err(e) => {
                ctrl_bg.set_status(Some(format!("Could not open image in editor: {e:#}")));
            }
        })
        .ok();
}

fn open_session(
    image: RgbaImage,
    capture_ctx: Option<(TaskMetadata, TaskSettings)>,
    file_ctx: Option<PathBuf>,
    ctrl: &AppController,
) {
    let mut editor = Editor::new(image, EditorOptions::default());
    editor.set_text_measure(Box::new(EngineMeasure));
    let mut renderer = Renderer::default();
    let flat = renderer.flatten(&editor.document, &|a| editor.step_radius(a));
    let dims = flat.dimensions();
    let src = ImageSrc::rgba(dims.0, dims.1, flat.into_raw());

    EDITOR_SESSION.with(|cell| {
        *cell.borrow_mut() = Some(EditorSession {
            editor,
            renderer,
            rendered_src: Some(src),
            rendered_dims: dims,
            capture_ctx,
            file_ctx,
            canvas_disp: fit_canvas(dims.0, dims.1, 900.0, 580.0),
            dragging: false,
        });
    });

    if let Some(ui_sig) = ctrl.try_ui() {
        ui_sig.editor_tool.set(EditorTool::Rectangle);
        ui_sig.editor_text_open.set(false);
        ui_sig.editor_text_value.set(String::new());
        ui_sig.editor_status.set(format!("{} x {} px", dims.0, dims.1));
        ui_sig.editor_tick.update(|n| *n = n.wrapping_add(1));
        ui_sig.editor_open.set(true);
    }
}

fn fit_canvas(w: u32, h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    let fw = (w.max(1)) as f32;
    let fh = (h.max(1)) as f32;
    let scale = (max_w / fw).min(max_h / fh).min(1.0);
    ((fw * scale).max(200.0), (fh * scale).max(160.0))
}

fn re_render(ctrl: &AppController) {
    let Some(summary) = with_session_mut(|sess| {
        let flat = sess.renderer.flatten(&sess.editor.document, &|a| sess.editor.step_radius(a));
        let dims = flat.dimensions();
        sess.rendered_dims = dims;
        sess.canvas_disp = fit_canvas(dims.0, dims.1, 900.0, 580.0);
        sess.rendered_src = Some(ImageSrc::rgba(dims.0, dims.1, flat.into_raw()));
        let text_editing = sess.editor.editing_text().is_some();
        let can_undo = sess.editor.can_undo();
        let can_redo = sess.editor.can_redo();
        let tool = sess.editor.tool;
        let crop_hint = if sess.editor.pending_crop.is_some() { " • Press Enter to apply Crop" } else { "" };
        (
            dims,
            text_editing,
            tool,
            format!(
                "{} x {} px • {} annotations{crop_hint}{}{}",
                dims.0,
                dims.1,
                sess.editor.document.annotations.len(),
                if can_undo { " • Undo ready" } else { "" },
                if can_redo { " • Redo ready" } else { "" }
            ),
        )
    }) else {
        return;
    };

    if let Some(ui_sig) = ctrl.try_ui() {
        ui_sig.editor_tool.set(summary.2);
        ui_sig.editor_text_open.set(summary.1);
        ui_sig.editor_status.set(summary.3);
        ui_sig.editor_tick.update(|n| *n = n.wrapping_add(1));
    }
}

fn export_flattened() -> Option<(RgbaImage, Option<(TaskMetadata, TaskSettings)>, Option<PathBuf>)> {
    with_session_mut(|sess| {
        let img = sess.renderer.flatten(&sess.editor.document, &|a| sess.editor.step_radius(a));
        (img, sess.capture_ctx.clone(), sess.file_ctx.clone())
    })
}

fn finish_and_close(ctrl: &AppController, copy_only: bool) {
    let Some((img, capture_ctx, file_ctx)) = export_flattened() else {
        return;
    };
    if copy_only {
        if let Err(e) = sharex_core::clipboard::copy_image_named(&img, None) {
            ctrl.set_status(Some(format!("Copy failed: {e:#}")));
        } else if let Some(ui) = ctrl.try_ui() {
            ui.editor_status.set("Copied annotated image to clipboard.".into());
        }
        return;
    }

    EDITOR_SESSION.with(|cell| *cell.borrow_mut() = None);
    if let Some(ui_sig) = ctrl.try_ui() {
        ui_sig.editor_open.set(false);
    }

    let is_standalone = crate::state::launch_options().editor_only.is_some();
    let ctrl_bg = ctrl.clone();
    std::thread::Builder::new()
        .name("sharex-editor-finish".into())
        .spawn(move || {
            if let Some((mut meta, mut task)) = capture_ctx {
                task.after_capture_job.set(AfterCaptureTasks::AnnotateImage, false);
                meta.image_size = Some(img.dimensions());
                tasks::complete_captured_image(img, meta, task, &ctrl_bg);
            } else {
                let mut task = ctrl_bg.core.lock().unwrap().resolve_task(None, HotkeyType::ImageEditor);
                task.after_capture_job.set(AfterCaptureTasks::SaveImageToFile, true);
                let meta = TaskMetadata {
                    image_size: Some(img.dimensions()),
                    window_title: file_ctx
                        .as_ref()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
                    process_name: None,
                };
                tasks::complete_captured_image(img, meta, task, &ctrl_bg);
            }
            if is_standalone {
                ctrl_bg.on_ui(|_| desktop::quit());
            }
        })
        .ok();
}

fn close_editor(ctrl: &AppController) {
    EDITOR_SESSION.with(|cell| *cell.borrow_mut() = None);
    if let Some(ui_sig) = ctrl.try_ui() {
        ui_sig.editor_open.set(false);
    }
    if crate::state::launch_options().editor_only.is_some() {
        desktop::quit();
    }
}

/// Standalone Annotation Editor window (`desktop::window().id("annotation-editor")`).
pub fn editor_window(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();
    let is_open = move || ui_sig.editor_open.get();
    let attrs = WindowAttributes::for_kind(WindowKind::Normal);

    let ctrl_close = ctrl.clone();
    let ctrl_body = ctrl;

    desktop::window()
        .id("annotation-editor")
        .title("Annotation Editor - ShareX-Lite")
        .kind(WindowKind::Normal)
        .default_size(size(px(1020.0), px(740.0)))
        .attributes(attrs)
        .open(is_open)
        .on_open_change(move |ev| {
            if !ev.open {
                close_editor(&ctrl_close);
            }
        })
        .content(move || render_editor_body(ctrl_body.clone()))
}

fn render_editor_body(ctrl: AppController) -> impl IntoElement {
    let ui_sig = ctrl.ui();

    let ctrl_undo = ctrl.clone();
    let ctrl_redo = ctrl.clone();
    let ctrl_del = ctrl.clone();
    let ctrl_clr = ctrl.clone();
    let ctrl_copy = ctrl.clone();
    let ctrl_done = ctrl.clone();
    let ctrl_cancel = ctrl.clone();
    let ctrl_key = ctrl.clone();
    let ctrl_text_apply = ctrl.clone();
    let ctrl_text_cancel = ctrl.clone();

    view()
        .w_full()
        .h_full()
        .bg(move || theme().background)
        .focusable(true)
        .on_key_down(move |ev: &KeyEvent| {
            if ev.key == "Escape" {
                let changed = with_session_mut(|s| s.editor.escape()).is_some_and(|(used, c)| used && c.any());
                if changed {
                    re_render(&ctrl_key);
                }
            } else if ev.key == "Enter" {
                let changed = with_session_mut(|s| {
                    if s.editor.pending_crop.is_some() {
                        s.editor.confirm_crop().any()
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
                if changed {
                    re_render(&ctrl_key);
                }
            } else if ev.key == "Delete" || ev.key == "Backspace" {
                if with_session_mut(|s| s.editor.delete_selected().any()).unwrap_or(false) {
                    re_render(&ctrl_key);
                }
            } else if ev.modifiers.ctrl && (ev.key == "z" || ev.key == "Z") {
                if with_session_mut(|s| s.editor.undo().any()).unwrap_or(false) {
                    re_render(&ctrl_key);
                }
            } else if ev.modifiers.ctrl && (ev.key == "y" || ev.key == "Y") {
                if with_session_mut(|s| s.editor.redo().any()).unwrap_or(false) {
                    re_render(&ctrl_key);
                }
            }
        })
        // Top tool strip
        .child(
            view()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_1()
                .children(TOOLS.iter().map(|&(tool, label)| {
                    let c_tool = ctrl.clone();
                    ui::pill_btn(
                        label,
                        move || ui_sig.editor_tool.get() == tool,
                        move || {
                            with_session_mut(|sess| {
                                sess.editor.set_tool(tool);
                            });
                            re_render(&c_tool);
                        },
                    )
                }))
                .child(view().w(px(12.0)))
                .child(ui::secondary_btn("Undo", move || {
                    with_session_mut(|sess| {
                        sess.editor.undo();
                    });
                    re_render(&ctrl_undo);
                }))
                .child(ui::secondary_btn("Redo", move || {
                    with_session_mut(|sess| {
                        sess.editor.redo();
                    });
                    re_render(&ctrl_redo);
                }))
                .child(ui::secondary_btn("Delete", move || {
                    with_session_mut(|sess| {
                        sess.editor.delete_selected();
                    });
                    re_render(&ctrl_del);
                }))
                .child(ui::secondary_btn("Clear", move || {
                    with_session_mut(|sess| {
                        sess.editor.clear_annotations();
                    });
                    re_render(&ctrl_clr);
                })),
        )
        // Secondary options strip: swatches + thickness + Save/Copy
        .child(
            view()
                .px_3()
                .py_1p5()
                .border_b_1()
                .border_color(move || theme().border)
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(text("Color:").text_xs().text_color(move || theme().muted_foreground))
                        .children(SWATCHES.iter().map(|&hex| {
                            let c_col = ctrl.clone();
                            nsh_base::button()
                                .on_press(move || {
                                    with_session_mut(|sess| {
                                        let tool = sess.editor.tool;
                                        let col = Rgba8::rgb(hex);
                                        sess.editor.options.set_border_color_for(tool, col);
                                        sess.editor.options.set_text_color_for(tool, col);
                                    });
                                    re_render(&c_col);
                                })
                                .w(px(18.0))
                                .h(px(18.0))
                                .rounded(px(99.0))
                                .border_1()
                                .border_color(move || theme().border)
                                .bg(rgb(hex))
                        }))
                        .child(view().w(px(12.0)))
                        .children([2i32, 4, 8].into_iter().map(|th| {
                            let c_th = ctrl.clone();
                            ui::secondary_btn(format!("{th}px"), move || {
                                with_session_mut(|sess| {
                                    let tool = sess.editor.tool;
                                    sess.editor.options.set_thickness_for(tool, th);
                                });
                                re_render(&c_th);
                            })
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(ui::secondary_btn("Copy", move || finish_and_close(&ctrl_copy, true)))
                        .child(ui::secondary_btn("Cancel", move || close_editor(&ctrl_cancel)))
                        .child(ui::primary_btn("Done & Save", move || finish_and_close(&ctrl_done, false))),
                ),
        )
        // Canvas workspace
        .child(
            view()
                .flex_1()
                .items_center()
                .justify_center()
                .p_4()
                .bg(move || theme().muted)
                .child({
                    let c_down = ctrl.clone();
                    let c_move = ctrl.clone();
                    let c_up = ctrl;
                    view()
                        .w(move || {
                            let _ = ui_sig.editor_tick.get();
                            px(with_session(|s| s.canvas_disp.0).unwrap_or(640.0))
                        })
                        .h(move || {
                            let _ = ui_sig.editor_tick.get();
                            px(with_session(|s| s.canvas_disp.1).unwrap_or(400.0))
                        })
                        .border_1()
                        .border_color(move || theme().border)
                        .bg(rgb(0x0f172a))
                        .on_press_down(move |ev: &PressEvent| {
                            with_session_mut(|sess| {
                                let pt = to_img_point(sess, ev.position.x.0, ev.position.y.0);
                                sess.dragging = true;
                                sess.editor.press(
                                    pt,
                                    Modifiers {
                                        shift: ev.modifiers.shift,
                                        control: ev.modifiers.ctrl,
                                        alt: ev.modifiers.alt,
                                    },
                                );
                            });
                            re_render(&c_down);
                        })
                        .on_mouse_move(move |ev: &MouseEvent| {
                            let changed = with_session_mut(|sess| {
                                if !sess.dragging {
                                    return false;
                                }
                                let pt = to_img_point(sess, ev.position.x.0, ev.position.y.0);
                                sess.editor
                                    .drag(
                                        pt,
                                        Modifiers {
                                            shift: ev.modifiers.shift,
                                            control: ev.modifiers.ctrl,
                                            alt: ev.modifiers.alt,
                                        },
                                    )
                                    .any()
                            })
                            .unwrap_or(false);
                            if changed {
                                re_render(&c_move);
                            }
                        })
                        .on_mouse_up(move |ev: &MouseEvent| {
                            with_session_mut(|sess| {
                                sess.dragging = false;
                                let pt = to_img_point(sess, ev.position.x.0, ev.position.y.0);
                                sess.editor.release(
                                    pt,
                                    Modifiers {
                                        shift: ev.modifiers.shift,
                                        control: ev.modifiers.ctrl,
                                        alt: ev.modifiers.alt,
                                    },
                                );
                            });
                            re_render(&c_up);
                        })
                        .child(when(
                            move || {
                                let _ = ui_sig.editor_tick.get();
                                with_session(|s| s.rendered_src.is_some()).unwrap_or(false)
                            },
                            move || {
                                let _ = ui_sig.editor_tick.get();
                                let src = with_session(|s| s.rendered_src.clone()).flatten().unwrap();
                                image(src).w_full().h_full().object_fit(ResizeMode::Contain)
                            },
                        ))
                }),
        )
        // Optional text annotation bar when user places Text tool
        .child(when(
            move || ui_sig.editor_text_open.get(),
            move || {
                let c_apply = ctrl_text_apply.clone();
                let c_cancel = ctrl_text_cancel.clone();
                view()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().card)
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(text("Annotation text:").text_xs().text_color(move || theme().foreground))
                    .child(
                        ui::styled_input(
                            move || ui_sig.editor_text_value.get(),
                            "Type text and click Apply...",
                            move |v| ui_sig.editor_text_value.set(v.to_string()),
                        )
                        .flex_1(),
                    )
                    .child(ui::primary_btn("Apply Text", move || {
                        let txt = ui_sig.editor_text_value.get_untracked();
                        with_session_mut(|sess| {
                            sess.editor.finish_text_edit(&txt, |a| match &a.kind {
                                sharex_annotate::Kind::Text { style, .. } => {
                                    sharex_render::text_natural_size(&txt, style, a.stroke_width)
                                }
                                _ => (120.0, 32.0),
                            });
                        });
                        ui_sig.editor_text_value.set(String::new());
                        re_render(&c_apply);
                    }))
                    .child(ui::secondary_btn("Cancel", move || {
                        with_session_mut(|sess| {
                            sess.editor.escape();
                        });
                        ui_sig.editor_text_value.set(String::new());
                        re_render(&c_cancel);
                    }))
            },
        ))
        // Status footer
        .child(
            view()
                .px_3()
                .py_1p5()
                .border_t_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .child(text(move || ui_sig.editor_status.get()).text_xs().text_color(move || theme().muted_foreground)),
        )
}

fn to_img_point(sess: &EditorSession, lx: f32, ly: f32) -> Point {
    let sx = sess.rendered_dims.0.max(1) as f32 / sess.canvas_disp.0.max(1.0);
    let sy = sess.rendered_dims.1.max(1) as f32 / sess.canvas_disp.1.max(1.0);
    Point::new(lx * sx, ly * sy)
}

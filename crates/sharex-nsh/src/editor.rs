//! Annotation Editor NSH window backed by `sharex-annotate` and `sharex-render` (Stage 3).
//!
//! The picture is two stacked layers. The bottom layer is an `image(..)` of the capture with every committed
//! annotation baked in by `sharex-render`; it is rebuilt and uploaded only when the committed document changes
//! (press on an existing shape, release, undo, redo, delete, crop, text commit), never per pointer move. The top layer is
//! an NSH `canvas(painter)` that draws the shape being drawn, moved or resized, the selection outline and the crop
//! rectangle live, in image coordinates scaled to the view. Export (Copy, Done & Save) flattens the whole document once
//! through `sharex-render`, so saved pixels are the renderer's, not the live preview's.

use crate::state::AppController;
use crate::tasks;
use crate::ui;
use image::RgbaImage;
use nsh_base::theme;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, FillRule, LineCap, LineJoin};
use nsh_core::{
    desktop::{WindowAttributes, WindowKind},
    element::{ImageSrc, desktop},
    prelude::*,
};
use sharex_annotate::{
    Annotation, ArrowStyle, Document, Editor, EditorOptions, EditorTool, Kind, Modifiers, Point, Rgba8,
};
use sharex_core::enums::{AfterCaptureTasks, HotkeyType};
use sharex_core::settings::TaskSettings;
use sharex_core::task_helpers::TaskMetadata;
use sharex_render::{EngineMeasure, Renderer};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;

struct EditorSession {
    editor: Editor,
    renderer: Renderer,
    /// The capture with the committed annotations baked in (everything except the live shape).
    base_src: ImageSrc,
    base_dims: (u32, u32),
    /// What `base_src` was baked from: the picture and the annotations it contains, in order.
    baked_image: Arc<RgbaImage>,
    baked: Vec<Annotation>,
    capture_ctx: Option<(TaskMetadata, TaskSettings)>,
    file_ctx: Option<PathBuf>,
    canvas_disp: (f32, f32),
    dragging: bool,
}

thread_local! {
    static EDITOR_SESSION: RefCell<Option<EditorSession>> = const { RefCell::new(None) };
    /// Bumped when only the canvas overlay needs to draw again (every pointer move); the base image is not touched.
    static OVERLAY_TICK: Cell<Option<Signal<u64>>> = const { Cell::new(None) };
}

/// Drops the session and the overlay signal together, so nothing bumps a signal of a window that is gone.
fn end_session() {
    EDITOR_SESSION.with(|cell| *cell.borrow_mut() = None);
    OVERLAY_TICK.with(|c| c.set(None));
}

fn bump_overlay() {
    if let Some(sig) = OVERLAY_TICK.with(Cell::get) {
        sig.update(|n| *n = n.wrapping_add(1));
    }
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
    let (src, dims) = bake_base(&mut renderer, &editor, false);

    let baked_image = editor.document.image.clone();
    EDITOR_SESSION.with(|cell| {
        *cell.borrow_mut() = Some(EditorSession {
            editor,
            renderer,
            base_src: src,
            base_dims: dims,
            baked_image,
            baked: Vec::new(),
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
    // Exact aspect ratio: the overlay and the pointer mapping assume the picture fills its box.
    ((fw * scale).max(1.0), (fh * scale).max(1.0))
}

/// Flattens the document without `skip` (the live shape) into an uploadable image.
fn bake_base(renderer: &mut Renderer, editor: &Editor, skip_live: bool) -> (ImageSrc, (u32, u32)) {
    let skip = if skip_live { editor.interacting_id() } else { None };
    let doc = Document {
        image: editor.document.image.clone(),
        annotations: editor.document.annotations.iter().filter(|a| Some(a.id) != skip).cloned().collect(),
    };
    let flat = renderer.flatten(&doc, &|a| editor.step_radius(a));
    let dims = flat.dimensions();
    (ImageSrc::rgba(dims.0, dims.1, flat.into_raw()), dims)
}

fn re_render(ctrl: &AppController) {
    let mut rebaked = false;
    let Some(summary) = with_session_mut(|sess| {
        let live = sess.editor.interacting_id();
        let committed = || sess.editor.document.annotations.iter().filter(|a| Some(a.id) != live);
        let unchanged = Arc::ptr_eq(&sess.baked_image, &sess.editor.document.image)
            && committed().count() == sess.baked.len()
            && committed().zip(&sess.baked).all(|(a, b)| a == b);
        if !unchanged {
            let (src, dims) = bake_base(&mut sess.renderer, &sess.editor, true);
            sess.base_src = src;
            sess.base_dims = dims;
            sess.canvas_disp = fit_canvas(dims.0, dims.1, 900.0, 580.0);
            sess.baked_image = sess.editor.document.image.clone();
            sess.baked = committed().cloned().collect();
            rebaked = true;
        }
        let dims = sess.base_dims;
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
        if rebaked {
            ui_sig.editor_tick.update(|n| *n = n.wrapping_add(1));
        }
    }
    bump_overlay();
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

    end_session();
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
    end_session();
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
    let overlay_tick = signal(0u64);
    OVERLAY_TICK.with(|c| c.set(Some(overlay_tick)));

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
                            let is_active = move || {
                                let _ = ui_sig.editor_tick.get();
                                with_session(|sess| {
                                    let c = sess.editor.options.border_color_for(sess.editor.tool);
                                    ((c.r as u32) << 16 | (c.g as u32) << 8 | (c.b as u32)) == hex
                                })
                                .unwrap_or(false)
                            };
                            nsh_base::button()
                                .selected(is_active)
                                .on_press(move || {
                                    with_session_mut(|sess| {
                                        let tool = sess.editor.tool;
                                        let col = Rgba8::rgb(hex);
                                        sess.editor.options.set_border_color_for(tool, col);
                                        sess.editor.options.set_text_color_for(tool, col);
                                    });
                                    re_render(&c_col);
                                })
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(99.0))
                                .border_2()
                                .border_color(move || if is_active() { theme().primary } else { theme().border })
                                .bg(rgb(hex))
                        }))
                        .child(view().w(px(12.0)))
                        .child(text("Size:").text_xs().text_color(move || theme().muted_foreground))
                        .child({
                            let c_th = ctrl.clone();
                            let c_th_end = ctrl.clone();
                            let current_th = move || {
                                let _ = ui_sig.editor_tick.get();
                                with_session(|sess| sess.editor.options.thickness_for(sess.editor.tool) as f64)
                                    .unwrap_or(4.0)
                            };
                            view()
                                .w(px(110.0))
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(ui::styled_slider(
                                    current_th,
                                    1.0,
                                    24.0,
                                    1.0,
                                    move |v| {
                                        let th = v.round().clamp(1.0, 24.0) as i32;
                                        with_session_mut(|sess| {
                                            let tool = sess.editor.tool;
                                            sess.editor.options.set_thickness_for(tool, th);
                                        });
                                        re_render(&c_th);
                                    },
                                    move |v| {
                                        let th = v.round().clamp(1.0, 24.0) as i32;
                                        with_session_mut(|sess| {
                                            let tool = sess.editor.tool;
                                            sess.editor.options.set_thickness_for(tool, th);
                                        });
                                        re_render(&c_th_end);
                                    },
                                ))
                                .child(
                                    text(move || format!("{}px", current_th().round() as i32))
                                        .w(px(30.0))
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme().foreground),
                                )
                        }),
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
                                        let c_up = ctrl;
                    // The border is on an unsized wrapper; the handlers, image and canvas live in a borderless view of
                    // exactly the display size, so the overlay and the pointer mapping share one box.
                    view().border_1().border_color(move || theme().border).bg(rgb(0x0f172a)).child(
                    view()
                        .w(move || {
                            let _ = ui_sig.editor_tick.get();
                            px(with_session(|s| s.canvas_disp.0).unwrap_or(640.0))
                        })
                        .h(move || {
                            let _ = ui_sig.editor_tick.get();
                            px(with_session(|s| s.canvas_disp.1).unwrap_or(400.0))
                        })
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
                            // Moves only redraw the canvas overlay; the base image is not rebuilt or re-uploaded.
                            if changed {
                                overlay_tick.update(|n| *n = n.wrapping_add(1));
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
                        // Base layer: the capture with committed annotations; its source only changes when re-baked.
                        .child(
                            image(move || {
                                let _ = ui_sig.editor_tick.get();
                                with_session(|s| s.base_src.clone()).expect("editor session")
                            })
                            .absolute()
                            .inset_0()
                            .object_fit(ResizeMode::Stretch),
                        )
                        // Top layer: the live shape, selection and crop rectangle, drawn by the canvas backend.
                        .child(
                            canvas(move || {
                                let _ = overlay_tick.get();
                                let _ = ui_sig.editor_tick.get();
                                with_session(overlay_painter).unwrap_or_default()
                            })
                            .absolute()
                            .inset_0()
                            .pointer_events(PointerEvents::None),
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

fn col(c: Rgba8) -> Hsla {
    rgba(u32::from_be_bytes([c.r, c.g, c.b, c.a])).into()
}

fn bounds_of_rect(r: sharex_annotate::Rect) -> Bounds<Points> {
    Bounds { origin: point(px(r.left), px(r.top)), size: size(px(r.width()), px(r.height())) }
}

/// Draws what is not in the baked base image, in image pixels scaled to the view: the shape being drawn, moved or
/// resized, the selection outline and the crop rectangle.
fn overlay_painter(sess: &EditorSession) -> Painter {
    let (w, h) = (sess.base_dims.0.max(1) as f32, sess.base_dims.1.max(1) as f32);
    let mut p = Painter::new().scale(sess.canvas_disp.0 / w, sess.canvas_disp.1 / h);
    let ed = &sess.editor;
    if let Some(a) = ed.interacting_id().and_then(|id| ed.document.find(id)) {
        p = paint_live(p, a, ed, w / sess.canvas_disp.0.max(1.0));
    }
    if let Some(a) = ed.selected() {
        let k = w / sess.canvas_disp.0.max(1.0);
        let r = ed.bounds_of(a).inflate(6.0 * k, 6.0 * k);
        p = p
            .save()
            .stroke_color(rgb(0x22d3ee))
            .line_width(1.5 * w / sess.canvas_disp.0.max(1.0))
            .begin_path()
            .rect(bounds_of_rect(r))
            .stroke()
            .restore();
    }
    if let Some(r) = ed.crop_rect() {
        p = p
            .save()
            .fill_color(rgba(0x00000099))
            .begin_path()
            .rect(Bounds { origin: point(px(0.0), px(0.0)), size: size(px(w), px(h)) })
            .rect(bounds_of_rect(r))
            .fill_with(FillRule::EvenOdd)
            .stroke_color(rgb(0xffffff))
            .line_width(1.5 * w / sess.canvas_disp.0.max(1.0))
            .begin_path()
            .rect(bounds_of_rect(r))
            .stroke()
            .restore();
    }
    p
}

/// A live preview of one annotation. Rectangles, ellipses, lines, arrows, freehand strokes, highlights and steps are
/// drawn as vectors; kinds that need pixels (blur, pixelate, magnify, spotlight, eraser) or font layout (text, balloons,
/// images, emoji) show a tinted outline of their bounds until the gesture ends and the renderer bakes them.
fn paint_live(mut p: Painter, a: &Annotation, ed: &Editor, k: f32) -> Painter {
    let stroke = col(a.stroke_color);
    let fill = col(a.fill_color);
    let width = a.stroke_width.max(1.0);
    let r = a.rect();
    p = p.save();
    if a.rotation != 0.0 {
        let c = ed.bounds_of(a).center();
        p = p.translate(c.x, c.y).rotate(a.rotation.to_radians()).translate(-c.x, -c.y);
    }
    p = p.stroke_color(stroke).fill_color(stroke).line_width(width).line_cap(LineCap::Round).line_join(LineJoin::Round);
    let dash = |p: Painter, style: sharex_annotate::BorderStyle| {
        let d: Vec<Points> = style.dash_pattern().iter().map(|m| px(m * width)).collect();
        p.line_dash(&d)
    };
    match &a.kind {
        Kind::Rectangle { corner_radius, border_style } => {
            p = dash(p, *border_style).begin_path().round_rect(bounds_of_rect(r), px(*corner_radius));
            if a.fill_color.a > 0 {
                p = p.fill_color(fill).fill().fill_color(stroke);
            }
            p = p.stroke();
        }
        Kind::Ellipse { border_style } => {
            let c = r.center();
            p = dash(p, *border_style).begin_path().ellipse(
                point(px(c.x), px(c.y)),
                size(px((r.width() * 0.5).max(0.1)), px((r.height() * 0.5).max(0.1))),
                Radians(0.0),
                Radians(0.0),
                Radians(std::f32::consts::TAU),
                false,
            );
            if a.fill_color.a > 0 {
                p = p.fill_color(fill).fill().fill_color(stroke);
            }
            p = p.stroke();
        }
        Kind::Line { border_style, curve } => {
            p = dash(p, *border_style).begin_path().move_to(a.start.x, a.start.y);
            p = if curve.activated {
                p.quadratic_curve_to(point(px(curve.point.x), px(curve.point.y)), point(px(a.end.x), px(a.end.y)))
            } else {
                p.line_to(a.end.x, a.end.y)
            };
            p = p.stroke();
        }
        Kind::Arrow { style, curve, .. } => {
            let (s, e) = (a.start, a.end);
            let from = if curve.activated { curve.point } else { s };
            let (dx, dy) = (e.x - from.x, e.y - from.y);
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            let (ux, uy) = (dx / len, dy / len);
            let head = (style.head_width_multiplier() * width * 2.0).min(len);
            let (bx, by) = (e.x - ux * head, e.y - uy * head);
            let wing = head * 0.45;
            p = p.begin_path().move_to(s.x, s.y);
            p = if curve.activated {
                p.quadratic_curve_to(point(px(curve.point.x), px(curve.point.y)), point(px(bx), px(by)))
            } else {
                p.line_to(bx, by)
            };
            p = p.stroke();
            if *style != ArrowStyle::Line {
                p = p
                    .begin_path()
                    .move_to(e.x, e.y)
                    .line_to(bx - uy * wing, by + ux * wing)
                    .line_to(bx + uy * wing, by - ux * wing)
                    .close_path()
                    .fill();
            }
        }
        Kind::Freehand { points, .. } => {
            if let Some((first, rest)) = points.split_first() {
                p = p.begin_path().move_to(first.x, first.y);
                for q in rest {
                    p = p.line_to(q.x, q.y);
                }
                p = p.stroke();
            }
        }
        Kind::Highlight => {
            // Multiply is applied only when baked; the preview is capped translucent so the content stays readable.
            let base = if a.fill_color.a > 0 { a.fill_color } else { a.stroke_color };
            let c = col(base.with_alpha(base.a.min(0x66)));
            p = p.fill_color(c).begin_path().rect(bounds_of_rect(r)).fill();
        }
        Kind::Step { number, step_type, text, .. } => {
            let radius = ed.step_radius(a).max(4.0);
            p = p.begin_path().arc(a.start.x, a.start.y, radius, 0.0, std::f32::consts::TAU);
            if a.fill_color.a > 0 {
                p = p.fill_color(fill).fill();
            }
            if a.stroke_color.a > 0 && a.stroke_width > 0.0 {
                p = p.stroke();
            }
            p = p
                .fill_color(col(text.color))
                .font(&format!("{}{}px sans-serif", if text.bold { "bold " } else { "" }, (text.font_size * 0.6).max(1.0)))
                .text_align(CanvasTextAlign::Center)
                .text_baseline(CanvasTextBaseline::Middle)
                .fill_text(&step_type.format(*number), a.start.x, a.start.y);
        }
        _ => {
            // Blur, pixelate and spotlight have a transparent stroke, so use a visible accent, sized in display pixels.
            let accent = if a.stroke_color.a > 0 { a.stroke_color } else { Rgba8::rgb(0x22d3ee) };
            p = p
                .fill_color(col(accent.with_alpha(0x33)))
                .stroke_color(col(accent))
                .line_width(2.0 * k)
                .line_dash(&[px(6.0 * k), px(4.0 * k)])
                .begin_path()
                .rect(bounds_of_rect(ed.bounds_of(a)))
                .fill()
                .stroke();
        }
    }
    p.restore()
}

fn to_img_point(sess: &EditorSession, lx: f32, ly: f32) -> Point {
    let sx = sess.base_dims.0.max(1) as f32 / sess.canvas_disp.0.max(1.0);
    let sy = sess.base_dims.1.max(1) as f32 / sess.canvas_disp.1.max(1.0);
    Point::new(lx * sx, ly * sy)
}

#[cfg(test)]
mod tests {
    use super::fit_canvas;

    #[test]
    fn canvas_box_keeps_the_picture_aspect_ratio() {
        let (w, h) = fit_canvas(3840, 2160, 900.0, 580.0);
        assert!((w / h - 3840.0 / 2160.0).abs() < 1e-3);
        let (w, h) = fit_canvas(100, 20, 900.0, 580.0);
        assert_eq!((w, h), (100.0, 20.0));
    }
}

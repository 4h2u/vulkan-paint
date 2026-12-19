//! Scribble colorization dialog. Strokes stay off the document until Apply.

use vpaint_core::{Rgba8, Surface, scribble::{ScribbleParams, propagate, stamp_mark}};

use crate::app::EditorApp;

impl EditorApp {
    pub(crate) fn open_scribble_dialog(&mut self) {
        if self.active_is_group() {
            self.status = "Scribble colorization needs a bitmap layer.".to_owned();
            return;
        }
        let width = self.doc.width();
        let height = self.doc.height();
        self.scribble_marks = Some(Surface::new(width, height, Rgba8::TRANSPARENT));
        self.scribble_preview = None;
        self.show_scribble_dialog = true;
    }

    pub(crate) fn show_scribble_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_scribble_dialog {
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut preview = false;
        let mut clear = false;
        let mut painted = None;
        egui::Window::new("Scribble colorization")
            .id(egui::Id::new("vpaint_scribble_dialog"))
            .collapsible(false)
            .resizable(true)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label("Paint colored strokes on the preview. The layer changes only on Apply.");
                ui.label("Luminance and alpha stay. Offline solver, no network.");
                if ui
                    .add(egui::Slider::new(&mut self.scribble_iterations, 1..=48).text("Iterations"))
                    .changed()
                {
                    self.scribble_preview = None;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.scribble_strength, 0.0..=1.0)
                            .text("Chroma blend")
                            .fixed_decimals(2),
                    )
                    .changed()
                {
                    self.scribble_preview = None;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.scribble_sigma, 0.01..=0.5)
                            .text("Edge strength")
                            .fixed_decimals(2),
                    )
                    .on_hover_text("Lower values stop color at luminance edges.")
                    .changed()
                {
                    self.scribble_preview = None;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.scribble_guard, 0.0..=1.0)
                            .text("Neutral guard")
                            .fixed_decimals(2),
                    )
                    .on_hover_text("Pixels the strokes never reach keep their original chroma.")
                    .changed()
                {
                    self.scribble_preview = None;
                }
                ui.label("Stroke color is the primary color. Drag on the preview.");
                let source = self.doc.active_layer().surface.clone();
                let marks = self
                    .scribble_marks
                    .clone()
                    .unwrap_or_else(|| Surface::new(source.width(), source.height(), Rgba8::TRANSPARENT));
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width().max(280.0), 180.0),
                    egui::Sense::click_and_drag(),
                );
                paint_scribble_preview(ui.painter(), rect, &source, &marks, self.scribble_preview.as_ref());
                if response.dragged() || response.clicked() {
                    if let Some(pointer) = response.interact_pointer_pos() {
                        let x = ((pointer.x - rect.left()) / rect.width() * source.width() as f32) as i32;
                        let y = ((pointer.y - rect.top()) / rect.height() * source.height() as f32) as i32;
                        painted = Some((x, y));
                    }
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Preview").clicked() {
                        preview = true;
                    }
                    if crate::theme::button(ui, "Clear strokes").clicked() {
                        clear = true;
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
            });
        if let Some((x, y)) = painted {
            if let Some(marks) = self.scribble_marks.as_mut() {
                stamp_mark(marks, x, y, 2, self.color);
                self.scribble_preview = None;
            }
        }
        if clear {
            if let Some(marks) = self.scribble_marks.as_mut() {
                *marks = Surface::new(marks.width(), marks.height(), Rgba8::TRANSPARENT);
            }
            self.scribble_preview = None;
        }
        if preview {
            self.refresh_scribble_preview();
        }
        if apply {
            self.apply_scribble_colorization();
            self.show_scribble_dialog = false;
            self.scribble_marks = None;
            self.scribble_preview = None;
        } else if cancel || !open {
            self.show_scribble_dialog = false;
            self.scribble_marks = None;
            self.scribble_preview = None;
        }
    }

    fn scribble_params(&self) -> ScribbleParams {
        ScribbleParams {
            iterations: self.scribble_iterations,
            strength: self.scribble_strength,
            sigma: self.scribble_sigma,
            neutral_guard: self.scribble_guard,
        }
        .sanitized()
    }

    fn refresh_scribble_preview(&mut self) {
        let Some(marks) = self.scribble_marks.clone() else {
            return;
        };
        let source = self.doc.active_layer().surface.clone();
        self.scribble_preview = Some(propagate(&source, &marks, None, self.scribble_params()));
    }

    fn apply_scribble_colorization(&mut self) {
        let Some(marks) = self.scribble_marks.clone() else {
            return;
        };
        if self.active_is_group() {
            self.status = "Scribble colorization needs a bitmap layer.".to_owned();
            return;
        }
        let source = self.doc.active_layer().surface.clone();
        let selection = self.doc.selection().map(|selection| selection.mask().to_vec());
        let output = propagate(
            &source,
            &marks,
            selection.as_deref(),
            self.scribble_params(),
        );
        if output.pixels() == source.pixels() {
            self.status = "Scribble colorization: no change.".to_owned();
            return;
        }
        self.record_before_labeled("Scribble colorization");
        self.doc.active_layer_mut().surface = output;
        self.dirty = true;
        self.gpu_dirty = true;
        self.error = None;
        self.status = "Scribble colorization applied".to_owned();
    }
}

fn paint_scribble_preview(
    painter: &egui::Painter,
    rect: egui::Rect,
    source: &Surface,
    marks: &Surface,
    preview: Option<&Surface>,
) {
    painter.rect_filled(rect, 2.0, egui::Color32::from_rgb(32, 32, 36));
    let shown = preview.unwrap_or(source);
    let step_x = rect.width() / shown.width().max(1) as f32;
    let step_y = rect.height() / shown.height().max(1) as f32;
    let step = step_x.min(step_y).max(1.0);
    for y in 0..shown.height() {
        for x in 0..shown.width() {
            let pixel = shown.pixels()[(y * shown.width() + x) as usize];
            let mark = marks.pixels().get((y * marks.width() + x) as usize).copied();
            let color = if preview.is_none() && mark.is_some_and(|mark| mark.a > 0) {
                mark.unwrap()
            } else {
                pixel
            };
            let pos = egui::pos2(rect.left() + x as f32 * step, rect.top() + y as f32 * step);
            painter.rect_filled(
                egui::Rect::from_min_size(pos, egui::vec2(step, step)),
                0.0,
                egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a.max(1)),
            );
        }
    }
}

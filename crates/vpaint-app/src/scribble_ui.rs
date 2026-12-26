//! Scribble colorization dialog. Strokes stay off the document until Apply.

use vpaint_core::{
    Rgba8, Surface,
    scribble::{ScribbleParams, propagate, stamp_mark},
};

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
        self.scribble_session = self.active_session;
        self.scribble_layer = self.doc.active_layer().id;
        self.show_scribble_dialog = true;
    }

    pub(crate) fn discard_scribble(&mut self) {
        self.show_scribble_dialog = false;
        self.scribble_marks = None;
        self.scribble_preview = None;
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
                crate::theme::note_slider(ui.ctx());
                if ui
                    .add(
                        egui::Slider::new(&mut self.scribble_iterations, 1..=48).text("Iterations"),
                    )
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
                let marks = self.scribble_marks.clone().unwrap_or_else(|| {
                    Surface::new(source.width(), source.height(), Rgba8::TRANSPARENT)
                });
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width().max(280.0), 180.0),
                    egui::Sense::click_and_drag(),
                );
                paint_scribble_preview(
                    ui.painter(),
                    rect,
                    &source,
                    &marks,
                    self.scribble_preview.as_ref(),
                );
                if response.dragged() || response.clicked() {
                    if let Some(pointer) = response.interact_pointer_pos() {
                        let x = ((pointer.x - rect.left()) / rect.width() * source.width() as f32)
                            as i32;
                        let y = ((pointer.y - rect.top()) / rect.height() * source.height() as f32)
                            as i32;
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
        if !self.scribble_target_current() {
            self.status =
                "Scribble colorization discarded: the document or layer changed.".to_owned();
            self.discard_scribble();
            return;
        }
        let source = downsample_surface(&self.doc.active_layer().surface, 256);
        let marks = downsample_surface(&marks, 256);
        self.scribble_preview = Some(propagate(&source, &marks, None, self.scribble_params()));
    }

    fn scribble_target_current(&self) -> bool {
        scribble_target_matches(
            self.scribble_session,
            self.scribble_layer,
            self.active_session,
            self.doc.active_layer().id,
        )
    }

    fn apply_scribble_colorization(&mut self) {
        let Some(marks) = self.scribble_marks.clone() else {
            return;
        };
        if !self.scribble_target_current() || self.active_is_group() {
            self.status =
                "Scribble colorization discarded: the document or layer changed.".to_owned();
            return;
        }
        let source = self.doc.active_layer().surface.clone();
        let selection = self
            .doc
            .selection()
            .map(|selection| selection.mask().to_vec());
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

pub(crate) fn scribble_target_matches(
    captured_session: usize,
    captured_layer: u64,
    current_session: usize,
    current_layer: u64,
) -> bool {
    captured_session == current_session && captured_layer == current_layer
}

/// Grid that fits `src` inside `box_w`×`box_h` without a 1 px minimum cell.
pub(crate) fn preview_grid(src_w: u32, src_h: u32, box_w: f32, box_h: f32) -> (u32, u32) {
    let src_w = src_w.max(1) as f32;
    let src_h = src_h.max(1) as f32;
    let box_w = box_w.max(1.0);
    let box_h = box_h.max(1.0);
    let scale = (box_w / src_w).min(box_h / src_h).min(1.0);
    let cols = (src_w * scale).floor().clamp(1.0, box_w) as u32;
    let rows = (src_h * scale).floor().clamp(1.0, box_h) as u32;
    (cols.min(160), rows.min(90))
}

fn downsample_surface(surface: &Surface, max_edge: u32) -> Surface {
    let width = surface.width().max(1);
    let height = surface.height().max(1);
    let scale = (max_edge as f32 / width as f32)
        .min(max_edge as f32 / height as f32)
        .min(1.0);
    let next_w = ((width as f32) * scale).round().max(1.0) as u32;
    let next_h = ((height as f32) * scale).round().max(1.0) as u32;
    if next_w == width && next_h == height {
        return surface.clone();
    }
    surface.resampled(
        next_w,
        next_h,
        vpaint_core::surface::ResampleFilter::Nearest,
    )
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
    let (cols, rows) = preview_grid(shown.width(), shown.height(), rect.width(), rect.height());
    let cell_w = rect.width() / cols as f32;
    let cell_h = rect.height() / rows as f32;
    for row in 0..rows {
        for col in 0..cols {
            let x = ((col as f32 + 0.5) / cols as f32 * shown.width() as f32) as u32;
            let y = ((row as f32 + 0.5) / rows as f32 * shown.height() as f32) as u32;
            let x = x.min(shown.width().saturating_sub(1));
            let y = y.min(shown.height().saturating_sub(1));
            let pixel = shown.pixels()[(y * shown.width() + x) as usize];
            let mark = if preview.is_none() {
                let mx = ((col as f32 + 0.5) / cols as f32 * marks.width() as f32) as u32;
                let my = ((row as f32 + 0.5) / rows as f32 * marks.height() as f32) as u32;
                let mx = mx.min(marks.width().saturating_sub(1));
                let my = my.min(marks.height().saturating_sub(1));
                marks
                    .pixels()
                    .get((my * marks.width() + mx) as usize)
                    .copied()
            } else {
                None
            };
            let color = mark.filter(|mark| mark.a > 0).unwrap_or(pixel);
            let pos = egui::pos2(
                rect.left() + col as f32 * cell_w,
                rect.top() + row as f32 * cell_h,
            );
            painter.rect_filled(
                egui::Rect::from_min_size(pos, egui::vec2(cell_w + 0.5, cell_h + 0.5)),
                0.0,
                egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a.max(1)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_grid_fits_a_large_image_inside_the_box() {
        let (cols, rows) = preview_grid(1920, 1080, 420.0, 180.0);
        assert!(cols >= 1 && rows >= 1);
        assert!(cols as f32 <= 420.0);
        assert!(rows as f32 <= 180.0);
        assert!(cols <= 160 && rows <= 90);
        assert!(cols * rows < 1920 * 1080 / 10);
    }

    #[test]
    fn scribble_apply_rejects_a_changed_session_or_layer() {
        assert!(scribble_target_matches(1, 7, 1, 7));
        assert!(!scribble_target_matches(1, 7, 2, 7));
        assert!(!scribble_target_matches(1, 7, 1, 8));
    }
}

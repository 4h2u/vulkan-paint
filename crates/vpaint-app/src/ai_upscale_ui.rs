//! AI Upscale dialog. Pixel math is Anime4K Mode A (CNN-S) in `vpaint-core`;
//! the GPU path runs on the existing wgpu device and falls back to that CPU
//! reference. The dialog does not download weights.

use vpaint_core::{AiUpscaleScope, AiUpscaleSpec, Surface, ai_upscale_output_size};

use crate::app::EditorApp;

#[derive(Clone)]
pub(crate) struct AiUpscaleDialogState {
    pub(crate) factor: u32,
    pub(crate) scope: AiUpscaleScope,
    preview: Option<egui::TextureHandle>,
    preview_key: u64,
}

impl Default for AiUpscaleDialogState {
    fn default() -> Self {
        Self {
            factor: 2,
            scope: AiUpscaleScope::Document,
            preview: None,
            preview_key: 0,
        }
    }
}

impl AiUpscaleDialogState {
    pub(crate) fn spec(&self) -> AiUpscaleSpec {
        AiUpscaleSpec {
            factor: self.factor,
            scope: self.scope,
        }
        .sanitized()
    }
}

/// Target size text for the dialog, or the core error string when 2×/4× would
/// exceed the document limit.
pub(crate) fn target_label(width: u32, height: u32, factor: u32) -> Result<String, String> {
    match ai_upscale_output_size(width, height, factor) {
        Ok((out_w, out_h)) => Ok(format!("{width}×{height} → {out_w}×{out_h}")),
        Err(err) => Err(err.to_string()),
    }
}

impl EditorApp {
    pub(crate) fn open_ai_upscale_dialog(&mut self) {
        self.ai_upscale_state.preview = None;
        self.ai_upscale_state.preview_key = 0;
        self.show_ai_upscale_dialog = true;
    }

    /// Applies Anime4K 2×/4×. One history step, only after a successful resize.
    /// GPU failure falls back to the CPU reference and is reported, not hidden.
    pub(crate) fn apply_ai_upscale(&mut self, spec: AiUpscaleSpec) {
        let spec = spec.sanitized();
        if let Err(err) = ai_upscale_output_size(self.doc.width(), self.doc.height(), spec.factor) {
            self.error = Some(err.to_string());
            self.status = err.to_string();
            return;
        }
        let before = self.doc.snapshot();
        let mut working = self.doc.clone();
        let mut gpu_note = None;
        let result = {
            let gpu = &mut self.gpu;
            working.ai_upscale_with(spec, |surface, factor| {
                match gpu.apply_ai_upscale(surface, factor) {
                    Some(Ok(out)) => Ok(out),
                    Some(Err(message)) => {
                        gpu_note = Some(message);
                        vpaint_core::upscale_surface(surface, factor)
                    }
                    None => vpaint_core::upscale_surface(surface, factor),
                }
            })
        };
        match result {
            Ok(report) => {
                self.history.begin_transition_labeled(before, spec.label());
                self.doc = working;
                self.dirty = true;
                self.gpu_dirty = true;
                self.fit_pending = true;
                self.clear_partial_upload();
                self.error = gpu_note
                    .as_ref()
                    .map(|message| format!("{message} (used CPU fallback)"));
                let selection = report
                    .selection_bounds
                    .map(|rect| format!(", selection {}×{}", rect.width, rect.height))
                    .unwrap_or_default();
                let fallback = if gpu_note.is_some() {
                    " CPU fallback."
                } else if self.gpu.is_gpu() {
                    ""
                } else {
                    " CPU (no GPU device)."
                };
                self.status = format!(
                    "{} applied: {}×{} → {}×{} ({}){selection}.{fallback}",
                    spec.label(),
                    report.input_width,
                    report.input_height,
                    report.output_width,
                    report.output_height,
                    report.scope.label(),
                );
            }
            Err(err) => {
                self.error = Some(err.to_string());
                self.status = err.to_string();
            }
        }
    }

    pub(crate) fn ai_upscale_dialog(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let width = self.doc.width();
        let height = self.doc.height();
        let factor = self.ai_upscale_state.factor;
        let target = target_label(width, height, factor);
        let group_blocked = self.ai_upscale_state.scope == AiUpscaleScope::ActiveLayer
            && self.doc.active_layer().is_group();
        let empty_selection = self
            .doc
            .selection()
            .is_some_and(|selection| selection.bounds().is_none());
        egui::Window::new("AI Upscale")
            .id(egui::Id::new("vpaint_ai_upscale_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label("Anime4K Mode A (CNN-S), line-art upscale. No model download.");
                ui.label("MIT, Copyright (c) 2019-2021 bloc97.");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Scale:");
                    ui.radio_value(&mut self.ai_upscale_state.factor, 2, "2×");
                    ui.radio_value(&mut self.ai_upscale_state.factor, 4, "4×");
                });
                ui.horizontal(|ui| {
                    ui.label("Apply to:");
                    ui.radio_value(
                        &mut self.ai_upscale_state.scope,
                        AiUpscaleScope::Document,
                        "Document",
                    );
                    ui.radio_value(
                        &mut self.ai_upscale_state.scope,
                        AiUpscaleScope::ActiveLayer,
                        "Active layer",
                    );
                });
                match &target {
                    Ok(text) => ui.label(text),
                    Err(err) => ui.colored_label(egui::Color32::from_rgb(200, 80, 60), err),
                };
                if let Some(bounds) = self.doc.selection().and_then(|sel| sel.bounds()) {
                    ui.label(format!(
                        "Selection {}×{} at ({}, {}) is upscaled; the rest stays bilinear.",
                        bounds.width, bounds.height, bounds.x, bounds.y
                    ));
                } else if self.doc.selection().is_some() {
                    ui.colored_label(
                        egui::Color32::from_rgb(200, 80, 60),
                        "The selection is empty.",
                    );
                } else {
                    ui.label("No selection: the whole target is upscaled.");
                }
                if group_blocked {
                    ui.colored_label(
                        egui::Color32::from_rgb(200, 80, 60),
                        "Active layer is a group. Pick a bitmap layer, or upscale the document.",
                    );
                }
                ui.label("Alpha is bilinear-resampled and not recolored. Undo restores the size.");
                self.show_ai_preview(ui, ctx);
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    let can_apply = target.is_ok() && !group_blocked && !empty_selection;
                    if ui
                        .add_enabled(can_apply, crate::theme::CornerButton::new("Apply"))
                        .clicked()
                    {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            let spec = self.ai_upscale_state.spec();
            self.show_ai_upscale_dialog = false;
            self.ai_upscale_state.preview = None;
            self.apply_ai_upscale(spec);
        } else if cancel || !open {
            self.show_ai_upscale_dialog = false;
            self.ai_upscale_state.preview = None;
        }
    }

    fn show_ai_preview(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let factor = if self.ai_upscale_state.factor == 4 {
            4
        } else {
            2
        };
        let focus = self.doc.selection().and_then(|sel| sel.bounds());
        let source =
            vpaint_core::ai_upscale::preview_source(&self.doc.active_layer().surface, focus, 48);
        let key = preview_key(&source, factor, focus);
        if self.ai_upscale_state.preview_key != key || self.ai_upscale_state.preview.is_none() {
            match vpaint_core::upscale_surface(&source, factor) {
                Ok(preview) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [preview.width() as usize, preview.height() as usize],
                        preview.as_bytes(),
                    );
                    self.ai_upscale_state.preview = Some(ctx.load_texture(
                        "vpaint-ai-upscale-preview",
                        image,
                        egui::TextureOptions::NEAREST,
                    ));
                    self.ai_upscale_state.preview_key = key;
                }
                Err(err) => {
                    ui.colored_label(egui::Color32::from_rgb(200, 80, 60), err.to_string());
                    return;
                }
            }
        }
        if let Some(texture) = &self.ai_upscale_state.preview {
            ui.add_space(4.0);
            ui.label(format!(
                "Preview {}×{} of a {}×{} crop (nearest display).",
                texture.size()[0],
                texture.size()[1],
                source.width(),
                source.height()
            ));
            ui.image((texture.id(), texture.size_vec2()));
        }
    }
}

fn preview_key(source: &Surface, factor: u32, focus: Option<vpaint_core::Rect>) -> u64 {
    let mut key = u64::from(source.width()).wrapping_mul(0x9E37)
        ^ u64::from(source.height()).wrapping_mul(0x85EB)
        ^ u64::from(factor) << 48;
    if let Some(rect) = focus {
        key ^= (rect.x as u64) << 16 ^ (rect.y as u64) << 32 ^ u64::from(rect.width);
    }
    for (i, px) in source.pixels().iter().take(8).enumerate() {
        key ^= u64::from(px.r) << (i * 8);
        key = key.wrapping_mul(0x100000001B3);
        key ^= u64::from(px.a);
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_label_states_size_and_the_limit_error() {
        assert_eq!(target_label(3, 5, 2).unwrap(), "3×5 → 6×10");
        assert_eq!(target_label(3, 5, 4).unwrap(), "3×5 → 12×20");
        let err = target_label(10_000, 10_000, 2).unwrap_err();
        assert!(err.contains("16384"), "{err}");
        assert!(err.contains("AI Upscale"), "{err}");
    }

    #[test]
    fn dialog_spec_sanitizes_unknown_factors_to_2x() {
        let mut state = AiUpscaleDialogState {
            factor: 9,
            scope: AiUpscaleScope::ActiveLayer,
            ..AiUpscaleDialogState::default()
        };
        assert_eq!(state.spec().factor, 2);
        assert_eq!(state.spec().label(), "AI Upscale 2×");
        state.factor = 4;
        assert_eq!(state.spec().label(), "AI Upscale 4×");
    }
}

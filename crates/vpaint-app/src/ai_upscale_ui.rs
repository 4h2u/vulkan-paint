//! AI Upscale dialog. Pixel math is Anime4K Mode A (CNN-S) in `vpaint-core`;
//! the GPU path runs on the existing wgpu device and falls back to that CPU
//! reference. The dialog does not download weights.

use vpaint_core::{
    AiPayload, AiUpscaleScope, AiUpscaleSpec, CacheKey, JobId, JobPhase, JobState, StageClock,
    Surface, ai_upscale_output_size,
};

use crate::app::EditorApp;

#[derive(Clone)]
pub(crate) struct AiUpscaleDialogState {
    pub(crate) factor: u32,
    pub(crate) scope: AiUpscaleScope,
    preview: Option<egui::TextureHandle>,
    preview_key: u64,
    preview_job: Option<JobId>,
    preview_cache_key: Option<CacheKey>,
}

impl Default for AiUpscaleDialogState {
    fn default() -> Self {
        Self {
            factor: 2,
            scope: AiUpscaleScope::Document,
            preview: None,
            preview_key: 0,
            preview_job: None,
            preview_cache_key: None,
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
        self.ai_upscale_state.preview_job = None;
        self.ai_upscale_state.preview_cache_key = None;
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
        let mut clock = StageClock::start();
        clock.mark("snapshot");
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
        clock.mark(if gpu_note.is_some() || !self.gpu.is_gpu() {
            "cpu-fallback"
        } else {
            "shader"
        });
        let stages = clock.finish();
        let inline = match &result {
            Ok(_) => Ok(()),
            Err(err) => Err(err.to_string()),
        };
        let _job = self
            .ai_jobs
            .record_inline("ai-upscale", JobPhase::Final, stages, inline);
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
        let width = self.doc.width();
        let height = self.doc.height();
        let mut reset = false;
        let (apply, close) = crate::effects::effect_dialog_frame(
            ctx,
            "AI Upscale",
            "vpaint_ai_upscale_dialog",
            |ui| {
                if self.ai_upscale_state.scope == AiUpscaleScope::ActiveLayer {
                    self.effect_layer_caption(ui);
                } else {
                    ui.label("Target: whole document (all bitmap layers).");
                    if self.doc.selection().is_some() {
                        ui.label("Selection active: only the selection is upscaled.");
                    } else {
                        ui.label("Without a selection the whole document is upscaled.");
                    }
                }
                ui.separator();
                ui.label("Anime4K Mode A (CNN-S), line-art upscale. No model download.");
                ui.label("MIT, Copyright (c) 2019-2021 bloc97.");
                ui.horizontal(|ui| {
                    ui.label("Scale:");
                    crate::theme::selectable_value(ui, &mut self.ai_upscale_state.factor, 2, "2×");
                    crate::theme::selectable_value(ui, &mut self.ai_upscale_state.factor, 4, "4×");
                });
                ui.horizontal(|ui| {
                    ui.label("Apply to:");
                    crate::theme::selectable_value(
                        ui,
                        &mut self.ai_upscale_state.scope,
                        AiUpscaleScope::Document,
                        "Document",
                    );
                    crate::theme::selectable_value(
                        ui,
                        &mut self.ai_upscale_state.scope,
                        AiUpscaleScope::ActiveLayer,
                        "Active layer",
                    );
                });
                let factor = self.ai_upscale_state.factor;
                let target = target_label(width, height, factor);
                let group_blocked = self.ai_upscale_state.scope == AiUpscaleScope::ActiveLayer
                    && self.doc.active_layer().is_group();
                let empty_selection = self
                    .doc
                    .selection()
                    .is_some_and(|selection| selection.bounds().is_none());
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
                }
                if group_blocked {
                    ui.colored_label(
                        egui::Color32::from_rgb(200, 80, 60),
                        "Active layer is a group. Pick a bitmap layer, or upscale the document.",
                    );
                }
                ui.label("Alpha is bilinear-resampled and not recolored. Undo restores the size.");
                self.show_ai_preview(ui, ctx);
                let can_apply = target.is_ok() && !group_blocked && !empty_selection;
                match crate::effects::effect_dialog_buttons_with_apply(ui, can_apply) {
                    crate::effects::EffectDialogClick::Reset => {
                        reset = true;
                        (false, false)
                    }
                    crate::effects::EffectDialogClick::Apply => (true, false),
                    crate::effects::EffectDialogClick::Cancel => (false, true),
                    crate::effects::EffectDialogClick::None => (false, false),
                }
            },
        );
        if reset {
            self.ai_upscale_state.factor = 2;
            self.ai_upscale_state.scope = AiUpscaleScope::Document;
            self.ai_upscale_state.preview = None;
            self.ai_upscale_state.preview_key = 0;
            self.ai_upscale_state.preview_cache_key = None;
            if let Some(id) = self.ai_upscale_state.preview_job.take() {
                self.ai_jobs.cancel(id);
            }
        }
        if apply {
            let spec = self.ai_upscale_state.spec();
            self.show_ai_upscale_dialog = false;
            self.ai_upscale_state.preview = None;
            if let Some(id) = self.ai_upscale_state.preview_job.take() {
                self.ai_jobs.cancel(id);
            }
            self.apply_ai_upscale(spec);
        } else if close {
            self.show_ai_upscale_dialog = false;
            self.ai_upscale_state.preview = None;
            if let Some(id) = self.ai_upscale_state.preview_job.take() {
                self.ai_jobs.cancel(id);
            }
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
        let key = upscale_cache_key(&source, factor, focus);
        self.ai_jobs.poll();
        let token = cache_token(&key);
        if self.ai_upscale_state.preview_key == token && self.ai_upscale_state.preview.is_some() {
            // Cached preview is already on the GPU texture. Do not rebuild it.
        } else if self.ai_preview_cache.get(&key).is_some() {
            if let Some(AiPayload::Surface(preview)) = self.ai_preview_cache.get(&key).cloned() {
                self.install_preview_texture(ctx, &preview, token);
            }
        } else if self.ai_upscale_state.preview_cache_key != Some(key) {
            if let Some(id) = self.ai_upscale_state.preview_job.take() {
                self.ai_jobs.cancel(id);
            }
            let job_source = source.clone();
            let id =
                self.ai_jobs
                    .submit("ai-upscale", JobPhase::Preview, move |cancel, progress| {
                        progress.store(10, std::sync::atomic::Ordering::Relaxed);
                        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        let preview = vpaint_core::upscale_surface(&job_source, factor)
                            .map_err(|err| err.to_string())?;
                        progress.store(100, std::sync::atomic::Ordering::Relaxed);
                        Ok(AiPayload::Surface(preview))
                    });
            self.ai_upscale_state.preview_job = Some(id);
            self.ai_upscale_state.preview_cache_key = Some(key);
            ctx.request_repaint();
        } else if let Some(id) = self.ai_upscale_state.preview_job {
            match self.ai_jobs.record(id).map(|record| record.state.clone()) {
                Some(JobState::Succeeded) => {
                    if let Some(AiPayload::Surface(preview)) = self.ai_jobs.take_payload(id) {
                        let bytes = preview.as_bytes().len() as u64;
                        self.install_preview_texture(ctx, &preview, token);
                        self.ai_preview_cache
                            .insert(key, AiPayload::Surface(preview), bytes);
                    }
                    self.ai_upscale_state.preview_job = None;
                }
                Some(JobState::Failed(err)) => {
                    ui.colored_label(egui::Color32::from_rgb(200, 80, 60), err);
                    self.ai_upscale_state.preview_job = None;
                    return;
                }
                Some(JobState::Cancelled) => {
                    self.ai_upscale_state.preview_job = None;
                }
                Some(JobState::Queued | JobState::Running { .. }) | None => {
                    ui.label("Computing preview…");
                    ctx.request_repaint();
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

    fn install_preview_texture(&mut self, ctx: &egui::Context, preview: &Surface, token: u64) {
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [preview.width() as usize, preview.height() as usize],
            preview.as_bytes(),
        );
        self.ai_upscale_state.preview = Some(ctx.load_texture(
            "vpaint-ai-upscale-preview",
            image,
            egui::TextureOptions::NEAREST,
        ));
        self.ai_upscale_state.preview_key = token;
    }
}

fn upscale_cache_key(source: &Surface, factor: u32, focus: Option<vpaint_core::Rect>) -> CacheKey {
    let mut layer_rev = u64::from(source.width()).wrapping_mul(0x9E37)
        ^ u64::from(source.height()).wrapping_mul(0x85EB);
    for (i, px) in source.pixels().iter().take(8).enumerate() {
        layer_rev ^= u64::from(px.r) << (i * 8);
        layer_rev = layer_rev.wrapping_mul(0x100000001B3);
        layer_rev ^= u64::from(px.a);
    }
    let selection_rev = focus
        .map(|rect| {
            (rect.x as u64) << 48
                ^ (rect.y as u64) << 32
                ^ u64::from(rect.width) << 16
                ^ u64::from(rect.height)
        })
        .unwrap_or(0);
    CacheKey {
        effect: CacheKey::effect_id("ai-upscale"),
        document_rev: u64::from(source.width()) << 32 | u64::from(source.height()),
        layer_rev,
        selection_rev,
        params: u64::from(factor),
        out_w: source.width().saturating_mul(factor),
        out_h: source.height().saturating_mul(factor),
        phase: JobPhase::Preview,
    }
}

fn cache_token(key: &CacheKey) -> u64 {
    key.layer_rev
        ^ key.selection_rev
        ^ key.params << 56
        ^ u64::from(key.out_w) << 32
        ^ u64::from(key.out_h)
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

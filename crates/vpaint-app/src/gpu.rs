//! Bridge between `vpaint-gpu` and egui/eframe.
//!
//! eframe provides the wgpu render state; here the `GpuEngine` is created and
//! the display texture is registered as a native egui texture, or updated when
//! the size changes. If GPU init fails, a CPU composite is shown as an egui
//! texture and the error is reported in the UI.

use std::sync::Arc;

use eframe::egui_wgpu::RenderState;
use vpaint_core::{Document, EffectSpec, Surface};
use vpaint_gpu::GpuEngine;

fn texture_options(smooth: bool) -> egui::TextureOptions {
    if smooth {
        egui::TextureOptions::LINEAR
    } else {
        egui::TextureOptions::NEAREST
    }
}

pub(crate) struct GpuBridge {
    /// Present once eframe has provided a wgpu render state.
    state: Option<RenderState>,
    /// Present once `GpuEngine::new` succeeded.
    engine: Option<GpuEngine>,
    /// egui-registered id of the GPU display texture.
    texture: Option<egui::TextureId>,
    /// Size of the last registered GPU display texture.
    texture_size: (u32, u32),
    /// CPU-fallback texture (used only when no GPU engine is running).
    cpu_texture: Option<egui::TextureHandle>,
    cpu_texture_options: egui::TextureOptions,
    display_active: bool,
    smooth: bool,
    /// Plain-text error for the status bar when the GPU is unusable.
    pub(crate) error: Option<String>,
    /// Backend/adapter description for the status bar.
    pub(crate) backend: String,
}

impl GpuBridge {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, doc: &Document) -> Self {
        let mut bridge = Self {
            state: None,
            engine: None,
            texture: None,
            texture_size: (0, 0),
            cpu_texture: None,
            cpu_texture_options: egui::TextureOptions::NEAREST,
            display_active: false,
            smooth: false,
            error: None,
            backend: "CPU fallback".to_owned(),
        };

        let Some(state) = cc.wgpu_render_state.clone() else {
            bridge.error = Some(
                "eframe did not provide a wgpu render state (renderer is not WGPU?); \
                 the canvas is using the CPU fallback."
                    .to_owned(),
            );
            return bridge;
        };

        let info = state.adapter.get_info();
        bridge.backend = format!(
            "{:?} · {} · {:?}",
            info.backend, info.name, info.device_type
        );
        if info.backend != wgpu::Backend::Vulkan {
            bridge.error = Some(format!(
                "wgpu is using {:?} instead of Vulkan; the Vulkan backend was expected \
                 (check WGPU_BACKEND / the driver).",
                info.backend
            ));
        }

        match GpuEngine::new(
            Arc::new(state.device.clone()),
            Arc::new(state.queue.clone()),
        ) {
            Ok(engine) => {
                bridge.engine = Some(engine);
                bridge.state = Some(state);
                // First composite plus registration, so the first frame
                // already has a texture.
                let _ = bridge.texture(&cc.egui_ctx, true, doc, None, None, false);
            }
            Err(err) => {
                bridge.error = Some(format!("GpuEngine::new failed: {err}"));
            }
        }
        bridge
    }

    /// Returns the egui texture id of the canvas.
    ///
    /// When `dirty == false` and the size is unchanged, the existing texture
    /// is returned without compositing again. If the document size changes,
    /// the registered native texture is replaced via `update_...`.
    pub(crate) fn texture(
        &mut self,
        ctx: &egui::Context,
        dirty: bool,
        doc: &Document,
        partial: Option<vpaint_gpu::PartialUpload>,
        display: Option<&Surface>,
        smooth: bool,
    ) -> Option<egui::TextureId> {
        let filter_changed = self.smooth != smooth;
        self.smooth = smooth;
        let dirty = dirty || filter_changed;
        self.cpu_texture_options = texture_options(smooth);
        if display.is_some() {
            self.display_active = true;
        } else if dirty {
            self.display_active = false;
        }
        if self.display_active {
            if !dirty && self.cpu_texture.is_some() {
                return self.cpu_texture.as_ref().map(|handle| handle.id());
            }
            if let Some(composite) = display {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [composite.width() as usize, composite.height() as usize],
                    composite.as_bytes(),
                );
                match &mut self.cpu_texture {
                    Some(handle) => handle.set(image, texture_options(smooth)),
                    None => {
                        self.cpu_texture = Some(ctx.load_texture(
                            "vpaint-softproof-cpu",
                            image,
                            texture_options(smooth),
                        ));
                    }
                }
            }
            return self.cpu_texture.as_ref().map(|handle| handle.id());
        }
        if let Some(state) = self.state.clone()
            && let Some(engine) = self.engine.as_mut()
        {
            let cached = self.texture.is_some() && self.texture_size == engine.size();
            if !dirty && cached {
                return self.texture;
            }
            let (size, id) = {
                let filter = if smooth {
                    wgpu::FilterMode::Linear
                } else {
                    wgpu::FilterMode::Nearest
                };
                // Composite first (may update the texture size),
                // then query size and view separately.
                engine.composite_with_partial(doc, partial);
                let size = engine.size();
                let view = engine.display_view();
                let id = match self.texture {
                    Some(existing) => {
                        state
                            .renderer
                            .write()
                            .update_egui_texture_from_wgpu_texture(
                                &state.device,
                                view,
                                filter,
                                existing,
                            );
                        existing
                    }
                    None => {
                        state
                            .renderer
                            .write()
                            .register_native_texture(&state.device, view, filter)
                    }
                };
                (size, id)
            };
            self.texture = Some(id);
            self.texture_size = size;
            return Some(id);
        }

        // CPU fallback: rebuild only when needed.
        if !dirty && self.cpu_texture.is_some() {
            return self.cpu_texture.as_ref().map(|handle| handle.id());
        }
        let composite = doc.composite();
        let size = [composite.width() as usize, composite.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, composite.as_bytes());
        match &mut self.cpu_texture {
            Some(handle) => handle.set(image, texture_options(smooth)),
            None => {
                self.cpu_texture =
                    Some(ctx.load_texture("vpaint-canvas-cpu", image, texture_options(smooth)));
            }
        }
        self.cpu_texture.as_ref().map(|handle| handle.id())
    }

    /// Forget GPU/CPU layer textures after a tab switch. Layer ids restart at
    /// 1 in every document, so a cache hit would paint the previous image.
    pub(crate) fn invalidate_document_cache(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            engine.invalidate_layer_cache();
        }
        self.cpu_texture = None;
        self.texture = None;
        self.texture_size = (0, 0);
    }

    /// `true` when compositing runs through Vulkan/wgpu.
    pub(crate) fn is_gpu(&self) -> bool {
        self.engine.is_some()
    }

    /// Adapter/backend description for the status bar.
    pub(crate) fn backend_info(&self) -> &str {
        &self.backend
    }

    /// Error text for the status bar when the GPU is unusable.
    pub(crate) fn error_message(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Applies a pointwise effect on the GPU.
    ///
    /// `None` means no GPU engine is running, so the caller must take the
    /// CPU path (`vpaint_core::apply_effect`). `Some(Err(msg))` is a real
    /// GPU error; the UI can then fall back to the CPU reference and
    /// show the message.
    pub(crate) fn apply_effect(
        &mut self,
        input: &Surface,
        spec: &EffectSpec,
    ) -> Option<Result<Surface, String>> {
        let engine = self.engine.as_mut()?;
        Some(
            engine
                .apply_effect(input, spec)
                .map_err(|err| format!("GPU effect \"{}\" failed: {err}", spec.label())),
        )
    }

    /// Anime4K 2×/4× on the eframe wgpu device.
    ///
    /// `None` means no GPU engine is running. `Some(Err)` is a real GPU error;
    /// the caller falls back to `vpaint_core::upscale_surface` and shows it.
    pub(crate) fn apply_ai_upscale(
        &mut self,
        input: &Surface,
        factor: u32,
    ) -> Option<Result<Surface, String>> {
        let engine = self.engine.as_mut()?;
        Some(
            engine
                .apply_ai_upscale(input, factor)
                .map_err(|err| format!("GPU AI Upscale failed: {err}")),
        )
    }

    pub(crate) fn apply_ai_restore(
        &mut self,
        input: &Surface,
        kind: vpaint_core::AiRestoreKind,
        strength: f32,
    ) -> Option<Result<Surface, String>> {
        let engine = self.engine.as_mut()?;
        Some(
            engine
                .apply_ai_restore(input, kind, strength)
                .map_err(|err| format!("GPU {} failed: {err}", kind.label())),
        )
    }
}

#[cfg(test)]
impl GpuBridge {
    /// CPU stub without a wgpu render state for app unit tests.
    pub(crate) fn test_stub() -> Self {
        Self {
            state: None,
            engine: None,
            texture: None,
            texture_size: (0, 0),
            cpu_texture: None,
            cpu_texture_options: egui::TextureOptions::NEAREST,
            display_active: false,
            smooth: false,
            error: None,
            backend: "Test (CPU-Stub)".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_selects_linear_and_off_preserves_nearest() {
        assert_eq!(texture_options(false), egui::TextureOptions::NEAREST);
        assert_eq!(texture_options(true), egui::TextureOptions::LINEAR);
    }

    #[test]
    fn cpu_fallback_texture_refilters_without_document_mutation() {
        let ctx = egui::Context::default();
        let doc = Document::new(2, 2);
        let before = doc.composite();
        let mut bridge = GpuBridge::test_stub();
        let nearest = bridge.texture(&ctx, true, &doc, None, None, false);
        assert!(bridge.cpu_texture.is_some());
        assert_eq!(bridge.cpu_texture_options, egui::TextureOptions::NEAREST);
        let smooth = bridge.texture(&ctx, false, &doc, None, None, true);
        assert_eq!(smooth, nearest, "the native texture id is retained");
        assert_eq!(bridge.cpu_texture_options, egui::TextureOptions::LINEAR);
        assert_eq!(doc.composite(), before);
        let off = bridge.texture(&ctx, false, &doc, None, None, false);
        assert_eq!(off, nearest);
        assert_eq!(bridge.cpu_texture_options, egui::TextureOptions::NEAREST);
    }
}

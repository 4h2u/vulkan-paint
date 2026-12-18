//! Brücke zwischen `vpaint-gpu` und egui/eframe.
//!
//! eframe liefert den wgpu-RenderState; hier wird der `GpuEngine` erzeugt und
//! die Display-Textur als native egui-Textur registriert bzw. bei
//! Größenänderung aktualisiert. Fällt die GPU-Initialisierung aus, wird eine
//! CPU-Komposition als egui-Textur angezeigt und der Fehler im UI gemeldet.

use std::sync::Arc;

use eframe::egui_wgpu::RenderState;
use vpaint_core::{Document, EffectSpec, Surface};
use vpaint_gpu::GpuEngine;

pub(crate) struct GpuBridge {
    /// Vorhanden, sobald eframe einen wgpu-RenderState geliefert hat.
    state: Option<RenderState>,
    /// Vorhanden, sobald `GpuEngine::new` erfolgreich war.
    engine: Option<GpuEngine>,
    /// Bei egui registrierte ID der GPU-Display-Textur.
    texture: Option<egui::TextureId>,
    /// Größe der zuletzt registrierten GPU-Display-Textur.
    texture_size: (u32, u32),
    /// CPU-Fallback-Textur (nur genutzt, wenn keine GPU-Engine läuft).
    cpu_texture: Option<egui::TextureHandle>,
    display_active: bool,
    /// Klartextfehler für die Statusbar, falls GPU nicht nutzbar ist.
    pub(crate) error: Option<String>,
    /// Backend-/Adapterbeschreibung für die Statusbar.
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
            display_active: false,
            error: None,
            backend: "CPU-Fallback".to_owned(),
        };

        let Some(state) = cc.wgpu_render_state.clone() else {
            bridge.error = Some(
                "eframe hat keinen wgpu-RenderState geliefert (Renderer nicht WGPU?); \
                 Canvas läuft im CPU-Fallback."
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
                "wgpu nutzt {:?} statt Vulkan; erwartet war der Vulkan-Backend \
                 (WGPU_BACKEND / Treiber prüfen).",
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
                // Erste Komposition + Registrierung, damit der erste Frame
                // bereits eine Textur hat.
                let _ = bridge.texture(&cc.egui_ctx, true, doc, None, None);
            }
            Err(err) => {
                bridge.error = Some(format!("GpuEngine::new fehlgeschlagen: {err}"));
            }
        }
        bridge
    }

    /// Liefert die egui-Textur-ID des Canvas.
    ///
    /// Bei `dirty == false` und unveränderter Größe wird die vorhandene Textur
    /// ohne erneute Komposition zurückgegeben. Ändert sich die Dokumentgröße,
    /// wird die registrierte native Textur per `update_...` ersetzt.
    pub(crate) fn texture(
        &mut self,
        ctx: &egui::Context,
        dirty: bool,
        doc: &Document,
        partial: Option<vpaint_gpu::PartialUpload>,
        display: Option<&Surface>,
    ) -> Option<egui::TextureId> {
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
                    Some(handle) => handle.set(image, egui::TextureOptions::NEAREST),
                    None => {
                        self.cpu_texture = Some(ctx.load_texture(
                            "vpaint-softproof-cpu",
                            image,
                            egui::TextureOptions::NEAREST,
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
                // Erst komponieren (aktualisiert ggf. die Texturgröße),
                // dann Größe und View getrennt abfragen.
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
                                wgpu::FilterMode::Linear,
                                existing,
                            );
                        existing
                    }
                    None => state.renderer.write().register_native_texture(
                        &state.device,
                        view,
                        wgpu::FilterMode::Linear,
                    ),
                };
                (size, id)
            };
            self.texture = Some(id);
            self.texture_size = size;
            return Some(id);
        }

        // CPU-Fallback: nur Neuaufbau, wenn nötig.
        if !dirty && self.cpu_texture.is_some() {
            return self.cpu_texture.as_ref().map(|handle| handle.id());
        }
        let composite = doc.composite();
        let size = [composite.width() as usize, composite.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, composite.as_bytes());
        match &mut self.cpu_texture {
            Some(handle) => handle.set(image, egui::TextureOptions::NEAREST),
            None => {
                self.cpu_texture = Some(ctx.load_texture(
                    "vpaint-canvas-cpu",
                    image,
                    egui::TextureOptions::NEAREST,
                ));
            }
        }
        self.cpu_texture.as_ref().map(|handle| handle.id())
    }

    /// `true`, wenn Komposition über Vulkan/wgpu läuft.
    pub(crate) fn is_gpu(&self) -> bool {
        self.engine.is_some()
    }

    /// Adapter-/Backendbeschreibung für die Statusbar.
    pub(crate) fn backend_info(&self) -> &str {
        &self.backend
    }

    /// Fehlertext für die Statusbar, falls die GPU nicht nutzbar ist.
    pub(crate) fn error_message(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Wendet einen punktweisen Effekt auf der GPU an.
    ///
    /// `None` bedeutet: es läuft keine GPU-Engine, der Aufrufer muss den
    /// CPU-Pfad (`vpaint_core::apply_effect`) nehmen. `Some(Err(msg))` ist ein
    /// echter GPU-Fehler; die UI kann dann auf die CPU-Referenz ausweichen und
    /// die Meldung anzeigen.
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
}

#[cfg(test)]
impl GpuBridge {
    /// CPU-Stub ohne wgpu-RenderState für App-Unit-Tests.
    pub(crate) fn test_stub() -> Self {
        Self {
            state: None,
            engine: None,
            texture: None,
            texture_size: (0, 0),
            cpu_texture: None,
            display_active: false,
            error: None,
            backend: "Test (CPU-Stub)".to_owned(),
        }
    }
}

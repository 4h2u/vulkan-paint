//! CPU preview for effects.
//!
//! The preview always works on a downscaled copy of the active
//! bitmap layer (bilinear, max 256 px), applies the CPU effect including
//! the selection mask and keeps the result as an egui `TextureHandle` in the cache.
//! It is therefore independent of the GPU path and can cause neither GPU errors nor
//! 0-size panics.

use eframe::egui;
use vpaint_core::{
    EffectSpec, Selection, Surface, apply_effect, apply_masked, geom::Point,
    surface::ResampleFilter,
};

/// Maximum edge length of the preview in pixels.
pub(crate) const MAX_PREVIEW_SIZE: u32 = 256;

/// Cheap signature of a surface (dimensions + sampled checksum).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceSignature {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) checksum: u64,
}

/// Cheap signature of a selection mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionSignature {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) checksum: u64,
}

fn sample_checksum(bytes: &[u8]) -> u64 {
    // FNV-1a over at most ~4096 sampled bytes (O(1) independent of the
    // image size, deterministic).
    let mut checksum = 0xcbf2_9ce4_8422_2325u64;
    let step = (bytes.len() / 4096).max(1);
    for (index, &byte) in bytes.iter().enumerate() {
        // Always include the first 4 KiB (small changes at the top left) and
        // sample the rest evenly -> O(1) relative to the image size.
        if index < 4096 || index % step == 0 {
            checksum ^= u64::from(byte);
            checksum = checksum.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    checksum ^ (bytes.len() as u64)
}

pub(crate) fn surface_signature(surface: &Surface) -> SurfaceSignature {
    SurfaceSignature {
        width: surface.width(),
        height: surface.height(),
        checksum: sample_checksum(surface.as_bytes()),
    }
}

pub(crate) fn selection_signature(selection: &Selection) -> SelectionSignature {
    SelectionSignature {
        width: selection.width(),
        height: selection.height(),
        checksum: sample_checksum(selection.mask()),
    }
}

/// Maximum edge length of a plugin preview. Plugins such as ASCII Wake need
/// more glyph detail than the 256 px built-in-effect preview.
pub(crate) const MAX_PLUGIN_PREVIEW_SIZE: u32 = 1280;

fn dimensions_with_max(width: u32, height: u32, max: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let longest = width.max(height);
    if longest <= max {
        return (width, height);
    }
    let scale = f64::from(max) / f64::from(longest);
    let scaled_width = (f64::from(width) * scale).round().max(1.0) as u32;
    let scaled_height = (f64::from(height) * scale).round().max(1.0) as u32;
    (scaled_width.max(1), scaled_height.max(1))
}

/// Preview dimensions: scaled down so the longer edge is ≤ 256;
/// small images stay unchanged.
pub(crate) fn preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    dimensions_with_max(width, height, MAX_PREVIEW_SIZE)
}

/// Plugin preview dimensions (longer edge ≤ 512).
pub(crate) fn plugin_preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    dimensions_with_max(width, height, MAX_PLUGIN_PREVIEW_SIZE)
}

/// Scales a selection mask to the preview size (box sampling).
pub(crate) fn resample_selection(
    selection: &Selection,
    new_width: u32,
    new_height: u32,
) -> Option<Selection> {
    if new_width == 0 || new_height == 0 || selection.width() == 0 || selection.height() == 0 {
        return None;
    }
    let scale_x = f64::from(selection.width()) / f64::from(new_width);
    let scale_y = f64::from(selection.height()) / f64::from(new_height);
    let mut mask = vec![0u8; new_width as usize * new_height as usize];
    for y in 0..new_height {
        for x in 0..new_width {
            // 2×2 samples per target pixel, averaged (soft edges preserved).
            let mut sum = 0u32;
            for offset_y in [0.25f64, 0.75] {
                for offset_x in [0.25f64, 0.75] {
                    let src_x = ((f64::from(x) + offset_x) * scale_x)
                        .floor()
                        .clamp(0.0, f64::from(selection.width()) - 1.0)
                        as i32;
                    let src_y = ((f64::from(y) + offset_y) * scale_y)
                        .floor()
                        .clamp(0.0, f64::from(selection.height()) - 1.0)
                        as i32;
                    sum += u32::from(selection.coverage(Point::new(src_x, src_y)));
                }
            }
            mask[(y * new_width + x) as usize] = (sum / 4) as u8;
        }
    }
    Selection::from_mask(new_width, new_height, mask)
}

/// Builds the preview surface: downscale (bilinear) → CPU effect → masking.
///
/// Returns `None` for an empty base (0 size); never panics.
pub(crate) fn build_preview(
    base: &Surface,
    selection: Option<&Selection>,
    spec: &EffectSpec,
) -> Option<Surface> {
    if base.width() == 0 || base.height() == 0 {
        return None;
    }
    let (preview_width, preview_height) = preview_dimensions(base.width(), base.height());
    let small = base.resampled(preview_width, preview_height, ResampleFilter::Bilinear);
    let effected = apply_effect(&small, spec);
    let scaled_selection =
        selection.and_then(|mask| resample_selection(mask, preview_width, preview_height));
    Some(apply_masked(&small, &effected, scaled_selection.as_ref()))
}

/// Cache key: effect + base signature + selection signature.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PreviewKey {
    spec: EffectSpec,
    base: SurfaceSignature,
    selection: Option<SelectionSignature>,
}

impl PreviewKey {
    fn new(base: &Surface, selection: Option<&Selection>, spec: &EffectSpec) -> Self {
        Self {
            spec: *spec,
            base: surface_signature(base),
            selection: selection.map(selection_signature),
        }
    }
}

/// Cache for the egui preview texture.
#[derive(Default)]
pub(crate) struct EffectPreview {
    key: Option<PreviewKey>,
    texture: Option<egui::TextureHandle>,
}

impl EffectPreview {
    /// Returns the texture id of the current preview (or `None` when no
    /// preview is possible, for example an empty surface).
    pub(crate) fn texture(
        &mut self,
        ctx: &egui::Context,
        base: &Surface,
        selection: Option<&Selection>,
        spec: &EffectSpec,
    ) -> Option<egui::TextureId> {
        let key = PreviewKey::new(base, selection, spec);
        if self.key == Some(key)
            && let Some(texture) = &self.texture
        {
            return Some(texture.id());
        }
        let preview = build_preview(base, selection, spec)?;
        let size = [preview.width() as usize, preview.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, preview.as_bytes());
        match &mut self.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture = Some(ctx.load_texture(
                    "vpaint-effect-preview",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }
        self.key = Some(key);
        self.texture.as_ref().map(|texture| texture.id())
    }

    /// `true` when the current preview matches this base/spec (cache hit).
    #[cfg(test)]
    pub(crate) fn is_cached_for(
        &self,
        base: &Surface,
        selection: Option<&Selection>,
        spec: &EffectSpec,
    ) -> bool {
        self.key == Some(PreviewKey::new(base, selection, spec))
    }

    /// Drops the cache (for example when a dialog closes).
    pub(crate) fn clear(&mut self) {
        self.key = None;
        self.texture = None;
    }
}

/// Builds a downscaled preview for a plugin effect. `selection` is ignored
/// for composite previews; the caller passes `None` in that case.
pub(crate) fn build_plugin_preview(
    base: &Surface,
    selection: Option<&Selection>,
    effect: &crate::plugins::PluginEffect,
    params: &[f32],
) -> Result<Surface, String> {
    if base.width() == 0 || base.height() == 0 {
        return Err("Preview source is empty.".to_owned());
    }
    let (width, height) = plugin_preview_dimensions(base.width(), base.height());
    let small = base.resampled(width, height, ResampleFilter::Bilinear);
    let input = crate::plugins::surface_to_rgba(&small);
    let output = effect.apply_rgba(width, height, &input, params)?;
    let effected = crate::plugins::surface_from_rgba(width, height, &output)
        .ok_or_else(|| "Plugin returned an invalid preview buffer.".to_owned())?;
    if let Some(selection) = selection {
        let scaled = resample_selection(selection, width, height);
        if let Some(masked) =
            crate::effects::compose_masked_effect(&small, &effected, scaled.as_ref())
        {
            return Ok(masked);
        }
    }
    Ok(effected)
}

#[derive(Clone, PartialEq)]
struct PluginPreviewKey {
    effect: String,
    params: Vec<u32>,
    base: SurfaceSignature,
    selection: Option<SelectionSignature>,
}

#[derive(Clone, PartialEq)]
struct PreviewLayerRevision {
    id: u64,
    visible: bool,
    opacity: u32,
    blend: u32,
    revision: vpaint_core::LayerRevision,
    children: Vec<PreviewLayerRevision>,
}
#[derive(Clone, PartialEq)]
struct PreviewDocumentRevision {
    width: u32,
    height: u32,
    layers: Vec<PreviewLayerRevision>,
}
fn preview_layer_revision(layer: &vpaint_core::Layer) -> PreviewLayerRevision {
    PreviewLayerRevision {
        id: layer.id,
        visible: layer.visible,
        opacity: layer.opacity.to_bits(),
        blend: layer.blend_mode.shader_id(),
        revision: layer.render_revision(),
        children: layer.children.iter().map(preview_layer_revision).collect(),
    }
}
fn preview_document_revision(doc: &vpaint_core::Document) -> PreviewDocumentRevision {
    PreviewDocumentRevision {
        width: doc.width(),
        height: doc.height(),
        layers: doc.layers().iter().map(preview_layer_revision).collect(),
    }
}

/// Cache for a live plugin preview texture.
#[derive(Default)]
pub(crate) struct PluginPreview {
    key: Option<PluginPreviewKey>,
    texture: Option<egui::TextureHandle>,
    size: (u32, u32),
    error: Option<String>,
    source: Option<Surface>,
    source_update: Option<std::time::Instant>,
    last_update: Option<std::time::Instant>,
    document_revision: Option<PreviewDocumentRevision>,
}

impl PluginPreview {
    /// Returns the current texture and its size. Recomputes only when the
    /// effect, parameters, source image, or selection changed.
    pub(crate) fn texture(
        &mut self,
        ctx: &egui::Context,
        base: &Surface,
        selection: Option<&Selection>,
        effect: &crate::plugins::PluginEffect,
        params: &[f32],
    ) -> Option<(egui::TextureId, (u32, u32))> {
        let key = PluginPreviewKey {
            effect: effect.label(),
            params: params.iter().map(|value| value.to_bits()).collect(),
            base: surface_signature(base),
            selection: selection.map(selection_signature),
        };
        if self.key.as_ref() == Some(&key) {
            return self
                .texture
                .as_ref()
                .map(|texture| (texture.id(), self.size));
        }
        match build_plugin_preview(base, selection, effect, params) {
            Ok(preview) => {
                let size = (preview.width(), preview.height());
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [size.0 as usize, size.1 as usize],
                    preview.as_bytes(),
                );
                match &mut self.texture {
                    Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                    None => {
                        self.texture = Some(ctx.load_texture(
                            "vpaint-plugin-preview",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                self.size = size;
                self.error = None;
                self.key = Some(key);
                self.texture.as_ref().map(|texture| (texture.id(), size))
            }
            Err(message) => {
                self.key = Some(key);
                self.texture = None;
                self.error = Some(message);
                None
            }
        }
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn texture_document(
        &mut self,
        ctx: &egui::Context,
        doc: &vpaint_core::Document,
        effect: &crate::plugins::PluginEffect,
        params: &[f32],
    ) -> Option<(egui::TextureId, (u32, u32))> {
        let now = std::time::Instant::now();
        if effect.preview_composite {
            let revision = preview_document_revision(doc);
            let changed = self.document_revision.as_ref() != Some(&revision);
            let refresh = self.source.is_none()
                || (changed
                    && self.source_update.is_none_or(|last| {
                        now.duration_since(last) >= std::time::Duration::from_millis(80)
                    }));
            if refresh {
                self.source = Some(doc.composite());
                self.source_update = Some(now);
                self.document_revision = Some(revision);
            } else if changed {
                if let Some(last) = self.source_update {
                    ctx.request_repaint_after(
                        std::time::Duration::from_millis(80)
                            .saturating_sub(now.duration_since(last)),
                    );
                }
            }
        } else {
            self.source = Some(doc.active_layer().surface.clone());
        }
        if let Some(last) = self.last_update {
            let elapsed = now.duration_since(last);
            if elapsed < std::time::Duration::from_millis(33) && self.texture.is_some() {
                ctx.request_repaint_after(
                    std::time::Duration::from_millis(33).saturating_sub(elapsed),
                );
                return self
                    .texture
                    .as_ref()
                    .map(|texture| (texture.id(), self.size));
            }
        }
        self.last_update = Some(now);
        let base = self.source.clone()?;
        let selection = if effect.preview_composite {
            None
        } else {
            doc.selection()
        };
        self.texture(ctx, &base, selection, effect, params)
    }

    pub(crate) fn clear(&mut self) {
        self.key = None;
        self.texture = None;
        self.size = (0, 0);
        self.error = None;
        self.source = None;
        self.source_update = None;
        self.last_update = None;
        self.document_revision = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::{Rgba8, geom::Rect};

    fn gradient_surface(width: u32, height: u32) -> Surface {
        let mut surface = Surface::transparent(width, height);
        for y in 0..height {
            for x in 0..width {
                let value = ((x + y) % 256) as u8;
                surface.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::opaque(value, 255 - value, value / 2),
                );
            }
        }
        surface
    }

    #[test]
    fn preview_dimensions_downscale_to_max_256() {
        assert_eq!(preview_dimensions(100, 50), (100, 50));
        assert_eq!(preview_dimensions(256, 256), (256, 256));
        assert_eq!(preview_dimensions(1024, 512), (256, 128));
        assert_eq!(preview_dimensions(512, 1024), (128, 256));
        assert_eq!(preview_dimensions(16384, 1), (256, 1));
        assert_eq!(preview_dimensions(0, 0), (0, 0));
    }

    #[test]
    fn preview_downscales_bilinearly_and_applies_effect() {
        let base = gradient_surface(512, 256);
        let spec = EffectSpec::Invert;
        let preview = build_preview(&base, None, &spec).expect("preview");
        assert_eq!((preview.width(), preview.height()), (256, 128));
        // The preview matches the CPU reference on the downscaled base.
        let small = base.resampled(256, 128, ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &spec));
    }

    #[test]
    fn identity_effect_keeps_downscaled_pixels() {
        let base = gradient_surface(300, 100);
        let neutral = EffectSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        };
        let preview = build_preview(&base, None, &neutral).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, small);
    }

    #[test]
    fn preview_is_masked_by_selection() {
        let base = gradient_surface(200, 100);
        let selection = Selection::rectangle(200, 100, Rect::new(0, 0, 100, 100));
        let preview = build_preview(&base, Some(&selection), &EffectSpec::Invert).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        // Left half inverted, right half unchanged.
        let left = Point::new(10, 10);
        let right = Point::new(preview.width() as i32 - 10, 10);
        assert_eq!(
            preview.get(left),
            apply_effect(&small, &EffectSpec::Invert).get(left)
        );
        assert_eq!(preview.get(right), small.get(right));
    }

    #[test]
    fn zero_sized_surfaces_yield_none() {
        let base = Surface::new(0, 0, Rgba8::BLACK);
        assert!(build_preview(&base, None, &EffectSpec::Invert).is_none());
        let base = Surface::new(0, 10, Rgba8::BLACK);
        assert!(build_preview(&base, None, &EffectSpec::Grayscale).is_none());
    }

    #[test]
    fn resampled_selection_keeps_coverage() {
        let selection = Selection::rectangle(100, 50, Rect::new(0, 0, 50, 50));
        let scaled = resample_selection(&selection, 50, 25).expect("scaled");
        assert_eq!((scaled.width(), scaled.height()), (50, 25));
        assert_eq!(scaled.coverage(Point::new(0, 0)), 255);
        assert_eq!(scaled.coverage(Point::new(24, 12)), 255);
        assert_eq!(scaled.coverage(Point::new(49, 12)), 0);
        assert!(resample_selection(&selection, 0, 10).is_none());
    }

    #[test]
    fn signatures_change_only_on_real_changes() {
        let base = gradient_surface(64, 64);
        let a = surface_signature(&base);
        let b = surface_signature(&base);
        assert_eq!(a, b);
        let mut changed = base.clone();
        changed.set(Point::new(0, 0), Rgba8::TRANSPARENT);
        assert_ne!(a, surface_signature(&changed));

        let selection = Selection::rectangle(64, 64, Rect::new(0, 0, 10, 10));
        let sa = selection_signature(&selection);
        let other = Selection::rectangle(64, 64, Rect::new(0, 0, 20, 20));
        assert_ne!(sa, selection_signature(&other));
    }

    #[test]
    fn plugin_preview_dimensions_allow_1280() {
        assert_eq!(plugin_preview_dimensions(1024, 512), (1024, 512));
        assert_eq!(plugin_preview_dimensions(1600, 800), (1280, 640));
        assert_eq!(plugin_preview_dimensions(300, 200), (300, 200));
        assert_eq!(plugin_preview_dimensions(0, 10), (0, 0));
    }

    #[test]
    fn plugin_preview_applies_effect_and_selection_mask() {
        unsafe extern "C" fn invert(
            input: *const u8,
            width: u32,
            height: u32,
            _params: *const f32,
            _count: u32,
            output: *mut u8,
        ) -> i32 {
            let len = width as usize * height as usize * 4;
            let bytes = unsafe { std::slice::from_raw_parts(input, len) };
            let out = unsafe { std::slice::from_raw_parts_mut(output, len) };
            for (dst, src) in out.chunks_exact_mut(4).zip(bytes.chunks_exact(4)) {
                dst[0] = 255 - src[0];
                dst[1] = 255 - src[1];
                dst[2] = 255 - src[2];
                dst[3] = src[3];
            }
            vpaint_plugin::APPLY_OK
        }
        let effect = crate::plugins::PluginEffect {
            plugin: "Test".to_owned(),
            name: "Invert".to_owned(),
            params: Vec::new(),
            apply: invert,
            preview_composite: false,
            preview_only: false,
            top_level_menu: false,
        };
        let base = gradient_surface(1024, 512);
        let preview = build_plugin_preview(&base, None, &effect, &[]).expect("preview");
        assert_eq!((preview.width(), preview.height()), (1024, 512));
        let small = base.resampled(1024, 512, ResampleFilter::Bilinear);
        let expected = build_plugin_preview(&small, None, &effect, &[]).expect("full");
        assert_eq!(preview, expected);
        let selection = Selection::rectangle(1024, 512, Rect::new(0, 0, 512, 512));
        let masked = build_plugin_preview(&base, Some(&selection), &effect, &[]).expect("masked");
        assert_eq!(
            masked.get(Point::new(10, 10)),
            preview.get(Point::new(10, 10))
        );
        assert_eq!(
            masked.get(Point::new(600, 10)),
            small.get(Point::new(600, 10))
        );
        let mut composite = effect.clone();
        composite.preview_composite = true;
        let doc = vpaint_core::Document::from_surface(base.clone(), "preview");
        let original = doc.composite();
        let ctx = egui::Context::default();
        let mut cache = PluginPreview::default();
        let first = cache
            .texture_document(&ctx, &doc, &composite, &[])
            .expect("canvas preview");
        let source_pointer = cache.source.as_ref().unwrap().pixels().as_ptr();
        let second = cache
            .texture_document(&ctx, &doc, &composite, &[])
            .expect("cached canvas preview");
        assert_eq!(first.0, second.0);
        assert_eq!(
            source_pointer,
            cache.source.as_ref().unwrap().pixels().as_ptr()
        );
        assert_eq!(doc.composite(), original);
    }

    #[test]
    fn cache_key_tracks_spec_base_and_selection() {
        let base = gradient_surface(64, 64);
        let selection = Selection::rectangle(64, 64, Rect::new(0, 0, 32, 32));
        let key = PreviewKey::new(&base, Some(&selection), &EffectSpec::Invert);
        assert_eq!(
            key,
            PreviewKey::new(&base, Some(&selection), &EffectSpec::Invert)
        );
        assert_ne!(
            key,
            PreviewKey::new(&base, Some(&selection), &EffectSpec::Grayscale)
        );
        assert_ne!(key, PreviewKey::new(&base, None, &EffectSpec::Invert));
        let mut changed = base.clone();
        changed.set(Point::new(1, 1), Rgba8::TRANSPARENT);
        assert_ne!(
            key,
            PreviewKey::new(&changed, Some(&selection), &EffectSpec::Invert)
        );
    }

    #[test]
    fn texture_cache_hits_without_work_and_updates_on_change() {
        // The egui context works headless (texture registration only).
        let ctx = egui::Context::default();
        let base = gradient_surface(128, 64);
        let mut preview = EffectPreview::default();
        assert!(!preview.is_cached_for(&base, None, &EffectSpec::Invert));

        let first = preview.texture(&ctx, &base, None, &EffectSpec::Invert);
        assert!(first.is_some());
        assert!(preview.is_cached_for(&base, None, &EffectSpec::Invert));
        let second = preview.texture(&ctx, &base, None, &EffectSpec::Invert);
        assert_eq!(first, second, "cache hit returns the same texture id");

        // A different effect -> a new cache key (the texture is updated).
        let third = preview.texture(&ctx, &base, None, &EffectSpec::Grayscale);
        assert!(third.is_some());
        assert!(preview.is_cached_for(&base, None, &EffectSpec::Grayscale));
        assert!(!preview.is_cached_for(&base, None, &EffectSpec::Invert));

        // Empty surface -> None, without a panic and without cache junk.
        let empty = Surface::new(0, 0, Rgba8::BLACK);
        assert!(
            preview
                .texture(&ctx, &empty, None, &EffectSpec::Invert)
                .is_none()
        );
        preview.clear();
        assert!(!preview.is_cached_for(&base, None, &EffectSpec::Grayscale));
    }
    #[test]
    fn glow_preview_matches_cpu_reference_and_identity() {
        let base = gradient_surface(300, 120);
        let spec = EffectSpec::Glow {
            radius: 4.0,
            intensity: 2.0,
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &spec));

        // Identity glow (radius 0) -> pure downscale base.
        let neutral = EffectSpec::Glow {
            radius: 0.0,
            intensity: 1.0,
        };
        let neutral_preview = build_preview(&base, None, &neutral).expect("preview");
        assert_eq!(neutral_preview, small);
    }
    #[test]
    fn oil_paint_preview_matches_cpu_reference() {
        let base = gradient_surface(300, 120);
        let spec = EffectSpec::OilPaint { brush_size: 2 };
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &spec));

        // A different brush size -> a different cache key and a different result.
        let bigger = EffectSpec::OilPaint { brush_size: 6 };
        assert_ne!(
            PreviewKey::new(&base, None, &spec),
            PreviewKey::new(&base, None, &bigger)
        );
        let big_preview = build_preview(&base, None, &bigger).expect("preview");
        assert_ne!(preview, big_preview);
    }
    #[test]
    fn motion_blur_and_pencil_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);

        let motion = EffectSpec::MotionBlur {
            distance: 4.0,
            angle: 30.0,
        };
        let preview = build_preview(&base, None, &motion).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &motion));

        // Distance 0 = identity -> pure downscale base.
        let neutral = EffectSpec::MotionBlur {
            distance: 0.0,
            angle: 90.0,
        };
        let neutral_preview = build_preview(&base, None, &neutral).expect("preview");
        assert_eq!(neutral_preview, small);

        let pencil = EffectSpec::PencilSketch { strength: 2.0 };
        let pencil_preview = build_preview(&base, None, &pencil).expect("preview");
        assert_eq!(pencil_preview, apply_effect(&small, &pencil));

        // Different strengths -> a different cache key and a different result.
        let softer = EffectSpec::PencilSketch { strength: 0.5 };
        assert_ne!(
            PreviewKey::new(&base, None, &pencil),
            PreviewKey::new(&base, None, &softer)
        );
        let softer_preview = build_preview(&base, None, &softer).expect("preview");
        assert_ne!(pencil_preview, softer_preview);
    }
    #[test]
    fn hue_saturation_preview_matches_cpu_reference_and_identity() {
        let base = gradient_surface(300, 120);
        let spec = EffectSpec::HueSaturation {
            hue: 90.0,
            saturation: 0.4,
            lightness: -0.2,
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &spec));

        // All values 0 = identity -> pure downscale base.
        let neutral = EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        };
        let neutral_preview = build_preview(&base, None, &neutral).expect("preview");
        assert_eq!(neutral_preview, small);
    }
    #[test]
    fn color_effect_previews_match_cpu_reference_and_neutrals() {
        let base = gradient_surface(300, 120);
        let specs = [
            EffectSpec::Exposure { amount: 1.5 },
            EffectSpec::TemperatureTint {
                temperature: 0.4,
                tint: -0.2,
            },
            EffectSpec::Desaturate { amount: 0.75 },
            EffectSpec::InvertAlpha,
        ];
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };
        for spec in specs {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
        }

        // Neutral parameters -> pure downscale base.
        for spec in [
            EffectSpec::Exposure { amount: 0.0 },
            EffectSpec::TemperatureTint {
                temperature: 0.0,
                tint: 0.0,
            },
            EffectSpec::Desaturate { amount: 0.0 },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(preview, small, "neutral preview for {spec:?}");
        }

        // InvertAlpha: alpha inverted, RGB stays the same.
        let preview = build_preview(&base, None, &EffectSpec::InvertAlpha).expect("preview");
        for (before, after) in small.pixels().iter().zip(preview.pixels().iter()).take(64) {
            assert_eq!((before.r, before.g, before.b), (after.r, after.g, after.b));
            assert_eq!(after.a, 255 - before.a);
        }
    }
    #[test]
    fn auto_level_preview_matches_cpu_reference() {
        let base = gradient_surface(300, 120);
        let spec = EffectSpec::AutoLevel;
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &spec));

        // An already fully stretched range (0/255 present) -> unchanged.
        let mut flat = Surface::new(2, 1, Rgba8::BLACK);
        flat.set(Point::new(1, 0), Rgba8::WHITE);
        let preview = build_preview(&flat, None, &spec).expect("preview");
        assert_eq!(preview, flat);
    }
    #[test]
    fn vignette_preview_matches_cpu_reference_and_neutral() {
        let base = gradient_surface(300, 120);
        let spec = EffectSpec::Vignette {
            amount: 0.8,
            radius: 0.2,
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = base.resampled(preview.width(), preview.height(), ResampleFilter::Bilinear);
        assert_eq!(preview, apply_effect(&small, &spec));

        // Strength 0 = identity -> pure downscale base.
        let neutral = EffectSpec::Vignette {
            amount: 0.0,
            radius: 0.5,
        };
        let neutral_preview = build_preview(&base, None, &neutral).expect("preview");
        assert_eq!(neutral_preview, small);
    }
    #[test]
    fn ink_sketch_and_clouds_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        let ink = EffectSpec::InkSketch { strength: 1.5 };
        let ink_preview = build_preview(&base, None, &ink).expect("preview");
        assert_eq!(ink_preview, apply_effect(&small, &ink));
        // Strength 0 = identity -> pure downscale base.
        let neutral = EffectSpec::InkSketch { strength: 0.0 };
        assert_eq!(
            build_preview(&base, None, &neutral).expect("preview"),
            small
        );

        let clouds = EffectSpec::Clouds {
            scale: 32.0,
            seed: 42,
        };
        let clouds_preview = build_preview(&base, None, &clouds).expect("preview");
        assert_eq!(clouds_preview, apply_effect(&small, &clouds));
        // Deterministic per seed/scale; a different seed -> a different image.
        assert_eq!(
            build_preview(&base, None, &clouds).expect("preview"),
            clouds_preview
        );
        let other_seed = EffectSpec::Clouds {
            scale: 32.0,
            seed: 43,
        };
        assert_ne!(
            build_preview(&base, None, &other_seed).expect("preview"),
            clouds_preview
        );
        // Alpha stays unchanged for both effects.
        for preview in [&ink_preview, &clouds_preview] {
            for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
                assert_eq!(before.a, after.a);
            }
        }
    }
    #[test]
    fn drop_shadow_preview_matches_cpu_reference_and_neutral() {
        let base = gradient_surface(300, 120);
        let spec = EffectSpec::DropShadow {
            offset_x: 4,
            offset_y: -2,
            radius: 3.0,
            opacity: 0.6,
            color: vpaint_core::Rgba8::new(0, 0, 0, 180),
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };
        assert_eq!(preview, apply_effect(&small, &spec));

        // No shadow (opacity 0) -> pure downscale base.
        let neutral = EffectSpec::DropShadow {
            offset_x: 8,
            offset_y: 8,
            radius: 8.0,
            opacity: 0.0,
            color: vpaint_core::Rgba8::BLACK,
        };
        assert_eq!(
            build_preview(&base, None, &neutral).expect("preview"),
            small
        );
    }
    #[test]
    fn outline_preview_matches_cpu_reference_and_expands_alpha() {
        let base = gradient_surface(64, 64);
        let spec = EffectSpec::Outline {
            width: 3,
            color: vpaint_core::Rgba8::new(255, 0, 0, 255),
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };
        assert_eq!(preview, apply_effect(&small, &spec));

        // Transparent area with an opaque center: the outline extends alpha
        // around the center (the alpha output is composited).
        let mut sparse = Surface::transparent(9, 9);
        sparse.set(Point::new(4, 4), vpaint_core::Rgba8::opaque(200, 200, 200));
        let outline = EffectSpec::Outline {
            width: 2,
            color: vpaint_core::Rgba8::new(255, 0, 0, 255),
        };
        let result = apply_effect(&sparse, &outline);
        assert_eq!(result.get(Point::new(4, 4)), sparse.get(Point::new(4, 4)));
        let ring = result
            .get(Point::new(4, 2))
            .expect("ring pixel in the canvas");
        assert!(ring.a > 0, "outline must expand alpha");
        assert!(ring.r > 0, "outline color must be visible");
        assert_eq!(
            sparse.get(Point::new(4, 2)).map(|p| p.a),
            Some(0),
            "source was transparent there"
        );
    }
    #[test]
    fn sharpen_and_emboss_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        let sharpen = EffectSpec::SharpenLaplacian { amount: 2.0 };
        let sharpen_preview = build_preview(&base, None, &sharpen).expect("preview");
        assert_eq!(sharpen_preview, apply_effect(&small, &sharpen));
        // Strength 0 = identity -> pure downscale base.
        let neutral = EffectSpec::SharpenLaplacian { amount: 0.0 };
        assert_eq!(
            build_preview(&base, None, &neutral).expect("preview"),
            small
        );

        let emboss = EffectSpec::DirectionalEmboss {
            angle: 45.0,
            strength: 1.5,
        };
        let emboss_preview = build_preview(&base, None, &emboss).expect("preview");
        assert_eq!(emboss_preview, apply_effect(&small, &emboss));
        // Strength 0 is not a no-op (gray emboss).
        let flat = EffectSpec::DirectionalEmboss {
            angle: 45.0,
            strength: 0.0,
        };
        assert_ne!(build_preview(&base, None, &flat).expect("preview"), small);
        // Deterministic per angle/strength.
        assert_eq!(
            build_preview(&base, None, &emboss).expect("preview"),
            emboss_preview
        );

        // Alpha stays unchanged for both effects.
        for preview in [&sharpen_preview, &emboss_preview] {
            for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
                assert_eq!(before.a, after.a);
            }
        }
    }
    #[test]
    fn radial_and_zoom_blur_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::RadialBlur {
                angle_degrees: 20.0,
            },
            EffectSpec::ZoomBlur { amount: 0.35 },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
        }

        // Neutral parameters -> pure downscale base.
        for spec in [
            EffectSpec::RadialBlur { angle_degrees: 0.0 },
            EffectSpec::ZoomBlur { amount: 0.0 },
        ] {
            assert_eq!(
                build_preview(&base, None, &spec).expect("preview"),
                small,
                "neutral preview for {spec:?}"
            );
        }
    }
    #[test]
    fn bulge_and_twist_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::Bulge { amount: 0.6 },
            EffectSpec::Twist {
                angle_degrees: 45.0,
            },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
        }

        // Neutral parameters -> pure downscale base.
        for spec in [
            EffectSpec::Bulge { amount: 0.0 },
            EffectSpec::Twist { angle_degrees: 0.0 },
        ] {
            assert_eq!(
                build_preview(&base, None, &spec).expect("preview"),
                small,
                "neutral preview for {spec:?}"
            );
        }
    }
    #[test]
    fn black_and_white_and_median_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::BlackAndWhite {
                red: 0.299,
                green: 0.587,
                blue: 0.114,
            },
            EffectSpec::MedianBlur { radius: 2 },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
            // Neither effect is ever identity, and both leave alpha unchanged.
            assert_ne!(preview, small, "effect must change pixels for {spec:?}");
            for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
                assert_eq!(before.a, after.a, "alpha must stay exact");
            }
        }
    }
    #[test]
    fn surface_blur_and_red_eye_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 32,
            },
            EffectSpec::RedEyeRemoval { amount: 1.0 },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
            for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
                assert_eq!(before.a, after.a, "alpha must stay exact");
            }
        }

        // Red eye at strength 0 = pure downscale base.
        assert_eq!(
            build_preview(&base, None, &EffectSpec::RedEyeRemoval { amount: 0.0 })
                .expect("preview"),
            small
        );
        // Surface blur is never identity.
        assert_ne!(
            build_preview(
                &base,
                None,
                &EffectSpec::SurfaceBlur {
                    radius: 1,
                    threshold: 255
                }
            )
            .expect("preview"),
            small
        );
    }
    #[test]
    fn fragment_and_tile_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::FragmentBlur {
                fragments: 8,
                distance: 8.0,
                rotation_degrees: 0.0,
            },
            EffectSpec::Tile {
                tile_size: 40,
                intensity: 8.0,
                rotation_degrees: 30.0,
            },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
        }

        // Neutral parameters -> pure downscale base.
        for spec in [
            EffectSpec::FragmentBlur {
                fragments: 8,
                distance: 0.0,
                rotation_degrees: 0.0,
            },
            EffectSpec::Tile {
                tile_size: 40,
                intensity: 0.0,
                rotation_degrees: 30.0,
            },
        ] {
            assert_eq!(
                build_preview(&base, None, &spec).expect("preview"),
                small,
                "neutral preview for {spec:?}"
            );
        }
    }
    #[test]
    fn color_balance_and_highlights_shadows_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::ColorBalance {
                cyan_red: 0.3,
                magenta_green: -0.2,
                yellow_blue: 0.1,
            },
            EffectSpec::HighlightsShadows {
                highlights: 0.4,
                shadows: -0.6,
            },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
            assert_ne!(preview, small, "effect must change pixels for {spec:?}");
            for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
                assert_eq!(before.a, after.a, "alpha must stay exact");
            }
        }

        // Neutral parameters -> pure downscale base.
        for spec in [
            EffectSpec::ColorBalance {
                cyan_red: 0.0,
                magenta_green: 0.0,
                yellow_blue: 0.0,
            },
            EffectSpec::HighlightsShadows {
                highlights: 0.0,
                shadows: 0.0,
            },
        ] {
            assert_eq!(
                build_preview(&base, None, &spec).expect("preview"),
                small,
                "neutral preview for {spec:?}"
            );
        }
    }
    #[test]
    fn julia_and_mandelbrot_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations: 64,
            },
            EffectSpec::Mandelbrot {
                zoom: 1.0,
                center_x: -0.5,
                center_y: 0.0,
            },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
            // Render effects are never identity and leave alpha unchanged.
            assert_ne!(preview, small, "effect must change pixels for {spec:?}");
            for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
                assert_eq!(before.a, after.a, "alpha must stay exact");
            }
        }
    }
    #[test]
    fn lens_and_dents_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        for spec in [
            EffectSpec::Lens { amount: 0.6 },
            EffectSpec::Dents {
                scale: 32.0,
                depth: 6.0,
            },
        ] {
            let preview = build_preview(&base, None, &spec).expect("preview");
            assert_eq!(
                preview,
                apply_effect(&small, &spec),
                "preview mismatch for {spec:?}"
            );
        }

        // Neutral parameters -> pure downscale base.
        for spec in [
            EffectSpec::Lens { amount: 0.0 },
            EffectSpec::Dents {
                scale: 32.0,
                depth: 0.0,
            },
        ] {
            assert_eq!(
                build_preview(&base, None, &spec).expect("preview"),
                small,
                "neutral preview for {spec:?}"
            );
        }
    }
    #[test]
    fn bevel_preview_matches_cpu_reference_and_neutral() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };
        let spec = EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 1.0,
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        assert_eq!(preview, apply_effect(&small, &spec));
        // Strength 0 = identity -> pure downscale base.
        let neutral = EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 0.0,
        };
        assert_eq!(
            build_preview(&base, None, &neutral).expect("preview"),
            small
        );
        // Alpha stays byte-identical.
        for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
            assert_eq!(before.a, after.a);
        }
    }
    #[test]
    fn polar_inversion_and_soften_previews_match_cpu_reference() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };

        // Soften: CPU reference, alpha stays byte-identical.
        let soften = EffectSpec::Soften { amount: 0.5 };
        let soften_preview = build_preview(&base, None, &soften).expect("preview");
        assert_eq!(soften_preview, apply_effect(&small, &soften));
        for (before, after) in small.pixels().iter().zip(soften_preview.pixels().iter()) {
            assert_eq!(before.a, after.a);
        }
        assert_eq!(
            build_preview(&base, None, &EffectSpec::Soften { amount: 0.0 }).expect("preview"),
            small
        );

        // Polar inversion: CPU reference; strength 0 = pure base.
        let polar = EffectSpec::PolarInversion { amount: 1.0 };
        let polar_preview = build_preview(&base, None, &polar).expect("preview");
        assert_eq!(polar_preview, apply_effect(&small, &polar));
        assert_ne!(polar_preview, small);
        assert_eq!(
            build_preview(&base, None, &EffectSpec::PolarInversion { amount: 0.0 })
                .expect("preview"),
            small
        );
    }
    #[test]
    fn reduce_noise_preview_matches_cpu_reference_and_neutral() {
        let base = gradient_surface(300, 120);
        let small = {
            let (w, h) = preview_dimensions(base.width(), base.height());
            base.resampled(w, h, ResampleFilter::Bilinear)
        };
        let spec = EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.7,
        };
        let preview = build_preview(&base, None, &spec).expect("preview");
        assert_eq!(preview, apply_effect(&small, &spec));
        // Alpha stays byte-identical.
        for (before, after) in small.pixels().iter().zip(preview.pixels().iter()) {
            assert_eq!(before.a, after.a);
        }
        // Strength 0 = pure downscale base.
        let neutral = EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.0,
        };
        assert_eq!(
            build_preview(&base, None, &neutral).expect("preview"),
            small
        );
    }
}

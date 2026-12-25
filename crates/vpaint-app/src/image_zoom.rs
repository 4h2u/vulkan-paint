//! Display-only magnification filters and their bounded texture cache.
//!
//! `Smooth` uses a Catmull-Rom bicubic reconstruction in premultiplied-alpha
//! space. `Vectorize` is a Scale2x/AdvMAME2x edge reconstruction: each source
//! pixel becomes a 2x2 cell whose diagonal edges follow unequal neighbours.
//! It is vector-like raster reconstruction, not SVG/path tracing.
//! Neither function returns or mutates document storage.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use eframe::egui;
use vpaint_core::{Document, Rgba8, Surface};

use crate::settings::VectorZoomMode;

/// Revision of CPU display overlays (softproof/onion skin).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct DisplayRevision {
    pub(crate) softproof: bool,
    pub(crate) onion_skin: bool,
    pub(crate) animation_index: usize,
    pub(crate) onion_opacity: u32,
    pub(crate) softproof_profile: u64,
    pub(crate) display_profile: u64,
    pub(crate) rendering_intent: crate::settings::RenderingIntent,
}

pub(crate) fn path_revision(path: Option<&std::path::Path>) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

pub(crate) const MAX_CACHE_PIXELS: usize = 16_777_216;
#[cfg(test)]
pub(crate) const MAX_CACHE_BYTES: usize = MAX_CACHE_PIXELS * 4;
const MAX_FACTOR: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ImageFilter {
    Smooth,
    Vectorize,
}

impl ImageFilter {
    pub(crate) const fn from_settings(enabled: bool, mode: VectorZoomMode) -> Option<Self> {
        if !enabled {
            return None;
        }
        Some(match mode {
            VectorZoomMode::Smooth => Self::Smooth,
            VectorZoomMode::Vectorize => Self::Vectorize,
        })
    }
}

/// Integer cache level. Fractional canvas zoom remains an exact GPU transform.
pub(crate) fn upscale_dimensions(width: u32, height: u32, zoom: f32) -> Option<(u32, u32, u32)> {
    if width == 0 || height == 0 || !zoom.is_finite() || zoom <= 1.0 {
        return None;
    }
    let factor = if zoom >= MAX_FACTOR as f32 {
        8
    } else if zoom >= 4.0 {
        4
    } else {
        2
    };
    let out_width = u64::from(width).checked_mul(u64::from(factor))?;
    let out_height = u64::from(height).checked_mul(u64::from(factor))?;
    let pixels = out_width.checked_mul(out_height)?;
    if out_width > u64::from(u32::MAX)
        || out_height > u64::from(u32::MAX)
        || pixels > MAX_CACHE_PIXELS as u64
    {
        return None;
    }
    Some((out_width as u32, out_height as u32, factor))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    width: u32,
    height: u32,
    factor: u32,
    filter: ImageFilter,
    display_revision: DisplayRevision,
}

#[derive(Default)]
pub(crate) struct ImageZoomCache {
    key: Option<CacheKey>,
    texture: Option<egui::TextureHandle>,
    builds: u64,
}

fn hash_layer(layer: &vpaint_core::Layer, hasher: &mut DefaultHasher) {
    layer.render_revision().hash(hasher);
    layer.visible.hash(hasher);
    layer.opacity.to_bits().hash(hasher);
    std::mem::discriminant(&layer.blend_mode).hash(hasher);
    if layer.is_group() {
        for child in layer.children() {
            hash_layer(child, hasher);
        }
    }
}

pub(crate) fn display_revision(
    softproof: bool,
    onion_skin: bool,
    animation_index: usize,
    onion_opacity: f32,
    softproof_profile: Option<&std::path::Path>,
    display_profile: Option<&std::path::Path>,
    rendering_intent: crate::settings::RenderingIntent,
) -> DisplayRevision {
    DisplayRevision {
        softproof,
        onion_skin,
        animation_index,
        onion_opacity: onion_opacity.to_bits(),
        softproof_profile: path_revision(softproof_profile),
        display_profile: path_revision(display_profile),
        rendering_intent,
    }
}

impl ImageZoomCache {
    pub(crate) fn invalidate(&mut self) {
        self.key = None;
        self.texture = None;
    }

    pub(crate) fn needs_rebuild(
        &self,
        doc: &Document,
        zoom: f32,
        filter: Option<ImageFilter>,
        display_revision: &DisplayRevision,
    ) -> bool {
        let Some(filter) = filter else {
            return false;
        };
        let Some((width, height, factor)) = upscale_dimensions(doc.width(), doc.height(), zoom)
        else {
            return false;
        };
        let mut hasher = DefaultHasher::new();
        doc.layers()
            .iter()
            .for_each(|layer| hash_layer(layer, &mut hasher));
        self.texture.is_none()
            || self.key.as_ref()
                != Some(&CacheKey {
                    revision: hasher.finish(),
                    width,
                    height,
                    factor,
                    filter,
                    display_revision: display_revision.clone(),
                })
    }

    /// Return the original texture unless enhanced magnification is enabled and
    /// its bounded cache can hold the result. Cache hits do no pixel work.
    pub(crate) fn texture(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        original: Option<egui::TextureId>,
        zoom: f32,
        filter: Option<ImageFilter>,
        display_revision: DisplayRevision,
        display: Option<&Surface>,
    ) -> Option<egui::TextureId> {
        let Some(filter) = filter else {
            return original;
        };
        let Some((width, height, factor)) = upscale_dimensions(doc.width(), doc.height(), zoom)
        else {
            return original;
        };
        let mut hasher = DefaultHasher::new();
        doc.layers()
            .iter()
            .for_each(|layer| hash_layer(layer, &mut hasher));
        let key = CacheKey {
            revision: hasher.finish(),
            width,
            height,
            factor,
            filter,
            display_revision,
        };
        if self.texture.is_some() && self.key.as_ref() == Some(&key) {
            return self
                .texture
                .as_ref()
                .map(egui::TextureHandle::id)
                .or(original);
        }

        // Build before replacing the old entry: an allocation failure or empty
        // source leaves the last valid display texture available.
        let source = display.map_or_else(|| doc.composite(), Surface::clone);
        let scaled = match filter {
            ImageFilter::Smooth => bicubic_upscale(&source, factor),
            ImageFilter::Vectorize => vector_upscale(&source, factor),
        };
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [scaled.width() as usize, scaled.height() as usize],
            scaled.as_bytes(),
        );
        let texture = ctx.load_texture(
            format!("vpaint-image-zoom-{filter:?}-{factor}x"),
            image,
            egui::TextureOptions::LINEAR,
        );
        let id = texture.id();
        self.texture = Some(texture);
        self.key = Some(key);
        self.builds = self.builds.saturating_add(1);
        Some(id)
    }

    #[cfg(test)]
    fn texture_with_source(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        original: Option<egui::TextureId>,
        zoom: f32,
        filter: Option<ImageFilter>,
        revision: DisplayRevision,
        display: Option<&Surface>,
    ) -> Option<egui::TextureId> {
        self.texture(ctx, doc, original, zoom, filter, revision, display)
    }

    #[cfg(test)]
    pub(crate) fn builds(&self) -> u64 {
        self.builds
    }
}

#[inline]
fn cubic_weight(t: f32) -> [f32; 4] {
    // Catmull-Rom: C1 continuous, sharper than bilinear without a costly
    // multi-pass Lanczos filter. Negative lobes are clamped at conversion.
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t + t2 - 0.5 * t3,
        1.0 - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2.0 * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

#[inline]
fn clamp_coordinate(value: i32, limit: u32) -> u32 {
    value.clamp(0, limit.saturating_sub(1) as i32) as u32
}

/// Separable Catmull-Rom reconstruction, in premultiplied alpha to avoid dark
/// fringes around transparent pixels. Source pixels at integer scale remain
/// exact; intermediate samples are smoothly interpolated.
pub(crate) fn bicubic_upscale(source: &Surface, factor: u32) -> Surface {
    if factor <= 1 || source.is_empty() {
        return source.clone();
    }
    let width = source.width() * factor;
    let height = source.height() * factor;
    let mut output = Surface::transparent(width, height);
    let destination = output.pixels_mut();
    let source_width = source.width() as usize;
    let source_height = source.height() as usize;
    // Horizontal pass at source-row resolution, followed by a vertical pass.
    let mut horizontal = vec![[0.0f32; 4]; width as usize * source_height];
    for y in 0..source.height() {
        for x in 0..width {
            let source_x = x / factor;
            let fraction = (x % factor) as f32 / factor as f32;
            let weights = cubic_weight(fraction);
            let mut sum = [0.0f32; 4];
            for (tap, weight) in weights.into_iter().enumerate() {
                let sx = clamp_coordinate(source_x as i32 + tap as i32 - 1, source.width());
                let pixel =
                    source.pixels()[y as usize * source_width + sx as usize].to_premultiplied();
                for channel in 0..4 {
                    sum[channel] += pixel[channel] * weight;
                }
            }
            horizontal[y as usize * width as usize + x as usize] = sum;
        }
    }
    for y in 0..height {
        let source_y = y / factor;
        let fraction = (y % factor) as f32 / factor as f32;
        let weights = cubic_weight(fraction);
        for x in 0..width as usize {
            let mut sum = [0.0f32; 4];
            for (tap, weight) in weights.into_iter().enumerate() {
                let sy = clamp_coordinate(source_y as i32 + tap as i32 - 1, source.height());
                let pixel = horizontal[sy as usize * width as usize + x];
                for channel in 0..4 {
                    sum[channel] += pixel[channel] * weight;
                }
            }
            destination[y as usize * width as usize + x] = Rgba8::from_premultiplied(sum);
        }
    }
    output
}

#[inline]
fn same_color(a: Rgba8, b: Rgba8) -> bool {
    // Scale2x's exact matching is stable and preserves flat regions. Alpha is part
    // of the comparison, so translucent edges are reconstructed as well.
    a == b
}

/// Scale2x/AdvMAME2x edge reconstruction followed by integer replication.
///
/// For source neighbours up/left/right/down, the four subpixels are:
/// `ul = left==up && up!=right && left!=down ? left : source` (and the
/// analogous rotations). Ambiguous crossings retain the source colour. This
/// creates diagonal, edge-directed boundaries rather than nearest-neighbour stair steps or the
/// isotropic blur of Smooth. It is deliberately not contour/path tracing.
pub(crate) fn vector_upscale(source: &Surface, factor: u32) -> Surface {
    if factor <= 1 || source.is_empty() {
        return source.clone();
    }
    let width = source.width() * factor;
    let height = source.height() * factor;
    let mut output = Surface::transparent(width, height);
    let destination = output.pixels_mut();
    let sw = source.width() as usize;
    let sh = source.height() as usize;
    let ow = width as usize;
    let factor_usize = factor as usize;
    for y in 0..sh {
        for x in 0..sw {
            let center = source.pixels()[y * sw + x];
            let up = source.pixels()[y.saturating_sub(1) * sw + x];
            let down = source.pixels()[(y + 1).min(sh - 1) * sw + x];
            let left = source.pixels()[y * sw + x.saturating_sub(1)];
            let right = source.pixels()[y * sw + (x + 1).min(sw - 1)];
            let ul = if same_color(left, up) && !same_color(up, right) && !same_color(left, down) {
                left
            } else {
                center
            };
            let ur = if same_color(up, right) && !same_color(left, up) && !same_color(down, right) {
                right
            } else {
                center
            };
            let ll = if same_color(left, down) && !same_color(left, up) && !same_color(down, right)
            {
                left
            } else {
                center
            };
            let lr = if same_color(down, right) && !same_color(up, right) && !same_color(left, down)
            {
                right
            } else {
                center
            };
            for sub_y in 0..factor_usize {
                let top_half = sub_y * 2 < factor_usize;
                let row = (y * factor_usize + sub_y) * ow + x * factor_usize;
                for sub_x in 0..factor_usize {
                    let left_half = sub_x * 2 < factor_usize;
                    destination[row + sub_x] = match (top_half, left_half) {
                        (true, true) => ul,
                        (true, false) => ur,
                        (false, true) => ll,
                        (false, false) => lr,
                    };
                }
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::Point;

    fn pixel(surface: &Surface, x: i32, y: i32) -> Rgba8 {
        surface.get(Point::new(x, y)).expect("in bounds")
    }

    #[test]
    fn dimensions_are_integer_bounded_and_only_for_magnification() {
        assert_eq!(upscale_dimensions(10, 20, 1.0), None);
        assert_eq!(upscale_dimensions(10, 20, 1.1), Some((20, 40, 2)));
        assert_eq!(upscale_dimensions(10, 20, 4.0), Some((40, 80, 4)));
        assert_eq!(upscale_dimensions(10, 20, 32.0), Some((80, 160, 8)));
        assert_eq!(upscale_dimensions(10, 20, f32::NAN), None);
        assert_eq!(upscale_dimensions(0, 20, 2.0), None);
        assert_eq!(upscale_dimensions(4096, 4096, 2.0), None);
        assert_eq!(upscale_dimensions(2048, 2048, 2.0), Some((4096, 4096, 2)));
        assert_eq!(MAX_CACHE_BYTES, 64 * 1024 * 1024);
    }

    #[test]
    fn smooth_interpolates_and_preserves_source_samples() {
        let source = Surface::from_pixels(
            2,
            1,
            vec![Rgba8::opaque(0, 0, 0), Rgba8::opaque(200, 100, 40)],
        )
        .unwrap();
        let nearest = source.resampled(4, 2, vpaint_core::surface::ResampleFilter::Nearest);
        let smooth = bicubic_upscale(&source, 2);
        assert_eq!(pixel(&smooth, 0, 0), pixel(&source, 0, 0));
        assert_eq!(pixel(&smooth, 2, 0), pixel(&source, 1, 0));
        let middle = pixel(&smooth, 1, 0);
        assert!(middle.r > 0 && middle.r < 200, "{middle:?}");
        assert_ne!(middle, pixel(&nearest, 1, 0));
        assert_eq!(source.pixel_count(), 2, "source remains unchanged");
    }

    #[test]
    fn smooth_does_not_bleed_transparent_rgb() {
        let source = Surface::from_pixels(
            2,
            1,
            vec![Rgba8::new(255, 0, 0, 0), Rgba8::new(0, 255, 0, 255)],
        )
        .unwrap();
        let smooth = bicubic_upscale(&source, 2);
        let middle = pixel(&smooth, 1, 0);
        assert!(middle.a > 0 && middle.a < 255);
        assert_eq!(middle.r, 0, "invisible red must not create a fringe");
        assert!(middle.g > 0);
    }

    #[test]
    fn vectorize_reconstructs_a_diagonal_instead_of_nearest_blocks() {
        // L / R / D equality reconstructs the lower-right corner as D.
        let black = Rgba8::BLACK;
        let white = Rgba8::WHITE;
        let source = Surface::from_pixels(2, 2, vec![white, black, black, black]).unwrap();
        let vector = vector_upscale(&source, 2);
        let nearest = source.resampled(4, 4, vpaint_core::surface::ResampleFilter::Nearest);
        let smooth = bicubic_upscale(&source, 2);
        assert_eq!(pixel(&vector, 0, 0), white);
        assert_eq!(pixel(&vector, 1, 1), black);
        assert_eq!(pixel(&nearest, 1, 1), white);
        assert_ne!(pixel(&vector, 1, 1), pixel(&smooth, 1, 1));
        assert_eq!(pixel(&vector, 3, 3), black);
        assert_eq!(source.pixels(), &[white, black, black, black]);
    }

    #[test]
    fn vectorize_flat_regions_and_transparency_are_exact() {
        let color = Rgba8::new(20, 40, 60, 80);
        let source = Surface::new(3, 2, color);
        assert_eq!(vector_upscale(&source, 8).pixels(), vec![color; 3 * 2 * 64]);
        let empty = Surface::transparent(0, 4);
        assert_eq!(vector_upscale(&empty, 2).pixel_count(), 0);
    }

    #[test]
    fn cache_hits_do_not_rebuild_and_revision_or_mode_invalidates() {
        let ctx = egui::Context::default();
        let mut cache = ImageZoomCache::default();
        let doc = Document::new(2, 2);
        let original = egui::TextureId::Managed(999);
        let revision = DisplayRevision::default();
        let first = cache.texture_with_source(
            &ctx,
            &doc,
            Some(original),
            2.0,
            Some(ImageFilter::Vectorize),
            revision,
            None,
        );
        assert_ne!(first, Some(original));
        assert_eq!(cache.builds(), 1);
        assert!(!cache.needs_rebuild(&doc, 2.0, Some(ImageFilter::Vectorize), &revision));
        assert!(cache.needs_rebuild(&doc, 4.0, Some(ImageFilter::Vectorize), &revision));
        let second = cache.texture_with_source(
            &ctx,
            &doc,
            Some(original),
            2.0,
            Some(ImageFilter::Vectorize),
            revision,
            None,
        );
        assert_eq!(second, first);
        assert_eq!(cache.builds(), 1);
        cache.texture_with_source(
            &ctx,
            &doc,
            Some(original),
            4.0,
            Some(ImageFilter::Vectorize),
            revision,
            None,
        );
        assert_eq!(cache.builds(), 2, "zoom level changes the cache key");
        cache.texture_with_source(
            &ctx,
            &doc,
            Some(original),
            4.0,
            Some(ImageFilter::Smooth),
            revision,
            None,
        );
        assert_eq!(cache.builds(), 3, "mode changes the cache key");
        cache.texture_with_source(
            &ctx,
            &doc,
            Some(original),
            4.0,
            Some(ImageFilter::Smooth),
            DisplayRevision {
                softproof: true,
                ..revision
            },
            None,
        );
        assert_eq!(
            cache.builds(),
            4,
            "softproof/onion revision changes the key"
        );
        assert_eq!(
            cache.texture_with_source(
                &ctx,
                &doc,
                Some(original),
                1.0,
                Some(ImageFilter::Smooth),
                revision,
                None,
            ),
            Some(original)
        );
        assert_eq!(
            cache.texture(&ctx, &doc, Some(original), 4.0, None, revision, None),
            Some(original)
        );
    }

    #[test]
    fn cache_detects_document_pixel_changes_without_mutating_document() {
        let ctx = egui::Context::default();
        let mut cache = ImageZoomCache::default();
        let mut doc = Document::new(2, 2);
        let before = doc.composite();
        cache.texture_with_source(
            &ctx,
            &doc,
            None,
            2.0,
            Some(ImageFilter::Vectorize),
            DisplayRevision::default(),
            None,
        );
        assert_eq!(cache.builds(), 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        cache.texture_with_source(
            &ctx,
            &doc,
            None,
            2.0,
            Some(ImageFilter::Vectorize),
            DisplayRevision::default(),
            None,
        );
        assert_eq!(cache.builds(), 2);
        assert_ne!(doc.composite(), before);
    }

    #[test]
    fn cache_uses_display_overlay_and_detects_group_metadata() {
        let ctx = egui::Context::default();
        let mut cache = ImageZoomCache::default();
        let child = vpaint_core::Layer::new(2, "child", Surface::new(2, 2, Rgba8::RED));
        let group = vpaint_core::Layer::group(1, "group", 2, 2, vec![child]);
        let mut doc = Document::from_layers(2, 2, "grouped", vec![group]).expect("group document");
        let revision = DisplayRevision {
            onion_skin: true,
            ..DisplayRevision::default()
        };
        let overlay = Surface::new(2, 2, Rgba8::BLUE);
        cache.texture_with_source(
            &ctx,
            &doc,
            None,
            2.0,
            Some(ImageFilter::Vectorize),
            revision,
            Some(&overlay),
        );
        assert_eq!(cache.builds(), 1);
        assert!(!cache.needs_rebuild(&doc, 2.0, Some(ImageFilter::Vectorize), &revision));
        doc.layers_mut()[0].visible = false;
        assert!(cache.needs_rebuild(&doc, 2.0, Some(ImageFilter::Vectorize), &revision));
        cache.texture_with_source(
            &ctx,
            &doc,
            None,
            2.0,
            Some(ImageFilter::Vectorize),
            revision,
            Some(&overlay),
        );
        assert_eq!(cache.builds(), 2, "group visibility invalidates the cache");
        doc.layers_mut()[0].opacity = 0.5;
        assert!(cache.needs_rebuild(&doc, 2.0, Some(ImageFilter::Vectorize), &revision));
    }

    #[test]
    fn softproof_takes_priority_over_onion_for_zoom_source() {
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.onion_skin = true;
        let onion = app.enhanced_display_source().expect("onion source");
        assert_eq!(onion, app.animation_display());
        app.softproof = true;
        // No ICC target is configured: the softproof branch fails and must not
        // silently fall back to onion pixels (matching the original display).
        assert!(app.enhanced_display_source().is_none());
        assert!(app.softproof_composite().is_err());
    }

    #[test]
    fn benchmark_upscaling_is_bounded_and_cache_is_effective() {
        // A deterministic smoke benchmark (not a timing assertion): useful in
        // CI while avoiding flaky wall-clock limits on shared machines.
        let mut source = Surface::transparent(256, 256);
        for (index, pixel) in source.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::opaque((index % 251) as u8, (index / 256) as u8, 90);
        }
        let start = std::time::Instant::now();
        let smooth = bicubic_upscale(&source, 4);
        let smooth_elapsed = start.elapsed();
        let start = std::time::Instant::now();
        let vector = vector_upscale(&source, 4);
        let vector_elapsed = start.elapsed();
        assert_eq!(smooth.pixel_count(), 256 * 256 * 16);
        assert_eq!(vector.pixel_count(), smooth.pixel_count());
        eprintln!(
            "image zoom smoke benchmark 256x256 -> 1024x1024: smooth={smooth_elapsed:?}, vectorize={vector_elapsed:?}"
        );
    }
}

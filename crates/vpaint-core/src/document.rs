use serde::{Deserialize, Serialize};

use crate::{
    blend::{BlendMode, blend_over},
    color::Rgba8,
    geom::{Point, Rect, Size},
    layer::{Layer, LayerId, LayerMask, LayerMeta},
    selection::Selection,
    surface::{ResampleFilter, Surface},
};

/// Hard upper bound for document/image dimensions (`vpaint-io` enforces the
/// same value when loading and saving).
pub const MAX_IMAGE_DIMENSION: u32 = 16384;

/// Default resolution (dots per inch) for new documents and legacy snapshots.
pub const DPI_DEFAULT: f32 = 96.0;
/// Smallest accepted resolution.
pub const DPI_MIN: f32 = 1.0;
/// Largest accepted resolution.
pub const DPI_MAX: f32 = 1000.0;

/// Clamp a DPI value into `[1, 1000]`; NaN becomes [`DPI_DEFAULT`],
/// infinities saturate.
pub fn sanitize_dpi(value: f32) -> f32 {
    if value.is_nan() {
        DPI_DEFAULT
    } else {
        value.clamp(DPI_MIN, DPI_MAX)
    }
}

/// Alignment of the existing canvas inside a new canvas size.
///
/// Used by [`Document::resize_canvas_anchored`]: the anchor decides where the old
/// pixels are kept when the canvas grows (transparent border on the other sides)
/// or which pixels are cropped when it shrinks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanvasAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl CanvasAnchor {
    /// Row-major order: top row, middle row, bottom row.
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::Top => "Top",
            Self::TopRight => "Top Right",
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
            Self::BottomLeft => "Bottom Left",
            Self::Bottom => "Bottom",
            Self::BottomRight => "Bottom Right",
        }
    }

    /// Offset of the old pixel `(0, 0)` inside the new canvas.
    ///
    /// Growing pads with transparency on the opposite side; shrinking keeps the
    /// matching part. Center uses Euclidean division, i.e. an odd size delta
    /// keeps `floor` of it on the top/left side.
    pub fn offset(self, old_width: u32, old_height: u32, new_width: u32, new_height: u32) -> Point {
        let dx = i64::from(new_width) - i64::from(old_width);
        let dy = i64::from(new_height) - i64::from(old_height);
        let horizontal = match self {
            Self::TopLeft | Self::Left | Self::BottomLeft => 0,
            Self::Top | Self::Center | Self::Bottom => dx.div_euclid(2),
            Self::TopRight | Self::Right | Self::BottomRight => dx,
        };
        let vertical = match self {
            Self::TopLeft | Self::Top | Self::TopRight => 0,
            Self::Left | Self::Center | Self::Right => dy.div_euclid(2),
            Self::BottomLeft | Self::Bottom | Self::BottomRight => dy,
        };
        Point::new(horizontal as i32, vertical as i32)
    }
}

impl std::fmt::Display for CanvasAnchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Normalize an arbitrary rotation into `[0, 360)`; NaN and infinities become 0.
fn normalize_degrees(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let mut normalized = degrees % 360.0;
    if normalized < 0.0 {
        normalized += 360.0;
    }
    normalized
}

/// Output canvas size for a free rotation, expanding to the rotated bounding box
/// and clamping to `[1, MAX_IMAGE_DIMENSION]`.
///
/// Multiples of 90 return the exact swapped/unchanged dimensions; every other
/// angle uses `ceil(|w cos| + |h sin|)` x `ceil(|w sin| + |h cos|)`.
pub fn rotated_canvas_size(width: u32, height: u32, degrees: f32) -> (u32, u32) {
    let degrees = normalize_degrees(degrees);
    let width = width.clamp(1, MAX_IMAGE_DIMENSION);
    let height = height.clamp(1, MAX_IMAGE_DIMENSION);
    if degrees == 90.0 || degrees == 270.0 {
        return (height, width);
    }
    if degrees == 0.0 || degrees == 180.0 {
        return (width, height);
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    let w = width as f32;
    let h = height as f32;
    let expanded_width = (w * cos + h * sin).ceil() as u32;
    let expanded_height = (w * sin + h * cos).ceil() as u32;
    (
        expanded_width.clamp(1, MAX_IMAGE_DIMENSION),
        expanded_height.clamp(1, MAX_IMAGE_DIMENSION),
    )
}

/// Bilinear sample of `source` at continuous pixel-index coordinates, returning
/// transparent for samples outside the surface.
fn sample_bilinear_transparent(source: &Surface, x: f32, y: f32) -> Rgba8 {
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let x0 = x0 as i64;
    let y0 = y0 as i64;
    let width = i64::from(source.width());
    let height = i64::from(source.height());
    let fetch = |px: i64, py: i64| -> [f32; 4] {
        if px < 0 || py < 0 || px >= width || py >= height {
            [0.0; 4]
        } else {
            source
                .get(Point::new(px as i32, py as i32))
                .expect("in-bounds sample")
                .to_premultiplied()
        }
    };
    let p00 = fetch(x0, y0);
    let p10 = fetch(x0 + 1, y0);
    let p01 = fetch(x0, y0 + 1);
    let p11 = fetch(x0 + 1, y0 + 1);
    let mut mixed = [0.0f32; 4];
    for (channel, slot) in mixed.iter_mut().enumerate() {
        let top = p00[channel] + (p10[channel] - p00[channel]) * tx;
        let bottom = p01[channel] + (p11[channel] - p01[channel]) * tx;
        *slot = top + (bottom - top) * ty;
    }
    Rgba8::from_premultiplied(mixed)
}

/// Rotate a surface clockwise by `degrees` around its centre into a new
/// `out_width` x `out_height` surface (inverse mapping, premultiplied bilinear).
fn rotate_surface_bilinear(
    source: &Surface,
    degrees: f32,
    out_width: u32,
    out_height: u32,
) -> Surface {
    let mut out = Surface::transparent(out_width, out_height);
    if source.is_empty() || out_width == 0 || out_height == 0 {
        return out;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let source_center_x = source.width() as f32 / 2.0;
    let source_center_y = source.height() as f32 / 2.0;
    let target_center_x = out_width as f32 / 2.0;
    let target_center_y = out_height as f32 / 2.0;
    for y in 0..out_height {
        for x in 0..out_width {
            let u = x as f32 + 0.5 - target_center_x;
            let v = y as f32 + 0.5 - target_center_y;
            // Inverse of the clockwise rotation.
            let source_u = cos * u + sin * v;
            let source_v = -sin * u + cos * v;
            let sample_x = source_u + source_center_x - 0.5;
            let sample_y = source_v + source_center_y - 0.5;
            let pixel = sample_bilinear_transparent(source, sample_x, sample_y);
            let position = y as usize * out_width as usize + x as usize;
            out.pixels_mut()[position] = pixel;
        }
    }
    out
}

/// Numeric zeros for quarter turns avoid a bounding rect that is artificially
/// rounded up by one pixel (`cos(90°)` is not exactly zero in f32).
fn snapped_sin_cos(degrees: f32) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let snap = |value: f32| {
        if value.abs() < 1e-6 {
            0.0
        } else if (value.abs() - 1.0).abs() < 1e-6 {
            value.signum()
        } else {
            value
        }
    };
    (snap(sin), snap(cos))
}

/// Combined rotate (clockwise, degrees) + uniform scale around the centre,
/// sampled with an inverse mapping into `out_width` x `out_height`.
fn transform_surface_bilinear(
    source: &Surface,
    degrees: f32,
    scale: f32,
    out_width: u32,
    out_height: u32,
) -> Surface {
    let mut out = Surface::transparent(out_width, out_height);
    if source.is_empty() || out_width == 0 || out_height == 0 {
        return out;
    }
    let (sin, cos) = snapped_sin_cos(degrees);
    let source_center_x = source.width() as f32 / 2.0;
    let source_center_y = source.height() as f32 / 2.0;
    let target_center_x = out_width as f32 / 2.0;
    let target_center_y = out_height as f32 / 2.0;
    let inverse_scale = 1.0 / scale;
    for y in 0..out_height {
        for x in 0..out_width {
            let u = x as f32 + 0.5 - target_center_x;
            let v = y as f32 + 0.5 - target_center_y;
            // Inverse clockwise rotation followed by the inverse scale.
            let source_u = (cos * u + sin * v) * inverse_scale;
            let source_v = (-sin * u + cos * v) * inverse_scale;
            let sample_x = source_center_x + source_u - 0.5;
            let sample_y = source_center_y + source_v - 0.5;
            let pixel = sample_bilinear_transparent(source, sample_x, sample_y);
            let position = y as usize * out_width as usize + x as usize;
            out.pixels_mut()[position] = pixel;
        }
    }
    out
}

/// Free rotate (clockwise degrees) + uniform scale of a surface around its
/// centre, expanded to the transformed bounding box instead of a fixed canvas.
///
/// Returns the transformed surface plus the offset of its top-left corner
/// relative to the source's top-left corner (source pixel units, fractional).
/// This is the basis for floating-paste transforms: the caller places the
/// result at `position + offset`. `None` for empty/invalid input.
pub fn transform_surface_free(
    source: &Surface,
    degrees: f32,
    scale: f32,
) -> Option<(Surface, f32, f32)> {
    if source.is_empty() || !degrees.is_finite() || !scale.is_finite() {
        return None;
    }
    let scale = scale.clamp(0.01, 16.0);
    if degrees == 0.0 && scale == 1.0 {
        return Some((source.clone(), 0.0, 0.0));
    }
    let w = source.width() as f32;
    let h = source.height() as f32;
    let (sin, cos) = snapped_sin_cos(degrees);
    // Forward map of the centre-relative corners: scale after clockwise
    // rotation, matching the inverse mapping in `transform_surface_bilinear`.
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (u, v) in [
        (-w / 2.0, -h / 2.0),
        (w / 2.0, -h / 2.0),
        (-w / 2.0, h / 2.0),
        (w / 2.0, h / 2.0),
    ] {
        let x = (cos * u - sin * v) * scale;
        let y = (sin * u + cos * v) * scale;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let out_width = ((max_x - min_x).ceil() as u32).clamp(1, MAX_IMAGE_DIMENSION);
    let out_height = ((max_y - min_y).ceil() as u32).clamp(1, MAX_IMAGE_DIMENSION);
    let transformed = transform_surface_bilinear(source, degrees, scale, out_width, out_height);
    // The transformed content stays centred: its top-left sits at
    // centre - out/2 relative to the source top-left.
    let offset_x = w / 2.0 - out_width as f32 / 2.0;
    let offset_y = h / 2.0 - out_height as f32 / 2.0;
    Some((transformed, offset_x, offset_y))
}

/// Free affine/perspective transform around the source centre. Shear values
/// are dimensionless; perspective is clamped away from the singular point.
pub fn freeform_output_dimensions(
    width: u32,
    height: u32,
    degrees: f32,
    scale: f32,
    shear_x: f32,
    shear_y: f32,
    perspective: f32,
) -> Option<(u32, u32)> {
    freeform_output_dimensions_xy(
        width,
        height,
        degrees,
        scale,
        scale,
        shear_x,
        shear_y,
        perspective,
    )
}

pub fn freeform_output_dimensions_xy(
    width: u32,
    height: u32,
    degrees: f32,
    scale_x: f32,
    scale_y: f32,
    shear_x: f32,
    shear_y: f32,
    perspective: f32,
) -> Option<(u32, u32)> {
    if width == 0
        || height == 0
        || !degrees.is_finite()
        || !scale_x.is_finite()
        || !scale_y.is_finite()
    {
        return None;
    }
    let scale_x = scale_x.clamp(0.01, 16.0);
    let scale_y = scale_y.clamp(0.01, 16.0);
    let shear_x = shear_x.clamp(-8.0, 8.0);
    let shear_y = shear_y.clamp(-8.0, 8.0);
    let perspective = if perspective.is_finite() {
        perspective.clamp(-0.9, 0.9)
    } else {
        0.0
    };
    let (sin, cos) = snapped_sin_cos(degrees);
    let width = width as f32;
    let height = height as f32;
    let forward = |u: f32, v: f32| {
        let w = (1.0 + perspective * u / (width / 2.0).max(1.0)).max(0.1);
        (
            (cos * u - sin * v + shear_x * v) * scale_x / w,
            (sin * u + cos * v + shear_y * u) * scale_y / w,
        )
    };
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (u, v) in [
        (-width / 2.0, -height / 2.0),
        (width / 2.0, -height / 2.0),
        (width / 2.0, height / 2.0),
        (-width / 2.0, height / 2.0),
    ] {
        let (x, y) = forward(u, v);
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    Some((
        ((max_x - min_x).ceil() as u32).clamp(1, MAX_IMAGE_DIMENSION),
        ((max_y - min_y).ceil() as u32).clamp(1, MAX_IMAGE_DIMENSION),
    ))
}

pub fn transform_surface_freeform(
    source: &Surface,
    degrees: f32,
    scale: f32,
    shear_x: f32,
    shear_y: f32,
    perspective: f32,
    nearest: bool,
) -> Option<(Surface, f32, f32)> {
    transform_surface_freeform_xy(
        source,
        degrees,
        scale,
        scale,
        shear_x,
        shear_y,
        perspective,
        nearest,
    )
}

pub fn transform_surface_freeform_xy(
    source: &Surface,
    degrees: f32,
    scale_x: f32,
    scale_y: f32,
    shear_x: f32,
    shear_y: f32,
    perspective: f32,
    nearest: bool,
) -> Option<(Surface, f32, f32)> {
    if shear_x == 0.0 && shear_y == 0.0 && perspective == 0.0 && scale_x == scale_y {
        return transform_surface_free(source, degrees, scale_x);
    }
    if source.is_empty() || !degrees.is_finite() || !scale_x.is_finite() || !scale_y.is_finite() {
        return None;
    }
    let scale_x = scale_x.clamp(0.01, 16.0);
    let scale_y = scale_y.clamp(0.01, 16.0);
    let shear_x = shear_x.clamp(-8.0, 8.0);
    let shear_y = shear_y.clamp(-8.0, 8.0);
    let perspective = if perspective.is_finite() {
        perspective.clamp(-0.9, 0.9)
    } else {
        0.0
    };
    let width = source.width() as f32;
    let height = source.height() as f32;
    let (out_width, out_height) = freeform_output_dimensions_xy(
        source.width(),
        source.height(),
        degrees,
        scale_x,
        scale_y,
        shear_x,
        shear_y,
        perspective,
    )?;
    let (sin, cos) = snapped_sin_cos(degrees);
    let target_cx = out_width as f32 / 2.0;
    let target_cy = out_height as f32 / 2.0;
    let a = cos * scale_x;
    let b = (shear_x - sin) * scale_x;
    let c = (sin + shear_y * cos) * scale_y;
    let d = cos * scale_y;
    let det = a * d - b * c;
    if det.abs() < 1e-6 {
        return None;
    }
    let perspective_k = perspective / (width / 2.0).max(1.0);
    let mut out = Surface::transparent(out_width, out_height);
    for y in 0..out_height {
        let ty = y as f32 + 0.5 - target_cy;
        let start = y as usize * out_width as usize;
        let row = &mut out.pixels_mut()[start..start + out_width as usize];
        for (x, slot) in row.iter_mut().enumerate() {
            let tx = x as f32 + 0.5 - target_cx;
            let (u, v) = if perspective == 0.0 {
                ((d * tx - b * ty) / det, (-c * tx + a * ty) / det)
            } else {
                let row_a = a - tx * perspective_k;
                let row_c = c - ty * perspective_k;
                let row_d = d;
                let denominator = row_a * row_d - b * row_c;
                if !denominator.is_finite() || denominator.abs() < 1e-12 {
                    *slot = Rgba8::TRANSPARENT;
                    continue;
                }
                (
                    (tx * row_d - b * ty) / denominator,
                    (row_a * ty - tx * row_c) / denominator,
                )
            };
            let sx = u + width / 2.0 - 0.5;
            let sy = v + height / 2.0 - 0.5;
            let pixel = if nearest {
                source
                    .get(Point::new(sx.round() as i32, sy.round() as i32))
                    .unwrap_or(Rgba8::TRANSPARENT)
            } else {
                sample_bilinear_transparent(source, sx, sy)
            };
            *slot = pixel;
        }
    }
    Some((
        out,
        width / 2.0 - out_width as f32 / 2.0,
        height / 2.0 - out_height as f32 / 2.0,
    ))
}

/// Bounded coarse preview with the exact full-resolution output dimensions.
/// Only at most `max_pixels` source samples use the freeform solver; the coarse
/// result is nearest-rasterized to that frame. Final commit uses the full path.
pub fn transform_surface_freeform_preview(
    source: &Surface,
    degrees: f32,
    scale: f32,
    shear_x: f32,
    shear_y: f32,
    perspective: f32,
    nearest: bool,
    max_pixels: usize,
) -> Option<(Surface, f32, f32)> {
    transform_surface_freeform_preview_xy(
        source,
        degrees,
        scale,
        scale,
        shear_x,
        shear_y,
        perspective,
        nearest,
        max_pixels,
    )
}

pub fn transform_surface_freeform_preview_xy(
    source: &Surface,
    degrees: f32,
    scale_x: f32,
    scale_y: f32,
    shear_x: f32,
    shear_y: f32,
    perspective: f32,
    nearest: bool,
    max_pixels: usize,
) -> Option<(Surface, f32, f32)> {
    let (width, height) = freeform_output_dimensions_xy(
        source.width(),
        source.height(),
        degrees,
        scale_x,
        scale_y,
        shear_x,
        shear_y,
        perspective,
    )?;
    let max_pixels = max_pixels.clamp(1, 262_144);
    if source.pixels().len() <= max_pixels {
        return transform_surface_freeform_xy(
            source,
            degrees,
            scale_x,
            scale_y,
            shear_x,
            shear_y,
            perspective,
            nearest,
        );
    }
    let factor = (source.pixels().len() as f32 / max_pixels as f32)
        .sqrt()
        .ceil()
        .max(1.0) as u32;
    let small = source.resampled(
        source.width().div_ceil(factor),
        source.height().div_ceil(factor),
        ResampleFilter::Nearest,
    );
    let (small, _, _) = transform_surface_freeform_xy(
        &small,
        degrees,
        scale_x,
        scale_y,
        shear_x,
        shear_y,
        perspective,
        true,
    )?;
    Some((
        small.resampled(width, height, ResampleFilter::Nearest),
        source.width() as f32 / 2.0 - width as f32 / 2.0,
        source.height() as f32 / 2.0 - height as f32 / 2.0,
    ))
}

/// Place `surface` centred inside a `width` x `height` canvas, cropping or
/// padding with transparency as needed. Same-size input is returned unchanged.
fn center_into(surface: Surface, width: u32, height: u32) -> Surface {
    if surface.width() == width && surface.height() == height {
        return surface;
    }
    let mut out = Surface::transparent(width, height);
    let offset_x = (i64::from(width) - i64::from(surface.width())).div_euclid(2) as i32;
    let offset_y = (i64::from(height) - i64::from(surface.height())).div_euclid(2) as i32;
    out.copy_from(&surface, Point::new(offset_x, offset_y));
    out
}

/// Composite a layer tree (bottom to top) into a fresh transparent surface.
fn composite_layers(layers: &[Layer], width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    for layer in layers {
        if layer.visible
            && layer.adjustment_enabled
            && let Some(spec) = layer.adjustment
        {
            let adjusted = crate::effects::apply_effect(&out, &spec);
            for (pixel, adjusted) in out.pixels_mut().iter_mut().zip(adjusted.pixels()) {
                *pixel = blend_over(*pixel, *adjusted, BlendMode::Normal, layer.opacity);
            }
            continue;
        }
        if !layer.visible || layer.opacity <= 0.0 {
            continue;
        }
        if layer.is_group() {
            let group_surface = composite_layers(&layer.children, width, height);
            composite_over(&mut out, &group_surface, layer.blend_mode, layer.opacity);
        } else {
            let masked = layer.masked_surface();
            composite_over(&mut out, &masked, layer.blend_mode, layer.opacity);
        }
    }
    out
}

/// Blend `source` over `destination` with the layer's blend mode/opacity.
fn composite_over(
    destination: &mut Surface,
    source: &Surface,
    blend_mode: BlendMode,
    opacity: f32,
) {
    for (dst, src) in destination.pixels_mut().iter_mut().zip(source.pixels()) {
        *dst = blend_over(*dst, *src, blend_mode, opacity);
    }
}

/// Number of layer nodes in the tree (groups included).
fn count_layers(layers: &[Layer]) -> usize {
    layers
        .iter()
        .map(|layer| 1 + count_layers(&layer.children))
        .sum()
}

/// Highest layer id in the tree (0 when empty).
fn max_layer_id(layers: &[Layer]) -> LayerId {
    layers
        .iter()
        .map(|layer| layer.id.max(max_layer_id(&layer.children)))
        .max()
        .unwrap_or(0)
}

/// Assign fresh ids to `layer` and its children.
fn assign_fresh_ids(layer: &mut Layer, next_id: &mut LayerId) {
    layer.id = *next_id;
    *next_id += 1;
    for child in &mut layer.children {
        assign_fresh_ids(child, next_id);
    }
}

fn ai_upscale_layers<F>(
    layers: &mut [Layer],
    doc_width: u32,
    doc_height: u32,
    factor: u32,
    scope: crate::ai_upscale::AiUpscaleScope,
    active_id: crate::layer::LayerId,
    selection: Option<&crate::selection::Selection>,
    upscale: &mut F,
) -> Result<(), crate::ai_upscale::AiUpscaleError>
where
    F: FnMut(&Surface, u32) -> Result<Surface, crate::ai_upscale::AiUpscaleError>,
{
    use crate::ai_upscale::AiUpscaleScope;
    use crate::surface::ResampleFilter;

    let (out_w, out_h) = crate::ai_upscale::output_size(doc_width, doc_height, factor)?;
    for layer in layers.iter_mut() {
        if layer.surface.width() != doc_width || layer.surface.height() != doc_height {
            layer.surface =
                layer
                    .surface
                    .resampled(doc_width, doc_height, ResampleFilter::Bilinear);
        }
        let cnn = !layer.is_group() && (scope == AiUpscaleScope::Document || layer.id == active_id);
        if cnn {
            layer.surface = crate::ai_upscale::upscale_layer_surface(
                &layer.surface,
                factor,
                selection,
                &mut *upscale,
            )?;
        } else {
            layer.surface = layer
                .surface
                .resampled(out_w, out_h, ResampleFilter::Bilinear);
        }
        if let Some(mask) = layer.mask.as_mut() {
            mask.surface = mask
                .surface
                .resampled(out_w, out_h, ResampleFilter::Bilinear);
        }
        ai_upscale_layers(
            &mut layer.children,
            doc_width,
            doc_height,
            factor,
            scope,
            active_id,
            selection,
            upscale,
        )?;
    }
    Ok(())
}

/// Apply `transform` to every layer/mask surface in the tree (groups included).
fn for_each_surface_mut(layers: &mut [Layer], transform: &mut impl FnMut(&mut Surface)) {
    for layer in layers {
        transform(&mut layer.surface);
        if let Some(mask) = layer.mask.as_mut() {
            transform(&mut mask.surface);
        }
        for_each_surface_mut(&mut layer.children, transform);
    }
}

/// Crop every surface in the tree; returns `false` if any crop was impossible.
fn crop_layers(layers: &mut [Layer], clip: Rect) -> bool {
    for layer in layers {
        let Some(cropped) = layer.surface.cropped(clip) else {
            return false;
        };
        layer.surface = cropped;
        if let Some(mask) = layer.mask.as_mut() {
            let Some(cropped) = mask.surface.cropped(clip) else {
                return false;
            };
            mask.surface = cropped;
        }
        if !crop_layers(&mut layer.children, clip) {
            return false;
        }
    }
    true
}

/// Validate that every layer surface in the tree matches the document size.
fn layer_sizes_match(layers: &[Layer], width: u32, height: u32) -> bool {
    layers.iter().all(|layer| {
        layer.surface.width() == width
            && layer.surface.height() == height
            && layer
                .mask
                .as_ref()
                .is_none_or(|mask| mask.surface.width() == width && mask.surface.height() == height)
            && layer_sizes_match(&layer.children, width, height)
    })
}

/// Recursive metadata conversion for the UI/project format.
fn layer_meta_of(layer: &Layer) -> LayerMeta {
    LayerMeta {
        id: layer.id,
        name: layer.name.clone(),
        visible: layer.visible,
        opacity: layer.opacity,
        blend_mode: layer.blend_mode,
        is_group: layer.is_group(),
        children: layer.children.iter().map(layer_meta_of).collect(),
    }
}

/// One borrowed entry in the flattened render list. Metadata stays borrowed;
/// only mask/group surfaces use owned storage when compositing requires it.
#[derive(Clone, Debug)]
pub struct RenderLayerRef<'a> {
    layer: &'a Layer,
    pub surface: Cow<'a, Surface>,
}

impl<'a> RenderLayerRef<'a> {
    pub fn id(&self) -> LayerId {
        self.layer.id
    }

    pub fn name(&self) -> &'a str {
        &self.layer.name
    }

    pub fn visible(&self) -> bool {
        self.layer.visible
    }

    pub fn opacity(&self) -> f32 {
        self.layer.opacity
    }

    pub fn blend_mode(&self) -> BlendMode {
        self.layer.blend_mode
    }

    pub fn revision(&self) -> crate::layer::LayerRevision {
        self.layer.render_revision()
    }

    pub fn into_owned(self) -> Layer {
        if self.layer.is_group() {
            let mut layer = Layer::new(
                self.layer.id,
                self.layer.name.clone(),
                self.surface.into_owned(),
            );
            layer.visible = self.layer.visible;
            layer.opacity = self.layer.opacity;
            layer.blend_mode = self.layer.blend_mode;
            layer
        } else {
            let mut layer = self.layer.clone();
            layer.surface = self.surface.into_owned();
            layer
        }
    }
}

/// A layered image document. The CPU copy is the source of truth for undo/redo
/// and saving; the GPU compositor only consumes it.
///
/// The top-level `layers` vector is ordered bottom to top. A layer is either a
/// bitmap or a group with bitmap children (one nesting level in v0.4). The
/// active layer is addressed by [`Self::active_path`]: `[top]` for a top-level
/// layer or `[top, child]` for a layer inside a group.
#[derive(Clone, Debug)]
pub struct Document {
    width: u32,
    height: u32,
    layers: Vec<Layer>,
    active_path: Vec<usize>,
    selection: Option<Selection>,
    next_layer_id: LayerId,
    pub name: String,
    dpi_x: f32,
    dpi_y: f32,
}

/// Immutable deep copy of a [`Document`]. The history stack stores these; layer
/// surfaces (including group children) are cloned, so snapshots are independent
/// of later edits.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentSnapshot {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<Layer>,
    pub active_path: Vec<usize>,
    /// Legacy top-level active index (`active_path[0]`); kept for compatibility
    /// with older callers. [`Document::restore`] prefers `active_path` when set.
    pub active_layer: usize,
    pub selection: Option<Selection>,
    pub next_layer_id: LayerId,
    pub name: String,
    /// Horizontal resolution in DPI (defaults to [`DPI_DEFAULT`] for snapshots
    /// created by older versions).
    pub dpi_x: f32,
    /// Vertical resolution in DPI.
    pub dpi_y: f32,
}

/// Fixed overhead estimate for one [`DocumentSnapshot`] (metadata, vectors,
/// struct headers). Documented approximation used by the history memory limit.
pub const SNAPSHOT_OVERHEAD_BYTES: u64 = 128;
/// Fixed overhead estimate for one [`Layer`] (metadata and struct header).
pub const LAYER_OVERHEAD_BYTES: u64 = 128;
/// Fixed overhead estimate for one [`Selection`] mask (its struct header).
pub const SELECTION_OVERHEAD_BYTES: u64 = 64;

/// Estimated heap size of a [`DocumentSnapshot`] in bytes.
///
/// The estimate is deterministic and intentionally shallow: it counts
/// [`SNAPSHOT_OVERHEAD_BYTES`] + the document name + `8` bytes per
/// `active_path` entry + every layer recursively + the selection mask bytes.
///
/// Per layer: [`LAYER_OVERHEAD_BYTES`] + layer name length + `pixels * 4` bytes
/// of surface + all group children recursively. A present selection adds
/// [`SELECTION_OVERHEAD_BYTES`] + `width * height` mask bytes. Allocator
/// bookkeeping, `Vec` spare capacity and string capacities are not modelled.
pub fn snapshot_bytes(snapshot: &DocumentSnapshot) -> u64 {
    let mut bytes = SNAPSHOT_OVERHEAD_BYTES
        + snapshot.name.len() as u64
        + snapshot.active_path.len() as u64 * 8;
    bytes += snapshot.layers.iter().map(layer_bytes).sum::<u64>();
    if let Some(selection) = &snapshot.selection {
        bytes +=
            SELECTION_OVERHEAD_BYTES + u64::from(selection.width()) * u64::from(selection.height());
    }
    bytes
}

fn layer_bytes(layer: &Layer) -> u64 {
    LAYER_OVERHEAD_BYTES
        + layer.name.len() as u64
        + layer.surface.as_bytes().len() as u64
        + layer
            .mask
            .as_ref()
            .map_or(0, |mask| mask.surface.as_bytes().len() as u64)
        + layer.adjustment.map_or(0, |spec| {
            serde_json::to_vec(&spec).map_or(0, |bytes| bytes.len() as u64)
        })
        + layer.children.iter().map(layer_bytes).sum::<u64>()
}

/// Magic header of the binary snapshot codec.
const SNAPSHOT_CODEC_MAGIC: [u8; 4] = *b"VPSS";
/// Version of the binary snapshot codec.
pub const SNAPSHOT_CODEC_VERSION: u8 = 3;
/// Upper bound for a snapshot name (document or layer) in the codec.
const SNAPSHOT_MAX_NAME_BYTES: usize = 1 << 20;
/// Upper bound for the number of layers / children in one snapshot.
const SNAPSHOT_MAX_LAYERS: usize = 4096;
/// Upper bound for `active_path` entries.
const SNAPSHOT_MAX_PATH: usize = 4096;
/// Maximum nesting depth accepted by the snapshot decoder (the document model
/// only supports one group level; deeper trees are rejected).
const SNAPSHOT_MAX_DEPTH: u32 = 64;

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Encode a [`DocumentSnapshot`] into the compact binary codec used by the
/// compressed history.
///
/// The format is versioned (magic `VPSS`, version byte) and contains the
/// document dimensions, name, DPI, active path (plus the legacy active index),
/// `next_layer_id`, the recursive layer tree (id, name, visible flag, group
/// flag, opacity, blend mode, surface pixels, children), and the optional
/// selection mask and bytes. `decode_snapshot` is its strict inverse.
pub fn encode_snapshot(snapshot: &DocumentSnapshot) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&SNAPSHOT_CODEC_MAGIC);
    out.push(SNAPSHOT_CODEC_VERSION);
    push_u32(&mut out, snapshot.width);
    push_u32(&mut out, snapshot.height);
    push_u64(&mut out, snapshot.next_layer_id);
    out.extend_from_slice(&snapshot.dpi_x.to_bits().to_le_bytes());
    out.extend_from_slice(&snapshot.dpi_y.to_bits().to_le_bytes());
    encode_string(&mut out, &snapshot.name);
    push_u32(&mut out, snapshot.active_path.len() as u32);
    for entry in &snapshot.active_path {
        push_u32(&mut out, *entry as u32);
    }
    push_u32(&mut out, snapshot.active_layer as u32);
    push_u32(&mut out, snapshot.layers.len() as u32);
    for layer in &snapshot.layers {
        encode_layer(&mut out, layer);
    }
    match &snapshot.selection {
        None => out.push(0),
        Some(selection) => {
            out.push(1);
            push_u32(&mut out, selection.width());
            push_u32(&mut out, selection.height());
            out.extend_from_slice(selection.mask());
        }
    }
    out
}

fn encode_string(out: &mut Vec<u8>, value: &str) {
    push_u32(out, value.len() as u32);
    out.extend_from_slice(value.as_bytes());
}

fn encode_layer(out: &mut Vec<u8>, layer: &Layer) {
    push_u64(out, layer.id);
    let mut flags = 0u8;
    if layer.visible {
        flags |= 1;
    }
    if layer.is_group() {
        flags |= 2;
    }
    out.push(flags);
    out.extend_from_slice(&layer.opacity.to_bits().to_le_bytes());
    push_u32(out, layer.blend_mode.shader_id());
    encode_string(out, &layer.name);
    push_u32(out, layer.surface.width());
    push_u32(out, layer.surface.height());
    out.extend_from_slice(layer.surface.as_bytes());
    out.push(u8::from(layer.mask.is_some()));
    if let Some(mask) = &layer.mask {
        push_u32(out, mask.surface.width());
        push_u32(out, mask.surface.height());
        out.extend_from_slice(mask.surface.as_bytes());
        out.extend_from_slice(&mask.density.to_bits().to_le_bytes());
        out.extend_from_slice(&mask.feather.to_bits().to_le_bytes());
        let mut flags = 0u8;
        if mask.invert {
            flags |= 1;
        }
        if mask.enabled {
            flags |= 2;
        }
        out.push(flags);
    }
    out.push(u8::from(layer.adjustment.is_some()));
    if let Some(spec) = layer.adjustment {
        let encoded = serde_json::to_string(&spec).expect("effect serialization");
        encode_string(out, &encoded);
    }
    out.push(u8::from(layer.adjustment_enabled));
    push_u32(out, layer.children.len() as u32);
    for child in &layer.children {
        encode_layer(out, child);
    }
}

/// Decode a snapshot produced by [`encode_snapshot`].
///
/// Returns `None` for any malformed input (bad magic/version, truncation,
/// trailing bytes, out-of-range dimensions/counts/strings, unknown blend modes,
/// invalid selection masks, nested groups or non-finite metadata) instead of
/// panicking.
pub fn decode_snapshot(bytes: &[u8]) -> Option<DocumentSnapshot> {
    let mut reader = SnapshotReader {
        data: bytes,
        position: 0,
    };
    if reader.take(4)? != SNAPSHOT_CODEC_MAGIC {
        return None;
    }
    let version = reader.take_u8()?;
    if !(1..=SNAPSHOT_CODEC_VERSION).contains(&version) {
        return None;
    }
    let width = reader.take_u32()?;
    let height = reader.take_u32()?;
    if !valid_snapshot_dimension(width) || !valid_snapshot_dimension(height) {
        return None;
    }
    let next_layer_id = reader.take_u64()?;
    let dpi_x = reader.take_f32()?;
    let dpi_y = reader.take_f32()?;
    if !dpi_x.is_finite() || !dpi_y.is_finite() {
        return None;
    }
    let name = reader.take_string()?;
    let path_len = reader.take_u32()? as usize;
    if path_len > SNAPSHOT_MAX_PATH {
        return None;
    }
    let mut active_path = Vec::with_capacity(path_len);
    for _ in 0..path_len {
        active_path.push(reader.take_u32()? as usize);
    }
    let active_layer = reader.take_u32()? as usize;
    let layer_count = reader.take_u32()? as usize;
    if layer_count == 0 || layer_count > SNAPSHOT_MAX_LAYERS {
        return None;
    }
    let mut layers = Vec::with_capacity(layer_count);
    for _ in 0..layer_count {
        layers.push(decode_layer(&mut reader, 0, version)?);
    }
    let selection = match reader.take_u8()? {
        0 => None,
        1 => {
            let selection_width = reader.take_u32()?;
            let selection_height = reader.take_u32()?;
            if !valid_snapshot_dimension(selection_width)
                || !valid_snapshot_dimension(selection_height)
            {
                return None;
            }
            let len = u64::from(selection_width) * u64::from(selection_height);
            let mask = reader.take(len as usize)?.to_vec();
            Selection::from_mask(selection_width, selection_height, mask)
        }
        _ => return None,
    };
    if reader.position != bytes.len() {
        return None;
    }
    Some(DocumentSnapshot {
        width,
        height,
        layers,
        active_path,
        active_layer,
        selection,
        next_layer_id,
        name,
        dpi_x,
        dpi_y,
    })
}

fn valid_snapshot_dimension(value: u32) -> bool {
    u64::from(value) <= u64::from(MAX_IMAGE_DIMENSION)
}

fn decode_layer(reader: &mut SnapshotReader<'_>, depth: u32, version: u8) -> Option<Layer> {
    if depth > SNAPSHOT_MAX_DEPTH {
        return None;
    }
    let id = reader.take_u64()?;
    let flags = reader.take_u8()?;
    if flags & !0b11 != 0 {
        return None;
    }
    let visible = flags & 1 != 0;
    let is_group = flags & 2 != 0;
    let opacity = reader.take_f32()?;
    if !opacity.is_finite() {
        return None;
    }
    let blend_mode = BlendMode::from_shader_id(reader.take_u32()?)?;
    let name = reader.take_string()?;
    let surface_width = reader.take_u32()?;
    let surface_height = reader.take_u32()?;
    if !valid_snapshot_dimension(surface_width) || !valid_snapshot_dimension(surface_height) {
        return None;
    }
    let pixel_count = u64::from(surface_width) * u64::from(surface_height);
    let byte_count = pixel_count.checked_mul(4)?;
    if byte_count > reader.remaining() as u64 {
        return None;
    }
    let raw = reader.take(byte_count as usize)?;
    let pixels = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| Rgba8::new(chunk[0], chunk[1], chunk[2], chunk[3]))
        .collect::<Vec<_>>();
    let surface = Surface::from_pixels(surface_width, surface_height, pixels)?;
    let mask = if version >= 2 && reader.take_u8()? != 0 {
        let width = reader.take_u32()?;
        let height = reader.take_u32()?;
        if !valid_snapshot_dimension(width)
            || !valid_snapshot_dimension(height)
            || width != surface_width
            || height != surface_height
        {
            return None;
        }
        let byte_count = u64::from(width)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?;
        if byte_count > reader.remaining() as u64 {
            return None;
        }
        let bytes = reader.take(byte_count as usize)?;
        let pixels = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| Rgba8::new(p[0], p[1], p[2], p[3]))
            .collect();
        let surface = Surface::from_pixels(width, height, pixels)?;
        let density = reader.take_f32()?;
        let feather = reader.take_f32()?;
        let flags = reader.take_u8()?;
        if !density.is_finite() || !feather.is_finite() || flags & !0b11 != 0 {
            return None;
        }
        Some(LayerMask {
            surface,
            density,
            feather,
            invert: flags & 1 != 0,
            enabled: flags & 2 != 0,
        })
    } else {
        None
    };
    let (adjustment, adjustment_enabled) = if version >= 3 {
        let adjustment = if reader.take_u8()? != 0 {
            let encoded = reader.take_string()?;
            Some(serde_json::from_str(&encoded).ok()?)
        } else {
            None
        };
        (adjustment, reader.take_u8()? != 0)
    } else {
        (None, true)
    };
    let child_count = reader.take_u32()? as usize;
    if !is_group && child_count != 0 {
        return None;
    }
    if child_count > SNAPSHOT_MAX_LAYERS {
        return None;
    }
    let mut children = Vec::with_capacity(child_count);
    for _ in 0..child_count {
        children.push(decode_layer(reader, depth + 1, version)?);
    }
    if children.iter().any(Layer::is_group) {
        // The document model supports exactly one group level.
        return None;
    }
    let mut layer = if is_group {
        let mut group = Layer::group(id, name, surface_width, surface_height, children);
        group.surface = surface;
        group
    } else {
        Layer::new(id, name, surface)
    };
    layer.visible = visible;
    layer.opacity = opacity;
    layer.blend_mode = blend_mode;
    layer.mask = mask;
    layer.adjustment = adjustment;
    layer.adjustment_enabled = adjustment_enabled;
    Some(layer)
}

struct SnapshotReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> SnapshotReader<'a> {
    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.position)
    }

    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(len)?;
        let slice = self.data.get(self.position..end)?;
        self.position = end;
        Some(slice)
    }

    fn take_u8(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn take_u32(&mut self) -> Option<u32> {
        let bytes = self.take(4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn take_u64(&mut self) -> Option<u64> {
        let bytes = self.take(8)?;
        Some(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn take_f32(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.take_u32()?))
    }

    fn take_string(&mut self) -> Option<String> {
        let len = self.take_u32()? as usize;
        if len > SNAPSHOT_MAX_NAME_BYTES {
            return None;
        }
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).ok()
    }
}

impl Document {
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let background = Layer::new(1, "Background", Surface::new(width, height, Rgba8::WHITE));
        Self {
            width,
            height,
            layers: vec![background],
            active_path: vec![0],
            selection: None,
            next_layer_id: 2,
            name: "Untitled".into(),
            dpi_x: DPI_DEFAULT,
            dpi_y: DPI_DEFAULT,
        }
    }

    /// Create a document with an explicit resolution (DPI). The values are
    /// sanitized with [`sanitize_dpi`] (clamped to `[1, 1000]`, NaN -> 96).
    pub fn new_with_dpi(width: u32, height: u32, dpi_x: f32, dpi_y: f32) -> Self {
        let mut document = Self::new(width, height);
        document.set_dpi(dpi_x, dpi_y);
        document
    }

    pub fn from_surface(surface: Surface, name: impl Into<String>) -> Self {
        let width = surface.width();
        let height = surface.height();
        let layer = Layer::new(1, "Background", surface);
        Self {
            width,
            height,
            layers: vec![layer],
            active_path: vec![0],
            selection: None,
            next_layer_id: 2,
            name: name.into(),
            dpi_x: DPI_DEFAULT,
            dpi_y: DPI_DEFAULT,
        }
    }

    /// Build a document from already composited layer surfaces. All layers must
    /// match the document size; returns `None` otherwise.
    pub fn from_layers(
        width: u32,
        height: u32,
        name: impl Into<String>,
        layers: Vec<Layer>,
    ) -> Option<Self> {
        if width == 0 || height == 0 || layers.is_empty() {
            return None;
        }
        if !layer_sizes_match(&layers, width, height) {
            return None;
        }
        let next_layer_id = max_layer_id(&layers) + 1;
        Some(Self {
            width,
            height,
            layers,
            active_path: vec![0],
            selection: None,
            next_layer_id,
            name: name.into(),
            dpi_x: DPI_DEFAULT,
            dpi_y: DPI_DEFAULT,
        })
    }

    /// Current resolution in DPI as `(x, y)`.
    pub fn dpi(&self) -> (f32, f32) {
        (self.dpi_x, self.dpi_y)
    }

    /// Horizontal resolution in DPI.
    pub fn dpi_x(&self) -> f32 {
        self.dpi_x
    }

    /// Vertical resolution in DPI.
    pub fn dpi_y(&self) -> f32 {
        self.dpi_y
    }

    /// Set the resolution in DPI. Both values are clamped into `[1, 1000]`;
    /// NaN becomes [`DPI_DEFAULT`]. Pixel data, size and layers are untouched.
    pub fn set_dpi(&mut self, dpi_x: f32, dpi_y: f32) {
        self.dpi_x = sanitize_dpi(dpi_x);
        self.dpi_y = sanitize_dpi(dpi_y);
    }

    pub fn replace_layers(&mut self, layers: Vec<Layer>) -> bool {
        if layers.is_empty() || !layer_sizes_match(&layers, self.width, self.height) {
            return false;
        }
        self.layers = layers;
        self.active_path = vec![0];
        self.next_layer_id = max_layer_id(&self.layers) + 1;
        self.selection = None;
        true
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// Top-level layers, bottom to top (groups included).
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn layers_mut(&mut self) -> &mut [Layer] {
        &mut self.layers
    }

    /// Number of top-level entries.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Total number of layer nodes including group children (groups count as
    /// one node themselves).
    pub fn total_layer_count(&self) -> usize {
        count_layers(&self.layers)
    }

    pub fn layer(&self, index: usize) -> Option<&Layer> {
        self.layers.get(index)
    }

    pub fn layer_mut(&mut self, index: usize) -> Option<&mut Layer> {
        self.layers.get_mut(index)
    }

    // ------------------------------------------------------------- active path

    /// Active path: `[top]` or `[top, child]` for a layer inside a group.
    pub fn active_path(&self) -> &[usize] {
        &self.active_path
    }

    /// Set and validate the active path. Returns `false` (no change) for an
    /// empty path, more than one nesting level, or invalid indices.
    pub fn set_active_path(&mut self, path: &[usize]) -> bool {
        if path.is_empty() || path.len() > 2 || path[0] >= self.layers.len() {
            return false;
        }
        if path.len() == 2 {
            let group = &self.layers[path[0]];
            if !group.is_group() || path[1] >= group.children.len() {
                return false;
            }
        }
        self.active_path = path.to_vec();
        true
    }

    /// Reset the active path to a top-level layer.
    pub fn set_active_index(&mut self, index: usize) {
        if index < self.layers.len() {
            self.active_path = vec![index];
        }
    }

    /// Top-level index of the active layer/group (`active_path[0]`).
    pub fn active_index(&self) -> usize {
        self.active_path.first().copied().unwrap_or(0)
    }

    /// Child index when a child inside a group is active.
    pub fn active_child_index(&self) -> Option<usize> {
        self.active_path.get(1).copied()
    }

    fn clamp_active_path(&mut self) {
        if self.layers.is_empty() {
            self.active_path = vec![0];
            return;
        }
        let top = self
            .active_path
            .first()
            .copied()
            .unwrap_or(0)
            .min(self.layers.len() - 1);
        let child = self.active_path.get(1).copied();
        self.active_path = vec![top];
        if let Some(child) = child
            && self.layers[top].is_group()
            && child < self.layers[top].children.len()
        {
            self.active_path.push(child);
        }
    }

    pub fn active_layer(&self) -> &Layer {
        let top = &self.layers[self.active_path.first().copied().unwrap_or(0)];
        match self.active_path.get(1).copied() {
            Some(child) if top.is_group() => top.children.get(child).unwrap_or(top),
            _ => top,
        }
    }

    pub fn active_layer_mut(&mut self) -> &mut Layer {
        let top = self.active_path.first().copied().unwrap_or(0);
        let child = self.active_path.get(1).copied();
        if let Some(child) = child
            && self.layers.get(top).is_some_and(Layer::is_group)
            && child < self.layers[top].children.len()
        {
            return &mut self.layers[top].children[child];
        }
        &mut self.layers[top]
    }

    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    pub fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    pub fn set_selection(&mut self, selection: Option<Selection>) {
        self.selection = selection;
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    pub fn select_all(&mut self) {
        self.selection = Some(Selection::full(self.width, self.height));
    }

    pub fn select_none(&mut self) {
        self.selection = None;
    }

    /// Invert the current selection.
    ///
    /// Without a selection everything is selected. An existing mask is replaced
    /// by its coverage complement (`255 - coverage`, so anti-aliased edges stay
    /// soft). A mask whose dimensions no longer match the document is replaced
    /// by a full selection. Returns `true`: after the call a selection always
    /// exists. History bookkeeping is the caller's responsibility.
    pub fn invert_selection(&mut self) -> bool {
        self.selection = Some(match self.selection.take() {
            None => Selection::full(self.width, self.height),
            Some(selection)
                if selection.width() == self.width && selection.height() == self.height =>
            {
                selection.inverted()
            }
            Some(_) => Selection::full(self.width, self.height),
        });
        true
    }

    pub fn select_rect(&mut self, rect: Rect) {
        self.selection = Some(Selection::rectangle(self.width, self.height, rect));
    }

    pub fn select_ellipse(&mut self, rect: Rect) {
        self.selection = Some(Selection::ellipse(self.width, self.height, rect));
    }

    /// Lasso selection from a polygon in document coordinates.
    pub fn select_polygon(&mut self, points: &[Point]) {
        self.selection = Some(Selection::from_polygon(self.width, self.height, points));
    }

    // -------------------------------------------------------- layer structure

    /// Append a top-level bitmap layer and make it active.
    pub fn add_layer(&mut self, name: impl Into<String>) -> usize {
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        self.layers.push(Layer::new(
            id,
            name,
            Surface::transparent(self.width, self.height),
        ));
        self.active_path = vec![self.layers.len() - 1];
        self.layers.len() - 1
    }

    /// Append an empty top-level group and make the group row active.
    pub fn add_group(&mut self, name: impl Into<String>) -> usize {
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        self.layers
            .push(Layer::group(id, name, self.width, self.height, Vec::new()));
        self.active_path = vec![self.layers.len() - 1];
        self.layers.len() - 1
    }

    /// Wrap top-level layer `index` into a new group. Returns the new group's
    /// index (`None` for invalid indices or when the layer already is a group).
    pub fn group_layer(&mut self, index: usize, name: impl Into<String>) -> Option<usize> {
        if index >= self.layers.len() || self.layers[index].is_group() {
            return None;
        }
        let layer = self.layers.remove(index);
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        let group = Layer::group(id, name, self.width, self.height, vec![layer]);
        self.layers.insert(index, group);
        self.active_path = vec![index, 0];
        Some(index)
    }

    /// Dissolve a top-level group, moving its children to the top level at the
    /// group's position. Returns `false` for invalid/non-group indices or when
    /// dissolving would remove the last layer.
    pub fn ungroup(&mut self, index: usize) -> bool {
        if index >= self.layers.len() || !self.layers[index].is_group() {
            return false;
        }
        if self.layers.len() == 1 && self.layers[index].children.is_empty() {
            return false;
        }
        let group = self.layers.remove(index);
        let child_count = group.children.len();
        for (offset, child) in group.children.into_iter().enumerate() {
            self.layers.insert(index + offset, child);
        }
        if self.active_path[0] == index {
            let child = self.active_path.get(1).copied().unwrap_or(0);
            self.active_path = if child < child_count {
                vec![index + child]
            } else {
                vec![index.min(self.layers.len().saturating_sub(1))]
            };
        } else if self.active_path[0] > index {
            self.active_path[0] -= 1;
        }
        self.clamp_active_path();
        true
    }

    /// Move top-level bitmap `layer_index` into top-level `group_index`.
    pub fn move_layer_into_group(&mut self, layer_index: usize, group_index: usize) -> bool {
        if layer_index >= self.layers.len() || group_index >= self.layers.len() {
            return false;
        }
        if layer_index == group_index
            || !self.layers[group_index].is_group()
            || self.layers[layer_index].is_group()
        {
            return false;
        }
        let layer = self.layers.remove(layer_index);
        let adjusted_group = if layer_index < group_index {
            group_index - 1
        } else {
            group_index
        };
        let group = &mut self.layers[adjusted_group];
        group.children.push(layer);
        let child_index = group.children.len() - 1;
        if self.active_path[0] == layer_index {
            self.active_path = vec![adjusted_group, child_index];
        } else if self.active_path[0] > layer_index {
            self.active_path[0] -= 1;
        }
        self.clamp_active_path();
        true
    }

    /// Append a new transparent bitmap child to top-level group `group_index`.
    /// Returns the child index and makes it the active layer.
    pub fn add_layer_to_group(
        &mut self,
        group_index: usize,
        name: impl Into<String>,
    ) -> Option<usize> {
        if group_index >= self.layers.len() || !self.layers[group_index].is_group() {
            return None;
        }
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        let group = &mut self.layers[group_index];
        group.children.push(Layer::new(
            id,
            name,
            Surface::transparent(self.width, self.height),
        ));
        let child_index = group.children.len() - 1;
        self.active_path = vec![group_index, child_index];
        Some(child_index)
    }

    pub fn remove_layer(&mut self, index: usize) -> bool {
        if self.layers.len() <= 1 || index >= self.layers.len() {
            return false;
        }
        let active_top = self.active_path[0];
        self.layers.remove(index);
        if active_top == index {
            let fallback = index.min(self.layers.len() - 1);
            self.active_path = vec![fallback];
        } else if active_top > index {
            self.active_path[0] -= 1;
        }
        self.clamp_active_path();
        true
    }

    pub fn move_layer(&mut self, from: usize, to: usize) -> bool {
        if from >= self.layers.len() || to >= self.layers.len() || from == to {
            return false;
        }
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
        self.active_path = vec![to];
        true
    }

    /// Move a layer tree node relative to another node (drag-and-drop).
    ///
    /// Supports top-level reordering, children inside one group, top-level
    /// bitmaps dropped into/out of groups, and children moved between groups.
    /// `after == false` inserts before the target, `after == true` after it.
    /// The moved node becomes active.
    pub fn move_layer_relative(&mut self, source: &[usize], target: &[usize], after: bool) -> bool {
        fn valid(layers: &[Layer], path: &[usize]) -> bool {
            match path {
                [top] => *top < layers.len(),
                [top, child] => layers
                    .get(*top)
                    .is_some_and(|layer| layer.is_group() && *child < layer.children.len()),
                _ => false,
            }
        }
        if source == target || !valid(&self.layers, source) || !valid(&self.layers, target) {
            return false;
        }
        match (source, target) {
            ([source_top], [target_top]) => {
                if self.layers[*target_top].is_group() && !self.layers[*source_top].is_group() {
                    // Dropping a bitmap onto a group row moves it into the group.
                    let layer = self.layers.remove(*source_top);
                    let mut group_index = *target_top;
                    if *source_top < *target_top {
                        group_index -= 1;
                    }
                    let child_index = self.layers[group_index].children.len();
                    self.layers[group_index].children.push(layer);
                    self.active_path = vec![group_index, child_index];
                    return true;
                }
                let layer = self.layers.remove(*source_top);
                let mut target_index = *target_top;
                if *source_top < *target_top {
                    target_index -= 1;
                }
                let insert = (target_index + usize::from(after)).min(self.layers.len());
                self.layers.insert(insert, layer);
                self.active_path = vec![insert];
                true
            }
            ([source_top], [target_top, target_child]) => {
                if self.layers[*source_top].is_group() {
                    return false;
                }
                let layer = self.layers.remove(*source_top);
                let mut group_index = *target_top;
                if *source_top < *target_top {
                    group_index -= 1;
                }
                let insert = (*target_child + usize::from(after))
                    .min(self.layers[group_index].children.len());
                self.layers[group_index].children.insert(insert, layer);
                self.active_path = vec![group_index, insert];
                true
            }
            ([source_top, source_child], [target_top]) => {
                // Move a group child out to the top level, or onto a group row
                // to append it there.
                if *source_top == *target_top {
                    // Same group: the group row is an append target.
                    let layer = self.layers[*source_top].children.remove(*source_child);
                    let child_index = self.layers[*source_top].children.len();
                    self.layers[*source_top].children.push(layer);
                    self.active_path = vec![*source_top, child_index];
                    return true;
                }
                if self.layers[*target_top].is_group() {
                    let layer = self.layers[*source_top].children.remove(*source_child);
                    let group_index = *target_top;
                    let child_index = self.layers[group_index].children.len();
                    self.layers[group_index].children.push(layer);
                    self.active_path = vec![group_index, child_index];
                    return true;
                }
                let layer = self.layers[*source_top].children.remove(*source_child);
                let target_index = *target_top;
                let insert = (target_index + usize::from(after)).min(self.layers.len());
                self.layers.insert(insert, layer);
                self.active_path = vec![insert];
                true
            }
            ([source_top, source_child], [target_top, target_child]) => {
                let layer = self.layers[*source_top].children.remove(*source_child);
                if *source_top == *target_top {
                    let mut child_index = *target_child;
                    if *source_child < *target_child {
                        child_index -= 1;
                    }
                    let insert = (child_index + usize::from(after))
                        .min(self.layers[*source_top].children.len());
                    self.layers[*source_top].children.insert(insert, layer);
                    self.active_path = vec![*source_top, insert];
                } else {
                    let group_index = *target_top;
                    let insert = (*target_child + usize::from(after))
                        .min(self.layers[group_index].children.len());
                    self.layers[group_index].children.insert(insert, layer);
                    self.active_path = vec![group_index, insert];
                }
                true
            }
            _ => false,
        }
    }

    /// Insert a deep copy of `index` directly above it (fresh ids for the layer
    /// and any group children). The active layer is left unchanged; callers that
    /// want to edit the copy should call [`Self::set_active_index`] with the
    /// returned index.
    pub fn duplicate_layer(&mut self, index: usize) -> Option<usize> {
        let mut layer = self.layers.get(index)?.clone();
        assign_fresh_ids(&mut layer, &mut self.next_layer_id);
        layer.name = format!("{} copy", layer.name);
        self.layers.insert(index + 1, layer);
        Some(index + 1)
    }

    // ------------------------------------------------------------ compositing

    /// Borrowed GPU/UI render entry. Ordinary unmasked bitmap layers borrow
    /// their source pixels; masks and group composites allocate only when their
    /// representation genuinely requires new pixels.
    pub fn render_layers_ref(&self) -> Vec<RenderLayerRef<'_>> {
        self.layers
            .iter()
            .map(|layer| {
                let surface = if layer.is_group() {
                    Cow::Owned(composite_layers(&layer.children, self.width, self.height))
                } else if layer.mask.as_ref().is_some_and(|mask| mask.enabled) {
                    Cow::Owned(layer.masked_surface())
                } else {
                    Cow::Borrowed(&layer.surface)
                };
                RenderLayerRef { layer, surface }
            })
            .collect()
    }

    /// Composite all visible layers (groups recursively) into a fresh surface.
    pub fn composite(&self) -> Surface {
        composite_layers(&self.layers, self.width, self.height)
    }

    /// Composite only content below an active bitmap path. A top-level bitmap
    /// uses lower top-level layers. A group child uses lower siblings inside
    /// that group; outer layers stay untouched, so group opacity/blend is not
    /// baked twice. With nothing below, the result is transparent.
    pub fn composite_below_path(&self, path: &[usize]) -> Surface {
        match path {
            [top] => composite_layers(
                &self.layers[..(*top).min(self.layers.len())],
                self.width,
                self.height,
            ),
            [top, child] => {
                let Some(group) = self.layers.get(*top).filter(|layer| layer.is_group()) else {
                    return Surface::transparent(self.width, self.height);
                };
                composite_layers(
                    &group.children[..(*child).min(group.children.len())],
                    self.width,
                    self.height,
                )
            }
            _ => Surface::transparent(self.width, self.height),
        }
    }

    pub fn has_groups(&self) -> bool {
        self.layers.iter().any(Layer::is_group)
    }

    pub fn has_adjustments(&self) -> bool {
        fn contains(layers: &[Layer]) -> bool {
            layers
                .iter()
                .any(|layer| layer.adjustment.is_some() || contains(&layer.children))
        }
        contains(&self.layers)
    }

    /// Flat render list for GPU/UI: every top-level entry in order, with groups
    /// replaced by a synthetic bitmap layer whose surface is the composited
    /// children; the group's own `visible`/`opacity`/`blend_mode` metadata is
    /// preserved on the synthetic layer.
    pub fn render_layers(&self) -> Vec<Layer> {
        self.render_layers_ref()
            .into_iter()
            .map(RenderLayerRef::into_owned)
            .collect()
    }

    /// Replace all layers with a single flattened background layer.
    pub fn flatten(&mut self) {
        let composite = self.composite();
        self.layers = vec![Layer::new(1, "Background", composite)];
        self.active_path = vec![0];
        self.next_layer_id = 2;
        self.selection = None;
    }

    /// Fill `rect` on the active layer, clipped to the active selection.
    ///
    /// Paint always composites with [`BlendMode::Normal`]; the layer's blend
    /// mode only applies when the layer is composited into the document, not
    /// when pixels are painted into it.
    pub fn fill_area(&mut self, rect: Rect, color: Rgba8) -> bool {
        let Some(surface) = self
            .layers
            .get_mut(self.active_path.first().copied().unwrap_or(0))
            .map(|top| {
                let child = self.active_path.get(1).copied();
                match child {
                    Some(child) if top.is_group() && child < top.children.len() => {
                        &mut top.children[child]
                    }
                    _ => top,
                }
            })
        else {
            return false;
        };
        let Some(r) = rect.intersect(surface.surface.bounds()) else {
            return false;
        };
        match self.selection.as_ref() {
            None => surface.surface.fill_rect(r, color),
            Some(sel) => {
                for y in r.y..r.bottom() {
                    for x in r.x..r.right() {
                        let coverage = f32::from(sel.coverage(Point::new(x, y))) / 255.0;
                        if coverage <= 0.0 {
                            continue;
                        }
                        let _ = surface.surface.blend_pixel(
                            Point::new(x, y),
                            color,
                            BlendMode::Normal,
                            coverage,
                        );
                    }
                }
            }
        }
        true
    }

    /// Paint the active layer with a brush stroke, clipped by the active
    /// selection. Returns the dirty rectangle if anything changed.
    pub fn paint_stroke(
        &mut self,
        color: Rgba8,
        settings: &crate::brush::BrushSettings,
        kind: crate::brush::BrushKind,
        from: Point,
        to: Point,
    ) -> Option<Rect> {
        let selection = self.selection.clone();
        let layer = self.active_layer_mut();
        crate::brush::paint_line_dirty(
            &mut layer.surface,
            selection.as_ref(),
            color,
            settings,
            kind,
            from,
            to,
        )
    }

    // -------------------------------------------------------- snapshot/history

    pub fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            width: self.width,
            height: self.height,
            layers: self.layers.clone(),
            active_path: self.active_path.clone(),
            active_layer: self.active_path.first().copied().unwrap_or(0),
            selection: self.selection.clone(),
            next_layer_id: self.next_layer_id,
            name: self.name.clone(),
            dpi_x: self.dpi_x,
            dpi_y: self.dpi_y,
        }
    }

    /// Restore a snapshot. Invalid snapshots (no layers, stale active path) are
    /// repaired instead of panicking.
    pub fn restore(&mut self, snapshot: DocumentSnapshot) {
        self.width = snapshot.width;
        self.height = snapshot.height;
        self.layers = snapshot.layers;
        if self.layers.is_empty() {
            self.layers.push(Layer::new(
                1,
                "Background",
                Surface::new(self.width.max(1), self.height.max(1), Rgba8::WHITE),
            ));
        }
        self.active_path = if snapshot.active_path.is_empty() {
            vec![snapshot.active_layer]
        } else {
            snapshot.active_path
        };
        self.selection = snapshot.selection;
        self.next_layer_id = snapshot
            .next_layer_id
            .max(max_layer_id(&self.layers) + 1)
            .max(1);
        self.name = snapshot.name;
        // Repair invalid DPI values from old/hand-written snapshots.
        self.dpi_x = sanitize_dpi(snapshot.dpi_x);
        self.dpi_y = sanitize_dpi(snapshot.dpi_y);
        self.clamp_active_path();
    }

    pub fn layer_meta(&self) -> Vec<LayerMeta> {
        self.layers.iter().map(layer_meta_of).collect()
    }

    /// Next free layer id (used by `vpaint-io` when rebuilding a document).
    pub fn next_layer_id(&self) -> LayerId {
        self.next_layer_id
    }

    pub fn set_blend_mode(&mut self, index: usize, mode: BlendMode) {
        if let Some(layer) = self.layers.get_mut(index) {
            layer.blend_mode = mode;
        }
    }

    /// Set layer opacity, clamped to `[0, 1]`. NaN is ignored.
    pub fn set_layer_opacity(&mut self, index: usize, opacity: f32) {
        if !opacity.is_finite() {
            return;
        }
        if let Some(layer) = self.layers.get_mut(index) {
            layer.opacity = opacity.clamp(0.0, 1.0);
        }
    }

    pub fn set_layer_visible(&mut self, index: usize, visible: bool) {
        if let Some(layer) = self.layers.get_mut(index) {
            layer.visible = visible;
        }
    }

    // ------------------------------------------------------------ canvas ops

    /// Merge layer `index` (upper) down onto layer `index - 1` (lower).
    ///
    /// A group is reduced to its composited bitmap in the process; the merged
    /// layer keeps the lower layer's id/name and becomes `Normal` with opacity
    /// 1 (the lower opacity is baked into the alpha, the lower blend mode is
    /// dropped because it only matters relative to layers below). Mixed
    /// visibility is rejected, as is merging the bottom layer.
    pub fn merge_down(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.layers.len() {
            return false;
        }
        if self.layers[index].visible != self.layers[index - 1].visible {
            return false;
        }
        let upper = self.layers[index].clone();
        let upper_surface = {
            let mut rendered = upper.clone();
            if rendered.is_group() {
                rendered.surface = composite_layers(&rendered.children, self.width, self.height);
            }
            rendered.masked_surface()
        };
        let lower = &self.layers[index - 1];
        let lower_surface = {
            let mut rendered = lower.clone();
            if rendered.is_group() {
                rendered.surface = composite_layers(&rendered.children, self.width, self.height);
            }
            rendered.masked_surface()
        };
        let mut merged = Surface::transparent(self.width, self.height);
        for (position, slot) in merged.pixels_mut().iter_mut().enumerate() {
            let Some(lower_pixel) = lower_surface.pixels().get(position).copied() else {
                break;
            };
            let Some(upper_pixel) = upper_surface.pixels().get(position).copied() else {
                break;
            };
            let base = lower_pixel.scaled_alpha(lower.opacity);
            *slot = blend_over(base, upper_pixel, upper.blend_mode, upper.opacity);
        }
        let lower = &mut self.layers[index - 1];
        lower.surface = merged;
        lower.mask = None;
        lower.reduce_to_bitmap();
        lower.blend_mode = BlendMode::Normal;
        lower.opacity = 1.0;
        self.layers.remove(index);
        if self.active_path[0] >= index {
            if self.active_path[0] == index {
                self.active_path[0] = index - 1;
            } else {
                self.active_path[0] -= 1;
            }
        }
        self.clamp_active_path();
        true
    }

    /// Crop every layer (recursing into groups) to `rect`, clipped to the
    /// document bounds. Clears the selection.
    pub fn crop(&mut self, rect: Rect) -> bool {
        let Some(clip) = rect.intersect(self.bounds()) else {
            return false;
        };
        let backup = self.layers.clone();
        if !crop_layers(&mut self.layers, clip) {
            self.layers = backup;
            return false;
        }
        self.width = clip.width;
        self.height = clip.height;
        self.selection = None;
        true
    }

    pub fn crop_to_selection(&mut self) -> bool {
        let Some(bounds) = self.selection.as_ref().and_then(Selection::bounds) else {
            return false;
        };
        self.crop(bounds)
    }

    pub fn rotate_90_cw(&mut self) -> bool {
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            *surface = surface.rotated_90_cw();
        });
        std::mem::swap(&mut self.width, &mut self.height);
        self.selection = None;
        true
    }

    pub fn rotate_90_ccw(&mut self) -> bool {
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            *surface = surface.rotated_90_ccw();
        });
        std::mem::swap(&mut self.width, &mut self.height);
        self.selection = None;
        true
    }

    pub fn flip_horizontal(&mut self) -> bool {
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            *surface = surface.flipped_horizontal();
        });
        self.selection = None;
        true
    }

    pub fn flip_vertical(&mut self) -> bool {
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            *surface = surface.flipped_vertical();
        });
        self.selection = None;
        true
    }

    /// Rotate all layers clockwise by `degrees`; see the v0.3 semantics.
    pub fn rotate(&mut self, degrees: f32) -> bool {
        let degrees = normalize_degrees(degrees);
        if degrees == 0.0 {
            return false;
        }
        if degrees == 90.0 {
            return self.rotate_90_cw();
        }
        if degrees == 180.0 {
            self.rotate_90_cw();
            self.rotate_90_cw();
            return true;
        }
        if degrees == 270.0 {
            return self.rotate_90_ccw();
        }
        let (width, height) = rotated_canvas_size(self.width, self.height, degrees);
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            *surface = rotate_surface_bilinear(surface, degrees, width, height);
        });
        self.width = width;
        self.height = height;
        self.selection = None;
        true
    }

    pub fn resize_image(&mut self, width: u32, height: u32, filter: ResampleFilter) -> bool {
        let width = width.clamp(1, MAX_IMAGE_DIMENSION);
        let height = height.clamp(1, MAX_IMAGE_DIMENSION);
        if width == self.width && height == self.height {
            return false;
        }
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            *surface = surface.resampled(width, height, filter);
        });
        self.width = width;
        self.height = height;
        self.selection = None;
        true
    }

    /// Anime4K Mode A (CNN-S) 2×/4× upscale. See [`crate::ai_upscale`].
    ///
    /// The document grows by the integer factor. A selection restricts the CNN
    /// to its bounds on the layers that are upscaled; unselected pixels are
    /// bilinear. The selection mask is nearest-scaled so the same pixels stay
    /// selected. Masks are always bilinear. Fails without mutating the document.
    pub fn ai_upscale(
        &mut self,
        spec: crate::ai_upscale::AiUpscaleSpec,
    ) -> Result<crate::ai_upscale::AiUpscaleReport, crate::ai_upscale::AiUpscaleError> {
        self.ai_upscale_with(spec, crate::ai_upscale::upscale_surface)
    }

    /// Like [`Self::ai_upscale`], but `upscale` produces the CNN result for one
    /// surface. The GPU bridge passes a device callback; tests and the CPU
    /// fallback pass [`crate::ai_upscale::upscale_surface`].
    pub fn ai_upscale_with<F>(
        &mut self,
        spec: crate::ai_upscale::AiUpscaleSpec,
        mut upscale: F,
    ) -> Result<crate::ai_upscale::AiUpscaleReport, crate::ai_upscale::AiUpscaleError>
    where
        F: FnMut(&Surface, u32) -> Result<Surface, crate::ai_upscale::AiUpscaleError>,
    {
        use crate::ai_upscale::{AiUpscaleError, AiUpscaleReport, AiUpscaleScope};

        let factor = spec.factor;
        let (out_w, out_h) = crate::ai_upscale::output_size(self.width, self.height, factor)?;
        if let Some(selection) = &self.selection {
            if selection.width() != self.width || selection.height() != self.height {
                return Err(AiUpscaleError::SelectionMismatch {
                    sel_width: selection.width(),
                    sel_height: selection.height(),
                    width: self.width,
                    height: self.height,
                });
            }
            if selection.bounds().is_none() {
                return Err(AiUpscaleError::EmptySelection);
            }
        }
        if spec.scope == AiUpscaleScope::ActiveLayer && self.active_layer().is_group() {
            return Err(AiUpscaleError::ActiveIsGroup);
        }
        let active_id = self.active_layer().id;
        let selection = self.selection.clone();
        let bounds = selection
            .as_ref()
            .and_then(crate::selection::Selection::bounds);
        let mut layers = self.layers.clone();
        ai_upscale_layers(
            &mut layers,
            self.width,
            self.height,
            factor,
            spec.scope,
            active_id,
            selection.as_ref(),
            &mut upscale,
        )?;
        self.layers = layers;
        self.width = out_w;
        self.height = out_h;
        self.selection =
            selection.map(|selection| crate::ai_upscale::scale_selection(&selection, factor));
        Ok(AiUpscaleReport {
            input_width: out_w / factor,
            input_height: out_h / factor,
            output_width: out_w,
            output_height: out_h,
            factor,
            scope: spec.scope,
            selection_bounds: bounds,
        })
    }

    /// Change the canvas size, keeping existing pixels aligned to `anchor`.
    /// New canvas area is transparent.
    pub fn resize_canvas_anchored(
        &mut self,
        width: u32,
        height: u32,
        anchor: CanvasAnchor,
    ) -> bool {
        self.resize_canvas_anchored_internal(width, height, anchor, Rgba8::TRANSPARENT)
    }

    /// Same as [`Self::resize_canvas_anchored`], but pixels of the newly exposed
    /// canvas area are filled with `fill` (including its alpha) instead of
    /// transparent. Existing pixels are copied unchanged on top of the fill.
    /// Works recursively for group children; the selection is cleared.
    pub fn resize_canvas_anchored_with_fill(
        &mut self,
        width: u32,
        height: u32,
        anchor: CanvasAnchor,
        fill: Rgba8,
    ) -> bool {
        self.resize_canvas_anchored_internal(width, height, anchor, fill)
    }

    fn resize_canvas_anchored_internal(
        &mut self,
        width: u32,
        height: u32,
        anchor: CanvasAnchor,
        fill: Rgba8,
    ) -> bool {
        let width = width.clamp(1, MAX_IMAGE_DIMENSION);
        let height = height.clamp(1, MAX_IMAGE_DIMENSION);
        if width == self.width && height == self.height {
            return false;
        }
        let offset = anchor.offset(self.width, self.height, width, height);
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            let mut resized = Surface::new(width, height, fill);
            resized.copy_from(surface, offset);
            *surface = resized;
        });
        self.width = width;
        self.height = height;
        self.selection = None;
        true
    }

    fn transform_active_bitmap(&mut self, transform: impl Fn(&Surface) -> Surface) -> bool {
        let layer = self.active_layer();
        if layer.is_group() {
            return false;
        }
        let surface = transform(&layer.surface);
        let transformed_mask = layer.mask.as_ref().map(|mask| transform(&mask.surface));
        let layer = self.active_layer_mut();
        layer.surface = surface;
        if let Some(mask) = layer.mask.as_mut()
            && let Some(transformed) = transformed_mask
        {
            mask.surface = transformed;
        }
        true
    }

    /// Rotate only the active **bitmap** layer clockwise around its centre while
    /// keeping the document size.
    ///
    /// NaN/infinities and normalized angle 0 return `false`. Multiples of 90 use
    /// exact pixel permutations, centred into the document canvas (cropping or
    /// padding transparently when the canvas is not square); every other angle
    /// uses inverse bilinear sampling around the layer centre with transparent
    /// outside. Groups (or no bitmap active layer) return `false`.
    pub fn rotate_active_layer(&mut self, degrees: f32) -> bool {
        let degrees = normalize_degrees(degrees);
        if degrees == 0.0 {
            return false;
        }
        let width = self.width;
        let height = self.height;
        self.transform_active_bitmap(|current| {
            if degrees == 90.0 {
                center_into(current.rotated_90_cw(), width, height)
            } else if degrees == 180.0 {
                center_into(current.rotated_90_cw().rotated_90_cw(), width, height)
            } else if degrees == 270.0 {
                center_into(current.rotated_90_ccw(), width, height)
            } else {
                rotate_surface_bilinear(current, degrees, width, height)
            }
        })
    }

    /// Combined rotate + uniform scale of the active **bitmap** layer around its
    /// centre while keeping the document size.
    ///
    /// `angle_degrees` is clockwise; NaN/infinities and normalized 0 mean no
    /// rotation for the angle part. `scale` is clamped to `[0.01, 16]` (NaN -> 1;
    /// values above 1 zoom in, below 1 zoom out). Pixels are sampled with an
    /// inverse mapping (`source = centre + rotate(dest - centre, -angle) / scale`,
    /// bilinear in premultiplied alpha, transparent outside the source).
    /// Multiples of 90 with `scale == 1` use exact pixel permutations instead of
    /// interpolation.
    ///
    /// Only the active bitmap layer (including a bitmap child of a group) is
    /// touched; groups return `false`, and the selection/other layers are left
    /// unchanged. `angle == 0 && scale == 1` returns `false`.
    pub fn transform_active_layer(&mut self, angle_degrees: f32, scale: f32) -> bool {
        let angle = normalize_degrees(angle_degrees);
        let scale = if scale.is_nan() {
            1.0
        } else {
            scale.clamp(0.01, 16.0)
        };
        if angle == 0.0 && scale == 1.0 {
            return false;
        }
        if self.active_layer().is_group() || self.active_layer().surface.is_empty() {
            return false;
        }
        let width = self.width;
        let height = self.height;
        self.transform_active_bitmap(|source| {
            if scale == 1.0 {
                match angle {
                    90.0 => center_into(source.rotated_90_cw(), width, height),
                    180.0 => center_into(source.rotated_90_cw().rotated_90_cw(), width, height),
                    270.0 => center_into(source.rotated_90_ccw(), width, height),
                    _ => transform_surface_bilinear(source, angle, scale, width, height),
                }
            } else {
                transform_surface_bilinear(source, angle, scale, width, height)
            }
        })
    }

    /// Mirror only the active **bitmap** layer left/right. Groups return `false`.
    pub fn flip_active_layer_horizontal(&mut self) -> bool {
        self.transform_active_bitmap(|surface| surface.flipped_horizontal())
    }

    /// Mirror only the active **bitmap** layer top/bottom. Groups return `false`.
    pub fn flip_active_layer_vertical(&mut self) -> bool {
        self.transform_active_bitmap(|surface| surface.flipped_vertical())
    }

    /// Resize the canvas of every layer. `anchor` is the position of the old
    /// pixel `(0, 0)` inside the new canvas: `Point::ZERO` keeps the top-left
    /// content anchored, positive offsets shift existing content right/down.
    pub fn resize_canvas(&mut self, width: u32, height: u32, anchor: Point) {
        let width = width.max(1);
        let height = height.max(1);
        for_each_surface_mut(&mut self.layers, &mut |surface| {
            let mut resized = Surface::transparent(width, height);
            resized.copy_from(surface, anchor);
            *surface = resized;
        });
        self.width = width;
        self.height = height;
        self.selection = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::{BrushKind, BrushSettings};

    fn pixel(doc: &Document, x: i32, y: i32) -> Rgba8 {
        doc.active_layer()
            .surface
            .get(Point::new(x, y))
            .expect("in bounds")
    }

    #[test]
    fn composite_visible_layers() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Red");
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(255, 0, 0));
        let out = doc.composite();
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::opaque(255, 0, 0)));
        doc.active_layer_mut().visible = false;
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::BLACK));
    }

    #[test]
    fn composite_applies_opacity_and_blend_mode() {
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.add_layer("Paint");
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.set_blend_mode(1, BlendMode::Normal);
        doc.set_layer_opacity(1, 0.5);
        let out = doc.composite();
        let p = out.get(Point::new(0, 0)).unwrap();
        assert!((126..=129).contains(&p.r), "got {p:?}");
        assert_eq!(p.a, 255);

        // Multiply black over white is black.
        doc.set_layer_opacity(1, 1.0);
        doc.set_blend_mode(1, BlendMode::Multiply);
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::BLACK));

        // Zero opacity hides the layer entirely.
        doc.set_layer_opacity(1, 0.0);
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::WHITE));
    }

    #[test]
    fn composite_survives_mismatched_layer_sizes() {
        let mut doc = Document::new(2, 2);
        doc.add_layer("Broken");
        doc.layers_mut()[1].surface = Surface::new(1, 1, Rgba8::BLACK);
        let out = doc.composite();
        assert_eq!(out.size(), Size::new(2, 2));
        // Only the overlapping pixel is composited; no panic.
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
        assert_eq!(out.get(Point::new(1, 1)), Some(Rgba8::WHITE));
    }

    #[test]
    fn duplicate_layer_is_a_deep_copy() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let index = doc.duplicate_layer(0).unwrap();
        assert_eq!(index, 1);
        assert_eq!(doc.layer_count(), 2);
        assert_ne!(doc.layers()[0].id, doc.layers()[1].id);
        assert_eq!(doc.layers()[1].name, "Background copy");
        doc.layers_mut()[1].surface.fill(Rgba8::WHITE);
        assert_eq!(
            doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert!(doc.duplicate_layer(99).is_none());
    }

    #[test]
    fn layer_order_operations() {
        let mut doc = Document::new(1, 1);
        assert!(!doc.remove_layer(0), "last layer must stay");
        doc.add_layer("A");
        doc.add_layer("B");
        assert_eq!(doc.layer_count(), 3);
        assert!(doc.move_layer(2, 0));
        assert_eq!(doc.layers()[0].name, "B");
        assert_eq!(doc.active_index(), 0);
        assert!(!doc.move_layer(0, 0));
        assert!(!doc.move_layer(0, 99));
        assert!(doc.remove_layer(0));
        assert_eq!(doc.layer_count(), 2);
        assert!(doc.active_index() < doc.layer_count());
        // Layer ids stay unique after removal.
        let ids: Vec<_> = doc.layers().iter().map(|l| l.id).collect();
        assert_eq!(
            ids.len(),
            ids.iter().collect::<std::collections::HashSet<_>>().len()
        );
    }

    #[test]
    fn from_layers_validates_dimensions() {
        let layers = vec![Layer::new(1, "A", Surface::new(2, 3, Rgba8::WHITE))];
        assert!(Document::from_layers(2, 3, "ok", layers.clone()).is_some());
        let bad = vec![Layer::new(1, "A", Surface::new(1, 1, Rgba8::WHITE))];
        assert!(Document::from_layers(2, 3, "bad", bad).is_none());
        assert!(Document::from_layers(2, 3, "empty", vec![]).is_none());
        assert!(Document::from_layers(0, 3, "zero", layers.clone()).is_none());
        let doc = Document::from_layers(2, 3, "ok", layers).unwrap();
        assert_eq!(doc.active_index(), 0);
        assert_eq!(doc.size(), Size::new(2, 3));
    }

    #[test]
    fn new_and_resize_clamp_zero_dimensions() {
        let doc = Document::new(0, 0);
        assert_eq!(doc.size(), Size::new(1, 1));
        let mut doc = Document::new(2, 2);
        doc.resize_canvas(0, 0, Point::ZERO);
        assert_eq!(doc.size(), Size::new(1, 1));
        // A zero-sized surface document must not panic anywhere.
        let doc = Document::from_surface(Surface::transparent(0, 0), "empty");
        let out = doc.composite();
        assert_eq!(out.size(), Size::new(0, 0));
        assert!(out.pixels().is_empty());
    }

    #[test]
    fn resize_canvas_anchors_content() {
        let mut doc = Document::new(2, 2);
        assert!(
            doc.active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::RED)
        );
        doc.resize_canvas(4, 4, Point::new(1, 1));
        assert_eq!(doc.size(), Size::new(4, 4));
        assert_eq!(pixel(&doc, 1, 1), Rgba8::RED);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);

        // Crop: the old origin moves to (0,0) and the rest is clipped.
        doc.resize_canvas(1, 1, Point::ZERO);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        doc.resize_canvas(2, 2, Point::ZERO);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
    }

    #[test]
    fn fill_area_uses_normal_paint_and_selection() {
        let mut doc = Document::new(5, 5);
        doc.fill_area(Rect::new(0, 0, 5, 5), Rgba8::BLACK);
        doc.set_selection(Some(Selection::rectangle(5, 5, Rect::new(0, 0, 2, 2))));
        assert!(doc.fill_area(Rect::new(0, 0, 5, 5), Rgba8::opaque(255, 0, 0)));
        assert_eq!(pixel(&doc, 0, 0), Rgba8::opaque(255, 0, 0));
        assert_eq!(pixel(&doc, 4, 4), Rgba8::BLACK);

        // A layer blend mode must not leak into painting.
        doc.clear_selection();
        doc.add_layer("MultiplyPaint");
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.set_blend_mode(1, BlendMode::Multiply);
        doc.fill_area(Rect::new(0, 0, 1, 1), Rgba8::opaque(255, 0, 0));
        assert_eq!(pixel(&doc, 0, 0), Rgba8::opaque(255, 0, 0));

        assert!(!doc.fill_area(Rect::new(100, 100, 2, 2), Rgba8::BLACK));
    }

    #[test]
    fn paint_stroke_is_clipped_by_selection() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut().surface.clear();
        doc.select_rect(Rect::new(0, 0, 4, 8));
        let settings = BrushSettings {
            radius: 1.0,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        let dirty = doc
            .paint_stroke(
                Rgba8::WHITE,
                &settings,
                BrushKind::Paint,
                Point::new(0, 4),
                Point::new(7, 4),
            )
            .expect("stroke painted");
        assert!(dirty.right() <= 4, "stroke must not leave the selection");
        assert!(pixel(&doc, 2, 4).a > 0);
        assert_eq!(pixel(&doc, 5, 4).a, 0);
    }

    #[test]
    fn selection_helpers_and_snapshot_roundtrip() {
        let mut doc = Document::new(6, 6);
        doc.select_rect(Rect::new(1, 1, 2, 2));
        assert!(doc.has_selection());
        assert_eq!(doc.selection().unwrap().coverage(Point::new(1, 1)), 255);
        doc.select_ellipse(Rect::new(0, 0, 6, 6));
        assert!(doc.selection().unwrap().coverage(Point::new(3, 3)) > 0);
        doc.select_polygon(&[Point::new(0, 0), Point::new(6, 0), Point::new(0, 6)]);
        assert!(doc.selection().unwrap().coverage(Point::new(1, 1)) > 0);
        doc.select_all();
        assert_eq!(doc.selection().unwrap().coverage(Point::new(5, 5)), 255);
        doc.select_none();
        assert!(!doc.has_selection());

        doc.select_rect(Rect::new(1, 1, 2, 2));
        let snap = doc.snapshot();
        doc.clear_selection();
        assert!(!doc.has_selection());
        doc.restore(snap);
        assert!(doc.has_selection());
    }

    #[test]
    fn snapshot_roundtrip() {
        let mut doc = Document::new(4, 4);
        let before = doc.snapshot();
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let after = doc.snapshot();
        doc.restore(before);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::WHITE);
        doc.restore(after);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::BLACK);
    }

    #[test]
    fn restore_repairs_degenerate_snapshots() {
        let mut doc = Document::new(2, 2);
        let mut snap = doc.snapshot();
        snap.layers.clear();
        snap.active_path = vec![99, 7];
        snap.next_layer_id = 0;
        doc.restore(snap);
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.active_index(), 0);
        assert!(doc.next_layer_id() >= 1);
    }

    #[test]
    fn flatten_produces_single_background_layer() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Red");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.flatten();
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.active_index(), 0);
        assert_eq!(doc.layers()[0].name, "Background");
        assert_eq!(pixel(&doc, 0, 0), Rgba8::RED);
        assert_eq!(doc.composite().get(Point::new(1, 1)), Some(Rgba8::RED));
    }

    #[test]
    fn layer_metadata_and_visibility_setters() {
        let mut doc = Document::new(1, 1);
        doc.add_layer("Top");
        doc.set_layer_opacity(1, 5.0);
        assert_eq!(doc.layers()[1].opacity, 1.0);
        doc.set_layer_opacity(1, f32::NAN);
        assert_eq!(doc.layers()[1].opacity, 1.0);
        doc.set_layer_visible(1, false);
        assert!(!doc.layers()[1].visible);
        let meta = doc.layer_meta();
        assert_eq!(meta.len(), 2);
        assert_eq!(meta[1].name, "Top");
        assert!(!meta[1].visible);

        // Layer mutation is visible through the snapshot, so undo works.
        let before = doc.snapshot();
        doc.set_layer_opacity(1, 0.25);
        doc.restore(before);
        assert_eq!(doc.layers()[1].opacity, 1.0);
    }
    // -----------------------------------------------------------------------
    // Merge down, crop, rotate, flip, resize
    // -----------------------------------------------------------------------

    use crate::{history::History, surface::ResampleFilter};

    fn approx(actual: u8, expected: f32) -> bool {
        (f32::from(actual) - expected).abs() <= 1.0
    }

    #[test]
    fn merge_down_blends_with_upper_mode_and_opacity() {
        // Normal, 50 % upper opacity over opaque lower.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Top");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.layers_mut()[1].opacity = 0.5;
        assert!(doc.merge_down(1));
        assert_eq!(doc.layer_count(), 1);
        let merged = pixel(&doc, 0, 0);
        assert!(approx(merged.r, 127.5), "got {merged:?}");
        assert_eq!((merged.g, merged.b, merged.a), (0, 0, 255));
        assert_eq!(doc.layers()[0].name, "Background");
        assert_eq!(doc.layers()[0].blend_mode, BlendMode::Normal);
        assert_eq!(doc.layers()[0].opacity, 1.0);
        assert!(doc.layers()[0].visible);

        // Multiply blend mode, full opacity.
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(200, 100, 50));
        doc.add_layer("Multiply");
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(100, 200, 250));
        doc.set_blend_mode(1, BlendMode::Multiply);
        assert!(doc.merge_down(1));
        let merged = pixel(&doc, 0, 0);
        assert!(approx(merged.r, 78.43), "got {merged:?}");
        assert!(approx(merged.g, 78.43), "got {merged:?}");
        assert!(approx(merged.b, 49.02), "got {merged:?}");
        assert_eq!(merged.a, 255);
    }

    #[test]
    fn merge_down_bakes_lower_opacity_into_alpha() {
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.layers_mut()[0].opacity = 0.5;
        doc.add_layer("Empty");
        assert!(doc.merge_down(1));
        let merged = pixel(&doc, 0, 0);
        assert_eq!((merged.r, merged.g, merged.b), (255, 255, 255));
        assert!(
            approx(merged.a, 127.5),
            "lower opacity must be baked: {merged:?}"
        );
        assert_eq!(doc.layers()[0].opacity, 1.0);
    }

    #[test]
    fn merge_down_guards_the_bottom_and_follows_the_active_layer() {
        let mut doc = Document::new(1, 1);
        doc.add_layer("A");
        doc.add_layer("B");
        let before = doc.snapshot();
        assert!(!doc.merge_down(0), "bottom layer cannot merge down");
        assert!(!doc.merge_down(3), "out-of-range layer cannot merge down");
        assert_eq!(doc.layer_count(), 3);
        assert_eq!(doc.snapshot().layers, before.layers);

        // Active layer is the upper one: after merging it should point at the
        // merged lower layer.
        doc.set_active_index(2);
        assert!(doc.merge_down(2));
        assert_eq!(doc.active_index(), 1);
        assert_eq!(doc.layer_count(), 2);

        // Active layer below the merge point keeps pointing at the same layer.
        doc.set_active_index(0);
        assert!(doc.merge_down(1));
        assert_eq!(doc.active_index(), 0);
        assert_eq!(doc.layer_count(), 1);
    }

    #[test]
    fn crop_clips_all_layers_and_clears_selection() {
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let top = doc.add_layer("Top");
        doc.layers_mut()[top]
            .surface
            .set(Point::new(2, 1), Rgba8::RED);
        doc.set_selection(Some(Selection::rectangle(4, 4, Rect::new(0, 0, 2, 2))));

        // Crop (1,1,2,2): old (2,1) becomes new (1,0).
        assert!(doc.crop(Rect::new(1, 1, 2, 2)));
        assert_eq!(doc.size(), Size::new(2, 2));
        assert_eq!(doc.layer_count(), 2);
        assert!(doc.selection().is_none(), "crop must clear the selection");
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(2, 2));
        }
        // Bottom layer keeps its black pixels; the active (top) layer holds RED.
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(1, 0)),
            Some(Rgba8::RED)
        );
    }

    #[test]
    fn crop_larger_than_document_clips_and_misses_are_rejected() {
        let mut doc = Document::new(3, 2);
        let before = doc.snapshot();
        assert!(!doc.crop(Rect::new(100, 100, 4, 4)));
        assert_eq!(doc.size(), Size::new(3, 2));
        assert_eq!(doc.snapshot().layers, before.layers);

        doc.select_all();
        // Covers the whole document: clips to the document, still succeeds.
        assert!(doc.crop(Rect::new(-5, -5, 100, 100)));
        assert_eq!(doc.size(), Size::new(3, 2));
        assert!(doc.selection().is_none());
        assert!(!doc.crop(Rect::new(0, 0, 0, 5)), "empty rect is rejected");
    }

    #[test]
    fn crop_to_selection_uses_the_mask_bounds() {
        let mut doc = Document::new(6, 5);
        assert!(!doc.crop_to_selection(), "no selection means no crop");
        assert!(!doc.crop_to_selection());

        doc.set_selection(Some(Selection::rectangle(6, 5, Rect::new(1, 1, 2, 3))));
        assert!(doc.crop_to_selection());
        assert_eq!(doc.size(), Size::new(2, 3));
        assert!(doc.selection().is_none());

        // An empty mask has no bounds -> false.
        doc.set_selection(Some(Selection::empty(2, 3)));
        assert!(!doc.crop_to_selection());
        assert_eq!(doc.size(), Size::new(2, 3));
    }

    #[test]
    fn rotate_90_maps_every_layer_and_swaps_dimensions() {
        let mut doc = Document::new(2, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        let top = doc.add_layer("Top");
        doc.layers_mut()[top]
            .surface
            .set(Point::new(1, 2), Rgba8::GREEN);
        doc.set_selection(Some(Selection::full(2, 3)));

        assert!(doc.rotate_90_cw());
        assert_eq!(doc.size(), Size::new(3, 2));
        assert!(doc.selection().is_none());
        assert_eq!(doc.layers()[0].surface.size(), Size::new(3, 2));
        // old (0,0) -> new (h-1, 0) = (2,0); old (1,2) -> new (0,1).
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(2, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(0, 1)),
            Some(Rgba8::GREEN)
        );

        assert!(doc.rotate_90_ccw());
        assert_eq!(doc.size(), Size::new(2, 3));
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(1, 2)),
            Some(Rgba8::GREEN)
        );

        // 4x clockwise is the identity.
        let before = doc.snapshot();
        for _ in 0..4 {
            assert!(doc.rotate_90_cw());
        }
        assert_eq!(doc.size(), Size::new(2, 3));
        assert_eq!(doc.snapshot().layers, before.layers);
    }

    #[test]
    fn flips_mirror_every_layer_and_clear_selection() {
        let mut doc = Document::new(2, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 1), Rgba8::RED);
        doc.set_selection(Some(Selection::full(2, 3)));

        assert!(doc.flip_horizontal());
        assert_eq!(doc.size(), Size::new(2, 3));
        assert!(doc.selection().is_none());
        assert_eq!(pixel(&doc, 1, 1), Rgba8::RED);
        assert!(doc.flip_horizontal());
        assert_eq!(pixel(&doc, 0, 1), Rgba8::RED);

        doc.set_selection(Some(Selection::full(2, 3)));
        assert!(doc.flip_vertical());
        assert!(doc.selection().is_none());
        assert_eq!(pixel(&doc, 0, 1), Rgba8::RED);
        assert!(doc.flip_vertical());
        assert_eq!(pixel(&doc, 0, 1), Rgba8::RED);
        assert_eq!(doc.size(), Size::new(2, 3));
    }

    #[test]
    fn resize_image_supports_nearest_and_bilinear() {
        // Nearest: 2 -> 4 duplicates each pixel.
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::WHITE);
        assert!(doc.resize_image(4, 1, ResampleFilter::Nearest));
        assert_eq!(doc.size(), Size::new(4, 1));
        let values: Vec<u8> = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .map(|p| p.r)
            .collect();
        assert_eq!(values, vec![0, 0, 255, 255]);

        // Bilinear: 2 -> 4 produces the expected gradient.
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::WHITE);
        assert!(doc.resize_image(4, 1, ResampleFilter::Bilinear));
        let values: Vec<u8> = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .map(|p| p.r)
            .collect();
        assert_eq!(values, vec![0, 64, 191, 255]);

        // Same size is a no-op -> false, pixels untouched.
        let before = doc.snapshot();
        assert!(!doc.resize_image(4, 1, ResampleFilter::Nearest));
        assert_eq!(doc.snapshot().layers, before.layers);
    }

    #[test]
    fn resize_image_resizes_all_layers_and_clears_selection() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Top");
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.set_selection(Some(Selection::full(4, 4)));
        assert!(doc.resize_image(2, 2, ResampleFilter::Nearest));
        assert_eq!(doc.size(), Size::new(2, 2));
        assert!(doc.selection().is_none());
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(2, 2));
        }
    }

    #[test]
    fn resize_image_clamps_zero_and_oversized_dimensions() {
        let mut doc = Document::new(2, 2);
        assert!(doc.resize_image(0, 0, ResampleFilter::Bilinear));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert!(
            !doc.resize_image(0, 0, ResampleFilter::Bilinear),
            "clamped size is current size"
        );

        assert!(doc.resize_image(MAX_IMAGE_DIMENSION + 100, 1, ResampleFilter::Nearest));
        assert_eq!(doc.size(), Size::new(MAX_IMAGE_DIMENSION, 1));
        assert!(!doc.resize_image(MAX_IMAGE_DIMENSION + 100, 1, ResampleFilter::Nearest));
    }

    #[test]
    fn zero_sized_documents_survive_canvas_operations() {
        let mut doc = Document::from_surface(Surface::transparent(0, 0), "empty");
        assert!(!doc.crop(Rect::new(0, 0, 1, 1)));
        assert!(doc.rotate_90_cw());
        assert_eq!(doc.size(), Size::new(0, 0));
        assert!(doc.resize_image(1, 1, ResampleFilter::Bilinear));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        assert!(doc.flip_vertical());
        assert!(!doc.merge_down(0));
    }

    #[test]
    fn canvas_operations_roundtrip_through_history() {
        let mut doc = Document::new(4, 3);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Top");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        let mut history = History::new(16);

        history.record(doc.snapshot());
        assert!(doc.rotate_90_cw());
        history.record(doc.snapshot());
        assert!(doc.crop(Rect::new(0, 0, 2, 2)));
        history.record(doc.snapshot());
        assert!(doc.resize_image(6, 4, ResampleFilter::Bilinear));
        history.record(doc.snapshot());
        assert!(doc.merge_down(1));
        history.record(doc.snapshot());
        assert!(doc.flip_horizontal());

        // Undo everything back to the original document.
        for _ in 0..5 {
            let snapshot = history.undo(&doc).expect("undo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.size(), Size::new(4, 3));
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );

        // Redo replays the exact canvas state chain.
        for _ in 0..5 {
            let snapshot = history.redo(&doc).expect("redo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.size(), Size::new(6, 4));
    }
    #[test]
    fn merge_down_rejects_mixed_visibility() {
        // Hidden upper layer: merging would make its pixels suddenly visible.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Hidden");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.layers_mut()[1].visible = false;
        let composite_before = doc.composite();
        let before = doc.snapshot();
        assert!(
            !doc.merge_down(1),
            "hidden upper layer must not be merged in"
        );
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(
            doc.composite(),
            composite_before,
            "visible image must not change"
        );
        assert_eq!(doc.snapshot().layers, before.layers);

        // Visible upper layer over a hidden lower one: merging would hide it.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.layers_mut()[0].visible = false;
        doc.add_layer("Visible");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        let composite_before = doc.composite();
        assert!(
            !doc.merge_down(1),
            "merging a visible upper into a hidden lower would hide it"
        );
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.composite(), composite_before);
    }

    #[test]
    fn merge_down_allows_two_hidden_layers_and_keeps_them_hidden() {
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut().surface.fill(Rgba8::BLUE);
        doc.add_layer("Upper");
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        doc.layers_mut()[0].visible = false;
        doc.layers_mut()[1].visible = false;
        let composite_before = doc.composite();
        assert!(doc.merge_down(1));
        assert_eq!(doc.layer_count(), 1);
        assert!(!doc.layers()[0].visible, "merged layer stays hidden");
        assert_eq!(doc.composite(), composite_before);
        // Content is preserved: upper (red) composited over lower (blue).
        let merged = doc.layers()[0].surface.get(Point::new(0, 0)).unwrap();
        assert_eq!((merged.r, merged.g, merged.b), (255, 0, 0));
    }
    // -----------------------------------------------------------------------
    // Canvas anchor / canvas resize
    // -----------------------------------------------------------------------

    use crate::document::{CanvasAnchor, rotated_canvas_size};

    fn cleared_doc(width: u32, height: u32) -> Document {
        let mut doc = Document::new(width, height);
        doc.active_layer_mut().surface.clear();
        doc
    }

    #[test]
    fn canvas_anchor_metadata_and_serde() {
        assert_eq!(CanvasAnchor::COUNT, CanvasAnchor::ALL.len());
        assert_eq!(CanvasAnchor::COUNT, 9);
        assert_eq!(CanvasAnchor::default(), CanvasAnchor::Center);
        let mut labels: Vec<&str> = CanvasAnchor::ALL.iter().map(|a| a.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 9, "anchor labels must be unique");
        assert_eq!(format!("{}", CanvasAnchor::TopLeft), "Top Left");
        for anchor in CanvasAnchor::ALL {
            let json = serde_json::to_string(&anchor).unwrap();
            assert_eq!(serde_json::from_str::<CanvasAnchor>(&json).unwrap(), anchor);
        }
        assert_eq!(
            serde_json::to_string(&CanvasAnchor::BottomRight).unwrap(),
            "\"bottom_right\""
        );
        assert_eq!(
            serde_json::to_string(&CanvasAnchor::Top).unwrap(),
            "\"top\""
        );
    }

    #[test]
    fn canvas_anchor_offsets_for_grow_shrink_and_odd_deltas() {
        // Grow 4x3 -> 8x7.
        let grow = [
            (CanvasAnchor::TopLeft, Point::new(0, 0)),
            (CanvasAnchor::Top, Point::new(2, 0)),
            (CanvasAnchor::TopRight, Point::new(4, 0)),
            (CanvasAnchor::Left, Point::new(0, 2)),
            (CanvasAnchor::Center, Point::new(2, 2)),
            (CanvasAnchor::Right, Point::new(4, 2)),
            (CanvasAnchor::BottomLeft, Point::new(0, 4)),
            (CanvasAnchor::Bottom, Point::new(2, 4)),
            (CanvasAnchor::BottomRight, Point::new(4, 4)),
        ];
        for (anchor, expected) in grow {
            assert_eq!(anchor.offset(4, 3, 8, 7), expected, "{anchor:?} grow");
        }

        // Shrink 9x7 -> 4x3 (negative offsets crop from top/left).
        let shrink = [
            (CanvasAnchor::TopLeft, Point::new(0, 0)),
            (CanvasAnchor::Center, Point::new(-3, -2)),
            (CanvasAnchor::BottomRight, Point::new(-5, -4)),
            (CanvasAnchor::Right, Point::new(-5, -2)),
            (CanvasAnchor::Bottom, Point::new(-3, -4)),
        ];
        for (anchor, expected) in shrink {
            assert_eq!(anchor.offset(9, 7, 4, 3), expected, "{anchor:?} shrink");
        }

        // Odd delta uses floor division for the centred anchors.
        assert_eq!(CanvasAnchor::Center.offset(5, 5, 6, 6), Point::new(0, 0));
        assert_eq!(CanvasAnchor::Center.offset(6, 6, 5, 5), Point::new(-1, -1));
    }

    #[test]
    fn resize_canvas_anchored_grows_with_transparent_border() {
        let mut doc = cleared_doc(2, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.set_selection(Some(Selection::full(2, 2)));

        assert!(doc.resize_canvas_anchored(4, 4, CanvasAnchor::Center));
        assert_eq!(doc.size(), Size::new(4, 4));
        assert!(doc.selection().is_none());
        // Offset (1,1): the old origin moved to (1,1).
        assert_eq!(pixel(&doc, 1, 1), Rgba8::RED);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 3, 3), Rgba8::TRANSPARENT);
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(4, 4));
        }
    }

    #[test]
    fn resize_canvas_anchored_places_content_at_every_anchor() {
        for anchor in CanvasAnchor::ALL {
            let mut doc = cleared_doc(2, 2);
            doc.active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::RED);
            assert!(doc.resize_canvas_anchored(5, 5, anchor), "{anchor:?}");
            let offset = anchor.offset(2, 2, 5, 5);
            assert_eq!(
                doc.active_layer().surface.get(offset),
                Some(Rgba8::RED),
                "{anchor:?} offset {offset:?}"
            );
            // Everything else is transparent.
            let red_count = doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .filter(|p| **p == Rgba8::RED)
                .count();
            assert_eq!(red_count, 1, "{anchor:?}");
        }
    }

    #[test]
    fn resize_canvas_anchored_shrinks_towards_the_anchor() {
        // 4x4 pattern with markers at the corners.
        let mut top_left = cleared_doc(4, 4);
        let mut bottom_right = cleared_doc(4, 4);
        let mut centred = cleared_doc(4, 4);
        top_left
            .active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        bottom_right
            .active_layer_mut()
            .surface
            .set(Point::new(3, 3), Rgba8::GREEN);
        centred
            .active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::BLUE);
        assert!(top_left.resize_canvas_anchored(2, 2, CanvasAnchor::TopLeft));
        assert!(bottom_right.resize_canvas_anchored(2, 2, CanvasAnchor::BottomRight));
        assert!(centred.resize_canvas_anchored(2, 2, CanvasAnchor::Center));
        assert_eq!(top_left.size(), Size::new(2, 2));
        assert_eq!(pixel(&top_left, 0, 0), Rgba8::RED);
        assert_eq!(pixel(&bottom_right, 1, 1), Rgba8::GREEN);
        // Center offset is (-1,-1): old (1,1) becomes new (0,0).
        assert_eq!(pixel(&centred, 0, 0), Rgba8::BLUE);
    }

    #[test]
    fn resize_canvas_anchored_same_size_is_noop_and_limits_clamp() {
        let mut doc = cleared_doc(2, 2);
        doc.set_selection(Some(Selection::full(2, 2)));
        let before = doc.snapshot();
        assert!(!doc.resize_canvas_anchored(2, 2, CanvasAnchor::BottomRight));
        assert!(doc.selection().is_some(), "no-op must keep the selection");
        assert_eq!(doc.snapshot().layers, before.layers);

        assert!(doc.resize_canvas_anchored(0, 0, CanvasAnchor::Center));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert!(!doc.resize_canvas_anchored(0, 0, CanvasAnchor::Center));
        assert!(doc.resize_canvas_anchored(MAX_IMAGE_DIMENSION + 500, 1, CanvasAnchor::TopLeft));
        assert_eq!(doc.size(), Size::new(MAX_IMAGE_DIMENSION, 1));
        assert!(!doc.resize_canvas_anchored(MAX_IMAGE_DIMENSION + 500, 1, CanvasAnchor::TopLeft));
    }

    // -----------------------------------------------------------------------
    // Free rotation
    // -----------------------------------------------------------------------

    #[test]
    fn rotate_multiples_of_90_are_exact_pixel_permutations() {
        let mut doc = cleared_doc(2, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 2), Rgba8::BLUE);
        doc.set_selection(Some(Selection::full(2, 3)));

        let mut cw_expected = doc.clone();
        cw_expected.rotate_90_cw();
        let mut cw = doc.clone();
        assert!(cw.rotate(90.0));
        assert_eq!(cw.size(), cw_expected.size());
        assert_eq!(cw.layers(), cw_expected.layers());
        assert!(cw.selection().is_none());
        assert_eq!(pixel(&cw, 2, 0), Rgba8::RED);

        let mut ccw_expected = doc.clone();
        ccw_expected.rotate_90_ccw();
        let mut ccw = doc.clone();
        assert!(ccw.rotate(270.0));
        assert_eq!(ccw.layers(), ccw_expected.layers());

        let mut cw2_expected = doc.clone();
        cw2_expected.rotate_90_cw();
        cw2_expected.rotate_90_cw();
        let mut half = doc.clone();
        assert!(half.rotate(180.0));
        assert_eq!(half.size(), cw2_expected.size());
        assert_eq!(half.layers(), cw2_expected.layers());
        assert_eq!(pixel(&half, 1, 2), Rgba8::RED);

        // Negative and wrapped angles resolve to the same permutation.
        for (angle, expected) in [(-90.0f32, 270.0f32), (450.0, 90.0), (-270.0, 90.0)] {
            let mut rotated = doc.clone();
            let mut reference = doc.clone();
            assert_eq!(
                rotated.rotate(angle),
                reference.rotate(expected),
                "angle {angle}"
            );
            assert_eq!(rotated.layers(), reference.layers(), "angle {angle}");
        }
    }

    #[test]
    fn rotate_noop_angles_leave_the_document_untouched() {
        let mut doc = cleared_doc(3, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        doc.set_selection(Some(Selection::full(3, 2)));
        let before = doc.snapshot();
        for angle in [
            0.0f32,
            360.0,
            -360.0,
            720.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            assert!(!doc.rotate(angle), "angle {angle} must be a no-op");
            assert_eq!(doc.size(), Size::new(3, 2));
            assert_eq!(doc.snapshot().layers, before.layers);
            assert!(doc.selection().is_some(), "no-op keeps the selection");
        }
    }

    #[test]
    fn rotate_45_centres_content_and_leaves_the_corners_transparent() {
        let mut doc = cleared_doc(9, 9);
        // Single white pixel exactly at the image centre.
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::WHITE);

        assert!(doc.rotate(45.0));
        // ceil(9 * sqrt(2)) = 13.
        assert_eq!(doc.size(), Size::new(13, 13));
        assert!(doc.selection().is_none());
        let centre = pixel(&doc, 6, 6);
        assert!(centre.r >= 250, "centre must stay white: {centre:?}");
        assert_eq!(centre.a, 255);
        // Corners fall outside the rotated source image.
        assert_eq!(pixel(&doc, 0, 0), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 12, 12), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 12, 0), Rgba8::TRANSPARENT);
        // The rotated single pixel only covers a small centre area.
        let opaque = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .filter(|p| p.a > 0)
            .count();
        assert!(
            (1..=9).contains(&opaque),
            "rotated impulse covers {opaque} pixels"
        );
    }

    #[test]
    fn rotate_45_rotates_every_layer_and_keeps_alpha_premultiplied() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::new(255, 0, 0, 128));
        let top = doc.add_layer("Top");
        doc.layers_mut()[top]
            .surface
            .set(Point::new(4, 4), Rgba8::BLUE);

        assert!(doc.rotate(45.0));
        assert_eq!(doc.size(), Size::new(13, 13));
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(13, 13));
        }
        let semi = doc.layers()[0].surface.get(Point::new(6, 6)).unwrap();
        assert!(
            semi.r >= 240 && semi.g <= 6 && semi.b <= 6,
            "semi red {semi:?}"
        );
        assert!((127..=128).contains(&semi.a), "alpha preserved: {semi:?}");
        let top_centre = doc.layers()[1].surface.get(Point::new(6, 6)).unwrap();
        assert!(top_centre.b >= 250, "blue layer centre {top_centre:?}");
    }

    #[test]
    fn rotate_45_twice_is_not_exact_but_keeps_the_centre() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::WHITE);
        let original = doc.snapshot();
        assert!(doc.rotate(45.0));
        assert!(doc.rotate(45.0));
        // 13 -> ceil(13 * sqrt(2)) = 19.
        assert_eq!(doc.size(), Size::new(19, 19));
        assert_ne!(doc.layers()[0].surface, original.layers[0].surface);
        let centre = pixel(&doc, 9, 9);
        assert!(centre.r >= 200, "centre after two rotations: {centre:?}");
    }

    #[test]
    fn rotated_canvas_size_matches_the_expansion_formula_and_clamps() {
        assert_eq!(rotated_canvas_size(4, 6, 0.0), (4, 6));
        assert_eq!(rotated_canvas_size(4, 6, 90.0), (6, 4));
        assert_eq!(rotated_canvas_size(4, 6, 270.0), (6, 4));
        assert_eq!(rotated_canvas_size(4, 6, 180.0), (4, 6));
        assert_eq!(rotated_canvas_size(4, 6, f32::NAN), (4, 6));
        assert_eq!(rotated_canvas_size(100, 50, 45.0), (107, 107));
        assert_eq!(
            rotated_canvas_size(MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION, 45.0),
            (MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION),
            "expanded size is clamped to the maximum dimension"
        );
        assert_eq!(
            rotated_canvas_size(0, 0, 45.0),
            (2, 2),
            "inputs clamp to at least 1"
        );
    }

    #[test]
    fn rotate_handles_empty_documents_without_panicking() {
        let mut doc = Document::from_surface(Surface::transparent(0, 0), "empty");
        assert!(doc.rotate(45.0));
        // Empty layers stay empty and transparent.
        assert!(doc.layers()[0].surface.pixels().iter().all(|p| p.a == 0));
        assert!(doc.selection().is_none());
    }

    #[test]
    fn canvas_ops_roundtrip_through_history_with_anchor_and_rotation() {
        let mut doc = cleared_doc(4, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.add_layer("Top");
        doc.active_layer_mut()
            .surface
            .set(Point::new(3, 2), Rgba8::BLUE);
        let mut history = History::new(8);

        history.record(doc.snapshot());
        assert!(doc.resize_canvas_anchored(7, 6, CanvasAnchor::BottomRight));
        history.record(doc.snapshot());
        assert!(doc.rotate(45.0));
        history.record(doc.snapshot());
        assert!(doc.rotate(180.0));

        for _ in 0..3 {
            let snapshot = history.undo(&doc).expect("undo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.size(), Size::new(4, 3));
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(
            doc.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[1].surface.get(Point::new(3, 2)),
            Some(Rgba8::BLUE)
        );

        for _ in 0..3 {
            let snapshot = history.redo(&doc).expect("redo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.width(), doc.height());
    }
    // -----------------------------------------------------------------------
    // Layer groups (v0.4, one nesting level)
    // -----------------------------------------------------------------------

    fn grouped_doc() -> Document {
        // Background black + a group with two bitmap children (red bottom,
        // blue top) + a top-level green layer.
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let group_index = doc.add_group("Group");
        assert_eq!(group_index, 1);
        let first = doc.add_layer_to_group(group_index, "Red").unwrap();
        doc.layers_mut()[group_index].children[first]
            .surface
            .fill(Rgba8::RED);
        let second = doc.add_layer_to_group(group_index, "Blue").unwrap();
        doc.layers_mut()[group_index].children[second]
            .surface
            .fill(Rgba8::BLUE);
        doc.set_active_path(&[0]);
        doc.add_layer("Green");
        doc.active_layer_mut().surface.fill(Rgba8::GREEN);
        doc.set_active_path(&[0]);
        doc
    }

    fn composite_pixel(doc: &Document, x: i32, y: i32) -> Rgba8 {
        doc.composite().get(Point::new(x, y)).expect("in bounds")
    }

    #[test]
    fn group_metadata_active_path_and_total_count() {
        let mut doc = Document::new(2, 2);
        let group = doc.add_group("Group");
        assert_eq!(group, 1);
        assert!(doc.layers()[group].is_group());
        assert_eq!(doc.active_path(), &[group]);
        assert_eq!(doc.active_index(), 1);
        assert_eq!(doc.active_child_index(), None);
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.total_layer_count(), 2);

        assert_eq!(doc.add_layer_to_group(group, "Child"), Some(0));
        assert_eq!(doc.active_path(), &[group, 0]);
        assert_eq!(doc.active_index(), 1);
        assert_eq!(doc.active_child_index(), Some(0));
        assert_eq!(doc.active_layer().name, "Child");
        assert_eq!(doc.total_layer_count(), 3);

        assert!(doc.set_active_path(&[0]));
        assert_eq!(doc.active_layer().name, "Background");
        assert!(doc.set_active_path(&[group, 0]));
        assert_eq!(doc.active_layer().name, "Child");

        // Invalid paths are rejected without changing the active path.
        for invalid in [
            vec![],
            vec![9],
            vec![group, 5],
            vec![0, 0],
            vec![group, 0, 0],
        ] {
            assert!(!doc.set_active_path(&invalid), "{invalid:?}");
            assert_eq!(doc.active_path(), &[group, 0]);
        }
        doc.set_active_index(0);
        assert_eq!(doc.active_path(), &[0]);

        // Empty groups are still groups.
        let empty = Layer::group(99, "Empty", 2, 2, Vec::new());
        assert!(empty.is_group());
        assert!(empty.children().is_empty());
        assert_eq!(empty.surface.size(), Size::new(2, 2));
    }

    #[test]
    fn group_composite_applies_children_then_group_metadata() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(200, 100, 50));
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Paint").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .fill(Rgba8::opaque(100, 200, 250));

        // Children composite bottom-to-top, then the group metadata is applied.
        assert_eq!(composite_pixel(&doc, 0, 0), Rgba8::opaque(100, 200, 250));
        doc.layers_mut()[group].opacity = 0.5;
        let out = doc.composite().get(Point::new(0, 0)).unwrap();
        assert!(approx(out.r, 150.0), "group opacity red {out:?}");
        assert!(approx(out.g, 150.0), "group opacity green {out:?}");
        assert!(approx(out.b, 150.0), "group opacity blue {out:?}");

        // Group blend mode applies to the composited children.
        doc.layers_mut()[group].opacity = 1.0;
        doc.layers_mut()[group].blend_mode = BlendMode::Multiply;
        let out = doc.composite().get(Point::new(0, 0)).unwrap();
        assert!(approx(out.r, 78.43), "multiply red {out:?}");
        assert!(approx(out.g, 78.43), "multiply green {out:?}");
        assert!(approx(out.b, 49.02), "multiply blue {out:?}");

        // Hidden groups contribute nothing; hidden children are skipped.
        doc.layers_mut()[group].blend_mode = BlendMode::Normal;
        doc.layers_mut()[group].visible = false;
        assert_eq!(composite_pixel(&doc, 0, 0), Rgba8::opaque(200, 100, 50));
        doc.layers_mut()[group].visible = true;
        doc.layers_mut()[group].children[child].visible = false;
        assert_eq!(composite_pixel(&doc, 0, 0), Rgba8::opaque(200, 100, 50));
        doc.layers_mut()[group].children[child].visible = true;
        doc.layers_mut()[group].children[child].opacity = 0.0;
        assert_eq!(composite_pixel(&doc, 0, 0), Rgba8::opaque(200, 100, 50));
    }

    #[test]
    fn groups_compose_children_in_order() {
        let doc = grouped_doc();
        // Group children: red below blue -> blue wins; green top layer wins.
        assert_eq!(composite_pixel(&doc, 0, 0), Rgba8::GREEN);
        let group = &doc.layers()[1];
        assert!(group.is_group());
        assert_eq!(group.children().len(), 2);
        assert_eq!(group.children()[0].name, "Red");
        assert_eq!(group.children()[1].name, "Blue");
        assert_eq!(
            group.children()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
    }

    #[test]
    fn render_layers_flattens_groups_to_synthetic_bitmaps() {
        let mut doc = grouped_doc();
        doc.layers_mut()[1].opacity = 0.75;
        doc.layers_mut()[1].blend_mode = BlendMode::Screen;
        let render = doc.render_layers();
        assert_eq!(render.len(), doc.layer_count());
        assert_eq!(render[0].name, "Background");
        assert!(!render[1].is_group(), "groups become synthetic bitmaps");
        assert_eq!(render[1].name, "Group");
        assert_eq!(render[1].opacity, 0.75);
        assert_eq!(render[1].blend_mode, BlendMode::Screen);
        // The synthetic surface is the composited children (blue over red).
        assert_eq!(render[1].surface.get(Point::new(0, 0)), Some(Rgba8::BLUE));
        // The document itself still contains a real group.
        assert!(doc.layers()[1].is_group());
        assert_eq!(doc.layers()[1].children().len(), 2);

        // Compositing the render list reproduces doc.composite().
        let mut manual = Surface::transparent(doc.width(), doc.height());
        for layer in &render {
            if !layer.visible || layer.opacity <= 0.0 {
                continue;
            }
            for (dst, src) in manual.pixels_mut().iter_mut().zip(layer.surface.pixels()) {
                *dst = crate::blend::blend_over(*dst, *src, layer.blend_mode, layer.opacity);
            }
        }
        assert_eq!(manual, doc.composite());
    }

    #[test]
    fn group_ungroup_group_layer_and_move_operations() {
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Top");
        doc.active_layer_mut().surface.fill(Rgba8::RED);

        // Wrap the bottom layer in a group.
        assert_eq!(doc.group_layer(0, "Wrapped"), Some(0));
        assert!(doc.layers()[0].is_group());
        assert_eq!(doc.layers()[0].children().len(), 1);
        assert_eq!(doc.active_path(), &[0, 0]);
        assert_eq!(doc.total_layer_count(), 3);
        assert_eq!(doc.group_layer(0, "Again"), None, "groups cannot nest");
        assert_eq!(doc.group_layer(99, "Nope"), None);

        // Move the top bitmap into the group (it is the active layer).
        doc.set_active_index(1);
        assert!(doc.move_layer_into_group(1, 0));
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.layers()[0].children().len(), 2);
        assert_eq!(
            doc.active_path(),
            &[0, 1],
            "moved layer becomes active child"
        );
        assert_eq!(doc.active_layer().name, "Top");
        assert!(!doc.move_layer_into_group(0, 0), "same index");
        assert!(!doc.move_layer_into_group(0, 5), "invalid group");
        assert!(!doc.move_layer_into_group(0, 0));

        // Dissolve the group: children return to the top level in order.
        assert!(doc.ungroup(0));
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.layers()[0].name, "Background");
        assert_eq!(doc.layers()[1].name, "Top");
        assert!(!doc.ungroup(0), "bitmaps cannot be ungrouped");

        // Empty group can be dissolved (removed) but not when it is the only
        // layer.
        let empty = doc.add_group("Empty");
        assert!(doc.ungroup(empty));
        assert_eq!(doc.layer_count(), 2);
    }

    #[test]
    fn active_child_editing_and_removal_clamp_the_path() {
        let mut doc = Document::new(3, 3);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        assert_eq!(doc.active_path(), &[group, child]);
        doc.active_layer_mut().surface.fill(Rgba8::RED);
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        // The group's placeholder surface stays transparent.
        assert_eq!(
            doc.layers()[group].surface.get(Point::new(0, 0)),
            Some(Rgba8::TRANSPARENT)
        );
        // fill_area and paint_stroke operate on the resolved child.
        assert!(doc.fill_area(Rect::new(0, 0, 3, 3), Rgba8::BLUE));
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(1, 1)),
            Some(Rgba8::BLUE)
        );

        // Removing the group while a child is active repairs the path.
        assert!(doc.remove_layer(group));
        assert_eq!(doc.active_index(), 0);
        assert!(doc.active_path().len() == 1);
        assert_eq!(doc.active_layer().name, "Background");

        // Deleting a layer below the active top-level entry shifts the index.
        let mut doc = Document::new(1, 1);
        doc.add_layer("A");
        doc.add_layer("B");
        doc.set_active_index(2);
        assert!(doc.remove_layer(1));
        assert_eq!(doc.active_index(), 1);
        assert_eq!(doc.active_layer().name, "B");
    }

    #[test]
    fn duplicate_group_assigns_fresh_ids_and_deep_copies() {
        let mut doc = Document::new(2, 2);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .fill(Rgba8::RED);
        let original_group_id = doc.layers()[group].id;
        let original_child_id = doc.layers()[group].children[child].id;
        let total_before = doc.total_layer_count();
        assert_eq!(total_before, 3);

        let copy_index = doc.duplicate_layer(group).expect("duplicate group");
        assert_eq!(copy_index, group + 1);
        // The group node plus its child are duplicated.
        assert_eq!(doc.total_layer_count(), total_before + 2);
        let copy = &doc.layers()[copy_index];
        assert!(copy.is_group());
        assert_eq!(copy.children().len(), 1);
        assert_ne!(copy.id, original_group_id);
        assert_ne!(copy.children()[0].id, original_child_id);
        assert!(copy.name.ends_with("copy"));
        // Deep copy: editing the duplicate does not touch the original.
        doc.layers_mut()[copy_index].children[0]
            .surface
            .fill(Rgba8::BLUE);
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        // New layers after duplication still get unique ids.
        let new_index = doc.add_layer("New");
        let ids: std::collections::HashSet<LayerId> =
            doc.layers().iter().map(|layer| layer.id).collect();
        assert!(ids.contains(&doc.layers()[new_index].id));
        let child_id = doc.layers()[copy_index].children()[0].id;
        assert_ne!(child_id, doc.layers()[new_index].id);
    }

    #[test]
    fn transforms_recurse_into_group_children() {
        // Group with a marker in the child; top-level marker elsewhere.
        let mut doc = Document::new(4, 3);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .fill(Rgba8::TRANSPARENT);
        doc.layers_mut()[group].children[child]
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.set_active_path(&[0]);
        doc.add_layer("Top");
        doc.active_layer_mut()
            .surface
            .set(Point::new(3, 2), Rgba8::BLUE);

        assert!(doc.rotate_90_cw());
        assert_eq!(doc.size(), Size::new(3, 4));
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(3, 4));
            for child in layer.children() {
                assert_eq!(child.surface.size(), Size::new(3, 4));
            }
        }
        // old (0,0) -> new (h-1, 0) = (2,0); top marker old (3,2) -> (0,3).
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(2, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[2].surface.get(Point::new(0, 3)),
            Some(Rgba8::BLUE)
        );

        assert!(doc.flip_horizontal());
        // Red marker mirrored from x=2 to x=0.
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );

        // Crop recurses into group children as well.
        assert!(doc.crop(Rect::new(0, 0, 2, 3)));
        assert_eq!(doc.size(), Size::new(2, 3));
        for child in doc.layers()[group].children() {
            assert_eq!(child.surface.size(), Size::new(2, 3));
        }
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );

        // Resize image and anchored canvas resize recurse too.
        assert!(doc.resize_image(4, 6, ResampleFilter::Nearest));
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(4, 6));
            for child in layer.children() {
                assert_eq!(child.surface.size(), Size::new(4, 6));
            }
        }
        assert!(doc.resize_canvas_anchored(6, 8, CanvasAnchor::BottomRight));
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(6, 8));
            for child in layer.children() {
                assert_eq!(child.surface.size(), Size::new(6, 8));
            }
        }

        // Free rotation expands every surface, groups included.
        assert!(doc.rotate(45.0));
        let expected = rotated_canvas_size(6, 8, 45.0);
        assert_eq!((doc.width(), doc.height()), expected);
        for child in doc.layers()[group].children() {
            assert_eq!(child.surface.size(), Size::new(expected.0, expected.1));
        }
    }

    #[test]
    fn merge_down_reduces_groups_to_bitmaps() {
        // Upper group over a bitmap lower layer.
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Red").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .fill(Rgba8::RED);
        doc.layers_mut()[group].opacity = 0.5;
        assert!(doc.merge_down(group));
        assert_eq!(doc.layer_count(), 1);
        assert!(!doc.layers()[0].is_group());
        assert!(doc.layers()[0].children().is_empty());
        assert_eq!(doc.layers()[0].name, "Background");
        assert_eq!(doc.layers()[0].blend_mode, BlendMode::Normal);
        assert_eq!(doc.layers()[0].opacity, 1.0);
        // 50 % red over black.
        assert!(approx(pixel(&doc, 0, 0).r, 127.5));

        // Group as the lower layer is reduced before merging the upper bitmap.
        let mut doc = Document::new(1, 1);
        let group = doc.add_group("LowerGroup");
        let child = doc.add_layer_to_group(group, "Red").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .fill(Rgba8::RED);
        // Drop the background so the group becomes the bottom layer.
        assert!(doc.remove_layer(0));
        doc.add_layer("Blue");
        doc.active_layer_mut().surface.fill(Rgba8::BLUE);
        assert!(doc.merge_down(1));
        assert_eq!(doc.layer_count(), 1);
        assert!(!doc.layers()[0].is_group());
        assert_eq!(pixel(&doc, 0, 0), Rgba8::BLUE);

        // Mixed visibility still rejects the merge.
        let mut doc = Document::new(1, 1);
        let group = doc.add_group("Hidden");
        let _ = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].visible = false;
        assert!(!doc.merge_down(group));
        assert_eq!(doc.total_layer_count(), 3);
    }

    #[test]
    fn flatten_and_layer_meta_handle_groups() {
        let mut doc = grouped_doc();
        let composite_before = doc.composite();
        let meta = doc.layer_meta();
        assert_eq!(meta.len(), 3);
        assert!(meta[1].is_group, "group metadata is flagged");
        assert_eq!(meta[1].children.len(), 2);
        assert_eq!(meta[1].children[0].name, "Red");
        assert!(!meta[0].is_group);
        assert!(meta[0].children.is_empty());

        doc.flatten();
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.total_layer_count(), 1);
        assert!(!doc.layers()[0].is_group());
        assert_eq!(doc.composite(), composite_before);
    }

    #[test]
    fn group_snapshot_roundtrip_and_undo() {
        let mut doc = grouped_doc();
        let mut history = History::new(8);
        let snapshot = doc.snapshot();
        assert_eq!(snapshot.active_path, vec![0]);
        assert_eq!(snapshot.layers.len(), 3);
        assert_eq!(snapshot.layers[1].children().len(), 2);

        history.record(doc.snapshot());
        doc.set_active_path(&[1, 0]);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.layers_mut()[1].opacity = 0.25;
        assert_eq!(doc.active_path(), &[1, 0]);
        assert_eq!(doc.total_layer_count(), 5);

        let previous = history.undo(&doc).expect("undo group edit");
        doc.restore(previous);
        // The recorded snapshot was taken while the top-level layer 0 was active.
        assert_eq!(doc.active_path(), &[0]);
        assert_eq!(
            doc.layers()[1].children()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(doc.layers()[1].opacity, 1.0);
        assert_eq!(doc.total_layer_count(), 5);
    }

    #[test]
    fn from_layers_accepts_groups_and_validates_children_sizes() {
        let child = Layer::new(2, "Child", Surface::new(2, 2, Rgba8::RED));
        let group = Layer::group(1, "Group", 2, 2, vec![child]);
        let doc = Document::from_layers(2, 2, "grouped", vec![group]).expect("valid group");
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.total_layer_count(), 2);
        assert_eq!(doc.composite().get(Point::new(0, 0)), Some(Rgba8::RED));
        assert!(doc.next_layer_id() >= 3);

        let bad_child = Layer::new(3, "Bad", Surface::new(3, 3, Rgba8::RED));
        let bad_group = Layer::group(1, "BadGroup", 2, 2, vec![bad_child]);
        assert!(Document::from_layers(2, 2, "bad", vec![bad_group]).is_none());
    }
    // -----------------------------------------------------------------------
    // Canvas fill + active-layer transformations
    // -----------------------------------------------------------------------

    #[test]
    fn resize_canvas_with_fill_fills_new_area_and_keeps_content() {
        let mut doc = cleared_doc(2, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.set_selection(Some(Selection::full(2, 2)));
        let fill = Rgba8::opaque(10, 20, 30);
        assert!(doc.resize_canvas_anchored_with_fill(4, 4, CanvasAnchor::TopLeft, fill));
        assert_eq!(doc.size(), Size::new(4, 4));
        assert!(doc.selection().is_none());
        // Old content (including its transparent pixels) is copied unchanged on
        // top of the fill; the fill only shows in the newly exposed area.
        assert_eq!(pixel(&doc, 0, 0), Rgba8::RED);
        assert_eq!(pixel(&doc, 1, 1), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 2, 0), fill);
        assert_eq!(pixel(&doc, 3, 3), fill);

        // Fill alpha is preserved in the newly exposed area.
        let mut doc = cleared_doc(2, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::new(5, 6, 7, 42));
        let translucent = Rgba8::new(200, 100, 50, 128);
        assert!(doc.resize_canvas_anchored_with_fill(3, 1, CanvasAnchor::BottomRight, translucent));
        // BottomRight on 2 -> 3 puts the old content at x = 1.
        assert_eq!(pixel(&doc, 0, 0), translucent);
        assert_eq!(pixel(&doc, 1, 0), Rgba8::TRANSPARENT);
        assert_eq!(pixel(&doc, 2, 0), Rgba8::new(5, 6, 7, 42));

        // Same size is a no-op and keeps the selection.
        doc.set_selection(Some(Selection::full(3, 1)));
        assert!(!doc.resize_canvas_anchored_with_fill(3, 1, CanvasAnchor::Center, Rgba8::WHITE));
        assert!(doc.selection().is_some());
    }

    #[test]
    fn resize_canvas_with_fill_anchor_positions_and_limits() {
        for anchor in CanvasAnchor::ALL {
            let mut doc = cleared_doc(2, 2);
            doc.active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::RED);
            let fill = Rgba8::opaque(1, 2, 3);
            assert!(doc.resize_canvas_anchored_with_fill(5, 5, anchor, fill));
            let offset = anchor.offset(2, 2, 5, 5);
            assert_eq!(
                doc.active_layer().surface.get(offset),
                Some(Rgba8::RED),
                "{anchor:?} keeps content at its offset"
            );
            // Outside the old 2x2 region the fill is visible; inside it the old
            // pixels are copied (transparent except the marker).
            for y in 0..5 {
                for x in 0..5 {
                    let inside_old = (offset.x..offset.x + 2).contains(&x)
                        && (offset.y..offset.y + 2).contains(&y);
                    let expected = if (x, y) == (offset.x, offset.y) {
                        Rgba8::RED
                    } else if inside_old {
                        Rgba8::TRANSPARENT
                    } else {
                        fill
                    };
                    assert_eq!(
                        doc.active_layer().surface.get(Point::new(x, y)),
                        Some(expected),
                        "{anchor:?} pixel ({x},{y})"
                    );
                }
            }
        }

        // Zero/oversized dimensions are clamped like resize_canvas_anchored.
        let mut doc = cleared_doc(2, 2);
        assert!(doc.resize_canvas_anchored_with_fill(0, 0, CanvasAnchor::Center, Rgba8::WHITE));
        assert_eq!(doc.size(), Size::new(1, 1));
        assert!(!doc.resize_canvas_anchored_with_fill(0, 0, CanvasAnchor::Center, Rgba8::WHITE));
        assert!(doc.resize_canvas_anchored_with_fill(
            MAX_IMAGE_DIMENSION + 100,
            1,
            CanvasAnchor::TopLeft,
            Rgba8::BLACK
        ));
        assert_eq!(doc.size(), Size::new(MAX_IMAGE_DIMENSION, 1));
    }

    #[test]
    fn resize_canvas_with_fill_recurses_into_groups() {
        let mut doc = cleared_doc(2, 2);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        let fill = Rgba8::opaque(9, 8, 7);
        assert!(doc.resize_canvas_anchored_with_fill(4, 4, CanvasAnchor::Center, fill));
        assert_eq!(doc.size(), Size::new(4, 4));
        for layer in doc.layers() {
            assert_eq!(layer.surface.size(), Size::new(4, 4));
            for child in layer.children() {
                assert_eq!(child.surface.size(), Size::new(4, 4));
            }
        }
        // Child content moved from (1,1) to (2,2) over the fill.
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(2, 2)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.layers()[group].children[child]
                .surface
                .get(Point::new(0, 0)),
            Some(fill)
        );
        // The group placeholder surface is filled as well.
        assert_eq!(
            doc.layers()[group].surface.get(Point::new(0, 0)),
            Some(fill)
        );
    }

    #[test]
    fn rotate_active_layer_90_180_270_are_exact() {
        let mut doc = cleared_doc(4, 4);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.active_layer_mut()
            .surface
            .set(Point::new(3, 0), Rgba8::GREEN);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 3), Rgba8::BLUE);
        doc.active_layer_mut()
            .surface
            .set(Point::new(3, 3), Rgba8::WHITE);
        let source = doc.active_layer().surface.clone();
        doc.set_selection(Some(Selection::full(4, 4)));

        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(doc.size(), Size::new(4, 4));
        assert_eq!(doc.active_layer().surface, source.rotated_90_cw());
        assert!(
            doc.selection().is_some(),
            "layer rotation keeps the selection"
        );

        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(
            doc.active_layer().surface,
            source.rotated_90_cw().rotated_90_cw()
        );
        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(doc.active_layer().surface, source.rotated_90_ccw());
        // One more 90 restores the original layer.
        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(doc.active_layer().surface, source);

        // 180 and 270 are exact permutations as well.
        let mut doc = cleared_doc(4, 4);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 2), Rgba8::RED);
        let source = doc.active_layer().surface.clone();
        assert!(doc.rotate_active_layer(180.0));
        assert_eq!(
            doc.active_layer().surface,
            source.rotated_90_cw().rotated_90_cw()
        );
        // 180 + 270 = 90 degrees clockwise.
        assert!(doc.rotate_active_layer(270.0));
        assert_eq!(doc.active_layer().surface, source.rotated_90_cw());
        // Another 270 completes the full turn.
        assert!(doc.rotate_active_layer(270.0));
        assert_eq!(doc.active_layer().surface, source);
    }

    #[test]
    fn rotate_active_layer_centers_non_square_content_in_the_canvas() {
        // 4x3 canvas, marker near the centre so it survives the crop.
        let mut doc = cleared_doc(4, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(doc.size(), Size::new(4, 3), "document size never changes");
        // rotated 3x4: old (1,1) -> (h-1-y=1, x=1) -> centred y-1 -> (1,0).
        assert_eq!(
            doc.active_layer().surface.get(Point::new(1, 0)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::TRANSPARENT)
        );

        let mut doc = cleared_doc(4, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        assert!(doc.rotate_active_layer(270.0));
        assert_eq!(doc.size(), Size::new(4, 3));
        // CCW 3x4: old (1,1) -> (y=1, w-1-x=2) -> centred y-1 -> (1,1).
        assert_eq!(
            doc.active_layer().surface.get(Point::new(1, 1)),
            Some(Rgba8::RED)
        );

        let mut doc = cleared_doc(4, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        assert!(doc.rotate_active_layer(180.0));
        assert_eq!(doc.size(), Size::new(4, 3));
        // 180: old (1,1) -> (w-1-x=2, h-1-y=1).
        assert_eq!(
            doc.active_layer().surface.get(Point::new(2, 1)),
            Some(Rgba8::RED)
        );
    }

    #[test]
    fn rotate_active_layer_45_rotates_around_the_centre() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::WHITE);
        assert!(doc.rotate_active_layer(45.0));
        assert_eq!(doc.size(), Size::new(9, 9), "document size never changes");
        let centre = doc.active_layer().surface.get(Point::new(4, 4)).unwrap();
        assert!(centre.r >= 200, "centre stays bright: {centre:?}");
        assert_eq!(centre.a, 255);
        for (x, y) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
            assert_eq!(
                doc.active_layer().surface.get(Point::new(x, y)),
                Some(Rgba8::TRANSPARENT),
                "corner ({x},{y}) is transparent"
            );
        }
        let opaque = doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .filter(|pixel| pixel.a > 0)
            .count();
        assert!(opaque <= 9, "rotated impulse covers {opaque} pixels");
    }

    #[test]
    fn rotate_active_layer_noop_and_group_guard() {
        let mut doc = cleared_doc(3, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        let before = doc.active_layer().surface.clone();
        for angle in [0.0f32, 360.0, -360.0, 720.0, f32::NAN, f32::INFINITY] {
            assert!(!doc.rotate_active_layer(angle), "angle {angle}");
            assert_eq!(doc.active_layer().surface, before);
        }

        // A top-level group cannot be rotated as a bitmap.
        let group = doc.add_group("Group");
        assert_eq!(doc.active_path(), &[group]);
        assert!(!doc.rotate_active_layer(90.0));
        assert!(!doc.flip_active_layer_horizontal());
        assert!(!doc.flip_active_layer_vertical());
        assert!(doc.layers()[group].is_group());

        // A bitmap child inside a group can be rotated without touching the
        // group placeholder or sibling layers.
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .set(Point::new(0, 0), Rgba8::BLUE);
        let group_surface_before = doc.layers()[group].surface.clone();
        let child_before = doc.layers()[group].children[child].surface.clone();
        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(
            doc.layers()[group].children[child].surface,
            child_before.rotated_90_cw()
        );
        assert_eq!(doc.layers()[group].surface, group_surface_before);
    }

    #[test]
    fn flip_active_layer_is_an_involution_and_guards_groups() {
        let mut doc = cleared_doc(3, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 1), Rgba8::RED);
        let source = doc.active_layer().surface.clone();
        assert!(doc.flip_active_layer_horizontal());
        assert_eq!(pixel(&doc, 2, 1), Rgba8::RED);
        assert_eq!(doc.size(), Size::new(3, 2));
        assert!(doc.flip_active_layer_horizontal());
        assert_eq!(doc.active_layer().surface, source);

        assert!(doc.flip_active_layer_vertical());
        assert_eq!(pixel(&doc, 0, 0), Rgba8::RED);
        assert!(doc.flip_active_layer_vertical());
        assert_eq!(doc.active_layer().surface, source);

        let group = doc.add_group("Group");
        assert_eq!(doc.active_path(), &[group]);
        assert!(!doc.flip_active_layer_horizontal());
        assert!(!doc.flip_active_layer_vertical());
    }

    #[test]
    fn canvas_fill_and_layer_transforms_roundtrip_through_history() {
        let mut doc = cleared_doc(3, 2);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        let mut history = History::new(8);
        let original_size = doc.size();

        history.record(doc.snapshot());
        assert!(doc.resize_canvas_anchored_with_fill(
            6,
            5,
            CanvasAnchor::Center,
            Rgba8::opaque(4, 5, 6)
        ));
        history.record(doc.snapshot());
        assert!(doc.rotate_active_layer(90.0));
        history.record(doc.snapshot());
        assert!(doc.flip_active_layer_vertical());

        for _ in 0..3 {
            let snapshot = history.undo(&doc).expect("undo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.size(), original_size);
        assert_eq!(pixel(&doc, 0, 0), Rgba8::RED);
        assert_eq!(doc.total_layer_count(), 1);

        for _ in 0..3 {
            let snapshot = history.redo(&doc).expect("redo step");
            doc.restore(snapshot);
        }
        assert_eq!(doc.size(), Size::new(6, 5));
    }
    // -----------------------------------------------------------------------
    // Selection inversion
    // -----------------------------------------------------------------------

    #[test]
    fn invert_selection_without_selection_selects_everything() {
        let mut doc = Document::new(4, 3);
        assert!(doc.invert_selection());
        let selection = doc.selection().expect("selection exists after invert");
        assert_eq!((selection.width(), selection.height()), (4, 3));
        for y in 0..3 {
            for x in 0..4 {
                assert_eq!(selection.coverage(Point::new(x, y)), 255);
            }
        }
        assert_eq!(selection.bounds(), Some(Rect::new(0, 0, 4, 3)));
    }

    #[test]
    fn invert_selection_complements_rectangle_and_soft_masks() {
        let mut doc = Document::new(6, 5);
        doc.select_rect(Rect::new(1, 1, 2, 2));
        assert!(doc.invert_selection());
        let inverted = doc.selection().unwrap();
        assert_eq!(inverted.coverage(Point::new(0, 0)), 255);
        assert_eq!(inverted.coverage(Point::new(1, 1)), 0);
        assert_eq!(inverted.coverage(Point::new(2, 2)), 0);
        assert_eq!(inverted.coverage(Point::new(4, 4)), 255);
        assert_eq!((inverted.width(), inverted.height()), (6, 5));

        // Soft/anti-aliased coverage is complemented, not binarised.
        doc.select_ellipse(Rect::new(0, 0, 6, 5));
        let original = doc.selection().unwrap().clone();
        assert!(doc.invert_selection());
        let inverted = doc.selection().unwrap();
        for y in 0..5 {
            for x in 0..6 {
                let point = Point::new(x, y);
                assert_eq!(
                    inverted.coverage(point),
                    255 - original.coverage(point),
                    "coverage at {point:?}"
                );
            }
        }
    }

    #[test]
    fn invert_selection_empty_full_and_idempotence() {
        // Empty mask -> full mask.
        let mut doc = Document::new(3, 3);
        doc.set_selection(Some(Selection::empty(3, 3)));
        assert!(doc.invert_selection());
        assert_eq!(doc.selection().unwrap().pixel_count(), 9);

        // Full mask -> empty mask (selection still exists).
        assert!(doc.invert_selection());
        let empty = doc.selection().unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.bounds(), None);

        // Two inversions restore the previous mask exactly.
        doc.select_rect(Rect::new(0, 0, 2, 2));
        let original = doc.selection().unwrap().clone();
        assert!(doc.invert_selection());
        assert!(doc.invert_selection());
        assert_eq!(doc.selection().unwrap(), &original);

        // No selection -> all -> none -> all.
        let mut doc = Document::new(2, 2);
        assert!(doc.invert_selection());
        assert_eq!(doc.selection().unwrap().pixel_count(), 4);
        assert!(doc.invert_selection());
        assert_eq!(doc.selection().unwrap().pixel_count(), 0);
        assert!(doc.invert_selection());
        assert_eq!(doc.selection().unwrap().pixel_count(), 4);
    }

    #[test]
    fn invert_selection_replaces_stale_dimensions_with_full_mask() {
        let mut doc = Document::new(4, 4);
        doc.set_selection(Some(Selection::empty(2, 2)));
        assert!(doc.invert_selection());
        let selection = doc.selection().unwrap();
        assert_eq!((selection.width(), selection.height()), (4, 4));
        assert_eq!(selection.pixel_count(), 16);
    }

    #[test]
    fn invert_selection_does_not_touch_pixels() {
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 2), Rgba8::RED);
        let before = doc.snapshot();
        assert!(doc.invert_selection());
        assert_eq!(doc.layers()[0].surface, before.layers[0].surface);
        assert_eq!(doc.total_layer_count(), before.layers.len());
    }
    // -----------------------------------------------------------------------
    // Active-layer rotate/zoom
    // -----------------------------------------------------------------------

    fn layer_alpha_count(surface: &Surface) -> usize {
        surface.pixels().iter().filter(|pixel| pixel.a > 0).count()
    }

    #[test]
    fn transform_active_layer_identity_and_guards() {
        let mut doc = cleared_doc(5, 4);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        let before = doc.active_layer().surface.clone();
        for (angle, scale) in [
            (0.0f32, 1.0f32),
            (-0.0, 1.0),
            (360.0, 1.0),
            (720.0, 1.0),
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (0.0, f32::NAN),
        ] {
            assert!(
                !doc.transform_active_layer(angle, scale),
                "angle {angle}, scale {scale} must be an identity"
            );
            assert_eq!(doc.active_layer().surface, before);
        }
        assert_eq!(doc.size(), Size::new(5, 4));

        // Non-identity transformations are applied.
        assert!(doc.transform_active_layer(0.0, 2.0));
        assert!(doc.transform_active_layer(45.0, 1.0));
        assert_eq!(doc.size(), Size::new(5, 4), "document size never changes");
    }

    #[test]
    fn transform_active_layer_90_180_270_with_scale_one_are_exact() {
        // Square canvas: transform(90, 1) equals the exact layer rotation.
        let mut doc = cleared_doc(4, 4);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.active_layer_mut()
            .surface
            .set(Point::new(3, 0), Rgba8::GREEN);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 3), Rgba8::BLUE);
        let source = doc.active_layer().surface.clone();

        let mut expected = doc.clone();
        assert!(expected.rotate_active_layer(90.0));
        assert!(doc.transform_active_layer(90.0, 1.0));
        assert_eq!(doc.active_layer().surface, expected.active_layer().surface);
        assert_eq!(doc.active_layer().surface, source.rotated_90_cw());

        // Four 90 degree steps on a square canvas restore the layer exactly.
        let mut doc = cleared_doc(4, 4);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 2), Rgba8::RED);
        let source = doc.active_layer().surface.clone();
        for _ in 0..4 {
            assert!(doc.transform_active_layer(90.0, 1.0));
        }
        assert_eq!(doc.active_layer().surface, source);
        // 180 and 270 match the exact layer rotation as well.
        let mut doc = cleared_doc(4, 3);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        let mut expected = doc.clone();
        assert!(expected.rotate_active_layer(180.0));
        assert!(doc.transform_active_layer(180.0, 1.0));
        assert_eq!(doc.active_layer().surface, expected.active_layer().surface);
        assert!(expected.rotate_active_layer(90.0));
        assert!(doc.transform_active_layer(90.0, 1.0));
        assert_eq!(doc.active_layer().surface, expected.active_layer().surface);
        assert_eq!(doc.size(), Size::new(4, 3));
    }

    #[test]
    fn transform_active_layer_45_degrees_keeps_centre_and_clears_corners() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        assert!(doc.transform_active_layer(45.0, 1.0));
        assert_eq!(doc.size(), Size::new(9, 9));
        let surface = &doc.active_layer().surface;
        assert_eq!(
            surface.get(Point::new(4, 4)).unwrap().a,
            255,
            "centre opaque"
        );
        for (x, y) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
            assert_eq!(
                surface.get(Point::new(x, y)).unwrap().a,
                0,
                "corner ({x},{y}) transparent"
            );
        }
        assert!(
            layer_alpha_count(surface) < 81,
            "rotated canvas has transparent corners"
        );
    }

    #[test]
    fn transform_active_layer_scales_up_and_down() {
        // 11x11 transparent layer with a 3x3 white block in the centre.
        let mut doc = cleared_doc(11, 11);
        for y in 4..=6 {
            for x in 4..=6 {
                doc.active_layer_mut()
                    .surface
                    .set(Point::new(x, y), Rgba8::WHITE);
            }
        }
        let before = layer_alpha_count(&doc.active_layer().surface);
        assert_eq!(before, 9);

        // Scale 2 zooms in: the block covers roughly four times the area.
        let mut up = doc.clone();
        assert!(up.transform_active_layer(0.0, 2.0));
        let scaled_up = layer_alpha_count(&up.active_layer().surface);
        assert!(scaled_up > before, "zoom-in grows the block: {scaled_up}");
        assert_eq!(
            up.active_layer().surface.get(Point::new(5, 5)).unwrap().a,
            255
        );
        assert_eq!(
            up.active_layer().surface.get(Point::new(0, 0)).unwrap().a,
            0
        );

        // Scale 0.5 zooms out: the block shrinks.
        let mut down = doc.clone();
        assert!(down.transform_active_layer(0.0, 0.5));
        let scaled_down = layer_alpha_count(&down.active_layer().surface);
        assert!(
            scaled_down < before,
            "zoom-out shrinks the block: {scaled_down}"
        );
        assert!(down.active_layer().surface.get(Point::new(5, 5)).unwrap().a > 0);

        // Clamping: 0 behaves like 0.01, 1000 like 16.
        let mut zero = doc.clone();
        let mut minimum = doc.clone();
        assert!(zero.transform_active_layer(0.0, 0.0));
        assert!(minimum.transform_active_layer(0.0, 0.01));
        assert_eq!(zero.active_layer().surface, minimum.active_layer().surface);
        let mut huge = doc.clone();
        let mut maximum = doc.clone();
        assert!(huge.transform_active_layer(0.0, 1000.0));
        assert!(maximum.transform_active_layer(0.0, 16.0));
        assert_eq!(huge.active_layer().surface, maximum.active_layer().surface);
    }

    #[test]
    fn transform_active_layer_combines_rotation_and_scale() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        // Mark an asymmetric corner to prove the combination is not a pure
        // rotation.
        doc.active_layer_mut()
            .surface
            .set(Point::new(6, 2), Rgba8::RED);
        let rotation_only = {
            let mut copy = doc.clone();
            assert!(copy.transform_active_layer(45.0, 1.0));
            copy
        };
        assert!(doc.transform_active_layer(45.0, 1.5));
        assert_ne!(
            doc.active_layer().surface,
            rotation_only.active_layer().surface,
            "scale changes the result"
        );
        assert_eq!(doc.size(), Size::new(9, 9));
        assert_eq!(
            doc.active_layer().surface.get(Point::new(4, 4)).unwrap().a,
            255,
            "centre stays opaque"
        );
        // Zooming in covers more of the rotated canvas: more opaque pixels than
        // the rotation-only result.
        assert!(
            layer_alpha_count(&doc.active_layer().surface)
                > layer_alpha_count(&rotation_only.active_layer().surface),
            "scale 1.5 covers more area"
        );
        assert_eq!(
            doc.active_layer().surface.get(Point::new(4, 4)).unwrap().r,
            255
        );
    }

    #[test]
    fn transform_active_layer_preserves_alpha_and_handles_degenerate_sizes() {
        let mut doc = cleared_doc(9, 9);
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::new(255, 0, 0, 128));
        assert!(doc.transform_active_layer(45.0, 1.0));
        let centre = doc.active_layer().surface.get(Point::new(4, 4)).unwrap();
        assert!(
            (127..=129).contains(&centre.a),
            "alpha preserved: {centre:?}"
        );
        assert!(centre.r > 250 && centre.g < 5);

        // 1x1 documents keep their only pixel.
        let mut single = cleared_doc(1, 1);
        single
            .active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::new(10, 20, 30, 77));
        assert!(single.transform_active_layer(45.0, 1.0));
        let pixel = single.active_layer().surface.get(Point::new(0, 0)).unwrap();
        assert_eq!((pixel.r, pixel.g, pixel.b, pixel.a), (10, 20, 30, 77));

        // Empty documents are a no-op.
        let mut empty = Document::from_surface(Surface::transparent(0, 0), "empty");
        assert!(!empty.transform_active_layer(45.0, 2.0));
    }

    #[test]
    fn transform_active_layer_guards_groups_and_touches_only_the_active_layer() {
        let mut doc = cleared_doc(5, 5);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::RED);
        doc.add_layer("Second");
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::BLUE);
        doc.set_selection(Some(Selection::full(5, 5)));
        let bottom_before = doc.layers()[0].surface.clone();
        let selection_before = doc.selection().cloned();

        // Active top-level group -> false.
        let group = doc.add_group("Group");
        assert_eq!(doc.active_path(), &[group]);
        assert!(!doc.transform_active_layer(45.0, 1.0));
        assert!(doc.layers()[group].is_group());

        // Active bitmap child inside the group is transformed; everything else
        // stays untouched.
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .fill(Rgba8::WHITE);
        let sibling_before = doc.layers()[1].surface.clone();
        let group_surface_before = doc.layers()[group].surface.clone();
        assert!(doc.transform_active_layer(45.0, 1.0));
        assert_ne!(
            doc.layers()[group].children[child].surface,
            doc.layers()[group].surface,
            "child changed"
        );
        assert_eq!(doc.layers()[group].surface, group_surface_before);
        assert_eq!(doc.layers()[1].surface, sibling_before);
        assert_eq!(doc.layers()[0].surface, bottom_before);
        assert_eq!(doc.selection(), selection_before.as_ref());
    }

    #[test]
    fn transform_active_layer_nan_parameters_and_history_roundtrip() {
        let mut doc = cleared_doc(7, 5);
        doc.active_layer_mut()
            .surface
            .set(Point::new(2, 1), Rgba8::RED);
        let original = doc.active_layer().surface.clone();

        // NaN angle behaves like 0, NaN scale like 1.
        let mut nan_angle = doc.clone();
        assert!(nan_angle.transform_active_layer(f32::NAN, 2.0));
        let mut zero_angle = doc.clone();
        assert!(zero_angle.transform_active_layer(0.0, 2.0));
        assert_eq!(
            nan_angle.active_layer().surface,
            zero_angle.active_layer().surface
        );
        let mut nan_scale = doc.clone();
        assert!(nan_scale.transform_active_layer(90.0, f32::NAN));
        let mut unit_scale = doc.clone();
        assert!(unit_scale.transform_active_layer(90.0, 1.0));
        assert_eq!(
            nan_scale.active_layer().surface,
            unit_scale.active_layer().surface
        );

        // Snapshot/restore and history integration.
        let mut history = History::new(4);
        history.record(doc.snapshot());
        assert!(doc.transform_active_layer(45.0, 1.5));
        let previous = history.undo(&doc).expect("undo");
        doc.restore(previous);
        assert_eq!(doc.active_layer().surface, original);
        assert_eq!(doc.size(), Size::new(7, 5));
        assert_eq!(doc.total_layer_count(), 1);
    }
    // -----------------------------------------------------------------------
    // DPI metadata
    // -----------------------------------------------------------------------

    #[test]
    fn dpi_defaults_to_96_for_all_constructors() {
        assert_eq!(DPI_DEFAULT, 96.0);
        assert_eq!(DPI_MIN, 1.0);
        assert_eq!(DPI_MAX, 1000.0);
        for document in [
            Document::new(4, 3),
            Document::from_surface(Surface::transparent(4, 3), "Surface"),
            Document::from_layers(
                4,
                3,
                "Layers",
                vec![Layer::new(1, "L", Surface::transparent(4, 3))],
            )
            .unwrap(),
        ] {
            assert_eq!(document.dpi(), (DPI_DEFAULT, DPI_DEFAULT));
            assert_eq!(document.dpi_x(), 96.0);
            assert_eq!(document.dpi_y(), 96.0);
        }
    }

    #[test]
    fn dpi_sanitizing_clamps_and_replaces_nan() {
        assert_eq!(sanitize_dpi(f32::NAN), 96.0);
        assert_eq!(sanitize_dpi(-5.0), 1.0);
        assert_eq!(sanitize_dpi(0.0), 1.0);
        assert_eq!(sanitize_dpi(5000.0), 1000.0);
        assert_eq!(sanitize_dpi(f32::INFINITY), 1000.0);
        assert_eq!(sanitize_dpi(300.0), 300.0);
        assert_eq!(sanitize_dpi(72.5), 72.5);

        let mut document = Document::new(2, 2);
        document.set_dpi(300.0, 72.0);
        assert_eq!(document.dpi(), (300.0, 72.0));
        document.set_dpi(f32::NAN, 0.5);
        assert_eq!(document.dpi(), (96.0, 1.0));
        document.set_dpi(1000.0, 1000.0);
        assert_eq!(document.dpi(), (1000.0, 1000.0));
        // Setting DPI never touches pixels, size or layers.
        assert_eq!(document.size(), Size::new(2, 2));
        assert_eq!(document.total_layer_count(), 1);
    }

    #[test]
    fn new_with_dpi_sanitizes_both_values() {
        let document = Document::new_with_dpi(5, 4, 300.0, 150.0);
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert_eq!(document.size(), Size::new(5, 4));
        let clamped = Document::new_with_dpi(5, 4, 0.0, 5000.0);
        assert_eq!(clamped.dpi(), (1.0, 1000.0));
        let nan = Document::new_with_dpi(5, 4, f32::NAN, f32::NAN);
        assert_eq!(nan.dpi(), (96.0, 96.0));
        // Zero dimensions still get clamped to at least 1x1 by `new`.
        let minimal = Document::new_with_dpi(0, 0, 72.0, 72.0);
        assert_eq!(minimal.size(), Size::new(1, 1));
        assert_eq!(minimal.dpi(), (72.0, 72.0));
    }

    #[test]
    fn snapshot_and_restore_roundtrip_dpi() {
        let mut document = Document::new(4, 4);
        document.set_dpi(300.0, 150.0);
        let snapshot = document.snapshot();
        assert_eq!((snapshot.dpi_x, snapshot.dpi_y), (300.0, 150.0));
        document.set_dpi(72.0, 72.0);
        document.restore(snapshot);
        assert_eq!(document.dpi(), (300.0, 150.0));

        // Snapshots from older versions (default 96) and invalid values are
        // repaired on restore.
        let mut snapshot = document.snapshot();
        snapshot.dpi_x = f32::NAN;
        snapshot.dpi_y = 0.0;
        document.restore(snapshot);
        assert_eq!(document.dpi(), (96.0, 1.0));
    }

    #[test]
    fn history_undo_and_redo_restore_dpi() {
        let mut document = Document::new(3, 3);
        document.set_dpi(300.0, 200.0);
        let mut history = History::new(4);
        history.record(document.snapshot());
        document.set_dpi(72.0, 96.0);
        let before = document.snapshot();
        history.record(before);
        document.set_dpi(600.0, 600.0);

        let undo = history.undo(&document).unwrap();
        document.restore(undo);
        assert_eq!(document.dpi(), (72.0, 96.0));
        let undo = history.undo(&document).unwrap();
        document.restore(undo);
        assert_eq!(document.dpi(), (300.0, 200.0));
        let redo = history.redo(&document).unwrap();
        document.restore(redo);
        assert_eq!(document.dpi(), (72.0, 96.0));
    }

    #[test]
    fn image_operations_preserve_dpi() {
        let mut document = Document::new(8, 6);
        document.set_dpi(300.0, 150.0);

        assert!(document.resize_image(5, 4, ResampleFilter::Bilinear));
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.resize_canvas_anchored(10, 9, CanvasAnchor::Center));
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.crop(Rect::new(1, 1, 4, 4)));
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.rotate_90_cw());
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.rotate(37.0));
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.flip_horizontal());
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.transform_active_layer(45.0, 1.5));
        assert_eq!(document.dpi(), (300.0, 150.0));
        assert!(document.rotate_active_layer(90.0));
        assert_eq!(document.dpi(), (300.0, 150.0));

        // Layer/selection operations do not touch DPI either.
        document.add_layer("Extra");
        document.set_selection(Some(Selection::full(document.width(), document.height())));
        document.invert_selection();
        assert_eq!(document.dpi(), (300.0, 150.0));
    }

    #[test]
    fn dpi_survives_snapshot_of_mutated_document_and_is_independent_of_size() {
        let mut document = Document::new_with_dpi(6, 4, 144.0, 288.0);
        let snapshot = document.snapshot();
        document.set_dpi(96.0, 96.0);
        document.restore(snapshot);
        assert_eq!(document.dpi(), (144.0, 288.0));
        assert_eq!(document.size(), Size::new(6, 4));

        // DPI does not affect compositing.
        document.active_layer_mut().surface.fill(Rgba8::RED);
        let snapshot_dpi = document.snapshot();
        let composite = document.composite();
        assert_eq!(composite.get(Point::new(0, 0)).unwrap().r, 255);
        assert_eq!(snapshot_dpi.dpi_x, 144.0);
    }
    // -----------------------------------------------------------------------
    // Snapshot codec (compressed history)
    // -----------------------------------------------------------------------

    #[test]
    fn snapshot_codec_roundtrips_everything() {
        let mut doc = Document::new_with_dpi(6, 5, 300.0, 150.0);
        doc.name = "Projekt".into();
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        doc.add_layer("Second");
        doc.active_layer_mut()
            .surface
            .set(Point::new(4, 3), Rgba8::BLUE);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Kind").unwrap();
        doc.layers_mut()[group].children[child]
            .surface
            .set(Point::new(0, 0), Rgba8::GREEN);
        doc.set_selection(Some(Selection::ellipse(6, 5, Rect::new(1, 0, 4, 4))));

        let snapshot = doc.snapshot();
        let bytes = encode_snapshot(&snapshot);
        assert_eq!(
            encode_snapshot(&snapshot),
            bytes,
            "encoding is deterministic"
        );
        let decoded = decode_snapshot(&bytes).expect("valid snapshot decodes");
        assert_eq!(decoded, snapshot);
        // The codec preserves the group structure and metadata.
        assert_eq!(decoded.layers[group].name, "Group");
        assert!(decoded.layers[group].is_group());
        assert_eq!(decoded.layers[group].children.len(), 1);
        assert_eq!(decoded.dpi_x, 300.0);
        assert_eq!(decoded.dpi_y, 150.0);
        assert_eq!(decoded.name, "Projekt");
        assert_eq!(decoded.next_layer_id, snapshot.next_layer_id);
        assert_eq!(decoded.active_path, snapshot.active_path);
        assert_eq!(decoded.selection, snapshot.selection);
        // Re-encoding the decoded snapshot reproduces the same bytes.
        assert_eq!(encode_snapshot(&decoded), bytes);
    }

    #[test]
    fn snapshot_codec_handles_empty_surfaces_and_documents() {
        let empty = Document::from_surface(Surface::transparent(0, 0), "empty");
        let snapshot = empty.snapshot();
        let bytes = encode_snapshot(&snapshot);
        assert_eq!(decode_snapshot(&bytes), Some(snapshot.clone()));
        // No selection is encoded as a single zero byte.
        assert!(snapshot.selection.is_none());
    }

    #[test]
    fn snapshot_codec_rejects_malformed_data() {
        let doc = Document::new(4, 3);
        let bytes = encode_snapshot(&doc.snapshot());
        assert!(decode_snapshot(&bytes).is_some());
        // Empty and garbage input.
        assert_eq!(decode_snapshot(&[]), None);
        assert_eq!(decode_snapshot(&[0u8; 64]), None);
        // Truncation at every interesting point.
        for len in [1usize, 2, 3, 4, 5, 10, 20, bytes.len() / 2, bytes.len() - 1] {
            assert_eq!(
                decode_snapshot(&bytes[..len]),
                None,
                "truncated at {len} bytes"
            );
        }
        // Trailing bytes are rejected (strict framing).
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(decode_snapshot(&trailing), None);
        // Wrong magic / version.
        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert_eq!(decode_snapshot(&bad_magic), None);
        let mut bad_version = bytes.clone();
        bad_version[4] = 99;
        assert_eq!(decode_snapshot(&bad_version), None);
        // Absurd name length must not allocate: patch the name-length field
        // (magic 4 + version 1 + width 4 + height 4 + next_id 8 + dpi 8 = 29).
        let mut huge_name = bytes.clone();
        huge_name[29..33].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_snapshot(&huge_name), None);
        // Oversized dimensions are rejected before reading pixel data.
        let mut huge_dimensions = bytes.clone();
        huge_dimensions[5..9].copy_from_slice(&(MAX_IMAGE_DIMENSION + 1).to_le_bytes());
        assert_eq!(decode_snapshot(&huge_dimensions), None);
        // Corrupted deflate payload is not a codec concern (history handles it),
        // but random flips inside the pixel payload must not panic.
        let mut flipped = bytes.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 0xFF;
        let _ = decode_snapshot(&flipped);
    }
}

#[cfg(test)]
mod advanced_feature_tests {
    use super::*;

    fn newton_freeform_reference(
        source: &Surface,
        degrees: f32,
        scale: f32,
        shear_x: f32,
        shear_y: f32,
        perspective: f32,
        nearest: bool,
    ) -> Surface {
        let width = source.width() as f32;
        let height = source.height() as f32;
        let (sin, cos) = snapped_sin_cos(degrees);
        let forward = |u: f32, v: f32| {
            let w = (1.0 + perspective * u / (width / 2.0).max(1.0)).max(0.1);
            (
                (cos * u - sin * v + shear_x * v) * scale / w,
                (sin * u + cos * v + shear_y * u) * scale / w,
            )
        };
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (u, v) in [
            (-width / 2.0, -height / 2.0),
            (width / 2.0, -height / 2.0),
            (width / 2.0, height / 2.0),
            (-width / 2.0, height / 2.0),
        ] {
            let (x, y) = forward(u, v);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        let out_width = (max_x - min_x).ceil() as u32;
        let out_height = (max_y - min_y).ceil() as u32;
        let a = cos * scale;
        let b = (shear_x - sin) * scale;
        let c = (sin + shear_y * cos) * scale;
        let d = cos * scale;
        let det = a * d - b * c;
        let mut out = Surface::transparent(out_width, out_height);
        for y in 0..out_height {
            for x in 0..out_width {
                let tx = x as f32 + 0.5 - out_width as f32 / 2.0;
                let ty = y as f32 + 0.5 - out_height as f32 / 2.0;
                let mut u = (d * tx - b * ty) / det;
                let mut v = (-c * tx + a * ty) / det;
                // Converged legacy reference; three iterations were only an approximation.
                for _ in 0..12 {
                    let w = (1.0 + perspective * u / (width / 2.0).max(1.0)).max(0.1);
                    u = (d * tx * w - b * ty * w) / det;
                    v = (-c * tx * w + a * ty * w) / det;
                }
                let sx = u + width / 2.0 - 0.5;
                let sy = v + height / 2.0 - 0.5;
                let pixel = if nearest {
                    source
                        .get(Point::new(sx.round() as i32, sy.round() as i32))
                        .unwrap_or(Rgba8::TRANSPARENT)
                } else {
                    sample_bilinear_transparent(source, sx, sy)
                };
                out.pixels_mut()[y as usize * out_width as usize + x as usize] = pixel;
            }
        }
        out
    }

    #[test]
    fn closed_form_freeform_matches_newton_reference() {
        let mut source = Surface::transparent(7, 5);
        for (index, pixel) in source.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 31) as u8,
                (index * 47) as u8,
                (index * 13) as u8,
                (80 + index * 9) as u8,
            );
        }
        for nearest in [false, true] {
            for (angle, scale, shear_x, shear_y, perspective) in [
                (0.0, 1.0, 0.0, 0.0, 0.2),
                (17.0, 1.4, 0.3, -0.2, -0.4),
                (90.0, 0.7, -0.4, 0.2, 0.3),
                (243.0, 1.1, 0.2, 0.1, 0.0),
            ] {
                let expected = newton_freeform_reference(
                    &source,
                    angle,
                    scale,
                    shear_x,
                    shear_y,
                    perspective,
                    nearest,
                );
                let (actual, _, _) = transform_surface_freeform(
                    &source,
                    angle,
                    scale,
                    shear_x,
                    shear_y,
                    perspective,
                    nearest,
                )
                .expect("transform");
                assert_eq!(
                    (actual.width(), actual.height()),
                    (expected.width(), expected.height())
                );
                for (index, (actual, expected)) in
                    actual.pixels().iter().zip(expected.pixels()).enumerate()
                {
                    for (channel, (actual, expected)) in actual
                        .to_array()
                        .into_iter()
                        .zip(expected.to_array())
                        .enumerate()
                    {
                        assert!(
                            (i16::from(actual) - i16::from(expected)).abs() <= 1,
                            "pixel {index}, channel={channel}, nearest={nearest}, params=({angle},{scale},{shear_x},{shear_y},{perspective}): actual={actual} expected={expected}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn coarse_freeform_preserves_frame_and_is_exact_below_budget() {
        let small = Surface::new(7, 5, Rgba8::RED);
        let full = transform_surface_freeform(&small, 20.0, 1.2, 0.2, -0.1, 0.2, false).unwrap();
        let preview =
            transform_surface_freeform_preview(&small, 20.0, 1.2, 0.2, -0.1, 0.2, false, 1024)
                .unwrap();
        assert_eq!(preview.0, full.0);
        let large = Surface::new(128, 128, Rgba8::BLUE);
        let full = transform_surface_freeform(&large, 20.0, 1.2, 0.2, -0.1, 0.2, false).unwrap();
        let preview =
            transform_surface_freeform_preview(&large, 20.0, 1.2, 0.2, -0.1, 0.2, false, 256)
                .unwrap();
        assert_eq!(
            (preview.0.width(), preview.0.height()),
            (full.0.width(), full.0.height())
        );
    }

    #[test]
    fn freeform_shear_and_perspective_transform_real_pixels() {
        let mut source = Surface::transparent(5, 3);
        source.set(Point::new(1, 1), Rgba8::RED);
        let (sheared, _, _) =
            transform_surface_freeform(&source, 0.0, 1.0, 1.0, 0.0, 0.0, false).expect("shear");
        assert!(sheared.width() > source.width());
        assert!(sheared.pixels().iter().any(|pixel| pixel.a > 0));
        let (perspective, _, _) =
            transform_surface_freeform(&source, 0.0, 1.0, 0.0, 0.0, 0.4, true)
                .expect("perspective");
        assert!(perspective.pixels().iter().any(|pixel| pixel.a > 0));
    }

    #[test]
    fn snapshot_roundtrip_preserves_mask_and_adjustment() {
        let mut doc = Document::new(2, 1);
        let selection = Selection::full(2, 1);
        let mut mask = LayerMask::from_selection(&selection);
        mask.density = 0.4;
        mask.feather = 1.5;
        doc.active_layer_mut().mask = Some(mask);
        doc.active_layer_mut().adjustment = Some(crate::EffectSpec::Exposure { amount: 0.5 });
        let decoded = decode_snapshot(&encode_snapshot(&doc.snapshot())).expect("snapshot");
        let mask = decoded.layers[0].mask.as_ref().expect("mask");
        assert_eq!(mask.density, 0.4);
        assert_eq!(mask.feather, 1.5);
        assert_eq!(
            decoded.layers[0].adjustment,
            Some(crate::EffectSpec::Exposure { amount: 0.5 })
        );
    }

    fn masked_document() -> Document {
        let mut doc = Document::new(4, 4);
        let mut mask = LayerMask::from_selection(&Selection::full(4, 4));
        for (index, pixel) in mask.surface.pixels_mut().iter_mut().enumerate() {
            pixel.a = (index * 7 % 256) as u8;
        }
        doc.active_layer_mut().mask = Some(mask);
        doc
    }

    #[test]
    fn masks_follow_crop_canvas_and_active_layer_geometry() {
        let original = masked_document();
        let original_mask = original
            .active_layer()
            .mask
            .as_ref()
            .unwrap()
            .surface
            .clone();

        let mut doc = original.clone();
        assert!(doc.crop(Rect::new(1, 1, 2, 2)));
        assert_eq!(
            doc.active_layer().mask.as_ref().unwrap().surface,
            original_mask.cropped(Rect::new(1, 1, 2, 2)).unwrap()
        );

        let mut doc = original.clone();
        doc.rotate_90_cw();
        assert_eq!(
            doc.active_layer().mask.as_ref().unwrap().surface,
            original_mask.rotated_90_cw()
        );

        let mut doc = original.clone();
        doc.flip_horizontal();
        assert_eq!(
            doc.active_layer().mask.as_ref().unwrap().surface,
            original_mask.flipped_horizontal()
        );

        let mut doc = original.clone();
        doc.resize_image(2, 6, ResampleFilter::Nearest);
        assert_eq!(
            doc.active_layer().mask.as_ref().unwrap().surface,
            original_mask.resampled(2, 6, ResampleFilter::Nearest)
        );

        let mut doc = original.clone();
        doc.resize_canvas(6, 5, Point::new(1, 1));
        let mut expected = Surface::transparent(6, 5);
        expected.copy_from(&original_mask, Point::new(1, 1));
        assert_eq!(doc.active_layer().mask.as_ref().unwrap().surface, expected);

        let mut doc = original.clone();
        assert!(doc.rotate_active_layer(90.0));
        assert_eq!(
            doc.active_layer().mask.as_ref().unwrap().surface,
            center_into(original_mask.rotated_90_cw(), 4, 4)
        );

        let mut doc = original;
        assert!(doc.flip_active_layer_vertical());
        assert_eq!(
            doc.active_layer().mask.as_ref().unwrap().surface,
            original_mask.flipped_vertical()
        );
    }

    #[test]
    fn masks_recurse_into_groups_and_merge_bakes_them() {
        let mut doc = masked_document();
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Child").unwrap();
        doc.layers_mut()[group].children_mut()[child].mask =
            Some(LayerMask::from_selection(&Selection::full(4, 4)));
        assert!(doc.crop(Rect::new(0, 0, 2, 3)));
        assert_eq!(
            (
                doc.layers()[group].children()[child]
                    .mask
                    .as_ref()
                    .unwrap()
                    .surface
                    .width(),
                doc.layers()[group].children()[child]
                    .mask
                    .as_ref()
                    .unwrap()
                    .surface
                    .height()
            ),
            (2, 3)
        );

        let mut doc = Document::new(2, 1);
        doc.active_layer_mut().surface = Surface::new(2, 1, Rgba8::WHITE);
        let upper = doc.add_layer("Upper");
        doc.layers_mut()[upper].surface = Surface::new(2, 1, Rgba8::RED);
        let mut selection = Selection::empty(2, 1);
        selection.set_coverage(Point::ZERO, 255);
        doc.layers_mut()[upper].mask = Some(LayerMask::from_selection(&selection));
        assert!(doc.merge_down(1));
        assert!(doc.active_layer().mask.is_none());
        assert_eq!(
            doc.active_layer().surface.pixels(),
            &[Rgba8::RED, Rgba8::WHITE]
        );
    }

    #[test]
    fn snapshot_mask_validation_and_memory_accounting_are_safe() {
        let plain = Document::new(1, 1);
        let plain_bytes = snapshot_bytes(&plain.snapshot());
        let mut doc = plain.clone();
        doc.active_layer_mut().mask = Some(LayerMask::from_selection(&Selection::full(1, 1)));
        let masked_bytes = snapshot_bytes(&doc.snapshot());
        assert!(masked_bytes >= plain_bytes + 4);
        doc.active_layer_mut().adjustment = Some(crate::EffectSpec::Exposure { amount: 1.0 });
        assert!(snapshot_bytes(&doc.snapshot()) > masked_bytes);

        let mut encoded = encode_snapshot(&doc.snapshot());
        encoded[101..105].copy_from_slice(&u32::MAX.to_le_bytes());
        encoded[105..109].copy_from_slice(&u32::MAX.to_le_bytes());
        let decoded = std::panic::catch_unwind(|| decode_snapshot(&encoded));
        assert!(matches!(decoded, Ok(None)));
    }

    #[test]
    fn borrowed_render_list_borrows_plain_layers_and_allocates_only_composites() {
        let mut doc = Document::new(2, 2);
        let source = doc.active_layer().surface.as_bytes().as_ptr();
        let rendered = doc.render_layers_ref();
        assert!(matches!(rendered[0].surface, Cow::Borrowed(_)));
        assert_eq!(rendered[0].surface.as_bytes().as_ptr(), source);

        doc.active_layer_mut().mask = Some(LayerMask::from_selection(&Selection::full(2, 2)));
        let masked = doc.render_layers_ref();
        assert!(matches!(masked[0].surface, Cow::Owned(_)));

        let mut grouped = Document::new(2, 2);
        grouped.add_group("Group");
        let rendered = grouped.render_layers_ref();
        assert!(matches!(rendered[1].surface, Cow::Owned(_)));
        assert_eq!(rendered[1].name(), "Group");
    }

    #[test]
    fn composite_below_path_respects_order_groups_and_bottom_transparency() {
        let mut doc = Document::new(3, 3);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        doc.add_layer("Image");
        doc.layers_mut()[1].surface.fill(Rgba8::RED);
        assert_eq!(
            doc.composite_below_path(&[1]),
            Surface::new(3, 3, Rgba8::WHITE)
        );
        assert_eq!(doc.composite_below_path(&[0]), Surface::transparent(3, 3));

        let mut grouped = Document::new(3, 3);
        grouped.active_layer_mut().surface.fill(Rgba8::WHITE);
        let group = grouped.add_group("Group");
        let lower = grouped.add_layer_to_group(group, "lower").unwrap();
        let upper = grouped.add_layer_to_group(group, "upper").unwrap();
        grouped.layers_mut()[group].children_mut()[lower]
            .surface
            .fill(Rgba8::GREEN);
        grouped.layers_mut()[group].children_mut()[upper]
            .surface
            .fill(Rgba8::RED);
        grouped.layers_mut()[group].opacity = 0.4;
        grouped.layers_mut()[group].blend_mode = BlendMode::Overlay;
        assert_eq!(
            grouped.composite_below_path(&[group, upper]),
            Surface::new(3, 3, Rgba8::GREEN)
        );
    }

    #[test]
    fn nonuniform_xy_transform_changes_axes_independently_and_preserves_uniform_wrapper() {
        let source = Surface::new(7, 5, Rgba8::RED);
        let (wide, _, _) =
            transform_surface_freeform_xy(&source, 0.0, 2.0, 0.5, 0.0, 0.0, 0.0, true).expect("xy");
        assert_eq!((wide.width(), wide.height()), (14, 3));
        assert_eq!(wide.get(Point::new(7, 1)), Some(Rgba8::RED));
        let uniform =
            transform_surface_freeform(&source, 17.0, 1.2, 0.2, -0.1, 0.2, false).expect("uniform");
        let same = transform_surface_freeform_xy(&source, 17.0, 1.2, 1.2, 0.2, -0.1, 0.2, false)
            .expect("xy uniform");
        assert_eq!(uniform, same);
        let preview = transform_surface_freeform_preview_xy(
            &source, 17.0, 1.5, 0.75, 0.2, -0.1, 0.2, false, 1024,
        )
        .expect("xy preview");
        assert_eq!(
            (preview.0.width(), preview.0.height()),
            freeform_output_dimensions_xy(7, 5, 17.0, 1.5, 0.75, 0.2, -0.1, 0.2).unwrap()
        );
    }
}
use std::borrow::Cow;

//! Anime4K-style line-art upscale (Mode A, CNN-S) on RGBA8 surfaces.
//!
//! The convolution weights are the MIT-licensed Anime4K kernels from
//! `Anime4K_Restore_CNN_S.glsl` and `Anime4K_Upscale_CNN_x2_S.glsl`
//! (Copyright (c) 2019-2021 bloc97). They are compiled into the binary; nothing
//! is downloaded at runtime. See [`weights::ANIME4K_ATTRIBUTION`].
//!
//! Pipeline for 2×: Restore CNN-S, then Upscale CNN-S x2, then the v4.0
//! Clamp-Highlights pass (5×5 luma max computed on the source, applied once at
//! the end). 4× repeats the x2 upscale. This is Anime4K Mode A at the fast S
//! variant (`Restore → Upscale` and `Restore → Upscale → Upscale`).
//!
//! Two paint-app corrections sit on top of that faithful kernel, because the
//! S weights themselves draw a grid and color fringes:
//! * On a 3×3 neighborhood whose luma range is below [`FLAT_RESIDUAL_RANGE`],
//!   restore is identity and the depth-to-space residual is 0. Otherwise a
//!   flat white field becomes a 2 px / 4 px grid (measured 241–255 at 2× and
//!   227–255 at 4×).
//! * The restore conv's RGB residual is projected to luma, and the upscale
//!   residual is scaled so no channel clips on its own. A neutral edge
//!   otherwise grows a one-channel overshoot (measured B ≈ +0.32) that the
//!   upscale clips into cyan/magenta fringes.
//!
//! Alpha adaptation: the CNN sees real straight alpha, because the first
//! convolution's weights use it. The stored alpha is **not** residual-adjusted.
//! It is the bilinear resample of the source alpha (clamp-to-edge, pixel-center
//! mapping). Fully opaque and fully transparent planes therefore stay exact.
//! Intermediate feature maps still follow the GLSL residual, including alpha,
//! so a second x2 pass sees the same features the official shader would.

mod weights;

use thiserror::Error;

use crate::color::Rgba8;
use crate::document::MAX_IMAGE_DIMENSION;
use crate::geom::{Point, Rect};
use crate::selection::Selection;
use crate::surface::{ResampleFilter, Surface};

pub use weights::ANIME4K_ATTRIBUTION;

/// Highlight-clamp kernel, matching `Anime4K_Clamp_Highlights.glsl`.
pub const CLAMP_HIGHLIGHTS_KERNEL: i32 = 5;
/// If the pre-upscale 3×3 luma range is below this, the depth-to-space residual
/// is dropped. Anime4K CNN-S writes unequal subpixel residuals on flat fields
/// (about 14/255 at 2× and 28/255 at 4× on white). That is a real kernel
/// output, not a stride bug, and it shows up as a fine grid. Edges above this
/// range still get the residual. Must match `FLAT_RESIDUAL_RANGE` in
/// `anime4k_dts.wgsl`.
pub const FLAT_RESIDUAL_RANGE: f32 = 12.0 / 255.0;
/// Source pixels of context each tile keeps outside the region it writes.
///
/// Restore is four 3×3 convs (radius 4). Each x2 stage is four 3×3 convs plus
/// a depth-to-space sample of radius 1 (radius 4). 2× therefore needs 8 source
/// pixels; 4× needs about 10 because the second stage's halo is measured on the
/// 2× image. 20 px covers that plus the 5×5 highlight-stat neighborhood. 2×
/// seams match a full-frame run; 4× stays within 1 LSB.
pub const TILE_HALO: u32 = 20;
/// Largest core tile side. The actual side is also capped by the binding budget.
pub const TILE_SIDE_CAP: u32 = 1024;
/// Fraction of the binding limit a single tile map may use.
const TILE_BUDGET_NUM: u64 = 7;
const TILE_BUDGET_DEN: u64 = 8;
const CLAMP_HALF: i32 = 2;
const LUMA_R: f32 = 0.299;
const LUMA_G: f32 = 0.587;
const LUMA_B: f32 = 0.114;

/// One 3×3 tap of an Anime4K convolution. `mat` is the GLSL `mat4(...)`
/// argument list (column-major). `group` 0 is the raw sample, or `max(sample, 0)`
/// when the pass is ReLU-split; group 1 is `max(-sample, 0)`.
#[derive(Clone, Copy, Debug)]
pub struct ConvTap {
    pub dx: i8,
    pub dy: i8,
    pub group: u8,
    pub mat: [f32; 16],
}

/// One Anime4K convolution pass. Depth-to-space is not a conv pass; the x2
/// upscale always runs [`depth_to_space`] after [`weights::UPSCALE_PASSES`].
#[derive(Clone, Copy, Debug)]
pub struct ConvPass {
    pub name: &'static str,
    pub relu_split: bool,
    pub add_source: bool,
    pub bias: [f32; 4],
    pub taps: &'static [ConvTap],
}

pub use weights::{RESTORE_PASSES, UPSCALE_PASSES};

/// Who receives the CNN. Masks are always bilinear, in both scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiUpscaleScope {
    /// Every bitmap layer, including group children.
    Document,
    /// Only the active bitmap layer. Other layers are bilinear so the canvas
    /// stays aligned.
    ActiveLayer,
}

impl AiUpscaleScope {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Document => "Document",
            Self::ActiveLayer => "Active layer",
        }
    }
}

/// User-facing AI upscale parameters. `factor` is 2 or 4 after
/// [`AiUpscaleSpec::sanitized`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiUpscaleSpec {
    pub factor: u32,
    pub scope: AiUpscaleScope,
}

impl Default for AiUpscaleSpec {
    fn default() -> Self {
        Self {
            factor: 2,
            scope: AiUpscaleScope::Document,
        }
    }
}

impl AiUpscaleSpec {
    pub fn sanitized(self) -> Self {
        Self {
            factor: if self.factor == 4 { 4 } else { 2 },
            scope: self.scope,
        }
    }

    pub const fn label(self) -> &'static str {
        if self.factor == 4 {
            "AI Upscale 4×"
        } else {
            "AI Upscale 2×"
        }
    }
}

/// What one successful apply did. Used by the status bar and tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AiUpscaleReport {
    pub input_width: u32,
    pub input_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub factor: u32,
    pub scope: AiUpscaleScope,
    /// Tight selection bounds that were CNN-upscaled, if any.
    pub selection_bounds: Option<Rect>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AiUpscaleError {
    #[error("AI Upscale factor must be 2 or 4 (got {0})")]
    InvalidFactor(u32),
    #[error("AI Upscale needs a non-empty image")]
    Empty,
    #[error(
        "AI Upscale {factor}× of {width}×{height} would be {out_width}×{out_height}, above the {limit} px limit"
    )]
    ExceedsLimit {
        factor: u32,
        width: u32,
        height: u32,
        out_width: u32,
        out_height: u32,
        limit: u32,
    },
    #[error("AI Upscale only works on a bitmap layer, not a group")]
    ActiveIsGroup,
    #[error("AI Upscale: the selection is empty")]
    EmptySelection,
    #[error(
        "AI Upscale: selection size {sel_width}×{sel_height} does not match the document {width}×{height}"
    )]
    SelectionMismatch {
        sel_width: u32,
        sel_height: u32,
        width: u32,
        height: u32,
    },
    #[error(
        "AI Upscale backend returned {got_width}×{got_height}, expected {expected_width}×{expected_height}"
    )]
    SizeMismatch {
        got_width: u32,
        got_height: u32,
        expected_width: u32,
        expected_height: u32,
    },
    #[error("{0}")]
    Backend(String),
}

/// Output size of an integer 2×/4× upscale, or a clear limit/factor error.
/// Does not clamp: a result above [`MAX_IMAGE_DIMENSION`] is refused.
pub fn output_size(width: u32, height: u32, factor: u32) -> Result<(u32, u32), AiUpscaleError> {
    if factor != 2 && factor != 4 {
        return Err(AiUpscaleError::InvalidFactor(factor));
    }
    if width == 0 || height == 0 {
        return Err(AiUpscaleError::Empty);
    }
    let (out_width, out_height) = match (width.checked_mul(factor), height.checked_mul(factor)) {
        (Some(w), Some(h)) => (w, h),
        _ => {
            return Err(AiUpscaleError::ExceedsLimit {
                factor,
                width,
                height,
                out_width: u32::MAX,
                out_height: u32::MAX,
                limit: MAX_IMAGE_DIMENSION,
            });
        }
    };
    if out_width > MAX_IMAGE_DIMENSION || out_height > MAX_IMAGE_DIMENSION {
        return Err(AiUpscaleError::ExceedsLimit {
            factor,
            width,
            height,
            out_width,
            out_height,
            limit: MAX_IMAGE_DIMENSION,
        });
    }
    Ok((out_width, out_height))
}

/// Anime4K Mode A (CNN-S) upscale of one surface. Alpha is the bilinear
/// resample of the source alpha; RGB is the restored/upscaled color after
/// Clamp-Highlights.
pub fn upscale_surface(input: &Surface, factor: u32) -> Result<Surface, AiUpscaleError> {
    let features = cnn_rgba(input, factor)?;
    finish_cnn(&features, input, factor)
}

/// CNN feature image (straight RGBA, residual alpha still included) before
/// Clamp-Highlights and before the stored alpha is replaced. The GPU path
/// produces this buffer and then calls [`finish_cnn`].
pub fn cnn_rgba(input: &Surface, factor: u32) -> Result<Vec<[f32; 4]>, AiUpscaleError> {
    let (_out_w, _out_h) = output_size(input.width(), input.height(), factor)?;
    let image = image_from_surface(input);
    Ok(run_cnn(&image, input.width(), input.height(), factor))
}

/// Clamp-Highlights, geometric alpha, and 8-bit quantization. `features` must
/// already be `factor` times `source` in each dimension.
pub fn finish_cnn(
    features: &[[f32; 4]],
    source: &Surface,
    factor: u32,
) -> Result<Surface, AiUpscaleError> {
    let (out_w, out_h) = output_size(source.width(), source.height(), factor)?;
    if features.len() != (out_w as usize) * (out_h as usize) {
        return Err(AiUpscaleError::SizeMismatch {
            got_width: features.len() as u32,
            got_height: 1,
            expected_width: out_w,
            expected_height: out_h,
        });
    }
    let original = image_from_surface(source);
    let mut image = features.to_vec();
    let stats = highlight_stats(&original, source.width(), source.height());
    clamp_highlights(
        &mut image,
        out_w,
        out_h,
        &stats,
        source.width(),
        source.height(),
    );
    let alpha = geometric_alpha(&original, source.width(), source.height(), out_w, out_h);
    for (px, a) in image.iter_mut().zip(alpha) {
        px[3] = a;
    }
    Ok(quantize(&image, out_w, out_h))
}

/// One GPU/CPU tile. `core` is the source rectangle whose upscaled pixels are
/// kept. `crop` is `core` expanded by [`TILE_HALO`] and clipped to the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpscaleTile {
    pub core_x: u32,
    pub core_y: u32,
    pub core_w: u32,
    pub core_h: u32,
    pub crop_x: u32,
    pub crop_y: u32,
    pub crop_w: u32,
    pub crop_h: u32,
}

/// How a frame is split so every `vec4<f32>` map stays under the binding budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TilePlan {
    pub tiles: Vec<UpscaleTile>,
    pub tile_side: u32,
    pub halo: u32,
    /// Largest single storage buffer the plan will allocate (tile output map).
    pub max_binding_bytes: u64,
}

/// Split `width`×`height` so a tile's final CNN map (`(side + 2·halo) · factor`)
/// stays under `binding_limit` bytes, with a 7/8 margin. One tile when the
/// full output already fits.
pub fn plan_tiles(
    width: u32,
    height: u32,
    factor: u32,
    binding_limit: u64,
) -> Result<TilePlan, AiUpscaleError> {
    let (out_w, out_h) = output_size(width, height, factor)?;
    if binding_limit < 16 {
        return Err(AiUpscaleError::Backend(format!(
            "AI Upscale storage binding limit {binding_limit} bytes is too small for one pixel"
        )));
    }
    let budget = binding_limit / TILE_BUDGET_DEN * TILE_BUDGET_NUM;
    let budget = budget.max(16).min(binding_limit.saturating_sub(16).max(16));
    let full_bytes = u64::from(out_w) * u64::from(out_h) * 16;
    let input_bytes = u64::from(width) * u64::from(height) * 16;
    if full_bytes <= budget && input_bytes <= budget {
        return Ok(TilePlan {
            tiles: vec![UpscaleTile {
                core_x: 0,
                core_y: 0,
                core_w: width,
                core_h: height,
                crop_x: 0,
                crop_y: 0,
                crop_w: width,
                crop_h: height,
            }],
            tile_side: width.max(height),
            halo: 0,
            max_binding_bytes: full_bytes.max(input_bytes),
        });
    }
    let side = max_tile_side(factor, budget)?;
    let mut tiles = Vec::new();
    let mut y = 0u32;
    while y < height {
        let core_h = side.min(height - y);
        let mut x = 0u32;
        while x < width {
            let core_w = side.min(width - x);
            tiles.push(tile_rect(x, y, core_w, core_h, width, height));
            x += core_w;
        }
        y += core_h;
    }
    let max_binding_bytes = tiles
        .iter()
        .map(|tile| {
            u64::from(tile.crop_w)
                * u64::from(tile.crop_h)
                * u64::from(factor)
                * u64::from(factor)
                * 16
        })
        .max()
        .unwrap_or(16);
    if max_binding_bytes > binding_limit {
        return Err(AiUpscaleError::Backend(format!(
            "AI Upscale tile of {max_binding_bytes} bytes still exceeds the {binding_limit} byte binding limit"
        )));
    }
    Ok(TilePlan {
        tiles,
        tile_side: side,
        halo: TILE_HALO,
        max_binding_bytes,
    })
}

fn max_tile_side(factor: u32, budget: u64) -> Result<u32, AiUpscaleError> {
    // (side + 2*halo) * factor is the output side of the worst tile map.
    let max_pixels = budget / 16;
    let max_out_side = (max_pixels as f64).sqrt().floor() as u32;
    let span = max_out_side / factor.max(1);
    let side = span
        .saturating_sub(TILE_HALO.saturating_mul(2))
        .min(TILE_SIDE_CAP);
    if side == 0 {
        return Err(AiUpscaleError::Backend(format!(
            "AI Upscale binding budget {budget} bytes cannot hold a {factor}× tile with a {TILE_HALO} px halo"
        )));
    }
    Ok(side)
}

fn tile_rect(x: u32, y: u32, core_w: u32, core_h: u32, width: u32, height: u32) -> UpscaleTile {
    let crop_x = x.saturating_sub(TILE_HALO);
    let crop_y = y.saturating_sub(TILE_HALO);
    let crop_r = (x + core_w + TILE_HALO).min(width);
    let crop_b = (y + core_h + TILE_HALO).min(height);
    UpscaleTile {
        core_x: x,
        core_y: y,
        core_w,
        core_h,
        crop_x,
        crop_y,
        crop_w: crop_r - crop_x,
        crop_h: crop_b - crop_y,
    }
}

/// Run the CPU upscaler per tile and stitch the kept interiors. Used to prove
/// the halo, and as the reference the GPU tile path must match.
pub fn upscale_surface_tiled(
    input: &Surface,
    factor: u32,
    binding_limit: u64,
) -> Result<Surface, AiUpscaleError> {
    let plan = plan_tiles(input.width(), input.height(), factor, binding_limit)?;
    if plan.tiles.len() == 1 && plan.halo == 0 {
        return upscale_surface(input, factor);
    }
    let (out_w, out_h) = output_size(input.width(), input.height(), factor)?;
    let mut out = Surface::transparent(out_w, out_h);
    for tile in &plan.tiles {
        let crop = input
            .cropped(Rect::new(
                tile.crop_x as i32,
                tile.crop_y as i32,
                tile.crop_w,
                tile.crop_h,
            ))
            .ok_or_else(|| {
                AiUpscaleError::Backend("AI Upscale tile crop missed the image".into())
            })?;
        let up = upscale_surface(&crop, factor)?;
        let local_x = (tile.core_x - tile.crop_x) * factor;
        let local_y = (tile.core_y - tile.crop_y) * factor;
        let keep_w = tile.core_w * factor;
        let keep_h = tile.core_h * factor;
        let piece = up
            .cropped(Rect::new(local_x as i32, local_y as i32, keep_w, keep_h))
            .ok_or_else(|| AiUpscaleError::Backend("AI Upscale tile interior was empty".into()))?;
        out.copy_from(
            &piece,
            Point::new((tile.core_x * factor) as i32, (tile.core_y * factor) as i32),
        );
    }
    Ok(out)
}

/// Centered (or focus-centered) crop of at most `max_edge` pixels, for the
/// dialog preview. The crop is then upscaled by the caller.
pub fn preview_source(input: &Surface, focus: Option<Rect>, max_edge: u32) -> Surface {
    let max_edge = max_edge.clamp(1, 256);
    if input.width() == 0 || input.height() == 0 {
        return Surface::transparent(0, 0);
    }
    if input.width() <= max_edge && input.height() <= max_edge && focus.is_none() {
        return input.clone();
    }
    let (cx, cy) = if let Some(rect) = focus {
        (
            rect.x.saturating_add(rect.width as i32 / 2),
            rect.y.saturating_add(rect.height as i32 / 2),
        )
    } else {
        (input.width() as i32 / 2, input.height() as i32 / 2)
    };
    let crop_w = input.width().min(max_edge);
    let crop_h = input.height().min(max_edge);
    let x = (cx - crop_w as i32 / 2).clamp(0, input.width().saturating_sub(crop_w) as i32);
    let y = (cy - crop_h as i32 / 2).clamp(0, input.height().saturating_sub(crop_h) as i32);
    input
        .cropped(Rect::new(x, y, crop_w, crop_h))
        .unwrap_or_else(|| input.clone())
}

/// Bilinear alpha plane of `input` at `factor` times the size. Public so tests
/// can lock the alpha contract without reimplementing the sampler.
pub fn resampled_alpha(input: &Surface, factor: u32) -> Result<Vec<u8>, AiUpscaleError> {
    let (out_w, out_h) = output_size(input.width(), input.height(), factor)?;
    let image = image_from_surface(input);
    let plane = geometric_alpha(&image, input.width(), input.height(), out_w, out_h);
    Ok(plane
        .into_iter()
        .map(|a| Rgba8::from_f32([0.0, 0.0, 0.0, a]).a)
        .collect())
}

fn image_from_surface(input: &Surface) -> Vec<[f32; 4]> {
    input.pixels().iter().copied().map(Rgba8::to_f32).collect()
}

fn quantize(image: &[[f32; 4]], width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    let pixels = out.pixels_mut();
    for (slot, px) in pixels.iter_mut().zip(image.iter()) {
        *slot = Rgba8::from_f32(*px);
    }
    out
}

fn run_cnn(source: &[[f32; 4]], width: u32, height: u32, factor: u32) -> Vec<[f32; 4]> {
    let mut image = restore(source, width, height);
    let mut w = width;
    let mut h = height;
    let steps = if factor == 4 { 2 } else { 1 };
    for _ in 0..steps {
        image = upscale_x2(&image, w, h);
        w *= 2;
        h *= 2;
    }
    image
}

fn restore(source: &[[f32; 4]], width: u32, height: u32) -> Vec<[f32; 4]> {
    let mut current = source.to_vec();
    for pass in RESTORE_PASSES {
        let add = if pass.add_source { Some(source) } else { None };
        current = conv(&current, width, height, pass, add);
    }
    // The official last restore conv adds an independent RGB residual. On a
    // neutral edge that residual overshoots one channel (measured B ≈ +0.32
    // on gray next to black). The following luma upscale then clips the
    // channels apart, which reads as cyan/magenta fringes. Keep only the luma
    // part of that residual so lines still darken, without a hue shift.
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            let src = source[index];
            if local_luma_range(source, x, y, width, height) < FLAT_RESIDUAL_RANGE {
                current[index] = src;
                continue;
            }
            let px = current[index];
            let luma_delta =
                LUMA_R * (px[0] - src[0]) + LUMA_G * (px[1] - src[1]) + LUMA_B * (px[2] - src[2]);
            current[index] = [
                src[0] + luma_delta,
                src[1] + luma_delta,
                src[2] + luma_delta,
                src[3],
            ];
        }
    }
    current
}

fn upscale_x2(source: &[[f32; 4]], width: u32, height: u32) -> Vec<[f32; 4]> {
    let mut current = source.to_vec();
    for pass in UPSCALE_PASSES {
        current = conv(&current, width, height, pass, None);
    }
    depth_to_space(&current, source, width, height)
}

fn conv(
    src: &[[f32; 4]],
    width: u32,
    height: u32,
    pass: &ConvPass,
    add: Option<&[[f32; 4]]>,
) -> Vec<[f32; 4]> {
    let mut dst = vec![[0.0; 4]; src.len()];
    let threads = conv_threads(height, src.len());
    if threads == 1 {
        conv_rows(src, &mut dst, width, height, 0, height, pass, add);
        return dst;
    }
    let chunk = height.div_ceil(threads);
    std::thread::scope(|scope| {
        let mut rest = dst.as_mut_slice();
        let mut y = 0u32;
        let mut joins = Vec::new();
        while y < height {
            let rows = (height - y).min(chunk);
            let (head, tail) = rest.split_at_mut((rows * width) as usize);
            rest = tail;
            let y0 = y;
            joins.push(scope.spawn(move || {
                conv_rows(src, head, width, height, y0, y0 + rows, pass, add);
            }));
            y += rows;
        }
        for join in joins {
            join.join().expect("AI upscale conv thread");
        }
    });
    dst
}

fn conv_threads(height: u32, pixels: usize) -> u32 {
    if pixels < 8_192 || height < 2 {
        return 1;
    }
    let available = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .clamp(1, 4) as u32;
    available.min(height)
}

fn conv_rows(
    src: &[[f32; 4]],
    dst: &mut [[f32; 4]],
    width: u32,
    height: u32,
    y0: u32,
    y1: u32,
    pass: &ConvPass,
    add: Option<&[[f32; 4]]>,
) {
    let width_i = width as i32;
    let height_i = height as i32;
    for y in y0..y1 {
        for x in 0..width {
            let mut acc = pass.bias;
            for tap in pass.taps {
                let sx = (x as i32 + i32::from(tap.dx)).clamp(0, width_i - 1) as u32;
                let sy = (y as i32 + i32::from(tap.dy)).clamp(0, height_i - 1) as u32;
                let sample = src[(sy * width + sx) as usize];
                let sample = if pass.relu_split {
                    if tap.group == 0 {
                        relu(sample)
                    } else {
                        relu_neg(sample)
                    }
                } else {
                    sample
                };
                acc = madd(acc, tap.mat, sample);
            }
            if let Some(base) = add {
                let px = base[(y * width + x) as usize];
                acc[0] += px[0];
                acc[1] += px[1];
                acc[2] += px[2];
                acc[3] += px[3];
            }
            dst[((y - y0) * width + x) as usize] = acc;
        }
    }
}

fn madd(mut acc: [f32; 4], mat: [f32; 16], sample: [f32; 4]) -> [f32; 4] {
    // GLSL `mat4 * vec4`: result[i] = dot(column i, sample).
    for col in 0..4 {
        let base = col * 4;
        acc[col] += mat[base] * sample[0]
            + mat[base + 1] * sample[1]
            + mat[base + 2] * sample[2]
            + mat[base + 3] * sample[3];
    }
    acc
}

fn relu(v: [f32; 4]) -> [f32; 4] {
    [v[0].max(0.0), v[1].max(0.0), v[2].max(0.0), v[3].max(0.0)]
}

fn relu_neg(v: [f32; 4]) -> [f32; 4] {
    [
        (-v[0]).max(0.0),
        (-v[1]).max(0.0),
        (-v[2]).max(0.0),
        (-v[3]).max(0.0),
    ]
}

/// Depth-to-space of the last upscale conv, plus bilinear of `image`.
///
/// Output pixel `(x, y)` reads feature `(x/2, y/2)` channel `(y%2)*2 + (x%2)`.
/// That matches the GLSL `fract(pos * size) * 2` mapping when `pos` is the
/// output pixel center, which lands on a feature-texel center.
pub fn depth_to_space(
    features: &[[f32; 4]],
    image: &[[f32; 4]],
    width: u32,
    height: u32,
) -> Vec<[f32; 4]> {
    let out_w = width * 2;
    let out_h = height * 2;
    let mut out = vec![[0.0; 4]; (out_w * out_h) as usize];
    for y in 0..out_h {
        for x in 0..out_w {
            let sx = x / 2;
            let sy = y / 2;
            let channel = ((y % 2) * 2 + (x % 2)) as usize;
            let mut residual =
                if local_luma_range(image, sx, sy, width, height) < FLAT_RESIDUAL_RANGE {
                    0.0
                } else {
                    features[(sy * width + sx) as usize][channel]
                };
            let base = bilinear(image, width, height, x, y, out_w, out_h);
            residual = fit_residual(base, residual);
            out[(y * out_w + x) as usize] = [
                base[0] + residual,
                base[1] + residual,
                base[2] + residual,
                base[3] + residual,
            ];
        }
    }
    out
}

fn bilinear(
    src: &[[f32; 4]],
    src_w: u32,
    src_h: u32,
    out_x: u32,
    out_y: u32,
    out_w: u32,
    out_h: u32,
) -> [f32; 4] {
    let tx = texel_coord(out_x, out_w, src_w);
    let ty = texel_coord(out_y, out_h, src_h);
    let (x0, x1, fx) = bilinear_axis(tx, src_w);
    let (y0, y1, fy) = bilinear_axis(ty, src_h);
    let p00 = src[(y0 * src_w + x0) as usize];
    let p10 = src[(y0 * src_w + x1) as usize];
    let p01 = src[(y1 * src_w + x0) as usize];
    let p11 = src[(y1 * src_w + x1) as usize];
    let mut out = [0.0; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * fx;
        let bottom = p01[c] + (p11[c] - p01[c]) * fx;
        out[c] = top + (bottom - top) * fy;
    }
    out
}

fn texel_coord(out: u32, out_size: u32, src_size: u32) -> f32 {
    (out as f32 + 0.5) / out_size as f32 * src_size as f32 - 0.5
}

fn bilinear_axis(coord: f32, size: u32) -> (u32, u32, f32) {
    let x0 = coord.floor() as i32;
    let frac = coord - x0 as f32;
    let x1 = x0 + 1;
    let max = size as i32 - 1;
    (x0.clamp(0, max) as u32, x1.clamp(0, max) as u32, frac)
}

fn luma(px: [f32; 4]) -> f32 {
    LUMA_R * px[0] + LUMA_G * px[1] + LUMA_B * px[2]
}

/// 3×3 luma max−min. A constant field is 0 even when R, G and B differ.
/// Scale a luma residual so `base + residual` stays inside 0..=1 on RGB.
/// Unequal clipping (B hits 255 while R stays at 180) is the cyan/magenta
/// fringe on dark edges.
fn fit_residual(base: [f32; 4], residual: f32) -> f32 {
    if residual == 0.0 {
        return 0.0;
    }
    let mut scale = 1.0f32;
    for channel in 0..3 {
        let next = base[channel] + residual;
        if next > 1.0 && residual > 0.0 {
            scale = scale.min((1.0 - base[channel]) / residual);
        } else if next < 0.0 && residual < 0.0 {
            scale = scale.min((0.0 - base[channel]) / residual);
        }
    }
    residual * scale.max(0.0)
}

fn local_luma_range(image: &[[f32; 4]], x: u32, y: u32, width: u32, height: u32) -> f32 {
    let mut min_l = f32::MAX;
    let mut max_l = f32::MIN;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let sx = (x as i32 + dx).clamp(0, width as i32 - 1) as u32;
            let sy = (y as i32 + dy).clamp(0, height as i32 - 1) as u32;
            let value = luma(image[(sy * width + sx) as usize]);
            min_l = min_l.min(value);
            max_l = max_l.max(value);
        }
    }
    max_l - min_l
}

fn highlight_stats(src: &[[f32; 4]], width: u32, height: u32) -> Vec<f32> {
    let mut horizontal = vec![0.0; src.len()];
    for y in 0..height {
        for x in 0..width {
            let mut max_l = 0.0f32;
            for dx in -CLAMP_HALF..=CLAMP_HALF {
                let sx = (x as i32 + dx).clamp(0, width as i32 - 1) as u32;
                max_l = max_l.max(luma(src[(y * width + sx) as usize]));
            }
            horizontal[(y * width + x) as usize] = max_l;
        }
    }
    let mut vertical = vec![0.0; src.len()];
    for y in 0..height {
        for x in 0..width {
            let mut max_l = 0.0f32;
            for dy in -CLAMP_HALF..=CLAMP_HALF {
                let sy = (y as i32 + dy).clamp(0, height as i32 - 1) as u32;
                max_l = max_l.max(horizontal[(sy * width + x) as usize]);
            }
            vertical[(y * width + x) as usize] = max_l;
        }
    }
    vertical
}

fn clamp_highlights(
    image: &mut [[f32; 4]],
    out_w: u32,
    out_h: u32,
    stats: &[f32],
    src_w: u32,
    src_h: u32,
) {
    for y in 0..out_h {
        for x in 0..out_w {
            let limit = bilinear_scalar(stats, src_w, src_h, x, y, out_w, out_h);
            let i = (y * out_w + x) as usize;
            let current = luma(image[i]);
            let excess = (current - limit).max(0.0);
            image[i][0] -= excess;
            image[i][1] -= excess;
            image[i][2] -= excess;
        }
    }
}

fn bilinear_scalar(
    src: &[f32],
    src_w: u32,
    src_h: u32,
    out_x: u32,
    out_y: u32,
    out_w: u32,
    out_h: u32,
) -> f32 {
    let tx = texel_coord(out_x, out_w, src_w);
    let ty = texel_coord(out_y, out_h, src_h);
    let (x0, x1, fx) = bilinear_axis(tx, src_w);
    let (y0, y1, fy) = bilinear_axis(ty, src_h);
    let p00 = src[(y0 * src_w + x0) as usize];
    let p10 = src[(y0 * src_w + x1) as usize];
    let p01 = src[(y1 * src_w + x0) as usize];
    let p11 = src[(y1 * src_w + x1) as usize];
    let top = p00 + (p10 - p00) * fx;
    let bottom = p01 + (p11 - p01) * fx;
    top + (bottom - top) * fy
}

fn geometric_alpha(
    source: &[[f32; 4]],
    src_w: u32,
    src_h: u32,
    out_w: u32,
    out_h: u32,
) -> Vec<f32> {
    let mut alpha = Vec::with_capacity((out_w * out_h) as usize);
    for y in 0..out_h {
        for x in 0..out_w {
            alpha.push(bilinear(source, src_w, src_h, x, y, out_w, out_h)[3]);
        }
    }
    alpha
}

/// Scale a coverage mask by an integer factor (each source pixel becomes a
/// `factor`×`factor` block of the same coverage).
pub fn scale_selection(selection: &Selection, factor: u32) -> Selection {
    let factor = factor.max(1);
    let width = selection.width().saturating_mul(factor);
    let height = selection.height().saturating_mul(factor);
    let mut mask = vec![0u8; (width as usize).saturating_mul(height as usize)];
    if selection.width() == 0 || selection.height() == 0 || factor == 0 {
        return Selection::from_mask(width, height, mask).expect("scaled mask length");
    }
    for y in 0..height {
        for x in 0..width {
            let coverage = selection.coverage(Point::new((x / factor) as i32, (y / factor) as i32));
            mask[(y * width + x) as usize] = coverage;
        }
    }
    Selection::from_mask(width, height, mask).expect("scaled mask length")
}

/// Blend an upscaled crop into a bilinear full-frame base, weighted by the
/// source selection coverage. `crop_origin` is in source pixels.
pub fn composite_selection(
    base: &Surface,
    anime: &Surface,
    selection: &Selection,
    crop: Rect,
    factor: u32,
) -> Surface {
    let mut out = base.clone();
    let origin_x = crop.x.saturating_mul(factor as i32);
    let origin_y = crop.y.saturating_mul(factor as i32);
    let width = out.width();
    let height = out.height();
    let pixels = out.pixels_mut();
    for y in 0..anime.height() {
        for x in 0..anime.width() {
            let dx = origin_x.saturating_add(x as i32);
            let dy = origin_y.saturating_add(y as i32);
            if dx < 0 || dy < 0 || dx as u32 >= width || dy as u32 >= height {
                continue;
            }
            let src_x = crop.x.saturating_add((x / factor) as i32);
            let src_y = crop.y.saturating_add((y / factor) as i32);
            let coverage = selection.coverage(Point::new(src_x, src_y));
            if coverage == 0 {
                continue;
            }
            let di = dy as usize * width as usize + dx as usize;
            let anime_px = anime.pixels()[(y * anime.width() + x) as usize];
            if coverage == 255 {
                pixels[di] = anime_px;
                continue;
            }
            let t = f32::from(coverage) / 255.0;
            let base_px = pixels[di].to_f32();
            let over = anime_px.to_f32();
            let mixed = [
                base_px[0] + (over[0] - base_px[0]) * t,
                base_px[1] + (over[1] - base_px[1]) * t,
                base_px[2] + (over[2] - base_px[2]) * t,
                base_px[3] + (over[3] - base_px[3]) * t,
            ];
            pixels[di] = Rgba8::from_f32(mixed);
        }
    }
    out
}

/// Upscale one layer surface. A selection restricts the CNN to its bounds;
/// pixels outside those bounds stay on the bilinear resample. A full selection
/// is the same as no selection.
pub fn upscale_layer_surface<F>(
    input: &Surface,
    factor: u32,
    selection: Option<&Selection>,
    mut upscale: F,
) -> Result<Surface, AiUpscaleError>
where
    F: FnMut(&Surface, u32) -> Result<Surface, AiUpscaleError>,
{
    let (out_w, out_h) = output_size(input.width(), input.height(), factor)?;
    let Some(selection) = selection else {
        return expect_size(upscale(input, factor)?, out_w, out_h);
    };
    if selection.width() != input.width() || selection.height() != input.height() {
        return Err(AiUpscaleError::SelectionMismatch {
            sel_width: selection.width(),
            sel_height: selection.height(),
            width: input.width(),
            height: input.height(),
        });
    }
    if selection.mask().iter().all(|&v| v == 255) {
        return expect_size(upscale(input, factor)?, out_w, out_h);
    }
    let Some(bounds) = selection.bounds() else {
        return Err(AiUpscaleError::EmptySelection);
    };
    let Some(crop) = input.cropped(bounds) else {
        return Err(AiUpscaleError::EmptySelection);
    };
    let (crop_w, crop_h) = output_size(crop.width(), crop.height(), factor)?;
    let anime = expect_size(upscale(&crop, factor)?, crop_w, crop_h)?;
    let base = input.resampled(out_w, out_h, ResampleFilter::Bilinear);
    Ok(composite_selection(
        &base, &anime, selection, bounds, factor,
    ))
}

fn expect_size(surface: Surface, width: u32, height: u32) -> Result<Surface, AiUpscaleError> {
    if surface.width() != width || surface.height() != height {
        return Err(AiUpscaleError::SizeMismatch {
            got_width: surface.width(),
            got_height: surface.height(),
            expected_width: width,
            expected_height: height,
        });
    }
    Ok(surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::history::History;
    use crate::surface::ResampleFilter;

    fn solid(w: u32, h: u32, color: Rgba8) -> Surface {
        let mut surface = Surface::transparent(w, h);
        for px in surface.pixels_mut() {
            *px = color;
        }
        surface
    }

    #[test]
    fn attribution_names_anime4k_mit_and_bloc97() {
        assert!(ANIME4K_ATTRIBUTION.contains("Anime4K"));
        assert!(ANIME4K_ATTRIBUTION.contains("MIT"));
        assert!(ANIME4K_ATTRIBUTION.contains("bloc97"));
        assert!(ANIME4K_ATTRIBUTION.contains("https://github.com/bloc97/Anime4K"));
    }

    #[test]
    fn shader_spec_matches_the_official_s_variant() {
        assert_eq!(RESTORE_PASSES.len(), 4);
        assert_eq!(UPSCALE_PASSES.len(), 4);
        assert_eq!(RESTORE_PASSES[0].taps.len(), 9);
        assert!(!RESTORE_PASSES[0].relu_split);
        assert!(!RESTORE_PASSES[0].add_source);
        assert!(RESTORE_PASSES[1].relu_split);
        assert_eq!(RESTORE_PASSES[1].taps.len(), 18);
        assert!(RESTORE_PASSES[3].add_source);
        assert_eq!(RESTORE_PASSES[3].bias[3], 0.0);
        assert!(RESTORE_PASSES[3].name.contains("Restore"));
        assert!(!UPSCALE_PASSES[3].add_source);
        assert!(UPSCALE_PASSES[0].name.contains("Upscale"));
        assert_eq!(CLAMP_HIGHLIGHTS_KERNEL, 5);
        // Final restore conv must not write alpha (official GLSL col-w weights).
        for tap in RESTORE_PASSES[3].taps {
            for col in 0..4 {
                assert_eq!(tap.mat[col * 4 + 3], 0.0, "{}", RESTORE_PASSES[3].name);
            }
        }
    }

    #[test]
    fn factor_and_limit_errors_are_explicit() {
        assert!(matches!(
            output_size(2, 2, 3),
            Err(AiUpscaleError::InvalidFactor(3))
        ));
        assert!(matches!(output_size(0, 4, 2), Err(AiUpscaleError::Empty)));
        assert_eq!(output_size(3, 5, 2).unwrap(), (6, 10));
        assert_eq!(output_size(3, 5, 4).unwrap(), (12, 20));
        assert_eq!(output_size(1, 1, 2).unwrap(), (2, 2));
        let err = output_size(MAX_IMAGE_DIMENSION, 2, 2).unwrap_err();
        assert!(matches!(err, AiUpscaleError::ExceedsLimit { .. }));
        assert!(err.to_string().contains("16384"));
    }

    #[test]
    fn odd_sizes_and_one_pixel_keep_alpha_and_are_deterministic() {
        let mut odd = solid(3, 5, Rgba8::new(20, 40, 60, 200));
        odd.pixels_mut()[0] = Rgba8::new(255, 0, 0, 0);
        odd.pixels_mut()[7] = Rgba8::new(0, 0, 0, 255);
        let once = upscale_surface(&odd, 2).unwrap();
        let twice = upscale_surface(&odd, 2).unwrap();
        assert_eq!(once, twice);
        assert_eq!((once.width(), once.height()), (6, 10));
        let alpha = resampled_alpha(&odd, 2).unwrap();
        for (px, a) in once.pixels().iter().zip(alpha) {
            assert_eq!(px.a, a);
        }
        let pixel = upscale_surface(&solid(1, 1, Rgba8::new(8, 16, 32, 128)), 4).unwrap();
        assert_eq!((pixel.width(), pixel.height()), (4, 4));
        assert!(pixel.pixels().iter().all(|px| px.a == 128));
        let clear = upscale_surface(&Surface::transparent(2, 2), 2).unwrap();
        assert!(clear.pixels().iter().all(|px| px.a == 0));
    }

    fn chroma(px: Rgba8) -> u8 {
        px.r.max(px.g).max(px.b) - px.r.min(px.g).min(px.b)
    }

    fn channel_span(surface: &Surface, margin: u32) -> u8 {
        let mut min_px = [255u8; 3];
        let mut max_px = [0u8; 3];
        for y in margin..surface.height() - margin {
            for x in margin..surface.width() - margin {
                let px = surface.get(Point::new(x as i32, y as i32)).unwrap();
                for (i, channel) in [px.r, px.g, px.b].into_iter().enumerate() {
                    min_px[i] = min_px[i].min(channel);
                    max_px[i] = max_px[i].max(channel);
                }
            }
        }
        (0..3).map(|i| max_px[i] - min_px[i]).max().unwrap()
    }

    #[test]
    fn tile_plan_for_2900x4096_stays_under_128_mib() {
        let limit = 134_217_728u64;
        for factor in [2u32, 4] {
            let plan = plan_tiles(2900, 4096, factor, limit).unwrap();
            assert!(plan.tiles.len() > 1, "{factor}× should tile");
            assert!(plan.max_binding_bytes <= limit);
            assert!(plan.max_binding_bytes <= limit / 8 * 7 + 16);
            let mut covered = vec![0u8; 2900 * 4096];
            for tile in &plan.tiles {
                assert!(tile.crop_x <= tile.core_x);
                assert!(tile.crop_y <= tile.core_y);
                assert!(tile.crop_x + tile.crop_w <= 2900);
                assert!(tile.crop_y + tile.crop_h <= 4096);
                assert!(tile.crop_w >= tile.core_w && tile.crop_h >= tile.core_h);
                for y in tile.core_y..tile.core_y + tile.core_h {
                    for x in tile.core_x..tile.core_x + tile.core_w {
                        covered[(y * 2900 + x) as usize] += 1;
                    }
                }
            }
            assert!(covered.iter().all(|&n| n == 1));
        }
    }

    #[test]
    fn tiled_cpu_matches_full_frame_across_seams() {
        let mut src = Surface::transparent(70, 53);
        for y in 0..53 {
            for x in 0..70 {
                let on_edge = x == 32 || y == 24;
                src.set(
                    Point::new(x, y),
                    if on_edge {
                        Rgba8::new(0, 0, 0, 255)
                    } else {
                        Rgba8::new(
                            (x * 3) as u8,
                            (y * 5) as u8,
                            40,
                            if x == 0 { 0 } else { 200 },
                        )
                    },
                );
            }
        }
        // Small enough to force several tiles, large enough for a 12 px halo.
        for factor in [2u32, 4] {
            let limit = if factor == 4 { 900_000 } else { 220_000 };
            let full = upscale_surface(&src, factor).unwrap();
            let tiled = upscale_surface_tiled(&src, factor, limit).unwrap();
            let plan = plan_tiles(src.width(), src.height(), factor, limit).unwrap();
            assert!(
                plan.tiles.len() > 1,
                "{factor}× plan side {} tiles {} limit {limit}",
                plan.tile_side,
                plan.tiles.len()
            );
            assert_eq!(tiled.width(), full.width());
            assert_eq!(tiled.height(), full.height());
            let mut worst = 0u8;
            for (got, expected) in tiled.pixels().iter().zip(full.pixels()) {
                worst = worst
                    .max(got.r.abs_diff(expected.r))
                    .max(got.g.abs_diff(expected.g))
                    .max(got.b.abs_diff(expected.b));
                assert_eq!(got.a, expected.a, "{factor}× alpha seam");
            }
            assert!(worst <= 1, "{factor}× seam differed by {worst}/255");
        }
    }

    #[test]
    fn flat_white_and_gray_have_no_periodic_grid() {
        for factor in [2u32, 4] {
            for color in [
                Rgba8::WHITE,
                Rgba8::new(236, 236, 236, 255),
                Rgba8::new(180, 40, 40, 255),
            ] {
                let out = upscale_surface(&solid(24, 18, color), factor).unwrap();
                let span = channel_span(&out, 2);
                assert!(
                    span <= 1,
                    "{factor}× {color:?} interior channel span {span}"
                );
                assert!(out.pixels().iter().all(|px| px.a == 255));
                assert!(
                    out.pixels().iter().any(|px| px.r.abs_diff(color.r) <= 1),
                    "flat color drifted"
                );
            }
        }
    }

    #[test]
    fn neutral_black_line_does_not_grow_rgb_fringes() {
        let mut src = solid(16, 12, Rgba8::new(240, 240, 240, 255));
        for y in 0..12 {
            src.pixels_mut()[y * 16 + 8] = Rgba8::BLACK;
        }
        for factor in [2u32, 4] {
            let out = upscale_surface(&src, factor).unwrap();
            let max_chroma = out.pixels().iter().copied().map(chroma).max().unwrap();
            assert!(
                max_chroma <= 2,
                "{factor}× neutral edge chroma {max_chroma}"
            );
            let darkest = out.pixels().iter().map(|px| px.r).min().unwrap();
            assert!(
                darkest < 40,
                "{factor}× line was not preserved, darkest {darkest}"
            );
            assert!(out.pixels().iter().any(|px| px.r > 220));
        }
    }

    #[test]
    fn opaque_flat_color_does_not_exceed_source_luma() {
        let color = Rgba8::new(180, 40, 40, 255);
        let out = upscale_surface(&solid(4, 4, color), 2).unwrap();
        assert!(out.pixels().iter().all(|px| px.a == 255));
        let limit = luma(color.to_f32()) + 1.0 / 255.0;
        for px in out.pixels() {
            assert!(
                luma(px.to_f32()) <= limit + 1e-4,
                "clamp highlights let luma rise: {px:?}"
            );
        }
    }

    #[test]
    fn line_is_not_washed_out_relative_to_bilinear() {
        let mut src = solid(5, 5, Rgba8::new(240, 240, 240, 255));
        for y in 0..5 {
            src.pixels_mut()[y * 5 + 2] = Rgba8::new(0, 0, 0, 255);
        }
        let anime = upscale_surface(&src, 2).unwrap();
        let bilinear = src.resampled(10, 10, ResampleFilter::Bilinear);
        let anime_min = anime
            .pixels()
            .iter()
            .map(|px| luma(px.to_f32()))
            .fold(1.0f32, f32::min);
        let bilinear_min = bilinear
            .pixels()
            .iter()
            .map(|px| luma(px.to_f32()))
            .fold(1.0f32, f32::min);
        assert!(
            anime_min <= bilinear_min + 1.0 / 255.0,
            "anime min {anime_min} should be at least as dark as bilinear {bilinear_min}"
        );
        assert!(anime.pixels().iter().any(|px| px.r > 200));
        assert!(anime.pixels().iter().all(|px| px.a == 255));
    }

    #[test]
    fn selection_bounds_scale_and_undo() {
        let mut doc = Document::new(4, 3);
        doc.layers_mut()[0].surface = solid(4, 3, Rgba8::new(10, 20, 30, 255));
        doc.layers_mut()[0].surface.pixels_mut()[0] = Rgba8::new(255, 0, 0, 128);
        doc.set_selection(Some(Selection::rectangle(4, 3, Rect::new(1, 0, 2, 3))));
        let before = doc.snapshot();
        let report = doc
            .ai_upscale(AiUpscaleSpec {
                factor: 2,
                scope: AiUpscaleScope::Document,
            })
            .unwrap();
        assert_eq!((report.output_width, report.output_height), (8, 6));
        assert_eq!(report.selection_bounds, Some(Rect::new(1, 0, 2, 3)));
        assert_eq!((doc.width(), doc.height()), (8, 6));
        let selection = doc.selection().expect("scaled selection");
        assert_eq!((selection.width(), selection.height()), (8, 6));
        assert_eq!(selection.coverage(Point::new(0, 0)), 0);
        assert_eq!(selection.coverage(Point::new(1, 2)), 0);
        assert_eq!(selection.coverage(Point::new(2, 0)), 255);
        assert_eq!(selection.coverage(Point::new(5, 1)), 255);
        assert_eq!(selection.coverage(Point::new(6, 0)), 0);
        let source = solid(4, 3, Rgba8::new(10, 20, 30, 255));
        let mut source = source;
        source.pixels_mut()[0] = Rgba8::new(255, 0, 0, 128);
        let crop = source.cropped(Rect::new(1, 0, 2, 3)).unwrap();
        let anime = upscale_surface(&crop, 2).unwrap();
        let bilinear = source.resampled(8, 6, ResampleFilter::Bilinear);
        for y in 0..6 {
            for x in 0..8 {
                let got = doc.layers()[0].surface.get(Point::new(x, y));
                let expected = if (2..6).contains(&x) {
                    anime.get(Point::new(x - 2, y))
                } else {
                    bilinear.get(Point::new(x, y))
                };
                assert_eq!(got, expected, "pixel {x},{y}");
            }
        }
        let mut history = History::new(4);
        history.begin_transition_labeled(before, "AI Upscale");
        let restored = history.undo(&doc).expect("undo");
        doc.restore(restored);
        assert_eq!((doc.width(), doc.height()), (4, 3));
        assert_eq!(
            doc.layers()[0].surface.pixels()[0],
            Rgba8::new(255, 0, 0, 128)
        );
    }

    #[test]
    fn active_layer_leaves_other_layers_bilinear_and_groups_fail() {
        let mut doc = Document::new(2, 2);
        doc.layers_mut()[0].surface = solid(2, 2, Rgba8::new(1, 2, 3, 255));
        let second = doc.add_layer("top");
        doc.layers_mut()[second].surface = solid(2, 2, Rgba8::new(9, 8, 7, 200));
        doc.ai_upscale(AiUpscaleSpec {
            factor: 2,
            scope: AiUpscaleScope::ActiveLayer,
        })
        .unwrap();
        assert_eq!((doc.width(), doc.height()), (4, 4));
        let bilinear =
            solid(2, 2, Rgba8::new(1, 2, 3, 255)).resampled(4, 4, ResampleFilter::Bilinear);
        assert_eq!(doc.layers()[0].surface, bilinear);
        let anime = upscale_surface(&solid(2, 2, Rgba8::new(9, 8, 7, 200)), 2).unwrap();
        assert_eq!(doc.layers()[second].surface, anime);

        let mut grouped = Document::new(2, 2);
        grouped.add_group("group");
        let err = grouped
            .ai_upscale(AiUpscaleSpec {
                factor: 2,
                scope: AiUpscaleScope::ActiveLayer,
            })
            .unwrap_err();
        assert_eq!(err, AiUpscaleError::ActiveIsGroup);
        assert_eq!((grouped.width(), grouped.height()), (2, 2));
    }

    #[test]
    fn empty_selection_is_an_error_and_does_not_resize() {
        let mut doc = Document::new(2, 2);
        doc.set_selection(Some(Selection::empty(2, 2)));
        let err = doc.ai_upscale(AiUpscaleSpec::default()).unwrap_err();
        assert_eq!(err, AiUpscaleError::EmptySelection);
        assert_eq!((doc.width(), doc.height()), (2, 2));
    }
}

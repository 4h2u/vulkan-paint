//! Effect UI: menu actions, the brightness/contrast dialog and applying to the
//! aktiven Layer.
//!
//! GPU first (via [`crate::gpu::GpuBridge`]), otherwise or on a GPU error the
//! CPU reference from `vpaint-core`. The result is always masked with the current
//! selection (`apply_masked`), so effects change only the selected
//! area.

use eframe::egui;
use vpaint_core::effects::{
    BEVEL_ANGLE_MAX, BEVEL_DEFAULT_ANGLE as CORE_BEVEL_DEFAULT_ANGLE,
    BEVEL_DEFAULT_STRENGTH as CORE_BEVEL_DEFAULT_STRENGTH, BEVEL_STRENGTH_MAX,
    BLACK_AND_WHITE_DEFAULT_BLUE as CORE_BLACK_AND_WHITE_DEFAULT_BLUE,
    BLACK_AND_WHITE_DEFAULT_GREEN as CORE_BLACK_AND_WHITE_DEFAULT_GREEN,
    BLACK_AND_WHITE_DEFAULT_RED as CORE_BLACK_AND_WHITE_DEFAULT_RED, BLACK_AND_WHITE_WEIGHT_MAX,
    BULGE_AMOUNT_MAX, BULGE_DEFAULT_AMOUNT, CLOUDS_DEFAULT_SCALE as CORE_CLOUDS_DEFAULT_SCALE,
    CLOUDS_MAX_SCALE, CLOUDS_MIN_SCALE, DENTS_DEFAULT_DEPTH as CORE_DENTS_DEFAULT_DEPTH,
    DENTS_DEFAULT_SCALE as CORE_DENTS_DEFAULT_SCALE, DENTS_MAX_DEPTH, DENTS_MAX_SCALE,
    DENTS_MIN_SCALE, DIRECTIONAL_EMBOSS_ANGLE_MAX, DIRECTIONAL_EMBOSS_DEFAULT_ANGLE,
    DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH, DIRECTIONAL_EMBOSS_STRENGTH_MAX,
    DROP_SHADOW_DEFAULT_OFFSET, DROP_SHADOW_DEFAULT_OPACITY, DROP_SHADOW_DEFAULT_RADIUS,
    DROP_SHADOW_MAX_OFFSET, EXPOSURE_AMOUNT_MAX, FRACTAL_DEFAULT_ZOOM as CORE_FRACTAL_DEFAULT_ZOOM,
    FRACTAL_MAX_ZOOM, FRACTAL_MIN_ZOOM, FRAGMENT_BLUR_DEFAULT_DISTANCE,
    FRAGMENT_BLUR_DEFAULT_FRAGMENTS, FRAGMENT_BLUR_DEFAULT_ROTATION, FRAGMENT_BLUR_MAX_DISTANCE,
    FRAGMENT_BLUR_MAX_FRAGMENTS, FRAGMENT_BLUR_MIN_FRAGMENTS, GLOW_INTENSITY_DEFAULT,
    GLOW_INTENSITY_MAX, GLOW_RADIUS_DEFAULT, HUE_SATURATION_HUE_LIMIT,
    INK_SKETCH_DEFAULT_STRENGTH as CORE_INK_SKETCH_DEFAULT_STRENGTH,
    JULIA_DEFAULT_ANGLE as CORE_JULIA_DEFAULT_ANGLE,
    JULIA_DEFAULT_ITERATIONS as CORE_JULIA_DEFAULT_ITERATIONS, JULIA_MAX_ITERATIONS,
    JULIA_MIN_ITERATIONS, LAPLACIAN_SHARPEN_AMOUNT_MAX, LAPLACIAN_SHARPEN_DEFAULT_AMOUNT,
    LENS_AMOUNT_MAX, MANDELBROT_DEFAULT_CENTER_X as CORE_MANDELBROT_CENTER_X,
    MANDELBROT_DEFAULT_CENTER_Y as CORE_MANDELBROT_CENTER_Y, MANDELBROT_MAX_CENTER,
    MANDELBROT_MIN_CENTER, MAX_GAUSSIAN_RADIUS, MEDIAN_BLUR_DEFAULT_RADIUS, MEDIAN_BLUR_MAX_RADIUS,
    MEDIAN_BLUR_MIN_RADIUS, MOTION_BLUR_DEFAULT_ANGLE as CORE_MOTION_BLUR_DEFAULT_ANGLE,
    MOTION_BLUR_DEFAULT_DISTANCE as CORE_MOTION_BLUR_DEFAULT_DISTANCE, MOTION_BLUR_MAX_DISTANCE,
    NEONFY_DEFAULT_COOL_TINT, NEONFY_DEFAULT_GLOW, NEONFY_DEFAULT_NEONIZATION,
    NEONFY_DEFAULT_STRENGTH, NEONFY_DEFAULT_WHITENESS, NEONFY_EXTENDED_MAX, NOISE_DEFAULT_AMOUNT,
    OIL_PAINT_DEFAULT_BRUSH_SIZE, OIL_PAINT_MAX_BRUSH_SIZE, OIL_PAINT_MIN_BRUSH_SIZE,
    OUTLINE_DEFAULT_WIDTH as CORE_OUTLINE_DEFAULT_WIDTH, OUTLINE_MAX_WIDTH, OUTLINE_MIN_WIDTH,
    PENCIL_SKETCH_DEFAULT_STRENGTH, PENCIL_SKETCH_STRENGTH_MAX, POLAR_INVERSION_AMOUNT_MAX,
    RADIAL_BLUR_ANGLE_MAX, RADIAL_BLUR_DEFAULT_ANGLE as CORE_RADIAL_BLUR_DEFAULT_ANGLE,
    RED_EYE_DEFAULT_AMOUNT as CORE_RED_EYE_DEFAULT_AMOUNT,
    REDUCE_NOISE_DEFAULT_RADIUS as CORE_REDUCE_NOISE_DEFAULT_RADIUS,
    REDUCE_NOISE_DEFAULT_STRENGTH as CORE_REDUCE_NOISE_DEFAULT_STRENGTH, REDUCE_NOISE_MAX_RADIUS,
    REDUCE_NOISE_MIN_RADIUS, REDUCE_NOISE_STRENGTH_MAX, SOFTEN_AMOUNT_MAX,
    SURFACE_BLUR_DEFAULT_RADIUS as CORE_SURFACE_BLUR_DEFAULT_RADIUS,
    SURFACE_BLUR_DEFAULT_THRESHOLD as CORE_SURFACE_BLUR_DEFAULT_THRESHOLD, SURFACE_BLUR_MAX_RADIUS,
    SURFACE_BLUR_MIN_RADIUS, TEMPERATURE_TINT_MAX,
    TILE_DEFAULT_INTENSITY as CORE_TILE_DEFAULT_INTENSITY,
    TILE_DEFAULT_ROTATION as CORE_TILE_DEFAULT_ROTATION,
    TILE_DEFAULT_SIZE as CORE_TILE_DEFAULT_SIZE, TILE_MAX_INTENSITY, TILE_MAX_ROTATION,
    TILE_MAX_SIZE, TILE_MIN_INTENSITY, TILE_MIN_ROTATION, TILE_MIN_SIZE, TWIST_ANGLE_MAX,
    TWIST_DEFAULT_ANGLE as CORE_TWIST_DEFAULT_ANGLE, VIGNETTE_DEFAULT_AMOUNT,
    VIGNETTE_DEFAULT_RADIUS as CORE_VIGNETTE_DEFAULT_RADIUS, ZOOM_BLUR_AMOUNT_MAX,
    ZOOM_BLUR_DEFAULT_AMOUNT as CORE_ZOOM_BLUR_DEFAULT_AMOUNT, sanitize_bevel_angle,
    sanitize_bevel_strength, sanitize_black_and_white_weight, sanitize_bulge_amount,
    sanitize_clouds_scale, sanitize_dents_depth, sanitize_dents_scale,
    sanitize_directional_emboss_angle, sanitize_directional_emboss_strength, sanitize_fractal_zoom,
    sanitize_fragment_blur_count, sanitize_fragment_blur_distance, sanitize_fragment_blur_rotation,
    sanitize_gaussian_radius, sanitize_ink_sketch_strength, sanitize_julia_angle,
    sanitize_julia_iterations, sanitize_laplacian_sharpen_amount, sanitize_lens_amount,
    sanitize_mandelbrot_center_x, sanitize_mandelbrot_center_y, sanitize_median_blur_radius,
    sanitize_noise_amount, sanitize_outline_width, sanitize_polar_inversion_amount,
    sanitize_radial_blur_angle, sanitize_red_eye_amount, sanitize_reduce_noise_radius,
    sanitize_reduce_noise_strength, sanitize_soften_amount, sanitize_surface_blur_radius,
    sanitize_tile_intensity, sanitize_tile_rotation, sanitize_tile_size, sanitize_twist_angle,
    sanitize_vignette_amount, sanitize_vignette_radius, sanitize_zoom_blur_amount,
};
use vpaint_core::{
    EffectSpec, Rgba8, apply_effect as cpu_apply_effect, apply_masked, selection::Selection,
    surface::Surface,
};

use crate::app::EditorApp;
use vpaint_core::effects::{
    BAYER_DEFAULT_AMOUNT, BAYER_DEFAULT_LEVELS, BAYER_MAX_LEVELS, BAYER_MIN_LEVELS,
    BLEACH_DEFAULT_AMOUNT, BLOCK_DEFAULT_AMOUNT, BLOCK_DEFAULT_CELL, BLOCK_DEFAULT_SEED,
    BLOCK_MAX_AMOUNT, BLOCK_MAX_CELL, BLOCK_MIN_CELL, CHROMATIC_DEFAULT_OFFSET,
    CHROMATIC_MAX_OFFSET, COLORIZE_DEFAULT_AMOUNT, COLORIZE_DEFAULT_HUE,
    COLORIZE_DEFAULT_SATURATION, CYANOTYPE_DEFAULT_AMOUNT, DUOTONE_DEFAULT_AMOUNT,
    FROSTED_DEFAULT_RADIUS, FROSTED_DEFAULT_SEED, FROSTED_MAX_RADIUS, HALFTONE_DEFAULT_CELL,
    HALFTONE_DEFAULT_STRENGTH, HALFTONE_MAX_CELL, HALFTONE_MIN_CELL, KALEIDO_DEFAULT_AMOUNT,
    KALEIDO_DEFAULT_TILE, KALEIDO_MAX_TILE, KALEIDO_MIN_TILE, MIRROR_DEFAULT_AMOUNT,
    NIGHT_DEFAULT_AMOUNT, OFFSET_DEFAULT, OFFSET_MAX, RIPPLE_DEFAULT_AMPLITUDE,
    RIPPLE_DEFAULT_WAVELENGTH, RIPPLE_MAX_AMPLITUDE, RIPPLE_MAX_WAVELENGTH, RIPPLE_MIN_WAVELENGTH,
    SCANLINE_DEFAULT_SPACING, SCANLINE_DEFAULT_STRENGTH, SCANLINE_MAX_SPACING,
    SCANLINE_MIN_SPACING, SHEAR_DEFAULT, SHEAR_MAX, SLICE_DEFAULT_AMOUNT, SLICE_DEFAULT_BAND,
    SLICE_DEFAULT_SEED, SLICE_MAX_AMOUNT, SLICE_MAX_BAND, SLICE_MIN_BAND,
    SOLARIZE_DEFAULT_THRESHOLD, SPLIT_TONE_DEFAULT_AMOUNT, THERMAL_DEFAULT_AMOUNT,
    VIBRANCE_DEFAULT_AMOUNT, WAVE_DEFAULT_AMPLITUDE, WAVE_DEFAULT_WAVELENGTH, WAVE_MAX_AMPLITUDE,
    WAVE_MAX_WAVELENGTH, WAVE_MIN_WAVELENGTH, blend_amount_byte, sanitize_chromatic_offset,
    sanitize_colorize_amount, sanitize_colorize_hue, sanitize_colorize_saturation,
    sanitize_frosted_radius, sanitize_halftone_cell, sanitize_kaleido_tile,
    sanitize_scanline_spacing, sanitize_scanline_strength, sanitize_slice_amount,
    sanitize_slice_band, sanitize_solarize_threshold, sanitize_vibrance_amount,
    sanitize_wave_amplitude, sanitize_wave_wavelength,
};

/// Allowed range of the brightness slider (0 = unchanged).
pub(crate) const BRIGHTNESS_RANGE: std::ops::RangeInclusive<f32> = -1.0..=1.0;
/// Allowed range of the contrast slider (0 = unchanged).
pub(crate) const CONTRAST_RANGE: std::ops::RangeInclusive<f32> = -1.0..=1.0;
/// Maximum Blur-Radius laut Core (`EffectSpec::GaussianBlur`).
pub(crate) const MAX_BLUR_RADIUS: f32 = MAX_GAUSSIAN_RADIUS;

/// Parameters of the brightness/contrast dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BrightnessContrastParams {
    pub(crate) brightness: f32,
    pub(crate) contrast: f32,
}

impl Default for BrightnessContrastParams {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 0.0,
        }
    }
}

impl BrightnessContrastParams {
    /// Clamps UI values into the allowed ranges and replaces NaN/infinity
    /// with the neutral value. A broken slider state (for example after
    /// a DragValue overflow) therefore cannot reach the core.
    pub(crate) fn sanitized(self) -> Self {
        let clean = |value: f32, range: std::ops::RangeInclusive<f32>| {
            if value.is_nan() {
                0.0
            } else {
                // `clamp` also saturates +/-infinity to the bounds.
                value.clamp(*range.start(), *range.end())
            }
        };
        Self {
            brightness: clean(self.brightness, BRIGHTNESS_RANGE),
            contrast: clean(self.contrast, CONTRAST_RANGE),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::BrightnessContrast {
            brightness: params.brightness,
            contrast: params.contrast,
        }
    }
}

/// Parameters of the Gaussian-blur dialog (radius in pixels, 0 = off/neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlurParams {
    pub(crate) radius: f32,
}

impl Default for BlurParams {
    fn default() -> Self {
        Self { radius: 0.0 }
    }
}

impl BlurParams {
    /// Clamp the radius to `[0, MAX_BLUR_RADIUS]`; NaN -> 0 (same as the core).
    pub(crate) fn sanitized(self) -> Self {
        Self {
            radius: sanitize_gaussian_radius(self.radius),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::GaussianBlur {
            radius: self.sanitized().radius,
        }
    }
}

/// Slider ranges of the levels dialog (the core clamps identically).
pub(crate) const LEVELS_BLACK_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
pub(crate) const LEVELS_WHITE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
pub(crate) const LEVELS_GAMMA_RANGE: std::ops::RangeInclusive<f32> = 0.1..=10.0;
/// Posterize-Stufen: 2..=32 (Core clampt identisch).
pub(crate) const POSTERIZE_LEVELS_RANGE: std::ops::RangeInclusive<u32> = 2..=32;

/// Parameters of the levels dialog (black/white point 0..1, gamma 0.1..10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LevelsParams {
    pub(crate) black: f32,
    pub(crate) white: f32,
    pub(crate) gamma: f32,
}

impl Default for LevelsParams {
    fn default() -> Self {
        Self {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
        }
    }
}

impl LevelsParams {
    pub(crate) fn sanitized(self) -> Self {
        let clean = |value: f32, fallback: f32, range: std::ops::RangeInclusive<f32>| {
            if value.is_nan() {
                fallback
            } else {
                value.clamp(*range.start(), *range.end())
            }
        };
        Self {
            black: clean(self.black, 0.0, LEVELS_BLACK_RANGE),
            white: clean(self.white, 1.0, LEVELS_WHITE_RANGE),
            gamma: clean(self.gamma, 1.0, LEVELS_GAMMA_RANGE),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Levels {
            black: params.black,
            white: params.white,
            gamma: params.gamma,
        }
    }
}

/// Parameters of the posterize dialog (levels 2..=32).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PosterizeParams {
    pub(crate) levels: u32,
}

impl Default for PosterizeParams {
    fn default() -> Self {
        Self { levels: 8 }
    }
}

impl PosterizeParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            levels: self.levels.clamp(
                *POSTERIZE_LEVELS_RANGE.start(),
                *POSTERIZE_LEVELS_RANGE.end(),
            ),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Posterize {
            levels: self.sanitized().levels,
        }
    }
}

/// Pixelate block size (the core clamps 2..=64).
pub(crate) const PIXELATE_SIZE_RANGE: std::ops::RangeInclusive<u32> = 2..=64;
/// Sobel strength (0 = off/neutral).
pub(crate) const EDGE_STRENGTH_RANGE: std::ops::RangeInclusive<f32> = 0.0..=4.0;
/// Threshold-Level (0..=1).
pub(crate) const THRESHOLD_LEVEL_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;

/// Parameters of the pixelate dialog (block size n×n, 2..=64).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PixelateParams {
    pub(crate) size: u32,
}

impl Default for PixelateParams {
    fn default() -> Self {
        Self { size: 8 }
    }
}

impl PixelateParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            size: self
                .size
                .clamp(*PIXELATE_SIZE_RANGE.start(), *PIXELATE_SIZE_RANGE.end()),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Pixelate {
            size: self.sanitized().size,
        }
    }
}

/// Parameters of the edge dialog (Sobel strength 0..=4; 0 yields a black
/// image because the edge magnitude is then 0 — not a no-op).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeDetectParams {
    pub(crate) strength: f32,
}

impl Default for EdgeDetectParams {
    fn default() -> Self {
        Self { strength: 1.0 }
    }
}

impl EdgeDetectParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            strength: if self.strength.is_nan() {
                1.0
            } else {
                self.strength
                    .clamp(*EDGE_STRENGTH_RANGE.start(), *EDGE_STRENGTH_RANGE.end())
            },
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::EdgeDetect {
            strength: self.sanitized().strength,
        }
    }
}

/// Parameters of the threshold dialog (level 0..=1, default 0.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThresholdParams {
    pub(crate) level: f32,
}

impl Default for ThresholdParams {
    fn default() -> Self {
        Self { level: 0.5 }
    }
}

impl ThresholdParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            level: if self.level.is_nan() {
                0.5
            } else {
                self.level
                    .clamp(*THRESHOLD_LEVEL_RANGE.start(), *THRESHOLD_LEVEL_RANGE.end())
            },
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Threshold {
            level: self.sanitized().level,
        }
    }
}

/// Noise strength (0..=1).
pub(crate) const NOISE_AMOUNT_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
/// Sharpen strength (0..=10).
pub(crate) const SHARPEN_STRENGTH_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=LAPLACIAN_SHARPEN_AMOUNT_MAX;
/// Default sharpen strength.
pub(crate) const SHARPEN_DEFAULT_STRENGTH: f32 = LAPLACIAN_SHARPEN_DEFAULT_AMOUNT;
/// Emboss: angle range (0..=360).
pub(crate) const EMBOSS_ANGLE_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=DIRECTIONAL_EMBOSS_ANGLE_MAX;
/// Emboss: strength range (0..=10).
pub(crate) const EMBOSS_STRENGTH_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=DIRECTIONAL_EMBOSS_STRENGTH_MAX;
/// Default emboss angle.
pub(crate) const EMBOSS_DEFAULT_ANGLE: f32 = DIRECTIONAL_EMBOSS_DEFAULT_ANGLE;
/// Default emboss strength.
pub(crate) const EMBOSS_DEFAULT_STRENGTH: f32 = DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH;

/// Parameters of the noise dialog (strength 0..=1, optionally monochrome).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NoiseParams {
    pub(crate) amount: f32,
    pub(crate) monochrome: bool,
}

impl Default for NoiseParams {
    fn default() -> Self {
        Self {
            amount: NOISE_DEFAULT_AMOUNT,
            monochrome: false,
        }
    }
}

impl NoiseParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_noise_amount(self.amount),
            monochrome: self.monochrome,
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Noise {
            amount: params.amount,
            monochrome: params.monochrome,
        }
    }
}

/// Parameters of the sharpen dialog (strength 0..=10; 0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SharpenParams {
    pub(crate) amount: f32,
}

impl Default for SharpenParams {
    fn default() -> Self {
        Self {
            amount: SHARPEN_DEFAULT_STRENGTH,
        }
    }
}

impl SharpenParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_laplacian_sharpen_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::SharpenLaplacian {
            amount: self.sanitized().amount,
        }
    }
}

/// Parameters of the emboss dialog (angle 0..=360, strength 0..=10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EmbossParams {
    pub(crate) angle: f32,
    pub(crate) strength: f32,
}

impl Default for EmbossParams {
    fn default() -> Self {
        Self {
            angle: EMBOSS_DEFAULT_ANGLE,
            strength: EMBOSS_DEFAULT_STRENGTH,
        }
    }
}

impl EmbossParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            angle: sanitize_directional_emboss_angle(self.angle),
            strength: sanitize_directional_emboss_strength(self.strength),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::DirectionalEmboss {
            angle: params.angle,
            strength: params.strength,
        }
    }
}

/// X positions (pixels) of the five curves control points.
pub(crate) const CURVES_X: [u8; 5] = [0, 64, 128, 192, 255];
/// Identity curve: y = x at all five knots.
pub(crate) const CURVES_IDENTITY: [u8; 5] = [0, 64, 128, 192, 255];

/// Parameters of the curves dialog: five y values at x = 0/64/128/192/255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CurvesParams {
    pub(crate) points: [u8; 5],
}

impl Default for CurvesParams {
    fn default() -> Self {
        Self {
            points: CURVES_IDENTITY,
        }
    }
}

impl CurvesParams {
    /// `true` when the curve is the identity (no effect, no undo).
    pub(crate) fn is_identity(&self) -> bool {
        self.points == CURVES_IDENTITY
    }

    pub(crate) fn reset(&mut self) {
        self.points = CURVES_IDENTITY;
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Curves {
            points: self.points,
        }
    }
}

/// Glow-Radius (0..=64).
pub(crate) const GLOW_RADIUS_RANGE: std::ops::RangeInclusive<f32> = 0.0..=64.0;
/// Glow intensity (0..=4; 0 = neutral).
pub(crate) const GLOW_INTENSITY_RANGE: std::ops::RangeInclusive<f32> = 0.0..=GLOW_INTENSITY_MAX;
/// Default radius of the glow dialog.
pub(crate) const GLOW_DEFAULT_RADIUS: f32 = GLOW_RADIUS_DEFAULT;
/// Default intensity of the glow dialog.
pub(crate) const GLOW_DEFAULT_INTENSITY: f32 = GLOW_INTENSITY_DEFAULT;

/// Parameters of the glow dialog (radius 0..=64, intensity 0..=4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlowParams {
    pub(crate) radius: f32,
    pub(crate) intensity: f32,
}

impl Default for GlowParams {
    fn default() -> Self {
        Self {
            radius: GLOW_DEFAULT_RADIUS,
            intensity: GLOW_DEFAULT_INTENSITY,
        }
    }
}

impl GlowParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            radius: if self.radius.is_nan() {
                0.0
            } else {
                self.radius
                    .clamp(*GLOW_RADIUS_RANGE.start(), *GLOW_RADIUS_RANGE.end())
            },
            intensity: if self.intensity.is_nan() {
                GLOW_DEFAULT_INTENSITY
            } else {
                self.intensity
                    .clamp(*GLOW_INTENSITY_RANGE.start(), *GLOW_INTENSITY_RANGE.end())
            },
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Glow {
            radius: params.radius,
            intensity: params.intensity,
        }
    }
}

/// Smallest oil-paint brush size.
pub(crate) const OIL_BRUSH_SIZE_MIN: u32 = OIL_PAINT_MIN_BRUSH_SIZE;
/// Largest oil-paint brush size.
pub(crate) const OIL_BRUSH_SIZE_MAX: u32 = OIL_PAINT_MAX_BRUSH_SIZE;
/// Default brush size of the oil-paint dialog.
pub(crate) const OIL_BRUSH_SIZE_DEFAULT: u32 = OIL_PAINT_DEFAULT_BRUSH_SIZE;

/// Parameters of the oil-paint dialog (Kuwahara window via `brush_size`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OilPaintParams {
    pub(crate) brush_size: u32,
}

impl Default for OilPaintParams {
    fn default() -> Self {
        Self {
            brush_size: OIL_BRUSH_SIZE_DEFAULT,
        }
    }
}

impl OilPaintParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            brush_size: self
                .brush_size
                .clamp(OIL_BRUSH_SIZE_MIN, OIL_BRUSH_SIZE_MAX),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::OilPaint {
            brush_size: self.sanitized().brush_size,
        }
    }
}

/// Motion blur: distance 0..=64.
pub(crate) const MOTION_BLUR_DISTANCE_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=MOTION_BLUR_MAX_DISTANCE;
/// Motion blur: angle 0..=360 degrees.
pub(crate) const MOTION_BLUR_ANGLE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=360.0;
/// Default motion-blur distance.
pub(crate) const MOTION_BLUR_DEFAULT_DISTANCE: f32 = CORE_MOTION_BLUR_DEFAULT_DISTANCE;
/// Default motion-blur angle.
pub(crate) const MOTION_BLUR_DEFAULT_ANGLE: f32 = CORE_MOTION_BLUR_DEFAULT_ANGLE;

/// Parameters of the motion-blur dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MotionBlurParams {
    pub(crate) distance: f32,
    pub(crate) angle: f32,
}

impl Default for MotionBlurParams {
    fn default() -> Self {
        Self {
            distance: MOTION_BLUR_DEFAULT_DISTANCE,
            angle: MOTION_BLUR_DEFAULT_ANGLE,
        }
    }
}

impl MotionBlurParams {
    pub(crate) fn sanitized(self) -> Self {
        let distance = if self.distance.is_nan() {
            0.0
        } else {
            self.distance.clamp(
                *MOTION_BLUR_DISTANCE_RANGE.start(),
                *MOTION_BLUR_DISTANCE_RANGE.end(),
            )
        };
        let angle = if self.angle.is_nan() {
            0.0
        } else {
            self.angle.clamp(
                *MOTION_BLUR_ANGLE_RANGE.start(),
                *MOTION_BLUR_ANGLE_RANGE.end(),
            )
        };
        Self { distance, angle }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::MotionBlur {
            distance: params.distance,
            angle: params.angle,
        }
    }
}

/// Pencil sketch: strength 0..=4.
pub(crate) const PENCIL_STRENGTH_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=PENCIL_SKETCH_STRENGTH_MAX;
/// Default pencil-sketch strength.
pub(crate) const PENCIL_DEFAULT_STRENGTH: f32 = PENCIL_SKETCH_DEFAULT_STRENGTH;

/// Parameters of the pencil-sketch dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PencilSketchParams {
    pub(crate) strength: f32,
}

impl Default for PencilSketchParams {
    fn default() -> Self {
        Self {
            strength: PENCIL_DEFAULT_STRENGTH,
        }
    }
}

impl PencilSketchParams {
    pub(crate) fn sanitized(self) -> Self {
        let strength = if self.strength.is_nan() {
            PENCIL_DEFAULT_STRENGTH
        } else {
            self.strength
                .clamp(*PENCIL_STRENGTH_RANGE.start(), *PENCIL_STRENGTH_RANGE.end())
        };
        Self { strength }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::PencilSketch {
            strength: self.sanitized().strength,
        }
    }
}

/// Hue range (−180..=180 degrees).
pub(crate) const HUE_RANGE: std::ops::RangeInclusive<f32> =
    -HUE_SATURATION_HUE_LIMIT..=HUE_SATURATION_HUE_LIMIT;
/// Saturation/lightness range (−1..=1).
pub(crate) const SATURATION_RANGE: std::ops::RangeInclusive<f32> = -1.0..=1.0;

/// Parameters of the hue/saturation dialog (all 0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HueSaturationParams {
    pub(crate) hue: f32,
    pub(crate) saturation: f32,
    pub(crate) lightness: f32,
}

impl Default for HueSaturationParams {
    fn default() -> Self {
        Self {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        }
    }
}

fn sanitize_signed(value: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(*range.start(), *range.end())
    }
}

impl HueSaturationParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            hue: sanitize_signed(self.hue, HUE_RANGE),
            saturation: sanitize_signed(self.saturation, SATURATION_RANGE),
            lightness: sanitize_signed(self.lightness, SATURATION_RANGE),
        }
    }

    pub(crate) fn is_identity(&self) -> bool {
        let params = self.sanitized();
        params.hue == 0.0 && params.saturation == 0.0 && params.lightness == 0.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::HueSaturation {
            hue: params.hue,
            saturation: params.saturation,
            lightness: params.lightness,
        }
    }
}

/// Exposure range in EV (−5..=5).
pub(crate) const EXPOSURE_RANGE: std::ops::RangeInclusive<f32> =
    -EXPOSURE_AMOUNT_MAX..=EXPOSURE_AMOUNT_MAX;

/// “Exposure” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ExposureParams {
    pub(crate) amount: f32,
}

impl Default for ExposureParams {
    fn default() -> Self {
        Self { amount: 0.0 }
    }
}

impl ExposureParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_signed(self.amount, EXPOSURE_RANGE),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Exposure {
            amount: self.sanitized().amount,
        }
    }
}

/// Temperature/tint range (−1..=1).
pub(crate) const TEMPERATURE_TINT_RANGE: std::ops::RangeInclusive<f32> =
    -TEMPERATURE_TINT_MAX..=TEMPERATURE_TINT_MAX;

/// “Temperature/tint” parameters (0/0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TemperatureTintParams {
    pub(crate) temperature: f32,
    pub(crate) tint: f32,
}

impl Default for TemperatureTintParams {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            tint: 0.0,
        }
    }
}

impl TemperatureTintParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            temperature: sanitize_signed(self.temperature, TEMPERATURE_TINT_RANGE),
            tint: sanitize_signed(self.tint, TEMPERATURE_TINT_RANGE),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        let params = self.sanitized();
        params.temperature.abs() < 1e-6 && params.tint.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::TemperatureTint {
            temperature: params.temperature,
            tint: params.tint,
        }
    }
}

/// Desaturate range (0..=1).
pub(crate) const DESATURATE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;

/// “Desaturate” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DesaturateParams {
    pub(crate) amount: f32,
}

impl Default for DesaturateParams {
    fn default() -> Self {
        Self { amount: 0.0 }
    }
}

impl DesaturateParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_signed(self.amount, DESATURATE_RANGE),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Desaturate {
            amount: self.sanitized().amount,
        }
    }
}

/// Vignette range for strength and radius (0..=1).
pub(crate) const VIGNETTE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
/// Default vignette radius.
pub(crate) const VIGNETTE_DEFAULT_RADIUS: f32 = CORE_VIGNETTE_DEFAULT_RADIUS;

/// Parameters of the vignette dialog (amount 0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VignetteParams {
    pub(crate) amount: f32,
    pub(crate) radius: f32,
}

impl Default for VignetteParams {
    fn default() -> Self {
        Self {
            amount: VIGNETTE_DEFAULT_AMOUNT,
            radius: VIGNETTE_DEFAULT_RADIUS,
        }
    }
}

impl VignetteParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_vignette_amount(self.amount),
            radius: sanitize_vignette_radius(self.radius),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Vignette {
            amount: params.amount,
            radius: params.radius,
        }
    }
}

/// Ink-sketch strength range (0..=4).
pub(crate) const INK_SKETCH_STRENGTH_RANGE: std::ops::RangeInclusive<f32> = 0.0..=4.0;
/// Default ink-sketch strength.
pub(crate) const INK_SKETCH_DEFAULT_STRENGTH: f32 = CORE_INK_SKETCH_DEFAULT_STRENGTH;

/// “Ink sketch” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InkSketchParams {
    pub(crate) strength: f32,
}

impl Default for InkSketchParams {
    fn default() -> Self {
        Self {
            strength: INK_SKETCH_DEFAULT_STRENGTH,
        }
    }
}

impl InkSketchParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            strength: sanitize_ink_sketch_strength(self.strength),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().strength < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::InkSketch {
            strength: self.sanitized().strength,
        }
    }
}

/// Wolken-Skalenbereich in Pixeln pro Feature (4..=256).
pub(crate) const CLOUDS_SCALE_RANGE: std::ops::RangeInclusive<f32> =
    CLOUDS_MIN_SCALE..=CLOUDS_MAX_SCALE;
/// Default cloud feature size.
pub(crate) const CLOUDS_DEFAULT_SCALE: f32 = CORE_CLOUDS_DEFAULT_SCALE;
/// Default cloud seed.
pub(crate) const CLOUDS_DEFAULT_SEED: u32 = 0;

/// “Clouds” parameters (deterministic per scale/seed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CloudsParams {
    pub(crate) scale: f32,
    pub(crate) seed: u32,
}

impl Default for CloudsParams {
    fn default() -> Self {
        Self {
            scale: CLOUDS_DEFAULT_SCALE,
            seed: CLOUDS_DEFAULT_SEED,
        }
    }
}

impl CloudsParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            scale: sanitize_clouds_scale(self.scale),
            seed: self.seed,
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Clouds {
            scale: params.scale,
            seed: params.seed,
        }
    }
}

/// Limit for shadow offsets in pixels.
pub(crate) const DROP_SHADOW_OFFSET_LIMIT: i32 = DROP_SHADOW_MAX_OFFSET;
/// Schatten-Radiusbereich (0..=64).
pub(crate) const DROP_SHADOW_RADIUS_RANGE: std::ops::RangeInclusive<f32> = 0.0..=64.0;
/// Schatten-Deckkraftbereich (0..=1).
pub(crate) const DROP_SHADOW_OPACITY_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;

/// Parameters of the drop-shadow dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DropShadowParams {
    pub(crate) offset_x: i32,
    pub(crate) offset_y: i32,
    pub(crate) radius: f32,
    pub(crate) opacity: f32,
    pub(crate) color: Rgba8,
}

impl Default for DropShadowParams {
    fn default() -> Self {
        Self {
            offset_x: DROP_SHADOW_DEFAULT_OFFSET,
            offset_y: DROP_SHADOW_DEFAULT_OFFSET,
            radius: DROP_SHADOW_DEFAULT_RADIUS,
            opacity: DROP_SHADOW_DEFAULT_OPACITY,
            color: Rgba8::BLACK,
        }
    }
}

impl DropShadowParams {
    pub(crate) fn sanitized(self) -> Self {
        let radius = if self.radius.is_nan() {
            0.0
        } else {
            self.radius.clamp(
                *DROP_SHADOW_RADIUS_RANGE.start(),
                *DROP_SHADOW_RADIUS_RANGE.end(),
            )
        };
        let opacity = if self.opacity.is_nan() {
            1.0
        } else {
            self.opacity.clamp(
                *DROP_SHADOW_OPACITY_RANGE.start(),
                *DROP_SHADOW_OPACITY_RANGE.end(),
            )
        };
        Self {
            offset_x: self
                .offset_x
                .clamp(-DROP_SHADOW_OFFSET_LIMIT, DROP_SHADOW_OFFSET_LIMIT),
            offset_y: self
                .offset_y
                .clamp(-DROP_SHADOW_OFFSET_LIMIT, DROP_SHADOW_OFFSET_LIMIT),
            radius,
            opacity,
            color: self.color,
        }
    }

    /// `true` when no visible shadow is produced (opacity/alpha 0).
    pub(crate) fn is_noop(&self) -> bool {
        let params = self.sanitized();
        params.opacity < 1e-6 || params.color.a == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::DropShadow {
            offset_x: params.offset_x,
            offset_y: params.offset_y,
            radius: params.radius,
            opacity: params.opacity,
            color: params.color,
        }
    }
}

/// Radial blur: angle range (0..=360).
pub(crate) const RADIAL_BLUR_ANGLE_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=RADIAL_BLUR_ANGLE_MAX;
/// Default angle of the radial blur.
pub(crate) const RADIAL_BLUR_DEFAULT_ANGLE: f32 = CORE_RADIAL_BLUR_DEFAULT_ANGLE;

/// “Radial blur” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RadialBlurParams {
    pub(crate) angle_degrees: f32,
}

impl Default for RadialBlurParams {
    fn default() -> Self {
        Self {
            angle_degrees: RADIAL_BLUR_DEFAULT_ANGLE,
        }
    }
}

impl RadialBlurParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            angle_degrees: sanitize_radial_blur_angle(self.angle_degrees),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().angle_degrees < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::RadialBlur {
            angle_degrees: self.sanitized().angle_degrees,
        }
    }
}

/// Zoom blur: strength range (0..=1).
pub(crate) const ZOOM_BLUR_AMOUNT_RANGE: std::ops::RangeInclusive<f32> = 0.0..=ZOOM_BLUR_AMOUNT_MAX;
/// Default zoom-blur strength.
pub(crate) const ZOOM_BLUR_DEFAULT_AMOUNT: f32 = CORE_ZOOM_BLUR_DEFAULT_AMOUNT;

/// “Zoom blur” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomBlurParams {
    pub(crate) amount: f32,
}

impl Default for ZoomBlurParams {
    fn default() -> Self {
        Self {
            amount: ZOOM_BLUR_DEFAULT_AMOUNT,
        }
    }
}

impl ZoomBlurParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_zoom_blur_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::ZoomBlur {
            amount: self.sanitized().amount,
        }
    }
}

/// Bulge: strength range (−1..=1).
pub(crate) const BULGE_AMOUNT_RANGE: std::ops::RangeInclusive<f32> =
    -BULGE_AMOUNT_MAX..=BULGE_AMOUNT_MAX;

/// “Bulge” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BulgeParams {
    pub(crate) amount: f32,
}

impl Default for BulgeParams {
    fn default() -> Self {
        Self {
            amount: BULGE_DEFAULT_AMOUNT,
        }
    }
}

impl BulgeParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_bulge_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Bulge {
            amount: self.sanitized().amount,
        }
    }
}

/// Twist: angle range (−360..=360).
pub(crate) const TWIST_ANGLE_RANGE: std::ops::RangeInclusive<f32> =
    -TWIST_ANGLE_MAX..=TWIST_ANGLE_MAX;
/// Default twist angle (the core's NaN fallback).
pub(crate) const TWIST_DEFAULT_ANGLE: f32 = CORE_TWIST_DEFAULT_ANGLE;

/// “Twist” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TwistParams {
    pub(crate) angle_degrees: f32,
}

impl Default for TwistParams {
    fn default() -> Self {
        Self {
            angle_degrees: TWIST_DEFAULT_ANGLE,
        }
    }
}

impl TwistParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            angle_degrees: sanitize_twist_angle(self.angle_degrees),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().angle_degrees.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Twist {
            angle_degrees: self.sanitized().angle_degrees,
        }
    }
}

/// Weight range for black and white (0..=2).
pub(crate) const BLACK_AND_WHITE_WEIGHT_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=BLACK_AND_WHITE_WEIGHT_MAX;
/// Rec.601 defaults for the RGB weights.
pub(crate) const BLACK_AND_WHITE_DEFAULT_RED: f32 = CORE_BLACK_AND_WHITE_DEFAULT_RED;
pub(crate) const BLACK_AND_WHITE_DEFAULT_GREEN: f32 = CORE_BLACK_AND_WHITE_DEFAULT_GREEN;
pub(crate) const BLACK_AND_WHITE_DEFAULT_BLUE: f32 = CORE_BLACK_AND_WHITE_DEFAULT_BLUE;

/// Parameters of the black-and-white dialog (RGB weights).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlackAndWhiteParams {
    pub(crate) red: f32,
    pub(crate) green: f32,
    pub(crate) blue: f32,
}

impl Default for BlackAndWhiteParams {
    fn default() -> Self {
        Self {
            red: BLACK_AND_WHITE_DEFAULT_RED,
            green: BLACK_AND_WHITE_DEFAULT_GREEN,
            blue: BLACK_AND_WHITE_DEFAULT_BLUE,
        }
    }
}

impl BlackAndWhiteParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            red: sanitize_black_and_white_weight(self.red, BLACK_AND_WHITE_DEFAULT_RED),
            green: sanitize_black_and_white_weight(self.green, BLACK_AND_WHITE_DEFAULT_GREEN),
            blue: sanitize_black_and_white_weight(self.blue, BLACK_AND_WHITE_DEFAULT_BLUE),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::BlackAndWhite {
            red: params.red,
            green: params.green,
            blue: params.blue,
        }
    }
}

/// Median-Radiusbereich (1..=5).
pub(crate) const MEDIAN_RADIUS_RANGE: std::ops::RangeInclusive<u32> =
    MEDIAN_BLUR_MIN_RADIUS..=MEDIAN_BLUR_MAX_RADIUS;
/// Default radius of the median filter.
pub(crate) const MEDIAN_DEFAULT_RADIUS: u32 = MEDIAN_BLUR_DEFAULT_RADIUS;

/// Parameters of the median dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MedianBlurParams {
    pub(crate) radius: u32,
}

impl Default for MedianBlurParams {
    fn default() -> Self {
        Self {
            radius: MEDIAN_DEFAULT_RADIUS,
        }
    }
}

impl MedianBlurParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            radius: sanitize_median_blur_radius(self.radius),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::MedianBlur {
            radius: self.sanitized().radius,
        }
    }
}

/// Surface blur: radius range (1..=5).
pub(crate) const SURFACE_BLUR_RADIUS_RANGE: std::ops::RangeInclusive<u32> =
    SURFACE_BLUR_MIN_RADIUS..=SURFACE_BLUR_MAX_RADIUS;
/// Default surface-blur radius.
pub(crate) const SURFACE_BLUR_DEFAULT_RADIUS: u32 = CORE_SURFACE_BLUR_DEFAULT_RADIUS;
/// Default-threshold (0..=255).
pub(crate) const SURFACE_BLUR_DEFAULT_THRESHOLD: u8 = CORE_SURFACE_BLUR_DEFAULT_THRESHOLD;

/// Parameters of the surface-blur dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SurfaceBlurParams {
    pub(crate) radius: u32,
    pub(crate) threshold: u8,
}

impl Default for SurfaceBlurParams {
    fn default() -> Self {
        Self {
            radius: SURFACE_BLUR_DEFAULT_RADIUS,
            threshold: SURFACE_BLUR_DEFAULT_THRESHOLD,
        }
    }
}

impl SurfaceBlurParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            radius: sanitize_surface_blur_radius(self.radius),
            threshold: self.threshold,
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::SurfaceBlur {
            radius: params.radius,
            threshold: params.threshold,
        }
    }
}

/// Strength range of red-eye removal (0..=1).
pub(crate) const RED_EYE_AMOUNT_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
/// Default red-eye removal strength.
pub(crate) const RED_EYE_DEFAULT_AMOUNT: f32 = CORE_RED_EYE_DEFAULT_AMOUNT;

/// “Red-eye removal” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RedEyeParams {
    pub(crate) amount: f32,
}

impl Default for RedEyeParams {
    fn default() -> Self {
        Self {
            amount: RED_EYE_DEFAULT_AMOUNT,
        }
    }
}

impl RedEyeParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_red_eye_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::RedEyeRemoval {
            amount: self.sanitized().amount,
        }
    }
}

/// Fragment: copy range (2..=50).
pub(crate) const FRAGMENT_COUNT_RANGE: std::ops::RangeInclusive<u32> =
    FRAGMENT_BLUR_MIN_FRAGMENTS..=FRAGMENT_BLUR_MAX_FRAGMENTS;
/// Fragment: Abstandsbereich in Pixeln (0..=100).
pub(crate) const FRAGMENT_DISTANCE_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=FRAGMENT_BLUR_MAX_DISTANCE;
/// Fragment: angle range (0..=360).
pub(crate) const FRAGMENT_ROTATION_RANGE: std::ops::RangeInclusive<f32> = 0.0..=360.0;
/// Defaults for the fragment dialog.
pub(crate) const FRAGMENT_DEFAULT_COUNT: u32 = FRAGMENT_BLUR_DEFAULT_FRAGMENTS;
pub(crate) const FRAGMENT_DEFAULT_DISTANCE: f32 = FRAGMENT_BLUR_DEFAULT_DISTANCE;
pub(crate) const FRAGMENT_DEFAULT_ROTATION: f32 = FRAGMENT_BLUR_DEFAULT_ROTATION;

/// Parameters of the fragment dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FragmentBlurParams {
    pub(crate) fragments: u32,
    pub(crate) distance: f32,
    pub(crate) rotation_degrees: f32,
}

impl Default for FragmentBlurParams {
    fn default() -> Self {
        Self {
            fragments: FRAGMENT_DEFAULT_COUNT,
            distance: FRAGMENT_DEFAULT_DISTANCE,
            rotation_degrees: FRAGMENT_DEFAULT_ROTATION,
        }
    }
}

impl FragmentBlurParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            fragments: sanitize_fragment_blur_count(self.fragments),
            distance: sanitize_fragment_blur_distance(self.distance),
            rotation_degrees: sanitize_fragment_blur_rotation(self.rotation_degrees),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().distance < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::FragmentBlur {
            fragments: params.fragments,
            distance: params.distance,
            rotation_degrees: params.rotation_degrees,
        }
    }
}

/// Tiles: tile-size range (2..=200).
pub(crate) const TILE_SIZE_RANGE: std::ops::RangeInclusive<u32> = TILE_MIN_SIZE..=TILE_MAX_SIZE;
/// Tiles: strength range (−20..=20).
pub(crate) const TILE_INTENSITY_RANGE: std::ops::RangeInclusive<f32> =
    TILE_MIN_INTENSITY..=TILE_MAX_INTENSITY;
/// Tiles: angle range (−45..=45).
pub(crate) const TILE_ROTATION_RANGE: std::ops::RangeInclusive<f32> =
    TILE_MIN_ROTATION..=TILE_MAX_ROTATION;
/// Defaults for the tiles dialog.
pub(crate) const TILE_DEFAULT_SIZE: u32 = CORE_TILE_DEFAULT_SIZE;
pub(crate) const TILE_DEFAULT_INTENSITY: f32 = CORE_TILE_DEFAULT_INTENSITY;
pub(crate) const TILE_DEFAULT_ROTATION: f32 = CORE_TILE_DEFAULT_ROTATION;

/// Parameters of the tiles dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TileParams {
    pub(crate) tile_size: u32,
    pub(crate) intensity: f32,
    pub(crate) rotation_degrees: f32,
}

impl Default for TileParams {
    fn default() -> Self {
        Self {
            tile_size: TILE_DEFAULT_SIZE,
            intensity: TILE_DEFAULT_INTENSITY,
            rotation_degrees: TILE_DEFAULT_ROTATION,
        }
    }
}

impl TileParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            tile_size: sanitize_tile_size(self.tile_size),
            intensity: sanitize_tile_intensity(self.intensity),
            rotation_degrees: sanitize_tile_rotation(self.rotation_degrees),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().intensity.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Tile {
            tile_size: params.tile_size,
            intensity: params.intensity,
            rotation_degrees: params.rotation_degrees,
        }
    }
}

/// Color balance: range per axis (−1..=1).
pub(crate) const COLOR_BALANCE_RANGE: std::ops::RangeInclusive<f32> = -1.0..=1.0;

/// Parameters of the color-balance dialog (cyan/red, magenta/green, yellow/blue).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColorBalanceParams {
    pub(crate) cyan_red: f32,
    pub(crate) magenta_green: f32,
    pub(crate) yellow_blue: f32,
}

impl Default for ColorBalanceParams {
    fn default() -> Self {
        Self {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        }
    }
}

fn sanitize_balance(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(*COLOR_BALANCE_RANGE.start(), *COLOR_BALANCE_RANGE.end())
    }
}

impl ColorBalanceParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            cyan_red: sanitize_balance(self.cyan_red),
            magenta_green: sanitize_balance(self.magenta_green),
            yellow_blue: sanitize_balance(self.yellow_blue),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        let params = self.sanitized();
        params.cyan_red.abs() < 1e-6
            && params.magenta_green.abs() < 1e-6
            && params.yellow_blue.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::ColorBalance {
            cyan_red: params.cyan_red,
            magenta_green: params.magenta_green,
            yellow_blue: params.yellow_blue,
        }
    }
}

/// Highlights and shadows: range per slider (−1..=1).
pub(crate) const HIGHLIGHTS_SHADOWS_RANGE: std::ops::RangeInclusive<f32> = -1.0..=1.0;

/// Parameters of the highlights-and-shadows dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HighlightsShadowsParams {
    pub(crate) highlights: f32,
    pub(crate) shadows: f32,
}

impl Default for HighlightsShadowsParams {
    fn default() -> Self {
        Self {
            highlights: 0.0,
            shadows: 0.0,
        }
    }
}

impl HighlightsShadowsParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            highlights: sanitize_balance(self.highlights),
            shadows: sanitize_balance(self.shadows),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        let params = self.sanitized();
        params.highlights.abs() < 1e-6 && params.shadows.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::HighlightsShadows {
            highlights: params.highlights,
            shadows: params.shadows,
        }
    }
}

/// Julia fractal: zoom range (0.1..=8).
pub(crate) const JULIA_ZOOM_RANGE: std::ops::RangeInclusive<f32> =
    FRACTAL_MIN_ZOOM..=FRACTAL_MAX_ZOOM;
/// Julia fractal: angle range (0..=360).
pub(crate) const JULIA_ANGLE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=360.0;
/// Julia fractal: iteration range (16..=256).
pub(crate) const JULIA_ITERATIONS_RANGE: std::ops::RangeInclusive<u32> =
    JULIA_MIN_ITERATIONS..=JULIA_MAX_ITERATIONS;
/// Defaults for the Julia dialog.
pub(crate) const JULIA_DEFAULT_ZOOM: f32 = CORE_FRACTAL_DEFAULT_ZOOM;
pub(crate) const JULIA_DEFAULT_ANGLE: f32 = CORE_JULIA_DEFAULT_ANGLE;
pub(crate) const JULIA_DEFAULT_ITERATIONS: u32 = CORE_JULIA_DEFAULT_ITERATIONS;

/// Parameters of the Julia fractal dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct JuliaFractalParams {
    pub(crate) zoom: f32,
    pub(crate) angle_degrees: f32,
    pub(crate) iterations: u32,
}

impl Default for JuliaFractalParams {
    fn default() -> Self {
        Self {
            zoom: JULIA_DEFAULT_ZOOM,
            angle_degrees: JULIA_DEFAULT_ANGLE,
            iterations: JULIA_DEFAULT_ITERATIONS,
        }
    }
}

impl JuliaFractalParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            zoom: sanitize_fractal_zoom(self.zoom),
            angle_degrees: sanitize_julia_angle(self.angle_degrees),
            iterations: sanitize_julia_iterations(self.iterations),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::JuliaFractal {
            zoom: params.zoom,
            angle_degrees: params.angle_degrees,
            iterations: params.iterations,
        }
    }
}

/// Mandelbrot: zoom range (0.1..=8).
pub(crate) const MANDELBROT_ZOOM_RANGE: std::ops::RangeInclusive<f32> =
    FRACTAL_MIN_ZOOM..=FRACTAL_MAX_ZOOM;
/// Mandelbrot: Mittelpunktbereich je Achse (−2,5..=2,5).
pub(crate) const MANDELBROT_CENTER_RANGE: std::ops::RangeInclusive<f32> =
    MANDELBROT_MIN_CENTER..=MANDELBROT_MAX_CENTER;
/// Defaults for the Mandelbrot dialog.
pub(crate) const MANDELBROT_DEFAULT_ZOOM: f32 = CORE_FRACTAL_DEFAULT_ZOOM;
pub(crate) const MANDELBROT_DEFAULT_CENTER_X: f32 = CORE_MANDELBROT_CENTER_X;
pub(crate) const MANDELBROT_DEFAULT_CENTER_Y: f32 = CORE_MANDELBROT_CENTER_Y;

/// Parameters of the Mandelbrot dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MandelbrotParams {
    pub(crate) zoom: f32,
    pub(crate) center_x: f32,
    pub(crate) center_y: f32,
}

impl Default for MandelbrotParams {
    fn default() -> Self {
        Self {
            zoom: MANDELBROT_DEFAULT_ZOOM,
            center_x: MANDELBROT_DEFAULT_CENTER_X,
            center_y: MANDELBROT_DEFAULT_CENTER_Y,
        }
    }
}

impl MandelbrotParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            zoom: sanitize_fractal_zoom(self.zoom),
            center_x: sanitize_mandelbrot_center_x(self.center_x),
            center_y: sanitize_mandelbrot_center_y(self.center_y),
        }
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Mandelbrot {
            zoom: params.zoom,
            center_x: params.center_x,
            center_y: params.center_y,
        }
    }
}

/// Lens: strength range (−1..=1).
pub(crate) const LENS_AMOUNT_RANGE: std::ops::RangeInclusive<f32> =
    -LENS_AMOUNT_MAX..=LENS_AMOUNT_MAX;
/// Default lens strength.
pub(crate) const LENS_DEFAULT_AMOUNT: f32 = 0.0;

/// Parameters of the lens dialog (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LensParams {
    pub(crate) amount: f32,
}

impl Default for LensParams {
    fn default() -> Self {
        Self {
            amount: LENS_DEFAULT_AMOUNT,
        }
    }
}

impl LensParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_lens_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Lens {
            amount: self.sanitized().amount,
        }
    }
}

/// Dellen: Skalenbereich (4..=256).
pub(crate) const DENTS_SCALE_RANGE: std::ops::RangeInclusive<f32> =
    DENTS_MIN_SCALE..=DENTS_MAX_SCALE;
/// Dellen: Tiefenbereich (0..=32).
pub(crate) const DENTS_DEPTH_RANGE: std::ops::RangeInclusive<f32> = 0.0..=DENTS_MAX_DEPTH;
/// Defaults for the dents dialog.
pub(crate) const DENTS_DEFAULT_SCALE: f32 = CORE_DENTS_DEFAULT_SCALE;
pub(crate) const DENTS_DEFAULT_DEPTH: f32 = CORE_DENTS_DEFAULT_DEPTH;

/// Parameters of the dents dialog (depth 0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DentsParams {
    pub(crate) scale: f32,
    pub(crate) depth: f32,
}

impl Default for DentsParams {
    fn default() -> Self {
        Self {
            scale: DENTS_DEFAULT_SCALE,
            depth: DENTS_DEFAULT_DEPTH,
        }
    }
}

impl DentsParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            scale: sanitize_dents_scale(self.scale),
            depth: sanitize_dents_depth(self.depth),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().depth < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Dents {
            scale: params.scale,
            depth: params.depth,
        }
    }
}

/// Bevel: angle range (0..=360).
pub(crate) const BEVEL_ANGLE_RANGE: std::ops::RangeInclusive<f32> = 0.0..=BEVEL_ANGLE_MAX;
/// Bevel: strength range (0..=2).
pub(crate) const BEVEL_STRENGTH_RANGE: std::ops::RangeInclusive<f32> = 0.0..=BEVEL_STRENGTH_MAX;
/// Default bevel angle.
pub(crate) const BEVEL_DEFAULT_ANGLE: f32 = CORE_BEVEL_DEFAULT_ANGLE;
/// Default bevel strength.
pub(crate) const BEVEL_DEFAULT_STRENGTH: f32 = CORE_BEVEL_DEFAULT_STRENGTH;

/// Parameters of the bevel dialog (strength 0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BevelParams {
    pub(crate) angle_degrees: f32,
    pub(crate) strength: f32,
}

impl Default for BevelParams {
    fn default() -> Self {
        Self {
            angle_degrees: BEVEL_DEFAULT_ANGLE,
            strength: BEVEL_DEFAULT_STRENGTH,
        }
    }
}

impl BevelParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            angle_degrees: sanitize_bevel_angle(self.angle_degrees),
            strength: sanitize_bevel_strength(self.strength),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().strength < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Bevel {
            angle_degrees: params.angle_degrees,
            strength: params.strength,
        }
    }
}

/// Polar inversion: strength range (−4..=4).
pub(crate) const POLAR_INVERSION_AMOUNT_RANGE: std::ops::RangeInclusive<f32> =
    -POLAR_INVERSION_AMOUNT_MAX..=POLAR_INVERSION_AMOUNT_MAX;

/// “Polar inversion” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PolarInversionParams {
    pub(crate) amount: f32,
}

impl Default for PolarInversionParams {
    fn default() -> Self {
        Self { amount: 0.0 }
    }
}

impl PolarInversionParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_polar_inversion_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount.abs() < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::PolarInversion {
            amount: self.sanitized().amount,
        }
    }
}

/// Soften: strength range (0..=1).
pub(crate) const SOFTEN_AMOUNT_RANGE: std::ops::RangeInclusive<f32> = 0.0..=SOFTEN_AMOUNT_MAX;

/// “Soften” parameters (0 = neutral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SoftenParams {
    pub(crate) amount: f32,
}

impl Default for SoftenParams {
    fn default() -> Self {
        Self { amount: 0.0 }
    }
}

impl SoftenParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_soften_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Soften {
            amount: self.sanitized().amount,
        }
    }
}

/// Reduce noise: radius range (1..=5).
pub(crate) const REDUCE_NOISE_RADIUS_RANGE: std::ops::RangeInclusive<u32> =
    REDUCE_NOISE_MIN_RADIUS..=REDUCE_NOISE_MAX_RADIUS;
/// Reduce noise: strength range (0..=1).
pub(crate) const REDUCE_NOISE_STRENGTH_RANGE: std::ops::RangeInclusive<f32> =
    0.0..=REDUCE_NOISE_STRENGTH_MAX;
/// Defaults for the reduce-noise dialog.
pub(crate) const REDUCE_NOISE_DEFAULT_RADIUS: u32 = CORE_REDUCE_NOISE_DEFAULT_RADIUS;
pub(crate) const REDUCE_NOISE_DEFAULT_STRENGTH: f32 = CORE_REDUCE_NOISE_DEFAULT_STRENGTH;

/// Parameters of the “Reduce noise” dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReduceNoiseParams {
    pub(crate) radius: u32,
    pub(crate) strength: f32,
}

impl Default for ReduceNoiseParams {
    fn default() -> Self {
        Self {
            radius: REDUCE_NOISE_DEFAULT_RADIUS,
            strength: REDUCE_NOISE_DEFAULT_STRENGTH,
        }
    }
}

impl ReduceNoiseParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            radius: sanitize_reduce_noise_radius(self.radius),
            strength: sanitize_reduce_noise_strength(self.strength),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().strength < 1e-6
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::ReduceNoise {
            radius: params.radius,
            strength: params.strength,
        }
    }
}

/// Solarize threshold. `1` leaves the image unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SolarizeParams {
    pub(crate) threshold: f32,
}

impl Default for SolarizeParams {
    fn default() -> Self {
        Self {
            threshold: SOLARIZE_DEFAULT_THRESHOLD,
        }
    }
}

impl SolarizeParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            threshold: sanitize_solarize_threshold(self.threshold),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().threshold >= 1.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Solarize {
            threshold: self.sanitized().threshold,
        }
    }
}

/// Glow amount. `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VibranceParams {
    pub(crate) amount: f32,
}

impl Default for VibranceParams {
    fn default() -> Self {
        Self {
            amount: VIBRANCE_DEFAULT_AMOUNT,
        }
    }
}

impl VibranceParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: sanitize_vibrance_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount == 0.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Vibrance {
            amount: self.sanitized().amount,
        }
    }
}

/// Colorize. `amount == 0` keeps the source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColorizeParams {
    pub(crate) hue: f32,
    pub(crate) saturation: f32,
    pub(crate) amount: f32,
}

impl Default for ColorizeParams {
    fn default() -> Self {
        Self {
            hue: COLORIZE_DEFAULT_HUE,
            saturation: COLORIZE_DEFAULT_SATURATION,
            amount: COLORIZE_DEFAULT_AMOUNT,
        }
    }
}

impl ColorizeParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            hue: sanitize_colorize_hue(self.hue),
            saturation: sanitize_colorize_saturation(self.saturation),
            amount: sanitize_colorize_amount(self.amount),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount == 0.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Colorize {
            hue: params.hue,
            saturation: params.saturation,
            amount: params.amount,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GradientMapParams {
    pub(crate) positions: [u8; 4],
    pub(crate) colors: [Rgba8; 4],
    pub(crate) amount: f32,
}

impl Default for GradientMapParams {
    fn default() -> Self {
        Self {
            positions: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
            colors: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
            amount: 1.0,
        }
    }
}

impl GradientMapParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            positions: vpaint_core::recolor_effects::sanitize_gradient_positions(self.positions),
            colors: self.colors.map(|color| color.with_alpha(255)),
            amount: if self.amount.is_finite() {
                self.amount.clamp(0.0, 1.0)
            } else {
                1.0
            },
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        vpaint_core::effects::blend_amount_byte(self.sanitized().amount) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::GradientMap {
            positions: params.positions,
            colors: params.colors,
            amount: params.amount,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OklchTintParams {
    pub(crate) hue: f32,
    pub(crate) chroma: f32,
    pub(crate) neutral_threshold: f32,
    pub(crate) strength: f32,
    pub(crate) neutrals_only: bool,
}

impl Default for OklchTintParams {
    fn default() -> Self {
        Self {
            hue: vpaint_core::recolor_effects::OKLCH_DEFAULT_HUE,
            chroma: vpaint_core::recolor_effects::OKLCH_DEFAULT_CHROMA,
            neutral_threshold: vpaint_core::recolor_effects::OKLCH_DEFAULT_NEUTRAL_THRESHOLD,
            strength: vpaint_core::recolor_effects::OKLCH_DEFAULT_STRENGTH,
            neutrals_only: false,
        }
    }
}

impl OklchTintParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            hue: vpaint_core::recolor_effects::sanitize_oklch_hue(self.hue),
            chroma: vpaint_core::recolor_effects::sanitize_oklch_chroma(self.chroma),
            neutral_threshold: vpaint_core::recolor_effects::sanitize_oklch_neutral_threshold(
                self.neutral_threshold,
            ),
            strength: vpaint_core::recolor_effects::sanitize_oklch_strength(self.strength),
            neutrals_only: self.neutrals_only,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().strength == 0.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::OklchTint {
            hue: params.hue,
            chroma: params.chroma,
            neutral_threshold: params.neutral_threshold,
            strength: params.strength,
            neutrals_only: params.neutrals_only,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaletteMapParams {
    pub(crate) colors: [Rgba8; 6],
    pub(crate) softness: f32,
    pub(crate) strength: f32,
    pub(crate) preserve_luminance: bool,
}

impl Default for PaletteMapParams {
    fn default() -> Self {
        Self {
            colors: vpaint_core::recolor_effects::PALETTE_MAP_DEFAULT_COLORS,
            softness: 0.25,
            strength: 1.0,
            preserve_luminance: true,
        }
    }
}

impl PaletteMapParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::PaletteMap {
            colors: self.colors.map(|color| color.with_alpha(255)),
            softness: if self.softness.is_finite() {
                self.softness.clamp(0.0, 1.0)
            } else {
                0.25
            },
            strength: vpaint_core::recolor_effects::sanitize_oklch_strength(self.strength),
            preserve_luminance: self.preserve_luminance,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColorTransferParams {
    pub(crate) reference_path: String,
    pub(crate) moments: Option<[f32; 6]>,
    pub(crate) preserve_luminance: bool,
    pub(crate) strength: f32,
    pub(crate) error: Option<String>,
}

impl Default for ColorTransferParams {
    fn default() -> Self {
        Self {
            reference_path: String::new(),
            moments: None,
            preserve_luminance: true,
            strength: 1.0,
            error: None,
        }
    }
}

impl ColorTransferParams {
    pub(crate) fn into_spec(&self) -> EffectSpec {
        EffectSpec::ColorTransfer {
            moments: self.moments.unwrap_or([0.5, 0.0, 0.0, 1.0, 1.0, 1.0]),
            preserve_luminance: self.preserve_luminance,
            strength: if self.moments.is_some() {
                self.strength
            } else {
                0.0
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HistogramMatchParams {
    pub(crate) reference_path: String,
    pub(crate) quantiles: Option<[[u8; vpaint_core::recolor_effects::REFERENCE_QUANTILE_COUNT]; 3]>,
    pub(crate) preserve_luminance: bool,
    pub(crate) strength: f32,
    pub(crate) error: Option<String>,
}

impl Default for HistogramMatchParams {
    fn default() -> Self {
        Self {
            reference_path: String::new(),
            quantiles: None,
            preserve_luminance: false,
            strength: 1.0,
            error: None,
        }
    }
}

impl HistogramMatchParams {
    pub(crate) fn into_spec(&self) -> EffectSpec {
        EffectSpec::HistogramMatch {
            target_quantiles: self
                .quantiles
                .unwrap_or(vpaint_core::recolor_effects::IDENTITY_QUANTILES),
            preserve_luminance: self.preserve_luminance,
            strength: if self.quantiles.is_some() {
                self.strength
            } else {
                0.0
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CubeLutParams {
    pub(crate) path: String,
    pub(crate) lut: Option<vpaint_core::cube_lut::ParsedCubeLut>,
    pub(crate) strength: f32,
    pub(crate) error: Option<String>,
}

impl Default for CubeLutParams {
    fn default() -> Self {
        Self {
            path: String::new(),
            lut: None,
            strength: 1.0,
            error: None,
        }
    }
}

impl CubeLutParams {
    pub(crate) fn into_spec(&self) -> EffectSpec {
        let lut = self
            .lut
            .unwrap_or_else(|| vpaint_core::identity_cube_lut(2));
        EffectSpec::CubeLut {
            size: lut.size,
            table: lut.table,
            domain_min: lut.domain_min,
            domain_max: lut.domain_max,
            strength: if self.lut.is_some() {
                self.strength
            } else {
                0.0
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SelectiveChromaParams {
    pub(crate) source_hue: f32,
    pub(crate) hue_width: f32,
    pub(crate) target_hue: f32,
    pub(crate) chroma_scale: f32,
    pub(crate) neutral_threshold: f32,
    pub(crate) strength: f32,
}

impl Default for SelectiveChromaParams {
    fn default() -> Self {
        Self {
            source_hue: 0.0,
            hue_width: 40.0,
            target_hue: 180.0,
            chroma_scale: 1.0,
            neutral_threshold: 0.02,
            strength: 1.0,
        }
    }
}

impl SelectiveChromaParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::SelectiveChroma {
            source_hue: self.source_hue,
            hue_width: self.hue_width,
            target_hue: self.target_hue,
            chroma_scale: self.chroma_scale,
            neutral_threshold: self.neutral_threshold,
            strength: self.strength,
        }
    }
}

/// Scanlines. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScanlinesParams {
    pub(crate) spacing: u32,
    pub(crate) strength: f32,
}

impl Default for ScanlinesParams {
    fn default() -> Self {
        Self {
            spacing: SCANLINE_DEFAULT_SPACING,
            strength: SCANLINE_DEFAULT_STRENGTH,
        }
    }
}

impl ScanlinesParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            spacing: sanitize_scanline_spacing(self.spacing),
            strength: sanitize_scanline_strength(self.strength),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().strength <= 0.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Scanlines {
            spacing: params.spacing,
            strength: params.strength,
        }
    }
}

/// Chromatic aberration in pixels. `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChromaticParams {
    pub(crate) offset: f32,
}

impl Default for ChromaticParams {
    fn default() -> Self {
        Self {
            offset: CHROMATIC_DEFAULT_OFFSET,
        }
    }
}

impl ChromaticParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            offset: sanitize_chromatic_offset(self.offset),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().offset == 0.0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::ChromaticAberration {
            offset: self.sanitized().offset,
        }
    }
}

/// Frosted glass. Radius `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrostedParams {
    pub(crate) radius: u32,
    pub(crate) seed: u32,
}

impl Default for FrostedParams {
    fn default() -> Self {
        Self {
            radius: FROSTED_DEFAULT_RADIUS,
            seed: FROSTED_DEFAULT_SEED,
        }
    }
}

impl FrostedParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            radius: sanitize_frosted_radius(self.radius),
            seed: self.seed,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().radius == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::FrostedGlass {
            radius: params.radius,
            seed: params.seed,
        }
    }
}

/// Wave. Amplitude `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WaveParams {
    pub(crate) wavelength: u32,
    pub(crate) amplitude: u32,
}

impl Default for WaveParams {
    fn default() -> Self {
        Self {
            wavelength: WAVE_DEFAULT_WAVELENGTH,
            amplitude: WAVE_DEFAULT_AMPLITUDE,
        }
    }
}

impl WaveParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            wavelength: sanitize_wave_wavelength(self.wavelength),
            amplitude: sanitize_wave_amplitude(self.amplitude),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amplitude == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Wave {
            wavelength: params.wavelength,
            amplitude: params.amplitude,
        }
    }
}

/// Kaleidoscope. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KaleidoscopeParams {
    pub(crate) tile: u32,
    pub(crate) amount: f32,
}

impl Default for KaleidoscopeParams {
    fn default() -> Self {
        Self {
            tile: KALEIDO_DEFAULT_TILE,
            amount: KALEIDO_DEFAULT_AMOUNT,
        }
    }
}

impl KaleidoscopeParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            tile: sanitize_kaleido_tile(self.tile),
            amount: self.amount.clamp(0.0, 1.0),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.sanitized().amount) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Kaleidoscope {
            tile: params.tile,
            amount: params.amount,
        }
    }
}

/// Halftone dots. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HalftoneParams {
    pub(crate) cell: u32,
    pub(crate) strength: f32,
}

impl Default for HalftoneParams {
    fn default() -> Self {
        Self {
            cell: HALFTONE_DEFAULT_CELL,
            strength: HALFTONE_DEFAULT_STRENGTH,
        }
    }
}

impl HalftoneParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            cell: sanitize_halftone_cell(self.cell),
            strength: self.strength.clamp(0.0, 1.0),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.sanitized().strength) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Halftone {
            cell: params.cell,
            strength: params.strength,
        }
    }
}

/// Duotone. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DuotoneParams {
    pub(crate) shadow_r: u8,
    pub(crate) shadow_g: u8,
    pub(crate) shadow_b: u8,
    pub(crate) highlight_r: u8,
    pub(crate) highlight_g: u8,
    pub(crate) highlight_b: u8,
    pub(crate) amount: f32,
}

impl Default for DuotoneParams {
    fn default() -> Self {
        Self {
            shadow_r: 0,
            shadow_g: 0,
            shadow_b: 0,
            highlight_r: 255,
            highlight_g: 96,
            highlight_b: 0,
            amount: DUOTONE_DEFAULT_AMOUNT,
        }
    }
}

impl DuotoneParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: self.amount.clamp(0.0, 1.0),
            ..self
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.sanitized().amount) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Duotone {
            shadow_r: params.shadow_r,
            shadow_g: params.shadow_g,
            shadow_b: params.shadow_b,
            highlight_r: params.highlight_r,
            highlight_g: params.highlight_g,
            highlight_b: params.highlight_b,
            amount: params.amount,
        }
    }
}

/// Band shift. Offset `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SliceParams {
    pub(crate) band: u32,
    pub(crate) amount: u32,
    pub(crate) seed: u32,
}

impl Default for SliceParams {
    fn default() -> Self {
        Self {
            band: SLICE_DEFAULT_BAND,
            amount: SLICE_DEFAULT_AMOUNT,
            seed: SLICE_DEFAULT_SEED,
        }
    }
}

impl SliceParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            band: sanitize_slice_band(self.band),
            amount: sanitize_slice_amount(self.amount),
            seed: self.seed,
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().amount == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Slice {
            band: params.band,
            amount: params.amount,
            seed: params.seed,
        }
    }
}

/// Warmth. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThermalParams {
    pub(crate) amount: f32,
}

impl Default for ThermalParams {
    fn default() -> Self {
        Self {
            amount: THERMAL_DEFAULT_AMOUNT,
        }
    }
}

impl ThermalParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            amount: self.amount.clamp(0.0, 1.0),
        }
    }

    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.sanitized().amount) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Thermal {
            amount: self.sanitized().amount,
        }
    }
}

/// Mirror. Axis 0 is horizontal, anything else is vertical. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MirrorParams {
    pub(crate) axis: u32,
    pub(crate) amount: f32,
}

impl Default for MirrorParams {
    fn default() -> Self {
        Self {
            axis: 0,
            amount: MIRROR_DEFAULT_AMOUNT,
        }
    }
}

impl MirrorParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Mirror {
            axis: self.axis,
            amount: self.amount.clamp(0.0, 1.0),
        }
    }
}

/// Offset with wrap. `0/0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OffsetParams {
    pub(crate) dx: i32,
    pub(crate) dy: i32,
}

impl Default for OffsetParams {
    fn default() -> Self {
        Self {
            dx: OFFSET_DEFAULT,
            dy: 0,
        }
    }
}

impl OffsetParams {
    pub(crate) fn is_noop(&self) -> bool {
        self.dx == 0 && self.dy == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Offset {
            dx: self.dx.clamp(-OFFSET_MAX, OFFSET_MAX),
            dy: self.dy.clamp(-OFFSET_MAX, OFFSET_MAX),
        }
    }
}

/// Shear. `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShearParams {
    pub(crate) amount: i32,
}

impl Default for ShearParams {
    fn default() -> Self {
        Self {
            amount: SHEAR_DEFAULT,
        }
    }
}

impl ShearParams {
    pub(crate) fn is_noop(&self) -> bool {
        self.amount == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Shear {
            amount: self.amount.clamp(-SHEAR_MAX, SHEAR_MAX),
        }
    }
}

/// Ring wave. Amplitude `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RippleParams {
    pub(crate) wavelength: u32,
    pub(crate) amplitude: u32,
}

impl Default for RippleParams {
    fn default() -> Self {
        Self {
            wavelength: RIPPLE_DEFAULT_WAVELENGTH,
            amplitude: RIPPLE_DEFAULT_AMPLITUDE,
        }
    }
}

impl RippleParams {
    pub(crate) fn is_noop(&self) -> bool {
        self.amplitude == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Ripple {
            wavelength: self
                .wavelength
                .clamp(RIPPLE_MIN_WAVELENGTH, RIPPLE_MAX_WAVELENGTH),
            amplitude: self.amplitude.min(RIPPLE_MAX_AMPLITUDE),
        }
    }
}

/// Ordered dither. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BayerParams {
    pub(crate) levels: u32,
    pub(crate) amount: f32,
}

impl Default for BayerParams {
    fn default() -> Self {
        Self {
            levels: BAYER_DEFAULT_LEVELS,
            amount: BAYER_DEFAULT_AMOUNT,
        }
    }
}

impl BayerParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Bayer {
            levels: self.levels.clamp(BAYER_MIN_LEVELS, BAYER_MAX_LEVELS),
            amount: self.amount.clamp(0.0, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AtkinsonParams {
    pub(crate) threshold: f32,
    pub(crate) amount: f32,
    pub(crate) color: bool,
}
impl Default for AtkinsonParams {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            amount: 1.0,
            color: false,
        }
    }
}
impl AtkinsonParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Atkinson {
            threshold: self.threshold.clamp(0.0, 1.0),
            amount: self.amount.clamp(0.0, 1.0),
            color: self.color,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FloydSteinbergParams {
    pub(crate) threshold: f32,
    pub(crate) amount: f32,
    pub(crate) color: bool,
}
impl Default for FloydSteinbergParams {
    fn default() -> Self {
        Self {
            threshold: 0.5,
            amount: 1.0,
            color: false,
        }
    }
}
impl FloydSteinbergParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::FloydSteinberg {
            threshold: self.threshold.clamp(0.0, 1.0),
            amount: self.amount.clamp(0.0, 1.0),
            color: self.color,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PaletteDitherParams {
    pub(crate) kernel: u32,
    pub(crate) amount: f32,
    pub(crate) palette: u32,
}
impl Default for PaletteDitherParams {
    fn default() -> Self {
        Self {
            kernel: 0,
            amount: 1.0,
            palette: 0,
        }
    }
}
impl PaletteDitherParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::PaletteDither {
            kernel: self.kernel.min(1),
            amount: self.amount.clamp(0.0, 1.0),
            palette: self.palette.min(1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlueNoiseParams {
    pub(crate) levels: u32,
    pub(crate) amount: f32,
    pub(crate) color: bool,
}
impl Default for BlueNoiseParams {
    fn default() -> Self {
        Self {
            levels: 2,
            amount: 1.0,
            color: false,
        }
    }
}
impl BlueNoiseParams {
    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::BlueNoise {
            levels: self.levels.clamp(2, 4),
            amount: self.amount.clamp(0.0, 1.0),
            color: self.color,
        }
    }
}

/// Block shift. Offset `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlockShiftParams {
    pub(crate) cell: u32,
    pub(crate) amount: u32,
    pub(crate) seed: u32,
}

impl Default for BlockShiftParams {
    fn default() -> Self {
        Self {
            cell: BLOCK_DEFAULT_CELL,
            amount: BLOCK_DEFAULT_AMOUNT,
            seed: BLOCK_DEFAULT_SEED,
        }
    }
}

impl BlockShiftParams {
    pub(crate) fn is_noop(&self) -> bool {
        self.amount == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::BlockShift {
            cell: self.cell.clamp(BLOCK_MIN_CELL, BLOCK_MAX_CELL),
            amount: self.amount.min(BLOCK_MAX_AMOUNT),
            seed: self.seed,
        }
    }
}

/// Split tone. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SplitToneParams {
    pub(crate) shadow_r: u8,
    pub(crate) shadow_g: u8,
    pub(crate) shadow_b: u8,
    pub(crate) highlight_r: u8,
    pub(crate) highlight_g: u8,
    pub(crate) highlight_b: u8,
    pub(crate) amount: f32,
}

impl Default for SplitToneParams {
    fn default() -> Self {
        Self {
            shadow_r: 20,
            shadow_g: 40,
            shadow_b: 90,
            highlight_r: 255,
            highlight_g: 210,
            highlight_b: 140,
            amount: SPLIT_TONE_DEFAULT_AMOUNT,
        }
    }
}

impl SplitToneParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let amount = self.amount.clamp(0.0, 1.0);
        EffectSpec::SplitTone {
            shadow_r: self.shadow_r,
            shadow_g: self.shadow_g,
            shadow_b: self.shadow_b,
            highlight_r: self.highlight_r,
            highlight_g: self.highlight_g,
            highlight_b: self.highlight_b,
            amount,
        }
    }
}

/// Bleach. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BleachParams {
    pub(crate) amount: f32,
}

impl Default for BleachParams {
    fn default() -> Self {
        Self {
            amount: BLEACH_DEFAULT_AMOUNT,
        }
    }
}

impl BleachParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::BleachBypass {
            amount: self.amount.clamp(0.0, 1.0),
        }
    }
}

/// Cyanotype. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CyanotypeParams {
    pub(crate) amount: f32,
}

impl Default for CyanotypeParams {
    fn default() -> Self {
        Self {
            amount: CYANOTYPE_DEFAULT_AMOUNT,
        }
    }
}

impl CyanotypeParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Cyanotype {
            amount: self.amount.clamp(0.0, 1.0),
        }
    }
}

/// Night vision. Strength `0` is the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NightParams {
    pub(crate) amount: f32,
}

impl Default for NightParams {
    fn default() -> Self {
        Self {
            amount: NIGHT_DEFAULT_AMOUNT,
        }
    }
}

impl NightParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.amount.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::NightVision {
            amount: self.amount.clamp(0.0, 1.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NeonfyParams {
    pub(crate) strength: f32,
    pub(crate) whiteness: f32,
    pub(crate) neonization: f32,
    pub(crate) cool_tint: f32,
    pub(crate) glow: f32,
}

impl Default for NeonfyParams {
    fn default() -> Self {
        Self {
            strength: NEONFY_DEFAULT_STRENGTH,
            whiteness: NEONFY_DEFAULT_WHITENESS,
            neonization: NEONFY_DEFAULT_NEONIZATION,
            cool_tint: NEONFY_DEFAULT_COOL_TINT,
            glow: NEONFY_DEFAULT_GLOW,
        }
    }
}

impl NeonfyParams {
    pub(crate) fn is_noop(&self) -> bool {
        blend_amount_byte(self.strength.clamp(0.0, 1.0)) == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        EffectSpec::Neonfy {
            strength: self.strength.clamp(0.0, 1.0),
            whiteness: self.whiteness.clamp(0.0, 1.0),
            neonization: self.neonization.clamp(0.0, NEONFY_EXTENDED_MAX),
            cool_tint: self.cool_tint.clamp(0.0, 1.0),
            glow: self.glow.clamp(0.0, NEONFY_EXTENDED_MAX),
        }
    }
}

/// Outline width range (1..=64).
pub(crate) const OUTLINE_WIDTH_RANGE: std::ops::RangeInclusive<u32> =
    OUTLINE_MIN_WIDTH..=OUTLINE_MAX_WIDTH;
/// Default outline width.
pub(crate) const OUTLINE_DEFAULT_WIDTH: u32 = CORE_OUTLINE_DEFAULT_WIDTH;

/// Parameters of the outline dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OutlineParams {
    pub(crate) width: u32,
    pub(crate) color: Rgba8,
}

impl Default for OutlineParams {
    fn default() -> Self {
        Self {
            width: OUTLINE_DEFAULT_WIDTH,
            color: Rgba8::BLACK,
        }
    }
}

impl OutlineParams {
    pub(crate) fn sanitized(self) -> Self {
        Self {
            width: sanitize_outline_width(self.width),
            color: self.color,
        }
    }

    /// `true` when the outline is invisible (color with alpha 0).
    pub(crate) fn is_noop(&self) -> bool {
        self.sanitized().color.a == 0
    }

    pub(crate) fn into_spec(self) -> EffectSpec {
        let params = self.sanitized();
        EffectSpec::Outline {
            width: params.width,
            color: params.color,
        }
    }
}

/// Masked apply: outside the selection `base` is kept, inside
/// coverage blends between `base` and `effected`.
///
/// Returns `None` for mismatched sizes (nothing may be applied
/// then), instead of entering the core function with inconsistent buffers.
pub(crate) fn compose_masked_effect(
    base: &Surface,
    effected: &Surface,
    selection: Option<&Selection>,
) -> Option<Surface> {
    if base.width() != effected.width() || base.height() != effected.height() {
        return None;
    }
    Some(apply_masked(base, effected, selection))
}

/// `true` when the effect is guaranteed not to change the image.
///
/// For blur, a radius `< 0.5` also counts besides the core `is_identity`:
/// the kernel radius is rounded, so `round(radius) == 0` is byte-exact
/// identity and must not record an undo step.
pub(crate) fn effect_is_noop(spec: &EffectSpec) -> bool {
    match spec {
        EffectSpec::GaussianBlur { radius } => *radius < 0.5,
        EffectSpec::Curves { points } => *points == CURVES_IDENTITY,
        EffectSpec::Glow { radius, intensity } => *radius < 0.5 || *intensity <= 0.0,
        EffectSpec::MotionBlur { distance, .. } => *distance < 0.5,
        EffectSpec::HueSaturation {
            hue,
            saturation,
            lightness,
        } => *hue == 0.0 && *saturation == 0.0 && *lightness == 0.0,
        EffectSpec::Exposure { amount } => amount.abs() < 1e-6,
        EffectSpec::TemperatureTint { temperature, tint } => {
            temperature.abs() < 1e-6 && tint.abs() < 1e-6
        }
        EffectSpec::Desaturate { amount } => *amount < 1e-6,
        EffectSpec::Vignette { amount, .. } => *amount < 1e-6,
        EffectSpec::InkSketch { strength } => *strength <= 0.0,
        EffectSpec::DropShadow { opacity, color, .. } => *opacity < 1e-6 || color.a == 0,
        EffectSpec::Outline { color, .. } => color.a == 0,
        EffectSpec::RadialBlur { angle_degrees } => *angle_degrees < 1e-6,
        EffectSpec::ZoomBlur { amount } => *amount < 1e-6,
        EffectSpec::Bulge { amount } => amount.abs() < 1e-6,
        EffectSpec::Twist { angle_degrees } => angle_degrees.abs() < 1e-6,
        EffectSpec::RedEyeRemoval { amount } => *amount < 1e-6,
        EffectSpec::Lens { amount } => amount.abs() < 1e-6,
        EffectSpec::Dents { depth, .. } => *depth < 1e-6,
        EffectSpec::Bevel { strength, .. } => *strength < 1e-6,
        EffectSpec::PolarInversion { amount } => amount.abs() < 1e-6,
        EffectSpec::Soften { amount } => *amount < 1e-6,
        EffectSpec::ReduceNoise { strength, .. } => *strength < 1e-6,
        EffectSpec::FragmentBlur { distance, .. } => *distance < 1e-6,
        EffectSpec::Tile { intensity, .. } => intensity.abs() < 1e-6,
        other => other.is_identity(),
    }
}

impl EditorApp {
    /// Applies `spec` to the active layer.
    ///
    /// Flow: clone the input (the snapshot stays untouched), try the GPU effect via
    /// [`crate::gpu::GpuBridge::apply_effect`], otherwise or on error use the
    /// CPU reference, mask with the current selection, THEN
    /// `record_before` and replace the layer.
    /// Computes the masked effect result for a surface (GPU first,
    /// CPU fallback). `None` on a size mismatch.
    pub(crate) fn compute_effect_surface_for(
        &mut self,
        base: &Surface,
        spec: &EffectSpec,
        selection: Option<&Selection>,
    ) -> Option<(Surface, Option<String>)> {
        let gpu_result = if spec.runs_on_cpu_only() {
            None
        } else {
            self.gpu.apply_effect(base, spec)
        };
        let (effected, gpu_error) = match gpu_result {
            Some(Ok(surface)) => (surface, None),
            Some(Err(message)) => (cpu_apply_effect(base, spec), Some(message)),
            None => (cpu_apply_effect(base, spec), None),
        };
        compose_masked_effect(base, &effected, selection).map(|result| (result, gpu_error))
    }

    pub(crate) fn apply_effect_to_active_layer(&mut self, spec: EffectSpec) {
        // Drop a running live preview first: restore the base
        // so exactly one history step is created from the real starting state.
        self.discard_live_effect_preview();
        if !effect_is_noop(&spec) {
            self.last_effect = Some(spec);
        }
        if self.doc.active_layer().is_group() {
            self.status =
                "Effect: active selection is a group — effects only work on bitmap layers."
                    .to_owned();
            return;
        }
        let spec = spec.sanitized();
        if effect_is_noop(&spec) {
            self.status = format!(
                "Effect \"{}\": neutral parameters, no change.",
                spec.label()
            );
            self.error = None;
            return;
        }
        let base = self.doc.active_layer().surface.clone();
        let selection = self.doc.selection().cloned();

        let gpu_result = if spec.runs_on_cpu_only() {
            None
        } else {
            self.gpu.apply_effect(&base, &spec)
        };
        let (effected, gpu_error) = match gpu_result {
            Some(Ok(surface)) => (surface, None),
            Some(Err(message)) => (cpu_apply_effect(&base, &spec), Some(message)),
            None => (cpu_apply_effect(&base, &spec), None),
        };

        let Some(result) = compose_masked_effect(&base, &effected, selection.as_ref()) else {
            self.error = Some("Effect aborted: result size differs from the layer.".to_owned());
            return;
        };

        // No pixel change (for example auto-level on an already stretched layer):
        // do not create an empty history step.
        if result == base {
            self.error = gpu_error.map(|message| format!("{message} (used CPU fallback)"));
            self.status = format!("Effect \"{}\": no change.", spec.label());
            return;
        }

        self.record_before_labeled(crate::app::effect_history_label(&spec));
        self.doc.active_layer_mut().surface = result;
        self.dirty = true;
        self.gpu_dirty = true;
        match gpu_error {
            Some(message) => {
                self.error = Some(format!("{message} (used CPU fallback)"));
            }
            None => self.error = None,
        }
        self.status = format!(
            "Effect \"{}\" applied to layer {}{}",
            spec.label(),
            self.doc.active_index() + 1,
            if selection.is_some() {
                " (maskiert)"
            } else {
                ""
            }
        );
    }

    pub(crate) fn open_brightness_contrast_dialog(&mut self) {
        self.effect_params = BrightnessContrastParams::default();
        self.show_brightness_contrast = true;
    }

    pub(crate) fn open_blur_dialog(&mut self) {
        self.blur_params = BlurParams::default();
        self.show_blur_dialog = true;
    }

    pub(crate) fn open_levels_dialog(&mut self) {
        self.levels_params = LevelsParams::default();
        self.show_levels_dialog = true;
    }

    pub(crate) fn open_posterize_dialog(&mut self) {
        self.posterize_params = PosterizeParams::default();
        self.show_posterize_dialog = true;
    }

    pub(crate) fn open_pixelate_dialog(&mut self) {
        self.pixelate_params = PixelateParams::default();
        self.show_pixelate_dialog = true;
    }

    pub(crate) fn open_edge_detect_dialog(&mut self) {
        self.edge_detect_params = EdgeDetectParams::default();
        self.show_edge_detect_dialog = true;
    }

    pub(crate) fn open_threshold_dialog(&mut self) {
        self.threshold_params = ThresholdParams::default();
        self.show_threshold_dialog = true;
    }

    pub(crate) fn open_noise_dialog(&mut self) {
        self.noise_params = NoiseParams::default();
        self.show_noise_dialog = true;
    }

    pub(crate) fn open_sharpen_dialog(&mut self) {
        self.sharpen_params = SharpenParams::default();
        self.show_sharpen_dialog = true;
    }

    pub(crate) fn open_emboss_dialog(&mut self) {
        self.emboss_params = EmbossParams::default();
        self.show_emboss_dialog = true;
    }

    pub(crate) fn open_curves_dialog(&mut self) {
        self.curves_params = CurvesParams::default();
        self.curves_drag = None;
        self.show_curves_dialog = true;
    }

    pub(crate) fn open_glow_dialog(&mut self) {
        self.glow_params = GlowParams::default();
        self.show_glow_dialog = true;
    }

    pub(crate) fn open_oil_paint_dialog(&mut self) {
        self.oil_paint_params = OilPaintParams::default();
        self.show_oil_paint_dialog = true;
    }

    pub(crate) fn open_motion_blur_dialog(&mut self) {
        self.motion_blur_params = MotionBlurParams::default();
        self.show_motion_blur_dialog = true;
    }

    pub(crate) fn open_pencil_sketch_dialog(&mut self) {
        self.pencil_sketch_params = PencilSketchParams::default();
        self.show_pencil_sketch_dialog = true;
    }

    pub(crate) fn open_hue_saturation_dialog(&mut self) {
        self.hue_saturation_params = HueSaturationParams::default();
        self.show_hue_saturation_dialog = true;
    }

    pub(crate) fn open_exposure_dialog(&mut self) {
        self.exposure_params = ExposureParams::default();
        self.show_exposure_dialog = true;
    }

    pub(crate) fn open_temperature_tint_dialog(&mut self) {
        self.temperature_tint_params = TemperatureTintParams::default();
        self.show_temperature_tint_dialog = true;
    }

    pub(crate) fn open_desaturate_dialog(&mut self) {
        self.desaturate_params = DesaturateParams::default();
        self.show_desaturate_dialog = true;
    }

    pub(crate) fn open_vignette_dialog(&mut self) {
        self.vignette_params = VignetteParams::default();
        self.show_vignette_dialog = true;
    }

    pub(crate) fn open_ink_sketch_dialog(&mut self) {
        self.ink_sketch_params = InkSketchParams::default();
        self.show_ink_sketch_dialog = true;
    }

    pub(crate) fn open_clouds_dialog(&mut self) {
        self.clouds_params = CloudsParams::default();
        self.show_clouds_dialog = true;
    }

    pub(crate) fn open_drop_shadow_dialog(&mut self) {
        self.drop_shadow_params = DropShadowParams::default();
        self.show_drop_shadow_dialog = true;
    }

    pub(crate) fn open_outline_dialog(&mut self) {
        self.outline_params = OutlineParams::default();
        self.show_outline_dialog = true;
    }

    pub(crate) fn open_radial_blur_dialog(&mut self) {
        self.radial_blur_params = RadialBlurParams::default();
        self.show_radial_blur_dialog = true;
    }

    pub(crate) fn open_zoom_blur_dialog(&mut self) {
        self.zoom_blur_params = ZoomBlurParams::default();
        self.show_zoom_blur_dialog = true;
    }

    pub(crate) fn open_bulge_dialog(&mut self) {
        self.bulge_params = BulgeParams::default();
        self.show_bulge_dialog = true;
    }

    pub(crate) fn open_twist_dialog(&mut self) {
        self.twist_params = TwistParams::default();
        self.show_twist_dialog = true;
    }

    pub(crate) fn open_black_and_white_dialog(&mut self) {
        self.black_and_white_params = BlackAndWhiteParams::default();
        self.show_black_and_white_dialog = true;
    }

    pub(crate) fn open_median_dialog(&mut self) {
        self.median_params = MedianBlurParams::default();
        self.show_median_dialog = true;
    }

    pub(crate) fn open_surface_blur_dialog(&mut self) {
        self.surface_blur_params = SurfaceBlurParams::default();
        self.show_surface_blur_dialog = true;
    }

    pub(crate) fn open_red_eye_dialog(&mut self) {
        self.red_eye_params = RedEyeParams::default();
        self.show_red_eye_dialog = true;
    }

    pub(crate) fn open_fragment_blur_dialog(&mut self) {
        self.fragment_blur_params = FragmentBlurParams::default();
        self.show_fragment_blur_dialog = true;
    }

    pub(crate) fn open_tile_dialog(&mut self) {
        self.tile_params = TileParams::default();
        self.show_tile_dialog = true;
    }

    pub(crate) fn open_color_balance_dialog(&mut self) {
        self.color_balance_params = ColorBalanceParams::default();
        self.show_color_balance_dialog = true;
    }

    pub(crate) fn open_highlights_shadows_dialog(&mut self) {
        self.highlights_shadows_params = HighlightsShadowsParams::default();
        self.show_highlights_shadows_dialog = true;
    }

    pub(crate) fn open_julia_dialog(&mut self) {
        self.julia_params = JuliaFractalParams::default();
        self.show_julia_dialog = true;
    }

    pub(crate) fn open_mandelbrot_dialog(&mut self) {
        self.mandelbrot_params = MandelbrotParams::default();
        self.show_mandelbrot_dialog = true;
    }

    pub(crate) fn open_lens_dialog(&mut self) {
        self.lens_params = LensParams::default();
        self.show_lens_dialog = true;
    }

    pub(crate) fn open_dents_dialog(&mut self) {
        self.dents_params = DentsParams::default();
        self.show_dents_dialog = true;
    }

    pub(crate) fn open_bevel_dialog(&mut self) {
        self.bevel_params = BevelParams::default();
        self.show_bevel_dialog = true;
    }

    pub(crate) fn open_polar_inversion_dialog(&mut self) {
        self.polar_inversion_params = PolarInversionParams::default();
        self.show_polar_inversion_dialog = true;
    }

    pub(crate) fn open_soften_dialog(&mut self) {
        self.soften_params = SoftenParams::default();
        self.show_soften_dialog = true;
    }

    pub(crate) fn open_reduce_noise_dialog(&mut self) {
        self.reduce_noise_params = ReduceNoiseParams::default();
        self.show_reduce_noise_dialog = true;
    }

    pub(crate) fn open_solarize_dialog(&mut self) {
        self.solarize_params = SolarizeParams::default();
        self.show_solarize_dialog = true;
    }

    pub(crate) fn open_vibrance_dialog(&mut self) {
        self.vibrance_params = VibranceParams::default();
        self.show_vibrance_dialog = true;
    }

    pub(crate) fn open_colorize_dialog(&mut self) {
        self.colorize_params = ColorizeParams::default();
        self.show_colorize_dialog = true;
    }

    pub(crate) fn open_gradient_map_dialog(&mut self) {
        self.gradient_map_params = GradientMapParams::default();
        self.show_gradient_map_dialog = true;
    }

    pub(crate) fn open_oklch_tint_dialog(&mut self) {
        self.oklch_tint_params = OklchTintParams::default();
        self.show_oklch_tint_dialog = true;
    }

    pub(crate) fn open_palette_map_dialog(&mut self) {
        self.palette_map_params = PaletteMapParams::default();
        self.show_palette_map_dialog = true;
    }

    pub(crate) fn open_color_transfer_dialog(&mut self) {
        self.color_transfer_params = ColorTransferParams::default();
        self.show_color_transfer_dialog = true;
    }

    pub(crate) fn open_histogram_match_dialog(&mut self) {
        self.histogram_match_params = HistogramMatchParams::default();
        self.show_histogram_match_dialog = true;
    }

    pub(crate) fn open_cube_lut_dialog(&mut self) {
        self.cube_lut_params = CubeLutParams::default();
        self.show_cube_lut_dialog = true;
    }

    pub(crate) fn open_selective_chroma_dialog(&mut self) {
        self.selective_chroma_params = SelectiveChromaParams::default();
        self.show_selective_chroma_dialog = true;
    }

    fn reference_surface(path: &str) -> Result<Surface, String> {
        if path.trim().is_empty() {
            return Err("Enter a reference image path first.".to_owned());
        }
        vpaint_io::load_image(std::path::Path::new(path.trim()))
            .map(|document| document.composite())
            .map_err(|error| format!("Reference image: {error:#}"))
    }

    pub(crate) fn load_color_transfer_reference(&mut self) {
        match Self::reference_surface(&self.color_transfer_params.reference_path) {
            Ok(surface) => {
                self.color_transfer_params.moments = Some(vpaint_core::reference_moments(&surface));
                self.color_transfer_params.error = None;
            }
            Err(error) => {
                self.color_transfer_params.moments = None;
                self.color_transfer_params.error = Some(error);
            }
        }
    }

    pub(crate) fn load_histogram_reference(&mut self) {
        match Self::reference_surface(&self.histogram_match_params.reference_path) {
            Ok(surface) => {
                self.histogram_match_params.quantiles =
                    Some(vpaint_core::reference_quantiles(&surface));
                self.histogram_match_params.error = None;
            }
            Err(error) => {
                self.histogram_match_params.quantiles = None;
                self.histogram_match_params.error = Some(error);
            }
        }
    }

    pub(crate) fn load_cube_lut_file(&mut self) {
        let result = std::fs::read_to_string(self.cube_lut_params.path.trim())
            .map_err(|error| format!("LUT file: {error}"))
            .and_then(|text| vpaint_core::parse_cube_lut(&text));
        match result {
            Ok(lut) => {
                self.cube_lut_params.lut = Some(lut);
                self.cube_lut_params.error = None;
            }
            Err(error) => {
                self.cube_lut_params.lut = None;
                self.cube_lut_params.error = Some(error);
            }
        }
    }

    pub(crate) fn open_scanlines_dialog(&mut self) {
        self.scanlines_params = ScanlinesParams::default();
        self.show_scanlines_dialog = true;
    }

    pub(crate) fn open_chromatic_dialog(&mut self) {
        self.chromatic_params = ChromaticParams::default();
        self.show_chromatic_dialog = true;
    }

    pub(crate) fn open_frosted_dialog(&mut self) {
        self.frosted_params = FrostedParams::default();
        self.show_frosted_dialog = true;
    }

    pub(crate) fn open_wave_dialog(&mut self) {
        self.wave_params = WaveParams::default();
        self.show_wave_dialog = true;
    }

    pub(crate) fn open_kaleidoscope_dialog(&mut self) {
        self.kaleidoscope_params = KaleidoscopeParams::default();
        self.show_kaleidoscope_dialog = true;
    }

    pub(crate) fn open_halftone_dialog(&mut self) {
        self.halftone_params = HalftoneParams::default();
        self.show_halftone_dialog = true;
    }

    pub(crate) fn open_duotone_dialog(&mut self) {
        self.duotone_params = DuotoneParams::default();
        self.show_duotone_dialog = true;
    }

    pub(crate) fn open_slice_dialog(&mut self) {
        self.slice_params = SliceParams::default();
        self.show_slice_dialog = true;
    }

    pub(crate) fn open_thermal_dialog(&mut self) {
        self.thermal_params = ThermalParams::default();
        self.show_thermal_dialog = true;
    }

    pub(crate) fn open_mirror_dialog(&mut self) {
        self.mirror_params = MirrorParams::default();
        self.show_mirror_dialog = true;
    }

    pub(crate) fn open_offset_dialog(&mut self) {
        self.offset_params = OffsetParams::default();
        self.show_offset_dialog = true;
    }

    pub(crate) fn open_shear_dialog(&mut self) {
        self.shear_params = ShearParams::default();
        self.show_shear_dialog = true;
    }

    pub(crate) fn open_ripple_dialog(&mut self) {
        self.ripple_params = RippleParams::default();
        self.show_ripple_dialog = true;
    }

    pub(crate) fn open_bayer_dialog(&mut self) {
        self.bayer_params = BayerParams::default();
        self.show_bayer_dialog = true;
    }
    pub(crate) fn open_atkinson_dialog(&mut self) {
        self.atkinson_params = AtkinsonParams::default();
        self.show_atkinson_dialog = true;
    }
    pub(crate) fn open_floyd_steinberg_dialog(&mut self) {
        self.floyd_steinberg_params = FloydSteinbergParams::default();
        self.show_floyd_steinberg_dialog = true;
    }
    pub(crate) fn open_palette_dither_dialog(&mut self) {
        self.palette_dither_params = PaletteDitherParams::default();
        self.show_palette_dither_dialog = true;
    }
    pub(crate) fn open_blue_noise_dialog(&mut self) {
        self.blue_noise_params = BlueNoiseParams::default();
        self.show_blue_noise_dialog = true;
    }

    pub(crate) fn open_block_shift_dialog(&mut self) {
        self.block_shift_params = BlockShiftParams::default();
        self.show_block_shift_dialog = true;
    }

    pub(crate) fn open_split_tone_dialog(&mut self) {
        self.split_tone_params = SplitToneParams::default();
        self.show_split_tone_dialog = true;
    }

    pub(crate) fn open_bleach_dialog(&mut self) {
        self.bleach_params = BleachParams::default();
        self.show_bleach_dialog = true;
    }

    pub(crate) fn open_cyanotype_dialog(&mut self) {
        self.cyanotype_params = CyanotypeParams::default();
        self.show_cyanotype_dialog = true;
    }

    pub(crate) fn open_night_dialog(&mut self) {
        self.night_params = NightParams::default();
        self.show_night_dialog = true;
    }

    pub(crate) fn open_neonfy_dialog(&mut self) {
        self.neonfy_params = NeonfyParams::default();
        self.show_neonfy_dialog = true;
    }

    /// Draws every open effect dialog (brightness/contrast, Gaussian blur,
    /// levels, posterize, pixelate, edges, threshold, noise, sharpen,
    /// Relief).
    pub(crate) fn show_effect_dialogs(&mut self, ctx: &egui::Context) {
        if self.show_brightness_contrast {
            self.show_brightness_contrast_window(ctx);
        }
        if self.show_blur_dialog {
            self.show_blur_window(ctx);
        }
        if self.show_levels_dialog {
            self.show_levels_window(ctx);
        }
        if self.show_posterize_dialog {
            self.show_posterize_window(ctx);
        }
        if self.show_pixelate_dialog {
            self.show_pixelate_window(ctx);
        }
        if self.show_edge_detect_dialog {
            self.show_edge_detect_window(ctx);
        }
        if self.show_threshold_dialog {
            self.show_threshold_window(ctx);
        }
        if self.show_noise_dialog {
            self.show_noise_window(ctx);
        }
        if self.show_sharpen_dialog {
            self.show_sharpen_window(ctx);
        }
        if self.show_emboss_dialog {
            self.show_emboss_window(ctx);
        }
        if self.show_curves_dialog {
            self.show_curves_window(ctx);
        }
        if self.show_glow_dialog {
            self.show_glow_window(ctx);
        }
        if self.show_oil_paint_dialog {
            self.show_oil_paint_window(ctx);
        }
        if self.show_motion_blur_dialog {
            self.show_motion_blur_window(ctx);
        }
        if self.show_pencil_sketch_dialog {
            self.show_pencil_sketch_window(ctx);
        }
        if self.show_hue_saturation_dialog {
            self.show_hue_saturation_window(ctx);
        }
        if self.show_exposure_dialog {
            self.show_exposure_window(ctx);
        }
        if self.show_temperature_tint_dialog {
            self.show_temperature_tint_window(ctx);
        }
        if self.show_desaturate_dialog {
            self.show_desaturate_window(ctx);
        }
        if self.show_vignette_dialog {
            self.show_vignette_window(ctx);
        }
        if self.show_ink_sketch_dialog {
            self.show_ink_sketch_window(ctx);
        }
        if self.show_clouds_dialog {
            self.show_clouds_window(ctx);
        }
        if self.show_drop_shadow_dialog {
            self.show_drop_shadow_window(ctx);
        }
        if self.show_outline_dialog {
            self.show_outline_window(ctx);
        }
        if self.show_radial_blur_dialog {
            self.show_radial_blur_window(ctx);
        }
        if self.show_zoom_blur_dialog {
            self.show_zoom_blur_window(ctx);
        }
        if self.show_bulge_dialog {
            self.show_bulge_window(ctx);
        }
        if self.show_twist_dialog {
            self.show_twist_window(ctx);
        }
        if self.show_black_and_white_dialog {
            self.show_black_and_white_window(ctx);
        }
        if self.show_median_dialog {
            self.show_median_window(ctx);
        }
        if self.show_surface_blur_dialog {
            self.show_surface_blur_window(ctx);
        }
        if self.show_red_eye_dialog {
            self.show_red_eye_window(ctx);
        }
        if self.show_fragment_blur_dialog {
            self.show_fragment_blur_window(ctx);
        }
        if self.show_tile_dialog {
            self.show_tile_window(ctx);
        }
        if self.show_color_balance_dialog {
            self.show_color_balance_window(ctx);
        }
        if self.show_highlights_shadows_dialog {
            self.show_highlights_shadows_window(ctx);
        }
        if self.show_julia_dialog {
            self.show_julia_window(ctx);
        }
        if self.show_mandelbrot_dialog {
            self.show_mandelbrot_window(ctx);
        }
        if self.show_lens_dialog {
            self.show_lens_window(ctx);
        }
        if self.show_dents_dialog {
            self.show_dents_window(ctx);
        }
        if self.show_bevel_dialog {
            self.show_bevel_window(ctx);
        }
        if self.show_polar_inversion_dialog {
            self.show_polar_inversion_window(ctx);
        }
        if self.show_soften_dialog {
            self.show_soften_window(ctx);
        }
        if self.show_reduce_noise_dialog {
            self.show_reduce_noise_window(ctx);
        }
        if self.show_solarize_dialog {
            self.show_solarize_window(ctx);
        }
        if self.show_vibrance_dialog {
            self.show_vibrance_window(ctx);
        }
        if self.show_colorize_dialog {
            self.show_colorize_window(ctx);
        }
        if self.show_gradient_map_dialog {
            self.show_gradient_map_window(ctx);
        }
        if self.show_oklch_tint_dialog {
            self.show_oklch_tint_window(ctx);
        }
        if self.show_palette_map_dialog {
            self.show_palette_map_window(ctx);
        }
        if self.show_color_transfer_dialog {
            self.show_color_transfer_window(ctx);
        }
        if self.show_histogram_match_dialog {
            self.show_histogram_match_window(ctx);
        }
        if self.show_cube_lut_dialog {
            self.show_cube_lut_window(ctx);
        }
        if self.show_selective_chroma_dialog {
            self.show_selective_chroma_window(ctx);
        }
        if self.show_scanlines_dialog {
            self.show_scanlines_window(ctx);
        }
        if self.show_chromatic_dialog {
            self.show_chromatic_window(ctx);
        }
        if self.show_frosted_dialog {
            self.show_frosted_window(ctx);
        }
        if self.show_wave_dialog {
            self.show_wave_window(ctx);
        }
        if self.show_kaleidoscope_dialog {
            self.show_kaleidoscope_window(ctx);
        }
        if self.show_halftone_dialog {
            self.show_halftone_window(ctx);
        }
        if self.show_duotone_dialog {
            self.show_duotone_window(ctx);
        }
        if self.show_slice_dialog {
            self.show_slice_window(ctx);
        }
        if self.show_thermal_dialog {
            self.show_thermal_window(ctx);
        }
        if self.show_mirror_dialog {
            self.show_mirror_window(ctx);
        }
        if self.show_offset_dialog {
            self.show_offset_window(ctx);
        }
        if self.show_shear_dialog {
            self.show_shear_window(ctx);
        }
        if self.show_ripple_dialog {
            self.show_ripple_window(ctx);
        }
        if self.show_bayer_dialog {
            self.show_bayer_window(ctx);
        }
        if self.show_atkinson_dialog {
            self.show_atkinson_window(ctx);
        }
        if self.show_floyd_steinberg_dialog {
            self.show_floyd_steinberg_window(ctx);
        }
        if self.show_palette_dither_dialog {
            self.show_palette_dither_window(ctx);
        }
        if self.show_blue_noise_dialog {
            self.show_blue_noise_window(ctx);
        }
        if self.show_block_shift_dialog {
            self.show_block_shift_window(ctx);
        }
        if self.show_split_tone_dialog {
            self.show_split_tone_window(ctx);
        }
        if self.show_bleach_dialog {
            self.show_bleach_window(ctx);
        }
        if self.show_cyanotype_dialog {
            self.show_cyanotype_window(ctx);
        }
        if self.show_night_dialog {
            self.show_night_window(ctx);
        }
        if self.show_neonfy_dialog {
            self.show_neonfy_window(ctx);
        }
        self.show_glitch_dialogs(ctx);
        self.show_lineart_dialogs(ctx);
        if self.pending_direct_effect.is_some() {
            self.show_direct_effect_window(ctx);
        }
    }

    /// Direct effects (invert/grayscale/sepia): with preview on, first
    /// show a confirmation dialog with a thumbnail, otherwise apply immediately.
    pub(crate) fn request_direct_effect(&mut self, spec: EffectSpec) {
        if self.show_effect_preview && !self.doc.active_layer().is_group() {
            self.pending_direct_effect = Some(spec);
        } else {
            self.apply_effect_to_active_layer(spec);
        }
    }

    /// CPU preview toggle + thumbnail (max 256 px) for an effect dialog.
    pub(crate) fn effect_preview_section(&mut self, ui: &mut egui::Ui, spec: EffectSpec) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.show_effect_preview, "Live preview on canvas");
        });
        if !self.show_effect_preview {
            self.discard_live_effect_preview();
            self.effect_preview.clear();
            return;
        }
        if self.doc.active_layer().is_group() {
            ui.label("Group selected: no preview (bitmap layers only).");
            return;
        }
        let spec = spec.sanitized();
        self.update_live_effect_preview(spec);
        ui.label(
            "Live preview active: the canvas shows the current effect — no history entry until \"Apply\" is pressed.",
        );

        // Optional mini preview from the base document (stable surface,
        // so the thumbnail cache hits).
        let (base_surface, base_selection) = match &self.live_effect_preview {
            Some(preview) => (
                &preview.base.active_layer().surface,
                preview.base.selection(),
            ),
            None => (&self.doc.active_layer().surface, self.doc.selection()),
        };
        let (preview_width, preview_height) =
            crate::preview::preview_dimensions(base_surface.width(), base_surface.height());
        let texture = self
            .effect_preview
            .texture(ui.ctx(), base_surface, base_selection, &spec);
        match texture {
            Some(texture) if preview_width > 0 && preview_height > 0 => {
                let texture_size = egui::vec2(preview_width as f32, preview_height as f32);
                let max_size = egui::vec2(200.0, 130.0);
                let scale = (max_size.x / texture_size.x)
                    .min(max_size.y / texture_size.y)
                    .min(1.0);
                let size = texture_size * scale;
                ui.add(egui::Image::new((texture, size)));
                ui.label(format!(
                    "Mini preview: {preview_width}×{preview_height} (CPU, optional)"
                ));
            }
            _ => {
                ui.label("Mini preview not available (empty layer?).");
            }
        }
    }

    /// Confirmation dialog for direct effects with preview.
    fn show_direct_effect_window(&mut self, ctx: &egui::Context) {
        let Some(spec) = self.pending_direct_effect else {
            return;
        };
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new(format!("Effect: {}", spec.label()))
            .id(egui::Id::new("vpaint_effect_direct_preview"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, spec);
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.pending_direct_effect = None;
            self.apply_effect_to_active_layer(spec);
        } else if cancel || !window_open {
            self.pending_direct_effect = None;
        }
    }

    /// Brightness/contrast dialog (opened from the Effects menu).
    fn show_brightness_contrast_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Brightness / Contrast")
            .id(egui::Id::new("vpaint_effect_bc_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.effect_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.effect_params.brightness, BRIGHTNESS_RANGE)
                        .text("Brightness")
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.effect_params.contrast, CONTRAST_RANGE)
                        .text("Contrast")
                        .fixed_decimals(2),
                );
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.effect_params = BrightnessContrastParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_brightness_contrast = false;
            self.apply_effect_to_active_layer(self.effect_params.into_spec());
        } else if cancel || !window_open {
            self.show_brightness_contrast = false;
        }
    }

    /// Gaussian blur dialog (radius 0..=64, 0 = off/no undo).
    fn show_blur_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Gaussian blur")
            .id(egui::Id::new("vpaint_effect_blur_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the blur is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.blur_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.blur_params.radius, 0.0..=MAX_BLUR_RADIUS)
                        .text("Radius")
                        .integer(),
                );
                ui.label(
                    "0 = off (no undo step). Kernel: r = round(radius), \
                     σ = max(radius/2, 0.5); the edge is extended (edge repeat).",
                );
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.blur_params = BlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_blur_dialog = false;
            self.apply_effect_to_active_layer(self.blur_params.into_spec());
        } else if cancel || !window_open {
            self.show_blur_dialog = false;
        }
    }

    /// Levels dialog: black point, white point, gamma.
    fn show_levels_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Levels")
            .id(egui::Id::new("vpaint_effect_levels_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.levels_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.levels_params.black, LEVELS_BLACK_RANGE)
                        .text("Black point")
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.levels_params.white, LEVELS_WHITE_RANGE)
                        .text("White point")
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.levels_params.gamma, LEVELS_GAMMA_RANGE)
                        .text("Gamma")
                        .logarithmic(true)
                        .fixed_decimals(2),
                );
                if self.levels_params.black >= self.levels_params.white {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 180, 60),
                        "Black point ≥ white point: the core normalizes the values.",
                    );
                }
                ui.label("c' = clamp(((c − black point) / (white point − black point))^(1/Gamma))");
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.levels_params = LevelsParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_levels_dialog = false;
            self.apply_effect_to_active_layer(self.levels_params.into_spec());
        } else if cancel || !window_open {
            self.show_levels_dialog = false;
        }
    }

    /// Posterize dialog: number of levels (2..=32).
    fn show_posterize_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Posterize")
            .id(egui::Id::new("vpaint_effect_posterize_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.posterize_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.posterize_params.levels, POSTERIZE_LEVELS_RANGE)
                        .text("Levels")
                        .integer(),
                );
                ui.label("Reduces each color channel to the given number of levels.");
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.posterize_params = PosterizeParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_posterize_dialog = false;
            self.apply_effect_to_active_layer(self.posterize_params.into_spec());
        } else if cancel || !window_open {
            self.show_posterize_dialog = false;
        }
    }

    /// Pixelate dialog: block size n×n (2..=64).
    fn show_pixelate_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Pixelate")
            .id(egui::Id::new("vpaint_effect_pixelate_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.pixelate_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.pixelate_params.size, PIXELATE_SIZE_RANGE)
                        .text("Block size")
                        .integer(),
                );
                ui.label(
                    "Averages RGB per block (n×n); alpha is preserved and \
                     edge blocks are clipped.",
                );
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.pixelate_params = PixelateParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_pixelate_dialog = false;
            self.apply_effect_to_active_layer(self.pixelate_params.into_spec());
        } else if cancel || !window_open {
            self.show_pixelate_dialog = false;
        }
    }

    /// Edges dialog: Sobel strength 0..=4.
    fn show_edge_detect_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Edge detect")
            .id(egui::Id::new("vpaint_effect_edge_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.edge_detect_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.edge_detect_params.strength, EDGE_STRENGTH_RANGE)
                        .text("Strength")
                        .fixed_decimals(2),
                );
                ui.label(
                    "Sobel edge detection on Rec.601 luma. Warning: strength 0 \
                     yields a black image (edge magnitude 0). Alpha is \
                     preserved.",
                );
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.edge_detect_params = EdgeDetectParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_edge_detect_dialog = false;
            self.apply_effect_to_active_layer(self.edge_detect_params.into_spec());
        } else if cancel || !window_open {
            self.show_edge_detect_dialog = false;
        }
    }

    /// Schwellenwert-Dialog: Level 0..=1 (Default 0.5).
    fn show_threshold_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Threshold")
            .id(egui::Id::new("vpaint_effect_threshold_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.threshold_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.threshold_params.level, THRESHOLD_LEVEL_RANGE)
                        .text("Level")
                        .fixed_decimals(2),
                );
                ui.label("Luma ≥ level becomes white, else black; alpha is preserved.");
                ui.horizontal(|ui| {
                    if crate::theme::small_button(ui, "Level 0,5").clicked() {
                        self.threshold_params = ThresholdParams::default();
                    }
                });
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.threshold_params = ThresholdParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_threshold_dialog = false;
            self.apply_effect_to_active_layer(self.threshold_params.into_spec());
        } else if cancel || !window_open {
            self.show_threshold_dialog = false;
        }
    }

    /// Noise dialog: strength 0..=1, optionally monochrome.
    fn show_noise_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Noise")
            .id(egui::Id::new("vpaint_effect_noise_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.noise_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.noise_params.amount, NOISE_AMOUNT_RANGE)
                        .text("Strength")
                        .fixed_decimals(2),
                );
                ui.checkbox(
                    &mut self.noise_params.monochrome,
                    "Monochrome (one noise value for R/G/B)",
                );
                ui.label(
                    "Deterministic additive RGB noise; strength 0 = no \
                     change (no undo step). Alpha is preserved.",
                );
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.noise_params = NoiseParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_noise_dialog = false;
            self.apply_effect_to_active_layer(self.noise_params.into_spec());
        } else if cancel || !window_open {
            self.show_noise_dialog = false;
        }
    }

    /// Sharpen dialog: 3×3 sharpen kernel, strength 0..=2 (0 = neutral).
    fn show_sharpen_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Sharpen")
            .id(egui::Id::new("vpaint_effect_sharpen_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.sharpen_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.sharpen_params.amount,
                        SHARPEN_STRENGTH_RANGE,
                    )
                    .text("Strength")
                    .step_by(0.1)
                    .fixed_decimals(1),
                );
                if self.sharpen_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "3×3 sharpen kernel (4c − neighbors), weighted with the original; alpha is preserved.",
                    );
                }
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.sharpen_params = SharpenParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_sharpen_dialog = false;
            self.apply_effect_to_active_layer(self.sharpen_params.into_spec());
        } else if cancel || !window_open {
            self.show_sharpen_dialog = false;
        }
    }

    /// Emboss dialog: angle 0..=360, strength 0..=10 (never a no-op).
    fn show_emboss_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Emboss")
            .id(egui::Id::new("vpaint_effect_emboss_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.emboss_params.into_spec());
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.emboss_params.angle,
                        EMBOSS_ANGLE_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .fixed_decimals(0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.emboss_params.strength,
                        EMBOSS_STRENGTH_RANGE,
                    )
                    .text("Strength")
                    .step_by(0.1)
                    .fixed_decimals(1),
                );
                ui.label(
                    "Luma difference along ±direction, centered at 128 and gray; never a no-op (strength 0 = gray). Alpha is preserved.",
                );
                ui.label(
                    "Note: GPU effects read the result back; applying can take a moment on very \
                     large images.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.emboss_params = EmbossParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_emboss_dialog = false;
            self.apply_effect_to_active_layer(self.emboss_params.into_spec());
        } else if cancel || !window_open {
            self.show_emboss_dialog = false;
        }
    }

    /// Curves dialog: interactive graph with five draggable control points.
    fn show_curves_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Curves")
            .id(egui::Id::new("vpaint_effect_curves_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(480.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.curves_params.into_spec());
                ui.separator();

                ui.label("Curve: drag five control points at x = 0, 64, 128, 192, 255.");
                let (response, painter) =
                    ui.allocate_painter(egui::vec2(280.0, 190.0), egui::Sense::click_and_drag());
                let rect = response.rect;
                painter.rect_filled(rect, 2.0, egui::Color32::from_gray(24));
                let grid_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_gray(58));
                for step in 0..=4 {
                    let t = step as f32 / 4.0;
                    let x = rect.left() + t * rect.width();
                    let y = rect.top() + t * rect.height();
                    painter.line_segment(
                        [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                        grid_stroke,
                    );
                    painter.line_segment(
                        [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                        grid_stroke,
                    );
                }
                // Identity reference (diagonal).
                painter.line_segment(
                    [
                        egui::pos2(rect.left(), rect.bottom()),
                        egui::pos2(rect.right(), rect.top()),
                    ],
                    egui::Stroke::new(1.0_f32, egui::Color32::from_gray(90)),
                );
                let graph_points = crate::app::curve_graph_points(rect, &self.curves_params.points);
                painter.add(egui::Shape::line(
                    graph_points.to_vec(),
                    egui::Stroke::new(1.5_f32, egui::Color32::from_rgb(120, 190, 255)),
                ));
                for (index, point) in graph_points.iter().enumerate() {
                    let active = self.curves_drag == Some(index);
                    painter.circle_filled(
                        *point,
                        if active { 6.0 } else { 4.5 },
                        if active {
                            egui::Color32::WHITE
                        } else {
                            egui::Color32::from_rgb(190, 215, 255)
                        },
                    );
                    painter.text(
                        *point + egui::vec2(5.0, -14.0),
                        egui::Align2::LEFT_TOP,
                        format!("{}", self.curves_params.points[index]),
                        egui::FontId::monospace(10.0),
                        egui::Color32::from_gray(200),
                    );
                }

                // Interaction: click/drag sets the nearest point.
                if (response.drag_started() || response.clicked())
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let index = crate::app::curves_nearest_index(rect, pos);
                    self.curves_drag = Some(index);
                    self.curves_params.points[index] =
                        crate::app::curve_graph_value_from_y(rect, pos.y);
                } else if response.dragged()
                    && let (Some(index), Some(pos)) =
                        (self.curves_drag, response.interact_pointer_pos())
                    && index < self.curves_params.points.len()
                {
                    self.curves_params.points[index] =
                        crate::app::curve_graph_value_from_y(rect, pos.y);
                }
                if response.drag_stopped() {
                    self.curves_drag = None;
                }

                ui.horizontal(|ui| {
                    for (index, x) in CURVES_X.iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.label(format!("x={x}"));
                            let mut value = u32::from(self.curves_params.points[index]);
                            if ui
                                .add(egui::DragValue::new(&mut value).range(0..=255).speed(1.0))
                                .changed()
                            {
                                self.curves_params.points[index] = value as u8;
                            }
                        });
                    }
                });
                if self.curves_params.is_identity() {
                    ui.label("Identity curve: no change (no undo step).");
                }

                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.curves_params.reset();
                        self.curves_drag = None;
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_curves_dialog = false;
            self.curves_drag = None;
            self.apply_effect_to_active_layer(self.curves_params.into_spec());
        } else if cancel || !window_open {
            self.show_curves_dialog = false;
            self.curves_drag = None;
        }
    }

    /// Glow dialog: radius 0..=64, intensity 0..=4.
    fn show_glow_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Glow")
            .id(egui::Id::new("vpaint_effect_glow_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.glow_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.glow_params.radius, GLOW_RADIUS_RANGE)
                        .text("Radius")
                        .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.glow_params.intensity, GLOW_INTENSITY_RANGE)
                        .text("Intensity")
                        .fixed_decimals(2),
                );
                ui.label("Radius 0 or intensity 0 = no change (no undo step).");
                ui.label(
                    "Gaussian blur of the RGB channels, then screen blend; alpha is preserved.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.glow_params = GlowParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_glow_dialog = false;
            self.apply_effect_to_active_layer(self.glow_params.into_spec());
        } else if cancel || !window_open {
            self.show_glow_dialog = false;
        }
    }

    /// Oil-paint dialog (Kuwahara effect, brush size 1..=8).
    fn show_oil_paint_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Oil paint")
            .id(egui::Id::new("vpaint_effect_oil_paint_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.oil_paint_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.oil_paint_params.brush_size,
                        OIL_BRUSH_SIZE_MIN..=OIL_BRUSH_SIZE_MAX,
                    )
                    .text("Brush size"),
                );
                ui.label("Kuwahara: quadrant mean with smallest variance; alpha is preserved.");
                ui.label("Larger brushes produce stronger oil paint (smaller = subtler).");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.oil_paint_params = OilPaintParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_oil_paint_dialog = false;
            self.apply_effect_to_active_layer(self.oil_paint_params.into_spec());
        } else if cancel || !window_open {
            self.show_oil_paint_dialog = false;
        }
    }

    /// Motion-blur dialog (distance 0..=64, angle 0..=360°).
    fn show_motion_blur_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Motion blur")
            .id(egui::Id::new("vpaint_effect_motion_blur_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.motion_blur_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.motion_blur_params.distance,
                        MOTION_BLUR_DISTANCE_RANGE,
                    )
                    .text("Distance")
                    .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.motion_blur_params.angle,
                        MOTION_BLUR_ANGLE_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .fixed_decimals(0),
                );
                ui.label(
                    "Smear along the direction (cos, sin); distance < 0.5 = no change (no undo step).",
                );
                ui.label("Alpha stays byte-identical.");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.motion_blur_params = MotionBlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_motion_blur_dialog = false;
            self.apply_effect_to_active_layer(self.motion_blur_params.into_spec());
        } else if cancel || !window_open {
            self.show_motion_blur_dialog = false;
        }
    }

    /// Pencil-sketch dialog (strength 0..=4).
    fn show_pencil_sketch_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Pencil sketch")
            .id(egui::Id::new("vpaint_effect_pencil_sketch_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.pencil_sketch_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.pencil_sketch_params.strength,
                        PENCIL_STRENGTH_RANGE,
                    )
                    .text("Strength")
                    .fixed_decimals(2),
                );
                ui.label("Sobel edges on the luma, output as a bright sketch; never a no-op.");
                ui.label("Alpha stays byte-identical.");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.pencil_sketch_params = PencilSketchParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_pencil_sketch_dialog = false;
            self.apply_effect_to_active_layer(self.pencil_sketch_params.into_spec());
        } else if cancel || !window_open {
            self.show_pencil_sketch_dialog = false;
        }
    }

    /// Hue/saturation dialog (hue −180..=180, saturation/lightness −1..=1).
    fn show_hue_saturation_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Hue/Saturation")
            .id(egui::Id::new("vpaint_effect_hue_saturation_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.hue_saturation_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hue_saturation_params.hue, HUE_RANGE)
                        .text("Hue")
                        .suffix("°")
                        .fixed_decimals(0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hue_saturation_params.saturation, SATURATION_RANGE)
                        .text("Saturation")
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.hue_saturation_params.lightness, SATURATION_RANGE)
                        .text("Brightness")
                        .fixed_decimals(2),
                );
                ui.label(
                    "RGB→HSL: hue is rotated (wrap 360°), saturation/lightness added and clamped.",
                );
                if self.hue_saturation_params.is_identity() {
                    ui.label("Neutral: no change (no undo step).");
                } else {
                    ui.label("Alpha stays byte-identical.");
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.hue_saturation_params = HueSaturationParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_hue_saturation_dialog = false;
            self.apply_effect_to_active_layer(self.hue_saturation_params.into_spec());
        } else if cancel || !window_open {
            self.show_hue_saturation_dialog = false;
        }
    }

    /// Exposure dialog (EV −5..=5).
    fn show_exposure_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Exposure")
            .id(egui::Id::new("vpaint_effect_exposure_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.exposure_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.exposure_params.amount, EXPOSURE_RANGE)
                        .text("Exposure")
                        .suffix(" EV")
                        .step_by(0.05)
                        .fixed_decimals(2),
                );
                if self.exposure_params.is_noop() {
                    ui.label("Neutral: no change (no undo step).");
                } else {
                    ui.label("RGB is scaled by 2^EV; alpha stays byte-identical.");
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.exposure_params = ExposureParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_exposure_dialog = false;
            self.apply_effect_to_active_layer(self.exposure_params.into_spec());
        } else if cancel || !window_open {
            self.show_exposure_dialog = false;
        }
    }

    /// Temperature/tint dialog (each −1..=1).
    fn show_temperature_tint_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Temperature/Tint")
            .id(egui::Id::new("vpaint_effect_temperature_tint_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.temperature_tint_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.temperature_tint_params.temperature,
                        TEMPERATURE_TINT_RANGE,
                    )
                    .text("Temperature")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.temperature_tint_params.tint,
                        TEMPERATURE_TINT_RANGE,
                    )
                    .text("Tint")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                if self.temperature_tint_params.is_noop() {
                    ui.label("Neutral: no change (no undo step).");
                } else {
                    ui.label(
                        "Temperature shifts red/blue, tint shifts green; alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.temperature_tint_params = TemperatureTintParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_temperature_tint_dialog = false;
            self.apply_effect_to_active_layer(self.temperature_tint_params.into_spec());
        } else if cancel || !window_open {
            self.show_temperature_tint_dialog = false;
        }
    }

    /// Desaturate dialog (0..=1).
    fn show_desaturate_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Desaturate")
            .id(egui::Id::new("vpaint_effect_desaturate_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.desaturate_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.desaturate_params.amount, DESATURATE_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.desaturate_params.is_noop() {
                    ui.label("Neutral: no change (no undo step).");
                } else {
                    ui.label("Blend toward Rec.601 luma; alpha stays byte-identical.");
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.desaturate_params = DesaturateParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_desaturate_dialog = false;
            self.apply_effect_to_active_layer(self.desaturate_params.into_spec());
        } else if cancel || !window_open {
            self.show_desaturate_dialog = false;
        }
    }

    /// Vignette dialog (strength/radius 0..=1).
    fn show_vignette_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Vignette")
            .id(egui::Id::new("vpaint_effect_vignette_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.vignette_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.vignette_params.amount, VIGNETTE_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.vignette_params.radius, VIGNETTE_RANGE)
                        .text("Radius")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.vignette_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Radial dark edge from the radius (corner radius = 1); alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.vignette_params = VignetteParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_vignette_dialog = false;
            self.apply_effect_to_active_layer(self.vignette_params.into_spec());
        } else if cancel || !window_open {
            self.show_vignette_dialog = false;
        }
    }

    /// Ink-sketch dialog (strength 0..=4).
    fn show_ink_sketch_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Ink sketch")
            .id(egui::Id::new("vpaint_effect_ink_sketch_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.ink_sketch_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.ink_sketch_params.strength,
                        INK_SKETCH_STRENGTH_RANGE,
                    )
                    .text("Strength")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                if self.ink_sketch_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Sobel edges on the luma darken the RGB channels toward black; alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.ink_sketch_params = InkSketchParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_ink_sketch_dialog = false;
            self.apply_effect_to_active_layer(self.ink_sketch_params.into_spec());
        } else if cancel || !window_open {
            self.show_ink_sketch_dialog = false;
        }
    }

    /// Wolken-Dialog (Skala 4..=256, Seed).
    fn show_clouds_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Clouds")
            .id(egui::Id::new("vpaint_effect_clouds_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.clouds_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.clouds_params.scale, CLOUDS_SCALE_RANGE)
                        .text("Scale (px)")
                        .logarithmic(true)
                        .fixed_decimals(0),
                );
                ui.horizontal(|ui| {
                    ui.label("Seed:");
                    ui.add(
                        egui::DragValue::new(&mut self.clouds_params.seed)
                            .speed(1.0),
                    );
                    if crate::theme::button(ui, "Re-roll").clicked() {
                        let nanos = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|duration| duration.subsec_nanos())
                            .unwrap_or(0);
                        self.clouds_params.seed = nanos;
                    }
                });
                ui.label(
                    "Deterministic value-noise fBm (4 octaves); output as grayscale in RGB, alpha stays byte-identical.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.clouds_params = CloudsParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_clouds_dialog = false;
            self.apply_effect_to_active_layer(self.clouds_params.into_spec());
        } else if cancel || !window_open {
            self.show_clouds_dialog = false;
        }
    }

    /// Drop-shadow dialog (offset, radius, opacity, color+alpha).
    fn show_drop_shadow_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Drop shadow")
            .id(egui::Id::new("vpaint_effect_drop_shadow_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.drop_shadow_params.into_spec());
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Offset X:");
                    ui.add(
                        egui::DragValue::new(&mut self.drop_shadow_params.offset_x)
                            .range(-DROP_SHADOW_OFFSET_LIMIT..=DROP_SHADOW_OFFSET_LIMIT)
                            .speed(1.0),
                    );
                    ui.label("Y:");
                    ui.add(
                        egui::DragValue::new(&mut self.drop_shadow_params.offset_y)
                            .range(-DROP_SHADOW_OFFSET_LIMIT..=DROP_SHADOW_OFFSET_LIMIT)
                            .speed(1.0),
                    );
                });
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.drop_shadow_params.radius,
                        DROP_SHADOW_RADIUS_RANGE,
                    )
                    .text("Radius")
                    .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.drop_shadow_params.opacity,
                        DROP_SHADOW_OPACITY_RANGE,
                    )
                    .text("Opacity")
                    .fixed_decimals(2),
                );
                ui.horizontal(|ui| {
                    ui.label("Color:");
                    let mut rgb = [
                        self.drop_shadow_params.color.r,
                        self.drop_shadow_params.color.g,
                        self.drop_shadow_params.color.b,
                    ];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        let alpha = self.drop_shadow_params.color.a;
                        self.drop_shadow_params.color =
                            Rgba8::new(rgb[0], rgb[1], rgb[2], alpha);
                    }
                    let mut alpha = u32::from(self.drop_shadow_params.color.a);
                    crate::theme::note_slider(ui.ctx());
                    if ui
                        .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                        .changed()
                    {
                        self.drop_shadow_params.color =
                            self.drop_shadow_params.color.with_alpha(alpha as u8);
                    }
                });
                if self.drop_shadow_params.is_noop() {
                    ui.label("Opacity/alpha 0 = no shadow (no undo step).");
                } else {
                    ui.label(
                        "The alpha mask is blurred and placed behind the source offset by the offset; alpha = source over shadow.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.drop_shadow_params = DropShadowParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_drop_shadow_dialog = false;
            self.apply_effect_to_active_layer(self.drop_shadow_params.into_spec());
        } else if cancel || !window_open {
            self.show_drop_shadow_dialog = false;
        }
    }

    /// Outline dialog (width 1..=64, color+alpha).
    fn show_outline_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Outline")
            .id(egui::Id::new("vpaint_effect_outline_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.outline_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.outline_params.width,
                        OUTLINE_WIDTH_RANGE,
                    )
                    .text("Width (px)"),
                );
                ui.horizontal(|ui| {
                    ui.label("Outline color:");
                    let mut rgb = [
                        self.outline_params.color.r,
                        self.outline_params.color.g,
                        self.outline_params.color.b,
                    ];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        let alpha = self.outline_params.color.a;
                        self.outline_params.color =
                            Rgba8::new(rgb[0], rgb[1], rgb[2], alpha);
                    }
                    let mut alpha = u32::from(self.outline_params.color.a);
                    crate::theme::note_slider(ui.ctx());
                    if ui
                        .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                        .changed()
                    {
                        self.outline_params.color =
                            self.outline_params.color.with_alpha(alpha as u8);
                    }
                });
                if self.outline_params.is_noop() {
                    ui.label("Alpha 0 = invisible outline (no undo step).");
                } else {
                    ui.label(
                        "The alpha mask is widened with a max filter and placed behind the source as an outline; the alpha output is composed.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.outline_params = OutlineParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_outline_dialog = false;
            self.apply_effect_to_active_layer(self.outline_params.into_spec());
        } else if cancel || !window_open {
            self.show_outline_dialog = false;
        }
    }

    /// Radial blur (angle 0..=360).
    fn show_radial_blur_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Radial blur")
            .id(egui::Id::new("vpaint_effect_radial_blur_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.radial_blur_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.radial_blur_params.angle_degrees,
                        RADIAL_BLUR_ANGLE_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .step_by(1.0)
                    .fixed_decimals(0),
                );
                if self.radial_blur_params.is_noop() {
                    ui.label("Angle 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "16 samples: radius vector rotated by t·angle; RGBA is averaged (alpha changes).",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.radial_blur_params = RadialBlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_radial_blur_dialog = false;
            self.apply_effect_to_active_layer(self.radial_blur_params.into_spec());
        } else if cancel || !window_open {
            self.show_radial_blur_dialog = false;
        }
    }

    /// Zoom blur (strength 0..=1).
    fn show_zoom_blur_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Zoom blur")
            .id(egui::Id::new("vpaint_effect_zoom_blur_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.zoom_blur_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.zoom_blur_params.amount, ZOOM_BLUR_AMOUNT_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.zoom_blur_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "16 samples along c + v·(1−t·strength); RGBA is averaged (alpha changes).",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.zoom_blur_params = ZoomBlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_zoom_blur_dialog = false;
            self.apply_effect_to_active_layer(self.zoom_blur_params.into_spec());
        } else if cancel || !window_open {
            self.show_zoom_blur_dialog = false;
        }
    }

    /// Bulge (strength −1..=1).
    fn show_bulge_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Bulge")
            .id(egui::Id::new("vpaint_effect_bulge_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.bulge_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.bulge_params.amount, BULGE_AMOUNT_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.bulge_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Inverse radial mapping around the center (corner radius 1); RGBA of the sample incl. alpha.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.bulge_params = BulgeParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_bulge_dialog = false;
            self.apply_effect_to_active_layer(self.bulge_params.into_spec());
        } else if cancel || !window_open {
            self.show_bulge_dialog = false;
        }
    }

    /// Twist (angle −360..=360).
    fn show_twist_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Twist")
            .id(egui::Id::new("vpaint_effect_twist_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.twist_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.twist_params.angle_degrees,
                        TWIST_ANGLE_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .step_by(1.0)
                    .fixed_decimals(0),
                );
                if self.twist_params.is_noop() {
                    ui.label("Angle 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Source angle θ + angle·(1−r): more twisted inside, unchanged outside; RGBA incl. alpha.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.twist_params = TwistParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_twist_dialog = false;
            self.apply_effect_to_active_layer(self.twist_params.into_spec());
        } else if cancel || !window_open {
            self.show_twist_dialog = false;
        }
    }

    /// Black and white with freely chosen RGB weights (0..=2).
    fn show_black_and_white_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Black and white")
            .id(egui::Id::new("vpaint_effect_black_and_white_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.black_and_white_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.black_and_white_params.red,
                        BLACK_AND_WHITE_WEIGHT_RANGE,
                    )
                    .text("Red weight")
                    .step_by(0.01)
                    .fixed_decimals(3),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.black_and_white_params.green,
                        BLACK_AND_WHITE_WEIGHT_RANGE,
                    )
                    .text("Green weight")
                    .step_by(0.01)
                    .fixed_decimals(3),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.black_and_white_params.blue,
                        BLACK_AND_WHITE_WEIGHT_RANGE,
                    )
                    .text("Blue weight")
                    .step_by(0.01)
                    .fixed_decimals(3),
                );
                ui.label(
                    "RGB is blended toward the weighted luma (sum normalized); alpha stays byte-identical. Never a no-op.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.black_and_white_params = BlackAndWhiteParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_black_and_white_dialog = false;
            self.apply_effect_to_active_layer(self.black_and_white_params.into_spec());
        } else if cancel || !window_open {
            self.show_black_and_white_dialog = false;
        }
    }

    /// Median-Filter (Radius 1..=5).
    fn show_median_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Median")
            .id(egui::Id::new("vpaint_effect_median_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.median_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.median_params.radius, MEDIAN_RADIUS_RANGE)
                        .text("Radius"),
                );
                ui.label(
                    "Per-channel median over a square window (2r+1)²; alpha stays byte-identical. Never a no-op.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.median_params = MedianBlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_median_dialog = false;
            self.apply_effect_to_active_layer(self.median_params.into_spec());
        } else if cancel || !window_open {
            self.show_median_dialog = false;
        }
    }

    /// Surface blur (radius 1..=5, threshold 0..=255).
    fn show_surface_blur_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Surface blur")
            .id(egui::Id::new("vpaint_effect_surface_blur_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.surface_blur_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.surface_blur_params.radius,
                        SURFACE_BLUR_RADIUS_RANGE,
                    )
                    .text("Radius"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.surface_blur_params.threshold, 0..=255)
                        .text("Threshold"),
                );
                ui.label(
                    "Only neighbors with similar luma (difference ≤ threshold) are averaged; alpha stays byte-identical. Never a no-op.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.surface_blur_params = SurfaceBlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_surface_blur_dialog = false;
            self.apply_effect_to_active_layer(self.surface_blur_params.into_spec());
        } else if cancel || !window_open {
            self.show_surface_blur_dialog = false;
        }
    }

    /// Red-eye removal (strength 0..=1).
    fn show_red_eye_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Red eye removal")
            .id(egui::Id::new("vpaint_effect_red_eye_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.red_eye_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.red_eye_params.amount, RED_EYE_AMOUNT_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.red_eye_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Only reddish pixels (redness > 0.15) are desaturated toward the G/B mean; alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.red_eye_params = RedEyeParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_red_eye_dialog = false;
            self.apply_effect_to_active_layer(self.red_eye_params.into_spec());
        } else if cancel || !window_open {
            self.show_red_eye_dialog = false;
        }
    }

    /// Fragment (copies 2..=50, distance 0..=100, angle 0..=360).
    fn show_fragment_blur_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Fragment")
            .id(egui::Id::new("vpaint_effect_fragment_blur_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.fragment_blur_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.fragment_blur_params.fragments,
                        FRAGMENT_COUNT_RANGE,
                    )
                    .text("Copies"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.fragment_blur_params.distance,
                        FRAGMENT_DISTANCE_RANGE,
                    )
                    .text("Distance (px)")
                    .step_by(0.1)
                    .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.fragment_blur_params.rotation_degrees,
                        FRAGMENT_ROTATION_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .step_by(1.0)
                    .fixed_decimals(0),
                );
                if self.fragment_blur_params.is_noop() {
                    ui.label("Distance 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Original + copies offset circularly; RGBA is averaged (alpha may change).",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.fragment_blur_params = FragmentBlurParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_fragment_blur_dialog = false;
            self.apply_effect_to_active_layer(self.fragment_blur_params.into_spec());
        } else if cancel || !window_open {
            self.show_fragment_blur_dialog = false;
        }
    }

    /// Tiles (tile size 2..=200, strength −20..=20, angle −45..=45).
    fn show_tile_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Tile")
            .id(egui::Id::new("vpaint_effect_tile_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.tile_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.tile_params.tile_size, TILE_SIZE_RANGE)
                        .text("Tile size"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.tile_params.intensity, TILE_INTENSITY_RANGE)
                        .text("Strength")
                        .step_by(0.1)
                        .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.tile_params.rotation_degrees,
                        TILE_ROTATION_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .step_by(1.0)
                    .fixed_decimals(0),
                );
                if self.tile_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Pinta displacement (sinusoidal, quadratic/signed); RGBA of the sample incl. alpha.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.tile_params = TileParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_tile_dialog = false;
            self.apply_effect_to_active_layer(self.tile_params.into_spec());
        } else if cancel || !window_open {
            self.show_tile_dialog = false;
        }
    }

    /// Color balance (three axes -1..=1).
    fn show_color_balance_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Color balance")
            .id(egui::Id::new("vpaint_effect_color_balance_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.color_balance_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.color_balance_params.cyan_red, COLOR_BALANCE_RANGE)
                        .text("Cyan ↔ Red")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.color_balance_params.magenta_green,
                        COLOR_BALANCE_RANGE,
                    )
                    .text("Magenta ↔ Green")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.color_balance_params.yellow_blue,
                        COLOR_BALANCE_RANGE,
                    )
                    .text("Yellow ↔ Blue")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                if self.color_balance_params.is_noop() {
                    ui.label("All sliders 0 = no change (no undo step).");
                } else {
                    ui.label("Per channel ±0.2·slider added to the RGB value; alpha stays byte-identical.");
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.color_balance_params = ColorBalanceParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_color_balance_dialog = false;
            self.apply_effect_to_active_layer(self.color_balance_params.into_spec());
        } else if cancel || !window_open {
            self.show_color_balance_dialog = false;
        }
    }

    /// Highlights & shadows (two sliders -1..=1).
    fn show_highlights_shadows_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Highlights & shadows")
            .id(egui::Id::new("vpaint_effect_highlights_shadows_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.highlights_shadows_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.highlights_shadows_params.highlights,
                        HIGHLIGHTS_SHADOWS_RANGE,
                    )
                    .text("Highlights")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.highlights_shadows_params.shadows,
                        HIGHLIGHTS_SHADOWS_RANGE,
                    )
                    .text("Shadows")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                if self.highlights_shadows_params.is_noop() {
                    ui.label("Both sliders 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Rec.601 luma: shadows lightens dark areas, highlights darkens bright areas; alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.highlights_shadows_params = HighlightsShadowsParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_highlights_shadows_dialog = false;
            self.apply_effect_to_active_layer(self.highlights_shadows_params.into_spec());
        } else if cancel || !window_open {
            self.show_highlights_shadows_dialog = false;
        }
    }

    /// Julia fractal (zoom 0.1..=8, angle 0..=360, iterations 16..=256).
    fn show_julia_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Julia Fractal")
            .id(egui::Id::new("vpaint_effect_julia_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.julia_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.julia_params.zoom, JULIA_ZOOM_RANGE)
                        .text("Zoom")
                        .logarithmic(true)
                        .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.julia_params.angle_degrees, JULIA_ANGLE_RANGE)
                        .text("Angle")
                        .suffix("°")
                        .step_by(1.0)
                        .fixed_decimals(0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.julia_params.iterations,
                        JULIA_ITERATIONS_RANGE,
                    )
                    .text("Iterations"),
                );
                ui.label(
                    "Julia set around the image center; grayscale from escape_iter/iterations, alpha stays byte-identical.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.julia_params = JuliaFractalParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_julia_dialog = false;
            self.apply_effect_to_active_layer(self.julia_params.into_spec());
        } else if cancel || !window_open {
            self.show_julia_dialog = false;
        }
    }

    /// Mandelbrot (Zoom 0,1..=8, Mittelpunkt X/Y −2,5..=2,5).
    fn show_mandelbrot_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Mandelbrot")
            .id(egui::Id::new("vpaint_effect_mandelbrot_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.mandelbrot_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.mandelbrot_params.zoom,
                        MANDELBROT_ZOOM_RANGE,
                    )
                    .text("Zoom")
                    .logarithmic(true)
                    .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.mandelbrot_params.center_x,
                        MANDELBROT_CENTER_RANGE,
                    )
                    .text("Center X")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.mandelbrot_params.center_y,
                        MANDELBROT_CENTER_RANGE,
                    )
                    .text("Center Y")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                ui.label(
                    "Mandelbrot set with fixed 128 iterations; grayscale, alpha stays byte-identical.",
                );
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.mandelbrot_params = MandelbrotParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_mandelbrot_dialog = false;
            self.apply_effect_to_active_layer(self.mandelbrot_params.into_spec());
        } else if cancel || !window_open {
            self.show_mandelbrot_dialog = false;
        }
    }

    /// Lens (strength −1..=1).
    fn show_lens_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Lens")
            .id(egui::Id::new("vpaint_effect_lens_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.lens_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.lens_params.amount, LENS_AMOUNT_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.lens_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Inverse radial mapping around the image center (r=0/1 stable); RGBA of the sample incl. alpha.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.lens_params = LensParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_lens_dialog = false;
            self.apply_effect_to_active_layer(self.lens_params.into_spec());
        } else if cancel || !window_open {
            self.show_lens_dialog = false;
        }
    }

    /// Dellen (Skala 4..=256, Tiefe 0..=32).
    fn show_dents_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Dents")
            .id(egui::Id::new("vpaint_effect_dents_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.dents_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.dents_params.scale, DENTS_SCALE_RANGE)
                        .text("Scale (px)")
                        .logarithmic(true)
                        .fixed_decimals(0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.dents_params.depth, DENTS_DEPTH_RANGE)
                        .text("Depth")
                        .step_by(0.1)
                        .fixed_decimals(1),
                );
                if self.dents_params.is_noop() {
                    ui.label("Depth 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Deterministic fBm noise offsets the samples (dx/dy with depth); RGBA incl. alpha.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.dents_params = DentsParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_dents_dialog = false;
            self.apply_effect_to_active_layer(self.dents_params.into_spec());
        } else if cancel || !window_open {
            self.show_dents_dialog = false;
        }
    }

    /// Bevel (angle 0..=360, strength 0..=2).
    fn show_bevel_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Beveled")
            .id(egui::Id::new("vpaint_effect_bevel_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.bevel_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.bevel_params.angle_degrees,
                        BEVEL_ANGLE_RANGE,
                    )
                    .text("Angle")
                    .suffix("°")
                    .step_by(1.0)
                    .fixed_decimals(0),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.bevel_params.strength, BEVEL_STRENGTH_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.bevel_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Alpha Sobel edges are lightened/darkened depending on light direction; alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.bevel_params = BevelParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_bevel_dialog = false;
            self.apply_effect_to_active_layer(self.bevel_params.into_spec());
        } else if cancel || !window_open {
            self.show_bevel_dialog = false;
        }
    }

    /// Polar inversion (strength −4..=4).
    fn show_polar_inversion_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Polar Inversion")
            .id(egui::Id::new("vpaint_effect_polar_inversion_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.polar_inversion_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.polar_inversion_params.amount,
                        POLAR_INVERSION_AMOUNT_RANGE,
                    )
                    .text("Strength")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                if self.polar_inversion_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Radial inversion around the image center; RGBA incl. alpha is sampled.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.polar_inversion_params = PolarInversionParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_polar_inversion_dialog = false;
            self.apply_effect_to_active_layer(self.polar_inversion_params.into_spec());
        } else if cancel || !window_open {
            self.show_polar_inversion_dialog = false;
        }
    }

    /// Soften (strength 0..=1).
    fn show_soften_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Blur")
            .id(egui::Id::new("vpaint_effect_soften_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.soften_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.soften_params.amount, SOFTEN_AMOUNT_RANGE)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                if self.soften_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label("Gaussian blur with radius strength×8; alpha stays byte-identical.");
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.soften_params = SoftenParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_soften_dialog = false;
            self.apply_effect_to_active_layer(self.soften_params.into_spec());
        } else if cancel || !window_open {
            self.show_soften_dialog = false;
        }
    }

    /// Reduce noise (radius 1..=5, strength 0..=1).
    fn show_reduce_noise_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Reduce noise")
            .id(egui::Id::new("vpaint_effect_reduce_noise_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(360.0, 180.0))
            .scroll(true)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Target: active layer {} of {}",
                    self.doc.active_index() + 1,
                    self.doc.layers().len()
                ));
                if self.doc.selection().is_some() {
                    ui.label("Selection active: the effect is applied masked.");
                } else {
                    ui.label("Without a selection the whole layer is edited.");
                }
                self.effect_preview_section(ui, self.reduce_noise_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.reduce_noise_params.radius,
                        REDUCE_NOISE_RADIUS_RANGE,
                    )
                    .text("Radius"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.reduce_noise_params.strength,
                        REDUCE_NOISE_STRENGTH_RANGE,
                    )
                    .text("Strength")
                    .step_by(0.01)
                    .fixed_decimals(2),
                );
                if self.reduce_noise_params.is_noop() {
                    ui.label("Strength 0 = no change (no undo step).");
                } else {
                    ui.label(
                        "Edge-preserving weighted mean in window (2r+1)²; alpha stays byte-identical.",
                    );
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.reduce_noise_params = ReduceNoiseParams::default();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            self.show_reduce_noise_dialog = false;
            self.apply_effect_to_active_layer(self.reduce_noise_params.into_spec());
        } else if cancel || !window_open {
            self.show_reduce_noise_dialog = false;
        }
    }
}

pub(crate) fn effect_dialog_frame(
    ctx: &egui::Context,
    title: &str,
    id: &'static str,
    mut draw: impl FnMut(&mut egui::Ui) -> (bool, bool),
) -> (bool, bool) {
    let mut window_open = true;
    let mut apply = false;
    let mut cancel = false;
    egui::Window::new(title)
        .id(egui::Id::new(id))
        .collapsible(false)
        .resizable(true)
        .min_size(egui::vec2(360.0, 180.0))
        .scroll(true)
        .open(&mut window_open)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.screen_rect().center())
        .show(ctx, |ui| {
            ui.set_min_width(420.0);
            let (clicked_apply, clicked_cancel) = draw(ui);
            apply = clicked_apply;
            if clicked_cancel || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cancel = true;
            }
        });
    (apply, cancel || !window_open)
}

impl EditorApp {
    fn show_solarize_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Solarize", "vpaint_effect_solarize", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.solarize_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.solarize_params.threshold, 0.0..=1.0)
                    .text("Threshold")
                    .step_by(0.01)
                    .fixed_decimals(2),
            );
            ui.label(if self.solarize_params.is_noop() {
                "Threshold 1 = no change (no undo step)."
            } else {
                "Channels above the threshold are inverted. Alpha stays."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.solarize_params = SolarizeParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_solarize_dialog = false;
            self.apply_effect_to_active_layer(self.solarize_params.into_spec());
        } else if close {
            self.show_solarize_dialog = false;
        }
    }

    fn show_vibrance_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Vibrance", "vpaint_effect_vibrance", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.vibrance_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.vibrance_params.amount, -1.0..=1.0)
                    .text("Strength")
                    .step_by(0.01)
                    .fixed_decimals(2),
            );
            ui.label(if self.vibrance_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Boosts pale colors and flattens saturated ones. Alpha stays."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.vibrance_params = VibranceParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_vibrance_dialog = false;
            self.apply_effect_to_active_layer(self.vibrance_params.into_spec());
        } else if close {
            self.show_vibrance_dialog = false;
        }
    }

    fn show_colorize_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Colorize", "vpaint_effect_colorize", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.colorize_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.colorize_params.hue, 0.0..=360.0)
                    .text("Hue")
                    .step_by(1.0)
                    .fixed_decimals(0),
            );
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.colorize_params.saturation, 0.0..=1.0)
                    .text("Saturation")
                    .step_by(0.01)
                    .fixed_decimals(2),
            );
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.colorize_params.amount, 0.0..=1.0)
                    .text("Strength")
                    .step_by(0.01)
                    .fixed_decimals(2),
            );
            ui.label(if self.colorize_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Shifts to the hue and keeps the lightness. Alpha stays."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.colorize_params = ColorizeParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_colorize_dialog = false;
            self.apply_effect_to_active_layer(self.colorize_params.into_spec());
        } else if close {
            self.show_colorize_dialog = false;
        }
    }

    fn show_gradient_map_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Gradient Map", "vpaint_effect_gradient_map", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.gradient_map_params.into_spec());
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if crate::theme::small_button(ui, "Sepia").clicked() {
                        self.gradient_map_params.colors = [
                            Rgba8::BLACK,
                            Rgba8::opaque(70, 45, 30),
                            Rgba8::opaque(190, 140, 90),
                            Rgba8::WHITE,
                        ];
                    }
                    if crate::theme::small_button(ui, "Ocean").clicked() {
                        self.gradient_map_params.colors = [
                            Rgba8::BLACK,
                            Rgba8::opaque(20, 50, 100),
                            Rgba8::opaque(40, 180, 190),
                            Rgba8::WHITE,
                        ];
                    }
                    if crate::theme::small_button(ui, "Fire").clicked() {
                        self.gradient_map_params.colors = [
                            Rgba8::BLACK,
                            Rgba8::opaque(100, 20, 50),
                            Rgba8::opaque(240, 100, 30),
                            Rgba8::WHITE,
                        ];
                    }
                    if crate::theme::small_button(ui, "Default ramp").clicked() {
                        self.gradient_map_params.colors =
                            vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS;
                        self.gradient_map_params.positions =
                            vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS;
                    }
                });
                crate::theme::note_slider(ui.ctx());
                for index in 0..4 {
                    ui.horizontal(|ui| {
                        ui.label(["Shadow", "Middle 1", "Middle 2", "Highlight"][index]);
                        let color = self.gradient_map_params.colors[index];
                        let mut rgb = [color.r, color.g, color.b];
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            self.gradient_map_params.colors[index] =
                                Rgba8::opaque(rgb[0], rgb[1], rgb[2]);
                        }
                        match index {
                            0 => {
                                ui.weak("Luma 0");
                            }
                            1 => {
                                let maximum = self.gradient_map_params.positions[2];
                                crate::theme::note_slider(ui.ctx());
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.gradient_map_params.positions[1],
                                        0..=maximum,
                                    )
                                    .text("Position"),
                                );
                            }
                            2 => {
                                let minimum = self.gradient_map_params.positions[1];
                                crate::theme::note_slider(ui.ctx());
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.gradient_map_params.positions[2],
                                        minimum..=255,
                                    )
                                    .text("Position"),
                                );
                            }
                            _ => {
                                ui.weak("Luma 255");
                            }
                        }
                    });
                }
                ui.add(
                    egui::Slider::new(&mut self.gradient_map_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label(if self.gradient_map_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Maps Rec.601 luminance through four OkLab-interpolated stops. Alpha is preserved."
            });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.gradient_map_params = GradientMapParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_gradient_map_dialog = false;
            self.apply_effect_to_active_layer(self.gradient_map_params.into_spec());
        } else if close {
            self.show_gradient_map_dialog = false;
        }
    }

    fn show_oklch_tint_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "OkLCh Tint",
            "vpaint_effect_oklch_tint",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.oklch_tint_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.oklch_tint_params.hue, 0.0..=360.0)
                        .text("Target hue")
                        .suffix("°"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.oklch_tint_params.chroma, 0.0..=0.4)
                        .text("Chroma")
                        .fixed_decimals(3),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.oklch_tint_params.neutral_threshold, 0.0..=0.2)
                        .text("Neutral threshold")
                        .fixed_decimals(3),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.oklch_tint_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.checkbox(
                    &mut self.oklch_tint_params.neutrals_only,
                    "Tint neutral/gray pixels only",
                );
                ui.label(if self.oklch_tint_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Preserves OkLab L. Black/white stay neutral; out-of-gamut colors reduce chroma. Alpha is preserved."
            });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.oklch_tint_params = OklchTintParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_oklch_tint_dialog = false;
            self.apply_effect_to_active_layer(self.oklch_tint_params.into_spec());
        } else if close {
            self.show_oklch_tint_dialog = false;
        }
    }

    fn show_palette_map_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Palette Map",
            "vpaint_effect_palette_map",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.palette_map_params.into_spec());
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if crate::theme::small_button(ui, "Earth").clicked() {
                        self.palette_map_params.colors = [
                            Rgba8::BLACK,
                            Rgba8::opaque(55, 45, 40),
                            Rgba8::opaque(100, 75, 50),
                            Rgba8::opaque(150, 120, 75),
                            Rgba8::opaque(210, 180, 130),
                            Rgba8::WHITE,
                        ];
                    }
                    if crate::theme::small_button(ui, "Jewel").clicked() {
                        self.palette_map_params.colors = [
                            Rgba8::BLACK,
                            Rgba8::opaque(80, 20, 90),
                            Rgba8::opaque(20, 80, 150),
                            Rgba8::opaque(20, 150, 110),
                            Rgba8::opaque(220, 80, 80),
                            Rgba8::WHITE,
                        ];
                    }
                    if crate::theme::small_button(ui, "Default").clicked() {
                        self.palette_map_params.colors =
                            vpaint_core::recolor_effects::PALETTE_MAP_DEFAULT_COLORS;
                    }
                });
                crate::theme::note_slider(ui.ctx());
                for index in 0..6 {
                    ui.horizontal(|ui| {
                        ui.label(format!("Color {}", index + 1));
                        let color = self.palette_map_params.colors[index];
                        let mut rgb = [color.r, color.g, color.b];
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            self.palette_map_params.colors[index] =
                                Rgba8::opaque(rgb[0], rgb[1], rgb[2]);
                        }
                    });
                }
                ui.add(
                    egui::Slider::new(&mut self.palette_map_params.softness, 0.0..=1.0)
                        .text("Soft assignment"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.palette_map_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.checkbox(
                    &mut self.palette_map_params.preserve_luminance,
                    "Preserve source luminance",
                );
                ui.label("Soft nearest-palette assignment in OkLab. Neutral pixels use luminance distance; colored pixels also use chroma.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.palette_map_params = PaletteMapParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_palette_map_dialog = false;
            self.apply_effect_to_active_layer(self.palette_map_params.into_spec());
        } else if close {
            self.show_palette_map_dialog = false;
        }
    }

    fn show_color_transfer_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Color Transfer",
            "vpaint_effect_color_transfer",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.color_transfer_params.into_spec());
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.color_transfer_params.reference_path)
                            .hint_text("Reference image path")
                            .desired_width(300.0),
                    );
                    if crate::theme::button(ui, "Load Reference").clicked() {
                        self.load_color_transfer_reference();
                    }
                });
                if let Some(error) = &self.color_transfer_params.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                if let Some(moments) = self.color_transfer_params.moments {
                    ui.weak(format!(
                        "Reference means L/a/b: {:.3}, {:.3}, {:.3}; std: {:.3}, {:.3}, {:.3}",
                        moments[0], moments[1], moments[2], moments[3], moments[4], moments[5]
                    ));
                } else {
                    ui.weak("No reference statistics loaded; applying is a no-op.");
                }
                ui.checkbox(
                    &mut self.color_transfer_params.preserve_luminance,
                    "Preserve source luminance",
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.color_transfer_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label("Reinhard-style OkLab mean/std transfer with a 0.02 source chroma floor. Statistics are snapshotted for preview and undo.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.color_transfer_params = ColorTransferParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_color_transfer_dialog = false;
            self.apply_effect_to_active_layer(self.color_transfer_params.into_spec());
        } else if close {
            self.show_color_transfer_dialog = false;
        }
    }

    fn show_histogram_match_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Histogram Match",
            "vpaint_effect_histogram_match",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.histogram_match_params.into_spec());
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.histogram_match_params.reference_path)
                            .hint_text("Reference image path")
                            .desired_width(300.0),
                    );
                    if crate::theme::button(ui, "Load Reference").clicked() {
                        self.load_histogram_reference();
                    }
                });
                if let Some(error) = &self.histogram_match_params.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                if self.histogram_match_params.quantiles.is_some() {
                    ui.weak("Loaded 3 × 17 OkLab reference quantile knots (256-level source CDF).");
                } else {
                    ui.weak("No reference histogram loaded; applying is a no-op.");
                }
                ui.checkbox(
                    &mut self.histogram_match_params.preserve_luminance,
                    "Preserve source luminance",
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.histogram_match_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label("1D optimal-transport/quantile matching independently on OkLab L, a and b. Alpha is preserved.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.histogram_match_params = HistogramMatchParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_histogram_match_dialog = false;
            self.apply_effect_to_active_layer(self.histogram_match_params.into_spec());
        } else if close {
            self.show_histogram_match_dialog = false;
        }
    }

    fn show_cube_lut_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "3D LUT (.cube)",
            "vpaint_effect_cube_lut",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.cube_lut_params.into_spec());
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cube_lut_params.path)
                            .hint_text("Path to .cube LUT")
                            .desired_width(300.0),
                    );
                    if crate::theme::button(ui, "Load LUT").clicked() {
                        self.load_cube_lut_file();
                    }
                });
                crate::theme::note_slider(ui.ctx());
                if let Some(error) = &self.cube_lut_params.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                if let Some(lut) = self.cube_lut_params.lut {
                    ui.weak(format!("Loaded {}³ LUT (trilinear).", lut.size));
                } else {
                    ui.weak("No LUT loaded; applying is a no-op.");
                }
                ui.add(
                    egui::Slider::new(&mut self.cube_lut_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label("Supports standard LUT_3D_SIZE 2–4 and DOMAIN_MIN/MAX. Larger files are rejected clearly.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.cube_lut_params = CubeLutParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_cube_lut_dialog = false;
            self.apply_effect_to_active_layer(self.cube_lut_params.into_spec());
        } else if close {
            self.show_cube_lut_dialog = false;
        }
    }

    fn show_selective_chroma_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Selective Hue/Chroma",
            "vpaint_effect_selective_chroma",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.selective_chroma_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.selective_chroma_params.source_hue, 0.0..=360.0)
                        .text("Source hue")
                        .suffix("°"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.selective_chroma_params.hue_width, 1.0..=180.0)
                        .text("Soft hue width")
                        .suffix("°"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.selective_chroma_params.target_hue, 0.0..=360.0)
                        .text("Target hue")
                        .suffix("°"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.selective_chroma_params.chroma_scale, 0.0..=2.0)
                        .text("Chroma scale"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.selective_chroma_params.neutral_threshold,
                        0.0..=0.2,
                    )
                    .text("Neutral threshold")
                    .fixed_decimals(3),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.selective_chroma_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label("Recolors only the soft source-hue range and preserves OkLab L. Neutral gray is skipped; use OkLCh Tint to color gray.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.selective_chroma_params = SelectiveChromaParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_selective_chroma_dialog = false;
            self.apply_effect_to_active_layer(self.selective_chroma_params.into_spec());
        } else if close {
            self.show_selective_chroma_dialog = false;
        }
    }

    fn show_scanlines_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Scanlines", "vpaint_effect_scanlines", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.scanlines_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.scanlines_params.spacing,
                        SCANLINE_MIN_SPACING..=SCANLINE_MAX_SPACING,
                    )
                    .text("Spacing"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.scanlines_params.strength, 0.0..=1.0)
                        .text("Strength")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                ui.label(if self.scanlines_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "Darkens every n-th row. Alpha stays byte-identical."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.scanlines_params = ScanlinesParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_scanlines_dialog = false;
            self.apply_effect_to_active_layer(self.scanlines_params.into_spec());
        } else if close {
            self.show_scanlines_dialog = false;
        }
    }

    fn show_chromatic_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Chromatic Aberration",
            "vpaint_effect_chromatic",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.chromatic_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.chromatic_params.offset,
                        -CHROMATIC_MAX_OFFSET..=CHROMATIC_MAX_OFFSET,
                    )
                    .text("Offset")
                    .step_by(1.0)
                    .fixed_decimals(0),
                );
                ui.label(if self.chromatic_params.is_noop() {
                    "Offset 0 = no change (no undo step)."
                } else {
                    "Red comes from the left, blue from the right. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.chromatic_params = ChromaticParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_chromatic_dialog = false;
            self.apply_effect_to_active_layer(self.chromatic_params.into_spec());
        } else if close {
            self.show_chromatic_dialog = false;
        }
    }

    fn show_frosted_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Frosted Glass", "vpaint_effect_frosted", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.frosted_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.frosted_params.radius, 0..=FROSTED_MAX_RADIUS)
                        .text("Radius"),
                );
                ui.add(egui::DragValue::new(&mut self.frosted_params.seed).prefix("Seed "));
                ui.label(if self.frosted_params.is_noop() {
                "Radius 0 = no change (no undo step)."
            } else {
                "Each pixel fetches RGB from a hash neighbor. Alpha stays on the destination pixel."
            });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.frosted_params = FrostedParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_frosted_dialog = false;
            self.apply_effect_to_active_layer(self.frosted_params.into_spec());
        } else if close {
            self.show_frosted_dialog = false;
        }
    }

    fn show_wave_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Wave", "vpaint_effect_wave", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.wave_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(
                    &mut self.wave_params.wavelength,
                    WAVE_MIN_WAVELENGTH..=WAVE_MAX_WAVELENGTH,
                )
                .text("Wavelength"),
            );
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.wave_params.amplitude, 0..=WAVE_MAX_AMPLITUDE)
                    .text("Amplitude"),
            );
            ui.label(if self.wave_params.is_noop() {
                "Amplitude 0 = no change (no undo step)."
            } else {
                "Each row travels on a triangle wave. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.wave_params = WaveParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_wave_dialog = false;
            self.apply_effect_to_active_layer(self.wave_params.into_spec());
        } else if close {
            self.show_wave_dialog = false;
        }
    }

    fn show_kaleidoscope_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Kaleidoscope",
            "vpaint_effect_kaleidoscope",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.kaleidoscope_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.kaleidoscope_params.tile,
                        KALEIDO_MIN_TILE..=KALEIDO_MAX_TILE,
                    )
                    .text("Tile"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.kaleidoscope_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label(if self.kaleidoscope_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "The x axis is folded into a mirrored tile. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.kaleidoscope_params = KaleidoscopeParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_kaleidoscope_dialog = false;
            self.apply_effect_to_active_layer(self.kaleidoscope_params.into_spec());
        } else if close {
            self.show_kaleidoscope_dialog = false;
        }
    }

    fn show_halftone_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Halftone dots", "vpaint_effect_halftone", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.halftone_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.halftone_params.cell,
                        HALFTONE_MIN_CELL..=HALFTONE_MAX_CELL,
                    )
                    .text("Cell"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.halftone_params.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label(if self.halftone_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "Dark areas get larger dots. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.halftone_params = HalftoneParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_halftone_dialog = false;
            self.apply_effect_to_active_layer(self.halftone_params.into_spec());
        } else if close {
            self.show_halftone_dialog = false;
        }
    }

    fn show_duotone_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Duotone", "vpaint_effect_duotone", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.duotone_params.into_spec());
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Shadows:");
                let mut rgb = [
                    self.duotone_params.shadow_r,
                    self.duotone_params.shadow_g,
                    self.duotone_params.shadow_b,
                ];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.duotone_params.shadow_r = rgb[0];
                    self.duotone_params.shadow_g = rgb[1];
                    self.duotone_params.shadow_b = rgb[2];
                }
            });
            ui.horizontal(|ui| {
                ui.label("Licht:");
                let mut rgb = [
                    self.duotone_params.highlight_r,
                    self.duotone_params.highlight_g,
                    self.duotone_params.highlight_b,
                ];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.duotone_params.highlight_r = rgb[0];
                    self.duotone_params.highlight_g = rgb[1];
                    self.duotone_params.highlight_b = rgb[2];
                }
            });
            crate::theme::note_slider(ui.ctx());
            ui.add(egui::Slider::new(&mut self.duotone_params.amount, 0.0..=1.0).text("Strength"));
            ui.label(if self.duotone_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Brightness runs between the two colors. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.duotone_params = DuotoneParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_duotone_dialog = false;
            self.apply_effect_to_active_layer(self.duotone_params.into_spec());
        } else if close {
            self.show_duotone_dialog = false;
        }
    }

    fn show_slice_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Slice", "vpaint_effect_slice", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.slice_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.slice_params.band, SLICE_MIN_BAND..=SLICE_MAX_BAND)
                    .text("Band height"),
            );
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.slice_params.amount, 0..=SLICE_MAX_AMOUNT)
                    .text("Offset"),
            );
            ui.add(egui::DragValue::new(&mut self.slice_params.seed).prefix("Seed "));
            ui.label(if self.slice_params.is_noop() {
                "Offset 0 = no change (no undo step)."
            } else {
                "Each row band shifts by a hash offset. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.slice_params = SliceParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_slice_dialog = false;
            self.apply_effect_to_active_layer(self.slice_params.into_spec());
        } else if close {
            self.show_slice_dialog = false;
        }
    }

    fn show_thermal_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Warmth", "vpaint_effect_thermal", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.thermal_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(egui::Slider::new(&mut self.thermal_params.amount, 0.0..=1.0).text("Strength"));
            ui.label(if self.thermal_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Brightness is mapped to a false-color ramp. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.thermal_params = ThermalParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_thermal_dialog = false;
            self.apply_effect_to_active_layer(self.thermal_params.into_spec());
        } else if close {
            self.show_thermal_dialog = false;
        }
    }

    fn show_mirror_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Flip", "vpaint_effect_mirror", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.mirror_params.into_spec());
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Achse:");
                ui.selectable_value(&mut self.mirror_params.axis, 0, "Waagerecht");
                ui.selectable_value(&mut self.mirror_params.axis, 1, "Senkrecht");
            });
            crate::theme::note_slider(ui.ctx());
            ui.add(egui::Slider::new(&mut self.mirror_params.amount, 0.0..=1.0).text("Strength"));
            ui.label(if self.mirror_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "One half is folded onto the other. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.mirror_params = MirrorParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_mirror_dialog = false;
            self.apply_effect_to_active_layer(self.mirror_params.into_spec());
        } else if close {
            self.show_mirror_dialog = false;
        }
    }

    fn show_offset_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Offset", "vpaint_effect_offset", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.offset_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.offset_params.dx, -OFFSET_MAX..=OFFSET_MAX).text("X"),
            );
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.offset_params.dy, -OFFSET_MAX..=OFFSET_MAX).text("Y"),
            );
            ui.label(if self.offset_params.is_noop() {
                "Offset 0/0 = no change (no undo step)."
            } else {
                "The image wraps around to the other side. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.offset_params = OffsetParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_offset_dialog = false;
            self.apply_effect_to_active_layer(self.offset_params.into_spec());
        } else if close {
            self.show_offset_dialog = false;
        }
    }

    fn show_shear_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Shear", "vpaint_effect_shear", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.shear_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.shear_params.amount, -SHEAR_MAX..=SHEAR_MAX)
                    .text("Strength"),
            );
            ui.label(if self.shear_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Each row shifts by y * strength / 8. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.shear_params = ShearParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_shear_dialog = false;
            self.apply_effect_to_active_layer(self.shear_params.into_spec());
        } else if close {
            self.show_shear_dialog = false;
        }
    }

    fn show_ripple_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Ripple", "vpaint_effect_ripple", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.ripple_params.into_spec());
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(
                    &mut self.ripple_params.wavelength,
                    RIPPLE_MIN_WAVELENGTH..=RIPPLE_MAX_WAVELENGTH,
                )
                .text("Wavelength"),
            );
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.ripple_params.amplitude, 0..=RIPPLE_MAX_AMPLITUDE)
                    .text("Amplitude"),
            );
            ui.label(if self.ripple_params.is_noop() {
                "Amplitude 0 = no change (no undo step)."
            } else {
                "Rings around the center shift the row. Alpha stays on the destination pixel."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.ripple_params = RippleParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_ripple_dialog = false;
            self.apply_effect_to_active_layer(self.ripple_params.into_spec());
        } else if close {
            self.show_ripple_dialog = false;
        }
    }

    fn show_bayer_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Ordered dither", "vpaint_effect_bayer", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.bayer_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.bayer_params.levels,
                        BAYER_MIN_LEVELS..=BAYER_MAX_LEVELS,
                    )
                    .text("Levels"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.bayer_params.amount, 0.0..=1.0).text("Strength"),
                );
                ui.label(if self.bayer_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "4×4 Bayer dither onto the levels. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.bayer_params = BayerParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_bayer_dialog = false;
            self.apply_effect_to_active_layer(self.bayer_params.into_spec());
        } else if close {
            self.show_bayer_dialog = false;
        }
    }

    fn show_atkinson_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Atkinson Dither", "vpaint_effect_atkinson", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.atkinson_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.atkinson_params.threshold, 0.0..=1.0)
                        .text("Threshold"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.atkinson_params.amount, 0.0..=1.0).text("Strength"),
                );
                ui.checkbox(&mut self.atkinson_params.color, "Color (RGB)");
                ui.label(if self.atkinson_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "1-bit Atkinson: six neighbours receive 1/8 error each. Alpha is preserved."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.atkinson_params = AtkinsonParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_atkinson_dialog = false;
            self.apply_effect_to_active_layer(self.atkinson_params.into_spec());
        } else if close {
            self.show_atkinson_dialog = false;
        }
    }

    fn show_floyd_steinberg_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Floyd–Steinberg Dither",
            "vpaint_effect_floyd_steinberg",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.floyd_steinberg_params.into_spec());
                ui.separator();
                ui.add(
                    egui::Slider::new(&mut self.floyd_steinberg_params.threshold, 0.0..=1.0)
                        .text("Threshold"),
                );
                ui.add(
                    egui::Slider::new(&mut self.floyd_steinberg_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.checkbox(&mut self.floyd_steinberg_params.color, "Color (RGB)");
                ui.label("1-bit FS: 7/16 right, 3/16 down-left, 5/16 down, 1/16 down-right. Alpha preserved.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.floyd_steinberg_params = FloydSteinbergParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_floyd_steinberg_dialog = false;
            self.apply_effect_to_active_layer(self.floyd_steinberg_params.into_spec());
        } else if close {
            self.show_floyd_steinberg_dialog = false;
        }
    }
    fn show_palette_dither_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Palette Dither",
            "vpaint_effect_palette_dither",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.palette_dither_params.into_spec());
                ui.separator();
                egui::ComboBox::from_label("Palette")
                    .selected_text(if self.palette_dither_params.palette == 0 {
                        "Default 6"
                    } else {
                        "Extended 16"
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.palette_dither_params.palette,
                            0,
                            "Default 6",
                        );
                        ui.selectable_value(
                            &mut self.palette_dither_params.palette,
                            1,
                            "Extended 16",
                        );
                    });
                egui::ComboBox::from_label("Kernel")
                    .selected_text(if self.palette_dither_params.kernel == 0 {
                        "Floyd–Steinberg"
                    } else {
                        "Atkinson"
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.palette_dither_params.kernel,
                            0,
                            "Floyd–Steinberg",
                        );
                        ui.selectable_value(&mut self.palette_dither_params.kernel, 1, "Atkinson");
                    });
                ui.add(
                    egui::Slider::new(&mut self.palette_dither_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label(
                    "OkLab error diffusion onto the existing six-colour palette. Alpha preserved.",
                );
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.palette_dither_params = PaletteDitherParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_palette_dither_dialog = false;
            self.apply_effect_to_active_layer(self.palette_dither_params.into_spec());
        } else if close {
            self.show_palette_dither_dialog = false;
        }
    }
    fn show_blue_noise_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Blue-Noise Dither",
            "vpaint_effect_blue_noise",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.blue_noise_params.into_spec());
                ui.separator();
                ui.add(egui::Slider::new(&mut self.blue_noise_params.levels, 2..=4).text("Levels"));
                ui.add(
                    egui::Slider::new(&mut self.blue_noise_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.checkbox(&mut self.blue_noise_params.color, "Color (RGB)");
                ui.label("Fixed 64×64 void-and-cluster mask, 2–4 gray levels. CPU/GPU parity; alpha preserved.");
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.blue_noise_params = BlueNoiseParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_blue_noise_dialog = false;
            self.apply_effect_to_active_layer(self.blue_noise_params.into_spec());
        } else if close {
            self.show_blue_noise_dialog = false;
        }
    }

    fn show_block_shift_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Block Shift", "vpaint_effect_block_shift", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.block_shift_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.block_shift_params.cell,
                        BLOCK_MIN_CELL..=BLOCK_MAX_CELL,
                    )
                    .text("Cell"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.block_shift_params.amount, 0..=BLOCK_MAX_AMOUNT)
                        .text("Offset"),
                );
                ui.add(egui::DragValue::new(&mut self.block_shift_params.seed).prefix("Seed "));
                ui.label(if self.block_shift_params.is_noop() {
                    "Offset 0 = no change (no undo step)."
                } else {
                    "Each cell shifts by a hash offset. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.block_shift_params = BlockShiftParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_block_shift_dialog = false;
            self.apply_effect_to_active_layer(self.block_shift_params.into_spec());
        } else if close {
            self.show_block_shift_dialog = false;
        }
    }

    fn show_split_tone_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Split Tone",
            "vpaint_effect_split_tone",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.split_tone_params.into_spec());
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Shadows:");
                    let mut rgb = [
                        self.split_tone_params.shadow_r,
                        self.split_tone_params.shadow_g,
                        self.split_tone_params.shadow_b,
                    ];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        self.split_tone_params.shadow_r = rgb[0];
                        self.split_tone_params.shadow_g = rgb[1];
                        self.split_tone_params.shadow_b = rgb[2];
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Licht:");
                    let mut rgb = [
                        self.split_tone_params.highlight_r,
                        self.split_tone_params.highlight_g,
                        self.split_tone_params.highlight_b,
                    ];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        self.split_tone_params.highlight_r = rgb[0];
                        self.split_tone_params.highlight_g = rgb[1];
                        self.split_tone_params.highlight_b = rgb[2];
                    }
                });
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.split_tone_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label(if self.split_tone_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "Shadows and highlights are tinted, the midrange stays. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.split_tone_params = SplitToneParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_split_tone_dialog = false;
            self.apply_effect_to_active_layer(self.split_tone_params.into_spec());
        } else if close {
            self.show_split_tone_dialog = false;
        }
    }

    fn show_bleach_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(
            ctx,
            "Bleach Bypass",
            "vpaint_effect_bleach",
            |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.bleach_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.bleach_params.amount, 0.0..=1.0).text("Strength"),
                );
                ui.label(if self.bleach_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Contrast rises, then blends toward the luminance. Alpha stays on the destination pixel."
            });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.bleach_params = BleachParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            },
        );
        if apply {
            self.show_bleach_dialog = false;
            self.apply_effect_to_active_layer(self.bleach_params.into_spec());
        } else if close {
            self.show_bleach_dialog = false;
        }
    }

    fn show_cyanotype_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Cyanotype", "vpaint_effect_cyanotype", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.cyanotype_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.cyanotype_params.amount, 0.0..=1.0)
                        .text("Strength"),
                );
                ui.label(if self.cyanotype_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "Brightness is mapped to a fixed blue. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.cyanotype_params = CyanotypeParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_cyanotype_dialog = false;
            self.apply_effect_to_active_layer(self.cyanotype_params.into_spec());
        } else if close {
            self.show_cyanotype_dialog = false;
        }
    }

    fn show_night_window(&mut self, ctx: &egui::Context) {
        let (apply, close) =
            effect_dialog_frame(ctx, "Night Vision", "vpaint_effect_night", |ui| {
                self.effect_layer_caption(ui);
                self.effect_preview_section(ui, self.night_params.into_spec());
                ui.separator();
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.night_params.amount, 0.0..=1.0).text("Strength"),
                );
                ui.label(if self.night_params.is_noop() {
                    "Strength 0 = no change (no undo step)."
                } else {
                    "Green phosphor, every third row darker. Alpha stays on the destination pixel."
                });
                match effect_dialog_buttons(ui) {
                    EffectDialogClick::Reset => {
                        self.night_params = NightParams::default();
                        (false, false)
                    }
                    EffectDialogClick::Apply => (true, false),
                    EffectDialogClick::Cancel => (false, true),
                    EffectDialogClick::None => (false, false),
                }
            });
        if apply {
            self.show_night_dialog = false;
            self.apply_effect_to_active_layer(self.night_params.into_spec());
        } else if close {
            self.show_night_dialog = false;
        }
    }

    fn show_neonfy_window(&mut self, ctx: &egui::Context) {
        let (apply, close) = effect_dialog_frame(ctx, "Neonfy", "vpaint_effect_neonfy", |ui| {
            self.effect_layer_caption(ui);
            self.effect_preview_section(ui, self.neonfy_params.into_spec());
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Neon Blue").clicked() {
                    self.neonfy_params = NeonfyParams::default();
                }
                if ui.button("White Hot").clicked() {
                    self.neonfy_params = NeonfyParams {
                        strength: 1.0,
                        whiteness: 1.0,
                        neonization: 0.75,
                        cool_tint: 0.35,
                        glow: 0.6,
                    };
                }
                if ui.button("Strong Glow").clicked() {
                    self.neonfy_params = NeonfyParams {
                        strength: 1.0,
                        whiteness: 0.9,
                        neonization: 1.5,
                        cool_tint: 0.75,
                        glow: 2.2,
                    };
                }
            });
            crate::theme::note_slider(ui.ctx());
            ui.add(egui::Slider::new(&mut self.neonfy_params.strength, 0.0..=1.0).text("Strength"));
            ui.add(
                egui::Slider::new(&mut self.neonfy_params.whiteness, 0.0..=1.0).text("Whiteness"),
            );
            ui.add(
                egui::Slider::new(
                    &mut self.neonfy_params.neonization,
                    0.0..=NEONFY_EXTENDED_MAX,
                )
                .text("Neonization"),
            );
            ui.add(
                egui::Slider::new(&mut self.neonfy_params.cool_tint, 0.0..=1.0)
                    .text("Blue / cyan tint"),
            );
            ui.add(
                egui::Slider::new(&mut self.neonfy_params.glow, 0.0..=NEONFY_EXTENDED_MAX)
                    .text("Glow"),
            );
            ui.label(if self.neonfy_params.is_noop() {
                "Strength 0 = no change (no undo step)."
            } else {
                "Vivid colour, dark blue shadows, strong whites and bloom. Alpha is preserved."
            });
            match effect_dialog_buttons(ui) {
                EffectDialogClick::Reset => {
                    self.neonfy_params = NeonfyParams::default();
                    (false, false)
                }
                EffectDialogClick::Apply => (true, false),
                EffectDialogClick::Cancel => (false, true),
                EffectDialogClick::None => (false, false),
            }
        });
        if apply {
            self.show_neonfy_dialog = false;
            self.apply_effect_to_active_layer(self.neonfy_params.into_spec());
        } else if close {
            self.show_neonfy_dialog = false;
        }
    }

    pub(crate) fn effect_layer_caption(&self, ui: &mut egui::Ui) {
        ui.label(format!(
            "Target: active layer {} of {}",
            self.doc.active_index() + 1,
            self.doc.layers().len()
        ));
        if self.doc.selection().is_some() {
            ui.label("Selection active: the effect is applied masked.");
        } else {
            ui.label("Without a selection the whole layer is edited.");
        }
    }
}

pub(crate) enum EffectDialogClick {
    None,
    Reset,
    Apply,
    Cancel,
}

pub(crate) fn effect_dialog_buttons(ui: &mut egui::Ui) -> EffectDialogClick {
    effect_dialog_buttons_with_apply(ui, true)
}

/// Standard effect dialog action row with an optional disabled Apply button.
pub(crate) fn effect_dialog_buttons_with_apply(
    ui: &mut egui::Ui,
    can_apply: bool,
) -> EffectDialogClick {
    let mut click = EffectDialogClick::None;
    ui.horizontal(|ui| {
        if crate::theme::button(ui, "Reset").clicked() {
            click = EffectDialogClick::Reset;
        }
        if ui
            .add_enabled(can_apply, crate::theme::CornerButton::new("Apply"))
            .clicked()
        {
            click = EffectDialogClick::Apply;
        }
        if crate::theme::button(ui, "Cancel").clicked() {
            click = EffectDialogClick::Cancel;
        }
    });
    click
}
#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::geom::{Point, Rect};

    #[test]
    fn brightness_contrast_params_clamp_and_are_nan_safe() {
        let neutral = BrightnessContrastParams::default();
        assert_eq!(neutral.sanitized(), neutral);

        let params = BrightnessContrastParams {
            brightness: f32::NAN,
            contrast: f32::INFINITY,
        };
        let clean = params.sanitized();
        assert_eq!(clean.brightness, 0.0, "NaN must become the neutral value");
        assert_eq!(clean.contrast, 1.0, "infinity saturates to the range end");

        let params = BrightnessContrastParams {
            brightness: 5.0,
            contrast: -7.0,
        };
        let clean = params.sanitized();
        assert_eq!(clean.brightness, 1.0);
        assert_eq!(clean.contrast, -1.0);
        assert!(clean.brightness.is_finite() && clean.contrast.is_finite());
    }

    #[test]
    fn into_spec_matches_sanitized_parameters() {
        let params = BrightnessContrastParams {
            brightness: 9.0,
            contrast: -9.0,
        };
        match params.into_spec() {
            EffectSpec::BrightnessContrast {
                brightness,
                contrast,
            } => {
                assert_eq!(brightness, 1.0);
                assert_eq!(contrast, -1.0);
            }
            other => panic!("expected BrightnessContrast, got {other:?}"),
        }
        // Neutral dialog defaults are a no-op spec (no history entry).
        assert!(
            BrightnessContrastParams::default()
                .into_spec()
                .is_identity()
        );
    }

    #[test]
    fn recolor_effect_params_preview_mask_undo_and_dialogs() {
        let gradient = GradientMapParams {
            positions: [20, 220, 10, 0],
            colors: [Rgba8::BLACK, Rgba8::BLUE, Rgba8::RED, Rgba8::WHITE],
            amount: 2.0,
        }
        .sanitized();
        assert_eq!(gradient.positions, [0, 10, 220, 255]);
        assert_eq!(gradient.amount, 1.0);
        let tint = OklchTintParams {
            hue: -30.0,
            chroma: 2.0,
            neutral_threshold: -1.0,
            strength: f32::NAN,
            neutrals_only: true,
        }
        .sanitized();
        assert_eq!(tint.hue, 330.0);
        assert_eq!(tint.chroma, 0.4);
        assert_eq!(tint.neutral_threshold, 0.0);
        assert_eq!(tint.strength, 1.0);
        assert!(
            GradientMapParams {
                amount: 0.0,
                ..GradientMapParams::default()
            }
            .into_spec()
            .is_identity()
        );
        assert!(
            OklchTintParams {
                strength: 0.0,
                ..OklchTintParams::default()
            }
            .into_spec()
            .is_identity()
        );

        let mut app = EditorApp::test_new(vpaint_core::Document::new(4, 1));
        app.doc.active_layer_mut().surface = Surface::from_pixels(
            4,
            1,
            vec![
                Rgba8::new(0, 0, 0, 10),
                Rgba8::new(80, 80, 80, 20),
                Rgba8::new(160, 160, 160, 30),
                Rgba8::new(255, 255, 255, 40),
            ],
        )
        .expect("surface");
        let original = app.doc.active_layer().surface.clone();
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                4,
                1,
                Rect::new(1, 0, 1, 1),
            )));
        let spec = GradientMapParams::default().into_spec();
        assert_eq!(spec.mode_id(), 77);
        assert_eq!(spec.label(), "Gradient Map");
        assert!(!spec.runs_on_cpu_only());
        let preview =
            crate::preview::build_preview(&original, app.doc.selection(), &spec).expect("preview");
        let expected = vpaint_core::apply_masked(
            &original,
            &cpu_apply_effect(&original, &spec),
            app.doc.selection(),
        );
        assert_eq!(preview, expected);
        app.apply_effect_to_active_layer(spec);
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(
            app.doc.active_layer().surface.pixels()[0],
            original.pixels()[0]
        );
        assert_ne!(
            app.doc.active_layer().surface.pixels()[1],
            original.pixels()[1]
        );
        for (before, after) in original
            .pixels()
            .iter()
            .zip(app.doc.active_layer().surface.pixels())
        {
            assert_eq!(before.a, after.a);
        }
        app.undo();
        assert_eq!(app.doc.active_layer().surface, original);

        let tint_spec = OklchTintParams::default().into_spec();
        assert_eq!(tint_spec.mode_id(), 78);
        assert_eq!(tint_spec.label(), "OkLCh Tint");
        assert!(tint_spec.runs_on_cpu_only());
        app.apply_effect_to_active_layer(tint_spec);
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        app.apply_effect_to_active_layer(
            OklchTintParams {
                strength: 0.0,
                ..OklchTintParams::default()
            }
            .into_spec(),
        );
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.doc.active_layer().surface, original);

        app.open_gradient_map_dialog();
        assert!(app.show_gradient_map_dialog && app.any_effect_dialog_open());
        app.close_transient_dialogs();
        assert!(!app.show_gradient_map_dialog);
        app.open_oklch_tint_dialog();
        assert!(app.show_oklch_tint_dialog && app.any_effect_dialog_open());
        app.close_transient_dialogs();
        assert!(!app.show_oklch_tint_dialog);
        app.open_neonfy_dialog();
        assert!(app.show_neonfy_dialog && app.any_effect_dialog_open());
        app.close_transient_dialogs();
        assert!(!app.show_neonfy_dialog);
        assert_eq!(EffectSpec::COUNT, 99);
    }

    #[test]
    fn classical_recolor_effects_load_real_references_and_apply_safely() {
        let dir =
            std::env::temp_dir().join(format!("vpaint-classical-recolor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let reference_path = dir.join("reference.png");
        let reference = vpaint_core::Document::from_surface(
            Surface::from_pixels(
                2,
                1,
                vec![Rgba8::new(20, 80, 180, 255), Rgba8::new(230, 120, 40, 255)],
            )
            .expect("reference"),
            "reference",
        );
        vpaint_io::save_image(&reference, &reference_path).expect("reference PNG");

        let mut app = EditorApp::test_new(vpaint_core::Document::new(3, 1));
        app.doc.active_layer_mut().surface = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(180, 20, 10, 10),
                Rgba8::new(100, 100, 100, 20),
                Rgba8::new(240, 240, 240, 30),
            ],
        )
        .expect("surface");
        let original = app.doc.active_layer().surface.clone();

        app.open_color_transfer_dialog();
        app.color_transfer_params.reference_path = reference_path.display().to_string();
        app.load_color_transfer_reference();
        assert!(app.color_transfer_params.moments.is_some());
        assert!(app.color_transfer_params.error.is_none());
        let transfer = app.color_transfer_params.into_spec();
        assert_eq!(transfer.mode_id(), 80);
        assert!(transfer.runs_on_cpu_only());
        assert!(ColorTransferParams::default().into_spec().is_identity());

        app.open_histogram_match_dialog();
        app.histogram_match_params.reference_path = reference_path.display().to_string();
        app.load_histogram_reference();
        assert!(app.histogram_match_params.quantiles.is_some());
        let histogram = app.histogram_match_params.into_spec();
        assert_eq!(histogram.mode_id(), 81);
        assert!(HistogramMatchParams::default().into_spec().is_identity());

        let cube_path = dir.join("identity.cube");
        std::fs::write(
            &cube_path,
            "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1",
        )
        .expect("cube");
        app.open_cube_lut_dialog();
        app.cube_lut_params.path = cube_path.display().to_string();
        app.load_cube_lut_file();
        assert_eq!(app.cube_lut_params.lut.expect("loaded LUT").size, 2);
        assert!(app.cube_lut_params.error.is_none());
        let mut inverse = vpaint_core::identity_cube_lut(2);
        for color in &mut inverse.table[..8] {
            *color = Rgba8::opaque(255 - color.r, 255 - color.g, 255 - color.b);
        }
        app.cube_lut_params.lut = Some(inverse);
        let cube = app.cube_lut_params.into_spec();
        assert_eq!(cube.mode_id(), 82);
        assert!(CubeLutParams::default().into_spec().is_identity());

        let palette = PaletteMapParams::default().into_spec();
        assert_eq!(palette.mode_id(), 79);
        let selective = SelectiveChromaParams {
            source_hue: 40.0,
            hue_width: 180.0,
            ..SelectiveChromaParams::default()
        }
        .into_spec();
        assert_eq!(selective.mode_id(), 83);
        assert!(!cube.runs_on_cpu_only());
        assert!(!palette.runs_on_cpu_only());
        for spec in [transfer, histogram, selective] {
            assert!(spec.runs_on_cpu_only());
            let preview = crate::preview::build_preview(&original, None, &spec).expect("preview");
            assert_eq!(preview, cpu_apply_effect(&original, &spec));
        }

        app.apply_effect_to_active_layer(palette);
        assert_eq!(app.history.undo_len(), 1);
        for (before, after) in original
            .pixels()
            .iter()
            .zip(app.doc.active_layer().surface.pixels())
        {
            assert_eq!(before.a, after.a);
        }
        app.undo();
        app.apply_effect_to_active_layer(cube);
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, original);

        app.color_transfer_params.reference_path = dir.join("missing.png").display().to_string();
        app.load_color_transfer_reference();
        assert!(app.color_transfer_params.moments.is_none());
        assert!(app.color_transfer_params.error.is_some());
        app.cube_lut_params.path = reference_path.display().to_string();
        app.load_cube_lut_file();
        assert!(app.cube_lut_params.lut.is_none());
        assert!(app.cube_lut_params.error.is_some());
        app.close_transient_dialogs();
        assert!(
            !app.show_color_transfer_dialog
                && !app.show_histogram_match_dialog
                && !app.show_cube_lut_dialog
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blur_params_clamp_nan_and_identity() {
        assert_eq!(BlurParams::default().sanitized(), BlurParams::default());
        assert_eq!(
            BlurParams::default().into_spec(),
            EffectSpec::GaussianBlur { radius: 0.0 }
        );
        // Radius 0 = neutral: no undo step in the UI.
        assert!(BlurParams::default().into_spec().is_identity());

        let nan = BlurParams { radius: f32::NAN };
        assert_eq!(nan.sanitized(), BlurParams { radius: 0.0 });
        assert!(nan.into_spec().is_identity());

        let negative = BlurParams { radius: -5.0 };
        assert_eq!(negative.sanitized(), BlurParams { radius: 0.0 });

        let too_big = BlurParams { radius: 1_000.0 };
        assert_eq!(too_big.sanitized().radius, MAX_BLUR_RADIUS);
        assert_eq!(
            too_big.into_spec(),
            EffectSpec::GaussianBlur {
                radius: MAX_BLUR_RADIUS
            }
        );
        assert!(!too_big.into_spec().is_identity());

        let infinite = BlurParams {
            radius: f32::INFINITY,
        };
        assert_eq!(infinite.sanitized().radius, MAX_BLUR_RADIUS);

        // Radius < 0.5 rounds to kernel 0 -> byte-identical, so no undo.
        assert!(effect_is_noop(&BlurParams { radius: 0.3 }.into_spec()));
        assert!(!effect_is_noop(&BlurParams { radius: 0.5 }.into_spec()));
        assert!(effect_is_noop(
            &BrightnessContrastParams::default().into_spec()
        ));
        assert!(!effect_is_noop(&EffectSpec::Invert));
    }

    #[test]
    fn levels_params_clamp_and_neutral_is_noop() {
        let neutral = LevelsParams::default();
        assert_eq!(neutral.sanitized(), neutral);
        assert!(effect_is_noop(&neutral.into_spec()));

        let nan = LevelsParams {
            black: f32::NAN,
            white: f32::NAN,
            gamma: f32::NAN,
        };
        assert_eq!(nan.sanitized(), LevelsParams::default());

        let out_of_range = LevelsParams {
            black: -3.0,
            white: 4.0,
            gamma: 100.0,
        };
        let clean = out_of_range.sanitized();
        assert_eq!(clean.black, 0.0);
        assert_eq!(clean.white, 1.0);
        assert_eq!(clean.gamma, 10.0);
        assert!(!effect_is_noop(&clean.into_spec()));

        let levels_spec = LevelsParams {
            black: 0.2,
            white: 0.8,
            gamma: 1.0,
        }
        .into_spec();
        match levels_spec {
            EffectSpec::Levels { .. } => {}
            other => panic!("expected Levels, got {other:?}"),
        }
    }

    #[test]
    fn posterize_params_clamp_and_are_never_identity() {
        assert_eq!(PosterizeParams::default().levels, 8);
        assert_eq!(PosterizeParams { levels: 0 }.sanitized().levels, 2);
        assert_eq!(PosterizeParams { levels: 1 }.sanitized().levels, 2);
        assert_eq!(PosterizeParams { levels: 999 }.sanitized().levels, 32);
        // Posterize always quantizes -> not a no-op, not even at the default.
        assert!(!effect_is_noop(&PosterizeParams::default().into_spec()));
    }

    #[test]
    fn pixelate_edge_threshold_params_clamp_and_noop() {
        // Pixelate: block size 2..=64, default 8.
        assert_eq!(PixelateParams::default().size, 8);
        assert_eq!(PixelateParams { size: 0 }.sanitized().size, 2);
        assert_eq!(PixelateParams { size: 1 }.sanitized().size, 2);
        assert_eq!(PixelateParams { size: 999 }.sanitized().size, 64);
        assert!(!effect_is_noop(&PixelateParams::default().into_spec()));
        let pixelate_spec = PixelateParams { size: 4 }.into_spec();
        match pixelate_spec {
            EffectSpec::Pixelate { size } => assert_eq!(size, 4),
            other => panic!("expected Pixelate, got {other:?}"),
        }

        // Edges: strength 0..=4, NaN -> default 1. Strength 0 is NOT a no-op:
        // the Sobel magnitude is then 0 and the image turns black.
        assert_eq!(EdgeDetectParams::default().strength, 1.0);
        assert_eq!(
            EdgeDetectParams { strength: f32::NAN }.sanitized().strength,
            1.0
        );
        assert_eq!(
            EdgeDetectParams { strength: -2.0 }.sanitized().strength,
            0.0
        );
        assert_eq!(EdgeDetectParams { strength: 9.0 }.sanitized().strength, 4.0);
        assert!(!effect_is_noop(
            &EdgeDetectParams { strength: 0.0 }.into_spec()
        ));
        assert!(!effect_is_noop(&EdgeDetectParams::default().into_spec()));

        // Schwellenwert: Level 0..=1, NaN -> 0.5.
        assert_eq!(ThresholdParams::default().level, 0.5);
        assert_eq!(ThresholdParams { level: f32::NAN }.sanitized().level, 0.5);
        assert_eq!(ThresholdParams { level: -1.0 }.sanitized().level, 0.0);
        assert_eq!(ThresholdParams { level: 2.0 }.sanitized().level, 1.0);
        let spec = ThresholdParams { level: 0.3 }.into_spec();
        match spec {
            EffectSpec::Threshold { level } => assert!((level - 0.3).abs() < 1e-6),
            other => panic!("expected Threshold, got {other:?}"),
        }
    }

    #[test]
    fn noise_sharpen_emboss_params_clamp_and_noop() {
        // Noise: strength 0..=1, core default 0.25, colored (monochrome=false); NaN -> 0.
        let noise_default = NoiseParams::default();
        assert_eq!(noise_default.amount, NOISE_DEFAULT_AMOUNT);
        assert!(!noise_default.monochrome); // Core-Default: farbig
        assert_eq!(
            NoiseParams {
                amount: f32::NAN,
                monochrome: true
            }
            .sanitized()
            .amount,
            0.0
        );
        assert_eq!(
            NoiseParams {
                amount: -1.0,
                monochrome: false
            }
            .sanitized()
            .amount,
            0.0
        );
        assert_eq!(
            NoiseParams {
                amount: 2.0,
                monochrome: true
            }
            .sanitized()
            .amount,
            1.0
        );
        let noise_spec = NoiseParams {
            amount: 0.4,
            monochrome: false,
        }
        .into_spec();
        match noise_spec {
            EffectSpec::Noise { amount, monochrome } => {
                assert!((amount - 0.4).abs() < 1e-6);
                assert!(!monochrome);
            }
            other => panic!("expected Noise, got {other:?}"),
        }
        // amount 0 = neutral; the default is a real change.
        assert!(effect_is_noop(
            &NoiseParams {
                amount: 0.0,
                monochrome: true
            }
            .into_spec()
        ));
        assert!(!effect_is_noop(&NoiseParams::default().into_spec()));

        // Sharpen: strength 0..=10, default 1.0, NaN -> 0, 0 = neutral.
        assert_eq!(SharpenParams::default().amount, SHARPEN_DEFAULT_STRENGTH);
        assert_eq!(SharpenParams { amount: f32::NAN }.sanitized().amount, 0.0);
        assert_eq!(SharpenParams { amount: -3.0 }.sanitized().amount, 0.0);
        assert_eq!(SharpenParams { amount: 99.0 }.sanitized().amount, 10.0);
        assert!(SharpenParams { amount: 0.0 }.is_noop());
        assert!(effect_is_noop(&SharpenParams { amount: 0.0 }.into_spec()));
        assert!(!effect_is_noop(&SharpenParams::default().into_spec()));

        // Emboss: angle 0..=360 (NaN->45), strength 0..=10 (NaN->1), never a no-op.
        let emboss = EmbossParams::default();
        assert_eq!(emboss.angle, EMBOSS_DEFAULT_ANGLE);
        assert_eq!(emboss.strength, EMBOSS_DEFAULT_STRENGTH);
        assert!(!effect_is_noop(&emboss.into_spec()));
        let nan = EmbossParams {
            angle: f32::NAN,
            strength: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.angle, EMBOSS_DEFAULT_ANGLE);
        assert_eq!(nan.strength, EMBOSS_DEFAULT_STRENGTH);
        let clamped = EmbossParams {
            angle: 999.0,
            strength: 99.0,
        }
        .sanitized();
        assert_eq!(clamped.angle, 360.0);
        assert_eq!(clamped.strength, 10.0);
        let clamped = EmbossParams {
            angle: -5.0,
            strength: -3.0,
        }
        .sanitized();
        assert_eq!(clamped.angle, 0.0);
        assert_eq!(clamped.strength, 0.0);
        // Even strength 0 stays an effect (gray), never identity.
        assert!(!effect_is_noop(
            &EmbossParams {
                angle: 0.0,
                strength: 0.0
            }
            .into_spec()
        ));
        let spec = EmbossParams {
            angle: 120.0,
            strength: 2.5,
        }
        .into_spec();
        match spec {
            EffectSpec::DirectionalEmboss { angle, strength } => {
                assert_eq!(angle, 120.0);
                assert_eq!(strength, 2.5);
            }
            other => panic!("expected Emboss, got {other:?}"),
        }
    }

    #[test]
    fn curves_params_identity_and_noop() {
        let params = CurvesParams::default();
        assert_eq!(params.points, CURVES_IDENTITY);
        assert!(params.is_identity());
        assert!(effect_is_noop(&params.into_spec()));
        match params.into_spec() {
            EffectSpec::Curves { points } => assert_eq!(points, CURVES_IDENTITY),
            other => panic!("expected Curves, got {other:?}"),
        }

        // A changed point is no longer a no-op.
        let mut custom = params;
        custom.points[2] = 200;
        assert!(!custom.is_identity());
        assert!(!effect_is_noop(&custom.into_spec()));
        match custom.into_spec() {
            EffectSpec::Curves { points } => assert_eq!(points, [0, 64, 200, 192, 255]),
            other => panic!("expected Curves, got {other:?}"),
        }

        // Reset restores the identity.
        custom.reset();
        assert!(custom.is_identity());
        assert_eq!(custom.points, CURVES_IDENTITY);
    }

    #[test]
    fn glow_params_clamp_and_noop() {
        let defaults = GlowParams::default();
        assert_eq!(defaults.radius, GLOW_DEFAULT_RADIUS);
        assert_eq!(defaults.intensity, GLOW_DEFAULT_INTENSITY);
        assert_eq!(defaults.sanitized(), defaults);
        assert!(!effect_is_noop(&defaults.into_spec()));

        // Radius NaN -> 0, Intensity NaN -> Default 1; Ranges geklemmt.
        let nan = GlowParams {
            radius: f32::NAN,
            intensity: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.radius, 0.0);
        assert_eq!(nan.intensity, GLOW_DEFAULT_INTENSITY);
        assert!(effect_is_noop(&nan.into_spec()), "radius 0 = identity");

        let out_of_range = GlowParams {
            radius: -5.0,
            intensity: 99.0,
        }
        .sanitized();
        assert_eq!(out_of_range.radius, 0.0);
        assert_eq!(out_of_range.intensity, *GLOW_INTENSITY_RANGE.end());
        assert!(effect_is_noop(&out_of_range.into_spec()));

        // Intensity 0 = identity; radius 64/intensity 4 = full effect.
        assert!(effect_is_noop(
            &GlowParams {
                radius: 8.0,
                intensity: 0.0
            }
            .into_spec()
        ));
        let full = GlowParams {
            radius: 64.0,
            intensity: 4.0,
        }
        .into_spec();
        match full {
            EffectSpec::Glow { radius, intensity } => {
                assert_eq!(radius, 64.0);
                assert_eq!(intensity, 4.0);
            }
            other => panic!("expected Glow, got {other:?}"),
        }
        assert!(!effect_is_noop(&full));
    }

    #[test]
    fn oil_paint_params_clamp_and_spec() {
        let defaults = OilPaintParams::default();
        assert_eq!(defaults.brush_size, OIL_BRUSH_SIZE_DEFAULT);
        assert_eq!(defaults.sanitized(), defaults);
        // Brush size is never identity (1..=8).
        assert!(!effect_is_noop(&defaults.into_spec()));

        // 0 -> 1, too large -> 8.
        assert_eq!(
            OilPaintParams { brush_size: 0 }.sanitized().brush_size,
            OIL_BRUSH_SIZE_MIN
        );
        assert_eq!(
            OilPaintParams { brush_size: 99 }.sanitized().brush_size,
            OIL_BRUSH_SIZE_MAX
        );
        let spec = OilPaintParams { brush_size: 2 }.into_spec();
        match spec {
            EffectSpec::OilPaint { brush_size } => assert_eq!(brush_size, 2),
            other => panic!("expected OilPaint, got {other:?}"),
        }
        for size in OIL_BRUSH_SIZE_MIN..=OIL_BRUSH_SIZE_MAX {
            assert!(
                !effect_is_noop(&OilPaintParams { brush_size: size }.into_spec()),
                "brush size {size} must not be a no-op"
            );
        }
    }

    #[test]
    fn motion_blur_params_clamp_and_noop() {
        let defaults = MotionBlurParams::default();
        assert_eq!(defaults.distance, MOTION_BLUR_DEFAULT_DISTANCE);
        assert_eq!(defaults.angle, MOTION_BLUR_DEFAULT_ANGLE);
        assert_eq!(defaults.sanitized(), defaults);
        assert!(!effect_is_noop(&defaults.into_spec()));

        // NaN -> 0/0, Ranges geklemmt.
        let nan = MotionBlurParams {
            distance: f32::NAN,
            angle: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.distance, 0.0);
        assert_eq!(nan.angle, 0.0);
        assert!(effect_is_noop(&nan.into_spec()), "distance 0 = identity");

        let clamped = MotionBlurParams {
            distance: 999.0,
            angle: -20.0,
        }
        .sanitized();
        assert_eq!(clamped.distance, *MOTION_BLUR_DISTANCE_RANGE.end());
        assert_eq!(clamped.angle, *MOTION_BLUR_ANGLE_RANGE.start());
        assert_eq!(
            MotionBlurParams {
                distance: 4.0,
                angle: 400.0
            }
            .sanitized()
            .angle,
            *MOTION_BLUR_ANGLE_RANGE.end()
        );
        assert!(effect_is_noop(
            &MotionBlurParams {
                distance: 0.4,
                angle: 90.0
            }
            .into_spec()
        ));
        let spec = MotionBlurParams {
            distance: 12.0,
            angle: 45.0,
        }
        .into_spec();
        match spec {
            EffectSpec::MotionBlur { distance, angle } => {
                assert_eq!(distance, 12.0);
                assert_eq!(angle, 45.0);
            }
            other => panic!("expected MotionBlur, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));
    }

    #[test]
    fn pencil_sketch_params_clamp_and_never_noop() {
        let defaults = PencilSketchParams::default();
        assert_eq!(defaults.strength, PENCIL_DEFAULT_STRENGTH);
        assert_eq!(defaults.sanitized(), defaults);
        assert!(!effect_is_noop(&defaults.into_spec()));

        // NaN -> Default 1, Ranges 0..=4 geklemmt.
        let nan = PencilSketchParams { strength: f32::NAN }.sanitized();
        assert_eq!(nan.strength, PENCIL_DEFAULT_STRENGTH);
        assert_eq!(
            PencilSketchParams { strength: -3.0 }.sanitized().strength,
            0.0
        );
        assert_eq!(
            PencilSketchParams { strength: 9.0 }.sanitized().strength,
            *PENCIL_STRENGTH_RANGE.end()
        );
        for strength in [0.0, 1.0, 2.5, 4.0] {
            assert!(
                !effect_is_noop(&PencilSketchParams { strength }.into_spec()),
                "strength {strength} must not be a no-op"
            );
        }
        let spec = PencilSketchParams { strength: 2.0 }.into_spec();
        match spec {
            EffectSpec::PencilSketch { strength } => assert_eq!(strength, 2.0),
            other => panic!("expected PencilSketch, got {other:?}"),
        }
    }

    #[test]
    fn hue_saturation_params_clamp_and_noop() {
        let defaults = HueSaturationParams::default();
        assert_eq!(
            defaults,
            HueSaturationParams {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0
            }
        );
        assert!(defaults.is_identity());
        assert!(effect_is_noop(&defaults.into_spec()));
        assert_eq!(defaults.sanitized(), defaults);

        // NaN -> 0, Bereiche geklemmt.
        let nan = HueSaturationParams {
            hue: f32::NAN,
            saturation: f32::NAN,
            lightness: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.hue, 0.0);
        assert_eq!(nan.saturation, 0.0);
        assert_eq!(nan.lightness, 0.0);
        assert!(effect_is_noop(&nan.into_spec()));

        let clamped = HueSaturationParams {
            hue: 999.0,
            saturation: -5.0,
            lightness: 3.0,
        }
        .sanitized();
        assert_eq!(clamped.hue, *HUE_RANGE.end());
        assert_eq!(clamped.saturation, *SATURATION_RANGE.start());
        assert_eq!(clamped.lightness, *SATURATION_RANGE.end());
        assert!(!clamped.is_identity());

        // Every individual change is an effect.
        for params in [
            HueSaturationParams {
                hue: 45.0,
                saturation: 0.0,
                lightness: 0.0,
            },
            HueSaturationParams {
                hue: 0.0,
                saturation: 0.5,
                lightness: 0.0,
            },
            HueSaturationParams {
                hue: 0.0,
                saturation: 0.0,
                lightness: -0.5,
            },
        ] {
            assert!(!effect_is_noop(&params.into_spec()));
        }
        let spec = HueSaturationParams {
            hue: -90.0,
            saturation: 0.25,
            lightness: -0.25,
        }
        .into_spec();
        match spec {
            EffectSpec::HueSaturation {
                hue,
                saturation,
                lightness,
            } => {
                assert_eq!(hue, -90.0);
                assert_eq!(saturation, 0.25);
                assert_eq!(lightness, -0.25);
            }
            other => panic!("expected HueSaturation, got {other:?}"),
        }
    }

    #[test]
    fn masked_effect_without_selection_returns_full_effect() {
        let base = Surface::new(4, 4, vpaint_core::Rgba8::BLACK);
        let effected = Surface::new(4, 4, vpaint_core::Rgba8::WHITE);
        let result = compose_masked_effect(&base, &effected, None).expect("same size");
        assert_eq!(result, effected);
    }

    #[test]
    fn masked_effect_keeps_outside_original() {
        let width = 8;
        let height = 8;
        let base = Surface::new(width, height, vpaint_core::Rgba8::BLACK);
        let effected = Surface::new(width, height, vpaint_core::Rgba8::WHITE);
        let selection = Selection::rectangle(width, height, Rect::new(2, 2, 4, 4));
        let result = compose_masked_effect(&base, &effected, Some(&selection)).expect("same size");

        // Outside: original black.
        for p in [Point::new(0, 0), Point::new(7, 7), Point::new(2, 0)] {
            assert_eq!(result.get(p), Some(vpaint_core::Rgba8::BLACK), "p={p:?}");
        }
        // Inside: fully effected white.
        for p in [Point::new(2, 2), Point::new(5, 5)] {
            assert_eq!(result.get(p), Some(vpaint_core::Rgba8::WHITE), "p={p:?}");
        }
    }

    #[test]
    fn masked_effect_blends_partial_coverage() {
        let width = 9;
        let height = 9;
        let base = Surface::new(width, height, vpaint_core::Rgba8::BLACK);
        let effected = Surface::new(width, height, vpaint_core::Rgba8::WHITE);
        let selection = Selection::ellipse(width, height, Rect::new(1, 1, 7, 7));
        let result = compose_masked_effect(&base, &effected, Some(&selection)).expect("same size");

        // Find a pixel with partial coverage at the ellipse edge and check the
        // blend lands strictly between base (0) and effected (255).
        let mut partial = None;
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let p = Point::new(x, y);
                let coverage = selection.coverage(p);
                if (32..=224).contains(&coverage) {
                    partial = Some((p, coverage));
                    break;
                }
            }
            if partial.is_some() {
                break;
            }
        }
        let (point, coverage) = partial.expect("ellipse selection has a partial edge pixel");
        let value = result.get(point).expect("pixel exists").r;
        assert!(
            value > 0 && value < 255,
            "partial coverage {coverage} must blend, got {value} at {point:?}"
        );
    }

    #[test]
    fn size_mismatch_is_rejected() {
        let base = Surface::new(4, 4, vpaint_core::Rgba8::BLACK);
        let effected = Surface::new(5, 4, vpaint_core::Rgba8::WHITE);
        assert!(compose_masked_effect(&base, &effected, None).is_none());
    }
    #[test]
    fn exposure_temperature_desaturate_params_and_noop() {
        // Exposure: default 0, clamp −5..=5, NaN -> 0, 0 = no-op.
        let exposure = ExposureParams::default();
        assert_eq!(exposure.amount, 0.0);
        assert!(exposure.is_noop());
        assert!(effect_is_noop(&exposure.into_spec()));
        let clamped = ExposureParams { amount: 99.0 }.sanitized();
        assert_eq!(clamped.amount, *EXPOSURE_RANGE.end());
        let clamped = ExposureParams { amount: -99.0 }.sanitized();
        assert_eq!(clamped.amount, *EXPOSURE_RANGE.start());
        assert_eq!(ExposureParams { amount: f32::NAN }.sanitized().amount, 0.0);
        assert!(!ExposureParams { amount: 1.5 }.is_noop());
        let spec = ExposureParams { amount: 2.0 }.into_spec();
        match spec {
            EffectSpec::Exposure { amount } => assert_eq!(amount, 2.0),
            other => panic!("expected Exposure, got {other:?}"),
        }

        // Temperature/tint: both 0 = no-op, clamp/NaN.
        let neutral = TemperatureTintParams::default();
        assert!(neutral.is_noop());
        assert!(effect_is_noop(&neutral.into_spec()));
        let clamped = TemperatureTintParams {
            temperature: 5.0,
            tint: -5.0,
        }
        .sanitized();
        assert_eq!(clamped.temperature, *TEMPERATURE_TINT_RANGE.end());
        assert_eq!(clamped.tint, *TEMPERATURE_TINT_RANGE.start());
        let nan = TemperatureTintParams {
            temperature: f32::NAN,
            tint: f32::NAN,
        }
        .sanitized();
        assert_eq!((nan.temperature, nan.tint), (0.0, 0.0));
        assert!(
            !TemperatureTintParams {
                temperature: 0.5,
                tint: 0.0
            }
            .is_noop()
        );
        let spec = TemperatureTintParams {
            temperature: 0.25,
            tint: -0.5,
        }
        .into_spec();
        match spec {
            EffectSpec::TemperatureTint { temperature, tint } => {
                assert_eq!(temperature, 0.25);
                assert_eq!(tint, -0.5);
            }
            other => panic!("expected TemperatureTint, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));

        // Desaturate: 0..=1, NaN -> 0, 0 = no-op.
        assert!(DesaturateParams::default().is_noop());
        assert!(effect_is_noop(&DesaturateParams::default().into_spec()));
        assert_eq!(
            DesaturateParams { amount: 5.0 }.sanitized().amount,
            *DESATURATE_RANGE.end()
        );
        assert_eq!(DesaturateParams { amount: -2.0 }.sanitized().amount, 0.0);
        assert_eq!(
            DesaturateParams { amount: f32::NAN }.sanitized().amount,
            0.0
        );
        let spec = DesaturateParams { amount: 0.75 }.into_spec();
        match spec {
            EffectSpec::Desaturate { amount } => assert_eq!(amount, 0.75),
            other => panic!("expected Desaturate, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));

        // Inverting alpha is never a no-op.
        assert!(!effect_is_noop(&EffectSpec::InvertAlpha));
    }
    #[test]
    fn vignette_params_clamp_and_noop() {
        let defaults = VignetteParams::default();
        assert_eq!(defaults.amount, VIGNETTE_DEFAULT_AMOUNT);
        assert_eq!(defaults.radius, VIGNETTE_DEFAULT_RADIUS);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(defaults.sanitized(), defaults);
        assert!(
            VignetteParams {
                amount: 0.0,
                radius: 0.5
            }
            .is_noop()
        );

        // NaN: amount -> 0, radius -> 0.5; Ranges geklemmt.
        let nan = VignetteParams {
            amount: f32::NAN,
            radius: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.amount, 0.0);
        assert_eq!(nan.radius, VIGNETTE_DEFAULT_RADIUS);
        assert!(effect_is_noop(&nan.into_spec()));

        let clamped = VignetteParams {
            amount: 5.0,
            radius: -3.0,
        }
        .sanitized();
        assert_eq!(clamped.amount, *VIGNETTE_RANGE.end());
        assert_eq!(clamped.radius, *VIGNETTE_RANGE.start());
        assert!(!clamped.is_noop());
        assert!(!effect_is_noop(&clamped.into_spec()));

        // Strength > 0 at any radius is an effect.
        let spec = VignetteParams {
            amount: 0.75,
            radius: 0.25,
        }
        .into_spec();
        match spec {
            EffectSpec::Vignette { amount, radius } => {
                assert_eq!(amount, 0.75);
                assert_eq!(radius, 0.25);
            }
            other => panic!("expected Vignette, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));
    }
    #[test]
    fn ink_sketch_and_clouds_params() {
        // Ink sketch: default 1.0, NaN -> 1.0, clamp 0..=4, 0 = no-op.
        let defaults = InkSketchParams::default();
        assert_eq!(defaults.strength, INK_SKETCH_DEFAULT_STRENGTH);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            InkSketchParams { strength: f32::NAN }.sanitized().strength,
            INK_SKETCH_DEFAULT_STRENGTH
        );
        assert_eq!(
            InkSketchParams { strength: -3.0 }.sanitized().strength,
            *INK_SKETCH_STRENGTH_RANGE.start()
        );
        assert_eq!(
            InkSketchParams { strength: 99.0 }.sanitized().strength,
            *INK_SKETCH_STRENGTH_RANGE.end()
        );
        assert!(InkSketchParams { strength: 0.0 }.is_noop());
        assert!(effect_is_noop(
            &InkSketchParams { strength: 0.0 }.into_spec()
        ));
        let spec = InkSketchParams { strength: 2.5 }.into_spec();
        match spec {
            EffectSpec::InkSketch { strength } => assert_eq!(strength, 2.5),
            other => panic!("expected InkSketch, got {other:?}"),
        }

        // Clouds: default 64/0, NaN scale -> 64, clamp 4..=256, seed stays.
        assert_eq!(CloudsParams::default().scale, CLOUDS_DEFAULT_SCALE);
        assert_eq!(CloudsParams::default().seed, CLOUDS_DEFAULT_SEED);
        assert_eq!(
            CloudsParams {
                scale: f32::NAN,
                seed: 7
            }
            .sanitized()
            .scale,
            CLOUDS_DEFAULT_SCALE
        );
        assert_eq!(
            CloudsParams {
                scale: 1.0,
                seed: 7
            }
            .sanitized()
            .scale,
            *CLOUDS_SCALE_RANGE.start()
        );
        assert_eq!(
            CloudsParams {
                scale: 9999.0,
                seed: 7
            }
            .sanitized()
            .scale,
            *CLOUDS_SCALE_RANGE.end()
        );
        let spec = CloudsParams {
            scale: 32.0,
            seed: 123_456,
        }
        .into_spec();
        match spec {
            EffectSpec::Clouds { scale, seed } => {
                assert_eq!(scale, 32.0);
                assert_eq!(seed, 123_456);
            }
            other => panic!("expected Clouds, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));
    }
    #[test]
    fn drop_shadow_params_clamp_and_noop() {
        let defaults = DropShadowParams::default();
        assert_eq!((defaults.offset_x, defaults.offset_y), (4, 4));
        assert_eq!(defaults.radius, 6.0);
        assert!((defaults.opacity - 0.5).abs() < 1e-6);
        assert_eq!(defaults.color, Rgba8::BLACK);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));

        // Offsets/radius/opacity are clamped; NaN cases.
        let clamped = DropShadowParams {
            offset_x: 99_999,
            offset_y: -99_999,
            radius: 999.0,
            opacity: -5.0,
            color: Rgba8::new(1, 2, 3, 200),
        }
        .sanitized();
        assert_eq!(clamped.offset_x, DROP_SHADOW_OFFSET_LIMIT);
        assert_eq!(clamped.offset_y, -DROP_SHADOW_OFFSET_LIMIT);
        assert_eq!(clamped.radius, *DROP_SHADOW_RADIUS_RANGE.end());
        assert_eq!(clamped.opacity, *DROP_SHADOW_OPACITY_RANGE.start());
        assert!(effect_is_noop(&clamped.into_spec()));

        let nan = DropShadowParams {
            radius: f32::NAN,
            opacity: f32::NAN,
            ..DropShadowParams::default()
        }
        .sanitized();
        assert_eq!(nan.radius, 0.0);
        assert_eq!(nan.opacity, 1.0);

        // Opacity 0 or a shadow color with alpha 0 = no shadow.
        assert!(
            DropShadowParams {
                opacity: 0.0,
                ..DropShadowParams::default()
            }
            .is_noop()
        );
        assert!(
            DropShadowParams {
                color: Rgba8::new(0, 0, 0, 0),
                ..DropShadowParams::default()
            }
            .is_noop()
        );

        let spec = DropShadowParams {
            offset_x: -3,
            offset_y: 5,
            radius: 12.0,
            opacity: 0.75,
            color: Rgba8::new(10, 20, 30, 160),
        }
        .into_spec();
        match spec {
            EffectSpec::DropShadow {
                offset_x,
                offset_y,
                radius,
                opacity,
                color,
            } => {
                assert_eq!((offset_x, offset_y), (-3, 5));
                assert_eq!(radius, 12.0);
                assert_eq!(opacity, 0.75);
                assert_eq!(color, Rgba8::new(10, 20, 30, 160));
            }
            other => panic!("expected DropShadow, got {other:?}"),
        }
    }
    #[test]
    fn outline_params_clamp_and_noop() {
        let defaults = OutlineParams::default();
        assert_eq!(defaults.width, OUTLINE_DEFAULT_WIDTH);
        assert_eq!(defaults.color, Rgba8::BLACK);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(defaults.sanitized(), defaults);

        // 0 -> 1, too large -> 64, alpha 0 = invisible.
        assert_eq!(
            OutlineParams {
                width: 0,
                color: Rgba8::BLACK
            }
            .sanitized()
            .width,
            *OUTLINE_WIDTH_RANGE.start()
        );
        assert_eq!(
            OutlineParams {
                width: 999,
                color: Rgba8::BLACK
            }
            .sanitized()
            .width,
            *OUTLINE_WIDTH_RANGE.end()
        );
        assert!(
            OutlineParams {
                width: 4,
                color: Rgba8::new(1, 2, 3, 0)
            }
            .is_noop()
        );

        let spec = OutlineParams {
            width: 12,
            color: Rgba8::new(10, 20, 30, 200),
        }
        .into_spec();
        match spec {
            EffectSpec::Outline { width, color } => {
                assert_eq!(width, 12);
                assert_eq!(color, Rgba8::new(10, 20, 30, 200));
            }
            other => panic!("expected Outline, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));
    }
    #[test]
    fn radial_and_zoom_blur_params_clamp_and_noop() {
        // Radial: Default 15°, NaN -> 15, Clamp 0..=360, 0 = NoOp.
        let defaults = RadialBlurParams::default();
        assert_eq!(defaults.angle_degrees, RADIAL_BLUR_DEFAULT_ANGLE);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            RadialBlurParams {
                angle_degrees: f32::NAN
            }
            .sanitized()
            .angle_degrees,
            RADIAL_BLUR_DEFAULT_ANGLE
        );
        assert_eq!(
            RadialBlurParams {
                angle_degrees: 999.0
            }
            .sanitized()
            .angle_degrees,
            *RADIAL_BLUR_ANGLE_RANGE.end()
        );
        assert_eq!(
            RadialBlurParams {
                angle_degrees: -5.0
            }
            .sanitized()
            .angle_degrees,
            0.0
        );
        assert!(effect_is_noop(
            &RadialBlurParams { angle_degrees: 0.0 }.into_spec()
        ));
        let spec = RadialBlurParams {
            angle_degrees: 90.0,
        }
        .into_spec();
        match spec {
            EffectSpec::RadialBlur { angle_degrees } => assert_eq!(angle_degrees, 90.0),
            other => panic!("expected RadialBlur, got {other:?}"),
        }

        // Zoom: Default 0.1, NaN -> 0.1, Clamp 0..=1, 0 = NoOp.
        let defaults = ZoomBlurParams::default();
        assert_eq!(defaults.amount, ZOOM_BLUR_DEFAULT_AMOUNT);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            ZoomBlurParams { amount: f32::NAN }.sanitized().amount,
            ZOOM_BLUR_DEFAULT_AMOUNT
        );
        assert_eq!(
            ZoomBlurParams { amount: 99.0 }.sanitized().amount,
            *ZOOM_BLUR_AMOUNT_RANGE.end()
        );
        assert_eq!(ZoomBlurParams { amount: -2.0 }.sanitized().amount, 0.0);
        assert!(effect_is_noop(&ZoomBlurParams { amount: 0.0 }.into_spec()));
        let spec = ZoomBlurParams { amount: 0.5 }.into_spec();
        match spec {
            EffectSpec::ZoomBlur { amount } => assert_eq!(amount, 0.5),
            other => panic!("expected ZoomBlur, got {other:?}"),
        }
    }
    #[test]
    fn bulge_and_twist_params_clamp_and_noop() {
        // Bulge: default 0.5, NaN -> 0, clamp −1..=1, 0 = no-op.
        let defaults = BulgeParams::default();
        assert_eq!(defaults.amount, BULGE_DEFAULT_AMOUNT);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(BulgeParams { amount: f32::NAN }.sanitized().amount, 0.0);
        assert_eq!(
            BulgeParams { amount: 99.0 }.sanitized().amount,
            *BULGE_AMOUNT_RANGE.end()
        );
        assert_eq!(
            BulgeParams { amount: -99.0 }.sanitized().amount,
            *BULGE_AMOUNT_RANGE.start()
        );
        assert!(BulgeParams { amount: 0.0 }.is_noop());
        assert!(effect_is_noop(&BulgeParams { amount: 0.0 }.into_spec()));
        let spec = BulgeParams { amount: -0.5 }.into_spec();
        match spec {
            EffectSpec::Bulge { amount } => assert_eq!(amount, -0.5),
            other => panic!("expected Bulge, got {other:?}"),
        }

        // Twist: default 30°, NaN -> 30, clamp −360..=360, 0 = no-op.
        let defaults = TwistParams::default();
        assert_eq!(defaults.angle_degrees, TWIST_DEFAULT_ANGLE);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            TwistParams {
                angle_degrees: f32::NAN
            }
            .sanitized()
            .angle_degrees,
            TWIST_DEFAULT_ANGLE
        );
        assert_eq!(
            TwistParams {
                angle_degrees: 999.0
            }
            .sanitized()
            .angle_degrees,
            *TWIST_ANGLE_RANGE.end()
        );
        assert_eq!(
            TwistParams {
                angle_degrees: -999.0
            }
            .sanitized()
            .angle_degrees,
            *TWIST_ANGLE_RANGE.start()
        );
        assert!(TwistParams { angle_degrees: 0.0 }.is_noop());
        let spec = TwistParams {
            angle_degrees: -90.0,
        }
        .into_spec();
        match spec {
            EffectSpec::Twist { angle_degrees } => assert_eq!(angle_degrees, -90.0),
            other => panic!("expected Twist, got {other:?}"),
        }
    }
    #[test]
    fn black_and_white_and_median_params() {
        // Black and white: Rec.601 defaults, NaN -> defaults, clamp 0..=2, never a no-op.
        let defaults = BlackAndWhiteParams::default();
        assert_eq!(defaults.red, BLACK_AND_WHITE_DEFAULT_RED);
        assert_eq!(defaults.green, BLACK_AND_WHITE_DEFAULT_GREEN);
        assert_eq!(defaults.blue, BLACK_AND_WHITE_DEFAULT_BLUE);
        assert!(!effect_is_noop(&defaults.into_spec()));
        let nan = BlackAndWhiteParams {
            red: f32::NAN,
            green: f32::NAN,
            blue: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.red, BLACK_AND_WHITE_DEFAULT_RED);
        assert_eq!(nan.green, BLACK_AND_WHITE_DEFAULT_GREEN);
        assert_eq!(nan.blue, BLACK_AND_WHITE_DEFAULT_BLUE);
        let clamped = BlackAndWhiteParams {
            red: -1.0,
            green: 99.0,
            blue: 0.0,
        }
        .sanitized();
        assert_eq!(clamped.red, 0.0);
        assert_eq!(clamped.green, *BLACK_AND_WHITE_WEIGHT_RANGE.end());
        assert_eq!(clamped.blue, 0.0);
        // Even all weights at 0 is not a no-op (Rec.601 fallback in the core).
        assert!(!effect_is_noop(&clamped.into_spec()));
        let spec = BlackAndWhiteParams {
            red: 0.5,
            green: 1.0,
            blue: 0.25,
        }
        .into_spec();
        match spec {
            EffectSpec::BlackAndWhite { red, green, blue } => {
                assert_eq!(red, 0.5);
                assert_eq!(green, 1.0);
                assert_eq!(blue, 0.25);
            }
            other => panic!("expected BlackAndWhite, got {other:?}"),
        }

        // Median: Default 2, Clamp 1..=5 (0 -> 1), nie NoOp.
        assert_eq!(MedianBlurParams::default().radius, MEDIAN_DEFAULT_RADIUS);
        assert_eq!(
            MedianBlurParams { radius: 0 }.sanitized().radius,
            *MEDIAN_RADIUS_RANGE.start()
        );
        assert_eq!(
            MedianBlurParams { radius: 99 }.sanitized().radius,
            *MEDIAN_RADIUS_RANGE.end()
        );
        assert!(!effect_is_noop(&MedianBlurParams { radius: 1 }.into_spec()));
        let spec = MedianBlurParams { radius: 4 }.into_spec();
        match spec {
            EffectSpec::MedianBlur { radius } => assert_eq!(radius, 4),
            other => panic!("expected MedianBlur, got {other:?}"),
        }
    }
    #[test]
    fn surface_blur_and_red_eye_params() {
        // Surface blur: default 2/32, clamp 1..=5, never a no-op.
        let defaults = SurfaceBlurParams::default();
        assert_eq!(defaults.radius, SURFACE_BLUR_DEFAULT_RADIUS);
        assert_eq!(defaults.threshold, SURFACE_BLUR_DEFAULT_THRESHOLD);
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            SurfaceBlurParams {
                radius: 0,
                threshold: 10
            }
            .sanitized()
            .radius,
            *SURFACE_BLUR_RADIUS_RANGE.start()
        );
        assert_eq!(
            SurfaceBlurParams {
                radius: 99,
                threshold: 10
            }
            .sanitized()
            .radius,
            *SURFACE_BLUR_RADIUS_RANGE.end()
        );
        let spec = SurfaceBlurParams {
            radius: 3,
            threshold: 77,
        }
        .into_spec();
        match spec {
            EffectSpec::SurfaceBlur { radius, threshold } => {
                assert_eq!(radius, 3);
                assert_eq!(threshold, 77);
            }
            other => panic!("expected SurfaceBlur, got {other:?}"),
        }

        // Red eye: default/NaN 1.0, clamp 0..=1, 0 = no-op.
        let defaults = RedEyeParams::default();
        assert_eq!(defaults.amount, RED_EYE_DEFAULT_AMOUNT);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            RedEyeParams { amount: f32::NAN }.sanitized().amount,
            RED_EYE_DEFAULT_AMOUNT
        );
        assert_eq!(
            RedEyeParams { amount: 99.0 }.sanitized().amount,
            *RED_EYE_AMOUNT_RANGE.end()
        );
        assert_eq!(RedEyeParams { amount: -1.0 }.sanitized().amount, 0.0);
        assert!(RedEyeParams { amount: 0.0 }.is_noop());
        assert!(effect_is_noop(&RedEyeParams { amount: 0.0 }.into_spec()));
        let spec = RedEyeParams { amount: 0.5 }.into_spec();
        match spec {
            EffectSpec::RedEyeRemoval { amount } => assert_eq!(amount, 0.5),
            other => panic!("expected RedEyeRemoval, got {other:?}"),
        }
    }
    #[test]
    fn fragment_and_tile_params_clamp_and_noop() {
        // Fragment: defaults 8/8/0, clamps, NaN cases, distance 0 = no-op.
        let defaults = FragmentBlurParams::default();
        assert_eq!(defaults.fragments, FRAGMENT_DEFAULT_COUNT);
        assert_eq!(defaults.distance, FRAGMENT_DEFAULT_DISTANCE);
        assert_eq!(defaults.rotation_degrees, FRAGMENT_DEFAULT_ROTATION);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        let clamped = FragmentBlurParams {
            fragments: 0,
            distance: 999.0,
            rotation_degrees: -5.0,
        }
        .sanitized();
        assert_eq!(clamped.fragments, *FRAGMENT_COUNT_RANGE.start());
        assert_eq!(clamped.distance, *FRAGMENT_DISTANCE_RANGE.end());
        assert_eq!(clamped.rotation_degrees, 0.0);
        assert_eq!(
            FragmentBlurParams {
                fragments: 999,
                distance: f32::NAN,
                rotation_degrees: f32::NAN,
            }
            .sanitized()
            .distance,
            FRAGMENT_DEFAULT_DISTANCE
        );
        assert_eq!(
            FragmentBlurParams {
                fragments: 999,
                distance: 8.0,
                rotation_degrees: 999.0,
            }
            .sanitized()
            .fragments,
            *FRAGMENT_COUNT_RANGE.end()
        );
        assert!(
            FragmentBlurParams {
                distance: 0.0,
                ..FragmentBlurParams::default()
            }
            .is_noop()
        );
        let spec = FragmentBlurParams {
            fragments: 12,
            distance: 34.0,
            rotation_degrees: 90.0,
        }
        .into_spec();
        match spec {
            EffectSpec::FragmentBlur {
                fragments,
                distance,
                rotation_degrees,
            } => {
                assert_eq!(fragments, 12);
                assert_eq!(distance, 34.0);
                assert_eq!(rotation_degrees, 90.0);
            }
            other => panic!("expected FragmentBlur, got {other:?}"),
        }

        // Tiles: defaults 40/8/30, clamps, NaN cases, strength 0 = no-op.
        let defaults = TileParams::default();
        assert_eq!(defaults.tile_size, TILE_DEFAULT_SIZE);
        assert_eq!(defaults.intensity, TILE_DEFAULT_INTENSITY);
        assert_eq!(defaults.rotation_degrees, TILE_DEFAULT_ROTATION);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        let clamped = TileParams {
            tile_size: 0,
            intensity: -999.0,
            rotation_degrees: 999.0,
        }
        .sanitized();
        // 0 is the sentinel for the default (40), not the lower bound.
        assert_eq!(clamped.tile_size, TILE_DEFAULT_SIZE);
        assert_eq!(clamped.intensity, *TILE_INTENSITY_RANGE.start());
        assert_eq!(clamped.rotation_degrees, *TILE_ROTATION_RANGE.end());
        let nan = TileParams {
            tile_size: 999,
            intensity: f32::NAN,
            rotation_degrees: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.tile_size, *TILE_SIZE_RANGE.end());
        assert_eq!(nan.intensity, TILE_DEFAULT_INTENSITY);
        assert_eq!(nan.rotation_degrees, TILE_DEFAULT_ROTATION);
        assert!(
            TileParams {
                intensity: 0.0,
                ..TileParams::default()
            }
            .is_noop()
        );
        let spec = TileParams {
            tile_size: 64,
            intensity: -5.0,
            rotation_degrees: -20.0,
        }
        .into_spec();
        match spec {
            EffectSpec::Tile {
                tile_size,
                intensity,
                rotation_degrees,
            } => {
                assert_eq!(tile_size, 64);
                assert_eq!(intensity, -5.0);
                assert_eq!(rotation_degrees, -20.0);
            }
            other => panic!("expected Tile, got {other:?}"),
        }
    }
    #[test]
    fn color_balance_and_highlights_shadows_params() {
        // Farbbalance: Default 0/0/0 = NoOp, NaN -> 0, Clamp −1..=1.
        let defaults = ColorBalanceParams::default();
        assert_eq!((defaults.cyan_red, defaults.magenta_green), (0.0, 0.0));
        assert_eq!(defaults.yellow_blue, 0.0);
        assert!(defaults.is_noop());
        assert!(effect_is_noop(&defaults.into_spec()));
        let nan = ColorBalanceParams {
            cyan_red: f32::NAN,
            magenta_green: f32::NAN,
            yellow_blue: f32::NAN,
        }
        .sanitized();
        assert_eq!(
            (nan.cyan_red, nan.magenta_green, nan.yellow_blue),
            (0.0, 0.0, 0.0)
        );
        let clamped = ColorBalanceParams {
            cyan_red: 99.0,
            magenta_green: -99.0,
            yellow_blue: 0.5,
        }
        .sanitized();
        assert_eq!(clamped.cyan_red, *COLOR_BALANCE_RANGE.end());
        assert_eq!(clamped.magenta_green, *COLOR_BALANCE_RANGE.start());
        assert!(!clamped.is_noop());
        let spec = ColorBalanceParams {
            cyan_red: 0.3,
            magenta_green: -0.2,
            yellow_blue: 0.1,
        }
        .into_spec();
        match spec {
            EffectSpec::ColorBalance {
                cyan_red,
                magenta_green,
                yellow_blue,
            } => {
                assert_eq!(cyan_red, 0.3);
                assert_eq!(magenta_green, -0.2);
                assert_eq!(yellow_blue, 0.1);
            }
            other => panic!("expected ColorBalance, got {other:?}"),
        }

        // Lichter & Schatten: Default 0/0 = NoOp, NaN -> 0, Clamp −1..=1.
        let defaults = HighlightsShadowsParams::default();
        assert!(defaults.is_noop());
        assert!(effect_is_noop(&defaults.into_spec()));
        let nan = HighlightsShadowsParams {
            highlights: f32::NAN,
            shadows: f32::NAN,
        }
        .sanitized();
        assert_eq!((nan.highlights, nan.shadows), (0.0, 0.0));
        let clamped = HighlightsShadowsParams {
            highlights: 99.0,
            shadows: -99.0,
        }
        .sanitized();
        assert_eq!(clamped.highlights, *HIGHLIGHTS_SHADOWS_RANGE.end());
        assert_eq!(clamped.shadows, *HIGHLIGHTS_SHADOWS_RANGE.start());
        assert!(!clamped.is_noop());
        let spec = HighlightsShadowsParams {
            highlights: 0.4,
            shadows: -0.6,
        }
        .into_spec();
        match spec {
            EffectSpec::HighlightsShadows {
                highlights,
                shadows,
            } => {
                assert_eq!(highlights, 0.4);
                assert_eq!(shadows, -0.6);
            }
            other => panic!("expected HighlightsShadows, got {other:?}"),
        }
    }
    #[test]
    fn julia_and_mandelbrot_params() {
        // Julia: Defaults 1/45/64, NaN -> Defaults, Clamps, Iterationen 0 -> 64.
        let defaults = JuliaFractalParams::default();
        assert_eq!(defaults.zoom, JULIA_DEFAULT_ZOOM);
        assert_eq!(defaults.angle_degrees, JULIA_DEFAULT_ANGLE);
        assert_eq!(defaults.iterations, JULIA_DEFAULT_ITERATIONS);
        let nan = JuliaFractalParams {
            zoom: f32::NAN,
            angle_degrees: f32::NAN,
            iterations: 0,
        }
        .sanitized();
        assert_eq!(nan.zoom, JULIA_DEFAULT_ZOOM);
        assert_eq!(nan.angle_degrees, JULIA_DEFAULT_ANGLE);
        assert_eq!(nan.iterations, JULIA_DEFAULT_ITERATIONS);
        let clamped = JuliaFractalParams {
            zoom: 99.0,
            angle_degrees: 999.0,
            iterations: 9999,
        }
        .sanitized();
        assert_eq!(clamped.zoom, *JULIA_ZOOM_RANGE.end());
        assert_eq!(clamped.angle_degrees, *JULIA_ANGLE_RANGE.end());
        assert_eq!(clamped.iterations, *JULIA_ITERATIONS_RANGE.end());
        let clamped = JuliaFractalParams {
            zoom: 0.001,
            angle_degrees: -5.0,
            iterations: 1,
        }
        .sanitized();
        assert_eq!(clamped.zoom, *JULIA_ZOOM_RANGE.start());
        assert_eq!(clamped.angle_degrees, 0.0);
        assert_eq!(clamped.iterations, *JULIA_ITERATIONS_RANGE.start());
        let spec = JuliaFractalParams {
            zoom: 2.5,
            angle_degrees: 90.0,
            iterations: 128,
        }
        .into_spec();
        match spec {
            EffectSpec::JuliaFractal {
                zoom,
                angle_degrees,
                iterations,
            } => {
                assert_eq!(zoom, 2.5);
                assert_eq!(angle_degrees, 90.0);
                assert_eq!(iterations, 128);
            }
            other => panic!("expected JuliaFractal, got {other:?}"),
        }
        assert!(!effect_is_noop(&defaults.into_spec()));

        // Mandelbrot: Defaults 1/−0.5/0, NaN -> Defaults, Clamps.
        let defaults = MandelbrotParams::default();
        assert_eq!(defaults.zoom, MANDELBROT_DEFAULT_ZOOM);
        assert_eq!(defaults.center_x, MANDELBROT_DEFAULT_CENTER_X);
        assert_eq!(defaults.center_y, MANDELBROT_DEFAULT_CENTER_Y);
        let nan = MandelbrotParams {
            zoom: f32::NAN,
            center_x: f32::NAN,
            center_y: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.zoom, MANDELBROT_DEFAULT_ZOOM);
        assert_eq!(nan.center_x, MANDELBROT_DEFAULT_CENTER_X);
        assert_eq!(nan.center_y, MANDELBROT_DEFAULT_CENTER_Y);
        let clamped = MandelbrotParams {
            zoom: 99.0,
            center_x: 99.0,
            center_y: -99.0,
        }
        .sanitized();
        assert_eq!(clamped.zoom, *MANDELBROT_ZOOM_RANGE.end());
        assert_eq!(clamped.center_x, *MANDELBROT_CENTER_RANGE.end());
        assert_eq!(clamped.center_y, *MANDELBROT_CENTER_RANGE.start());
        let spec = MandelbrotParams {
            zoom: 0.5,
            center_x: -1.0,
            center_y: 0.25,
        }
        .into_spec();
        match spec {
            EffectSpec::Mandelbrot {
                zoom,
                center_x,
                center_y,
            } => {
                assert_eq!(zoom, 0.5);
                assert_eq!(center_x, -1.0);
                assert_eq!(center_y, 0.25);
            }
            other => panic!("expected Mandelbrot, got {other:?}"),
        }
    }
    #[test]
    fn lens_and_dents_params_clamp_and_noop() {
        // Linse: Default 0 = NoOp, NaN -> 0, Clamp −1..=1.
        let defaults = LensParams::default();
        assert_eq!(defaults.amount, LENS_DEFAULT_AMOUNT);
        assert!(defaults.is_noop());
        assert!(effect_is_noop(&defaults.into_spec()));
        assert_eq!(LensParams { amount: f32::NAN }.sanitized().amount, 0.0);
        assert_eq!(
            LensParams { amount: 99.0 }.sanitized().amount,
            *LENS_AMOUNT_RANGE.end()
        );
        assert_eq!(
            LensParams { amount: -99.0 }.sanitized().amount,
            *LENS_AMOUNT_RANGE.start()
        );
        let spec = LensParams { amount: 0.5 }.into_spec();
        match spec {
            EffectSpec::Lens { amount } => assert_eq!(amount, 0.5),
            other => panic!("expected Lens, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));

        // Dellen: Defaults 32/4, NaN -> Defaults, Clamp, Tiefe 0 = NoOp.
        let defaults = DentsParams::default();
        assert_eq!(defaults.scale, DENTS_DEFAULT_SCALE);
        assert_eq!(defaults.depth, DENTS_DEFAULT_DEPTH);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        let nan = DentsParams {
            scale: f32::NAN,
            depth: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.scale, DENTS_DEFAULT_SCALE);
        assert_eq!(nan.depth, DENTS_DEFAULT_DEPTH);
        let clamped = DentsParams {
            scale: 9999.0,
            depth: 999.0,
        }
        .sanitized();
        assert_eq!(clamped.scale, *DENTS_SCALE_RANGE.end());
        assert_eq!(clamped.depth, *DENTS_DEPTH_RANGE.end());
        let clamped = DentsParams {
            scale: 0.0,
            depth: -5.0,
        }
        .sanitized();
        assert_eq!(clamped.scale, *DENTS_SCALE_RANGE.start());
        assert_eq!(clamped.depth, 0.0);
        assert!(
            DentsParams {
                depth: 0.0,
                ..DentsParams::default()
            }
            .is_noop()
        );
        let spec = DentsParams {
            scale: 64.0,
            depth: 8.0,
        }
        .into_spec();
        match spec {
            EffectSpec::Dents { scale, depth } => {
                assert_eq!(scale, 64.0);
                assert_eq!(depth, 8.0);
            }
            other => panic!("expected Dents, got {other:?}"),
        }
    }
    #[test]
    fn bevel_params_clamp_and_noop() {
        // Defaults 45°/0,5; NaN -> Defaults; Clamps.
        let defaults = BevelParams::default();
        assert_eq!(defaults.angle_degrees, BEVEL_DEFAULT_ANGLE);
        assert_eq!(defaults.strength, BEVEL_DEFAULT_STRENGTH);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        let nan = BevelParams {
            angle_degrees: f32::NAN,
            strength: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.angle_degrees, BEVEL_DEFAULT_ANGLE);
        assert_eq!(nan.strength, BEVEL_DEFAULT_STRENGTH);
        let clamped = BevelParams {
            angle_degrees: 999.0,
            strength: 99.0,
        }
        .sanitized();
        assert_eq!(clamped.angle_degrees, *BEVEL_ANGLE_RANGE.end());
        assert_eq!(clamped.strength, *BEVEL_STRENGTH_RANGE.end());
        let clamped = BevelParams {
            angle_degrees: -5.0,
            strength: -3.0,
        }
        .sanitized();
        assert_eq!(clamped.angle_degrees, 0.0);
        assert_eq!(clamped.strength, 0.0);
        assert!(
            BevelParams {
                strength: 0.0,
                ..BevelParams::default()
            }
            .is_noop()
        );
        let spec = BevelParams {
            angle_degrees: 120.0,
            strength: 1.25,
        }
        .into_spec();
        match spec {
            EffectSpec::Bevel {
                angle_degrees,
                strength,
            } => {
                assert_eq!(angle_degrees, 120.0);
                assert_eq!(strength, 1.25);
            }
            other => panic!("expected Bevel, got {other:?}"),
        }
    }
    #[test]
    fn polar_inversion_and_soften_params() {
        // Polar inversion: default 0 = no-op, NaN -> 0, clamp ±4.
        let defaults = PolarInversionParams::default();
        assert_eq!(defaults.amount, 0.0);
        assert!(defaults.is_noop());
        assert!(effect_is_noop(&defaults.into_spec()));
        assert_eq!(
            PolarInversionParams { amount: f32::NAN }.sanitized().amount,
            0.0
        );
        assert_eq!(
            PolarInversionParams { amount: 99.0 }.sanitized().amount,
            *POLAR_INVERSION_AMOUNT_RANGE.end()
        );
        assert_eq!(
            PolarInversionParams { amount: -99.0 }.sanitized().amount,
            *POLAR_INVERSION_AMOUNT_RANGE.start()
        );
        let spec = PolarInversionParams { amount: 1.5 }.into_spec();
        match spec {
            EffectSpec::PolarInversion { amount } => assert_eq!(amount, 1.5),
            other => panic!("expected PolarInversion, got {other:?}"),
        }
        assert!(!effect_is_noop(&spec));

        // Soften: default 0 = no-op, NaN -> 0, clamp 0..=1.
        let defaults = SoftenParams::default();
        assert!(defaults.is_noop());
        assert!(effect_is_noop(&defaults.into_spec()));
        assert_eq!(SoftenParams { amount: f32::NAN }.sanitized().amount, 0.0);
        assert_eq!(
            SoftenParams { amount: 99.0 }.sanitized().amount,
            *SOFTEN_AMOUNT_RANGE.end()
        );
        assert_eq!(SoftenParams { amount: -3.0 }.sanitized().amount, 0.0);
        let spec = SoftenParams { amount: 0.5 }.into_spec();
        match spec {
            EffectSpec::Soften { amount } => assert_eq!(amount, 0.5),
            other => panic!("expected Soften, got {other:?}"),
        }
    }
    #[test]
    fn reduce_noise_params_clamp_and_noop() {
        let defaults = ReduceNoiseParams::default();
        assert_eq!(defaults.radius, REDUCE_NOISE_DEFAULT_RADIUS);
        assert_eq!(defaults.strength, REDUCE_NOISE_DEFAULT_STRENGTH);
        assert!(!defaults.is_noop());
        assert!(!effect_is_noop(&defaults.into_spec()));
        // NaN strength -> default; radius 0 -> 1; clamps.
        let nan = ReduceNoiseParams {
            radius: 0,
            strength: f32::NAN,
        }
        .sanitized();
        assert_eq!(nan.radius, *REDUCE_NOISE_RADIUS_RANGE.start());
        assert_eq!(nan.strength, REDUCE_NOISE_DEFAULT_STRENGTH);
        let clamped = ReduceNoiseParams {
            radius: 99,
            strength: 99.0,
        }
        .sanitized();
        assert_eq!(clamped.radius, *REDUCE_NOISE_RADIUS_RANGE.end());
        assert_eq!(clamped.strength, *REDUCE_NOISE_STRENGTH_RANGE.end());
        let clamped = ReduceNoiseParams {
            radius: 2,
            strength: -3.0,
        }
        .sanitized();
        assert_eq!(clamped.strength, 0.0);
        assert!(
            ReduceNoiseParams {
                radius: 3,
                strength: 0.0,
            }
            .is_noop()
        );
        let spec = ReduceNoiseParams {
            radius: 4,
            strength: 0.75,
        }
        .into_spec();
        match spec {
            EffectSpec::ReduceNoise { radius, strength } => {
                assert_eq!(radius, 4);
                assert_eq!(strength, 0.75);
            }
            other => panic!("expected ReduceNoise, got {other:?}"),
        }
    }

    #[test]
    fn atkinson_dialog_selection_mask_undo_and_noop_work() {
        let params = AtkinsonParams::default();
        assert_eq!(params.threshold, 0.5);
        assert!(!params.is_noop());
        let mut app = EditorApp::test_new(vpaint_core::Document::new(4, 1));
        app.open_atkinson_dialog();
        assert!(app.show_atkinson_dialog);
        app.doc
            .active_layer_mut()
            .surface
            .fill(vpaint_core::Rgba8::new(120, 120, 120, 255));
        let before = app.doc.active_layer().surface.clone();
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                4,
                1,
                vpaint_core::Rect::new(0, 0, 2, 1),
            )));
        app.apply_effect_to_active_layer(params.into_spec());
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(app.doc.active_layer().surface.pixels()[0].r, 0);
        assert_eq!(app.doc.active_layer().surface.pixels()[1].r, 255);
        assert_eq!(
            app.doc.active_layer().surface.pixels()[2],
            before.pixels()[2]
        );
        assert_eq!(
            app.doc.active_layer().surface.pixels()[3],
            before.pixels()[3]
        );
        app.undo();
        assert_eq!(app.doc.active_layer().surface, before);
        app.apply_effect_to_active_layer(
            AtkinsonParams {
                threshold: 0.5,
                amount: 0.0,
                color: false,
            }
            .into_spec(),
        );
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn dither3_dialogs_selection_undo_and_noop_work() {
        let mut app = EditorApp::test_new(vpaint_core::Document::new(2, 1));
        app.open_floyd_steinberg_dialog();
        assert!(app.show_floyd_steinberg_dialog);
        app.open_palette_dither_dialog();
        assert!(app.show_palette_dither_dialog);
        app.open_blue_noise_dialog();
        assert!(app.show_blue_noise_dialog);
        for spec in [
            FloydSteinbergParams::default().into_spec(),
            PaletteDitherParams::default().into_spec(),
            BlueNoiseParams::default().into_spec(),
        ] {
            app.doc
                .active_layer_mut()
                .surface
                .fill(vpaint_core::Rgba8::new(50, 50, 50, 91));
            app.doc
                .set_selection(Some(vpaint_core::Selection::rectangle(
                    2,
                    1,
                    vpaint_core::Rect::new(0, 0, 1, 1),
                )));
            let before = app.doc.active_layer().surface.clone();
            app.apply_effect_to_active_layer(spec);
            assert_eq!(app.history.undo_len(), 1);
            assert_eq!(
                app.doc.active_layer().surface.pixels()[1],
                before.pixels()[1]
            );
            app.undo();
            assert_eq!(app.doc.active_layer().surface, before);
        }
        app.apply_effect_to_active_layer(
            BlueNoiseParams {
                levels: 2,
                amount: 0.0,
                color: false,
            }
            .into_spec(),
        );
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn neonfy_dialog_defaults_selection_mask_and_undo_work() {
        let params = NeonfyParams::default();
        assert!(matches!(params.into_spec(), EffectSpec::Neonfy { .. }));
        assert!(!params.is_noop());
        let strong = NeonfyParams {
            neonization: 99.0,
            glow: 99.0,
            ..params
        }
        .into_spec();
        assert!(
            matches!(strong, EffectSpec::Neonfy { neonization, glow, .. }
            if neonization == NEONFY_EXTENDED_MAX && glow == NEONFY_EXTENDED_MAX)
        );
        let mut app = EditorApp::test_new(vpaint_core::Document::new(4, 1));
        app.doc
            .active_layer_mut()
            .surface
            .fill(vpaint_core::Rgba8::new(64, 64, 64, 255));
        let before = app.doc.active_layer().surface.clone();
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                4,
                1,
                vpaint_core::Rect::new(0, 0, 2, 1),
            )));
        let mut spec = params.into_spec();
        if let EffectSpec::Neonfy { glow, .. } = &mut spec {
            *glow = 0.0;
        }
        app.apply_effect_to_active_layer(spec);
        assert_eq!(app.history.undo_len(), 1);
        assert_ne!(
            app.doc.active_layer().surface.pixels()[0],
            before.pixels()[0]
        );
        assert_eq!(
            app.doc.active_layer().surface.pixels()[2],
            before.pixels()[2]
        );
        assert_eq!(
            app.doc.active_layer().surface.pixels()[3],
            before.pixels()[3]
        );
        app.undo();
        assert_eq!(app.doc.active_layer().surface, before);
    }
}

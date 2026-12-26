//! Core document, pixel, layer, selection, history and brush model.
//!
//! The crate is deliberately GPU- and UI-independent so the editor can be
//! tested headlessly and other frontends (CLI, tests, future mobile) can reuse
//! the same model.
//!
//! The public API mirrors `docs/API-CONTRACT.md`; everything the contract names
//! is exported here at the crate root. Extra helpers (dirty rectangles, surface
//! blit/resize, polygon selections, history limits) are additive and never
//! change the contract signatures.

pub mod ai_bench;
pub mod ai_framework;
pub mod ai_models;
pub mod ai_restore;
pub mod ai_upscale;
pub mod blend;
pub mod brush;
pub mod clone_stamp;
pub mod color;
pub mod content_fill;
pub mod cube_lut;
pub mod document;
pub mod effects;
pub mod geom;
pub mod glitch_effects;
pub mod gradient;
pub mod healing;
pub mod history;
pub mod layer;
pub mod lineart;
pub mod liquify;
pub mod recolor;
pub mod recolor_effects;
pub mod scribble;
pub mod selection;
pub mod shapes;
pub mod surface;
pub mod tool;

pub use ai_framework::{
    AiPayload, BackendCaps, BackendKind, CacheKey, CacheStats, EffectCache, JobId, JobPhase,
    JobRecord, JobService, JobState, StageClock, StageSample, cpu_backend, shader_backend,
    sidecar_hook, wait_job,
};
pub use ai_restore::{
    AI_RESTORE_ATTRIBUTION, AiRestoreKind, ai_restore, denoise_amount_q, sharpen_amount_q,
};
pub use ai_upscale::{
    ANIME4K_ATTRIBUTION, AiUpscaleError, AiUpscaleReport, AiUpscaleScope, AiUpscaleSpec,
    output_size as ai_upscale_output_size, upscale_surface,
};
pub use blend::{BlendMode, blend_channel, blend_over, blend_over_f32};
pub use brush::{
    BrushKind, BrushSettings, MAX_BRUSH_RADIUS, paint_line, paint_line_dirty, paint_pencil_line,
    stamp, stamp_dirty,
};
pub use clone_stamp::{clone_line, clone_stamp};
pub use color::Rgba8;
pub use content_fill::{ContentFillOptions, content_aware_fill};
pub use cube_lut::{apply_cube_lut, identity_cube_lut, parse_cube_lut};
pub use document::{
    CanvasAnchor, DPI_DEFAULT, DPI_MAX, DPI_MIN, Document, DocumentSnapshot, LAYER_OVERHEAD_BYTES,
    MAX_IMAGE_DIMENSION, RenderLayerRef, SELECTION_OVERHEAD_BYTES, SNAPSHOT_CODEC_VERSION,
    SNAPSHOT_OVERHEAD_BYTES, decode_snapshot, encode_snapshot, rotated_canvas_size, sanitize_dpi,
    snapshot_bytes,
};
pub use effects::{
    AUTO_LEVEL_MIN_SPAN, BEVEL_ANGLE_MAX, BEVEL_DEFAULT_ANGLE, BEVEL_DEFAULT_STRENGTH,
    BEVEL_STRENGTH_MAX, BLACK_AND_WHITE_DEFAULT_BLUE, BLACK_AND_WHITE_DEFAULT_GREEN,
    BLACK_AND_WHITE_DEFAULT_RED, BLACK_AND_WHITE_WEIGHT_MAX, BLUR_SAMPLE_COUNT, BULGE_AMOUNT_MAX,
    BULGE_DEFAULT_AMOUNT, CLOUDS_DEFAULT_SCALE, CLOUDS_MAX_SCALE, CLOUDS_MIN_SCALE, CLOUDS_OCTAVES,
    CURVE_KNOTS, CURVES_IDENTITY, DENTS_DEFAULT_DEPTH, DENTS_DEFAULT_SCALE, DENTS_MAX_DEPTH,
    DENTS_MAX_SCALE, DENTS_MIN_SCALE, DENTS_SEED_X, DENTS_SEED_Y, DIRECTIONAL_EMBOSS_ANGLE_MAX,
    DIRECTIONAL_EMBOSS_DEFAULT_ANGLE, DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH,
    DIRECTIONAL_EMBOSS_STRENGTH_MAX, DROP_SHADOW_DEFAULT_OFFSET, DROP_SHADOW_DEFAULT_OPACITY,
    DROP_SHADOW_DEFAULT_RADIUS, DROP_SHADOW_MAX_OFFSET, EDGE_STRENGTH_DEFAULT, EDGE_STRENGTH_MAX,
    EMBOSS_AMOUNT_MAX, EMBOSS_DEFAULT_AMOUNT, EXPOSURE_AMOUNT_MAX, EffectSpec,
    FRACTAL_DEFAULT_ZOOM, FRACTAL_MAX_ZOOM, FRACTAL_MIN_ZOOM, FRAGMENT_BLUR_DEFAULT_DISTANCE,
    FRAGMENT_BLUR_DEFAULT_FRAGMENTS, FRAGMENT_BLUR_DEFAULT_ROTATION, FRAGMENT_BLUR_MAX_DISTANCE,
    FRAGMENT_BLUR_MAX_FRAGMENTS, FRAGMENT_BLUR_MIN_FRAGMENTS, GLOW_INTENSITY_DEFAULT,
    GLOW_INTENSITY_MAX, GLOW_RADIUS_DEFAULT, HUE_SATURATION_HUE_LIMIT, INK_SKETCH_DEFAULT_STRENGTH,
    JULIA_DEFAULT_ANGLE, JULIA_DEFAULT_ITERATIONS, JULIA_MAX_ITERATIONS, JULIA_MIN_ITERATIONS,
    LAPLACIAN_SHARPEN_AMOUNT_MAX, LAPLACIAN_SHARPEN_DEFAULT_AMOUNT, LENS_AMOUNT_MAX,
    LEVELS_GAMMA_MAX, LEVELS_GAMMA_MIN, LUMA_BLUE, LUMA_GREEN, LUMA_RED,
    MANDELBROT_DEFAULT_CENTER_X, MANDELBROT_DEFAULT_CENTER_Y, MANDELBROT_ITERATIONS,
    MANDELBROT_MAX_CENTER, MANDELBROT_MIN_CENTER, MAX_GAUSSIAN_RADIUS, MEDIAN_BLUR_DEFAULT_RADIUS,
    MEDIAN_BLUR_MAX_RADIUS, MEDIAN_BLUR_MIN_RADIUS, MOTION_BLUR_DEFAULT_ANGLE,
    MOTION_BLUR_DEFAULT_DISTANCE, MOTION_BLUR_MAX_DISTANCE, NEAREST_SAMPLE_BIAS,
    NOISE_DEFAULT_AMOUNT, NOISE_SEED_MONO, OIL_PAINT_DEFAULT_BRUSH_SIZE, OIL_PAINT_MAX_BRUSH_SIZE,
    OIL_PAINT_MIN_BRUSH_SIZE, OIL_PAINT_VARIANCE_EPSILON, OUTLINE_DEFAULT_WIDTH, OUTLINE_MAX_WIDTH,
    OUTLINE_MIN_WIDTH, PENCIL_SKETCH_DEFAULT_STRENGTH, PENCIL_SKETCH_STRENGTH_MAX,
    PIXELATE_DEFAULT_SIZE, PIXELATE_MAX_SIZE, POLAR_INVERSION_AMOUNT_MAX, POLAR_INVERSION_EPSILON,
    POSTERIZE_DEFAULT_LEVELS, POSTERIZE_MAX_LEVELS, POSTERIZE_MIN_LEVELS, RADIAL_BLUR_ANGLE_MAX,
    RADIAL_BLUR_DEFAULT_ANGLE, RED_EYE_DEFAULT_AMOUNT, REDUCE_NOISE_DEFAULT_RADIUS,
    REDUCE_NOISE_DEFAULT_STRENGTH, REDUCE_NOISE_MAX_RADIUS, REDUCE_NOISE_MIN_RADIUS,
    REDUCE_NOISE_STRENGTH_MAX, SCANLINE_DEFAULT_SPACING, SCANLINE_DEFAULT_STRENGTH,
    SCANLINE_MAX_SPACING, SCANLINE_MIN_SPACING, SHARPEN_AMOUNT_MAX, SHARPEN_DEFAULT_AMOUNT,
    SOFTEN_AMOUNT_MAX, SOFTEN_MAX_RADIUS, SOLARIZE_DEFAULT_THRESHOLD, SURFACE_BLUR_DEFAULT_RADIUS,
    SURFACE_BLUR_DEFAULT_THRESHOLD, SURFACE_BLUR_MAX_RADIUS, SURFACE_BLUR_MIN_RADIUS,
    TEMPERATURE_TINT_MAX, THRESHOLD_LEVEL_DEFAULT, TILE_DEFAULT_INTENSITY, TILE_DEFAULT_ROTATION,
    TILE_DEFAULT_SIZE, TILE_MAX_INTENSITY, TILE_MAX_ROTATION, TILE_MAX_SIZE, TILE_MIN_INTENSITY,
    TILE_MIN_ROTATION, TILE_MIN_SIZE, TWIST_ANGLE_MAX, TWIST_DEFAULT_ANGLE,
    VIGNETTE_DEFAULT_AMOUNT, VIGNETTE_DEFAULT_RADIUS, ZOOM_BLUR_AMOUNT_MAX,
    ZOOM_BLUR_DEFAULT_AMOUNT, apply_effect, apply_effect_pixel, apply_masked, auto_level,
    auto_level_channel_stats, bevel, black_and_white, blend_amount_byte, bulge, clamp_unit_signed,
    clouds, clouds_hash, clouds_value, color_balance, curve_channel, curves_lut, dents, desaturate,
    directional_emboss, drop_shadow, edge_detect, emboss, exposure, fragment_blur, gaussian_blur,
    gaussian_kernel, gaussian_radius, gaussian_sigma, glow, highlights_shadows, hsl_to_rgb,
    hue_saturation, ink_sketch, invert_alpha, julia_fractal, lens, levels_channel, levels_lut,
    luma, mandelbrot, median_blur, motion_blur, noise, noise_hash, noise_unit, oil_paint, outline,
    pencil_sketch, pixelate, polar_inversion, posterize_channel, posterize_lut, radial_blur,
    red_eye_removal, reduce_noise, rgb_to_hsl, sanitize_bayer_levels, sanitize_bevel_angle,
    sanitize_bevel_strength, sanitize_black_and_white_weight, sanitize_block_amount,
    sanitize_block_cell, sanitize_bulge_amount, sanitize_chromatic_offset, sanitize_clouds_scale,
    sanitize_colorize_amount, sanitize_colorize_hue, sanitize_colorize_saturation,
    sanitize_dents_depth, sanitize_dents_scale, sanitize_desaturate_amount,
    sanitize_directional_emboss_angle, sanitize_directional_emboss_strength,
    sanitize_drop_shadow_offset, sanitize_drop_shadow_opacity, sanitize_edge_strength,
    sanitize_emboss_amount, sanitize_exposure_amount, sanitize_fractal_zoom,
    sanitize_fragment_blur_count, sanitize_fragment_blur_distance, sanitize_fragment_blur_rotation,
    sanitize_frosted_radius, sanitize_gaussian_radius, sanitize_glow_intensity,
    sanitize_halftone_cell, sanitize_hue, sanitize_ink_sketch_strength, sanitize_julia_angle,
    sanitize_julia_iterations, sanitize_kaleido_tile, sanitize_laplacian_sharpen_amount,
    sanitize_lens_amount, sanitize_levels, sanitize_mandelbrot_center_x,
    sanitize_mandelbrot_center_y, sanitize_median_blur_radius, sanitize_mirror_axis,
    sanitize_motion_blur_angle, sanitize_motion_blur_distance, sanitize_noise_amount,
    sanitize_offset, sanitize_oil_brush_size, sanitize_outline_width,
    sanitize_pencil_sketch_strength, sanitize_pixelate_size, sanitize_polar_inversion_amount,
    sanitize_posterize_levels, sanitize_radial_blur_angle, sanitize_red_eye_amount,
    sanitize_reduce_noise_radius, sanitize_reduce_noise_strength, sanitize_ripple_amplitude,
    sanitize_ripple_wavelength, sanitize_scanline_spacing, sanitize_scanline_strength,
    sanitize_sharpen_amount, sanitize_shear, sanitize_slice_amount, sanitize_slice_band,
    sanitize_soften_amount, sanitize_solarize_threshold, sanitize_surface_blur_radius,
    sanitize_temperature_tint, sanitize_threshold_level, sanitize_tile_intensity,
    sanitize_tile_rotation, sanitize_tile_size, sanitize_twist_angle, sanitize_vibrance_amount,
    sanitize_vignette_amount, sanitize_vignette_radius, sanitize_wave_amplitude,
    sanitize_wave_wavelength, sanitize_zoom_blur_amount, sharpen, sharpen_laplacian, soften,
    surface_blur, temperature_tint, threshold_luma, tile, twist, vignette, vignette_factor,
    zoom_blur,
};
pub use geom::{Point, Rect, Size};
pub use gradient::{GradientKind, GradientOptions, paint_gradient};
pub use healing::{healing_line, healing_stamp};
pub use history::{DEFAULT_HISTORY_LABEL, History};
pub use layer::{
    AdjustmentRevision, Layer, LayerId, LayerMask, LayerMaskRevision, LayerMeta, LayerRevision,
};
pub use liquify::{LiquifyMode, LiquifyOptions, liquify_dab};
pub use recolor::{recolor_line, recolor_matches, recolor_stamp};
pub use recolor_effects::{
    color_transfer, gradient_map, gradient_map_lut, histogram_match, oklch_tint, palette_map,
    reference_moments, reference_quantiles, rgb_to_oklab, selective_chroma,
};
pub use selection::{
    MagicWandOptions, SELECTION_TRANSFORM_DEFAULT_SCALE, SELECTION_TRANSFORM_MAX_SCALE,
    SELECTION_TRANSFORM_MIN_SCALE, Selection, SelectionCombineMode, magic_wand,
    sanitize_selection_transform_scale,
};
pub use shapes::{
    CURVE_BEND_MAX, CURVE_MAX_SEGMENTS, CURVE_MIN_SEGMENTS, MAX_STROKE_WIDTH, ShapeOptions,
    ShapeStyle, paint_curve_shape, paint_ellipse, paint_line_shape, paint_line_shape_dirty,
    paint_line_shape_styled, paint_polygon_shape, paint_rect, paint_rounded_rect,
    sanitize_corner_radius, sanitize_curve_bend, sanitize_stroke_width,
};
pub use surface::{ResampleFilter, Surface, SurfaceRevision};
pub use tool::Tool;

#[cfg(test)]
mod api_contract {
    use super::*;

    /// The effect helpers are part of the documented crate-root API; this test
    /// fails to compile if a `pub use effects::{...}` re-export is dropped.
    #[test]
    fn effect_helpers_are_exported_at_crate_root() {
        let _: fn(&Surface, f32) -> Surface = crate::exposure;
        let _: fn(&Surface, f32, f32) -> Surface = crate::temperature_tint;
        let _: fn(&Surface, f32) -> Surface = crate::desaturate;
        let _: fn(&Surface) -> Surface = crate::invert_alpha;
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::hue_saturation;
        let _: fn(f32, f32, f32) -> [f32; 3] = crate::rgb_to_hsl;
        let _: fn(f32, f32, f32) -> [f32; 3] = crate::hsl_to_rgb;
        let _: fn(f32) -> f32 = crate::sanitize_hue;
        let _: fn(f32) -> f32 = crate::sanitize_exposure_amount;
        let _: fn(f32) -> f32 = crate::sanitize_temperature_tint;
        let _: fn(f32) -> f32 = crate::sanitize_desaturate_amount;
        assert_eq!(crate::EXPOSURE_AMOUNT_MAX, 5.0);
        assert_eq!(crate::TEMPERATURE_TINT_MAX, 1.0);
        assert_eq!(crate::HUE_SATURATION_HUE_LIMIT, 180.0);
        let _: fn(&Surface, f32, f32) -> Surface = crate::glow;
        let _: fn(&Surface, u32) -> Surface = crate::oil_paint;
        let _: fn(&Surface, f32, f32) -> Surface = crate::motion_blur;
        let _: fn(&Surface, f32) -> Surface = crate::pencil_sketch;
        let _: fn(f32) -> f32 = crate::sanitize_glow_intensity;
        let _: fn(u32) -> u32 = crate::sanitize_oil_brush_size;
        let _: fn(f32) -> f32 = crate::sanitize_motion_blur_distance;
        let _: fn(f32) -> f32 = crate::sanitize_motion_blur_angle;
        let _: fn(f32) -> f32 = crate::sanitize_pencil_sketch_strength;
        let _: fn(&Surface) -> Surface = crate::auto_level;
        let _: fn(&Surface) -> [(f32, f32); 3] = crate::auto_level_channel_stats;
        assert_eq!(crate::AUTO_LEVEL_MIN_SPAN, 1.0 / 255.0);
        assert_eq!(EffectSpec::AutoLevel.mode_id(), 23);
        assert_eq!(EffectSpec::from_mode_id(23), Some(EffectSpec::AutoLevel));
        assert_eq!(
            EffectSpec::from_mode_id(24),
            Some(EffectSpec::Vignette {
                amount: VIGNETTE_DEFAULT_AMOUNT,
                radius: VIGNETTE_DEFAULT_RADIUS
            })
        );
        let _: fn(&Surface, i32, i32, f32, f32, Rgba8) -> Surface = crate::drop_shadow;
        let _: fn(i32) -> i32 = crate::sanitize_drop_shadow_offset;
        let _: fn(f32) -> f32 = crate::sanitize_drop_shadow_opacity;
        assert_eq!(crate::DROP_SHADOW_MAX_OFFSET, 4096);
        assert_eq!(crate::DROP_SHADOW_DEFAULT_OFFSET, 4);
        assert_eq!(crate::DROP_SHADOW_DEFAULT_RADIUS, 6.0);
        assert_eq!(crate::DROP_SHADOW_DEFAULT_OPACITY, 0.5);
        assert_eq!(
            EffectSpec::from_mode_id(27),
            Some(EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            })
        );
        let _: fn(&Surface, u32, Rgba8) -> Surface = crate::outline;
        let _: fn(u32) -> u32 = crate::sanitize_outline_width;
        assert_eq!(crate::OUTLINE_MIN_WIDTH, 1);
        assert_eq!(crate::OUTLINE_MAX_WIDTH, 64);
        assert_eq!(crate::OUTLINE_DEFAULT_WIDTH, 3);
        assert_eq!(
            EffectSpec::from_mode_id(28),
            Some(EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::sharpen_laplacian;
        let _: fn(&Surface, f32, f32) -> Surface = crate::directional_emboss;
        let _: fn(f32) -> f32 = crate::sanitize_laplacian_sharpen_amount;
        let _: fn(f32) -> f32 = crate::sanitize_directional_emboss_angle;
        let _: fn(f32) -> f32 = crate::sanitize_directional_emboss_strength;
        assert_eq!(crate::LAPLACIAN_SHARPEN_AMOUNT_MAX, 10.0);
        assert_eq!(crate::DIRECTIONAL_EMBOSS_ANGLE_MAX, 360.0);
        assert_eq!(crate::DIRECTIONAL_EMBOSS_STRENGTH_MAX, 10.0);
        assert_eq!(
            EffectSpec::from_mode_id(29),
            Some(EffectSpec::SharpenLaplacian { amount: 1.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(30),
            Some(EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::radial_blur;
        let _: fn(&Surface, f32) -> Surface = crate::zoom_blur;
        let _: fn(f32) -> f32 = crate::sanitize_radial_blur_angle;
        let _: fn(f32) -> f32 = crate::sanitize_zoom_blur_amount;
        assert_eq!(crate::BLUR_SAMPLE_COUNT, 16);
        assert_eq!(crate::NEAREST_SAMPLE_BIAS, 1e-4);
        assert_eq!(crate::RADIAL_BLUR_ANGLE_MAX, 360.0);
        assert_eq!(crate::RADIAL_BLUR_DEFAULT_ANGLE, 15.0);
        assert_eq!(crate::ZOOM_BLUR_AMOUNT_MAX, 1.0);
        assert_eq!(crate::ZOOM_BLUR_DEFAULT_AMOUNT, 0.1);
        assert_eq!(
            EffectSpec::from_mode_id(31),
            Some(EffectSpec::RadialBlur {
                angle_degrees: 15.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(32),
            Some(EffectSpec::ZoomBlur { amount: 0.1 })
        );
        let _: fn(&Surface, f32) -> Surface = crate::bulge;
        let _: fn(&Surface, f32) -> Surface = crate::twist;
        let _: fn(f32) -> f32 = crate::sanitize_bulge_amount;
        let _: fn(f32) -> f32 = crate::sanitize_twist_angle;
        assert_eq!(crate::BULGE_AMOUNT_MAX, 1.0);
        assert_eq!(crate::BULGE_DEFAULT_AMOUNT, 0.5);
        assert_eq!(crate::TWIST_ANGLE_MAX, 360.0);
        assert_eq!(crate::TWIST_DEFAULT_ANGLE, 30.0);
        assert_eq!(
            EffectSpec::from_mode_id(33),
            Some(EffectSpec::Bulge { amount: 0.5 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(34),
            Some(EffectSpec::Twist {
                angle_degrees: 30.0
            })
        );
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::black_and_white;
        let _: fn(&Surface, u32) -> Surface = crate::median_blur;
        let _: fn(f32, f32) -> f32 = crate::sanitize_black_and_white_weight;
        let _: fn(u32) -> u32 = crate::sanitize_median_blur_radius;
        assert_eq!(crate::BLACK_AND_WHITE_WEIGHT_MAX, 2.0);
        assert_eq!(crate::BLACK_AND_WHITE_DEFAULT_RED, 0.299);
        assert_eq!(crate::BLACK_AND_WHITE_DEFAULT_GREEN, 0.587);
        assert_eq!(crate::BLACK_AND_WHITE_DEFAULT_BLUE, 0.114);
        assert_eq!(crate::MEDIAN_BLUR_MIN_RADIUS, 1);
        assert_eq!(crate::MEDIAN_BLUR_MAX_RADIUS, 5);
        assert_eq!(crate::MEDIAN_BLUR_DEFAULT_RADIUS, 2);
        assert_eq!(
            EffectSpec::from_mode_id(35),
            Some(EffectSpec::BlackAndWhite {
                red: 0.299,
                green: 0.587,
                blue: 0.114
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(36),
            Some(EffectSpec::MedianBlur { radius: 2 })
        );
        let _: fn(&Surface, u32, u8) -> Surface = crate::surface_blur;
        let _: fn(&Surface, f32) -> Surface = crate::red_eye_removal;
        let _: fn(u32) -> u32 = crate::sanitize_surface_blur_radius;
        let _: fn(f32) -> f32 = crate::sanitize_red_eye_amount;
        assert_eq!(crate::SURFACE_BLUR_MIN_RADIUS, 1);
        assert_eq!(crate::SURFACE_BLUR_MAX_RADIUS, 5);
        assert_eq!(crate::SURFACE_BLUR_DEFAULT_RADIUS, 2);
        assert_eq!(crate::SURFACE_BLUR_DEFAULT_THRESHOLD, 32);
        assert_eq!(crate::RED_EYE_DEFAULT_AMOUNT, 1.0);
        assert_eq!(
            EffectSpec::from_mode_id(37),
            Some(EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 32
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(38),
            Some(EffectSpec::RedEyeRemoval { amount: 1.0 })
        );
        let _: fn(&Surface, u32, f32, f32) -> Surface = crate::fragment_blur;
        let _: fn(&Surface, u32, f32, f32) -> Surface = crate::tile;
        let _: fn(u32) -> u32 = crate::sanitize_fragment_blur_count;
        let _: fn(f32) -> f32 = crate::sanitize_fragment_blur_distance;
        let _: fn(f32) -> f32 = crate::sanitize_fragment_blur_rotation;
        let _: fn(u32) -> u32 = crate::sanitize_tile_size;
        let _: fn(f32) -> f32 = crate::sanitize_tile_intensity;
        let _: fn(f32) -> f32 = crate::sanitize_tile_rotation;
        assert_eq!(crate::FRAGMENT_BLUR_MIN_FRAGMENTS, 2);
        assert_eq!(crate::FRAGMENT_BLUR_MAX_FRAGMENTS, 50);
        assert_eq!(crate::FRAGMENT_BLUR_DEFAULT_FRAGMENTS, 8);
        assert_eq!(crate::FRAGMENT_BLUR_MAX_DISTANCE, 100.0);
        assert_eq!(crate::FRAGMENT_BLUR_DEFAULT_DISTANCE, 8.0);
        assert_eq!(crate::TILE_MIN_SIZE, 2);
        assert_eq!(crate::TILE_MAX_SIZE, 200);
        assert_eq!(crate::TILE_DEFAULT_SIZE, 40);
        assert_eq!(crate::TILE_MIN_INTENSITY, -20.0);
        assert_eq!(crate::TILE_MAX_INTENSITY, 20.0);
        assert_eq!(crate::TILE_DEFAULT_INTENSITY, 8.0);
        assert_eq!(crate::TILE_MIN_ROTATION, -45.0);
        assert_eq!(crate::TILE_MAX_ROTATION, 45.0);
        assert_eq!(crate::TILE_DEFAULT_ROTATION, 30.0);
        assert_eq!(
            EffectSpec::from_mode_id(39),
            Some(EffectSpec::FragmentBlur {
                fragments: 8,
                distance: 8.0,
                rotation_degrees: 0.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(40),
            Some(EffectSpec::Tile {
                tile_size: 40,
                intensity: 8.0,
                rotation_degrees: 30.0
            })
        );
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::color_balance;
        let _: fn(&Surface, f32, f32) -> Surface = crate::highlights_shadows;
        assert_eq!(
            EffectSpec::from_mode_id(41),
            Some(EffectSpec::ColorBalance {
                cyan_red: 0.0,
                magenta_green: 0.0,
                yellow_blue: 0.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(42),
            Some(EffectSpec::HighlightsShadows {
                highlights: 0.0,
                shadows: 0.0
            })
        );
        let _: fn(&Surface, f32, f32, u32) -> Surface = crate::julia_fractal;
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::mandelbrot;
        let _: fn(f32) -> f32 = crate::sanitize_fractal_zoom;
        let _: fn(f32) -> f32 = crate::sanitize_julia_angle;
        let _: fn(u32) -> u32 = crate::sanitize_julia_iterations;
        let _: fn(f32) -> f32 = crate::sanitize_mandelbrot_center_x;
        let _: fn(f32) -> f32 = crate::sanitize_mandelbrot_center_y;
        assert_eq!(crate::FRACTAL_MIN_ZOOM, 0.1);
        assert_eq!(crate::FRACTAL_MAX_ZOOM, 8.0);
        assert_eq!(crate::FRACTAL_DEFAULT_ZOOM, 1.0);
        assert_eq!(crate::JULIA_DEFAULT_ANGLE, 45.0);
        assert_eq!(crate::JULIA_MIN_ITERATIONS, 16);
        assert_eq!(crate::JULIA_MAX_ITERATIONS, 256);
        assert_eq!(crate::JULIA_DEFAULT_ITERATIONS, 64);
        assert_eq!(crate::MANDELBROT_ITERATIONS, 128);
        assert_eq!(crate::MANDELBROT_MIN_CENTER, -2.5);
        assert_eq!(crate::MANDELBROT_MAX_CENTER, 2.5);
        assert_eq!(crate::MANDELBROT_DEFAULT_CENTER_X, -0.5);
        assert_eq!(crate::MANDELBROT_DEFAULT_CENTER_Y, 0.0);
        assert_eq!(
            EffectSpec::from_mode_id(43),
            Some(EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations: 64
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(44),
            Some(EffectSpec::Mandelbrot {
                zoom: 1.0,
                center_x: -0.5,
                center_y: 0.0
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::lens;
        let _: fn(&Surface, f32, f32) -> Surface = crate::dents;
        let _: fn(f32) -> f32 = crate::sanitize_lens_amount;
        let _: fn(f32) -> f32 = crate::sanitize_dents_scale;
        let _: fn(f32) -> f32 = crate::sanitize_dents_depth;
        assert_eq!(crate::LENS_AMOUNT_MAX, 1.0);
        assert_eq!(crate::DENTS_MIN_SCALE, 4.0);
        assert_eq!(crate::DENTS_MAX_SCALE, 256.0);
        assert_eq!(crate::DENTS_DEFAULT_SCALE, 32.0);
        assert_eq!(crate::DENTS_MAX_DEPTH, 32.0);
        assert_eq!(crate::DENTS_DEFAULT_DEPTH, 4.0);
        assert_eq!(crate::DENTS_SEED_X, 0);
        assert_eq!(crate::DENTS_SEED_Y, 1);
        assert_eq!(
            EffectSpec::from_mode_id(45),
            Some(EffectSpec::Lens { amount: 0.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(46),
            Some(EffectSpec::Dents {
                scale: 32.0,
                depth: 4.0
            })
        );
        let _: fn(&Surface, f32, f32) -> Surface = crate::bevel;
        let _: fn(f32) -> f32 = crate::sanitize_bevel_angle;
        let _: fn(f32) -> f32 = crate::sanitize_bevel_strength;
        assert_eq!(crate::BEVEL_ANGLE_MAX, 360.0);
        assert_eq!(crate::BEVEL_DEFAULT_ANGLE, 45.0);
        assert_eq!(crate::BEVEL_STRENGTH_MAX, 2.0);
        assert_eq!(crate::BEVEL_DEFAULT_STRENGTH, 0.5);
        assert_eq!(
            EffectSpec::from_mode_id(47),
            Some(EffectSpec::Bevel {
                angle_degrees: 45.0,
                strength: 0.5
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::polar_inversion;
        let _: fn(&Surface, f32) -> Surface = crate::soften;
        let _: fn(f32) -> f32 = crate::sanitize_polar_inversion_amount;
        let _: fn(f32) -> f32 = crate::sanitize_soften_amount;
        assert_eq!(crate::POLAR_INVERSION_AMOUNT_MAX, 4.0);
        assert_eq!(crate::POLAR_INVERSION_EPSILON, 1e-6);
        assert_eq!(crate::SOFTEN_AMOUNT_MAX, 1.0);
        assert_eq!(crate::SOFTEN_MAX_RADIUS, 8.0);
        assert_eq!(
            EffectSpec::from_mode_id(48),
            Some(EffectSpec::PolarInversion { amount: 0.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(49),
            Some(EffectSpec::Soften { amount: 0.0 })
        );
        let _: fn(&Surface, u32, f32) -> Surface = crate::reduce_noise;
        let _: fn(u32) -> u32 = crate::sanitize_reduce_noise_radius;
        let _: fn(f32) -> f32 = crate::sanitize_reduce_noise_strength;
        assert_eq!(crate::REDUCE_NOISE_MIN_RADIUS, 1);
        assert_eq!(crate::REDUCE_NOISE_MAX_RADIUS, 5);
        assert_eq!(crate::REDUCE_NOISE_DEFAULT_RADIUS, 2);
        assert_eq!(crate::REDUCE_NOISE_STRENGTH_MAX, 1.0);
        assert_eq!(crate::REDUCE_NOISE_DEFAULT_STRENGTH, 0.5);
        assert_eq!(
            EffectSpec::from_mode_id(50),
            Some(EffectSpec::ReduceNoise {
                radius: 2,
                strength: 0.5
            })
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        let _: fn(&Surface, f32, f32) -> Surface = crate::vignette;
        let _: fn(u32, u32, u32, u32, f32, f32) -> f32 = crate::vignette_factor;
        let _: fn(f32) -> f32 = crate::sanitize_vignette_amount;
        let _: fn(f32) -> f32 = crate::sanitize_vignette_radius;
        assert_eq!(crate::VIGNETTE_DEFAULT_AMOUNT, 0.5);
        assert_eq!(crate::VIGNETTE_DEFAULT_RADIUS, 0.5);
        let _: fn(&Surface, f32) -> Surface = crate::ink_sketch;
        let _: fn(&Surface, f32, u32) -> Surface = crate::clouds;
        let _: fn(u32, u32, f32, u32) -> f32 = crate::clouds_value;
        let _: fn(i32, i32, u32) -> u32 = crate::clouds_hash;
        let _: fn(f32) -> f32 = crate::sanitize_ink_sketch_strength;
        let _: fn(f32) -> f32 = crate::sanitize_clouds_scale;
        assert_eq!(crate::CLOUDS_MIN_SCALE, 4.0);
        assert_eq!(crate::CLOUDS_MAX_SCALE, 256.0);
        assert_eq!(crate::CLOUDS_DEFAULT_SCALE, 64.0);
        assert_eq!(crate::CLOUDS_OCTAVES, 4);
        assert_eq!(crate::INK_SKETCH_DEFAULT_STRENGTH, 1.0);
        assert_eq!(
            EffectSpec::from_mode_id(25),
            Some(EffectSpec::InkSketch { strength: 1.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(26),
            Some(EffectSpec::Clouds {
                scale: 64.0,
                seed: 0
            })
        );
        let _: fn(&Surface, i32, i32, f32, f32, Rgba8) -> Surface = crate::drop_shadow;
        let _: fn(i32) -> i32 = crate::sanitize_drop_shadow_offset;
        let _: fn(f32) -> f32 = crate::sanitize_drop_shadow_opacity;
        assert_eq!(crate::DROP_SHADOW_MAX_OFFSET, 4096);
        assert_eq!(crate::DROP_SHADOW_DEFAULT_OFFSET, 4);
        assert_eq!(crate::DROP_SHADOW_DEFAULT_RADIUS, 6.0);
        assert_eq!(crate::DROP_SHADOW_DEFAULT_OPACITY, 0.5);
        assert_eq!(
            EffectSpec::from_mode_id(27),
            Some(EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            })
        );
        let _: fn(&Surface, u32, Rgba8) -> Surface = crate::outline;
        let _: fn(u32) -> u32 = crate::sanitize_outline_width;
        assert_eq!(crate::OUTLINE_MIN_WIDTH, 1);
        assert_eq!(crate::OUTLINE_MAX_WIDTH, 64);
        assert_eq!(crate::OUTLINE_DEFAULT_WIDTH, 3);
        assert_eq!(
            EffectSpec::from_mode_id(28),
            Some(EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::sharpen_laplacian;
        let _: fn(&Surface, f32, f32) -> Surface = crate::directional_emboss;
        let _: fn(f32) -> f32 = crate::sanitize_laplacian_sharpen_amount;
        let _: fn(f32) -> f32 = crate::sanitize_directional_emboss_angle;
        let _: fn(f32) -> f32 = crate::sanitize_directional_emboss_strength;
        assert_eq!(crate::LAPLACIAN_SHARPEN_AMOUNT_MAX, 10.0);
        assert_eq!(crate::DIRECTIONAL_EMBOSS_ANGLE_MAX, 360.0);
        assert_eq!(crate::DIRECTIONAL_EMBOSS_STRENGTH_MAX, 10.0);
        assert_eq!(
            EffectSpec::from_mode_id(29),
            Some(EffectSpec::SharpenLaplacian { amount: 1.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(30),
            Some(EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::radial_blur;
        let _: fn(&Surface, f32) -> Surface = crate::zoom_blur;
        let _: fn(f32) -> f32 = crate::sanitize_radial_blur_angle;
        let _: fn(f32) -> f32 = crate::sanitize_zoom_blur_amount;
        assert_eq!(crate::BLUR_SAMPLE_COUNT, 16);
        assert_eq!(crate::NEAREST_SAMPLE_BIAS, 1e-4);
        assert_eq!(crate::RADIAL_BLUR_ANGLE_MAX, 360.0);
        assert_eq!(crate::RADIAL_BLUR_DEFAULT_ANGLE, 15.0);
        assert_eq!(crate::ZOOM_BLUR_AMOUNT_MAX, 1.0);
        assert_eq!(crate::ZOOM_BLUR_DEFAULT_AMOUNT, 0.1);
        assert_eq!(
            EffectSpec::from_mode_id(31),
            Some(EffectSpec::RadialBlur {
                angle_degrees: 15.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(32),
            Some(EffectSpec::ZoomBlur { amount: 0.1 })
        );
        let _: fn(&Surface, f32) -> Surface = crate::bulge;
        let _: fn(&Surface, f32) -> Surface = crate::twist;
        let _: fn(f32) -> f32 = crate::sanitize_bulge_amount;
        let _: fn(f32) -> f32 = crate::sanitize_twist_angle;
        assert_eq!(crate::BULGE_AMOUNT_MAX, 1.0);
        assert_eq!(crate::BULGE_DEFAULT_AMOUNT, 0.5);
        assert_eq!(crate::TWIST_ANGLE_MAX, 360.0);
        assert_eq!(crate::TWIST_DEFAULT_ANGLE, 30.0);
        assert_eq!(
            EffectSpec::from_mode_id(33),
            Some(EffectSpec::Bulge { amount: 0.5 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(34),
            Some(EffectSpec::Twist {
                angle_degrees: 30.0
            })
        );
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::black_and_white;
        let _: fn(&Surface, u32) -> Surface = crate::median_blur;
        let _: fn(f32, f32) -> f32 = crate::sanitize_black_and_white_weight;
        let _: fn(u32) -> u32 = crate::sanitize_median_blur_radius;
        assert_eq!(crate::BLACK_AND_WHITE_WEIGHT_MAX, 2.0);
        assert_eq!(crate::BLACK_AND_WHITE_DEFAULT_RED, 0.299);
        assert_eq!(crate::BLACK_AND_WHITE_DEFAULT_GREEN, 0.587);
        assert_eq!(crate::BLACK_AND_WHITE_DEFAULT_BLUE, 0.114);
        assert_eq!(crate::MEDIAN_BLUR_MIN_RADIUS, 1);
        assert_eq!(crate::MEDIAN_BLUR_MAX_RADIUS, 5);
        assert_eq!(crate::MEDIAN_BLUR_DEFAULT_RADIUS, 2);
        assert_eq!(
            EffectSpec::from_mode_id(35),
            Some(EffectSpec::BlackAndWhite {
                red: 0.299,
                green: 0.587,
                blue: 0.114
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(36),
            Some(EffectSpec::MedianBlur { radius: 2 })
        );
        let _: fn(&Surface, u32, u8) -> Surface = crate::surface_blur;
        let _: fn(&Surface, f32) -> Surface = crate::red_eye_removal;
        let _: fn(u32) -> u32 = crate::sanitize_surface_blur_radius;
        let _: fn(f32) -> f32 = crate::sanitize_red_eye_amount;
        assert_eq!(crate::SURFACE_BLUR_MIN_RADIUS, 1);
        assert_eq!(crate::SURFACE_BLUR_MAX_RADIUS, 5);
        assert_eq!(crate::SURFACE_BLUR_DEFAULT_RADIUS, 2);
        assert_eq!(crate::SURFACE_BLUR_DEFAULT_THRESHOLD, 32);
        assert_eq!(crate::RED_EYE_DEFAULT_AMOUNT, 1.0);
        assert_eq!(
            EffectSpec::from_mode_id(37),
            Some(EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 32
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(38),
            Some(EffectSpec::RedEyeRemoval { amount: 1.0 })
        );
        let _: fn(&Surface, u32, f32, f32) -> Surface = crate::fragment_blur;
        let _: fn(&Surface, u32, f32, f32) -> Surface = crate::tile;
        let _: fn(u32) -> u32 = crate::sanitize_fragment_blur_count;
        let _: fn(f32) -> f32 = crate::sanitize_fragment_blur_distance;
        let _: fn(f32) -> f32 = crate::sanitize_fragment_blur_rotation;
        let _: fn(u32) -> u32 = crate::sanitize_tile_size;
        let _: fn(f32) -> f32 = crate::sanitize_tile_intensity;
        let _: fn(f32) -> f32 = crate::sanitize_tile_rotation;
        assert_eq!(crate::FRAGMENT_BLUR_MIN_FRAGMENTS, 2);
        assert_eq!(crate::FRAGMENT_BLUR_MAX_FRAGMENTS, 50);
        assert_eq!(crate::FRAGMENT_BLUR_DEFAULT_FRAGMENTS, 8);
        assert_eq!(crate::FRAGMENT_BLUR_MAX_DISTANCE, 100.0);
        assert_eq!(crate::FRAGMENT_BLUR_DEFAULT_DISTANCE, 8.0);
        assert_eq!(crate::TILE_MIN_SIZE, 2);
        assert_eq!(crate::TILE_MAX_SIZE, 200);
        assert_eq!(crate::TILE_DEFAULT_SIZE, 40);
        assert_eq!(crate::TILE_MIN_INTENSITY, -20.0);
        assert_eq!(crate::TILE_MAX_INTENSITY, 20.0);
        assert_eq!(crate::TILE_DEFAULT_INTENSITY, 8.0);
        assert_eq!(crate::TILE_MIN_ROTATION, -45.0);
        assert_eq!(crate::TILE_MAX_ROTATION, 45.0);
        assert_eq!(crate::TILE_DEFAULT_ROTATION, 30.0);
        assert_eq!(
            EffectSpec::from_mode_id(39),
            Some(EffectSpec::FragmentBlur {
                fragments: 8,
                distance: 8.0,
                rotation_degrees: 0.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(40),
            Some(EffectSpec::Tile {
                tile_size: 40,
                intensity: 8.0,
                rotation_degrees: 30.0
            })
        );
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::color_balance;
        let _: fn(&Surface, f32, f32) -> Surface = crate::highlights_shadows;
        assert_eq!(
            EffectSpec::from_mode_id(41),
            Some(EffectSpec::ColorBalance {
                cyan_red: 0.0,
                magenta_green: 0.0,
                yellow_blue: 0.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(42),
            Some(EffectSpec::HighlightsShadows {
                highlights: 0.0,
                shadows: 0.0
            })
        );
        let _: fn(&Surface, f32, f32, u32) -> Surface = crate::julia_fractal;
        let _: fn(&Surface, f32, f32, f32) -> Surface = crate::mandelbrot;
        let _: fn(f32) -> f32 = crate::sanitize_fractal_zoom;
        let _: fn(f32) -> f32 = crate::sanitize_julia_angle;
        let _: fn(u32) -> u32 = crate::sanitize_julia_iterations;
        let _: fn(f32) -> f32 = crate::sanitize_mandelbrot_center_x;
        let _: fn(f32) -> f32 = crate::sanitize_mandelbrot_center_y;
        assert_eq!(crate::FRACTAL_MIN_ZOOM, 0.1);
        assert_eq!(crate::FRACTAL_MAX_ZOOM, 8.0);
        assert_eq!(crate::FRACTAL_DEFAULT_ZOOM, 1.0);
        assert_eq!(crate::JULIA_DEFAULT_ANGLE, 45.0);
        assert_eq!(crate::JULIA_MIN_ITERATIONS, 16);
        assert_eq!(crate::JULIA_MAX_ITERATIONS, 256);
        assert_eq!(crate::JULIA_DEFAULT_ITERATIONS, 64);
        assert_eq!(crate::MANDELBROT_ITERATIONS, 128);
        assert_eq!(crate::MANDELBROT_MIN_CENTER, -2.5);
        assert_eq!(crate::MANDELBROT_MAX_CENTER, 2.5);
        assert_eq!(crate::MANDELBROT_DEFAULT_CENTER_X, -0.5);
        assert_eq!(crate::MANDELBROT_DEFAULT_CENTER_Y, 0.0);
        assert_eq!(
            EffectSpec::from_mode_id(43),
            Some(EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations: 64
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(44),
            Some(EffectSpec::Mandelbrot {
                zoom: 1.0,
                center_x: -0.5,
                center_y: 0.0
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::lens;
        let _: fn(&Surface, f32, f32) -> Surface = crate::dents;
        let _: fn(f32) -> f32 = crate::sanitize_lens_amount;
        let _: fn(f32) -> f32 = crate::sanitize_dents_scale;
        let _: fn(f32) -> f32 = crate::sanitize_dents_depth;
        assert_eq!(crate::LENS_AMOUNT_MAX, 1.0);
        assert_eq!(crate::DENTS_MIN_SCALE, 4.0);
        assert_eq!(crate::DENTS_MAX_SCALE, 256.0);
        assert_eq!(crate::DENTS_DEFAULT_SCALE, 32.0);
        assert_eq!(crate::DENTS_MAX_DEPTH, 32.0);
        assert_eq!(crate::DENTS_DEFAULT_DEPTH, 4.0);
        assert_eq!(crate::DENTS_SEED_X, 0);
        assert_eq!(crate::DENTS_SEED_Y, 1);
        assert_eq!(
            EffectSpec::from_mode_id(45),
            Some(EffectSpec::Lens { amount: 0.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(46),
            Some(EffectSpec::Dents {
                scale: 32.0,
                depth: 4.0
            })
        );
        let _: fn(&Surface, f32, f32) -> Surface = crate::bevel;
        let _: fn(f32) -> f32 = crate::sanitize_bevel_angle;
        let _: fn(f32) -> f32 = crate::sanitize_bevel_strength;
        assert_eq!(crate::BEVEL_ANGLE_MAX, 360.0);
        assert_eq!(crate::BEVEL_DEFAULT_ANGLE, 45.0);
        assert_eq!(crate::BEVEL_STRENGTH_MAX, 2.0);
        assert_eq!(crate::BEVEL_DEFAULT_STRENGTH, 0.5);
        assert_eq!(
            EffectSpec::from_mode_id(47),
            Some(EffectSpec::Bevel {
                angle_degrees: 45.0,
                strength: 0.5
            })
        );
        let _: fn(&Surface, f32) -> Surface = crate::polar_inversion;
        let _: fn(&Surface, f32) -> Surface = crate::soften;
        let _: fn(f32) -> f32 = crate::sanitize_polar_inversion_amount;
        let _: fn(f32) -> f32 = crate::sanitize_soften_amount;
        assert_eq!(crate::POLAR_INVERSION_AMOUNT_MAX, 4.0);
        assert_eq!(crate::POLAR_INVERSION_EPSILON, 1e-6);
        assert_eq!(crate::SOFTEN_AMOUNT_MAX, 1.0);
        assert_eq!(crate::SOFTEN_MAX_RADIUS, 8.0);
        assert_eq!(
            EffectSpec::from_mode_id(48),
            Some(EffectSpec::PolarInversion { amount: 0.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(49),
            Some(EffectSpec::Soften { amount: 0.0 })
        );
        let _: fn(&Surface, u32, f32) -> Surface = crate::reduce_noise;
        let _: fn(u32) -> u32 = crate::sanitize_reduce_noise_radius;
        let _: fn(f32) -> f32 = crate::sanitize_reduce_noise_strength;
        assert_eq!(crate::REDUCE_NOISE_MIN_RADIUS, 1);
        assert_eq!(crate::REDUCE_NOISE_MAX_RADIUS, 5);
        assert_eq!(crate::REDUCE_NOISE_DEFAULT_RADIUS, 2);
        assert_eq!(crate::REDUCE_NOISE_STRENGTH_MAX, 1.0);
        assert_eq!(crate::REDUCE_NOISE_DEFAULT_STRENGTH, 0.5);
        assert_eq!(
            EffectSpec::from_mode_id(50),
            Some(EffectSpec::ReduceNoise {
                radius: 2,
                strength: 0.5
            })
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
    }

    /// Compile-time check that every signature promised by
    /// `docs/API-CONTRACT.md` exists with the documented shape.
    #[test]
    fn contract_signatures_are_available() {
        // Rgba8
        let _: fn(u8, u8, u8, u8) -> Rgba8 = Rgba8::new;
        let _: fn(u8, u8, u8) -> Rgba8 = Rgba8::opaque;

        // Surface
        let _: fn(u32, u32, Rgba8) -> Surface = Surface::new;
        let _: fn(u32, u32) -> Surface = Surface::transparent;
        let _: fn(u32, u32, Vec<Rgba8>) -> Option<Surface> = Surface::from_pixels;
        let _: fn(&Surface) -> u32 = Surface::width;
        let _: fn(&Surface) -> u32 = Surface::height;
        let _: fn(&Surface) -> &[Rgba8] = Surface::pixels;
        let _: fn(&mut Surface) -> &mut [Rgba8] = Surface::pixels_mut;
        let _: fn(&Surface) -> &[u8] = Surface::as_bytes;
        let _: fn(&Surface, Point) -> Option<Rgba8> = Surface::get;
        let _: fn(&mut Surface, Point, Rgba8) -> bool = Surface::set;
        let _: fn(&mut Surface, Rgba8) = Surface::fill;

        // Layer
        let _: fn(u64, String, Surface) -> Layer =
            |id, name, surface| Layer::new(id, name, surface);

        // Selection
        let _: fn(u32, u32, Rect) -> Selection = Selection::rectangle;
        let _: fn(u32, u32, Rect) -> Selection = Selection::ellipse;
        let _: fn(&Selection, Point) -> u8 = Selection::coverage;

        // Document
        let _: fn(u32, u32) -> Document = Document::new;
        let _: fn(Surface, String) -> Document =
            |surface, name| Document::from_surface(surface, name);
        let _: fn(u32, u32, String, Vec<Layer>) -> Option<Document> =
            |w, h, name, layers| Document::from_layers(w, h, name, layers);
        let _: fn(&Document) -> u32 = Document::width;
        let _: fn(&Document) -> u32 = Document::height;
        let _: fn(&Document) -> &[Layer] = Document::layers;
        let _: fn(&Document) -> &Layer = Document::active_layer;
        let _: fn(&mut Document) -> &mut Layer = Document::active_layer_mut;
        let _: fn(&mut Document, String) -> usize = |doc, name| doc.add_layer(name);
        let _: fn(&mut Document, usize) -> bool = Document::remove_layer;
        let _: fn(&mut Document, usize) -> Option<usize> = Document::duplicate_layer;
        let _: fn(&mut Document, usize, usize) -> bool = Document::move_layer;
        let _: fn(&Document) -> Surface = Document::composite;
        let _: fn(&mut Document) = Document::flatten;
        let _: fn(&Document) -> Option<&Selection> = Document::selection;
        let _: fn(&mut Document, Option<Selection>) = Document::set_selection;
        let _: fn(&Document) -> DocumentSnapshot = Document::snapshot;
        let _: fn(&mut Document, DocumentSnapshot) = Document::restore;

        // History
        let _: fn(usize) -> History = History::new;
        let _: fn(&mut History, DocumentSnapshot) = History::record;
        let _: fn(&mut History, &Document) -> Option<DocumentSnapshot> = History::undo;
        let _: fn(&mut History, &Document) -> Option<DocumentSnapshot> = History::redo;
        let _: fn(&History) -> bool = History::can_undo;
        let _: fn(&History) -> bool = History::can_redo;
        let _: fn(&mut History, DocumentSnapshot, &str) =
            |history, snapshot, label| history.record_labeled(snapshot, label);
        let _: fn(&mut History, u64) = History::set_memory_limit;
        let _: fn(&History) -> u64 = History::memory_usage;
        let _: fn(&History) -> u64 = History::snapshot_bytes;
        let _: fn(&History) -> u64 = History::memory_limit;
        let _: fn(&History) -> usize = History::compressed_count;
        let _: fn(&DocumentSnapshot) -> u64 = crate::snapshot_bytes;
        let _: fn(&DocumentSnapshot) -> Vec<u8> = crate::encode_snapshot;
        let _: fn(&[u8]) -> Option<DocumentSnapshot> = crate::decode_snapshot;
        assert_eq!(crate::SNAPSHOT_CODEC_VERSION, 3);
        assert_eq!(crate::SNAPSHOT_OVERHEAD_BYTES, 128);
        assert_eq!(crate::LAYER_OVERHEAD_BYTES, 128);
        assert_eq!(crate::SELECTION_OVERHEAD_BYTES, 64);
        let _: fn(&History) -> Option<&str> = History::undo_label;
        let _: fn(&History) -> Option<&str> = History::redo_label;
        let _: fn(&History) -> usize = |history| history.undo_labels().count();
        let _: fn(&History) -> usize = |history| history.redo_labels().count();
        assert_eq!(DEFAULT_HISTORY_LABEL, "Change");

        // Brush
        let _: fn(
            &mut Surface,
            Option<&Selection>,
            Rgba8,
            &BrushSettings,
            BrushKind,
            Point,
            Point,
        ) = paint_line;

        // Effects
        let _: fn(&Surface, &EffectSpec) -> Surface = apply_effect;
        let _: fn(&Surface, &Surface, Option<&Selection>) -> Surface = apply_masked;
        let _: fn(Rgba8, &EffectSpec) -> Rgba8 = apply_effect_pixel;
        let _: fn(&EffectSpec) -> &'static str = EffectSpec::label;
        let _: fn(&Surface, f32) -> Surface = gaussian_blur;
        let _: fn(f32) -> Vec<f32> = gaussian_kernel;
        let _: fn(f32) -> usize = gaussian_radius;
        let _: fn(f32) -> f32 = gaussian_sigma;
        let _specs = [
            EffectSpec::Invert,
            EffectSpec::Grayscale,
            EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0,
            },
            EffectSpec::Sepia,
            EffectSpec::GaussianBlur { radius: 0.0 },
            EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0,
            },
            EffectSpec::Posterize { levels: 8 },
            EffectSpec::Pixelate { size: 8 },
            EffectSpec::EdgeDetect { strength: 1.0 },
            EffectSpec::Threshold { level: 0.5 },
            EffectSpec::Noise {
                amount: 0.25,
                monochrome: false,
            },
            EffectSpec::Sharpen { amount: 1.0 },
            EffectSpec::Emboss { amount: 1.0 },
        ];

        // Selection combination
        let _: fn(&mut Selection, &Selection, SelectionCombineMode) = Selection::combine;
        let _: fn(&mut Selection, &Selection, SelectionCombineMode) -> bool =
            Selection::try_combine;
        let _: fn(&Selection, f32) -> Selection = Selection::feather;
        let _: fn(&Selection) -> Selection = Selection::inverted;
        let _: fn(&Selection, u8) -> Vec<[Point; 2]> = Selection::boundary_segments;
        let _: fn(&Selection, i32, i32) -> Selection = Selection::translate;
        let _: fn(&Selection, f32, f32, f32) -> Selection = Selection::transformed;
        let _: fn(f32) -> f32 = sanitize_selection_transform_scale;
        assert_eq!(SELECTION_TRANSFORM_MIN_SCALE, 0.05);
        assert_eq!(SELECTION_TRANSFORM_MAX_SCALE, 20.0);
        assert_eq!(SELECTION_TRANSFORM_DEFAULT_SCALE, 1.0);
        assert_eq!(sanitize_selection_transform_scale(f32::NAN), 1.0);
        assert_eq!(sanitize_selection_transform_scale(0.0), 0.05);
        assert_eq!(sanitize_selection_transform_scale(1000.0), 20.0);
        let _: fn(&mut Document) -> bool = Document::invert_selection;
        let _: fn(&Surface, Point, u8, MagicWandOptions) -> Selection = magic_wand;
        let _magic_options = [MagicWandOptions::Contiguous, MagicWandOptions::Global];
        let _modes = [
            SelectionCombineMode::Replace,
            SelectionCombineMode::Add,
            SelectionCombineMode::Subtract,
            SelectionCombineMode::Intersect,
            SelectionCombineMode::Xor,
        ];

        // Layer groups
        let _: fn(&Document) -> &[usize] = Document::active_path;
        let _: fn(&mut Document, &[usize]) -> bool = Document::set_active_path;
        let _: fn(&Document) -> usize = Document::total_layer_count;
        let _: fn(&mut Document, &str) -> usize = |doc, name| doc.add_group(name);
        let _: fn(&mut Document, usize, &str) -> Option<usize> =
            |doc, index, name| doc.group_layer(index, name);
        let _: fn(&mut Document, usize) -> bool = Document::ungroup;
        let _: fn(&mut Document, usize, usize) -> bool = Document::move_layer_into_group;
        let _: fn(&mut Document, usize, &str) -> Option<usize> =
            |doc, group, name| doc.add_layer_to_group(group, name);
        let _: fn(&Document) -> Vec<Layer> = Document::render_layers;
        let _: fn(u64, &str, u32, u32, Vec<Layer>) -> Layer =
            |id, name, width, height, children| Layer::group(id, name, width, height, children);
        assert!(
            Layer::new(1, "b", Surface::transparent(1, 1))
                .children()
                .is_empty()
        );

        // Canvas / layer operations
        let _: fn(&mut Document, usize) -> bool = Document::merge_down;
        let _: fn(&mut Document, Rect) -> bool = Document::crop;
        let _: fn(&mut Document) -> bool = Document::crop_to_selection;
        let _: fn(&mut Document) -> bool = Document::rotate_90_cw;
        let _: fn(&mut Document) -> bool = Document::rotate_90_ccw;
        let _: fn(&mut Document) -> bool = Document::flip_horizontal;
        let _: fn(&mut Document) -> bool = Document::flip_vertical;
        let _: fn(&mut Document, u32, u32, ResampleFilter) -> bool = Document::resize_image;
        let _: fn(&mut Document, u32, u32, CanvasAnchor) -> bool = Document::resize_canvas_anchored;
        let _: fn(&mut Document, f32) -> bool = Document::rotate;
        let _: fn(&mut Document, u32, u32, CanvasAnchor, Rgba8) -> bool =
            Document::resize_canvas_anchored_with_fill;
        let _: fn(&mut Document, f32) -> bool = Document::rotate_active_layer;
        let _: fn(&mut Document) -> bool = Document::flip_active_layer_horizontal;
        let _: fn(&mut Document) -> bool = Document::flip_active_layer_vertical;
        let _: fn(&mut Document, f32, f32) -> bool = Document::transform_active_layer;
        let _: fn(&Document) -> (f32, f32) = Document::dpi;
        let _: fn(&Document) -> f32 = Document::dpi_x;
        let _: fn(&Document) -> f32 = Document::dpi_y;
        let _: fn(&mut Document, f32, f32) = Document::set_dpi;
        let _: fn(u32, u32, f32, f32) -> Document = Document::new_with_dpi;
        let _: fn(f32) -> f32 = sanitize_dpi;
        assert_eq!(DPI_DEFAULT, 96.0);
        assert_eq!(DPI_MIN, 1.0);
        assert_eq!(DPI_MAX, 1000.0);
        let _: fn(u32, u32, f32) -> (u32, u32) = rotated_canvas_size;
        let _filters = [ResampleFilter::Nearest, ResampleFilter::Bilinear];

        // Shapes
        let _: fn(&mut Surface, Option<&Selection>, Rect, Rgba8, ShapeOptions) = paint_rect;
        let _: fn(&mut Surface, Option<&Selection>, Rect, Rgba8, ShapeOptions) = paint_ellipse;
        let _: fn(&mut Surface, Option<&Selection>, Point, Point, Rgba8, f32) = paint_line_shape;
        #[allow(clippy::type_complexity)]
        let _: fn(
            &mut Surface,
            Option<&Selection>,
            Point,
            Point,
            Rgba8,
            f32,
        ) -> Option<Rect> = paint_line_shape_dirty;
        #[allow(clippy::type_complexity)]
        let _: fn(
            &mut Surface,
            Option<&Selection>,
            &[Point],
            Rgba8,
            bool,
            f32,
        ) -> Option<Rect> = paint_polygon_shape;
        #[allow(clippy::type_complexity)]
        let _: fn(&mut Surface, Option<&Selection>, Rgba8, Point, Point) -> Option<Rect> =
            paint_pencil_line;
        let _: fn(f32) -> f32 = sanitize_stroke_width;
        let _: fn(&mut Surface, Option<&Selection>, Point, Point, GradientOptions) = paint_gradient;
        let _gradient_kinds = [
            GradientKind::Linear,
            GradientKind::LinearReflected,
            GradientKind::Diamond,
            GradientKind::Radial,
            GradientKind::Conical,
            GradientKind::SpiralClockwise,
            GradientKind::SpiralAnticlockwise,
        ];
        assert_eq!(GradientKind::COUNT, 7);
        assert_eq!(GradientKind::ALL.len(), 7);
        let _gradient_options =
            GradientOptions::new(GradientKind::Radial, Rgba8::BLACK, Rgba8::WHITE);
        assert_eq!(GradientKind::ALL.len(), GradientKind::COUNT);

        // Clone stamp
        type CloneStampFn = fn(
            &mut Surface,
            Option<&Selection>,
            &Surface,
            Point,
            &BrushSettings,
            Point,
        ) -> Option<Rect>;
        type CloneLineFn = fn(
            &mut Surface,
            Option<&Selection>,
            &Surface,
            Point,
            &BrushSettings,
            Point,
            Point,
        ) -> Option<Rect>;
        let _: CloneStampFn = clone_stamp;
        let _: CloneLineFn = clone_line;

        // Recolor tool
        type RecolorStampFn = fn(
            &mut Surface,
            Option<&Selection>,
            Rgba8,
            Rgba8,
            u8,
            &BrushSettings,
            Point,
        ) -> Option<Rect>;
        type RecolorLineFn = fn(
            &mut Surface,
            Option<&Selection>,
            Rgba8,
            Rgba8,
            u8,
            &BrushSettings,
            Point,
            Point,
        ) -> Option<Rect>;
        let _: RecolorStampFn = recolor_stamp;
        let _: RecolorLineFn = recolor_line;
        let _: fn(Rgba8, Rgba8, u8) -> bool = recolor_matches;

        let _styles = [ShapeStyle::Filled, ShapeStyle::Outline];
        let _shape_options = ShapeOptions::outline(2.0);
        assert_eq!(ShapeStyle::ALL.len(), ShapeStyle::COUNT);
        assert_eq!(ShapeOptions::default().style, ShapeStyle::Filled);
        let _anchors = [
            CanvasAnchor::TopLeft,
            CanvasAnchor::Top,
            CanvasAnchor::TopRight,
            CanvasAnchor::Left,
            CanvasAnchor::Center,
            CanvasAnchor::Right,
            CanvasAnchor::BottomLeft,
            CanvasAnchor::Bottom,
            CanvasAnchor::BottomRight,
        ];

        // Enum contract
        assert_eq!(BlendMode::ALL.len(), 21);
        assert_eq!(EffectSpec::ALL.len(), EffectSpec::COUNT);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(EffectSpec::GaussianBlur { radius: 0.0 }.mode_id(), 4);
        assert_eq!(
            EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0
            }
            .mode_id(),
            5
        );
        assert_eq!(EffectSpec::Posterize { levels: 8 }.mode_id(), 6);
        assert_eq!(EffectSpec::Pixelate { size: 8 }.mode_id(), 7);
        assert_eq!(EffectSpec::EdgeDetect { strength: 1.0 }.mode_id(), 8);
        assert_eq!(EffectSpec::Threshold { level: 0.5 }.mode_id(), 9);
        let _: fn(u8, [u8; 5]) -> u8 = curve_channel;
        let _: fn([u8; 5]) -> [u8; 256] = curves_lut;
        assert_eq!(
            EffectSpec::Curves {
                points: CURVES_IDENTITY
            }
            .mode_id(),
            13
        );
        assert_eq!(
            EffectSpec::Glow {
                radius: 8.0,
                intensity: 1.0
            }
            .mode_id(),
            14
        );
        let _: fn(&Surface, f32, f32) -> Surface = glow;
        let _: fn(f32) -> f32 = sanitize_glow_intensity;
        assert_eq!(EffectSpec::OilPaint { brush_size: 3 }.mode_id(), 15);
        let _: fn(&Surface, u32) -> Surface = oil_paint;
        let _: fn(u32) -> u32 = sanitize_oil_brush_size;
        let _: fn(&Surface, f32, f32) -> Surface = motion_blur;
        let _: fn(&Surface, f32) -> Surface = pencil_sketch;
        let _: fn(f32) -> f32 = sanitize_motion_blur_distance;
        let _: fn(f32) -> f32 = sanitize_motion_blur_angle;
        let _: fn(f32) -> f32 = sanitize_pencil_sketch_strength;
        assert_eq!(
            EffectSpec::MotionBlur {
                distance: 8.0,
                angle: 0.0
            }
            .mode_id(),
            16
        );
        assert_eq!(EffectSpec::PencilSketch { strength: 1.0 }.mode_id(), 17);
        assert_eq!(
            EffectSpec::Noise {
                amount: 0.25,
                monochrome: true
            }
            .mode_id(),
            10
        );
        assert_eq!(EffectSpec::Sharpen { amount: 1.0 }.mode_id(), 11);
        assert_eq!(EffectSpec::Emboss { amount: 1.0 }.mode_id(), 12);
        assert_eq!(levels_lut(0.0, 1.0, 1.0)[0], 0);
        assert_eq!(levels_lut(0.0, 1.0, 1.0)[255], 255);
        assert_eq!(posterize_lut(2)[255], 255);
        let _: fn(&Surface, u32) -> Surface = pixelate;
        let _: fn(&Surface, f32) -> Surface = edge_detect;
        let _: fn(f32, f32) -> f32 = threshold_luma;
        let _: fn(u32) -> u32 = sanitize_pixelate_size;
        let _: fn(f32) -> f32 = sanitize_edge_strength;
        let _: fn(f32) -> f32 = sanitize_threshold_level;
        let _: fn(&Surface, f32, bool) -> Surface = noise;
        let _: fn(&Surface, f32) -> Surface = sharpen;
        let _: fn(&Surface, f32) -> Surface = emboss;
        let _: fn(u32, u32, u32) -> u32 = noise_hash;
        let _: fn(u32, u32, u32) -> f32 = noise_unit;
        let _: fn(f32) -> f32 = sanitize_noise_amount;
        let _: fn(f32) -> f32 = sanitize_sharpen_amount;
        let _: fn(f32) -> f32 = sanitize_emboss_amount;
        assert_eq!(SelectionCombineMode::ALL.len(), SelectionCombineMode::COUNT);
        assert_eq!(MagicWandOptions::ALL.len(), MagicWandOptions::COUNT);
        assert_eq!(ResampleFilter::ALL.len(), ResampleFilter::COUNT);
        assert_eq!(CanvasAnchor::ALL.len(), CanvasAnchor::COUNT);
        assert_eq!(CanvasAnchor::COUNT, 9);
        assert_eq!(MAX_IMAGE_DIMENSION, 16384);
        assert!(Tool::ALL.contains(&Tool::Brush));
        assert!(Tool::ALL.contains(&Tool::Eraser));
        assert!(Tool::ALL.contains(&Tool::RectSelect));
        assert!(Tool::ALL.contains(&Tool::EllipseSelect));
        assert!(Tool::ALL.contains(&Tool::Move));
        assert!(Tool::ALL.contains(&Tool::Fill));
        assert!(Tool::ALL.contains(&Tool::Eyedropper));
        assert!(Tool::ALL.contains(&Tool::RectangleShape));
        assert!(Tool::ALL.contains(&Tool::EllipseShape));
        assert!(Tool::ALL.contains(&Tool::LineShape));
        assert!(Tool::ALL.contains(&Tool::Text));
        assert_eq!(Tool::COUNT, 33);
        assert!(Tool::ALL.contains(&Tool::RoundedRect));
        assert!(Tool::ALL.contains(&Tool::Crop));
        assert!(Tool::ALL.contains(&Tool::Smudge));
        assert!(Tool::ALL.contains(&Tool::BlurBrush));
        assert!(Tool::ALL.contains(&Tool::SharpenBrush));
        assert!(Tool::ALL.contains(&Tool::Dodge));
        assert!(Tool::ALL.contains(&Tool::Burn));
        assert_eq!(Tool::Crop.shortcut(), Some('c'));
        assert_eq!(Tool::Smudge.shortcut(), Some('n'));
        assert!(Tool::RoundedRect.is_shape());
        assert!(Tool::Smudge.is_paint());
        assert!(!Tool::Crop.is_paint());
        assert!(Tool::ALL.contains(&Tool::Gradient));
        assert!(Tool::ALL.contains(&Tool::CloneStamp));
        assert_eq!(Tool::CloneStamp.shortcut(), Some('l'));
        assert!(Tool::ALL.contains(&Tool::Recolor));
        assert!(Tool::ALL.contains(&Tool::Pencil));
        assert!(Tool::ALL.contains(&Tool::FreeformShape));
        assert_eq!(Tool::Pencil.shortcut(), Some('p'));
        assert_eq!(Tool::Eyedropper.shortcut(), Some('k'));
        assert!(Tool::ALL.contains(&Tool::Zoom));
        assert!(Tool::ALL.contains(&Tool::Pan));
        assert!(Tool::ALL.contains(&Tool::MoveSelection));
        assert!(Tool::ALL.contains(&Tool::CurveShape));
        assert_eq!(Tool::CurveShape.label(), "Curve");
        assert_eq!(Tool::CurveShape.shortcut(), Some('o'));
        assert!(Tool::CurveShape.is_shape());
        assert_eq!(Tool::Zoom.shortcut(), Some('z'));
        assert_eq!(Tool::Pan.shortcut(), Some('h'));
        assert_eq!(Tool::MoveSelection.shortcut(), Some('m'));
        assert_eq!(
            Tool::from_shortcut('s'),
            Some(Tool::SELECT_SHORTCUT_GROUP[0])
        );
        assert_eq!(
            Tool::from_shortcut('o'),
            Some(Tool::SHAPE_SHORTCUT_GROUP[0])
        );
        assert_eq!(
            Tool::LineShape.shortcut_cycle(false),
            Some(Tool::CurveShape)
        );
        assert_eq!(Tool::from_shortcut('m'), Some(Tool::Move));
        let _: fn(Tool, bool) -> Option<Tool> = Tool::shortcut_cycle;
        let _: fn(Tool) -> Option<&'static [Tool]> = Tool::shortcut_group;
        let _: fn(char) -> Option<&'static [Tool]> = Tool::shortcut_group_for;
        assert_eq!(
            Tool::RectSelect.shortcut_cycle(false),
            Some(Tool::LassoSelect)
        );
        assert_eq!(Tool::RectSelect.shortcut_cycle(true), Some(Tool::MagicWand));
        assert_eq!(Tool::MoveSelection.shortcut_cycle(false), Some(Tool::Move));
        assert_eq!(Tool::Recolor.shortcut_cycle(false), None);
        assert_eq!(Tool::Recolor.shortcut_group(), None);
        assert_eq!(Tool::shortcut_group_for('r'), None);
        assert_eq!(Tool::Recolor.shortcut(), Some('r'));
        assert_eq!(Tool::Gradient.shortcut(), Some('g'));
    }

    /// End-to-end flow through the public API only, the way the UI uses it:
    /// select, paint, undo, redo, flatten, save-ish snapshot.
    #[test]
    fn paint_undo_redo_flow_through_public_api() {
        let mut doc = Document::new(16, 16);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        let mut history = History::new(8);

        history.record(doc.snapshot());
        doc.select_rect(Rect::new(0, 0, 8, 16));
        let settings = BrushSettings {
            radius: 2.0,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        doc.paint_stroke(
            Rgba8::BLACK,
            &settings,
            BrushKind::Paint,
            Point::new(2, 8),
            Point::new(13, 8),
        );
        assert_eq!(
            doc.active_layer().surface.get(Point::new(4, 8)),
            Some(Rgba8::BLACK)
        );
        // Selection clipped the stroke.
        assert_eq!(
            doc.active_layer().surface.get(Point::new(12, 8)),
            Some(Rgba8::WHITE)
        );

        let previous = history.undo(&doc).expect("one undo step");
        doc.restore(previous);
        assert_eq!(
            doc.active_layer().surface.get(Point::new(4, 8)),
            Some(Rgba8::WHITE)
        );

        let next = history.redo(&doc).expect("one redo step");
        doc.restore(next);
        assert_eq!(
            doc.active_layer().surface.get(Point::new(4, 8)),
            Some(Rgba8::BLACK)
        );

        // Composite and flatten agree.
        let composite = doc.composite();
        doc.flatten();
        assert_eq!(doc.layer_count(), 1);
        assert_eq!(doc.active_layer().surface, composite);
    }
}

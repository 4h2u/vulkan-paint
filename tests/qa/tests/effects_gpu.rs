//! GPU-vs-CPU parity for pointwise effects, on a real Vulkan adapter without
//! any display (headless compute + readback).
//!
//! This is an independent cross-crate check of `vpaint_gpu::GpuEngine::apply_effect`
//! against the CPU reference `vpaint_core::apply_effect` from the QA suite (the
//! GPU crate has its own, narrower unit tests). If no usable Vulkan adapter is
//! available the tests print the exact reason and return early instead of
//! failing, so the QA suite stays runnable on machines without `/dev/dri`.

mod common;

use common::gpu::{assert_effect_parity, gradient_surface, headless_engine};
use vpaint_core::{
    EffectSpec, Rect, Rgba8, Selection, Surface, apply_effect, apply_masked, identity_cube_lut,
};
use vpaint_gpu::GpuError;

/// GPU tolerance in LSB per RGB channel. Levels/Posterize/Threshold are driven
/// by CPU-side formulas/LUTs and must match bit-exactly (tolerance 0); Pixelate
/// can differ by 1 LSB at `.5` rounding boundaries of the GPU f32 division, all
/// other analytic effects may differ by normalized-unorm rounding (2).
fn tolerance_for(spec: &EffectSpec) -> i16 {
    match spec {
        EffectSpec::Levels { .. } | EffectSpec::Posterize { .. } | EffectSpec::Threshold { .. } => {
            0
        }
        EffectSpec::Pixelate { .. } | EffectSpec::EdgeDetect { .. } => 2,
        _ => 2,
    }
}

/// All effect variants including sanitizing edge cases.
fn pixel_color(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn effect_specs() -> Vec<EffectSpec> {
    let mut specs: Vec<EffectSpec> = EffectSpec::ALL.to_vec();
    specs.extend([
        EffectSpec::BrightnessContrast {
            brightness: 0.25,
            contrast: -0.5,
        },
        EffectSpec::BrightnessContrast {
            brightness: -1.0,
            contrast: 1.0,
        },
        // Non-finite / out-of-range parameters must be sanitized identically.
        EffectSpec::BrightnessContrast {
            brightness: f32::NAN,
            contrast: f32::INFINITY,
        },
        EffectSpec::BrightnessContrast {
            brightness: -2.5,
            contrast: 3.0,
        },
        // Levels: normal, reversed, zero span and non-finite/out-of-range params.
        EffectSpec::Levels {
            black: 0.2,
            white: 0.8,
            gamma: 2.0,
        },
        EffectSpec::Levels {
            black: 0.1,
            white: 0.9,
            gamma: 0.25,
        },
        EffectSpec::Levels {
            black: 0.9,
            white: 0.1,
            gamma: 1.0,
        },
        EffectSpec::Levels {
            black: 0.5,
            white: 0.5,
            gamma: 1.0,
        },
        EffectSpec::Levels {
            black: f32::NAN,
            white: f32::INFINITY,
            gamma: f32::NAN,
        },
        EffectSpec::Levels {
            black: -5.0,
            white: 5.0,
            gamma: 100.0,
        },
        // Posterize: clamped band counts including 0/1 -> 2 and 1000 -> 32.
        EffectSpec::Posterize { levels: 0 },
        EffectSpec::Posterize { levels: 1 },
        EffectSpec::Posterize { levels: 2 },
        EffectSpec::Posterize { levels: 3 },
        EffectSpec::Posterize { levels: 7 },
        EffectSpec::Posterize { levels: 16 },
        EffectSpec::Posterize { levels: 32 },
        EffectSpec::Posterize { levels: 33 },
        EffectSpec::Posterize { levels: 1000 },
        // Pixelate: identity sizes (0/1) and the 2..=64 clamp boundaries.
        EffectSpec::Pixelate { size: 0 },
        EffectSpec::Pixelate { size: 1 },
        EffectSpec::Pixelate { size: 2 },
        EffectSpec::Pixelate { size: 3 },
        EffectSpec::Pixelate { size: 7 },
        EffectSpec::Pixelate { size: 64 },
        EffectSpec::Pixelate { size: 65 },
        EffectSpec::Pixelate { size: 1000 },
        // EdgeDetect: strength clamp/NaN/infinity edges.
        EffectSpec::EdgeDetect { strength: -1.0 },
        EffectSpec::EdgeDetect { strength: 0.0 },
        EffectSpec::EdgeDetect { strength: 0.5 },
        EffectSpec::EdgeDetect { strength: 2.0 },
        EffectSpec::EdgeDetect { strength: 5.0 },
        EffectSpec::EdgeDetect { strength: f32::NAN },
        EffectSpec::EdgeDetect {
            strength: f32::INFINITY,
        },
        // Threshold: level clamp/NaN/infinity + boundary values.
        EffectSpec::Threshold { level: -1.0 },
        EffectSpec::Threshold { level: 0.0 },
        EffectSpec::Threshold { level: 0.25 },
        EffectSpec::Threshold { level: 0.75 },
        EffectSpec::Threshold { level: 1.0 },
        EffectSpec::Threshold { level: 2.0 },
        EffectSpec::Threshold { level: f32::NAN },
        EffectSpec::Threshold {
            level: f32::INFINITY,
        },
        // Noise: amount clamp/NaN/infinity, monochrome and coloured.
        EffectSpec::Noise {
            amount: 0.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 0.001,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 0.25,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 1.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: f32::NAN,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: f32::INFINITY,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: -1.0,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 2.0,
            monochrome: false,
        },
        // Sharpen/Emboss: amount clamp/NaN/infinity extremes.
        EffectSpec::Sharpen { amount: 0.0 },
        EffectSpec::Sharpen { amount: 0.25 },
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Sharpen { amount: 2.0 },
        EffectSpec::Sharpen { amount: -1.0 },
        EffectSpec::Sharpen { amount: 3.0 },
        EffectSpec::Sharpen { amount: f32::NAN },
        EffectSpec::Sharpen {
            amount: f32::INFINITY,
        },
        EffectSpec::Emboss { amount: 0.0 },
        EffectSpec::Emboss { amount: 0.25 },
        EffectSpec::Emboss { amount: 1.0 },
        EffectSpec::Emboss { amount: 2.0 },
        EffectSpec::Emboss { amount: -1.0 },
        EffectSpec::Emboss { amount: 3.0 },
        EffectSpec::Emboss { amount: f32::NAN },
        EffectSpec::Emboss {
            amount: f32::INFINITY,
        },
        // Curves: identity, S-curve, inverted, flat/non-monotonic extremes.
        EffectSpec::Curves {
            points: vpaint_core::CURVES_IDENTITY,
        },
        EffectSpec::Curves {
            points: [0, 32, 128, 224, 255],
        },
        EffectSpec::Curves {
            points: [255, 191, 127, 63, 0],
        },
        EffectSpec::Curves {
            points: [0, 0, 0, 0, 0],
        },
        EffectSpec::Curves {
            points: [255, 255, 255, 255, 255],
        },
        EffectSpec::Curves {
            points: [255, 0, 255, 0, 255],
        },
        EffectSpec::Curves {
            points: [0, 64, 128, 192, 192],
        },
        // Glow: default, radius/intensity clamps, NaN/infinity and identity edges.
        EffectSpec::Glow {
            radius: vpaint_core::GLOW_RADIUS_DEFAULT,
            intensity: vpaint_core::GLOW_INTENSITY_DEFAULT,
        },
        EffectSpec::Glow {
            radius: 0.0,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 1.0,
            intensity: 0.5,
        },
        EffectSpec::Glow {
            radius: 3.0,
            intensity: 2.0,
        },
        EffectSpec::Glow {
            radius: 64.0,
            intensity: 4.0,
        },
        EffectSpec::Glow {
            radius: 100.0,
            intensity: 5.0,
        },
        EffectSpec::Glow {
            radius: f32::NAN,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 5.0,
            intensity: 0.0,
        },
        EffectSpec::Glow {
            radius: 5.0,
            intensity: f32::NAN,
        },
        EffectSpec::Glow {
            radius: f32::INFINITY,
            intensity: f32::INFINITY,
        },
        // Oil Paint: clamps 0/1, default, mid, max and oversized.
        EffectSpec::OilPaint { brush_size: 0 },
        EffectSpec::OilPaint { brush_size: 1 },
        EffectSpec::OilPaint { brush_size: 2 },
        EffectSpec::OilPaint { brush_size: 3 },
        EffectSpec::OilPaint { brush_size: 5 },
        EffectSpec::OilPaint { brush_size: 8 },
        EffectSpec::OilPaint { brush_size: 100 },
        // Motion Blur: distance/angle clamps, identity edge and NaN angles.
        EffectSpec::MotionBlur {
            distance: 0.0,
            angle: 0.0,
        },
        EffectSpec::MotionBlur {
            distance: 0.5,
            angle: 0.0,
        },
        EffectSpec::MotionBlur {
            distance: 2.0,
            angle: 0.0,
        },
        EffectSpec::MotionBlur {
            distance: 8.0,
            angle: 45.0,
        },
        EffectSpec::MotionBlur {
            distance: 64.0,
            angle: 90.0,
        },
        EffectSpec::MotionBlur {
            distance: 100.0,
            angle: f32::NAN,
        },
        // Pencil Sketch: strength clamps and extremes.
        EffectSpec::PencilSketch { strength: 0.0 },
        EffectSpec::PencilSketch { strength: 0.5 },
        EffectSpec::PencilSketch { strength: 1.0 },
        EffectSpec::PencilSketch { strength: 2.0 },
        EffectSpec::PencilSketch { strength: 4.0 },
        EffectSpec::PencilSketch { strength: 100.0 },
        EffectSpec::PencilSketch { strength: f32::NAN },
        // Hue/Saturation: identity, hue shifts, saturation/lightness extremes,
        // wrap and clamps including NaN/infinity.
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 120.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: -120.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: -1.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.5,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.5,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: -0.5,
        },
        EffectSpec::HueSaturation {
            hue: 180.0,
            saturation: 1.0,
            lightness: -1.0,
        },
        EffectSpec::HueSaturation {
            hue: f32::NAN,
            saturation: f32::NAN,
            lightness: f32::NAN,
        },
        EffectSpec::HueSaturation {
            hue: f32::INFINITY,
            saturation: f32::INFINITY,
            lightness: f32::NEG_INFINITY,
        },
    ]);
    specs
}

#[test]
fn gpu_effect_matches_cpu_for_every_spec() {
    let Some(mut engine) = headless_engine("effects") else {
        return;
    };
    let surface = gradient_surface(9, 7);

    for spec in effect_specs()
        .into_iter()
        .filter(|spec| !spec.runs_on_cpu_only())
    {
        let gpu = engine
            .apply_effect(&surface, &spec)
            .unwrap_or_else(|error| panic!("GPU effect {spec:?} failed: {error}"));
        let cpu = apply_effect(&surface, &spec);
        assert_effect_parity(&gpu, &cpu, tolerance_for(&spec), &format!("{spec:?}"));
    }
}

#[test]
fn atkinson_engine_uses_exact_cpu_fallback() {
    let Some(mut engine) = headless_engine("atkinson") else {
        return;
    };
    let surface = Surface::from_pixels(
        3,
        1,
        vec![
            Rgba8::new(120, 120, 120, 0),
            Rgba8::new(120, 120, 120, 77),
            Rgba8::new(120, 120, 120, 201),
        ],
    )
    .unwrap();
    let spec = EffectSpec::Atkinson {
        threshold: 0.5,
        amount: 1.0,
        color: false,
    };
    let output = engine
        .apply_effect(&surface, &spec)
        .expect("Atkinson CPU fallback");
    assert_eq!(output, apply_effect(&surface, &spec));
    assert_eq!(output.pixels()[1].r, 255);
    assert_eq!(output.pixels()[1].a, 77);
}

#[test]
fn dither3_gpu_parity_and_sequential_fallbacks() {
    let Some(mut engine) = headless_engine("dither3") else {
        return;
    };
    let surface = gradient_surface(65, 65);
    for color in [false, true] {
        for levels in 2..=4 {
            let spec = EffectSpec::BlueNoise {
                levels,
                amount: 0.5,
                color,
            };
            let gpu = engine.apply_effect(&surface, &spec).unwrap();
            assert_eq!(gpu, apply_effect(&surface, &spec));
        }
    }
    for spec in [
        EffectSpec::FloydSteinberg {
            threshold: 0.5,
            amount: 1.0,
            color: false,
        },
        EffectSpec::PaletteDither {
            kernel: 0,
            amount: 1.0,
            palette: 0,
        },
        EffectSpec::PaletteDither {
            kernel: 1,
            amount: 1.0,
            palette: 1,
        },
    ] {
        assert!(spec.runs_on_cpu_only());
        assert_eq!(
            engine.apply_effect(&surface, &spec).unwrap(),
            apply_effect(&surface, &spec)
        );
    }
}

#[test]
fn palette_map_gpu_parity() {
    let Some(mut engine) = headless_engine("palette-map") else {
        return;
    };
    let surface = gradient_surface(65, 65);
    for preserve_luminance in [false, true] {
        for softness in [0.0, 0.25, 0.8, 1.0] {
            let spec = EffectSpec::PaletteMap {
                colors: vpaint_core::recolor_effects::PALETTE_MAP_DEFAULT_COLORS,
                softness,
                strength: 1.0,
                preserve_luminance,
            };
            assert!(!spec.runs_on_cpu_only());
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|e| panic!("PaletteMap GPU failed: {e}"));
            let cpu = apply_effect(&surface, &spec);
            assert_effect_parity(&gpu, &cpu, 2, &format!("PaletteMap soft={softness} lum={preserve_luminance}"));
        }
    }
    // Zero strength is identity.
    let spec = EffectSpec::PaletteMap {
        colors: vpaint_core::recolor_effects::PALETTE_MAP_DEFAULT_COLORS,
        softness: 0.5,
        strength: 0.0,
        preserve_luminance: false,
    };
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    assert_eq!(gpu, surface);
}

#[test]
fn palette_map_gpu_parity_small_grid() {
    let Some(mut engine) = headless_engine("palette-map-small") else {
        return;
    };
    // Exact small-grid semantics: 2x2 with known colors.
    let pixels = vec![
        Rgba8::opaque(0, 0, 0),
        Rgba8::opaque(255, 255, 255),
        Rgba8::opaque(128, 128, 128),
        Rgba8::opaque(55, 45, 100),
    ];
    let surface = Surface::from_pixels(2, 2, pixels).unwrap();
    let spec = EffectSpec::PaletteMap {
        colors: vpaint_core::recolor_effects::PALETTE_MAP_DEFAULT_COLORS,
        softness: 0.0,
        strength: 1.0,
        preserve_luminance: false,
    };
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    let cpu = apply_effect(&surface, &spec);
    assert_effect_parity(&gpu, &cpu, 2, "PaletteMap 2x2");
    // Alpha must be preserved.
    for (g, c) in gpu.pixels().iter().zip(cpu.pixels().iter()) {
        assert_eq!(g.a, c.a);
    }
}

#[test]
fn gradient_map_gpu_parity() {
    let Some(mut engine) = headless_engine("gradient-map") else {
        return;
    };
    let surface = gradient_surface(65, 65);
    // Default gradient, full strength.
    let spec = EffectSpec::GradientMap {
        positions: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
        colors: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
        amount: 1.0,
    };
    assert!(!spec.runs_on_cpu_only());
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    let cpu = apply_effect(&surface, &spec);
    assert_effect_parity(&gpu, &cpu, 0, "GradientMap default amount=1");

    // Half strength blend.
    let spec = EffectSpec::GradientMap {
        positions: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
        colors: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
        amount: 0.5,
    };
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    let cpu = apply_effect(&surface, &spec);
    assert_effect_parity(&gpu, &cpu, 0, "GradientMap default amount=0.5");

    // Custom stops and colors.
    let spec = EffectSpec::GradientMap {
        positions: [0, 60, 180, 255],
        colors: [
            Rgba8::BLACK,
            Rgba8::opaque(20, 80, 200),
            Rgba8::opaque(255, 200, 40),
            Rgba8::WHITE,
        ],
        amount: 1.0,
    };
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    let cpu = apply_effect(&surface, &spec);
    assert_effect_parity(&gpu, &cpu, 0, "GradientMap custom stops");

    // Zero amount is identity.
    let spec = EffectSpec::GradientMap {
        positions: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
        colors: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
        amount: 0.0,
    };
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    assert_eq!(gpu, surface);
}

#[test]
fn gradient_map_gpu_parity_small_grid() {
    let Some(mut engine) = headless_engine("gradient-map-small") else {
        return;
    };
    // Exact small-grid semantics: 2x2 with known colors.
    let pixels = vec![
        Rgba8::opaque(0, 0, 0),
        Rgba8::opaque(255, 255, 255),
        Rgba8::opaque(128, 128, 128),
        Rgba8::opaque(55, 45, 100),
    ];
    let surface = Surface::from_pixels(2, 2, pixels).unwrap();
    let spec = EffectSpec::GradientMap {
        positions: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
        colors: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
        amount: 1.0,
    };
    let gpu = engine.apply_effect(&surface, &spec).unwrap();
    let cpu = apply_effect(&surface, &spec);
    assert_effect_parity(&gpu, &cpu, 0, "GradientMap 2x2");
    // Alpha must be preserved.
    for (g, c) in gpu.pixels().iter().zip(cpu.pixels().iter()) {
        assert_eq!(g.a, c.a);
    }
}

#[test]
fn gradient_map_gpu_parity_odd_sizes() {
    let Some(mut engine) = headless_engine("gradient-map-odd") else {
        return;
    };
    for (width, height) in [(1u32, 1u32), (1, 9), (9, 1), (13, 7), (63, 3), (65, 2)] {
        let surface = gradient_surface(width, height);
        let spec = EffectSpec::GradientMap {
            positions: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
            colors: vpaint_core::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
            amount: 1.0,
        };
        let gpu = engine
            .apply_effect(&surface, &spec)
            .unwrap_or_else(|e| panic!("{width}x{height} GradientMap: {e}"));
        let cpu = apply_effect(&surface, &spec);
        assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} GradientMap"));
    }
}

#[test]
fn gpu_effect_handles_odd_tiny_and_padded_widths() {
    let Some(mut engine) = headless_engine("effects") else {
        return;
    };
    // Widths below/above the 256-byte row-padding boundary (64 RGBA8 pixels)
    // exercise the readback padding logic.
    for (width, height) in [
        (1u32, 1u32),
        (1, 9),
        (9, 1),
        (13, 7),
        (17, 5),
        (63, 3),
        (65, 2),
    ] {
        let surface = gradient_surface(width, height);
        for spec in [EffectSpec::Invert, EffectSpec::Sepia, EffectSpec::Grayscale] {
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} {spec:?}"));
        }
    }
}

#[test]
fn gpu_levels_and_posterize_are_bit_exact_on_padding_sizes() {
    let Some(mut engine) = headless_engine("levels-posterize") else {
        return;
    };
    let levels_specs = [
        EffectSpec::Levels {
            black: 0.2,
            white: 0.8,
            gamma: 2.0,
        },
        EffectSpec::Levels {
            black: 0.0,
            white: 0.5,
            gamma: 0.5,
        },
        EffectSpec::Levels {
            black: 0.9,
            white: 0.1,
            gamma: 1.0,
        },
        EffectSpec::Levels {
            black: f32::NAN,
            white: f32::INFINITY,
            gamma: f32::NAN,
        },
        EffectSpec::Levels {
            black: 0.5,
            white: 0.5,
            gamma: 1.0,
        },
    ];
    let posterize_specs = [
        EffectSpec::Posterize { levels: 0 },
        EffectSpec::Posterize { levels: 1 },
        EffectSpec::Posterize { levels: 2 },
        EffectSpec::Posterize { levels: 3 },
        EffectSpec::Posterize { levels: 7 },
        EffectSpec::Posterize { levels: 8 },
        EffectSpec::Posterize { levels: 32 },
        EffectSpec::Posterize { levels: 33 },
        EffectSpec::Posterize { levels: 1000 },
    ];
    // 70 px width exercises the padded readback row (280 bytes -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in levels_specs.iter().chain(posterize_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} {spec:?}"));
        }
    }
}

#[test]
fn gpu_pixelate_edge_threshold_match_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("neighborhood") else {
        return;
    };
    let specs = [
        EffectSpec::Pixelate { size: 0 },
        EffectSpec::Pixelate { size: 1 },
        EffectSpec::Pixelate { size: 2 },
        EffectSpec::Pixelate { size: 3 },
        EffectSpec::Pixelate { size: 7 },
        EffectSpec::Pixelate { size: 64 },
        EffectSpec::Pixelate { size: 1000 },
        EffectSpec::EdgeDetect { strength: 0.0 },
        EffectSpec::EdgeDetect { strength: 0.5 },
        EffectSpec::EdgeDetect { strength: 1.0 },
        EffectSpec::EdgeDetect { strength: 4.0 },
        EffectSpec::EdgeDetect { strength: f32::NAN },
        EffectSpec::EdgeDetect {
            strength: f32::INFINITY,
        },
        EffectSpec::Threshold { level: 0.0 },
        EffectSpec::Threshold { level: 0.25 },
        EffectSpec::Threshold { level: 0.5 },
        EffectSpec::Threshold { level: 0.75 },
        EffectSpec::Threshold { level: 1.0 },
        EffectSpec::Threshold { level: f32::NAN },
        EffectSpec::Threshold {
            level: f32::INFINITY,
        },
    ];
    // 70 px width exercises the padded readback row (280 bytes -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(
                &gpu,
                &cpu,
                tolerance_for(spec),
                &format!("{width}x{height} {spec:?}"),
            );
        }
    }
}

#[test]
fn gpu_noise_sharpen_emboss_match_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("noise-sharpen-emboss") else {
        return;
    };
    let specs = [
        EffectSpec::Noise {
            amount: 0.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 0.001,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 0.25,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 1.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: f32::NAN,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: f32::INFINITY,
            monochrome: true,
        },
        EffectSpec::Sharpen { amount: 0.0 },
        EffectSpec::Sharpen { amount: 0.25 },
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Sharpen { amount: 2.0 },
        EffectSpec::Sharpen { amount: f32::NAN },
        EffectSpec::Emboss { amount: 0.0 },
        EffectSpec::Emboss { amount: 0.25 },
        EffectSpec::Emboss { amount: 1.0 },
        EffectSpec::Emboss { amount: 2.0 },
        EffectSpec::Emboss { amount: f32::NAN },
    ];
    // 70 px width exercises the padded readback row (280 bytes -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(
                &gpu,
                &cpu,
                tolerance_for(spec),
                &format!("{width}x{height} {spec:?}"),
            );
        }
    }

    // Noise must be deterministic across GPU calls as well (hash-based).
    let surface = gradient_surface(13, 7);
    let noise_spec = EffectSpec::Noise {
        amount: 0.5,
        monochrome: false,
    };
    let first = engine
        .apply_effect(&surface, &noise_spec)
        .expect("noise #1");
    let second = engine
        .apply_effect(&surface, &noise_spec)
        .expect("noise #2");
    assert_eq!(first, second, "GPU noise must be deterministic");
}

#[test]
fn gpu_curves_are_bit_exact_on_padding_sizes_and_full_byte_ramp() {
    let Some(mut engine) = headless_engine("curves") else {
        return;
    };
    let point_sets: [[u8; 5]; 7] = [
        vpaint_core::CURVES_IDENTITY,
        [0, 32, 128, 224, 255],
        [255, 191, 127, 63, 0],
        [0, 0, 0, 0, 0],
        [255, 255, 255, 255, 255],
        [255, 0, 255, 0, 255],
        [0, 64, 128, 192, 192],
    ];
    // Padding sizes (70 px = 280-byte rows -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for points in point_sets {
            let spec = EffectSpec::Curves { points };
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {points:?}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            assert_effect_parity(
                &gpu,
                &cpu,
                0,
                &format!("{width}x{height} curves {points:?}"),
            );
        }
    }
    // 256x1 ramp with every input byte in all channels and every alpha value.
    let mut ramp = Surface::transparent(256, 1);
    for x in 0..256u32 {
        ramp.set(
            vpaint_core::Point::new(x as i32, 0),
            vpaint_core::Rgba8::new(x as u8, (255 - x) as u8, (x * 7 % 256) as u8, x as u8),
        );
    }
    for points in point_sets {
        let spec = EffectSpec::Curves { points };
        let gpu = engine.apply_effect(&ramp, &spec).expect("gpu curves ramp");
        let cpu = apply_effect(&ramp, &spec);
        assert_effect_parity(&gpu, &cpu, 0, &format!("256x1 ramp curves {points:?}"));
    }
}

#[test]
fn gpu_glow_matches_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("glow") else {
        return;
    };
    let specs = [
        EffectSpec::Glow {
            radius: 0.0,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 1.0,
            intensity: 0.5,
        },
        EffectSpec::Glow {
            radius: 3.0,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 5.0,
            intensity: 2.0,
        },
        EffectSpec::Glow {
            radius: 8.0,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 64.0,
            intensity: 4.0,
        },
        EffectSpec::Glow {
            radius: f32::NAN,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: f32::INFINITY,
            intensity: f32::INFINITY,
        },
    ];
    // Padding sizes (70 px = 280-byte rows -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} {spec:?}"));
        }
    }
    // Impulse + flat-grey reference surfaces exercise the blur spread and the
    // screen tone curve deterministically.
    let mut impulse = Surface::new(9, 9, vpaint_core::Rgba8::BLACK);
    impulse.set(vpaint_core::Point::new(4, 4), vpaint_core::Rgba8::WHITE);
    let flat = Surface::new(6, 5, vpaint_core::Rgba8::opaque(51, 51, 51));
    for surface in [&impulse, &flat] {
        for spec in &specs {
            let gpu = engine.apply_effect(surface, spec).expect("gpu glow");
            let cpu = apply_effect(surface, spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("glow {spec:?}"));
        }
    }
}

#[test]
fn gpu_oil_paint_matches_cpu_on_padding_sizes_and_small_brushes() {
    let Some(mut engine) = headless_engine("oil-paint") else {
        return;
    };
    let brush_sizes = [0u32, 1, 2, 3, 4, 5, 8, 100];
    // Padding sizes (70 px = 280-byte rows -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for brush_size in brush_sizes {
            let spec = EffectSpec::OilPaint { brush_size };
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} brush {brush_size}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            assert_effect_parity(
                &gpu,
                &cpu,
                1,
                &format!("{width}x{height} oil paint {brush_size}"),
            );
        }
    }
    // Impulse reference and a flat image exercise the quadrant variance,
    // tie-break and the byte-exact flat case.
    let mut impulse = Surface::new(9, 9, vpaint_core::Rgba8::BLACK);
    impulse.set(vpaint_core::Point::new(4, 4), vpaint_core::Rgba8::WHITE);
    let flat = Surface::new(6, 5, vpaint_core::Rgba8::opaque(51, 96, 200));
    for surface in [&impulse, &flat] {
        for brush_size in brush_sizes {
            let spec = EffectSpec::OilPaint { brush_size };
            let gpu = engine.apply_effect(surface, &spec).expect("gpu oil paint");
            let cpu = apply_effect(surface, &spec);
            assert_effect_parity(&gpu, &cpu, 1, &format!("oil paint {brush_size}"));
        }
    }
    // Flat images are byte-exact on GPU as well (CPU is byte-exact by contract).
    let gpu_flat = engine
        .apply_effect(&flat, &EffectSpec::OilPaint { brush_size: 5 })
        .expect("gpu oil paint flat");
    assert_eq!(gpu_flat, flat, "flat oil paint output must be byte-exact");
}

#[test]
fn gpu_motion_blur_and_pencil_sketch_match_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("motion-pencil") else {
        return;
    };
    // Padding sizes (70 px = 280-byte rows -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in [
            EffectSpec::MotionBlur {
                distance: 0.0,
                angle: 0.0,
            },
            EffectSpec::MotionBlur {
                distance: 1.0,
                angle: 0.0,
            },
            EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 45.0,
            },
            EffectSpec::MotionBlur {
                distance: 5.0,
                angle: 90.0,
            },
            EffectSpec::MotionBlur {
                distance: 64.0,
                angle: 200.0,
            },
            EffectSpec::MotionBlur {
                distance: f32::NAN,
                angle: f32::INFINITY,
            },
            EffectSpec::PencilSketch { strength: 0.0 },
            EffectSpec::PencilSketch { strength: 0.5 },
            EffectSpec::PencilSketch { strength: 1.0 },
            EffectSpec::PencilSketch { strength: 2.5 },
            EffectSpec::PencilSketch { strength: 4.0 },
            EffectSpec::PencilSketch { strength: f32::NAN },
        ] {
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} {spec:?}"));
        }
    }
    // Impulse (motion blur taps with duplicates) and a hard edge (Sobel).
    let mut impulse = Surface::new(7, 1, vpaint_core::Rgba8::BLACK);
    impulse.set(vpaint_core::Point::new(3, 0), vpaint_core::Rgba8::WHITE);
    let mut edge = Surface::new(4, 2, vpaint_core::Rgba8::BLACK);
    for y in 0..2 {
        edge.set(vpaint_core::Point::new(2, y), vpaint_core::Rgba8::WHITE);
        edge.set(vpaint_core::Point::new(3, y), vpaint_core::Rgba8::WHITE);
    }
    for (surface, specs) in [
        (
            &impulse,
            vec![
                EffectSpec::MotionBlur {
                    distance: 2.0,
                    angle: 0.0,
                },
                EffectSpec::MotionBlur {
                    distance: 2.0,
                    angle: 45.0,
                },
            ],
        ),
        (
            &edge,
            vec![
                EffectSpec::PencilSketch { strength: 1.0 },
                EffectSpec::PencilSketch { strength: 0.5 },
            ],
        ),
    ] {
        for spec in specs {
            let gpu = engine.apply_effect(surface, &spec).expect("gpu effect");
            let cpu = apply_effect(surface, &spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("{spec:?}"));
        }
    }
    // A flat image is byte-exact white for Pencil Sketch on GPU.
    let flat = Surface::new(5, 4, vpaint_core::Rgba8::opaque(51, 96, 200));
    let gpu_flat = engine
        .apply_effect(&flat, &EffectSpec::PencilSketch { strength: 2.0 })
        .expect("gpu pencil flat");
    assert!(
        gpu_flat
            .pixels()
            .iter()
            .all(|pixel| *pixel == vpaint_core::Rgba8::WHITE)
    );
}

#[test]
fn gpu_hue_saturation_matches_cpu_on_padding_sizes_and_reference_colors() {
    let Some(mut engine) = headless_engine("hue-saturation") else {
        return;
    };
    let specs = [
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 120.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: -120.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.5,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: -1.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.5,
        },
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: -0.5,
        },
        EffectSpec::HueSaturation {
            hue: 180.0,
            saturation: 1.0,
            lightness: 0.0,
        },
        EffectSpec::HueSaturation {
            hue: 30.0,
            saturation: -0.25,
            lightness: 0.25,
        },
        EffectSpec::HueSaturation {
            hue: f32::NAN,
            saturation: f32::NAN,
            lightness: f32::NAN,
        },
        EffectSpec::HueSaturation {
            hue: f32::INFINITY,
            saturation: f32::INFINITY,
            lightness: f32::NEG_INFINITY,
        },
    ];
    // Padding sizes (70 px = 280-byte rows -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 1, &format!("{width}x{height} {spec:?}"));
        }
    }
    // Primary-color reference surfaces: red +120deg -> green, blue +120 -> red,
    // red -120 -> blue (tolerance 1 for the HSL roundtrip).
    for (color, hue, expected) in [
        (
            vpaint_core::Rgba8::RED,
            120.0f32,
            vpaint_core::Rgba8::opaque(0, 255, 0),
        ),
        (
            vpaint_core::Rgba8::BLUE,
            120.0,
            vpaint_core::Rgba8::opaque(255, 0, 0),
        ),
        (
            vpaint_core::Rgba8::RED,
            -120.0,
            vpaint_core::Rgba8::opaque(0, 0, 255),
        ),
    ] {
        let surface = Surface::new(3, 3, color);
        let spec = EffectSpec::HueSaturation {
            hue,
            saturation: 0.0,
            lightness: 0.0,
        };
        let gpu = engine.apply_effect(&surface, &spec).expect("gpu hue shift");
        assert_effect_parity(
            &gpu,
            &apply_effect(&surface, &spec),
            1,
            &format!("hue {hue} on {color:?}"),
        );
        // The CPU reference value is exact and the GPU stays within 1 LSB.
        let gpu_pixel = gpu.get(vpaint_core::Point::new(1, 1)).unwrap();
        for (actual, wanted) in [
            (gpu_pixel.r, expected.r),
            (gpu_pixel.g, expected.g),
            (gpu_pixel.b, expected.b),
        ] {
            assert!(
                actual.abs_diff(wanted) <= 1,
                "hue {hue} on {color:?}: {gpu_pixel:?} vs {expected:?}"
            );
        }
        assert_eq!(gpu_pixel.a, 255);
    }
}

#[test]
fn gpu_color_tone_effects_match_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("color-tone") else {
        return;
    };
    let specs = [
        // Exposure: stops, sanitizing edge cases.
        EffectSpec::Exposure { amount: -5.0 },
        EffectSpec::Exposure { amount: -2.5 },
        EffectSpec::Exposure { amount: -1.0 },
        EffectSpec::Exposure { amount: 0.0 },
        EffectSpec::Exposure { amount: 1.0 },
        EffectSpec::Exposure { amount: 2.5 },
        EffectSpec::Exposure { amount: 5.0 },
        EffectSpec::Exposure { amount: f32::NAN },
        EffectSpec::Exposure {
            amount: f32::INFINITY,
        },
        EffectSpec::Exposure {
            amount: f32::NEG_INFINITY,
        },
        EffectSpec::Exposure { amount: 10.0 },
        // Temperature/tint combinations incl. clamps and non-finite values.
        EffectSpec::TemperatureTint {
            temperature: 1.0,
            tint: 1.0,
        },
        EffectSpec::TemperatureTint {
            temperature: -1.0,
            tint: -1.0,
        },
        EffectSpec::TemperatureTint {
            temperature: 1.0,
            tint: -1.0,
        },
        EffectSpec::TemperatureTint {
            temperature: -0.5,
            tint: 0.5,
        },
        EffectSpec::TemperatureTint {
            temperature: f32::NAN,
            tint: f32::INFINITY,
        },
        EffectSpec::TemperatureTint {
            temperature: -2.0,
            tint: 2.0,
        },
        EffectSpec::TemperatureTint {
            temperature: 0.25,
            tint: -0.75,
        },
        // Desaturate: 0/part/full and sanitizing edge cases.
        EffectSpec::Desaturate { amount: 0.0 },
        EffectSpec::Desaturate { amount: 0.25 },
        EffectSpec::Desaturate { amount: 0.5 },
        EffectSpec::Desaturate { amount: 1.0 },
        EffectSpec::Desaturate { amount: f32::NAN },
        EffectSpec::Desaturate {
            amount: f32::INFINITY,
        },
        EffectSpec::Desaturate {
            amount: f32::NEG_INFINITY,
        },
        EffectSpec::Desaturate { amount: -1.0 },
        EffectSpec::Desaturate { amount: 2.0 },
        // Invert alpha (RGB unchanged, alpha intentionally flipped).
        EffectSpec::InvertAlpha,
    ];
    // Padding sizes: 70 px rows = 280 bytes -> aligned to 512 by the readback.
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            // gpu-dev measured 0 LSB for Exposure/Desaturate/InvertAlpha and 1 for
            // TemperatureTint (CPU-prepared factors); assert the documented <=1.
            assert_effect_parity(&gpu, &cpu, 1, &format!("{width}x{height} {spec:?}"));
        }
    }

    // Alpha contract: the three colour effects preserve every alpha byte,
    // InvertAlpha flips it exactly (255 - a) and keeps RGB untouched.
    let surface = gradient_surface(13, 7);
    for spec in &specs {
        let gpu = engine.apply_effect(&surface, spec).expect("gpu effect");
        let cpu = apply_effect(&surface, spec);
        for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
            match spec {
                EffectSpec::InvertAlpha => {
                    assert_eq!(
                        result.a,
                        255 - source.a,
                        "InvertAlpha alpha at pixel {index}"
                    );
                    assert_eq!(
                        (result.r, result.g, result.b),
                        (source.r, source.g, source.b),
                        "InvertAlpha RGB at pixel {index}"
                    );
                }
                _ => assert_eq!(
                    source.a, result.a,
                    "{spec:?}: alpha at pixel {index} must be byte-identical"
                ),
            }
            // The GPU matches the CPU alpha exactly for all four effects.
            assert_eq!(result.a, cpu.pixels()[index].a, "{spec:?}: GPU alpha");
        }
    }

    // Independent reference values (tolerance 1) on a single pixel.
    let reference = Surface::new(1, 1, Rgba8::opaque(100, 200, 50));
    let gpu = engine
        .apply_effect(&reference, &EffectSpec::Exposure { amount: 1.0 })
        .expect("exposure reference");
    let pixel = gpu.get(vpaint_core::Point::new(0, 0)).unwrap();
    for (actual, expected) in [(pixel.r, 200u8), (pixel.g, 255), (pixel.b, 100)] {
        assert!(actual.abs_diff(expected) <= 1, "exposure {pixel:?}");
    }
    let tinted = Surface::new(1, 1, Rgba8::opaque(100, 128, 200));
    let gpu = engine
        .apply_effect(
            &tinted,
            &EffectSpec::TemperatureTint {
                temperature: 1.0,
                tint: 0.0,
            },
        )
        .expect("temperature reference");
    let pixel = gpu.get(vpaint_core::Point::new(0, 0)).unwrap();
    for (actual, expected) in [(pixel.r, 130u8), (pixel.g, 128), (pixel.b, 140)] {
        assert!(actual.abs_diff(expected) <= 1, "temperature {pixel:?}");
    }
    let coloured = Surface::new(1, 1, Rgba8::opaque(200, 100, 50));
    let gpu = engine
        .apply_effect(&coloured, &EffectSpec::Desaturate { amount: 1.0 })
        .expect("desaturate reference");
    let pixel = gpu.get(vpaint_core::Point::new(0, 0)).unwrap();
    for channel in [pixel.r, pixel.g, pixel.b] {
        assert!(channel.abs_diff(124) <= 1, "desaturate {pixel:?}");
    }
}

#[test]
fn gpu_auto_level_matches_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("auto-level") else {
        return;
    };
    let spec = EffectSpec::AutoLevel;
    // Padding sizes and analytic surfaces (gradient) with per-channel ranges.
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        let gpu = engine
            .apply_effect(&surface, &spec)
            .expect("gpu auto level");
        let cpu = apply_effect(&surface, &spec);
        // CPU-prepared (min, span) uniforms, GPU division: measured max 1 LSB.
        assert_effect_parity(&gpu, &cpu, 1, &format!("{width}x{height} auto level"));
        for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
            assert_eq!(
                source.a, result.a,
                "alpha at pixel {index} must be identical"
            );
        }
    }

    // Flat image: no channel has a range -> byte-exact no-op (GPU and CPU).
    let flat = Surface::new(9, 4, Rgba8::new(40, 80, 120, 200));
    let gpu_flat = engine.apply_effect(&flat, &spec).expect("gpu flat");
    assert_eq!(gpu_flat, flat, "flat image must stay byte-exact");
    assert_eq!(apply_effect(&flat, &spec), flat);

    // 1x1 image is flat by definition.
    let single = Surface::new(1, 1, Rgba8::new(17, 34, 51, 128));
    assert_eq!(
        engine.apply_effect(&single, &spec).expect("gpu 1x1"),
        single
    );

    // Grayscale wedge 100/150/200 -> 0/128/255 (tolerance 1).
    let mut wedge = Surface::transparent(3, 1);
    for (x, level) in [100u8, 150, 200].into_iter().enumerate() {
        wedge.set(
            vpaint_core::Point::new(x as i32, 0),
            Rgba8::new(level, level, level, 255),
        );
    }
    let gpu = engine.apply_effect(&wedge, &spec).expect("gpu wedge");
    let pixel = |x: i32| gpu.get(vpaint_core::Point::new(x, 0)).unwrap();
    for (actual, expected) in [(pixel(0).r, 0u8), (pixel(1).r, 128), (pixel(2).r, 255)] {
        assert!(
            actual.abs_diff(expected) <= 1,
            "wedge {actual} vs {expected}"
        );
    }
    assert_eq!(pixel(0).a, 255);
    assert_eq!(pixel(1).a, 255);
    assert_eq!(pixel(2).a, 255);

    // Documented 3x1 reference -> (0,0,50), (121,128,50), (255,255,50) (+/-1).
    let mut reference = Surface::transparent(3, 1);
    for (x, color) in [(100, 0, 50), (100, 128, 50), (200, 255, 50)]
        .into_iter()
        .enumerate()
    {
        reference.set(
            vpaint_core::Point::new(x as i32, 0),
            Rgba8::opaque(color.0, color.1, color.2),
        );
    }
    // The first pixel must be 10 to make R span 10..200.
    reference.set(vpaint_core::Point::new(0, 0), Rgba8::opaque(10, 0, 50));
    let gpu = engine
        .apply_effect(&reference, &spec)
        .expect("gpu reference");
    let expected = [
        Rgba8::opaque(0, 0, 50),
        Rgba8::opaque(121, 128, 50),
        Rgba8::opaque(255, 255, 50),
    ];
    for x in 0..3 {
        let actual = gpu.get(vpaint_core::Point::new(x, 0)).unwrap();
        let wanted = expected[x as usize];
        for channel in 0..3 {
            assert!(
                actual.to_array()[channel].abs_diff(wanted.to_array()[channel]) <= 1,
                "reference pixel {x}: {actual:?} vs {wanted:?}"
            );
        }
        assert_eq!(actual.a, 255);
    }

    // Full 0..255 ramp is byte-exact (already spans the full range).
    let mut ramp = Surface::transparent(256, 1);
    for x in 0..256 {
        ramp.set(
            vpaint_core::Point::new(x, 0),
            Rgba8::new(x as u8, x as u8, x as u8, 255),
        );
    }
    let gpu = engine.apply_effect(&ramp, &spec).expect("gpu ramp");
    assert_effect_parity(&gpu, &ramp, 0, "0..255 ramp must stay byte-exact");

    // Constant R channel (span 0) stays untouched while G/B stretch.
    let constant = Surface::from_pixels(
        2,
        1,
        vec![Rgba8::new(7, 0, 100, 255), Rgba8::new(7, 10, 120, 255)],
    )
    .expect("surface");
    let gpu = engine
        .apply_effect(&constant, &spec)
        .expect("gpu constant R");
    assert_eq!(gpu.pixels()[0].r, 7);
    assert_eq!(gpu.pixels()[1].r, 7);
    assert_effect_parity(&gpu, &apply_effect(&constant, &spec), 1, "constant R");

    // One-step channel range (100/101) is stretched to 0/255, not skipped.
    let one_step = Surface::from_pixels(
        2,
        1,
        vec![Rgba8::opaque(100, 50, 100), Rgba8::opaque(101, 50, 101)],
    )
    .expect("surface");
    let gpu = engine.apply_effect(&one_step, &spec).expect("gpu one-step");
    assert_eq!(gpu.pixels()[0].r, 0);
    assert_eq!(gpu.pixels()[1].r, 255);
    assert_eq!(gpu.pixels()[0].g, 50, "flat G channel unchanged");
    assert_eq!(gpu.pixels()[1].g, 50);
    assert_effect_parity(&gpu, &apply_effect(&one_step, &spec), 1, "one-step range");

    // Alpha palette is preserved byte-exactly by Auto Level.
    let mut alpha_surface = Surface::transparent(16, 4);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 17) as u8,
        );
    }
    let gpu = engine
        .apply_effect(&alpha_surface, &spec)
        .expect("gpu alpha palette");
    for (index, (source, result)) in alpha_surface.pixels().iter().zip(gpu.pixels()).enumerate() {
        assert_eq!(source.a, result.a, "auto level alpha at pixel {index}");
    }
}

#[test]
fn gpu_vignette_matches_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine("vignette") else {
        return;
    };
    let specs = [
        EffectSpec::Vignette {
            amount: 0.0,
            radius: 0.0,
        },
        EffectSpec::Vignette {
            amount: 0.25,
            radius: 0.0,
        },
        EffectSpec::Vignette {
            amount: 0.5,
            radius: 0.5,
        },
        EffectSpec::Vignette {
            amount: 1.0,
            radius: 0.0,
        },
        EffectSpec::Vignette {
            amount: 1.0,
            radius: 0.25,
        },
        EffectSpec::Vignette {
            amount: 1.0,
            radius: 0.5,
        },
        EffectSpec::Vignette {
            amount: 1.0,
            radius: 1.0,
        },
        // Sanitizing edge cases (amount NaN->0, radius NaN->0.5, clamps).
        EffectSpec::Vignette {
            amount: f32::NAN,
            radius: f32::NAN,
        },
        EffectSpec::Vignette {
            amount: f32::INFINITY,
            radius: f32::NEG_INFINITY,
        },
        EffectSpec::Vignette {
            amount: -1.0,
            radius: 2.0,
        },
        EffectSpec::Vignette {
            amount: 2.0,
            radius: -1.0,
        },
    ];
    // Padding sizes incl. 70 px rows (280 bytes -> 512-aligned readback).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            // GPU evaluates the same normalized formula; measured max 0 LSB.
            assert_effect_parity(&gpu, &cpu, 2, &format!("{width}x{height} {spec:?}"));
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                assert_eq!(
                    source.a, result.a,
                    "alpha at pixel {index} must be identical"
                );
            }
        }
    }

    // amount 0 and radius 1 are byte-exact no-ops on the GPU.
    let surface = gradient_surface(13, 7);
    for spec in [
        EffectSpec::Vignette {
            amount: 0.0,
            radius: 0.5,
        },
        EffectSpec::Vignette {
            amount: 1.0,
            radius: 1.0,
        },
    ] {
        let gpu = engine.apply_effect(&surface, &spec).expect("gpu no-op");
        assert_eq!(gpu, surface, "{spec:?} must be byte-identical");
    }
    // 1x1 is unchanged.
    let single = Surface::new(1, 1, Rgba8::new(17, 34, 51, 128));
    assert_eq!(
        engine
            .apply_effect(
                &single,
                &EffectSpec::Vignette {
                    amount: 1.0,
                    radius: 0.0
                }
            )
            .expect("gpu 1x1"),
        single
    );

    // Documented 9x9 reference on white (+/-1): amount 1/radius 0 -> centre
    // 255, corner 9, edge midpoint 79; radius 0.5 -> 255/32/213;
    // amount 0.5/radius 0 -> corner 132.
    let white = Surface::new(9, 9, Rgba8::WHITE);
    for (amount, radius, center, corner, edge) in [
        (1.0f32, 0.0f32, 255u8, 9u8, 79u8),
        (1.0, 0.5, 255, 32, 213),
        (0.5, 0.0, 255, 132, 0),
    ] {
        let gpu = engine
            .apply_effect(&white, &EffectSpec::Vignette { amount, radius })
            .expect("gpu 9x9");
        let at = |x: i32, y: i32| gpu.get(vpaint_core::Point::new(x, y)).unwrap();
        assert!(
            at(4, 4).r.abs_diff(center) <= 1,
            "amount {amount} radius {radius} centre: {:?}",
            at(4, 4)
        );
        assert!(
            at(0, 0).r.abs_diff(corner) <= 1,
            "amount {amount} radius {radius} corner: {:?}",
            at(0, 0)
        );
        if edge > 0 {
            assert!(
                at(4, 0).r.abs_diff(edge) <= 1,
                "amount {amount} radius {radius} edge: {:?}",
                at(4, 0)
            );
        }
        assert_eq!(at(4, 4).a, 255);
        assert_eq!(at(0, 0).a, 255);
    }

    // Alpha palette is preserved byte-exactly by Vignette.
    let mut alpha_surface = Surface::transparent(16, 4);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 17) as u8,
        );
    }
    let gpu = engine
        .apply_effect(
            &alpha_surface,
            &EffectSpec::Vignette {
                amount: 1.0,
                radius: 0.0,
            },
        )
        .expect("gpu vignette alpha palette");
    for (index, (source, result)) in alpha_surface.pixels().iter().zip(gpu.pixels()).enumerate() {
        assert_eq!(source.a, result.a, "vignette alpha at pixel {index}");
    }
}

#[test]
fn gpu_ink_sketch_and_clouds_match_cpu() {
    let Some(mut engine) = headless_engine("ink-clouds") else {
        return;
    };

    // Ink Sketch: Sobel-based, GPU is bit-exact (measured 0 LSB).
    let ink_specs = [
        EffectSpec::InkSketch { strength: 0.0 },
        EffectSpec::InkSketch { strength: 0.25 },
        EffectSpec::InkSketch { strength: 0.5 },
        EffectSpec::InkSketch { strength: 1.0 },
        EffectSpec::InkSketch { strength: 2.0 },
        EffectSpec::InkSketch { strength: 4.0 },
        EffectSpec::InkSketch { strength: f32::NAN },
        EffectSpec::InkSketch {
            strength: f32::INFINITY,
        },
        EffectSpec::InkSketch {
            strength: f32::NEG_INFINITY,
        },
        EffectSpec::InkSketch { strength: -1.0 },
        EffectSpec::InkSketch { strength: 5.0 },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &ink_specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} {spec:?}"));
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                assert_eq!(source.a, result.a, "ink alpha at pixel {index}");
            }
            // Ink Sketch never brightens RGB.
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                for channel in 0..3 {
                    assert!(
                        result.to_array()[channel] <= source.to_array()[channel],
                        "ink brightened pixel {index} channel {channel}"
                    );
                }
            }
        }
    }
    // strength 0 is a byte-exact identity; flat images stay unchanged.
    let gradient = gradient_surface(9, 7);
    let zero = engine
        .apply_effect(&gradient, &EffectSpec::InkSketch { strength: 0.0 })
        .expect("gpu ink strength 0");
    assert_eq!(zero, gradient, "strength 0 must be byte-identical");
    let flat = Surface::new(9, 5, Rgba8::new(120, 130, 140, 200));
    assert_eq!(
        engine
            .apply_effect(&flat, &EffectSpec::InkSketch { strength: 2.0 })
            .expect("gpu ink flat"),
        flat
    );

    // Core reference 4x2 red/white edge: strength 1 -> edge red 75..77,
    // strength 0.5 -> 164..168, sides unchanged.
    let mut edge = Surface::transparent(4, 2);
    for y in 0..2 {
        for x in 0..4 {
            edge.set(
                vpaint_core::Point::new(x, y),
                if x < 2 {
                    Rgba8::WHITE
                } else {
                    Rgba8::opaque(255, 0, 0)
                },
            );
        }
    }
    for (strength, low, high) in [(1.0f32, 75u8, 77u8), (0.5, 164, 168)] {
        let gpu = engine
            .apply_effect(&edge, &EffectSpec::InkSketch { strength })
            .expect("gpu edge");
        let pixel = gpu.get(vpaint_core::Point::new(2, 0)).unwrap();
        assert!(
            (low..=high).contains(&pixel.r),
            "edge red at strength {strength}: {pixel:?} (expected {low}..={high})"
        );
        assert_eq!(pixel.g, 0, "left white edge green must be 0");
        assert_eq!(pixel.a, 255);
        // Away from the edge the colours are unchanged.
        assert_eq!(
            gpu.get(vpaint_core::Point::new(3, 0)),
            Some(Rgba8::opaque(255, 0, 0))
        );
        assert_eq!(gpu.get(vpaint_core::Point::new(0, 0)), Some(Rgba8::WHITE));
    }

    // Clouds: deterministic value noise, GPU within 1 LSB (measured 1).
    let cloud_scales = [
        4.0f32,
        8.0,
        16.0,
        32.0,
        64.0,
        100.0,
        256.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        300.0,
    ];
    let cloud_seeds = [0u32, 1, 42, 123_456_789, u32::MAX];
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        let surface = gradient_surface(width, height);
        for scale in [64.0f32] {
            for seed in [0u32, 42] {
                let spec = EffectSpec::Clouds { scale, seed };
                let gpu = engine
                    .apply_effect(&surface, &spec)
                    .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
                let cpu = apply_effect(&surface, &spec);
                assert_effect_parity(&gpu, &cpu, 1, &format!("{width}x{height} {spec:?}"));
                for (index, (source, result)) in
                    surface.pixels().iter().zip(gpu.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "clouds alpha at pixel {index}");
                    assert_eq!(
                        (result.r, result.g, result.b),
                        (result.r, result.r, result.r),
                        "clouds pixel {index} must be grey"
                    );
                }
                // Deterministic and independent of the source RGB.
                let again = engine
                    .apply_effect(&surface, &spec)
                    .expect("gpu clouds repeat");
                assert_eq!(again, gpu, "clouds must be deterministic");
            }
        }
    }
    // Parameter sweep on a small surface (all seeds/scales).
    let small = gradient_surface(13, 7);
    for scale in cloud_scales {
        for seed in cloud_seeds {
            let spec = EffectSpec::Clouds { scale, seed };
            let gpu = engine
                .apply_effect(&small, &spec)
                .expect("gpu clouds sweep");
            let cpu = apply_effect(&small, &spec);
            assert_effect_parity(&gpu, &cpu, 1, &format!("sweep {spec:?}"));
        }
    }
    // Source RGB is irrelevant: two different surfaces with the same alpha give
    // identical cloud output.
    let mut red = Surface::transparent(13, 7);
    let mut blue = Surface::transparent(13, 7);
    for (index, (a, b)) in red
        .pixels_mut()
        .iter_mut()
        .zip(blue.pixels_mut())
        .enumerate()
    {
        let alpha = ((index * 17) % 256) as u8;
        *a = Rgba8::new(200, 30, 10, alpha);
        *b = Rgba8::new(10, 30, 200, alpha);
    }
    let spec = EffectSpec::Clouds {
        scale: 32.0,
        seed: 7,
    };
    let out_a = engine.apply_effect(&red, &spec).expect("gpu clouds red");
    let out_b = engine.apply_effect(&blue, &spec).expect("gpu clouds blue");
    assert_eq!(out_a, out_b, "clouds must ignore the source RGB");
    // A 64x64 cloud surface still matches within 1 LSB.
    let large = gradient_surface(64, 64);
    let spec = EffectSpec::Clouds {
        scale: 64.0,
        seed: 42,
    };
    let gpu = engine
        .apply_effect(&large, &spec)
        .expect("gpu clouds 64x64");
    assert_effect_parity(&gpu, &apply_effect(&large, &spec), 1, "clouds 64x64");
}

#[test]
fn gpu_drop_shadow_matches_cpu_and_changes_alpha_by_composition() {
    let Some(mut engine) = headless_engine("drop-shadow") else {
        return;
    };
    let specs = [
        EffectSpec::DropShadow {
            offset_x: 0,
            offset_y: 0,
            radius: 0.0,
            opacity: 1.0,
            color: Rgba8::BLACK,
        },
        EffectSpec::DropShadow {
            offset_x: 2,
            offset_y: 1,
            radius: 0.0,
            opacity: 1.0,
            color: Rgba8::BLACK,
        },
        EffectSpec::DropShadow {
            offset_x: -3,
            offset_y: 2,
            radius: 0.0,
            opacity: 1.0,
            color: Rgba8::RED,
        },
        EffectSpec::DropShadow {
            offset_x: 2,
            offset_y: 2,
            radius: 1.0,
            opacity: 0.5,
            color: Rgba8::BLACK,
        },
        EffectSpec::DropShadow {
            offset_x: 4,
            offset_y: 4,
            radius: 6.0,
            opacity: 0.5,
            color: pixel_color(10, 20, 30, 128),
        },
        EffectSpec::DropShadow {
            offset_x: 0,
            offset_y: 0,
            radius: f32::NAN,
            opacity: 1.0,
            color: Rgba8::BLACK,
        },
        EffectSpec::DropShadow {
            offset_x: 100,
            offset_y: -100,
            radius: 64.0,
            opacity: 0.25,
            color: Rgba8::WHITE,
        },
        EffectSpec::DropShadow {
            offset_x: 0,
            offset_y: 0,
            radius: 0.0,
            opacity: 0.0,
            color: Rgba8::BLACK,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (7, 7), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 2, &format!("{width}x{height} {spec:?}"));
            // Alpha is composed (source over shadow): GPU must match CPU within
            // one rounding unit, never simply preserve the source alpha.
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                assert!(
                    cpu_pixel.a.abs_diff(gpu_pixel.a) <= 2,
                    "{spec:?} alpha (<=2 LSB averaging) at pixel {index}: GPU {} CPU {}",
                    gpu_pixel.a,
                    cpu_pixel.a
                );
            }
        }
    }

    // 7x7 reference, white pixel at (2,2), offset (2,1), radius 0, black.
    let mut reference = Surface::new(7, 7, Rgba8::TRANSPARENT);
    reference.set(vpaint_core::Point::new(2, 2), Rgba8::WHITE);
    let spec = EffectSpec::DropShadow {
        offset_x: 2,
        offset_y: 1,
        radius: 0.0,
        opacity: 1.0,
        color: Rgba8::BLACK,
    };
    let gpu = engine
        .apply_effect(&reference, &spec)
        .expect("gpu drop shadow ref");
    assert_eq!(
        gpu.get(vpaint_core::Point::new(2, 2)),
        Some(Rgba8::WHITE),
        "opaque source stays untouched"
    );
    let shadow = gpu.get(vpaint_core::Point::new(4, 3)).unwrap();
    assert_eq!((shadow.r, shadow.g, shadow.b, shadow.a), (0, 0, 0, 255));
    for y in 0..7 {
        for x in 0..7 {
            if (x, y) == (2, 2) || (x, y) == (4, 3) {
                continue;
            }
            assert_eq!(
                gpu.get(vpaint_core::Point::new(x, y)).unwrap().a,
                0,
                "unexpected alpha at ({x},{y})"
            );
        }
    }
    // opacity 0.5 -> 127/128; color alpha 128 + opacity 0.5 -> 63/64.
    for (opacity, color_alpha, expected) in [(0.5f32, 255u8, 127u8..=128u8), (0.5, 128, 63..=64)] {
        let spec = EffectSpec::DropShadow {
            offset_x: 2,
            offset_y: 1,
            radius: 0.0,
            opacity,
            color: pixel_color(0, 0, 0, color_alpha),
        };
        let gpu = engine
            .apply_effect(&reference, &spec)
            .expect("gpu opacity ref");
        let alpha = gpu.get(vpaint_core::Point::new(4, 3)).unwrap().a;
        assert!(
            expected.contains(&alpha),
            "shadow alpha {alpha} not in {expected:?}"
        );
    }

    // Semi-transparent source over shadow: composed alpha ~192 (source+shadow).
    let mut semi = Surface::transparent(3, 3);
    semi.set(vpaint_core::Point::new(1, 1), pixel_color(10, 20, 30, 128));
    let spec = EffectSpec::DropShadow {
        offset_x: 0,
        offset_y: 0,
        radius: 0.0,
        opacity: 1.0,
        color: Rgba8::BLACK,
    };
    let gpu = engine.apply_effect(&semi, &spec).expect("gpu composed");
    let centre = gpu.get(vpaint_core::Point::new(1, 1)).unwrap();
    assert!((191..=192).contains(&centre.a), "composed alpha {centre:?}");
    // Flat opaque image is unchanged; transparent/full-clipped shadow is a no-op.
    let flat = Surface::new(9, 5, pixel_color(120, 130, 140, 255));
    assert_eq!(
        engine
            .apply_effect(
                &flat,
                &EffectSpec::DropShadow {
                    offset_x: 3,
                    offset_y: 2,
                    radius: 6.0,
                    opacity: 0.5,
                    color: Rgba8::BLACK,
                }
            )
            .expect("gpu flat"),
        flat
    );
    let mut impulse = Surface::transparent(5, 5);
    impulse.set(vpaint_core::Point::new(1, 1), Rgba8::WHITE);
    assert_eq!(
        engine
            .apply_effect(
                &impulse,
                &EffectSpec::DropShadow {
                    offset_x: 50,
                    offset_y: 50,
                    radius: 0.0,
                    opacity: 1.0,
                    color: Rgba8::BLACK,
                }
            )
            .expect("gpu clipped"),
        impulse
    );
    // Identity (radius < 0.5 && opacity <= 0) is byte-exact.
    assert_eq!(
        engine
            .apply_effect(
                &impulse,
                &EffectSpec::DropShadow {
                    offset_x: 4,
                    offset_y: 4,
                    radius: 0.4,
                    opacity: 0.0,
                    color: Rgba8::BLACK,
                }
            )
            .expect("gpu identity"),
        impulse
    );
}

#[test]
fn gpu_outline_matches_cpu_and_composes_alpha() {
    let Some(mut engine) = headless_engine("outline") else {
        return;
    };
    let specs = [
        EffectSpec::Outline {
            width: 0,
            color: Rgba8::RED,
        },
        EffectSpec::Outline {
            width: 1,
            color: Rgba8::RED,
        },
        EffectSpec::Outline {
            width: 2,
            color: Rgba8::BLACK,
        },
        EffectSpec::Outline {
            width: 3,
            color: Rgba8::BLACK,
        },
        EffectSpec::Outline {
            width: 5,
            color: pixel_color(10, 20, 30, 128),
        },
        EffectSpec::Outline {
            width: 64,
            color: Rgba8::BLACK,
        },
        EffectSpec::Outline {
            width: 1000,
            color: Rgba8::TRANSPARENT,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (7, 7), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                for channel in 0..3 {
                    assert!(
                        cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel]) <= 2,
                        "{spec:?} RGB pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                assert!(
                    cpu_pixel.a.abs_diff(gpu_pixel.a) <= 2,
                    "{spec:?} alpha (<=2 LSB averaging) at pixel {index}: GPU {} CPU {}",
                    gpu_pixel.a,
                    cpu_pixel.a
                );
            }
        }
    }

    // 7x7 reference: white pixel (3,3), width 1 red.
    let mut reference = Surface::transparent(7, 7);
    reference.set(vpaint_core::Point::new(3, 3), Rgba8::WHITE);
    let spec = EffectSpec::Outline {
        width: 1,
        color: Rgba8::RED,
    };
    let gpu = engine
        .apply_effect(&reference, &spec)
        .expect("gpu outline ref");
    assert_eq!(
        gpu.get(vpaint_core::Point::new(3, 3)),
        Some(Rgba8::WHITE),
        "opaque source unchanged"
    );
    for point in [(3, 2), (2, 3), (4, 3), (3, 4)] {
        assert_eq!(
            gpu.get(vpaint_core::Point::new(point.0, point.1)),
            Some(Rgba8::opaque(255, 0, 0)),
            "4-neighbour {point:?}"
        );
    }
    for point in [(2, 2), (4, 4)] {
        assert_eq!(
            gpu.get(vpaint_core::Point::new(point.0, point.1))
                .unwrap()
                .a,
            0,
            "diagonal {point:?} outside the circle"
        );
    }
    // width 3: (5,5) d²=8 inside, (6,4) d²=10 outside.
    let gpu = engine
        .apply_effect(
            &reference,
            &EffectSpec::Outline {
                width: 3,
                color: Rgba8::RED,
            },
        )
        .expect("gpu outline width 3");
    assert_eq!(
        gpu.get(vpaint_core::Point::new(5, 5)),
        Some(Rgba8::opaque(255, 0, 0))
    );
    assert_eq!(gpu.get(vpaint_core::Point::new(6, 4)).unwrap().a, 0);
    // color.a 128 -> outline alpha 127/128.
    let gpu = engine
        .apply_effect(
            &reference,
            &EffectSpec::Outline {
                width: 1,
                color: pixel_color(0, 0, 0, 128),
            },
        )
        .expect("gpu outline alpha");
    let alpha = gpu.get(vpaint_core::Point::new(3, 2)).unwrap().a;
    assert!((127..=128).contains(&alpha), "outline alpha {alpha}");

    // Semi-transparent source over red outline: composed alpha ~192, red 255.
    let mut semi = Surface::transparent(7, 7);
    semi.set(
        vpaint_core::Point::new(3, 3),
        pixel_color(255, 255, 255, 128),
    );
    let gpu = engine
        .apply_effect(
            &semi,
            &EffectSpec::Outline {
                width: 1,
                color: Rgba8::RED,
            },
        )
        .expect("gpu outline compose");
    let centre = gpu.get(vpaint_core::Point::new(3, 3)).unwrap();
    assert!((191..=192).contains(&centre.a), "composed alpha {centre:?}");
    assert_eq!(centre.r, 255);

    // Flat opaque/transparent/1x1 unchanged; empty surfaces stay empty.
    let flat = Surface::new(9, 5, pixel_color(120, 130, 140, 255));
    assert_eq!(
        engine
            .apply_effect(
                &flat,
                &EffectSpec::Outline {
                    width: 3,
                    color: Rgba8::BLACK
                }
            )
            .expect("gpu flat"),
        flat
    );
    let transparent = Surface::transparent(5, 5);
    assert_eq!(
        engine
            .apply_effect(
                &transparent,
                &EffectSpec::Outline {
                    width: 3,
                    color: Rgba8::BLACK
                }
            )
            .expect("gpu transparent"),
        transparent
    );
    let single = Surface::new(1, 1, pixel_color(10, 20, 30, 255));
    assert_eq!(
        engine
            .apply_effect(
                &single,
                &EffectSpec::Outline {
                    width: 64,
                    color: Rgba8::RED
                }
            )
            .expect("gpu 1x1"),
        single
    );
    // The GPU effect API rejects empty surfaces before dispatch (CPU handles
    // them as no-ops; the GPU contract is `GpuError::InvalidSize`).
    for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
        let empty = Surface::transparent(width, height);
        assert!(matches!(
            engine.apply_effect(
                &empty,
                &EffectSpec::Outline {
                    width: 3,
                    color: Rgba8::BLACK,
                },
            ),
            Err(vpaint_gpu::GpuError::InvalidSize { .. })
        ));
    }
    // width 0 sanitizes to 1: an isolated pixel gains the width-1 outline.
    assert_eq!(
        engine
            .apply_effect(
                &reference,
                &EffectSpec::Outline {
                    width: 0,
                    color: Rgba8::RED
                }
            )
            .expect("gpu width 0"),
        engine
            .apply_effect(
                &reference,
                &EffectSpec::Outline {
                    width: 1,
                    color: Rgba8::RED
                }
            )
            .expect("gpu width 1")
    );
}

#[test]
fn gpu_laplacian_and_directional_emboss_match_cpu() {
    let Some(mut engine) = headless_engine("laplacian-directional") else {
        return;
    };

    // Sharpen (Laplacian): 4-neighbour kernel, expected bit-exact.
    let laplacian_specs = [
        EffectSpec::SharpenLaplacian { amount: 0.0 },
        EffectSpec::SharpenLaplacian { amount: 0.25 },
        EffectSpec::SharpenLaplacian { amount: 0.5 },
        EffectSpec::SharpenLaplacian { amount: 1.0 },
        EffectSpec::SharpenLaplacian { amount: 2.5 },
        EffectSpec::SharpenLaplacian { amount: 10.0 },
        EffectSpec::SharpenLaplacian { amount: 99.0 },
        EffectSpec::SharpenLaplacian { amount: -1.0 },
        EffectSpec::SharpenLaplacian { amount: f32::NAN },
        EffectSpec::SharpenLaplacian {
            amount: f32::INFINITY,
        },
        EffectSpec::SharpenLaplacian {
            amount: f32::NEG_INFINITY,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in &laplacian_specs {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 2, &format!("{width}x{height} {spec:?}"));
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                assert_eq!(source.a, result.a, "laplacian alpha at pixel {index}");
            }
        }
    }
    // Reference: 5x5 grey 128 + white centre -> centre 255, neighbour 1 @1 / 65 @0.5.
    let mut image = Surface::new(5, 5, Rgba8::new(128, 128, 128, 200));
    image.set(
        vpaint_core::Point::new(2, 2),
        Rgba8::new(255, 255, 255, 200),
    );
    for (amount, expected) in [(1.0f32, 1u8), (0.5, 65)] {
        let gpu = engine
            .apply_effect(&image, &EffectSpec::SharpenLaplacian { amount })
            .expect("gpu laplacian ref");
        assert_eq!(
            gpu.get(vpaint_core::Point::new(2, 2)),
            Some(Rgba8::new(255, 255, 255, 200)),
            "centre amount {amount}"
        );
        let neighbour = gpu.get(vpaint_core::Point::new(1, 2)).unwrap();
        assert_eq!(neighbour.r, expected, "neighbour amount {amount}");
        assert_eq!(neighbour.a, 200);
    }
    // Flat images are byte-exact; amount 0 is a byte-exact identity.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    assert_eq!(
        engine
            .apply_effect(&flat, &EffectSpec::SharpenLaplacian { amount: 5.0 })
            .expect("gpu laplacian flat"),
        flat
    );
    let gradient = gradient_surface(9, 7);
    assert_eq!(
        engine
            .apply_effect(&gradient, &EffectSpec::SharpenLaplacian { amount: 0.0 })
            .expect("gpu laplacian identity"),
        gradient
    );

    // Emboss (Directional): luma difference along the rounded direction.
    let angles = [
        0.0f32,
        45.0,
        90.0,
        120.0,
        180.0,
        270.0,
        360.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        400.0,
        -45.0,
    ];
    let strengths = [
        0.0f32,
        0.5,
        1.0,
        2.5,
        10.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        99.0,
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for angle in angles {
            for strength in strengths {
                let spec = EffectSpec::DirectionalEmboss { angle, strength };
                let gpu = engine
                    .apply_effect(&surface, &spec)
                    .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
                let cpu = apply_effect(&surface, &spec);
                assert_effect_parity(&gpu, &cpu, 1, &format!("{width}x{height} {spec:?}"));
                for (index, (source, result)) in
                    surface.pixels().iter().zip(gpu.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "directional alpha at pixel {index}");
                    assert_eq!(
                        (result.r, result.g, result.b),
                        (result.r, result.r, result.r),
                        "directional pixel {index} must be grey"
                    );
                }
            }
        }
    }

    // Grayscale wedge reference rows.
    let wedge = Surface::from_pixels(
        5,
        1,
        vec![
            Rgba8::opaque(0, 0, 0),
            Rgba8::opaque(64, 64, 64),
            Rgba8::opaque(128, 128, 128),
            Rgba8::opaque(192, 192, 192),
            Rgba8::opaque(255, 255, 255),
        ],
    )
    .expect("wedge");
    for (angle, expected) in [
        (0.0f32, [64u8, 0, 0, 1, 65]),
        (180.0, [192, 255, 255, 255, 191]),
        (90.0, [128, 128, 128, 128, 128]),
    ] {
        let gpu = engine
            .apply_effect(
                &wedge,
                &EffectSpec::DirectionalEmboss {
                    angle,
                    strength: 1.0,
                },
            )
            .expect("gpu directional wedge");
        let row: Vec<u8> = gpu.pixels().iter().map(|pixel| pixel.r).collect();
        assert_eq!(row, expected, "directional wedge angle {angle}");
    }
    // Flat surface -> neutral 128 grey with preserved alpha.
    let flat = Surface::new(6, 4, Rgba8::new(10, 20, 30, 77));
    let out = engine
        .apply_effect(
            &flat,
            &EffectSpec::DirectionalEmboss {
                angle: 0.0,
                strength: 1.0,
            },
        )
        .expect("gpu directional flat");
    for pixel in out.pixels() {
        assert_eq!((pixel.r, pixel.g, pixel.b), (128, 128, 128));
        assert_eq!(pixel.a, 77);
    }
    // 1x1 -> 128 grey with the source alpha.
    let single = Surface::new(1, 1, Rgba8::new(9, 9, 9, 123));
    assert_eq!(
        engine
            .apply_effect(
                &single,
                &EffectSpec::DirectionalEmboss {
                    angle: 45.0,
                    strength: 1.0
                }
            )
            .expect("gpu directional 1x1"),
        Surface::new(1, 1, Rgba8::new(128, 128, 128, 123))
    );
}

#[test]
fn gpu_radial_and_zoom_blur_match_cpu_and_average_alpha() {
    let Some(mut engine) = headless_engine("radial-zoom") else {
        return;
    };
    let radial_specs = [
        EffectSpec::RadialBlur { angle_degrees: 0.0 },
        EffectSpec::RadialBlur { angle_degrees: 0.5 },
        EffectSpec::RadialBlur {
            angle_degrees: 15.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 45.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 90.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 180.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 270.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 360.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: f32::NAN,
        },
        EffectSpec::RadialBlur {
            angle_degrees: f32::INFINITY,
        },
        EffectSpec::RadialBlur {
            angle_degrees: f32::NEG_INFINITY,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 1000.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: -1.0,
        },
    ];
    let zoom_specs = [
        EffectSpec::ZoomBlur { amount: 0.0 },
        EffectSpec::ZoomBlur { amount: 0.05 },
        EffectSpec::ZoomBlur { amount: 0.1 },
        EffectSpec::ZoomBlur { amount: 0.25 },
        EffectSpec::ZoomBlur { amount: 0.5 },
        EffectSpec::ZoomBlur { amount: 1.0 },
        EffectSpec::ZoomBlur { amount: f32::NAN },
        EffectSpec::ZoomBlur {
            amount: f32::INFINITY,
        },
        EffectSpec::ZoomBlur {
            amount: f32::NEG_INFINITY,
        },
        EffectSpec::ZoomBlur { amount: 1000.0 },
        EffectSpec::ZoomBlur { amount: -1.0 },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in radial_specs.iter().chain(zoom_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                for channel in 0..3 {
                    assert!(
                        cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel]) <= 2,
                        "{spec:?} RGB pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                assert!(
                    cpu_pixel.a.abs_diff(gpu_pixel.a) <= 2,
                    "{spec:?} alpha (<=2 LSB averaging) at pixel {index}: GPU {} CPU {}",
                    gpu_pixel.a,
                    cpu_pixel.a
                );
            }
        }
    }

    // Flat images and 1x1 are byte-exact; angle/amount 0 are identities.
    for (width, height) in [(1u32, 1u32), (7, 5), (8, 4)] {
        let flat = Surface::new(width, height, Rgba8::new(64, 100, 200, 77));
        for spec in [
            EffectSpec::RadialBlur {
                angle_degrees: 90.0,
            },
            EffectSpec::ZoomBlur { amount: 0.5 },
        ] {
            assert_eq!(
                engine.apply_effect(&flat, &spec).expect("gpu flat blur"),
                flat,
                "{width}x{height} {spec:?}"
            );
        }
    }
    let gradient = gradient_surface(9, 7);
    for spec in [
        EffectSpec::RadialBlur { angle_degrees: 0.0 },
        EffectSpec::ZoomBlur { amount: 0.0 },
    ] {
        assert_eq!(
            engine
                .apply_effect(&gradient, &spec)
                .expect("gpu identity blur"),
            gradient,
            "{spec:?} identity"
        );
    }
    // Odd-sized centre pixel is unchanged (radius vector is zero).
    let mut centred = gradient_surface(5, 5);
    centred.set(vpaint_core::Point::new(2, 2), Rgba8::new(1, 2, 3, 4));
    for spec in [
        EffectSpec::RadialBlur {
            angle_degrees: 90.0,
        },
        EffectSpec::ZoomBlur { amount: 0.75 },
    ] {
        let gpu = engine.apply_effect(&centred, &spec).expect("gpu centre");
        assert_eq!(
            gpu.get(vpaint_core::Point::new(2, 2)),
            Some(Rgba8::new(1, 2, 3, 4)),
            "{spec:?} centre pixel"
        );
    }

    // Alpha averaging: checkerboard alpha 0/255 yields intermediate alpha values,
    // and the GPU must match the CPU alpha exactly.
    let mut checker = Surface::transparent(5, 5);
    for y in 0..5 {
        for x in 0..5 {
            let alpha = if (x + y) % 2 == 0 { 255 } else { 0 };
            checker.set(
                vpaint_core::Point::new(x, y),
                Rgba8::new((x * 20) as u8, (y * 30) as u8, 40, alpha),
            );
        }
    }
    for spec in [
        EffectSpec::RadialBlur {
            angle_degrees: 180.0,
        },
        EffectSpec::ZoomBlur { amount: 0.75 },
    ] {
        let gpu = engine.apply_effect(&checker, &spec).expect("gpu checker");
        let cpu = apply_effect(&checker, &spec);
        let intermediate = gpu
            .pixels()
            .iter()
            .filter(|pixel| pixel.a > 0 && pixel.a < 255)
            .count();
        assert!(intermediate > 0, "{spec:?} must average alpha");
        for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate() {
            assert_eq!(
                gpu_pixel.a, cpu_pixel.a,
                "{spec:?} checker alpha at pixel {index}"
            );
        }
        // Deterministic on the GPU.
        assert_eq!(
            engine
                .apply_effect(&checker, &spec)
                .expect("gpu checker repeat"),
            gpu,
            "{spec:?} must be deterministic"
        );
    }
}

#[test]
fn gpu_bulge_and_twist_match_cpu() {
    let Some(mut engine) = headless_engine("bulge-twist") else {
        return;
    };
    let bulge_specs = [
        EffectSpec::Bulge { amount: -2.0 },
        EffectSpec::Bulge { amount: -1.0 },
        EffectSpec::Bulge { amount: -0.5 },
        EffectSpec::Bulge { amount: 0.0 },
        EffectSpec::Bulge { amount: 0.5 },
        EffectSpec::Bulge { amount: 1.0 },
        EffectSpec::Bulge { amount: 2.0 },
        EffectSpec::Bulge { amount: f32::NAN },
        EffectSpec::Bulge {
            amount: f32::INFINITY,
        },
        EffectSpec::Bulge {
            amount: f32::NEG_INFINITY,
        },
    ];
    let twist_specs = [
        EffectSpec::Twist {
            angle_degrees: -720.0,
        },
        EffectSpec::Twist {
            angle_degrees: -360.0,
        },
        EffectSpec::Twist {
            angle_degrees: -120.0,
        },
        EffectSpec::Twist {
            angle_degrees: -30.0,
        },
        EffectSpec::Twist { angle_degrees: 0.0 },
        EffectSpec::Twist {
            angle_degrees: 30.0,
        },
        EffectSpec::Twist {
            angle_degrees: 90.0,
        },
        EffectSpec::Twist {
            angle_degrees: 120.0,
        },
        EffectSpec::Twist {
            angle_degrees: 180.0,
        },
        EffectSpec::Twist {
            angle_degrees: 360.0,
        },
        EffectSpec::Twist {
            angle_degrees: 720.0,
        },
        EffectSpec::Twist {
            angle_degrees: f32::NAN,
        },
        EffectSpec::Twist {
            angle_degrees: f32::INFINITY,
        },
        EffectSpec::Twist {
            angle_degrees: f32::NEG_INFINITY,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in bulge_specs.iter().chain(twist_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                for channel in 0..3 {
                    assert_eq!(
                        cpu_pixel.to_array()[channel],
                        gpu_pixel.to_array()[channel],
                        "{spec:?} RGB pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                // Alpha is sampled RGBA; allow at most 2 LSB (documented margin).
                assert!(
                    cpu_pixel.a.abs_diff(gpu_pixel.a) <= 2,
                    "{spec:?} alpha pixel {index}: GPU {} CPU {}",
                    gpu_pixel.a,
                    cpu_pixel.a
                );
            }
        }
    }

    // Flat images are byte-exact; identities (amount/angle 0) are byte-exact.
    for (width, height) in [(1u32, 1u32), (7, 5), (8, 4)] {
        let flat = Surface::new(width, height, Rgba8::new(64, 100, 200, 77));
        for spec in [
            EffectSpec::Bulge { amount: 0.5 },
            EffectSpec::Bulge { amount: -1.0 },
            EffectSpec::Twist {
                angle_degrees: 120.0,
            },
        ] {
            assert_eq!(
                engine
                    .apply_effect(&flat, &spec)
                    .expect("gpu flat distortion"),
                flat,
                "{width}x{height} {spec:?}"
            );
        }
    }
    let gradient = gradient_surface(9, 7);
    for spec in [
        EffectSpec::Bulge { amount: 0.0 },
        EffectSpec::Twist { angle_degrees: 0.0 },
    ] {
        assert_eq!(
            engine
                .apply_effect(&gradient, &spec)
                .expect("gpu identity distortion"),
            gradient,
            "{spec:?} identity"
        );
    }
    // 5x5 red centre/blue background: Bulge -1 leaves only the corners blue.
    let mut image = Surface::new(5, 5, Rgba8::BLUE);
    image.set(vpaint_core::Point::new(2, 2), Rgba8::RED);
    let gpu = engine
        .apply_effect(&image, &EffectSpec::Bulge { amount: -1.0 })
        .expect("gpu bulge -1");
    for y in 0..5 {
        for x in 0..5 {
            let corner = (x == 0 || x == 4) && (y == 0 || y == 4);
            let expected = if corner { Rgba8::BLUE } else { Rgba8::RED };
            assert_eq!(
                gpu.get(vpaint_core::Point::new(x, y)),
                Some(expected),
                "bulge -1 at ({x},{y})"
            );
        }
    }
    // Twist 120°: corners (r=1) are unchanged and the centre stays red.
    let gpu = engine
        .apply_effect(
            &image,
            &EffectSpec::Twist {
                angle_degrees: 120.0,
            },
        )
        .expect("gpu twist");
    assert_eq!(gpu.get(vpaint_core::Point::new(2, 2)), Some(Rgba8::RED));
    for (x, y) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
        assert_eq!(
            gpu.get(vpaint_core::Point::new(x, y)),
            Some(Rgba8::BLUE),
            "twist corner ({x},{y})"
        );
    }
    // Determinism.
    let spec = EffectSpec::Twist {
        angle_degrees: 45.0,
    };
    assert_eq!(
        engine
            .apply_effect(&gradient, &spec)
            .expect("gpu twist repeat"),
        engine.apply_effect(&gradient, &spec).expect("gpu twist"),
        "twist must be deterministic"
    );
}

#[test]
fn gpu_black_and_white_and_median_blur_match_cpu() {
    let Some(mut engine) = headless_engine("bw-median") else {
        return;
    };
    let bw_specs = [
        EffectSpec::BlackAndWhite {
            red: 0.299,
            green: 0.587,
            blue: 0.114,
        },
        EffectSpec::BlackAndWhite {
            red: 1.0,
            green: 0.0,
            blue: 0.0,
        },
        EffectSpec::BlackAndWhite {
            red: 0.0,
            green: 1.0,
            blue: 0.0,
        },
        EffectSpec::BlackAndWhite {
            red: 0.0,
            green: 0.0,
            blue: 1.0,
        },
        EffectSpec::BlackAndWhite {
            red: 2.0,
            green: 1.0,
            blue: 1.0,
        },
        EffectSpec::BlackAndWhite {
            red: 0.25,
            green: 0.5,
            blue: 0.25,
        },
        // Degenerate weights -> Rec.601 fallback.
        EffectSpec::BlackAndWhite {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
        },
        // Non-finite / out-of-range weights sanitize to defaults/clamps.
        EffectSpec::BlackAndWhite {
            red: f32::NAN,
            green: f32::NAN,
            blue: f32::NAN,
        },
        EffectSpec::BlackAndWhite {
            red: -1.0,
            green: 5.0,
            blue: f32::INFINITY,
        },
    ];
    let median_specs = [
        EffectSpec::MedianBlur { radius: 0 },
        EffectSpec::MedianBlur { radius: 1 },
        EffectSpec::MedianBlur { radius: 2 },
        EffectSpec::MedianBlur { radius: 3 },
        EffectSpec::MedianBlur { radius: 5 },
        EffectSpec::MedianBlur { radius: 6 },
        EffectSpec::MedianBlur { radius: 100 },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in bw_specs.iter().chain(median_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            // Measured bit-exact (0 LSB): B&W weight math and the u8 median.
            assert_effect_parity(&gpu, &cpu, 0, &format!("{width}x{height} {spec:?}"));
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                assert_eq!(
                    source.a, result.a,
                    "{spec:?}: alpha at pixel {index} must be byte-identical"
                );
            }
        }
    }

    // B&W reference values on (200,100,50).
    let image = Surface::new(3, 2, Rgba8::new(200, 100, 50, 77));
    for (red, green, blue, expected) in [
        (0.299f32, 0.587f32, 0.114f32, 124u8),
        (1.0, 0.0, 0.0, 200),
        (2.0, 1.0, 1.0, 138),
        (0.0, 0.0, 0.0, 124),
    ] {
        let gpu = engine
            .apply_effect(&image, &EffectSpec::BlackAndWhite { red, green, blue })
            .expect("gpu bw reference");
        for pixel in gpu.pixels() {
            assert_eq!((pixel.r, pixel.g, pixel.b), (expected, expected, expected));
            assert_eq!(pixel.a, 77);
        }
    }
    // Grey stays grey.
    let grey = Surface::new(4, 4, Rgba8::new(128, 128, 128, 255));
    let gpu = engine
        .apply_effect(
            &grey,
            &EffectSpec::BlackAndWhite {
                red: 1.0,
                green: 0.0,
                blue: 0.0,
            },
        )
        .expect("gpu bw grey");
    assert!(gpu.pixels().iter().all(|pixel| pixel.r == 128));

    // Median: flat images are byte-exact; radius 0 == radius 1.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for radius in [0u32, 1, 2, 5] {
        assert_eq!(
            engine
                .apply_effect(&flat, &EffectSpec::MedianBlur { radius })
                .expect("gpu median flat"),
            flat,
            "flat median radius {radius}"
        );
    }
    let gradient = gradient_surface(9, 7);
    assert_eq!(
        engine
            .apply_effect(&gradient, &EffectSpec::MedianBlur { radius: 0 })
            .expect("gpu median radius 0"),
        engine
            .apply_effect(&gradient, &EffectSpec::MedianBlur { radius: 1 })
            .expect("gpu median radius 1")
    );
    // Single white impulse on 5x5 black stays completely black.
    for radius in [1u32, 2, 3] {
        let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
        impulse.set(vpaint_core::Point::new(2, 2), Rgba8::WHITE);
        let gpu = engine
            .apply_effect(&impulse, &EffectSpec::MedianBlur { radius })
            .expect("gpu median impulse");
        assert!(
            gpu.pixels()
                .iter()
                .all(|pixel| pixel.to_array() == [0, 0, 0, 255]),
            "impulse radius {radius} must be black"
        );
    }
}

#[test]
fn gpu_surface_blur_and_red_eye_match_cpu() {
    let Some(mut engine) = headless_engine("surface-red-eye") else {
        return;
    };
    let surface_blur_specs = [
        EffectSpec::SurfaceBlur {
            radius: 0,
            threshold: 0,
        },
        EffectSpec::SurfaceBlur {
            radius: 1,
            threshold: 255,
        },
        EffectSpec::SurfaceBlur {
            radius: 2,
            threshold: 32,
        },
        EffectSpec::SurfaceBlur {
            radius: 3,
            threshold: 10,
        },
        EffectSpec::SurfaceBlur {
            radius: 5,
            threshold: 64,
        },
        EffectSpec::SurfaceBlur {
            radius: 100,
            threshold: 128,
        },
    ];
    let red_eye_specs = [
        EffectSpec::RedEyeRemoval { amount: 0.0 },
        EffectSpec::RedEyeRemoval { amount: 0.1 },
        EffectSpec::RedEyeRemoval { amount: 0.5 },
        EffectSpec::RedEyeRemoval { amount: 1.0 },
        EffectSpec::RedEyeRemoval { amount: f32::NAN },
        EffectSpec::RedEyeRemoval {
            amount: f32::INFINITY,
        },
        EffectSpec::RedEyeRemoval {
            amount: f32::NEG_INFINITY,
        },
        EffectSpec::RedEyeRemoval { amount: -1.0 },
        EffectSpec::RedEyeRemoval { amount: 2.0 },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in surface_blur_specs.iter().chain(red_eye_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            // Measured: SurfaceBlur <=1 LSB (luma plane), RedEye 0 LSB.
            let tolerance = if matches!(spec, EffectSpec::RedEyeRemoval { .. }) {
                0
            } else {
                1
            };
            assert_effect_parity(&gpu, &cpu, tolerance, &format!("{width}x{height} {spec:?}"));
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                assert_eq!(
                    source.a, result.a,
                    "{spec:?}: alpha at pixel {index} must be byte-identical"
                );
            }
        }
    }

    // SurfaceBlur reference: 5x5 impulse radius1/threshold255 -> 28; radius2 -> 10.
    let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
    impulse.set(vpaint_core::Point::new(2, 2), Rgba8::WHITE);
    for (radius, expected) in [(1u32, 28u8), (2, 10)] {
        let gpu = engine
            .apply_effect(
                &impulse,
                &EffectSpec::SurfaceBlur {
                    radius,
                    threshold: 255,
                },
            )
            .expect("gpu surface blur impulse");
        let pixel = gpu.get(vpaint_core::Point::new(2, 2)).unwrap();
        assert_eq!(pixel, Rgba8::new(expected, expected, expected, 255));
    }
    // threshold 0 leaves the impulse untouched.
    assert_eq!(
        engine
            .apply_effect(
                &impulse,
                &EffectSpec::SurfaceBlur {
                    radius: 2,
                    threshold: 0
                }
            )
            .expect("gpu surface blur threshold 0"),
        impulse
    );
    // 3x1 grey row: threshold 10 averages to 103, threshold 9 keeps 110.
    let row = Surface::from_pixels(
        3,
        1,
        vec![
            Rgba8::opaque(100, 100, 100),
            Rgba8::opaque(110, 110, 110),
            Rgba8::opaque(100, 100, 100),
        ],
    )
    .expect("row");
    let gpu = engine
        .apply_effect(
            &row,
            &EffectSpec::SurfaceBlur {
                radius: 1,
                threshold: 10,
            },
        )
        .expect("gpu surface blur row 10");
    assert_eq!(gpu.get(vpaint_core::Point::new(1, 0)).unwrap().r, 103);
    let gpu = engine
        .apply_effect(
            &row,
            &EffectSpec::SurfaceBlur {
                radius: 1,
                threshold: 9,
            },
        )
        .expect("gpu surface blur row 9");
    assert_eq!(gpu.get(vpaint_core::Point::new(1, 0)).unwrap().r, 110);
    // RedEye reference values.
    let red = Surface::new(2, 2, Rgba8::new(200, 50, 50, 77));
    for (amount, expected) in [(1.0f32, 123u8), (0.5, 161)] {
        let gpu = engine
            .apply_effect(&red, &EffectSpec::RedEyeRemoval { amount })
            .expect("gpu red eye");
        assert_eq!(gpu.pixels()[0], Rgba8::new(expected, 50, 50, 77));
    }
    let softer = Surface::new(1, 1, Rgba8::new(200, 100, 50, 255));
    assert_eq!(
        engine
            .apply_effect(&softer, &EffectSpec::RedEyeRemoval { amount: 1.0 })
            .expect("gpu red eye softer")
            .pixels()[0],
        Rgba8::new(164, 100, 50, 255)
    );
    let unchanged = Surface::new(1, 1, Rgba8::new(138, 100, 100, 255));
    assert_eq!(
        engine
            .apply_effect(&unchanged, &EffectSpec::RedEyeRemoval { amount: 1.0 })
            .expect("gpu red eye unchanged"),
        unchanged
    );
    // Flat images: SurfaceBlur byte-exact; RedEye keeps grey (no redness).
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    assert_eq!(
        engine
            .apply_effect(
                &flat,
                &EffectSpec::SurfaceBlur {
                    radius: 2,
                    threshold: 32
                }
            )
            .expect("gpu surface blur flat"),
        flat
    );
    let grey = Surface::new(4, 4, Rgba8::new(128, 128, 128, 200));
    assert_eq!(
        engine
            .apply_effect(&grey, &EffectSpec::RedEyeRemoval { amount: 1.0 })
            .expect("gpu red eye grey"),
        grey
    );
}

#[test]
fn gpu_fragment_blur_and_tile_match_cpu() {
    let Some(mut engine) = headless_engine("fragment-tile") else {
        return;
    };
    let fragment_specs = [
        EffectSpec::FragmentBlur {
            fragments: 0,
            distance: 0.0,
            rotation_degrees: 0.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 2,
            distance: 2.0,
            rotation_degrees: 0.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 4,
            distance: 2.0,
            rotation_degrees: 0.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 8.0,
            rotation_degrees: 45.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 3,
            distance: 0.5,
            rotation_degrees: 30.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 50,
            distance: 100.0,
            rotation_degrees: 360.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 100,
            distance: 100.0,
            rotation_degrees: 720.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: f32::NAN,
            rotation_degrees: f32::NAN,
        },
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: f32::INFINITY,
            rotation_degrees: f32::NEG_INFINITY,
        },
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: -1.0,
            rotation_degrees: -45.0,
        },
    ];
    let tile_specs = [
        EffectSpec::Tile {
            tile_size: 0,
            intensity: 0.0,
            rotation_degrees: 30.0,
        },
        EffectSpec::Tile {
            tile_size: 2,
            intensity: 8.0,
            rotation_degrees: 30.0,
        },
        EffectSpec::Tile {
            tile_size: 40,
            intensity: 8.0,
            rotation_degrees: 30.0,
        },
        EffectSpec::Tile {
            tile_size: 100,
            intensity: -12.0,
            rotation_degrees: -20.0,
        },
        EffectSpec::Tile {
            tile_size: 200,
            intensity: 20.0,
            rotation_degrees: 45.0,
        },
        EffectSpec::Tile {
            tile_size: 1000,
            intensity: -20.0,
            rotation_degrees: -45.0,
        },
        EffectSpec::Tile {
            tile_size: 40,
            intensity: f32::NAN,
            rotation_degrees: f32::NAN,
        },
        EffectSpec::Tile {
            tile_size: 40,
            intensity: f32::INFINITY,
            rotation_degrees: f32::NEG_INFINITY,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in fragment_specs.iter().chain(tile_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                // Measured: FragmentBlur <=1 LSB, Tile 0 LSB (RGB).
                let rgb_tolerance = if matches!(spec, EffectSpec::Tile { .. }) {
                    0
                } else {
                    1
                };
                for channel in 0..3 {
                    assert!(
                        cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel])
                            <= rgb_tolerance,
                        "{spec:?} RGB pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                // Both sample/average RGBA; allow 2 LSB on alpha.
                assert!(
                    cpu_pixel.a.abs_diff(gpu_pixel.a) <= 2,
                    "{spec:?} alpha pixel {index}: GPU {} CPU {}",
                    gpu_pixel.a,
                    cpu_pixel.a
                );
            }
        }
    }
    // Fragment reference: 9x9 red centre, 2/4 fragments -> 85/51.
    let mut dots = Surface::new(9, 9, Rgba8::BLACK);
    dots.set(vpaint_core::Point::new(4, 4), Rgba8::RED);
    for (fragments, expected) in [(2u32, 85u8), (4, 51)] {
        let gpu = engine
            .apply_effect(
                &dots,
                &EffectSpec::FragmentBlur {
                    fragments,
                    distance: 2.0,
                    rotation_degrees: 0.0,
                },
            )
            .expect("gpu fragment reference");
        assert_eq!(
            gpu.get(vpaint_core::Point::new(4, 4)),
            Some(Rgba8::new(expected, 0, 0, 255))
        );
    }
    // Tile: flat byte-exact; intensity 0 identity; tile 0 == 40, 1000 == 200.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    assert_eq!(
        engine
            .apply_effect(
                &flat,
                &EffectSpec::Tile {
                    tile_size: 40,
                    intensity: 8.0,
                    rotation_degrees: 30.0
                }
            )
            .expect("gpu tile flat"),
        flat
    );
    let gradient = gradient_surface(9, 7);
    assert_eq!(
        engine
            .apply_effect(
                &gradient,
                &EffectSpec::Tile {
                    tile_size: 40,
                    intensity: 0.0,
                    rotation_degrees: 30.0
                }
            )
            .expect("gpu tile identity"),
        gradient
    );
    let spec_40 = EffectSpec::Tile {
        tile_size: 40,
        intensity: 8.0,
        rotation_degrees: 30.0,
    };
    let expected = engine
        .apply_effect(&gradient, &spec_40)
        .expect("gpu tile 40");
    assert_eq!(
        engine
            .apply_effect(
                &gradient,
                &EffectSpec::Tile {
                    tile_size: 0,
                    intensity: 8.0,
                    rotation_degrees: 30.0
                }
            )
            .expect("gpu tile 0"),
        expected
    );
    let spec_200 = EffectSpec::Tile {
        tile_size: 200,
        intensity: 8.0,
        rotation_degrees: 30.0,
    };
    let expected = engine
        .apply_effect(&gradient, &spec_200)
        .expect("gpu tile 200");
    assert_eq!(
        engine
            .apply_effect(
                &gradient,
                &EffectSpec::Tile {
                    tile_size: 1000,
                    intensity: 8.0,
                    rotation_degrees: 30.0
                }
            )
            .expect("gpu tile 1000"),
        expected
    );
    // Determinism for both effects.
    for spec in [
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 8.0,
            rotation_degrees: 45.0,
        },
        EffectSpec::Tile {
            tile_size: 100,
            intensity: -12.0,
            rotation_degrees: -20.0,
        },
    ] {
        assert_eq!(
            engine.apply_effect(&gradient, &spec).expect("gpu repeat"),
            engine.apply_effect(&gradient, &spec).expect("gpu first"),
            "{spec:?} must be deterministic"
        );
    }
}

#[test]
fn gpu_color_balance_and_highlights_shadows_match_cpu() {
    let Some(mut engine) = headless_engine("color-balance-tone") else {
        return;
    };
    let color_balance_specs = [
        EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: 1.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 1.0,
            yellow_blue: 0.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 1.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: -1.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: 0.5,
            magenta_green: -0.5,
            yellow_blue: 1.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: -1.0,
            magenta_green: 1.0,
            yellow_blue: -1.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: 2.0,
            magenta_green: -2.0,
            yellow_blue: 0.5,
        },
        EffectSpec::ColorBalance {
            cyan_red: f32::NAN,
            magenta_green: f32::NAN,
            yellow_blue: f32::NAN,
        },
        EffectSpec::ColorBalance {
            cyan_red: f32::INFINITY,
            magenta_green: f32::NEG_INFINITY,
            yellow_blue: f32::INFINITY,
        },
    ];
    let tone_specs = [
        EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: 0.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: 1.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 1.0,
            shadows: 0.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.5,
            shadows: 0.5,
        },
        EffectSpec::HighlightsShadows {
            highlights: -1.0,
            shadows: -1.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 1.0,
            shadows: -1.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: -1.0,
            shadows: 1.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.5,
            shadows: -0.5,
        },
        EffectSpec::HighlightsShadows {
            highlights: f32::NAN,
            shadows: f32::NAN,
        },
        EffectSpec::HighlightsShadows {
            highlights: f32::INFINITY,
            shadows: f32::NEG_INFINITY,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in color_balance_specs.iter().chain(tone_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_effect_parity(&gpu, &cpu, 1, &format!("{width}x{height} {spec:?}"));
            for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
                assert_eq!(
                    source.a, result.a,
                    "{spec:?}: alpha at pixel {index} must be byte-identical"
                );
            }
        }
    }

    // ColorBalance references: black +1 -> 51; grey 128 ±1 -> 179/77; white stays.
    let black = Surface::new(2, 2, Rgba8::BLACK);
    let gpu = engine
        .apply_effect(
            &black,
            &EffectSpec::ColorBalance {
                cyan_red: 1.0,
                magenta_green: 0.0,
                yellow_blue: 0.0,
            },
        )
        .expect("gpu color balance black");
    assert_eq!(gpu.pixels()[0], Rgba8::new(51, 0, 0, 255));
    let grey = Surface::new(1, 1, Rgba8::new(128, 128, 128, 77));
    for (cyan_red, expected) in [(1.0f32, 179u8), (-1.0, 77)] {
        let gpu = engine
            .apply_effect(
                &grey,
                &EffectSpec::ColorBalance {
                    cyan_red,
                    magenta_green: 0.0,
                    yellow_blue: 0.0,
                },
            )
            .expect("gpu color balance grey");
        assert_eq!(gpu.pixels()[0], Rgba8::new(expected, 128, 128, 77));
    }
    let white = Surface::new(1, 1, Rgba8::WHITE);
    assert_eq!(
        engine
            .apply_effect(
                &white,
                &EffectSpec::ColorBalance {
                    cyan_red: 1.0,
                    magenta_green: 1.0,
                    yellow_blue: 1.0
                }
            )
            .expect("gpu color balance white"),
        white
    );

    // HighlightsShadows references: black shadows1 -> 128; white highlights1 -> 128;
    // grey shadows1 -> 160, highlights1 -> 96.
    let gpu = engine
        .apply_effect(
            &black,
            &EffectSpec::HighlightsShadows {
                highlights: 0.0,
                shadows: 1.0,
            },
        )
        .expect("gpu tone black");
    // CPU reference is 128; allow the measured <=1 LSB GPU rounding margin.
    assert!(
        gpu.pixels()[0].r.abs_diff(128) <= 1,
        "black shadows: {:?}",
        gpu.pixels()[0]
    );
    let gpu = engine
        .apply_effect(
            &white,
            &EffectSpec::HighlightsShadows {
                highlights: 1.0,
                shadows: 0.0,
            },
        )
        .expect("gpu tone white");
    assert!(
        gpu.pixels()[0].r.abs_diff(128) <= 1,
        "white highlights: {:?}",
        gpu.pixels()[0]
    );
    for (highlights, shadows, expected) in [(0.0f32, 1.0f32, 160u8), (1.0, 0.0, 96)] {
        let gpu = engine
            .apply_effect(
                &grey,
                &EffectSpec::HighlightsShadows {
                    highlights,
                    shadows,
                },
            )
            .expect("gpu tone grey");
        assert_eq!(
            gpu.pixels()[0],
            Rgba8::new(expected, expected, expected, 77)
        );
    }
    // Identities are byte-exact (zero components, and NaN clamps to a no-op).
    let gradient = gradient_surface(9, 7);
    for spec in [
        EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: f32::NAN,
            magenta_green: f32::NAN,
            yellow_blue: f32::NAN,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: 0.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: f32::NAN,
            shadows: f32::NAN,
        },
    ] {
        assert_eq!(
            engine
                .apply_effect(&gradient, &spec)
                .expect("gpu tone identity"),
            gradient,
            "{spec:?} identity"
        );
    }
    // Determinism.
    for spec in [
        EffectSpec::ColorBalance {
            cyan_red: 0.5,
            magenta_green: -0.5,
            yellow_blue: 1.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.5,
            shadows: 0.5,
        },
    ] {
        assert_eq!(
            engine.apply_effect(&gradient, &spec).expect("gpu repeat"),
            engine.apply_effect(&gradient, &spec).expect("gpu first"),
            "{spec:?} must be deterministic"
        );
    }
}

#[test]
fn gpu_fractals_match_cpu() {
    let Some(mut engine) = headless_engine("fractals") else {
        return;
    };
    let julia_specs = [
        EffectSpec::JuliaFractal {
            zoom: 1.0,
            angle_degrees: 45.0,
            iterations: 64,
        },
        EffectSpec::JuliaFractal {
            zoom: 0.1,
            angle_degrees: 0.0,
            iterations: 16,
        },
        EffectSpec::JuliaFractal {
            zoom: 8.0,
            angle_degrees: 360.0,
            iterations: 256,
        },
        EffectSpec::JuliaFractal {
            zoom: 2.0,
            angle_degrees: 120.0,
            iterations: 128,
        },
        EffectSpec::JuliaFractal {
            zoom: 0.0,
            angle_degrees: -45.0,
            iterations: 0,
        },
        EffectSpec::JuliaFractal {
            zoom: 100.0,
            angle_degrees: 400.0,
            iterations: 1000,
        },
        EffectSpec::JuliaFractal {
            zoom: f32::NAN,
            angle_degrees: f32::NAN,
            iterations: 64,
        },
        EffectSpec::JuliaFractal {
            zoom: f32::INFINITY,
            angle_degrees: f32::NEG_INFINITY,
            iterations: 32,
        },
    ];
    let mandelbrot_specs = [
        EffectSpec::Mandelbrot {
            zoom: 1.0,
            center_x: -0.5,
            center_y: 0.0,
        },
        EffectSpec::Mandelbrot {
            zoom: 0.1,
            center_x: 0.0,
            center_y: 0.0,
        },
        EffectSpec::Mandelbrot {
            zoom: 8.0,
            center_x: -2.5,
            center_y: 2.5,
        },
        EffectSpec::Mandelbrot {
            zoom: 0.5,
            center_x: -2.0,
            center_y: 0.0,
        },
        EffectSpec::Mandelbrot {
            zoom: 1.5,
            center_x: 1.5,
            center_y: 0.0,
        },
        EffectSpec::Mandelbrot {
            zoom: 2.0,
            center_x: 2.5,
            center_y: 0.0,
        },
        EffectSpec::Mandelbrot {
            zoom: f32::NAN,
            center_x: f32::NAN,
            center_y: f32::NAN,
        },
        EffectSpec::Mandelbrot {
            zoom: f32::INFINITY,
            center_x: f32::INFINITY,
            center_y: f32::NEG_INFINITY,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in julia_specs.iter().chain(mandelbrot_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            // FMA caveat: the GPU shader uses the RADV/ACO FMA contraction pattern.
            // On the standard sweep this is bit-exact (0 LSB); at the exact
            // `|z|^2 == 4` set boundary one escape step (2 grey levels) can flip
            // (e.g. Mandelbrot center -2, zoom 0.5, 5x5 pixel 3). Alpha stays
            // byte-identical.
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                for channel in 0..3 {
                    assert!(
                        cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel]) <= 2,
                        "{spec:?} pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                assert_eq!(
                    cpu_pixel.a, gpu_pixel.a,
                    "{spec:?} alpha at pixel {index} must be byte-identical"
                );
            }
        }
    }
    // Mandelbrot 1x1 known values.
    let one = Surface::new(1, 1, Rgba8::new(10, 20, 30, 77));
    for (center_x, center_y, expected) in [
        (-0.5f32, 0.0f32, 255u8),
        (0.0, 0.0, 255),
        (-2.0, 0.0, 255),
        (2.5, 0.0, 2),
        (1.5, 0.0, 4),
        (0.5, 0.0, 10),
    ] {
        let gpu = engine
            .apply_effect(
                &one,
                &EffectSpec::Mandelbrot {
                    zoom: 1.0,
                    center_x,
                    center_y,
                },
            )
            .expect("gpu mandelbrot reference");
        assert_eq!(
            gpu.pixels()[0],
            Rgba8::new(expected, expected, expected, 77),
            "center ({center_x},{center_y})"
        );
    }
    // Julia centre pixel is independent of zoom (z0 = 0).
    let input = Surface::new(5, 5, Rgba8::TRANSPARENT);
    let reference = engine
        .apply_effect(
            &input,
            &EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations: 64,
            },
        )
        .expect("gpu julia reference");
    let center = vpaint_core::Point::new(2, 2);
    let center_grey = reference.get(center);
    for zoom in [0.1f32, 0.5, 1.0, 2.0, 8.0] {
        let gpu = engine
            .apply_effect(
                &input,
                &EffectSpec::JuliaFractal {
                    zoom,
                    angle_degrees: 45.0,
                    iterations: 64,
                },
            )
            .expect("gpu julia zoom");
        assert_eq!(gpu.get(center), center_grey, "julia centre zoom {zoom}");
    }
    // Greyscale output, determinism.
    let gradient = gradient_surface(9, 7);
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
        let gpu = engine.apply_effect(&gradient, &spec).expect("gpu fractal");
        assert!(
            gpu.pixels()
                .iter()
                .all(|pixel| pixel.r == pixel.g && pixel.g == pixel.b)
        );
        assert_eq!(
            engine.apply_effect(&gradient, &spec).expect("gpu repeat"),
            gpu,
            "{spec:?} must be deterministic"
        );
    }
}

#[test]
fn gpu_lens_and_dents_match_cpu() {
    let Some(mut engine) = headless_engine("lens-dents") else {
        return;
    };
    let lens_specs = [
        EffectSpec::Lens { amount: 0.0 },
        EffectSpec::Lens { amount: 0.5 },
        EffectSpec::Lens { amount: 1.0 },
        EffectSpec::Lens { amount: -0.5 },
        EffectSpec::Lens { amount: -1.0 },
        EffectSpec::Lens { amount: 2.0 },
        EffectSpec::Lens { amount: -2.0 },
        EffectSpec::Lens { amount: f32::NAN },
        EffectSpec::Lens {
            amount: f32::INFINITY,
        },
        EffectSpec::Lens {
            amount: f32::NEG_INFINITY,
        },
    ];
    let dents_specs = [
        EffectSpec::Dents {
            scale: 32.0,
            depth: 0.0,
        },
        EffectSpec::Dents {
            scale: 32.0,
            depth: 4.0,
        },
        EffectSpec::Dents {
            scale: 32.0,
            depth: 8.0,
        },
        EffectSpec::Dents {
            scale: 64.0,
            depth: 4.0,
        },
        EffectSpec::Dents {
            scale: 4.0,
            depth: 32.0,
        },
        EffectSpec::Dents {
            scale: 256.0,
            depth: 1.0,
        },
        EffectSpec::Dents {
            scale: 0.0,
            depth: 100.0,
        },
        EffectSpec::Dents {
            scale: 1000.0,
            depth: -5.0,
        },
        EffectSpec::Dents {
            scale: f32::NAN,
            depth: f32::NAN,
        },
        EffectSpec::Dents {
            scale: f32::INFINITY,
            depth: f32::NEG_INFINITY,
        },
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for spec in lens_specs.iter().chain(dents_specs.iter()) {
            let gpu = engine
                .apply_effect(&surface, spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, spec);
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                // Measured bit-exact (0 LSB) for Lens and Dents.
                for channel in 0..3 {
                    assert_eq!(
                        cpu_pixel.to_array()[channel],
                        gpu_pixel.to_array()[channel],
                        "{spec:?} RGB pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                // Both sample RGBA; allow 2 LSB on alpha.
                assert!(
                    cpu_pixel.a.abs_diff(gpu_pixel.a) <= 2,
                    "{spec:?} alpha pixel {index}: GPU {} CPU {}",
                    gpu_pixel.a,
                    cpu_pixel.a
                );
            }
        }
    }
    // Lens: flat unchanged, centre/corners fixed, +1 vs -1 differ.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for amount in [-1.0f32, -0.5, 0.0, 0.5, 1.0, f32::NAN] {
        assert_eq!(
            engine
                .apply_effect(&flat, &EffectSpec::Lens { amount })
                .expect("gpu lens flat"),
            flat,
            "lens flat amount {amount}"
        );
    }
    let mut image = gradient_surface(7, 5);
    image.set(vpaint_core::Point::new(3, 2), Rgba8::new(1, 2, 3, 4));
    let positive = engine
        .apply_effect(&image, &EffectSpec::Lens { amount: 1.0 })
        .expect("gpu lens +1");
    let negative = engine
        .apply_effect(&image, &EffectSpec::Lens { amount: -1.0 })
        .expect("gpu lens -1");
    assert_ne!(positive, negative);
    for (x, y) in [(3, 2), (0, 0), (6, 0), (0, 4), (6, 4)] {
        let point = vpaint_core::Point::new(x, y);
        assert_eq!(
            positive.get(point),
            image.get(point),
            "lens +1 fixed ({x},{y})"
        );
        assert_eq!(
            negative.get(point),
            image.get(point),
            "lens -1 fixed ({x},{y})"
        );
    }
    // Dents: depth 0 identity, flat unchanged, deterministic.
    let gradient = gradient_surface(9, 7);
    for depth in [0.0f32, f32::NAN] {
        let spec = EffectSpec::Dents { scale: 32.0, depth };
        let expected = if depth == 0.0 {
            gradient.clone()
        } else {
            apply_effect(&gradient, &spec)
        };
        assert_eq!(
            engine.apply_effect(&gradient, &spec).expect("gpu dents"),
            expected,
            "dents depth {depth}"
        );
    }
    for (scale, depth) in [(4.0f32, 4.0f32), (32.0, 8.0), (256.0, 32.0)] {
        assert_eq!(
            engine
                .apply_effect(&flat, &EffectSpec::Dents { scale, depth })
                .expect("gpu dents flat"),
            flat
        );
    }
    let spec = EffectSpec::Dents {
        scale: 32.0,
        depth: 8.0,
    };
    assert_eq!(
        engine.apply_effect(&gradient, &spec).expect("gpu repeat"),
        engine.apply_effect(&gradient, &spec).expect("gpu first"),
        "dents must be deterministic"
    );
}

#[test]
fn gpu_bevel_matches_cpu() {
    let Some(mut engine) = headless_engine("bevel") else {
        return;
    };
    let angles = [
        0.0f32,
        45.0,
        90.0,
        135.0,
        180.0,
        270.0,
        360.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -45.0,
        720.0,
    ];
    let strengths = [
        0.0f32,
        0.25,
        0.5,
        1.0,
        1.5,
        2.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        100.0,
    ];
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (13, 7), (70, 5)] {
        let surface = gradient_surface(width, height);
        for angle in angles {
            for strength in strengths {
                let spec = EffectSpec::Bevel {
                    angle_degrees: angle,
                    strength,
                };
                let gpu = engine
                    .apply_effect(&surface, &spec)
                    .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
                let cpu = apply_effect(&surface, &spec);
                assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
                for (index, (cpu_pixel, gpu_pixel)) in
                    cpu.pixels().iter().zip(gpu.pixels()).enumerate()
                {
                    for channel in 0..3 {
                        assert!(
                            cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel])
                                <= 1,
                            "{spec:?} RGB pixel {index} channel {channel}: GPU {:?} CPU {:?}",
                            gpu_pixel,
                            cpu_pixel
                        );
                    }
                    assert_eq!(
                        cpu_pixel.a, gpu_pixel.a,
                        "{spec:?} alpha at pixel {index} must be byte-identical"
                    );
                }
            }
        }
    }
    // Silhouette reference rows: 6x4 RGB 100, left alpha 255, right 0.
    let mut pixels = Vec::new();
    for _y in 0..4 {
        for x in 0..6 {
            pixels.push(Rgba8::new(100, 100, 100, if x < 3 { 255 } else { 0 }));
        }
    }
    let silhouette = Surface::from_pixels(6, 4, pixels).expect("silhouette");
    for (angle, expected_at_2, expected_at_3) in
        [(0.0f32, 255u8, 255u8), (180.0, 0, 0), (90.0, 100, 100)]
    {
        let gpu = engine
            .apply_effect(
                &silhouette,
                &EffectSpec::Bevel {
                    angle_degrees: angle,
                    strength: 1.0,
                },
            )
            .expect("gpu bevel silhouette");
        assert_eq!(
            gpu.get(vpaint_core::Point::new(2, 1)).unwrap().r,
            expected_at_2,
            "angle {angle} x2"
        );
        assert_eq!(
            gpu.get(vpaint_core::Point::new(3, 1)).unwrap().r,
            expected_at_3,
            "angle {angle} x3"
        );
        // Untouched columns/alpha.
        assert_eq!(
            gpu.get(vpaint_core::Point::new(0, 1)),
            silhouette.get(vpaint_core::Point::new(0, 1))
        );
        assert_eq!(gpu.get(vpaint_core::Point::new(5, 1)).unwrap().a, 0);
    }
    // strength 0 is a byte-exact identity; flat/full alpha unchanged.
    let gradient = gradient_surface(9, 7);
    assert_eq!(
        engine
            .apply_effect(
                &gradient,
                &EffectSpec::Bevel {
                    angle_degrees: 123.0,
                    strength: 0.0
                }
            )
            .expect("gpu bevel identity"),
        gradient
    );
    let flat = Surface::new(7, 5, Rgba8::new(50, 60, 70, 255));
    for (angle, strength) in [(0.0f32, 1.0f32), (45.0, 2.0), (180.0, 0.5)] {
        assert_eq!(
            engine
                .apply_effect(
                    &flat,
                    &EffectSpec::Bevel {
                        angle_degrees: angle,
                        strength
                    }
                )
                .expect("gpu bevel flat"),
            flat
        );
    }
    // Determinism.
    let spec = EffectSpec::Bevel {
        angle_degrees: 135.0,
        strength: 1.5,
    };
    assert_eq!(
        engine.apply_effect(&gradient, &spec).expect("gpu repeat"),
        engine.apply_effect(&gradient, &spec).expect("gpu first"),
        "bevel must be deterministic"
    );
}

#[test]
fn gpu_polar_inversion_and_soften_match_cpu() {
    let Some(mut engine) = headless_engine("polar-soften") else {
        return;
    };
    for (width, height) in [(1u32, 1u32), (3, 2), (9, 7), (13, 5), (70, 5)] {
        let surface = gradient_surface(width, height);
        // PolarInversion: RGBA (alpha included) is sampled; measured 0 LSB.
        for amount in [
            0.0f32,
            0.25,
            -0.25,
            0.5,
            -0.5,
            1.0,
            -1.0,
            2.0,
            -2.0,
            4.0,
            -4.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            5.0,
            -5.0,
        ] {
            let spec = EffectSpec::PolarInversion { amount };
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
            for (index, (cpu, gpu)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate() {
                for channel in 0..3 {
                    assert!(
                        cpu.to_array()[channel].abs_diff(gpu.to_array()[channel]) <= 2,
                        "{spec:?} RGB pixel {index}: GPU {:?} CPU {:?}",
                        gpu,
                        cpu
                    );
                }
                assert!(
                    cpu.a.abs_diff(gpu.a) <= 2,
                    "{spec:?} sampled alpha at pixel {index}: GPU {} CPU {}",
                    gpu.a,
                    cpu.a
                );
            }
        }
        // Soften: same gaussian path; measured 1 LSB RGB, alpha byte-exact.
        for (amount, equivalences) in [
            (0.0f32, Vec::new()),
            (0.01, Vec::new()),
            (0.0625, Vec::new()),
            (0.1, Vec::new()),
            (0.25, vec![2.0f32]),
            (0.5, vec![4.0]),
            (0.75, vec![6.0]),
            (1.0, vec![8.0]),
            (f32::NAN, Vec::new()),
            (f32::INFINITY, Vec::new()),
            (f32::NEG_INFINITY, Vec::new()),
            (-1.0, Vec::new()),
            (2.0, Vec::new()),
        ] {
            let spec = EffectSpec::Soften { amount };
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            for (index, (cpu_pixel, gpu_pixel)) in cpu.pixels().iter().zip(gpu.pixels()).enumerate()
            {
                for channel in 0..3 {
                    assert!(
                        cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel]) <= 1,
                        "{spec:?} RGB pixel {index}: GPU {:?} CPU {:?}",
                        gpu_pixel,
                        cpu_pixel
                    );
                }
                assert_eq!(cpu_pixel.a, gpu_pixel.a, "{spec:?} alpha pixel {index}");
            }
            // Soften(amount) == gaussian_blur(amount*8) byte-exactly on the GPU.
            for radius in &equivalences {
                let blurred = engine
                    .apply_effect(&surface, &EffectSpec::GaussianBlur { radius: *radius })
                    .expect("gpu gaussian blur");
                assert_eq!(gpu, blurred, "{spec:?} != gaussian_blur({radius})");
                // GPU GaussianBlur vs CPU reference may differ by 1 LSB.
                assert_effect_parity(
                    &gpu,
                    &vpaint_core::gaussian_blur(&surface, *radius),
                    2,
                    &format!("{spec:?} gaussian_blur CPU reference"),
                );
            }
        }
    }
    // Reference values / properties.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for amount in [0.0f32, 0.5, 1.0, -1.0, 100.0, f32::NAN] {
        assert_eq!(
            engine
                .apply_effect(&flat, &EffectSpec::PolarInversion { amount })
                .expect("polar flat"),
            flat
        );
    }
    for amount in [0.0f32, 0.05, 0.5, 1.0, 100.0, f32::NAN] {
        assert_eq!(
            engine
                .apply_effect(&flat, &EffectSpec::Soften { amount })
                .expect("soften flat"),
            flat
        );
    }
    let image = gradient_surface(9, 7);
    // Polar centre is a fixed point.
    let polar = engine
        .apply_effect(&image, &EffectSpec::PolarInversion { amount: 1.0 })
        .expect("polar");
    assert_eq!(
        polar.get(vpaint_core::Point::new(4, 3)),
        image.get(vpaint_core::Point::new(4, 3))
    );
    // +1 and -1 differ; identity/clamps.
    let plus = engine
        .apply_effect(&image, &EffectSpec::PolarInversion { amount: 1.0 })
        .expect("plus");
    let minus = engine
        .apply_effect(&image, &EffectSpec::PolarInversion { amount: -1.0 })
        .expect("minus");
    assert_ne!(plus, minus);
    for (spec, expected) in [
        (EffectSpec::PolarInversion { amount: 0.0 }, image.clone()),
        (EffectSpec::Soften { amount: 0.0 }, image.clone()),
        (EffectSpec::Soften { amount: f32::NAN }, image.clone()),
        (
            EffectSpec::PolarInversion { amount: f32::NAN },
            image.clone(),
        ),
    ] {
        assert_eq!(
            engine.apply_effect(&image, &spec).expect("identity"),
            expected,
            "{spec:?}"
        );
    }
    assert_eq!(
        engine
            .apply_effect(&image, &EffectSpec::PolarInversion { amount: 100.0 })
            .expect("clamp"),
        engine
            .apply_effect(&image, &EffectSpec::PolarInversion { amount: 4.0 })
            .expect("clamp 4")
    );
    assert_eq!(
        engine
            .apply_effect(&image, &EffectSpec::Soften { amount: 100.0 })
            .expect("clamp"),
        engine
            .apply_effect(&image, &EffectSpec::Soften { amount: 1.0 })
            .expect("clamp 1")
    );
    // Determinism.
    let spec = EffectSpec::PolarInversion { amount: 0.75 };
    assert_eq!(
        engine.apply_effect(&image, &spec).expect("repeat"),
        engine.apply_effect(&image, &spec).expect("first")
    );
}

#[test]
fn gpu_reduce_noise_matches_cpu() {
    let Some(mut engine) = headless_engine("reduce-noise") else {
        return;
    };
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        let surface = gradient_surface(width, height);
        for radius in [0u32, 1, 2, 3, 4, 5, 6, 100] {
            for strength in [
                0.0f32,
                0.1,
                0.25,
                0.5,
                0.75,
                1.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                -1.0,
                2.0,
            ] {
                let spec = EffectSpec::ReduceNoise { radius, strength };
                let gpu = engine
                    .apply_effect(&surface, &spec)
                    .unwrap_or_else(|error| panic!("{width}x{height} {spec:?}: {error}"));
                let cpu = apply_effect(&surface, &spec);
                assert_eq!(gpu.size(), cpu.size(), "{spec:?} size");
                for (index, (cpu_pixel, gpu_pixel)) in
                    cpu.pixels().iter().zip(gpu.pixels()).enumerate()
                {
                    for channel in 0..3 {
                        assert!(
                            cpu_pixel.to_array()[channel].abs_diff(gpu_pixel.to_array()[channel])
                                <= 1,
                            "{spec:?} RGB pixel {index}: GPU {:?} CPU {:?}",
                            gpu_pixel,
                            cpu_pixel
                        );
                    }
                    assert_eq!(
                        cpu_pixel.a, gpu_pixel.a,
                        "{spec:?} alpha at pixel {index} must be byte-identical"
                    );
                }
            }
        }
    }
    // 9x9 flat RGB 100 with centre (4,4)=200 -> 117/113/106.
    let mut pixels = vec![Rgba8::new(100, 100, 100, 255); 81];
    pixels[4 * 9 + 4] = Rgba8::new(200, 200, 200, 255);
    let image = Surface::from_pixels(9, 9, pixels).expect("image");
    for (radius, strength, expected) in [(1u32, 1.0f32, 117u8), (1, 0.5, 113), (2, 1.0, 106)] {
        let gpu = engine
            .apply_effect(&image, &EffectSpec::ReduceNoise { radius, strength })
            .expect("gpu reduce noise");
        let value = gpu.get(vpaint_core::Point::new(4, 4)).unwrap().r;
        assert!(
            (value as i32 - expected as i32).abs() <= 1,
            "r{radius}/s{strength}: {value} vs {expected}"
        );
    }
    // Black/white edge: strength 1 preserves white, 0.5 ~204.
    let mut edge_pixels = Vec::new();
    for _y in 0..9 {
        for x in 0..9 {
            let value = if x < 4 { 0 } else { 255 };
            edge_pixels.push(Rgba8::new(value, value, value, 255));
        }
    }
    let edge = Surface::from_pixels(9, 9, edge_pixels).expect("edge");
    let preserved = engine
        .apply_effect(
            &edge,
            &EffectSpec::ReduceNoise {
                radius: 1,
                strength: 1.0,
            },
        )
        .expect("preserved");
    assert_eq!(preserved.get(vpaint_core::Point::new(4, 4)).unwrap().r, 255);
    assert_eq!(preserved.get(vpaint_core::Point::new(8, 4)).unwrap().r, 255);
    let mixed = engine
        .apply_effect(
            &edge,
            &EffectSpec::ReduceNoise {
                radius: 1,
                strength: 0.5,
            },
        )
        .expect("mixed");
    let mixed_edge = mixed.get(vpaint_core::Point::new(4, 4)).unwrap().r as i32;
    assert!((mixed_edge - 204).abs() <= 2, "{mixed_edge}");
    // Flat stays byte-exact; strength<=0 identity; clamps.
    let flat = Surface::new(9, 9, Rgba8::new(100, 100, 100, 255));
    for (radius, strength) in [(0u32, 1.0f32), (5, 0.5), (100, 1.0), (2, 0.0), (2, -1.0)] {
        assert_eq!(
            engine
                .apply_effect(&flat, &EffectSpec::ReduceNoise { radius, strength })
                .expect("flat"),
            flat,
            "flat r{radius} s{strength}"
        );
    }
    let identity = gradient_surface(9, 7);
    assert_eq!(
        engine
            .apply_effect(
                &identity,
                &EffectSpec::ReduceNoise {
                    radius: 2,
                    strength: 0.0
                }
            )
            .expect("identity"),
        identity
    );
    assert_eq!(
        engine
            .apply_effect(
                &identity,
                &EffectSpec::ReduceNoise {
                    radius: 2,
                    strength: -1.0
                }
            )
            .expect("identity -1"),
        identity
    );
    // Determinism.
    let spec = EffectSpec::ReduceNoise {
        radius: 3,
        strength: 0.75,
    };
    assert_eq!(
        engine.apply_effect(&identity, &spec).expect("repeat"),
        engine.apply_effect(&identity, &spec).expect("first")
    );
}

#[test]
fn gpu_effect_preserves_alpha_and_does_not_touch_the_input() {
    let Some(mut engine) = headless_engine("effects") else {
        return;
    };
    let mut surface = Surface::transparent(16, 4);
    for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 17) as u8,
        );
    }
    let before = surface.clone();

    for spec in effect_specs() {
        let gpu = engine.apply_effect(&surface, &spec).expect("gpu effect");
        for (index, (source, result)) in surface.pixels().iter().zip(gpu.pixels()).enumerate() {
            if spec == EffectSpec::InvertAlpha {
                // InvertAlpha intentionally flips alpha: 255 - a, RGB untouched.
                assert_eq!(
                    result.a,
                    255 - source.a,
                    "{spec:?}: alpha must be 255 - source alpha"
                );
                assert_eq!(
                    (result.r, result.g, result.b),
                    (source.r, source.g, source.b),
                    "{spec:?}: RGB must stay unchanged"
                );
            } else if matches!(
                spec,
                EffectSpec::DropShadow { .. } | EffectSpec::Outline { .. }
            ) {
                // DropShadow/Outline compose behind the source, so alpha may
                // change; it must match the CPU reference exactly in alpha.
                let cpu = apply_effect(&surface, &spec);
                assert_eq!(
                    result.a,
                    cpu.pixels()[index].a,
                    "{spec:?}: GPU alpha must match CPU at pixel {index}"
                );
            } else if matches!(
                spec,
                EffectSpec::RadialBlur { .. }
                    | EffectSpec::ZoomBlur { .. }
                    | EffectSpec::Bulge { .. }
                    | EffectSpec::Twist { .. }
                    | EffectSpec::FragmentBlur { .. }
                    | EffectSpec::Tile { .. }
                    | EffectSpec::Lens { .. }
                    | EffectSpec::Dents { .. }
                    | EffectSpec::PolarInversion { .. }
            ) {
                // Radial/Zoom average RGBA over 16 samples; Bulge/Twist sample RGBA
                // from other positions. Alpha may change/differ by up to 2 LSB.
                let cpu = apply_effect(&surface, &spec);
                assert!(
                    result.a.abs_diff(cpu.pixels()[index].a) <= 2,
                    "{spec:?}: GPU alpha at pixel {index} differs by more than 2 LSB"
                );
            } else {
                assert_eq!(source.a, result.a, "{spec:?}: alpha must be byte-identical");
            }
        }
    }
    assert_eq!(surface, before, "the immutable input must not change");
}

#[test]
fn gpu_effect_rejects_invalid_sizes_and_the_engine_stays_usable() {
    let Some(mut engine) = headless_engine("effects") else {
        return;
    };

    let invalid = [
        Surface::transparent(0, 0),
        Surface::transparent(0, 5),
        Surface::transparent(5, 0),
        Surface::new(70_000, 1, Rgba8::WHITE),
    ];
    for surface in invalid {
        let error = engine
            .apply_effect(&surface, &EffectSpec::Invert)
            .expect_err("invalid sizes must be rejected");
        assert!(
            matches!(error, GpuError::InvalidSize { .. }),
            "{}x{}: unexpected error {error:?}",
            surface.width(),
            surface.height()
        );
    }

    // The engine must remain usable after rejected calls.
    let surface = gradient_surface(2, 2);
    let gpu = engine
        .apply_effect(&surface, &EffectSpec::Invert)
        .expect("engine usable");
    let cpu = apply_effect(&surface, &EffectSpec::Invert);
    assert_effect_parity(&gpu, &cpu, 2, "after rejected sizes");
}

#[test]
fn gpu_masked_effect_matches_the_cpu_pipeline() {
    let Some(mut engine) = headless_engine("effects") else {
        return;
    };
    let surface = gradient_surface(10, 8);
    let selection = Selection::ellipse(10, 8, Rect::new(1, 1, 8, 6));

    for spec in [
        EffectSpec::Invert,
        EffectSpec::Sepia,
        EffectSpec::Grayscale,
        EffectSpec::BrightnessContrast {
            brightness: 0.3,
            contrast: 0.4,
        },
        EffectSpec::Levels {
            black: 0.25,
            white: 0.75,
            gamma: 1.8,
        },
        EffectSpec::Posterize { levels: 5 },
        EffectSpec::Pixelate { size: 3 },
        EffectSpec::Threshold { level: 0.5 },
        EffectSpec::Noise {
            amount: 0.5,
            monochrome: true,
        },
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Emboss { amount: 1.0 },
        EffectSpec::Curves {
            points: [0, 32, 128, 224, 255],
        },
        EffectSpec::Glow {
            radius: 3.0,
            intensity: 1.0,
        },
        EffectSpec::OilPaint { brush_size: 3 },
        EffectSpec::MotionBlur {
            distance: 3.0,
            angle: 30.0,
        },
        EffectSpec::PencilSketch { strength: 1.5 },
        EffectSpec::HueSaturation {
            hue: 90.0,
            saturation: 0.5,
            lightness: 0.0,
        },
    ] {
        let gpu_effected = engine.apply_effect(&surface, &spec).expect("gpu effect");
        let cpu_effected = apply_effect(&surface, &spec);

        // Editor path: effect result is masked with the current selection.
        let gpu_masked = apply_masked(&surface, &gpu_effected, Some(&selection));
        let cpu_masked = apply_masked(&surface, &cpu_effected, Some(&selection));
        assert_effect_parity(&gpu_masked, &cpu_masked, 3, &format!("{spec:?} masked"));

        // Without a selection the effect replaces every pixel.
        let gpu_full = apply_masked(&surface, &gpu_effected, None);
        assert_effect_parity(&gpu_full, &cpu_effected, 2, &format!("{spec:?} unmasked"));
    }
}

#[test]
fn gpu_identity_brightness_contrast_is_a_no_op() {
    let Some(mut engine) = headless_engine("effects") else {
        return;
    };
    let surface = gradient_surface(6, 5);
    let gpu = engine
        .apply_effect(
            &surface,
            &EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0,
            },
        )
        .expect("identity effect");
    assert_effect_parity(&gpu, &surface, 2, "identity BrightnessContrast");
}

fn cube_spec(lut: vpaint_core::cube_lut::ParsedCubeLut, strength: f32) -> EffectSpec {
    EffectSpec::CubeLut {
        size: lut.size,
        table: lut.table,
        domain_min: lut.domain_min,
        domain_max: lut.domain_max,
        strength,
    }
}

#[test]
fn gpu_cube_lut_matches_cpu_for_identity_shift_domain_strength_and_mask() {
    let Some(mut engine) = headless_engine("cube-lut") else {
        return;
    };
    let surface = gradient_surface(8, 6);
    let identity = cube_spec(identity_cube_lut(4), 1.0);
    let gpu = engine
        .apply_effect(&surface, &identity)
        .expect("identity lut");
    assert_effect_parity(&gpu, &apply_effect(&surface, &identity), 0, "identity cube");

    let mut inverse = identity_cube_lut(2);
    for color in &mut inverse.table[..8] {
        *color = Rgba8::opaque(255 - color.r, 255 - color.g, 255 - color.b);
    }
    let shifted = cube_spec(inverse, 1.0);
    let gpu = engine
        .apply_effect(&surface, &shifted)
        .expect("inverse lut");
    assert_effect_parity(&gpu, &apply_effect(&surface, &shifted), 0, "inverse cube");
    for (before, after) in surface.pixels().iter().zip(gpu.pixels()) {
        assert_eq!(before.a, after.a, "cube lut must keep alpha");
    }

    let mut domain = identity_cube_lut(3);
    domain.domain_min = [0.25, 0.0, 0.1];
    domain.domain_max = [0.75, 1.0, 0.9];
    let domain_spec = cube_spec(domain, 1.0);
    let gpu = engine
        .apply_effect(&surface, &domain_spec)
        .expect("domain lut");
    assert_effect_parity(
        &gpu,
        &apply_effect(&surface, &domain_spec),
        0,
        "domain cube",
    );

    let half = cube_spec(inverse, 0.35);
    let gpu = engine.apply_effect(&surface, &half).expect("strength lut");
    assert_effect_parity(&gpu, &apply_effect(&surface, &half), 0, "strength cube");

    let zero = cube_spec(inverse, 0.0);
    let gpu = engine.apply_effect(&surface, &zero).expect("zero strength");
    assert_eq!(gpu, surface, "zero strength is identity");

    let selection = Selection::rectangle(surface.width(), surface.height(), Rect::new(1, 1, 3, 2));
    let gpu_effect = engine
        .apply_effect(&surface, &shifted)
        .expect("masked source");
    let gpu_masked = apply_masked(&surface, &gpu_effect, Some(&selection));
    let cpu_masked = apply_masked(
        &surface,
        &apply_effect(&surface, &shifted),
        Some(&selection),
    );
    assert_effect_parity(&gpu_masked, &cpu_masked, 0, "masked cube");

    let mut other = inverse;
    other.table[0] = Rgba8::opaque(1, 2, 3);
    let first = engine
        .apply_effect(&surface, &cube_spec(inverse, 1.0))
        .expect("first");
    let second = engine
        .apply_effect(&surface, &cube_spec(other, 1.0))
        .expect("second");
    assert_ne!(
        first, second,
        "a changed LUT must not reuse the previous GPU table"
    );
}

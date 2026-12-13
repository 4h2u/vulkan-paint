//! GPU-vs-CPU parity for the separable Gaussian blur (`EffectSpec::GaussianBlur`)
//! on a real Vulkan adapter without a display.
//!
//! `GpuEngine::apply_effect` runs a two-pass separable blur shader; this QA test
//! compares the read-back against the CPU reference `vpaint_core::apply_effect`
//! for several radii and surface sizes (including 256-byte readback-row padding
//! boundaries) and checks alpha/exact-input invariants. Without a usable Vulkan
//! adapter the tests print the reason and return early (skip).

mod common;

use common::gpu::{assert_effect_parity, gradient_surface, headless_engine};
use vpaint_core::{EffectSpec, Point, Rect, Rgba8, Selection, Surface, apply_effect, apply_masked};
use vpaint_gpu::GpuError;

/// Radii below/at/above the integer-kernel rounding boundaries and large values.
const TEST_RADII: [f32; 9] = [0.0, 0.4, 0.5, 1.0, 2.0, 2.5, 5.0, 12.0, 64.0];

fn blur_spec(radius: f32) -> EffectSpec {
    EffectSpec::GaussianBlur { radius }
}

#[test]
fn gpu_blur_matches_cpu_for_radii_and_sizes() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    // 70 px width exercises the padded readback row (280 bytes -> 512 aligned).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (9, 9), (70, 5)] {
        let surface = gradient_surface(width, height);
        for radius in TEST_RADII {
            let spec = blur_spec(radius);
            let gpu = engine
                .apply_effect(&surface, &spec)
                .unwrap_or_else(|error| panic!("{width}x{height} radius {radius}: {error}"));
            let cpu = apply_effect(&surface, &spec);
            // gpu-dev measured max. 1 LSB; allow 2 for normalized-unorm rounding.
            assert_effect_parity(&gpu, &cpu, 2, &format!("{width}x{height} blur {radius}"));
        }
    }
}

#[test]
fn gpu_blur_identity_radius_keeps_the_input() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    let surface = gradient_surface(11, 6);
    for radius in [0.0f32, -3.0, f32::NAN] {
        let gpu = engine
            .apply_effect(&surface, &blur_spec(radius))
            .expect("identity blur");
        assert_effect_parity(&gpu, &surface, 2, &format!("identity blur radius {radius}"));
    }
}

#[test]
fn gpu_blur_of_a_uniform_surface_has_no_border_darkening() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    // Edge-repeat clamping: a uniform colour must stay uniform up to the border.
    let color = Rgba8::opaque(37, 101, 203);
    let surface = Surface::new(16, 12, color);
    for radius in [1.0f32, 3.0, 5.0, 12.0] {
        let gpu = engine
            .apply_effect(&surface, &blur_spec(radius))
            .unwrap_or_else(|error| panic!("uniform blur radius {radius}: {error}"));
        for point in [
            Point::new(0, 0),
            Point::new(15, 0),
            Point::new(0, 11),
            Point::new(8, 6),
            Point::new(15, 11),
        ] {
            let result = gpu.get(point).expect("pixel");
            assert_eq!(result.a, color.a, "radius {radius} at {point:?}");
            for (actual, expected) in [
                (result.r, color.r),
                (result.g, color.g),
                (result.b, color.b),
            ] {
                let difference = i32::from(actual).abs_diff(i32::from(expected));
                assert!(
                    difference <= 2,
                    "radius {radius}: border pixel {point:?} darkened \
                     ({actual} vs {expected})"
                );
            }
        }
    }
}

#[test]
fn gpu_blur_corner_impulse_uses_edge_repeat_like_the_cpu() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    let mut surface = Surface::new(9, 9, Rgba8::BLACK);
    surface.set(Point::new(0, 0), Rgba8::WHITE);
    for radius in [1.0f32, 2.0, 5.0] {
        let spec = blur_spec(radius);
        let gpu = engine.apply_effect(&surface, &spec).expect("gpu blur");
        let cpu = apply_effect(&surface, &spec);
        assert_effect_parity(&gpu, &cpu, 2, &format!("corner impulse blur {radius}"));
        // Symmetry of the clamped corner spread is preserved.
        assert_eq!(
            gpu.get(Point::new(1, 0)).expect("pixel"),
            gpu.get(Point::new(0, 1)).expect("pixel"),
            "radius {radius}: corner edge repeat must stay symmetric"
        );
    }
}

#[test]
fn gpu_blur_handles_large_radii_on_tiny_surfaces() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    let surface = gradient_surface(2, 1);
    for radius in [12.0f32, 64.0, 100.0] {
        let spec = blur_spec(radius);
        let gpu = engine
            .apply_effect(&surface, &spec)
            .unwrap_or_else(|error| panic!("tiny surface radius {radius}: {error}"));
        let cpu = apply_effect(&surface, &spec);
        assert_effect_parity(&gpu, &cpu, 2, &format!("2x1 blur {radius}"));
    }
}

#[test]
fn gpu_blur_rejects_invalid_sizes_and_the_engine_stays_usable() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    for surface in [
        Surface::transparent(0, 0),
        Surface::transparent(0, 5),
        Surface::transparent(5, 0),
        Surface::new(70_000, 1, Rgba8::WHITE),
    ] {
        let error = engine
            .apply_effect(&surface, &blur_spec(3.0))
            .expect_err("invalid sizes must be rejected");
        assert!(
            matches!(error, GpuError::InvalidSize { .. }),
            "{}x{}: unexpected error {error:?}",
            surface.width(),
            surface.height()
        );
    }

    // The engine remains usable after rejected calls.
    let surface = gradient_surface(4, 3);
    let gpu = engine
        .apply_effect(&surface, &blur_spec(2.0))
        .expect("engine usable after rejected sizes");
    let cpu = apply_effect(&surface, &blur_spec(2.0));
    assert_effect_parity(&gpu, &cpu, 2, "after rejected blur sizes");
}

#[test]
fn gpu_masked_blur_matches_the_cpu_pipeline() {
    let Some(mut engine) = headless_engine("blur") else {
        return;
    };
    let surface = gradient_surface(12, 10);
    let selection = Selection::ellipse(12, 10, Rect::new(1, 1, 10, 8));
    for radius in [1.0f32, 3.0, 5.0] {
        let spec = blur_spec(radius);
        let gpu_blurred = engine.apply_effect(&surface, &spec).expect("gpu blur");
        let cpu_blurred = apply_effect(&surface, &spec);

        // Editor path: the blurred result is masked with the current selection.
        let gpu_masked = apply_masked(&surface, &gpu_blurred, Some(&selection));
        let cpu_masked = apply_masked(&surface, &cpu_blurred, Some(&selection));
        // 3 LSB: 2 from the GPU blur + 1 from the coverage lerp rounding.
        assert_effect_parity(
            &gpu_masked,
            &cpu_masked,
            3,
            &format!("masked blur {radius}"),
        );
    }
}

//! Cross-crate contract tests underpinning the effect preview.
//!
//! The preview helpers themselves (`preview_dimensions`, `resample_selection`,
//! `build_preview`, `EffectPreview` cache) live in the `vpaint-app` bin crate
//! and are verified headlessly by `cargo test -p vpaint-app preview`. Their
//! contract is defined purely in terms of `vpaint-core`, so this file pins the
//! core half of it: the CPU effect pipeline on a bilinearly downscaled surface,
//! masked composition at preview size and panic-free handling of empty/tiny
//! surfaces.

use vpaint_core::{
    EffectSpec, Point, Rect, ResampleFilter, Rgba8, Selection, Surface, apply_effect, apply_masked,
};

fn pattern_surface(width: u32, height: u32) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31),
                    (y as u8).wrapping_mul(47),
                    ((x + y) as u8).wrapping_mul(19),
                    ((x * 23 + y * 41) % 256) as u8,
                ),
            );
        }
    }
    surface
}

/// Max preview edge used by the app (`MAX_PREVIEW_SIZE`).
const MAX_PREVIEW_SIZE: u32 = 256;

/// Downscale target: longest edge <= 256, aspect preserved, min 1 px (the
/// documented `preview_dimensions` behaviour, re-implemented here as the
/// contract the core pipeline receives).
fn preview_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let longest = width.max(height);
    if longest <= MAX_PREVIEW_SIZE {
        return (width, height);
    }
    let scale = f64::from(MAX_PREVIEW_SIZE) / f64::from(longest);
    let scaled_width = (f64::from(width) * scale).round().max(1.0) as u32;
    let scaled_height = (f64::from(height) * scale).round().max(1.0) as u32;
    (scaled_width.max(1), scaled_height.max(1))
}

#[test]
fn preview_dimensions_contract_keeps_aspect_ratio_and_caps_at_256() {
    // Small images stay untouched; large images fit into 256 px on the long edge.
    assert_eq!(preview_dimensions(100, 50), (100, 50));
    assert_eq!(preview_dimensions(256, 256), (256, 256));
    assert_eq!(preview_dimensions(1024, 512), (256, 128));
    assert_eq!(preview_dimensions(512, 1024), (128, 256));
    assert_eq!(preview_dimensions(16384, 1), (256, 1));
    assert_eq!(preview_dimensions(0, 0), (0, 0));
    assert_eq!(preview_dimensions(0, 10), (0, 0));

    // The resulting core surfaces keep the documented preview size and remain
    // non-empty for non-empty inputs.
    for (width, height) in [(1024u32, 512u32), (512, 1024), (16384, 1), (100, 50)] {
        let base = pattern_surface(4, 2);
        let (preview_width, preview_height) = preview_dimensions(width, height);
        let small = base.resampled(preview_width, preview_height, ResampleFilter::Bilinear);
        assert_eq!(
            small.size(),
            vpaint_core::Size::new(preview_width, preview_height)
        );
        assert!(!small.pixels().is_empty());
    }
}

#[test]
fn cpu_effect_on_downscaled_surface_is_deterministic_for_every_spec() {
    // The preview applies the CPU effect to the bilinearly downscaled base at
    // preview size; that pipeline must be deterministic and size-stable.
    let base = pattern_surface(512, 256);
    let (preview_width, preview_height) = preview_dimensions(512, 256);
    assert_eq!((preview_width, preview_height), (256, 128));
    let small = base.resampled(preview_width, preview_height, ResampleFilter::Bilinear);

    for spec in EffectSpec::ALL {
        let first = apply_effect(&small, &spec);
        let second = apply_effect(&small, &spec);
        assert_eq!(
            first, second,
            "{spec:?}: preview pipeline must be deterministic"
        );
        assert_eq!(first.size(), small.size());
        // Alpha-only effects preserve coverage; all effects keep the preview size.
        assert_eq!(first.size(), small.size());
    }
}

#[test]
fn masked_preview_contract_only_changes_selected_pixels() {
    // The app masks the effected preview with the (resampled) selection. At the
    // core level that is `apply_masked(small, effected, selection_at_preview_size)`.
    let base = pattern_surface(400, 100);
    let (preview_width, preview_height) = preview_dimensions(400, 100);
    assert_eq!((preview_width, preview_height), (256, 64));
    let small = base.resampled(preview_width, preview_height, ResampleFilter::Bilinear);
    let effected = apply_effect(&small, &EffectSpec::Invert);

    // Selection built directly at preview size (as the app's box-resampled mask).
    let selection = Selection::rectangle(
        preview_width,
        preview_height,
        Rect::new(0, 0, preview_width / 2, preview_height),
    );
    let masked = apply_masked(&small, &effected, Some(&selection));

    // Left half effected, right half untouched, all pixels in preview bounds.
    assert_eq!(masked.get(Point::new(4, 4)), effected.get(Point::new(4, 4)));
    assert_eq!(
        masked.get(Point::new(preview_width as i32 - 5, 4)),
        small.get(Point::new(preview_width as i32 - 5, 4))
    );
    assert_eq!(masked.size(), small.size());

    // Without a selection the effect applies to the whole preview.
    let full = apply_masked(&small, &effected, None);
    assert_eq!(full, effected);

    // An empty selection keeps the original preview.
    let empty = apply_masked(
        &small,
        &effected,
        Some(&Selection::empty(preview_width, preview_height)),
    );
    assert_eq!(empty, small);
}

#[test]
fn zero_and_tiny_preview_inputs_are_panic_free() {
    // 0-sized bases never reach the CPU pipeline in the app (`build_preview`
    // returns None), but the pieces must stay panic-free.
    for (width, height) in [(0u32, 0u32), (0, 10), (10, 0)] {
        let empty = Surface::new(width, height, Rgba8::BLACK);
        let resampled = empty.resampled(
            preview_dimensions(width, height).0,
            preview_dimensions(width, height).1,
            ResampleFilter::Bilinear,
        );
        assert!(resampled.pixels().is_empty());
        let effected = apply_effect(&empty, &EffectSpec::Invert);
        assert!(effected.pixels().is_empty());
        assert!(apply_masked(&empty, &effected, None).pixels().is_empty());
    }

    // 1px preview edge: downscaling a huge flat image to the 256-cap yields a
    // valid small surface and the effect still works.
    let huge = Surface::new(16384, 1, Rgba8::WHITE);
    let (preview_width, preview_height) = preview_dimensions(16384, 1);
    assert_eq!((preview_width, preview_height), (256, 1));
    let small = huge.resampled(preview_width, preview_height, ResampleFilter::Bilinear);
    assert_eq!(small.size(), vpaint_core::Size::new(256, 1));
    let effected = apply_effect(&small, &EffectSpec::Grayscale);
    assert_eq!(effected.size(), small.size());
    assert!(effected.pixels().iter().all(|pixel| pixel.a == 255));

    // Fully transparent 1x1 preview stays deterministic.
    let tiny = Surface::transparent(1, 1);
    for spec in [
        EffectSpec::Invert,
        EffectSpec::Threshold { level: 0.5 },
        EffectSpec::Pixelate { size: 2 },
    ] {
        let effected = apply_effect(&tiny, &spec);
        assert_eq!(effected.size(), tiny.size());
        assert_eq!(apply_effect(&tiny, &spec), effected);
    }
}

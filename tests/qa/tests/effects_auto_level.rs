//! CPU reference tests for `AutoLevel` (`task-187`, mode id 23).
//!
//! Per-RGB-channel stretch to the full range: `c' = clamp((c - min)/(max - min))`
//! with minima/maxima from `auto_level_channel_stats` (normalized, R/G/B order,
//! `(min, max)`). A channel whose 8-bit span is below `AUTO_LEVEL_MIN_SPAN`
//! (`1/255`) stays unchanged — the comparison happens in 8-bit units, so a
//! one-step span (100/101) **is** stretched to 0/255. Alpha is byte-identical.
//! Auto Level has no parameters and is never a parameter-level identity (a flat
//! image is a data-dependent no-op).

mod common;

use vpaint_core::{
    AUTO_LEVEL_MIN_SPAN, EffectSpec, Point, Rgba8, Surface, apply_effect, auto_level,
    auto_level_channel_stats,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn surface_of(pixels: &[Rgba8]) -> Surface {
    let width = pixels.len() as u32;
    let mut surface = Surface::transparent(width, 1);
    for (index, pixel) in pixels.iter().enumerate() {
        surface.set(Point::new(index as i32, 0), *pixel);
    }
    surface
}

fn pixel_at(surface: &Surface, index: i32) -> Rgba8 {
    surface.get(Point::new(index, 0)).expect("pixel")
}

// ---------------------------------------------------------------------------
// Channel statistics
// ---------------------------------------------------------------------------

#[test]
fn channel_stats_reflect_min_and_max_per_channel_in_rgb_order() {
    // R: 10..200, G: 0..255, B: flat 50.
    let surface = surface_of(&[
        pixel(10, 0, 50, 0),
        pixel(100, 128, 50, 128),
        pixel(200, 255, 50, 255),
    ]);
    let stats = auto_level_channel_stats(&surface);
    assert_eq!(stats.len(), 3, "R, G, B");
    for (channel, (min, max)) in stats.iter().enumerate() {
        let (expected_min, expected_max) = match channel {
            0 => (10u8, 200u8),
            1 => (0, 255),
            _ => (50, 50),
        };
        assert!(
            (*min - f32::from(expected_min) / 255.0).abs() < 1e-6,
            "min {channel}"
        );
        assert!(
            (*max - f32::from(expected_max) / 255.0).abs() < 1e-6,
            "max {channel}"
        );
        assert!(*min <= *max);
    }
    // Alpha is ignored by the statistics.
    let opaque = surface_of(&[pixel(10, 20, 30, 255), pixel(40, 50, 60, 255)]);
    let transparent = surface_of(&[pixel(10, 20, 30, 0), pixel(40, 50, 60, 0)]);
    assert_eq!(
        auto_level_channel_stats(&opaque),
        auto_level_channel_stats(&transparent)
    );
    // Empty surfaces report the neutral full range (nothing to stretch).
    for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(auto_level_channel_stats(&empty), [(0.0, 1.0); 3]);
        assert_eq!(auto_level(&empty).size(), empty.size());
    }
    assert_eq!(AUTO_LEVEL_MIN_SPAN, 1.0 / 255.0);
}

// ---------------------------------------------------------------------------
// Stretch reference values
// ---------------------------------------------------------------------------

#[test]
fn auto_level_matches_the_documented_reference_pixels() {
    let surface = surface_of(&[
        pixel(10, 0, 50, 255),
        pixel(100, 128, 50, 255),
        pixel(200, 255, 50, 255),
    ]);
    let out = auto_level(&surface);
    // R spans 10..200 -> (100-10)/190*255 = 120.8 -> 121; G unchanged span is
    // 0..255 so 128 stays; B is flat (50) and is copied unchanged.
    assert_eq!(pixel_at(&out, 0), pixel(0, 0, 50, 255));
    assert_eq!(pixel_at(&out, 1), pixel(121, 128, 50, 255));
    assert_eq!(pixel_at(&out, 2), pixel(255, 255, 50, 255));
    // Alpha is byte-identical for every alpha value.
    let alpha_surface = surface_of(&[
        pixel(10, 0, 50, 0),
        pixel(100, 128, 50, 64),
        pixel(200, 255, 50, 255),
    ]);
    let out = auto_level(&alpha_surface);
    let alphas: Vec<u8> = out.pixels().iter().map(|pixel| pixel.a).collect();
    assert_eq!(alphas, vec![0, 64, 255]);
}

#[test]
fn grayscale_wedge_stretches_and_flat_images_stay_unchanged() {
    // Grey wedge 100/150/200 (identical RGB) -> 0/128/255.
    let grey = |level: u8| pixel(level, level, level, 255);
    let wedge = surface_of(&[grey(100), grey(150), grey(200)]);
    let out = auto_level(&wedge);
    assert_eq!(pixel_at(&out, 0), grey(0));
    assert_eq!(pixel_at(&out, 1), grey(128));
    assert_eq!(pixel_at(&out, 2), grey(255));

    // A flat image keeps every channel unchanged (span < 1 step).
    let flat = surface_of(&[pixel(40, 80, 120, 255), pixel(40, 80, 120, 0)]);
    assert_eq!(auto_level(&flat), flat);
    // A single-pixel image is flat by definition.
    let single = surface_of(&[pixel(17, 34, 51, 128)]);
    assert_eq!(auto_level(&single), single);
}

#[test]
fn one_step_span_is_stretched_instead_of_skipped() {
    // 8-bit span of 1 step must be stretched (f32/255 ULP trap).
    let surface = surface_of(&[pixel(100, 100, 100, 255), pixel(101, 101, 101, 255)]);
    let out = auto_level(&surface);
    assert_eq!(pixel_at(&out, 0), pixel(0, 0, 0, 255));
    assert_eq!(pixel_at(&out, 1), pixel(255, 255, 255, 255));

    // Independent per channel: R spans 100..101, G flat at 50, B spans 0..10.
    let mixed = surface_of(&[pixel(100, 50, 0, 255), pixel(101, 50, 10, 255)]);
    let out = auto_level(&mixed);
    assert_eq!(pixel_at(&out, 0), pixel(0, 50, 0, 255));
    assert_eq!(pixel_at(&out, 1), pixel(255, 50, 255, 255));
}

// ---------------------------------------------------------------------------
// Dispatch / metadata
// ---------------------------------------------------------------------------

#[test]
fn auto_level_dispatches_alpha_is_preserved_and_it_is_not_an_identity() {
    let input = surface_of(&[
        pixel(10, 0, 50, 0),
        pixel(100, 128, 50, 1),
        pixel(200, 255, 50, 128),
        pixel(150, 64, 50, 255),
    ]);
    let before = input.clone();
    let out = apply_effect(&input, &EffectSpec::AutoLevel);
    assert_eq!(out, auto_level(&input));
    assert_eq!(out.size(), input.size());
    assert_eq!(input, before, "apply_effect must not mutate its input");
    for (index, (source, result)) in input.pixels().iter().zip(out.pixels()).enumerate() {
        assert_eq!(source.a, result.a, "alpha at pixel {index}");
    }
    // No parameters: never a parameter-level identity (flat images are a
    // data-dependent no-op, not an identity rule).
    assert!(!EffectSpec::AutoLevel.is_identity());
    assert_eq!(EffectSpec::AutoLevel.mode_id(), 23);
    assert_eq!(EffectSpec::from_mode_id(23), Some(EffectSpec::AutoLevel));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(EffectSpec::AutoLevel.label(), "Auto Level");
    // Serde schema name and roundtrip.
    assert_eq!(
        serde_json::to_string(&EffectSpec::AutoLevel).unwrap(),
        "\"auto_level\""
    );
    let back: EffectSpec = serde_json::from_str("\"auto_level\"").unwrap();
    assert_eq!(back, EffectSpec::AutoLevel);
}

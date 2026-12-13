//! Cross-crate tests: the Glow effect (`EffectSpec::Glow`).
//!
//! Glow = Gaussian-blurred RGB values, scaled by `intensity` and screen-blended
//! over the original: `c' = clamp(1 - (1 - c) * (1 - clamp(blur * intensity)),
//! 0, 1)`; alpha is copied byte-identically. The tests verify the documented
//! formula against an independent screen-composition reference, the literal
//! flat-grey reference values, identity/sanitizing/alpha behavior, masking and
//! Undo. GPU parity lives in `effects_gpu.rs`.

use vpaint_core::{
    Document, EffectSpec, GLOW_INTENSITY_MAX, GLOW_RADIUS_DEFAULT, History, Point, Rect, Rgba8,
    Selection, Surface, apply_effect, apply_effect_pixel, apply_masked, gaussian_blur, glow,
    sanitize_gaussian_radius, sanitize_glow_intensity,
};

fn pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8,
                ),
            );
        }
    }
    surface
}

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

/// Independent reference implementation of the documented Glow composition:
/// blur the RGB channels with the core Gaussian, scale by intensity, screen-blend.
fn reference_glow(input: &Surface, radius: f32, intensity: f32) -> Surface {
    let radius = sanitize_gaussian_radius(radius);
    let intensity = sanitize_glow_intensity(intensity);
    let mut out = input.clone();
    if radius <= 0.0 || intensity <= 0.0 || input.is_empty() {
        return out;
    }
    let blurred = gaussian_blur(input, radius);
    for (index, source) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = source.to_f32();
        let [br, bg, bb, _] = blurred.pixels()[index].to_f32();
        let screen = |channel: f32, blur_channel: f32| {
            let s = (blur_channel * intensity).clamp(0.0, 1.0);
            unorm((1.0 - (1.0 - channel) * (1.0 - s)).clamp(0.0, 1.0))
        };
        out.pixels_mut()[index] = Rgba8::new(screen(r, br), screen(g, bg), screen(b, bb), source.a);
    }
    out
}

fn glow_spec(radius: f32, intensity: f32) -> EffectSpec {
    EffectSpec::Glow { radius, intensity }
}

// ---------------------------------------------------------------------------
// Formula parity
// ---------------------------------------------------------------------------

#[test]
fn glow_matches_the_independent_blur_screen_reference() {
    for (width, height) in [(5u32, 3u32), (6, 4), (1, 1), (1, 9), (7, 5)] {
        let input = pattern_surface(width, height, 7);
        let before = input.clone();
        for radius in [0.5f32, 1.0, 2.0, 5.0, 12.0, 64.0] {
            for intensity in [0.25f32, 0.5, 1.0, 2.0, 4.0, f32::NAN, -1.0, 9.0] {
                assert_eq!(
                    glow(&input, radius, intensity),
                    reference_glow(&input, radius, intensity),
                    "{width}x{height} glow radius {radius} intensity {intensity}"
                );
            }
        }
        assert_eq!(input, before, "glow must not mutate its input");
    }
}

#[test]
fn glow_flat_grey_reference_values() {
    // Flat 51-grey (0.2): the blur keeps the value, so the screen formula gives
    // 1-(1-0.2)^2 = 0.36 -> ~92 at intensity 1 and 133 at intensity 2.
    let grey = Surface::new(5, 5, Rgba8::opaque(51, 51, 51));
    let one = glow(&grey, 5.0, 1.0);
    assert_eq!(one.get(Point::new(2, 2)).unwrap().r, 92);
    let two = glow(&grey, 5.0, 2.0);
    assert_eq!(two.get(Point::new(2, 2)).unwrap().r, 133);
    // Alpha is preserved on flat input.
    assert_eq!(one.get(Point::new(0, 0)).unwrap().a, 255);
    assert_eq!(two.get(Point::new(4, 4)).unwrap().a, 255);
}

#[test]
fn glow_screen_semantics_for_uniform_levels() {
    // On a flat image the blurred value equals the input, so the per-channel
    // result is a pure tone curve depending only on intensity.
    for level in [0u8, 1, 51, 96, 128, 200, 254, 255] {
        for intensity in [0.25f32, 0.5, 1.0, 2.0, 4.0] {
            let input = Surface::new(3, 2, Rgba8::opaque(level, level, level));
            let out = glow(&input, 3.0, intensity);
            let c = f32::from(level) / 255.0;
            let s = (c * intensity).clamp(0.0, 1.0);
            let expected = unorm((1.0 - (1.0 - c) * (1.0 - s)).clamp(0.0, 1.0));
            for pixel in out.pixels() {
                assert_eq!(
                    (pixel.r, pixel.g, pixel.b),
                    (expected, expected, expected),
                    "level {level} intensity {intensity}"
                );
            }
        }
    }
    // Black stays black, white stays white (screen with a clamped source).
    let black = glow(&Surface::new(2, 2, Rgba8::BLACK), 4.0, 4.0);
    assert!(black.pixels().iter().all(|pixel| *pixel == Rgba8::BLACK));
    let white = glow(&Surface::new(2, 2, Rgba8::WHITE), 4.0, 4.0);
    assert!(white.pixels().iter().all(|pixel| *pixel == Rgba8::WHITE));
}

// ---------------------------------------------------------------------------
// Identity / sanitizing / alpha
// ---------------------------------------------------------------------------

#[test]
fn glow_identity_cases_are_byte_exact() {
    let input = pattern_surface(6, 4, 3);
    // radius <= 0 (incl. NaN -> 0) is an identity.
    for radius in [0.0f32, -3.0, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(
            glow(&input, radius, 1.0),
            input,
            "radius {radius} must be an identity"
        );
        assert!(glow_spec(radius, 1.0).is_identity());
    }
    // intensity <= 0 is an identity.
    for intensity in [0.0f32, -1.0, f32::NEG_INFINITY] {
        assert_eq!(
            glow(&input, 5.0, intensity),
            input,
            "intensity {intensity} must be an identity"
        );
        assert!(glow_spec(5.0, intensity).is_identity());
    }
    // NaN intensity sanitizes to the default 1 -> NOT an identity.
    assert_eq!(sanitize_glow_intensity(f32::NAN), 1.0);
    assert!(!glow_spec(5.0, f32::NAN).is_identity());
    assert_ne!(glow(&input, 5.0, f32::NAN), input);
    // Non-identity parameters change the image.
    assert!(!glow_spec(5.0, 0.5).is_identity());
    assert_ne!(glow(&input, 5.0, 0.5), input);
}

#[test]
fn glow_sanitizes_radius_and_intensity() {
    // Radius uses the Gaussian clamp [0, 64] with NaN -> 0.
    for (radius, expected) in [
        (f32::NAN, 0.0f32),
        (-1.0, 0.0),
        (0.0, 0.0),
        (5.0, 5.0),
        (64.0, 64.0),
        (100.0, 64.0),
        (f32::INFINITY, 64.0),
    ] {
        let spec = glow_spec(radius, 1.0).sanitized();
        let EffectSpec::Glow {
            radius: got_radius, ..
        } = spec
        else {
            panic!("expected Glow");
        };
        assert_eq!(got_radius, expected, "radius {radius}");
    }
    // Intensity clamps to [0, MAX] with NaN -> 1.
    for (intensity, expected) in [
        (f32::NAN, 1.0f32),
        (-1.0, 0.0),
        (0.5, 0.5),
        (4.0, 4.0),
        (5.0, 4.0),
        (f32::INFINITY, 4.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(sanitize_glow_intensity(intensity), expected);
    }
    assert_eq!(GLOW_INTENSITY_MAX, 4.0);
    assert_eq!(GLOW_RADIUS_DEFAULT, 8.0);
}

#[test]
fn glow_preserves_alpha_and_input() {
    let input = pattern_surface(7, 5, 11);
    let before = input.clone();
    for radius in [1.0f32, 5.0, 20.0] {
        for intensity in [0.5f32, 1.0, 2.0] {
            let out = glow(&input, radius, intensity);
            assert_eq!(out.size(), input.size());
            for (source, result) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(source.a, result.a, "glow must keep alpha byte-identically");
            }
        }
    }
    assert_eq!(input, before);
    // The pointwise helper is unchanged for Glow (it is not pointwise).
    let pixel = input.get(Point::new(1, 1)).unwrap();
    assert_eq!(apply_effect_pixel(pixel, &glow_spec(5.0, 1.0)), pixel);
}

#[test]
fn glow_spreads_a_highlight_over_its_blur_radius() {
    let mut input = Surface::new(9, 9, Rgba8::BLACK);
    input.set(Point::new(4, 4), Rgba8::WHITE);
    let out = glow(&input, 3.0, 1.0);
    assert_eq!(
        out.get(Point::new(4, 4)).unwrap().r,
        255,
        "white centre stays white"
    );
    // Neighbours within the blur radius receive glow, far pixels stay black.
    assert!(out.get(Point::new(5, 4)).unwrap().r > 0);
    assert!(out.get(Point::new(4, 5)).unwrap().r > 0);
    assert_eq!(out.get(Point::new(0, 0)).unwrap().r, 0);
    assert!(out.pixels().iter().all(|pixel| pixel.a == 255));
}

// ---------------------------------------------------------------------------
// Masking / editor integration / UI-no-op
// ---------------------------------------------------------------------------

#[test]
fn glow_respects_the_selection_mask() {
    let base = pattern_surface(10, 8, 5);
    let spec = glow_spec(3.0, 1.0);
    let effected = apply_effect(&base, &spec);
    let selection = Selection::ellipse(10, 8, Rect::new(1, 1, 8, 6));
    let out = apply_masked(&base, &effected, Some(&selection));
    assert_eq!(out.get(Point::new(0, 0)), base.get(Point::new(0, 0)));
    assert_eq!(out.get(Point::new(9, 7)), base.get(Point::new(9, 7)));
    assert!(
        out.pixels()
            .iter()
            .zip(base.pixels())
            .any(|(result, original)| { result != original })
    );
    for (source, result) in base.pixels().iter().zip(out.pixels()) {
        assert_eq!(source.a, result.a);
    }
}

#[test]
fn glow_on_a_document_layer_is_undoable() {
    let mut doc = Document::new(8, 6);
    doc.active_layer_mut().surface = pattern_surface(8, 6, 17);
    doc.add_layer("overlay");
    doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    doc.set_active_index(0);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    let effected = apply_effect(&doc.active_layer().surface, &glow_spec(3.0, 1.5));
    doc.active_layer_mut().surface = effected;
    assert_ne!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.layers()[1].surface, Surface::new(8, 6, Rgba8::BLUE));

    let previous = history.undo(&doc).expect("undo glow");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn ui_identity_skip_rule_for_glow() {
    // The UI skips `spec.sanitized().is_identity()`: only radius<=0 OR
    // intensity<=0 qualifies; NaN intensity falls back to 1 and is not skipped.
    let input = pattern_surface(6, 4, 9);
    for spec in [
        glow_spec(0.0, 1.0),
        glow_spec(-2.0, 1.0),
        glow_spec(5.0, 0.0),
        glow_spec(5.0, -1.0),
        glow_spec(f32::NAN, 1.0),
    ] {
        assert!(spec.sanitized().is_identity(), "{spec:?}");
        assert_eq!(apply_effect(&input, &spec), input, "identity {spec:?}");
    }
    // Non-identity by contract; an extremely small intensity may round to no
    // visible change (like tiny noise/sharpen amounts), so only assert the flag.
    let tiny = glow_spec(1.0, 0.001);
    assert!(
        !tiny.sanitized().is_identity(),
        "tiny intensity is not an identity"
    );
    // Clearly visible parameters must change pixels.
    for spec in [
        glow_spec(5.0, 0.5),
        glow_spec(5.0, 1.0),
        glow_spec(5.0, f32::NAN),
    ] {
        assert!(!spec.sanitized().is_identity(), "{spec:?}");
        assert_ne!(
            apply_effect(&input, &spec),
            input,
            "{spec:?} must change pixels"
        );
    }
}

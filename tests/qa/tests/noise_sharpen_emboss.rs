//! Cross-crate tests: Noise, Sharpen and Emboss.
//!
//! Noise is verified for determinism (same output on every call), absolute-
//! coordinate hashing against an independent re-implementation of the documented
//! wrapping-u32 hash, monochrome vs. coloured channels and the amount/clamp
//! rules. Sharpen/Emboss are verified against independent 3x3 kernel references
//! (edge-repeat) including alpha, amount blending and sanitizing. GPU parity
//! lives in `effects_gpu.rs`.

use vpaint_core::{
    Document, EffectSpec, History, LUMA_BLUE, LUMA_GREEN, LUMA_RED, Point, Rect, Rgba8, Selection,
    Surface, apply_effect, apply_effect_pixel, apply_masked, emboss, luma, noise, noise_hash,
    noise_unit, sanitize_emboss_amount, sanitize_noise_amount, sanitize_sharpen_amount, sharpen,
};

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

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

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

/// Independent re-implementation of the documented wrapping-u32 noise hash.
fn reference_hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut value = x.wrapping_mul(0x9E37_79B1)
        ^ y.wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D)
        ^ 0x27D4_EB2F;
    value = (value ^ 61) ^ (value >> 16);
    value = value.wrapping_add(value << 3);
    value ^= value >> 4;
    value = value.wrapping_mul(0x27D4_EB2D);
    value ^ (value >> 15)
}

fn reference_noise_unit(x: u32, y: u32, seed: u32) -> f32 {
    (reference_hash(x, y, seed) >> 8) as f32 / 16_777_216.0
}

fn reference_noise(input: &Surface, amount: f32, monochrome: bool) -> Surface {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(0.0, 1.0)
    };
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let adjust = |channel: f32, value: f32| (channel + (value - 0.5) * amount).clamp(0.0, 1.0);
    for (index, pixel) in input.pixels().iter().enumerate() {
        let x = (index % width) as u32;
        let y = (index / width) as u32;
        let [r, g, b, _] = pixel.to_f32();
        let (nr, ng, nb) = if monochrome {
            let n = reference_noise_unit(x, y, 0);
            (n, n, n)
        } else {
            (
                reference_noise_unit(x, y, 0),
                reference_noise_unit(x, y, 1),
                reference_noise_unit(x, y, 2),
            )
        };
        out.pixels_mut()[index] = Rgba8::new(
            unorm(adjust(r, nr)),
            unorm(adjust(g, ng)),
            unorm(adjust(b, nb)),
            pixel.a,
        );
    }
    out
}

fn reference_sharpen(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        1.0
    } else {
        amount.clamp(0.0, 2.0)
    };
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let sample = |x: i64, y: i64| -> [f32; 3] {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        let [r, g, b, _] = input.pixels()[y * width + x].to_f32();
        [r, g, b]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let centre = sample(x, y);
            let left = sample(x - 1, y);
            let right = sample(x + 1, y);
            let up = sample(x, y - 1);
            let down = sample(x, y + 1);
            let mut result = [0.0f32; 3];
            for channel in 0..3 {
                let sharp = (5.0 * centre[channel]
                    - left[channel]
                    - right[channel]
                    - up[channel]
                    - down[channel])
                    .clamp(0.0, 1.0);
                result[channel] =
                    (centre[channel] + (sharp - centre[channel]) * amount).clamp(0.0, 1.0);
            }
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] =
                Rgba8::new(unorm(result[0]), unorm(result[1]), unorm(result[2]), alpha);
        }
    }
    out
}

fn reference_emboss(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        1.0
    } else {
        amount.clamp(0.0, 2.0)
    };
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let plane: Vec<f32> = input
        .pixels()
        .iter()
        .map(|pixel| {
            let [r, g, b, _] = pixel.to_f32();
            LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b
        })
        .collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let convolution = -2.0 * sample(x - 1, y - 1) - sample(x, y - 1) - sample(x - 1, y)
                + sample(x, y)
                + sample(x + 1, y)
                + sample(x, y + 1)
                + 2.0 * sample(x + 1, y + 1);
            let grey = (convolution + 0.5).clamp(0.0, 1.0);
            let index = y as usize * width + x as usize;
            let source = input.pixels()[index];
            let [r, g, b, _] = source.to_f32();
            let mix = |channel: f32| (channel + (grey - channel) * amount).clamp(0.0, 1.0);
            out.pixels_mut()[index] =
                Rgba8::new(unorm(mix(r)), unorm(mix(g)), unorm(mix(b)), source.a);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Noise
// ---------------------------------------------------------------------------

#[test]
fn noise_hash_matches_the_documented_wrapping_algorithm() {
    for (x, y, seed) in [
        (0u32, 0u32, 0u32),
        (1, 0, 0),
        (0, 1, 1),
        (2, 3, 0),
        (31, 17, 2),
        (u32::MAX, u32::MAX, u32::MAX),
        (123_456, 789_012, 42),
    ] {
        assert_eq!(
            noise_hash(x, y, seed),
            reference_hash(x, y, seed),
            "hash({x}, {y}, {seed})"
        );
        let unit = noise_unit(x, y, seed);
        assert_eq!(unit, reference_noise_unit(x, y, seed));
        assert!((0.0..1.0).contains(&unit), "noise unit must be in [0, 1)");
    }
    // The hash is coordinate/seed sensitive and deterministic.
    assert_ne!(noise_hash(1, 2, 0), noise_hash(2, 1, 0));
    assert_ne!(noise_hash(1, 2, 0), noise_hash(1, 2, 1));
    assert_eq!(noise_hash(1, 2, 0), noise_hash(1, 2, 0));
}

#[test]
fn noise_matches_the_independent_reference() {
    for (width, height) in [(5u32, 3u32), (6, 4), (1, 1), (7, 5)] {
        let input = pattern_surface(width, height, 7);
        let before = input.clone();
        for amount in [
            0.0f32,
            0.001,
            0.25,
            0.5,
            1.0,
            -1.0,
            2.0,
            f32::NAN,
            f32::INFINITY,
        ] {
            for monochrome in [true, false] {
                assert_eq!(
                    noise(&input, amount, monochrome),
                    reference_noise(&input, amount, monochrome),
                    "{width}x{height} noise amount {amount} mono={monochrome}"
                );
            }
        }
        assert_eq!(input, before, "noise must not mutate its input");
    }
}

#[test]
fn noise_amount_zero_is_an_identity_and_sanitizes() {
    let input = pattern_surface(5, 4, 3);
    for amount in [0.0f32, -1.0, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(
            noise(&input, amount, false),
            input,
            "amount {amount} must be a byte-exact identity"
        );
        assert_eq!(noise(&input, amount, true), input);
    }
    for (amount, expected) in [
        (f32::NAN, 0.0f32),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.25, 0.25),
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::INFINITY, 1.0),
    ] {
        assert_eq!(sanitize_noise_amount(amount), expected);
    }
}

#[test]
fn noise_is_deterministic_across_calls() {
    let input = pattern_surface(6, 4, 5);
    for monochrome in [true, false] {
        let first = noise(&input, 0.5, monochrome);
        let second = noise(&input, 0.5, monochrome);
        assert_eq!(
            first, second,
            "noise must be deterministic (mono={monochrome})"
        );
        // Same absolute coordinates on a different base image produce the same
        // signed delta (clamping excluded by using mid-grey).
        let grey = Surface::new(6, 4, Rgba8::opaque(128, 128, 128));
        let shifted = Surface::new(6, 4, Rgba8::opaque(130, 130, 130));
        let a = noise(&grey, 0.25, false);
        let b = noise(&shifted, 0.25, false);
        for (pa, pb) in a.pixels().iter().zip(b.pixels()) {
            let delta_a = i32::from(pa.r) - 128;
            let delta_b = i32::from(pb.r) - 130;
            assert_eq!(
                delta_a, delta_b,
                "hash depends on absolute coordinates only"
            );
        }
    }
}

#[test]
fn noise_monochrome_uses_one_value_colored_noise_three_seeds() {
    let input = Surface::new(8, 6, Rgba8::opaque(128, 128, 128));
    let mono = noise(&input, 0.5, true);
    for pixel in mono.pixels() {
        assert_eq!(
            (pixel.r, pixel.g, pixel.b),
            (pixel.r, pixel.r, pixel.r),
            "monochrome noise must be neutral"
        );
    }
    let colored = noise(&input, 0.5, false);
    assert!(
        colored
            .pixels()
            .iter()
            .any(|pixel| pixel.r != pixel.g || pixel.g != pixel.b),
        "coloured noise must differ per channel"
    );
    // Alpha is copied byte-identically in both modes.
    let alpha_input = pattern_surface(6, 4, 9);
    for monochrome in [true, false] {
        let out = noise(&alpha_input, 1.0, monochrome);
        for (source, result) in alpha_input.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "noise must keep alpha");
        }
    }
}

#[test]
fn noise_amount_scales_and_clamps_the_delta() {
    let input = Surface::new(10, 10, Rgba8::opaque(128, 128, 128));
    // amount = 1: delta in [-0.5, 0.5] -> at most ~128 units.
    let full = noise(&input, 1.0, true);
    let mut saw_positive = false;
    let mut saw_negative = false;
    for pixel in full.pixels() {
        let delta = i32::from(pixel.r) - 128;
        assert!(delta.abs() <= 128, "delta {delta} exceeds the noise range");
        saw_positive |= delta > 0;
        saw_negative |= delta < 0;
    }
    assert!(saw_positive && saw_negative, "noise must add/subtract");

    // amount = 0.25 keeps deltas within ~32 units.
    let quarter = noise(&input, 0.25, true);
    for pixel in quarter.pixels() {
        let delta = (i32::from(pixel.r) - 128).abs();
        assert!(delta <= 32, "amount 0.25 delta {delta}");
    }

    // Extreme bases clamp to the valid range instead of wrapping.
    let black = Surface::new(8, 8, Rgba8::BLACK);
    let white = Surface::new(8, 8, Rgba8::WHITE);
    let noisy_black = noise(&black, 1.0, false);
    let noisy_white = noise(&white, 1.0, false);
    for pixel in noisy_black.pixels() {
        assert!(pixel.r <= 128 && pixel.g <= 128 && pixel.b <= 128);
    }
    for pixel in noisy_white.pixels() {
        assert!(pixel.r >= 127 && pixel.g >= 127 && pixel.b >= 127);
    }
}

#[test]
fn noise_is_not_pointwise_and_dispatches_through_apply_effect() {
    let input = pattern_surface(6, 4, 2);
    let spec = EffectSpec::Noise {
        amount: 0.5,
        monochrome: false,
    };
    assert_eq!(apply_effect(&input, &spec), noise(&input, 0.5, false));
    // Needs x/y: the single-pixel helper must leave the pixel unchanged.
    let source = input.get(Point::new(3, 2)).unwrap();
    assert_eq!(apply_effect_pixel(source, &spec), source);
}

// ---------------------------------------------------------------------------
// Sharpen
// ---------------------------------------------------------------------------

#[test]
fn sharpen_matches_the_independent_kernel_reference() {
    for (width, height) in [(5u32, 3u32), (6, 4), (1, 1), (1, 9), (7, 5)] {
        let input = pattern_surface(width, height, 13);
        let before = input.clone();
        for amount in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.0,
            -1.0,
            3.0,
            f32::NAN,
            f32::INFINITY,
        ] {
            assert_eq!(
                sharpen(&input, amount),
                reference_sharpen(&input, amount),
                "{width}x{height} sharpen amount {amount}"
            );
        }
        assert_eq!(input, before, "sharpen must not mutate its input");
    }
}

#[test]
fn sharpen_amount_zero_is_identity_and_sanitizes() {
    let input = pattern_surface(5, 4, 3);
    assert_eq!(sharpen(&input, 0.0), input);
    for (amount, expected) in [
        (f32::NAN, 1.0f32),
        (-1.0, 0.0),
        (0.5, 0.5),
        (2.0, 2.0),
        (3.0, 2.0),
        (f32::INFINITY, 2.0),
    ] {
        assert_eq!(sanitize_sharpen_amount(amount), expected);
    }
    assert!(EffectSpec::Sharpen { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Sharpen { amount: 0.5 }.is_identity());
}

#[test]
fn sharpen_keeps_flat_images_and_alpha() {
    // A constant image has zero Laplacian -> the kernel is the identity for
    // every amount.
    let input = pattern_surface(6, 4, 11);
    let flat = Surface::new(6, 4, Rgba8::opaque(90, 140, 210));
    for amount in [0.5f32, 1.0, 2.0] {
        let out = sharpen(&flat, amount);
        for (source, result) in flat.pixels().iter().zip(out.pixels()) {
            assert_eq!(
                source, result,
                "flat image must stay flat (amount {amount})"
            );
        }
        let out = sharpen(&input, amount);
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "sharpen must keep alpha");
        }
    }
}

#[test]
fn sharpen_amount_blends_between_original_and_hard_sharpen() {
    let input = pattern_surface(6, 4, 21);
    let hard = sharpen(&input, 1.0);
    let half = sharpen(&input, 0.5);
    for ((source, hard), half) in input.pixels().iter().zip(hard.pixels()).zip(half.pixels()) {
        for (source_channel, hard_channel, half_channel) in [
            (source.r, hard.r, half.r),
            (source.g, hard.g, half.g),
            (source.b, hard.b, half.b),
        ] {
            let expected = i32::from(source_channel)
                + (i32::from(hard_channel) - i32::from(source_channel)) / 2;
            assert!(
                (i32::from(half_channel) - expected).abs() <= 1,
                "{half:?} should be halfway between {source:?} and {hard:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Emboss
// ---------------------------------------------------------------------------

#[test]
fn emboss_matches_the_independent_kernel_reference() {
    for (width, height) in [(5u32, 3u32), (6, 4), (1, 1), (1, 9), (7, 5)] {
        let input = pattern_surface(width, height, 33);
        let before = input.clone();
        for amount in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.0,
            -1.0,
            3.0,
            f32::NAN,
            f32::INFINITY,
        ] {
            assert_eq!(
                emboss(&input, amount),
                reference_emboss(&input, amount),
                "{width}x{height} emboss amount {amount}"
            );
        }
        assert_eq!(input, before, "emboss must not mutate its input");
    }
}

#[test]
fn emboss_amount_zero_is_identity_and_sanitizes() {
    let input = pattern_surface(5, 4, 3);
    assert_eq!(emboss(&input, 0.0), input);
    for (amount, expected) in [
        (f32::NAN, 1.0f32),
        (-1.0, 0.0),
        (0.5, 0.5),
        (2.0, 2.0),
        (3.0, 2.0),
        (f32::INFINITY, 2.0),
    ] {
        assert_eq!(sanitize_emboss_amount(amount), expected);
    }
    assert!(EffectSpec::Emboss { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Emboss { amount: 1.0 }.is_identity());
}

#[test]
fn emboss_amount_one_is_a_grey_relief() {
    let input = pattern_surface(6, 4, 44);
    let out = emboss(&input, 1.0);
    for pixel in out.pixels() {
        assert_eq!(
            (pixel.r, pixel.g, pixel.b),
            (pixel.r, pixel.r, pixel.r),
            "amount 1 must produce a neutral grey relief"
        );
    }
    // Half amount mixes the original towards the grey value (not fully grey).
    let half = emboss(&input, 0.5);
    let grey = emboss(&input, 1.0);
    assert!(
        half.pixels()
            .iter()
            .zip(grey.pixels())
            .any(|(half, grey)| (half.r, half.g, half.b) != (grey.r, grey.g, grey.b)),
        "amount 0.5 must still show some original colour"
    );
    // Alpha is copied exactly.
    for (source, result) in input.pixels().iter().zip(half.pixels()) {
        assert_eq!(source.a, result.a, "emboss must keep alpha");
    }
}

#[test]
fn emboss_flat_image_becomes_uniform_grey() {
    // Kernel sums to 1, so a constant luma L gives convolution = L and
    // grey = clamp(L + 0.5).
    let flat = Surface::new(6, 4, Rgba8::opaque(120, 120, 120));
    let out = emboss(&flat, 1.0);
    let first = out.get(Point::new(0, 0)).unwrap();
    for pixel in out.pixels() {
        assert_eq!(
            (pixel.r, pixel.g, pixel.b),
            (first.r, first.g, first.b),
            "flat image must produce a uniform relief"
        );
    }
    assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 255);
}

#[test]
fn emboss_dispatches_and_is_not_pointwise() {
    let input = pattern_surface(6, 4, 6);
    let spec = EffectSpec::Emboss { amount: 1.2 };
    assert_eq!(apply_effect(&input, &spec), emboss(&input, 1.2));
    let source = input.get(Point::new(2, 2)).unwrap();
    assert_eq!(apply_effect_pixel(source, &spec), source);
}

// ---------------------------------------------------------------------------
// Masking / editor integration / UI no-op semantics
// ---------------------------------------------------------------------------

#[test]
fn masked_noise_sharpen_emboss_blend_with_the_selection() {
    let base = pattern_surface(12, 10, 5);
    let selection = Selection::ellipse(12, 10, Rect::new(1, 1, 10, 8));
    for spec in [
        EffectSpec::Noise {
            amount: 0.5,
            monochrome: true,
        },
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Emboss { amount: 1.0 },
    ] {
        let effected = apply_effect(&base, &spec);
        let out = apply_masked(&base, &effected, Some(&selection));
        assert_eq!(
            out.get(Point::new(0, 0)),
            base.get(Point::new(0, 0)),
            "{spec:?}"
        );
        assert_eq!(
            out.get(Point::new(11, 9)),
            base.get(Point::new(11, 9)),
            "{spec:?}"
        );
        assert!(
            out.pixels()
                .iter()
                .zip(base.pixels())
                .zip(effected.pixels())
                .any(|((result, original), changed)| result != original && result != changed),
            "{spec:?}: soft selection edge must blend"
        );
        for (source, result) in base.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "{spec:?} alpha");
        }
    }
}

#[test]
fn ui_identity_skip_rule_for_noise_sharpen_emboss() {
    // The UI skips `spec.sanitized().is_identity()`; only amount 0 is an
    // identity for these three effects.
    let input = pattern_surface(6, 4, 9);
    for spec in [
        EffectSpec::Noise {
            amount: 0.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: f32::NAN,
            monochrome: true,
        },
        EffectSpec::Sharpen { amount: 0.0 },
        EffectSpec::Emboss { amount: 0.0 },
    ] {
        assert!(spec.sanitized().is_identity(), "{spec:?}");
        assert_eq!(
            apply_effect(&input, &spec),
            input,
            "identity {spec:?} must be a byte-exact no-op"
        );
    }
    // Tiny amounts are not identities by contract (the UI would record them);
    // whether a byte changes depends on rounding, so only assert is_identity.
    for spec in [
        EffectSpec::Noise {
            amount: 0.001,
            monochrome: true,
        },
        EffectSpec::Sharpen { amount: 0.001 },
        EffectSpec::Emboss { amount: 0.001 },
    ] {
        assert!(!spec.sanitized().is_identity(), "{spec:?}");
    }
    // Clearly visible amounts must change the image.
    for spec in [
        EffectSpec::Noise {
            amount: 0.5,
            monochrome: true,
        },
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Emboss { amount: 1.0 },
    ] {
        assert_ne!(
            apply_effect(&input, &spec),
            input,
            "{spec:?} must change the image"
        );
    }
}

#[test]
fn noise_sharpen_emboss_on_a_layer_are_undoable() {
    for spec in [
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Emboss { amount: 1.0 },
        EffectSpec::Noise {
            amount: 0.5,
            monochrome: false,
        },
    ] {
        let mut doc = Document::new(8, 6);
        doc.active_layer_mut().surface = pattern_surface(8, 6, 17);
        let mut history = History::new(8);
        let before = doc.snapshot();
        history.record(before.clone());

        let effected = apply_effect(&doc.active_layer().surface, &spec);
        doc.active_layer_mut().surface = effected;
        assert_ne!(
            doc.snapshot().layers,
            before.layers,
            "{spec:?} must change pixels"
        );
        let previous = history.undo(&doc).expect("undo effect");
        doc.restore(previous);
        assert_eq!(doc.snapshot().layers, before.layers, "{spec:?} undo");
    }
    // Luma helper sanity for the emboss formula constants.
    assert_eq!(luma(Rgba8::BLACK), 0.0);
    assert!((luma(Rgba8::WHITE) - 1.0).abs() < 1e-6);
}

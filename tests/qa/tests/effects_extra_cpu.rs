//! CPU reference tests for the four new effects (`task-179`):
//! Exposure, Temperature/Tint, Desaturate and Invert Alpha.
//!
//! `EffectSpec::ALL`/`COUNT` are now 23 (mode ids 19…22). Exposure
//! (`c·2^amount`, α preserved), Temperature/Tint (`r·(1+0.3t)`,
//! `b·(1−0.3t)`, `g·(1+0.3tint)`, α preserved) and Desaturate
//! (`lerp(c, Rec.601 luma, amount)`, α preserved) are identities only at their
//! neutral parameters; Invert Alpha (`α' = 255−α`, RGB unchanged) is never an
//! identity and intentionally changes alpha. GPU parity is covered by the
//! `vpaint-gpu` tests (no public composite readback).

mod common;

// The four effect helpers and their sanitizers/constants are part of the public
// crate-root API (`vpaint_core::lib.rs` re-exports; guarded by the core's
// `api_contract::effect_helpers_are_exported_at_crate_root` test).
use vpaint_core::{
    EXPOSURE_AMOUNT_MAX, EffectSpec, Point, Rgba8, Surface, TEMPERATURE_TINT_MAX, apply_effect,
    desaturate, exposure, invert_alpha, sanitize_desaturate_amount, sanitize_exposure_amount,
    sanitize_temperature_tint, temperature_tint,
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

fn assert_alpha_preserved(input: &Surface, output: &Surface, context: &str) {
    assert_eq!(output.size(), input.size(), "{context}: size");
    for (index, (before, after)) in input.pixels().iter().zip(output.pixels()).enumerate() {
        assert_eq!(before.a, after.a, "{context}: alpha at pixel {index}");
    }
}

// ---------------------------------------------------------------------------
// Exposure
// ---------------------------------------------------------------------------

#[test]
fn exposure_matches_the_documented_reference_and_clamps() {
    assert_eq!(EXPOSURE_AMOUNT_MAX, 5.0);
    let input = surface_of(&[pixel(100, 200, 50, 255)]);
    // amount 1 doubles each channel (clamped to 255): (200, 255, 100).
    let out = exposure(&input, 1.0);
    assert_eq!(out.get(Point::new(0, 0)), Some(pixel(200, 255, 100, 255)));
    // amount -1 halves: (50, 100, 25).
    let out = exposure(&input, -1.0);
    assert_eq!(out.get(Point::new(0, 0)), Some(pixel(50, 100, 25, 255)));
    // amount 0 is a byte-exact no-op.
    assert_eq!(exposure(&input, 0.0), input);
    // Extreme stops saturate to white/black.
    assert_eq!(
        exposure(&input, 5.0).get(Point::new(0, 0)),
        Some(pixel(255, 255, 255, 255))
    );
    // 2^-5 = 1/32: (100, 200, 50) / 32 = (3.1, 6.25, 1.56) -> (3, 6, 2).
    assert_eq!(
        exposure(&input, -5.0).get(Point::new(0, 0)),
        Some(pixel(3, 6, 2, 255))
    );
    // Out-of-range and NaN are sanitized before the formula.
    assert_eq!(sanitize_exposure_amount(99.0), 5.0);
    assert_eq!(sanitize_exposure_amount(-99.0), -5.0);
    assert_eq!(sanitize_exposure_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_exposure_amount(f32::INFINITY), 5.0);
    assert_eq!(exposure(&input, f32::NAN), input);
    // Alpha is copied byte-identically for every stop and alpha value.
    let colored = surface_of(&[
        pixel(10, 20, 30, 0),
        pixel(10, 20, 30, 1),
        pixel(200, 100, 50, 128),
        pixel(1, 2, 3, 255),
    ]);
    for amount in [-5.0f32, -1.0, 0.0, 0.5, 1.0, 5.0] {
        assert_alpha_preserved(&colored, &exposure(&colored, amount), "exposure");
    }
}

// ---------------------------------------------------------------------------
// Temperature / Tint
// ---------------------------------------------------------------------------

#[test]
fn temperature_tint_matches_the_documented_reference() {
    assert_eq!(TEMPERATURE_TINT_MAX, 1.0);
    let input = surface_of(&[pixel(100, 128, 200, 255)]);
    // temperature 1: r *= 1.3, b *= 0.7, g unchanged -> (130, 128, 140).
    assert_eq!(
        temperature_tint(&input, 1.0, 0.0).get(Point::new(0, 0)),
        Some(pixel(130, 128, 140, 255))
    );
    // temperature -1: r *= 0.7, b *= 1.3 -> (70, 128, 230).
    assert_eq!(
        temperature_tint(&input, -1.0, 0.0).get(Point::new(0, 0)),
        Some(pixel(70, 128, 255, 255))
    );
    // tint 1 boosts green (128 * 1.3 = 166.4 -> 166).
    assert_eq!(
        temperature_tint(&input, 0.0, 1.0).get(Point::new(0, 0)),
        Some(pixel(100, 166, 200, 255))
    );
    // tint -1 lowers green (128 * 0.7 = 89.6 -> 90).
    assert_eq!(
        temperature_tint(&input, 0.0, -1.0).get(Point::new(0, 0)),
        Some(pixel(100, 90, 200, 255))
    );
    // Neutral is a byte-exact no-op; NaN/out-of-range are sanitized.
    assert_eq!(temperature_tint(&input, 0.0, 0.0), input);
    assert_eq!(temperature_tint(&input, f32::NAN, f32::NAN), input);
    assert_eq!(sanitize_temperature_tint(5.0), 1.0);
    assert_eq!(sanitize_temperature_tint(-5.0), -1.0);
    assert_eq!(sanitize_temperature_tint(f32::NAN), 0.0);
    // Fully saturated channels stay clamped after the factors.
    let white = surface_of(&[pixel(255, 255, 255, 255)]);
    assert_eq!(
        temperature_tint(&white, 1.0, 1.0).get(Point::new(0, 0)),
        Some(pixel(255, 255, 179, 255))
    );
    // Alpha is preserved for all combinations.
    let colored = surface_of(&[
        pixel(255, 0, 0, 0),
        pixel(0, 255, 0, 64),
        pixel(0, 0, 255, 128),
        pixel(12, 34, 56, 255),
    ]);
    for (temperature, tint) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.5, -0.5)] {
        assert_alpha_preserved(
            &colored,
            &temperature_tint(&colored, temperature, tint),
            "temperature_tint",
        );
    }
}

// ---------------------------------------------------------------------------
// Desaturate
// ---------------------------------------------------------------------------

#[test]
fn desaturate_matches_the_documented_luma_reference() {
    let input = surface_of(&[pixel(200, 100, 50, 255)]);
    // Rec.601 luma = 124.2 -> 124 for amount 1.
    assert_eq!(
        desaturate(&input, 1.0).get(Point::new(0, 0)),
        Some(pixel(124, 124, 124, 255))
    );
    // amount 0 is a byte-exact no-op.
    assert_eq!(desaturate(&input, 0.0), input);
    // amount 0.5 lerps halfway to the luma: (162, 112, 87).
    assert_eq!(
        desaturate(&input, 0.5).get(Point::new(0, 0)),
        Some(pixel(162, 112, 87, 255))
    );
    // NaN/negative -> 0 (no-op), >1 clamps to 1 (full grey).
    assert_eq!(sanitize_desaturate_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_desaturate_amount(-1.0), 0.0);
    assert_eq!(sanitize_desaturate_amount(5.0), 1.0);
    assert_eq!(desaturate(&input, f32::NAN), input);
    assert_eq!(desaturate(&input, 2.0), desaturate(&input, 1.0));
    // Alpha is preserved; grey pixels remain unchanged.
    let colored = surface_of(&[
        pixel(10, 20, 30, 0),
        pixel(1, 2, 3, 1),
        pixel(200, 100, 50, 128),
        pixel(77, 77, 77, 255),
    ]);
    for amount in [0.0f32, 0.25, 0.5, 1.0] {
        assert_alpha_preserved(&colored, &desaturate(&colored, amount), "desaturate");
    }
    let grey = surface_of(&[pixel(77, 77, 77, 255)]);
    assert_eq!(desaturate(&grey, 1.0), grey);
}

// ---------------------------------------------------------------------------
// Invert Alpha
// ---------------------------------------------------------------------------

#[test]
fn invert_alpha_flips_alpha_and_keeps_rgb() {
    let input = surface_of(&[
        pixel(10, 20, 30, 0),
        pixel(10, 20, 30, 1),
        pixel(10, 20, 30, 128),
        pixel(10, 20, 30, 254),
        pixel(10, 20, 30, 255),
    ]);
    let out = invert_alpha(&input);
    let alphas: Vec<u8> = out.pixels().iter().map(|pixel| pixel.a).collect();
    assert_eq!(alphas, vec![255, 254, 127, 1, 0]);
    assert!(
        out.pixels()
            .iter()
            .all(|pixel| (pixel.r, pixel.g, pixel.b) == (10, 20, 30))
    );
    assert_eq!(out.size(), input.size());
    // Applying twice restores the input exactly.
    assert_eq!(invert_alpha(&out), input);
    // It is intentionally NOT alpha preserving, unlike the other three.
    assert!(!EffectSpec::InvertAlpha.is_identity());
    let input_with_alpha = surface_of(&[pixel(1, 2, 3, 200)]);
    let out = apply_effect(&input_with_alpha, &EffectSpec::InvertAlpha);
    assert_eq!(out.get(Point::new(0, 0)), Some(pixel(1, 2, 3, 55)));
}

// ---------------------------------------------------------------------------
// apply_effect dispatch / sanitized specs
// ---------------------------------------------------------------------------

#[test]
fn apply_effect_dispatches_the_new_specs_without_mutating_the_input() {
    let input = surface_of(&[
        pixel(100, 200, 50, 0),
        pixel(100, 128, 200, 128),
        pixel(200, 100, 50, 255),
    ]);
    let before = input.clone();
    let specs = [
        EffectSpec::Exposure { amount: 1.0 },
        EffectSpec::TemperatureTint {
            temperature: 1.0,
            tint: 0.0,
        },
        EffectSpec::Desaturate { amount: 1.0 },
        EffectSpec::InvertAlpha,
    ];
    for spec in specs {
        let out = apply_effect(&input, &spec);
        assert_eq!(out.size(), input.size(), "{spec:?} size");
        assert_eq!(input, before, "{spec:?} mutated its input");
    }
    assert_eq!(
        apply_effect(&input, &EffectSpec::Exposure { amount: 1.0 }),
        exposure(&input, 1.0)
    );
    assert_eq!(
        apply_effect(
            &input,
            &EffectSpec::TemperatureTint {
                temperature: 1.0,
                tint: 0.0
            }
        ),
        temperature_tint(&input, 1.0, 0.0)
    );
    assert_eq!(
        apply_effect(&input, &EffectSpec::Desaturate { amount: 1.0 }),
        desaturate(&input, 1.0)
    );
    assert_eq!(
        apply_effect(&input, &EffectSpec::InvertAlpha),
        invert_alpha(&input)
    );
}

#[test]
fn new_specs_sanitize_parameters_and_serde_roundtrip() {
    // `sanitized` uses the documented clamps and neutralizes NaN.
    assert_eq!(
        EffectSpec::Exposure { amount: 99.0 }.sanitized(),
        EffectSpec::Exposure { amount: 5.0 }
    );
    assert_eq!(
        EffectSpec::Exposure { amount: f32::NAN }.sanitized(),
        EffectSpec::Exposure { amount: 0.0 }
    );
    assert_eq!(
        EffectSpec::TemperatureTint {
            temperature: 5.0,
            tint: -5.0
        }
        .sanitized(),
        EffectSpec::TemperatureTint {
            temperature: 1.0,
            tint: -1.0
        }
    );
    assert_eq!(
        EffectSpec::TemperatureTint {
            temperature: f32::NAN,
            tint: f32::NAN
        }
        .sanitized(),
        EffectSpec::TemperatureTint {
            temperature: 0.0,
            tint: 0.0
        }
    );
    assert_eq!(
        EffectSpec::Desaturate { amount: 99.0 }.sanitized(),
        EffectSpec::Desaturate { amount: 1.0 }
    );
    assert_eq!(
        EffectSpec::Desaturate { amount: -2.0 }.sanitized(),
        EffectSpec::Desaturate { amount: 0.0 }
    );
    assert_eq!(EffectSpec::InvertAlpha.sanitized(), EffectSpec::InvertAlpha);
    // Serde: schema names and roundtrip for the new variants.
    for (spec, expected) in [
        (EffectSpec::Exposure { amount: 1.5 }, "exposure"),
        (
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.25,
            },
            "temperature_tint",
        ),
        (EffectSpec::Desaturate { amount: 0.75 }, "desaturate"),
        (EffectSpec::InvertAlpha, "invert_alpha"),
    ] {
        let json = serde_json::to_string(&spec).expect("serialize");
        assert!(json.contains(expected), "{json} must use {expected}");
        let back: EffectSpec = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, spec);
    }
}

//! CPU reference tests for `Vignette` (`task-192`, mode id 24).
//!
//! `Vignette { amount, radius }`: normalized coordinates
//! `nx=(x+0.5)/w`, `ny=(y+0.5)/h`, `d = |p-(0.5,0.5)| / 0.70710678`
//! (1 at the ideal corners), `t = clamp((d-radius)/(1-radius))` (radius 1 only
//! reaches the ideal corners), `falloff = t²(3-2t)`,
//! `factor = 1 - amount·falloff`; RGB ×= factor (clamped), alpha byte-identical.
//! Identity exactly `amount == 0`; defaults amount/radius = 0.5.

mod common;

use vpaint_core::{
    EffectSpec, Point, Rgba8, Surface, VIGNETTE_DEFAULT_AMOUNT, VIGNETTE_DEFAULT_RADIUS,
    apply_effect, sanitize_vignette_amount, sanitize_vignette_radius, vignette, vignette_factor,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn white_surface(width: u32, height: u32) -> Surface {
    Surface::new(width, height, Rgba8::WHITE)
}

fn pixel_at(surface: &Surface, x: u32, y: u32) -> Rgba8 {
    surface.get(Point::new(x as i32, y as i32)).expect("pixel")
}

/// Independent implementation of the documented vignette formula.
fn reference_factor(x: u32, y: u32, width: u32, height: u32, amount: f32, radius: f32) -> f32 {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(0.0, 1.0)
    };
    let radius = if radius.is_nan() {
        0.5
    } else {
        radius.clamp(0.0, 1.0)
    };
    if width == 0 || height == 0 {
        return 1.0;
    }
    let nx = (x as f32 + 0.5) / width as f32 - 0.5;
    let ny = (y as f32 + 0.5) / height as f32 - 0.5;
    let distance = (nx * nx + ny * ny).sqrt() / std::f32::consts::FRAC_1_SQRT_2;
    let t = if radius >= 1.0 {
        if distance >= 1.0 { 1.0 } else { 0.0 }
    } else {
        ((distance - radius) / (1.0 - radius)).clamp(0.0, 1.0)
    };
    let falloff = t * t * (3.0 - 2.0 * t);
    (1.0 - amount * falloff).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// Factor formula
// ---------------------------------------------------------------------------

#[test]
fn vignette_factor_matches_the_documented_formula() {
    assert_eq!(VIGNETTE_DEFAULT_AMOUNT, 0.5);
    assert_eq!(VIGNETTE_DEFAULT_RADIUS, 0.5);
    for (width, height) in [(9u32, 9u32), (13, 7), (1, 1), (70, 5)] {
        for amount in [0.0f32, 0.25, 0.5, 1.0] {
            for radius in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                for y in 0..height {
                    for x in 0..width {
                        let actual = vignette_factor(x, y, width, height, amount, radius);
                        let expected = reference_factor(x, y, width, height, amount, radius);
                        assert!(
                            (actual - expected).abs() <= 1e-5,
                            "{width}x{height} ({x},{y}) amount {amount} radius {radius}: \
                             {actual} vs {expected}"
                        );
                        assert!((0.0..=1.0).contains(&actual));
                    }
                }
            }
        }
    }
    // Centre is always unvignetted for w,h > 1; distance grows outwards.
    let center = vignette_factor(4, 4, 9, 9, 1.0, 0.0);
    assert!((center - 1.0).abs() < 1e-6, "centre factor {center}");
    let corner = vignette_factor(0, 0, 9, 9, 1.0, 0.0);
    let edge = vignette_factor(4, 0, 9, 9, 1.0, 0.0);
    assert!(
        corner < edge,
        "corner {corner} must be darker than edge {edge}"
    );
    assert!(edge < center);
    // Larger radius brightens the same pixel; radius 1 never vignettes (d < 1).
    assert!(vignette_factor(0, 0, 9, 9, 1.0, 0.5) > vignette_factor(0, 0, 9, 9, 1.0, 0.0));
    for y in 0..9 {
        for x in 0..9 {
            assert_eq!(vignette_factor(x, y, 9, 9, 1.0, 1.0), 1.0);
        }
    }
    // Empty surfaces report the neutral factor.
    assert_eq!(vignette_factor(0, 0, 0, 9, 1.0, 0.0), 1.0);
    assert_eq!(vignette_factor(0, 0, 9, 0, 1.0, 0.0), 1.0);
    // Extremes clamp to [0, 1] (amount/radius sanitized).
    for amount in [-5.0f32, 0.0, 5.0, f32::NAN] {
        for radius in [-5.0f32, 0.5, 5.0, f32::NAN] {
            let factor = vignette_factor(0, 0, 9, 9, amount, radius);
            assert!((0.0..=1.0).contains(&factor));
        }
    }
}

// ---------------------------------------------------------------------------
// Reference values on a 9x9 white image
// ---------------------------------------------------------------------------

#[test]
fn vignette_matches_the_documented_9x9_reference_values() {
    let white = white_surface(9, 9);

    // amount 1 / radius 0: centre 255, corner 9, edge midpoint 79.
    let strong = vignette(&white, 1.0, 0.0);
    assert_eq!(pixel_at(&strong, 4, 4), pixel(255, 255, 255, 255));
    assert_eq!(pixel_at(&strong, 0, 0), pixel(9, 9, 9, 255));
    assert_eq!(pixel_at(&strong, 4, 0), pixel(79, 79, 79, 255));
    assert_eq!(pixel_at(&strong, 8, 8), pixel(9, 9, 9, 255));

    // amount 1 / radius 0.5: corner 32, edge midpoint 213.
    let soft = vignette(&white, 1.0, 0.5);
    assert_eq!(pixel_at(&soft, 0, 0), pixel(32, 32, 32, 255));
    assert_eq!(pixel_at(&soft, 4, 0), pixel(213, 213, 213, 255));
    assert_eq!(pixel_at(&soft, 4, 4), pixel(255, 255, 255, 255));

    // amount 0.5 / radius 0: corner 132.
    let half = vignette(&white, 0.5, 0.0);
    assert_eq!(pixel_at(&half, 0, 0), pixel(132, 132, 132, 255));
    assert_eq!(pixel_at(&half, 4, 4), pixel(255, 255, 255, 255));

    // amount 1 / radius 1 leaves everything unchanged; 1x1 is always unchanged.
    assert_eq!(vignette(&white, 1.0, 1.0), white);
    let single = Surface::new(1, 1, Rgba8::WHITE);
    assert_eq!(vignette(&single, 1.0, 0.0), single);
}

#[test]
fn vignette_scales_rgb_and_preserves_alpha_byte_exactly() {
    let mut surface = Surface::transparent(9, 9);
    for y in 0..9 {
        for x in 0..9 {
            surface.set(
                Point::new(x, y),
                pixel(200, 100, 50, ((x * 17 + y * 41) % 256) as u8),
            );
        }
    }
    let original = surface.clone();
    let out = vignette(&surface, 0.75, 0.25);
    for y in 0..9 {
        for x in 0..9 {
            let source = pixel_at(&original, x, y);
            let result = pixel_at(&out, x, y);
            let factor = reference_factor(x, y, 9, 9, 0.75, 0.25);
            for (channel, source_channel) in [source.r, source.g, source.b].into_iter().enumerate()
            {
                let expected = (f32::from(source_channel) * factor).round() as u8;
                let actual = result.to_array()[channel];
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "({x},{y}) channel {channel}: {actual} vs {expected}"
                );
            }
            assert_eq!(
                result.a, source.a,
                "alpha at ({x},{y}) must be byte-identical"
            );
        }
    }
    // Fully transparent pixels keep RGB scaling and alpha 0 (hidden pixels too).
    let transparent = Surface::new(9, 9, pixel(200, 100, 50, 0));
    let out = vignette(&transparent, 1.0, 0.0);
    let corner = pixel_at(&out, 0, 0);
    assert_eq!(corner.a, 0);
    assert!(corner.r < 200 && corner.g < 100 && corner.b < 50);
    // Zero-size surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
        let empty = Surface::transparent(width, height);
        let out = vignette(&empty, 1.0, 0.0);
        assert_eq!(out.size(), empty.size());
        assert!(out.pixels().is_empty());
    }
}

// ---------------------------------------------------------------------------
// Identity / sanitizing / dispatch / metadata
// ---------------------------------------------------------------------------

#[test]
fn vignette_identity_sanitizers_and_dispatch_contract() {
    let surface = Surface::new(9, 9, pixel(200, 100, 50, 255));
    // amount 0 (also NaN amount -> 0) is a byte-exact identity for every radius.
    for radius in [0.0f32, 0.5, 1.0, f32::NAN] {
        assert_eq!(vignette(&surface, 0.0, radius), surface, "amount 0");
        assert_eq!(vignette(&surface, f32::NAN, radius), surface, "NaN amount");
    }
    // Sanitizers clamp and map NaN.
    assert_eq!(sanitize_vignette_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_vignette_amount(-1.0), 0.0);
    assert_eq!(sanitize_vignette_amount(5.0), 1.0);
    assert_eq!(sanitize_vignette_amount(0.25), 0.25);
    assert_eq!(sanitize_vignette_radius(f32::NAN), VIGNETTE_DEFAULT_RADIUS);
    assert_eq!(sanitize_vignette_radius(-1.0), 0.0);
    assert_eq!(sanitize_vignette_radius(5.0), 1.0);
    assert_eq!(sanitize_vignette_radius(0.25), 0.25);
    // `apply_effect` dispatches to the same function and does not mutate input.
    let before = surface.clone();
    for (amount, radius) in [(0.25f32, 0.25f32), (0.5, 0.5), (1.0, 0.0)] {
        let spec = EffectSpec::Vignette { amount, radius };
        let out = apply_effect(&surface, &spec);
        assert_eq!(out, vignette(&surface, amount, radius));
        assert_eq!(out.size(), surface.size());
        assert_eq!(surface, before);
    }
    // Catalogue/identity/serde contract for mode 24.
    assert_eq!(
        EffectSpec::Vignette {
            amount: 0.5,
            radius: 0.5
        }
        .mode_id(),
        24
    );
    assert_eq!(
        EffectSpec::from_mode_id(24),
        Some(EffectSpec::Vignette {
            amount: VIGNETTE_DEFAULT_AMOUNT,
            radius: VIGNETTE_DEFAULT_RADIUS,
        })
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        EffectSpec::Vignette {
            amount: 0.5,
            radius: 0.5
        }
        .label(),
        "Vignette"
    );
    assert!(
        EffectSpec::Vignette {
            amount: 0.0,
            radius: 0.3
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Vignette {
            amount: 0.01,
            radius: 1.0
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::Vignette {
            amount: 0.25,
            radius: 0.75
        })
        .unwrap(),
        "{\"vignette\":{\"amount\":0.25,\"radius\":0.75}}"
    );
    let back: EffectSpec = serde_json::from_str("{\"vignette\":{\"amount\":0.25,\"radius\":0.75}}")
        .expect("deserialize");
    assert_eq!(
        back,
        EffectSpec::Vignette {
            amount: 0.25,
            radius: 0.75
        }
    );
    // Defaults are exposed as the documented constants.
    assert_eq!(
        EffectSpec::Vignette {
            amount: f32::NAN,
            radius: f32::NAN
        }
        .sanitized(),
        EffectSpec::Vignette {
            amount: 0.0,
            radius: VIGNETTE_DEFAULT_RADIUS
        }
    );
}

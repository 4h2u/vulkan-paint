//! CPU reference tests for `Bevel` (mode 47), task-306 / 48th effect.
//!
//! Alpha-Sobel gradient (8-neighbour Sobel on alpha/255, edge-repeat), lit with
//! `L = (cos θ, sin θ)`: `gx,gy` as in the core, `lit = -(gx·Lx + gy·Ly)/4`,
//! `delta = strength·lit·255`, `RGB' = clamp(RGB + delta)`. Alpha is copied
//! byte-identically; `strength == 0` is a byte-exact clone, NaN strength→0.5.

mod common;

use vpaint_core::{
    BEVEL_ANGLE_MAX, BEVEL_DEFAULT_ANGLE, BEVEL_DEFAULT_STRENGTH, BEVEL_STRENGTH_MAX, EffectSpec,
    Point, Rgba8, Surface, apply_effect, bevel, sanitize_bevel_angle, sanitize_bevel_strength,
};

fn pattern(width: u32, height: u32, seed: u8) -> Vec<Rgba8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.push(Rgba8::new(
                (x as u8).wrapping_mul(31).wrapping_add(seed),
                (y as u8).wrapping_mul(47).wrapping_add(seed),
                ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                ((x * 23 + y * 41 + seed as u32) % 256) as u8,
            ));
        }
    }
    pixels
}

fn surface_of(width: u32, height: u32, pixels: Vec<Rgba8>) -> Surface {
    assert_eq!(pixels.len(), (width * height) as usize);
    Surface::from_pixels(width, height, pixels).expect("surface")
}

fn reference_bevel(input: &Surface, angle_degrees: f32, strength: f32) -> Surface {
    let angle = if angle_degrees.is_nan() {
        BEVEL_DEFAULT_ANGLE
    } else {
        angle_degrees.clamp(0.0, BEVEL_ANGLE_MAX)
    };
    let strength = if strength.is_nan() {
        BEVEL_DEFAULT_STRENGTH
    } else {
        strength.clamp(0.0, BEVEL_STRENGTH_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || strength == 0.0 {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let (sin, cos) = angle.to_radians().sin_cos();
    let alpha_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        f32::from(input.pixels()[y * width as usize + x].a) / 255.0
    };
    for y in 0..height {
        for x in 0..width {
            let gx = -alpha_at(x - 1, y - 1) + alpha_at(x + 1, y - 1) - 2.0 * alpha_at(x - 1, y)
                + 2.0 * alpha_at(x + 1, y)
                - alpha_at(x - 1, y + 1)
                + alpha_at(x + 1, y + 1);
            let gy = -alpha_at(x - 1, y - 1) - 2.0 * alpha_at(x, y - 1) - alpha_at(x + 1, y - 1)
                + alpha_at(x - 1, y + 1)
                + 2.0 * alpha_at(x, y + 1)
                + alpha_at(x + 1, y + 1);
            let lit = -(gx * cos + gy * sin) / 4.0;
            let delta = strength * lit * 255.0;
            let index = y as usize * width as usize + x as usize;
            let [r, g, b, _] = input.pixels()[index].to_f32();
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::from_f32([
                r + delta / 255.0,
                g + delta / 255.0,
                b + delta / 255.0,
                f32::from(alpha) / 255.0,
            ])
            .with_alpha(alpha);
        }
    }
    out
}

fn assert_surfaces_equal(actual: &Surface, expected: &Surface, context: &str) {
    assert_eq!(actual.size(), expected.size(), "{context}: size");
    for (index, (actual, expected)) in actual.pixels().iter().zip(expected.pixels()).enumerate() {
        assert_eq!(
            actual.to_array(),
            expected.to_array(),
            "{context}: pixel {index}"
        );
    }
}

/// 6x4 surface: RGB 100 everywhere, left three columns alpha 255, right three 0.
fn silhouette() -> Surface {
    let mut pixels = Vec::new();
    for _y in 0..4 {
        for x in 0..6 {
            pixels.push(Rgba8::new(100, 100, 100, if x < 3 { 255 } else { 0 }));
        }
    }
    surface_of(6, 4, pixels)
}

#[test]
fn bevel_reference_silhouette_rows() {
    let input = silhouette();
    // angle 0, strength 1: transition columns become white, alpha stays exact.
    let out = bevel(&input, 0.0, 1.0);
    for (x, expected) in [(0, 100u8), (1, 100), (2, 255), (3, 255), (4, 100), (5, 100)] {
        assert_eq!(out.get(Point::new(x, 1)).unwrap().r, expected, "x {x}");
    }
    assert_eq!(
        out.get(Point::new(2, 1)),
        Some(Rgba8::new(255, 255, 255, 255))
    );
    assert_eq!(
        out.get(Point::new(3, 1)),
        Some(Rgba8::new(255, 255, 255, 0))
    );
    // angle 180: both transition columns go to 0.
    let out = bevel(&input, 180.0, 1.0);
    for x in [2, 3] {
        assert_eq!(out.get(Point::new(x, 1)).unwrap().r, 0, "x {x}");
    }
    // angle 90 has no vertical gradient at this edge -> unchanged.
    assert_eq!(bevel(&input, 90.0, 1.0), input);
    // Untouched columns keep RGB/alpha.
    for x in [0, 1, 4, 5] {
        assert_eq!(
            out.get(Point::new(x, 1)),
            input.get(Point::new(x, 1)),
            "x {x}"
        );
    }
    // Reversed jump (left 0, right 255): transition columns become black.
    let mut reversed = Vec::new();
    for _y in 0..4 {
        for x in 0..6 {
            reversed.push(Rgba8::new(100, 100, 100, if x < 3 { 0 } else { 255 }));
        }
    }
    let reversed = surface_of(6, 4, reversed);
    let out = bevel(&reversed, 0.0, 1.0);
    for x in [2, 3] {
        assert_eq!(out.get(Point::new(x, 1)).unwrap().r, 0, "reversed x {x}");
    }
    // Weak alpha jump 255 <-> 128, base RGB 0: strength 1 -> 127, 2 -> 254.
    let mut weak = Vec::new();
    for _y in 0..2 {
        weak.push(Rgba8::new(0, 0, 0, 255));
        weak.push(Rgba8::new(0, 0, 0, 128));
        weak.push(Rgba8::new(0, 0, 0, 128));
    }
    let weak = surface_of(3, 2, weak);
    assert_eq!(bevel(&weak, 0.0, 1.0).get(Point::new(0, 0)).unwrap().r, 127);
    assert_eq!(bevel(&weak, 0.0, 2.0).get(Point::new(0, 0)).unwrap().r, 254);
}

#[test]
fn bevel_matches_the_independent_reference() {
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for angle in [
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
        ] {
            for strength in [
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
            ] {
                let expected = reference_bevel(&input, angle, strength);
                let actual = bevel(&input, angle, strength);
                assert_surfaces_equal(
                    &actual,
                    &expected,
                    &format!("{width}x{height} angle {angle} strength {strength}"),
                );
                for (index, (source, result)) in
                    input.pixels().iter().zip(actual.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "alpha at pixel {index}");
                }
            }
        }
    }
}

#[test]
fn bevel_identity_flat_and_degenerate_cases() {
    assert_eq!(BEVEL_ANGLE_MAX, 360.0);
    assert_eq!(BEVEL_DEFAULT_ANGLE, 45.0);
    assert_eq!(BEVEL_STRENGTH_MAX, 2.0);
    assert_eq!(BEVEL_DEFAULT_STRENGTH, 0.5);
    // strength 0 is a byte-exact identity (alpha included).
    let input = surface_of(9, 7, pattern(9, 7, 3));
    assert_eq!(bevel(&input, 123.0, 0.0), input);
    assert_eq!(bevel(&input, f32::NAN, 0.0), input);
    // Full alpha / flat alpha -> unchanged for any angle/strength.
    let flat = Surface::new(7, 5, Rgba8::new(50, 60, 70, 255));
    for (angle, strength) in [
        (0.0f32, 1.0f32),
        (45.0, 2.0),
        (180.0, 0.5),
        (f32::NAN, f32::NAN),
    ] {
        assert_eq!(bevel(&flat, angle, strength), flat);
    }
    // 1x1 and empty surfaces are unchanged.
    let one = Surface::new(1, 1, Rgba8::new(9, 8, 7, 6));
    assert_eq!(bevel(&one, 45.0, 2.0), one);
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(bevel(&empty, 45.0, 1.0), empty);
    }
    // Sanitizers and metadata.
    assert_eq!(sanitize_bevel_angle(f32::NAN), 45.0);
    assert_eq!(sanitize_bevel_angle(-1.0), 0.0);
    assert_eq!(sanitize_bevel_angle(720.0), 360.0);
    assert_eq!(sanitize_bevel_strength(f32::NAN), 0.5);
    assert_eq!(sanitize_bevel_strength(-1.0), 0.0);
    assert_eq!(sanitize_bevel_strength(100.0), 2.0);
    let default = EffectSpec::Bevel {
        angle_degrees: BEVEL_DEFAULT_ANGLE,
        strength: BEVEL_DEFAULT_STRENGTH,
    };
    assert_eq!(default.mode_id(), 47);
    assert_eq!(default.label(), "Bevel");
    assert_eq!(EffectSpec::from_mode_id(47), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(!default.is_identity());
    assert!(
        EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: f32::NAN
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"bevel\":{\"angle_degrees\":45.0,\"strength\":0.5}}"
    );
}

#[test]
fn bevel_dispatch_and_determinism() {
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::Bevel {
            angle_degrees: 0.0,
            strength: 1.0,
        },
        EffectSpec::Bevel {
            angle_degrees: 180.0,
            strength: 2.0,
        },
        EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 0.0,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let EffectSpec::Bevel {
            angle_degrees,
            strength,
        } = spec
        else {
            unreachable!()
        };
        assert_eq!(out, bevel(&input, angle_degrees, strength), "{spec:?}");
        assert_eq!(out, bevel(&input, angle_degrees, strength), "deterministic");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
        for (index, (source, result)) in input.pixels().iter().zip(out.pixels()).enumerate() {
            assert_eq!(source.a, result.a, "{spec:?} alpha at pixel {index}");
        }
    }
}

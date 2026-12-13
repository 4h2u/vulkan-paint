//! CPU reference tests for `ColorBalance` (mode 41) and `HighlightsShadows`
//! (mode 42), task-258 / 43rd effect.
//!
//! * ColorBalance `{ cyan_red, magenta_green, yellow_blue }`: each component
//!   clamps to `[-1, 1]` (NaN→0); normalized channels
//!   `r' = clamp(r + 0.2·cr)`, likewise g/mg and b/yb; alpha byte-identical.
//! * HighlightsShadows `{ highlights, shadows }`: Rec.601 luma;
//!   `delta = shadows·0.5·(1−luma)² − highlights·0.5·luma²` and
//!   `c' = clamp(c + delta)` for RGB; alpha byte-identical.
//!
//! `0` for all components is a byte-exact clone.

mod common;

use vpaint_core::{
    EffectSpec, Point, Rgba8, Surface, apply_effect, color_balance, highlights_shadows, luma,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn pattern(width: u32, height: u32, seed: u8) -> Vec<Rgba8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.push(pixel(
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

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn clamp_signed(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

fn color_channel(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn reference_color_balance(
    input: &Surface,
    cyan_red: f32,
    magenta_green: f32,
    yellow_blue: f32,
) -> Surface {
    let cyan_red = clamp_signed(cyan_red);
    let magenta_green = clamp_signed(magenta_green);
    let yellow_blue = clamp_signed(yellow_blue);
    let mut out = input.clone();
    if cyan_red == 0.0 && magenta_green == 0.0 && yellow_blue == 0.0 {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        out.pixels_mut()[index] = Rgba8::from_f32([
            color_channel(r + 0.2 * cyan_red),
            color_channel(g + 0.2 * magenta_green),
            color_channel(b + 0.2 * yellow_blue),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
    }
    out
}

fn reference_highlights_shadows(input: &Surface, highlights: f32, shadows: f32) -> Surface {
    let highlights = clamp_signed(highlights);
    let shadows = clamp_signed(shadows);
    let mut out = input.clone();
    if highlights == 0.0 && shadows == 0.0 {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let luma = luma(*pixel);
        let delta = shadows * 0.5 * (1.0 - luma) * (1.0 - luma) - highlights * 0.5 * luma * luma;
        let [r, g, b, _] = pixel.to_f32();
        out.pixels_mut()[index] = Rgba8::from_f32([
            color_channel(r + delta),
            color_channel(g + delta),
            color_channel(b + delta),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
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

// ---------------------------------------------------------------------------
// ColorBalance
// ---------------------------------------------------------------------------

#[test]
fn color_balance_reference_values_and_independent_reference() {
    // Black + red 1 -> (51, 0, 0).
    let black = Surface::new(2, 2, Rgba8::BLACK);
    let out = color_balance(&black, 1.0, 0.0, 0.0);
    for pixel in out.pixels() {
        assert_eq!((pixel.r, pixel.g, pixel.b), (51, 0, 0));
        assert_eq!(pixel.a, 255);
    }
    // Grey 128: +1 -> 179, -1 -> 77.
    let grey = Surface::new(2, 2, pixel(128, 128, 128, 77));
    assert_eq!(
        color_balance(&grey, 1.0, 0.0, 0.0).pixels()[0],
        pixel(179, 128, 128, 77)
    );
    assert_eq!(
        color_balance(&grey, -1.0, 0.0, 0.0).pixels()[0],
        pixel(77, 128, 128, 77)
    );
    // White +1 stays white; all channels shift independently.
    let white = Surface::new(1, 1, Rgba8::WHITE);
    assert_eq!(color_balance(&white, 1.0, 1.0, 1.0), white);
    assert_eq!(
        color_balance(&grey, 0.0, 1.0, -1.0).pixels()[0],
        pixel(128, 179, 77, 77)
    );
    // Independent reference over patterns and components incl. NaN/Inf/clamps.
    for (width, height, seed) in [(1u32, 1u32, 0u8), (5, 4, 1), (9, 7, 3), (13, 5, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for cyan_red in [
            -2.0f32,
            -1.0,
            -0.5,
            0.0,
            0.25,
            1.0,
            2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            for magenta_green in [-1.0f32, 0.0, 0.5, f32::NAN] {
                for yellow_blue in [-1.0f32, 0.0, 1.0, f32::INFINITY] {
                    let expected =
                        reference_color_balance(&input, cyan_red, magenta_green, yellow_blue);
                    let actual = color_balance(&input, cyan_red, magenta_green, yellow_blue);
                    assert_surfaces_equal(
                        &actual,
                        &expected,
                        &format!("cr{cyan_red} mg{magenta_green} yb{yellow_blue}"),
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
    // Zero/NaN components are no-ops (NaN clamps to 0 internally).
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(color_balance(&input, 0.0, 0.0, 0.0), input);
    assert_eq!(color_balance(&input, f32::NAN, f32::NAN, f32::NAN), input);
    // Metadata: mode 41 / label / serde / identity rules (raw exact zero).
    let default = EffectSpec::ColorBalance {
        cyan_red: 0.0,
        magenta_green: 0.0,
        yellow_blue: 0.0,
    };
    assert_eq!(default.mode_id(), 41);
    assert_eq!(default.label(), "Color Balance");
    assert_eq!(EffectSpec::from_mode_id(41), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(default.is_identity());
    assert!(
        !EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.01,
            yellow_blue: 0.0
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::ColorBalance {
            cyan_red: 0.5,
            magenta_green: -0.5,
            yellow_blue: 1.0,
        })
        .unwrap(),
        "{\"color_balance\":{\"cyan_red\":0.5,\"magenta_green\":-0.5,\"yellow_blue\":1.0}}"
    );
}

// ---------------------------------------------------------------------------
// HighlightsShadows
// ---------------------------------------------------------------------------

#[test]
fn highlights_shadows_reference_values_and_independent_reference() {
    // Black: shadows 1 lifts to 128, highlights 1 keeps 0.
    let black = Surface::new(2, 2, Rgba8::BLACK);
    assert_eq!(
        highlights_shadows(&black, 0.0, 1.0),
        Surface::new(2, 2, pixel(128, 128, 128, 255))
    );
    assert_eq!(highlights_shadows(&black, 1.0, 0.0), black);
    // White: highlights 1 pulls to 128, shadows 1 keeps 255.
    let white = Surface::new(1, 1, Rgba8::WHITE);
    assert_eq!(
        highlights_shadows(&white, 1.0, 0.0),
        Surface::new(1, 1, pixel(128, 128, 128, 255))
    );
    assert_eq!(highlights_shadows(&white, 0.0, 1.0), white);
    // Grey 128: shadows 1 -> 160, highlights 1 -> 96.
    let grey = Surface::new(1, 1, pixel(128, 128, 128, 77));
    assert_eq!(
        highlights_shadows(&grey, 0.0, 1.0).pixels()[0],
        pixel(160, 160, 160, 77)
    );
    assert_eq!(
        highlights_shadows(&grey, 1.0, 0.0).pixels()[0],
        pixel(96, 96, 96, 77)
    );
    // Independent reference over patterns and component grid incl. NaN/Inf.
    for (width, height, seed) in [(1u32, 1u32, 0u8), (5, 4, 1), (9, 7, 3), (13, 5, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for highlights in [
            -2.0f32,
            -1.0,
            -0.5,
            0.0,
            0.5,
            1.0,
            2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            for shadows in [
                -2.0f32,
                -1.0,
                -0.5,
                0.0,
                0.5,
                1.0,
                2.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
            ] {
                let expected = reference_highlights_shadows(&input, highlights, shadows);
                let actual = highlights_shadows(&input, highlights, shadows);
                assert_surfaces_equal(
                    &actual,
                    &expected,
                    &format!("highlights {highlights} shadows {shadows}"),
                );
                for (index, (source, result)) in
                    input.pixels().iter().zip(actual.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "alpha at pixel {index}");
                }
            }
        }
    }
    // Zero/NaN components are no-ops; NaN clamps to 0 internally.
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(highlights_shadows(&input, 0.0, 0.0), input);
    assert_eq!(highlights_shadows(&input, f32::NAN, f32::NAN), input);
    // Metadata: mode 42 / label / serde / identity rules.
    let default = EffectSpec::HighlightsShadows {
        highlights: 0.0,
        shadows: 0.0,
    };
    assert_eq!(default.mode_id(), 42);
    assert_eq!(default.label(), "Highlights & Shadows");
    assert_eq!(EffectSpec::from_mode_id(42), Some(default));
    assert!(default.is_identity());
    assert!(
        !EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: 0.01
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::HighlightsShadows {
            highlights: -0.5,
            shadows: 0.5,
        })
        .unwrap(),
        "{\"highlights_shadows\":{\"highlights\":-0.5,\"shadows\":0.5}}"
    );
}

#[test]
fn tone_effects_dispatch_keep_alpha_and_leave_the_input_untouched() {
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::ColorBalance {
            cyan_red: 0.5,
            magenta_green: -0.5,
            yellow_blue: 1.0,
        },
        EffectSpec::ColorBalance {
            cyan_red: -1.0,
            magenta_green: 1.0,
            yellow_blue: 0.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.5,
            shadows: -0.5,
        },
        EffectSpec::HighlightsShadows {
            highlights: 1.0,
            shadows: 1.0,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::ColorBalance {
                cyan_red,
                magenta_green,
                yellow_blue,
            } => color_balance(&input, cyan_red, magenta_green, yellow_blue),
            EffectSpec::HighlightsShadows {
                highlights,
                shadows,
            } => highlights_shadows(&input, highlights, shadows),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
        for (index, (source, result)) in input.pixels().iter().zip(out.pixels()).enumerate() {
            assert_eq!(source.a, result.a, "{spec:?} alpha at pixel {index}");
        }
    }
    // Empty surfaces stay empty; the identity branch preserves pixels exactly.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = color_balance(&empty, 1.0, 1.0, 1.0);
        assert_eq!((out.width(), out.height()), (width, height));
        let out = highlights_shadows(&empty, 1.0, 1.0);
        assert_eq!((out.width(), out.height()), (width, height));
    }
    assert_eq!(color_balance(&input, 0.0, 0.0, 0.0), input);
    assert_eq!(highlights_shadows(&input, 0.0, 0.0), input);
    // Spot-check a highlighted gradient: shadows lifts darks more than highlights.
    let ramp = Surface::from_pixels(
        3,
        1,
        vec![
            pixel(0, 0, 0, 255),
            pixel(128, 128, 128, 255),
            pixel(255, 255, 255, 255),
        ],
    )
    .expect("ramp");
    let lifted = highlights_shadows(&ramp, 0.0, 1.0);
    let damped = highlights_shadows(&ramp, 1.0, 0.0);
    assert!(lifted.get(Point::new(0, 0)).unwrap().r > 0);
    assert!(lifted.get(Point::new(2, 0)).unwrap().r == 255);
    assert!(damped.get(Point::new(0, 0)).unwrap().r == 0);
    assert!(damped.get(Point::new(2, 0)).unwrap().r < 255);
}

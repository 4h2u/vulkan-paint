//! CPU reference tests for `BlackAndWhite` (mode 35) and `MedianBlur` (mode 36),
//! task-239 / 37th effect.
//!
//! * BlackAndWhite: weights clamp to `[0, 2]` (NaN -> Rec.601 defaults),
//!   `sum = red+green+blue`; a degenerate `sum <= f32::EPSILON` falls back to
//!   Rec.601. `v = clamp((R·red + G·green + B·blue)/sum)` written to RGB; alpha
//!   byte-identical. Never a parameter-level identity.
//! * MedianBlur: per-channel `u8` median of a `(2r+1)²` square window with
//!   edge-repeat sampling, alpha copied from the source pixel. Radius clamps to
//!   `[1, 5]` (0→1); never an identity. Flat images stay byte-exact.

mod common;

use vpaint_core::{
    BLACK_AND_WHITE_DEFAULT_BLUE, BLACK_AND_WHITE_DEFAULT_GREEN, BLACK_AND_WHITE_DEFAULT_RED,
    BLACK_AND_WHITE_WEIGHT_MAX, EffectSpec, MEDIAN_BLUR_DEFAULT_RADIUS, MEDIAN_BLUR_MAX_RADIUS,
    MEDIAN_BLUR_MIN_RADIUS, Point, Rgba8, Surface, apply_effect, black_and_white, median_blur,
    sanitize_black_and_white_weight, sanitize_median_blur_radius,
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

fn sanitize_weight(weight: f32, default: f32) -> f32 {
    if weight.is_nan() {
        default
    } else {
        weight.clamp(0.0, BLACK_AND_WHITE_WEIGHT_MAX)
    }
}

fn reference_black_and_white(input: &Surface, red: f32, green: f32, blue: f32) -> Surface {
    let mut red = sanitize_weight(red, BLACK_AND_WHITE_DEFAULT_RED);
    let mut green = sanitize_weight(green, BLACK_AND_WHITE_DEFAULT_GREEN);
    let mut blue = sanitize_weight(blue, BLACK_AND_WHITE_DEFAULT_BLUE);
    let mut sum = red + green + blue;
    if sum <= f32::EPSILON {
        red = BLACK_AND_WHITE_DEFAULT_RED;
        green = BLACK_AND_WHITE_DEFAULT_GREEN;
        blue = BLACK_AND_WHITE_DEFAULT_BLUE;
        sum = red + green + blue;
    }
    let mut out = input.clone();
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        let value = ((r * red + g * green + b * blue) / sum).clamp(0.0, 1.0);
        out.pixels_mut()[index] =
            Rgba8::from_f32([value, value, value, f32::from(pixel.a) / 255.0]).with_alpha(pixel.a);
    }
    out
}

fn reference_median_blur(input: &Surface, radius: u32) -> Surface {
    let radius = sanitize_median_blur_radius(radius);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let (width, height) = (input.width() as i64, input.height() as i64);
    let reach = i64::from(radius);
    for y in 0..height {
        for x in 0..width {
            let mut red = Vec::new();
            let mut green = Vec::new();
            let mut blue = Vec::new();
            for dy in -reach..=reach {
                let sample_y = (y + dy).clamp(0, height - 1) as usize;
                for dx in -reach..=reach {
                    let sample_x = (x + dx).clamp(0, width - 1) as usize;
                    let sample = input.pixels()[sample_y * width as usize + sample_x];
                    red.push(sample.r);
                    green.push(sample.g);
                    blue.push(sample.b);
                }
            }
            red.sort_unstable();
            green.sort_unstable();
            blue.sort_unstable();
            let middle = red.len() / 2;
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(
                red[middle],
                green[middle],
                blue[middle],
                input.pixels()[index].a,
            );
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

// ---------------------------------------------------------------------------
// BlackAndWhite
// ---------------------------------------------------------------------------

#[test]
fn black_and_white_matches_reference_values_and_weights() {
    assert_eq!(BLACK_AND_WHITE_WEIGHT_MAX, 2.0);
    let image = Surface::new(3, 2, pixel(200, 100, 50, 77));
    // Default Rec.601 weights -> 124.
    let out = black_and_white(
        &image,
        BLACK_AND_WHITE_DEFAULT_RED,
        BLACK_AND_WHITE_DEFAULT_GREEN,
        BLACK_AND_WHITE_DEFAULT_BLUE,
    );
    for pixel in out.pixels() {
        assert_eq!((pixel.r, pixel.g, pixel.b), (124, 124, 124));
        assert_eq!(pixel.a, 77, "alpha must be byte-identical");
    }
    // Weights (1,0,0) -> 200; (2,1,1) -> 138; (0,0,0) -> Rec.601 fallback 124.
    assert_eq!(black_and_white(&image, 1.0, 0.0, 0.0).pixels()[0].r, 200);
    assert_eq!(black_and_white(&image, 2.0, 1.0, 1.0).pixels()[0].r, 138);
    assert_eq!(black_and_white(&image, 0.0, 0.0, 0.0).pixels()[0].r, 124);
    // Grey stays grey for any non-degenerate weight set.
    let grey = Surface::new(4, 4, pixel(128, 128, 128, 255));
    for (red, green, blue) in [
        (0.299f32, 0.587f32, 0.114f32),
        (1.0, 0.0, 0.0),
        (2.0, 2.0, 2.0),
    ] {
        let out = black_and_white(&grey, red, green, blue);
        assert!(
            out.pixels().iter().all(|pixel| pixel.r == 128),
            "grey {red}/{green}/{blue}"
        );
    }
    // Independent reference over patterns and weight grid incl. NaN/clamps.
    for (width, height, seed) in [(1u32, 1u32, 0u8), (7, 5, 1), (13, 7, 3)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for (red, green, blue) in [
            (0.299f32, 0.587f32, 0.114f32),
            (1.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 1.0),
            (2.0, 1.0, 1.0),
            (0.25, 0.5, 0.25),
            (0.0, 0.0, 0.0),
            (f32::NAN, f32::NAN, f32::NAN),
            (-1.0, 5.0, f32::INFINITY),
        ] {
            let expected = reference_black_and_white(&input, red, green, blue);
            let actual = black_and_white(&input, red, green, blue);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} weights {red}/{green}/{blue}"),
            );
        }
    }
    // Weight sanitizing: NaN -> defaults, clamp 0..2.
    assert_eq!(sanitize_black_and_white_weight(f32::NAN, 0.4), 0.4);
    assert_eq!(sanitize_black_and_white_weight(-1.0, 0.4), 0.0);
    assert_eq!(sanitize_black_and_white_weight(5.0, 0.4), 2.0);
    // Metadata: mode 35 / label / serde / never identity.
    let default = EffectSpec::BlackAndWhite {
        red: BLACK_AND_WHITE_DEFAULT_RED,
        green: BLACK_AND_WHITE_DEFAULT_GREEN,
        blue: BLACK_AND_WHITE_DEFAULT_BLUE,
    };
    assert_eq!(default.mode_id(), 35);
    assert_eq!(default.label(), "Black & White");
    assert_eq!(EffectSpec::from_mode_id(35), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(!default.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"black_and_white\":{\"red\":0.299,\"green\":0.587,\"blue\":0.114}}"
    );
}

// ---------------------------------------------------------------------------
// MedianBlur
// ---------------------------------------------------------------------------

#[test]
fn median_blur_matches_the_independent_median_reference() {
    assert_eq!(MEDIAN_BLUR_MIN_RADIUS, 1);
    assert_eq!(MEDIAN_BLUR_MAX_RADIUS, 5);
    assert_eq!(MEDIAN_BLUR_DEFAULT_RADIUS, 2);
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for radius in [0u32, 1, 2, 3, 5, 6, 100] {
            let expected = reference_median_blur(&input, radius);
            let actual = median_blur(&input, radius);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} radius {radius}"),
            );
            // Alpha is copied from the source pixel.
            for (index, (source, result)) in input.pixels().iter().zip(actual.pixels()).enumerate()
            {
                assert_eq!(source.a, result.a, "alpha at pixel {index}");
            }
        }
    }
    // radius 0 == radius 1.
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(median_blur(&input, 0), median_blur(&input, 1));
    assert_eq!(sanitize_median_blur_radius(0), 1);
    assert_eq!(sanitize_median_blur_radius(100), 5);
    assert_eq!(sanitize_median_blur_radius(3), 3);
}

#[test]
fn median_blur_flat_and_impulse_cases() {
    // Flat images are byte-exact for every radius (incl. alpha).
    let flat = Surface::new(7, 5, pixel(64, 100, 200, 77));
    for radius in [0u32, 1, 2, 3, 5] {
        assert_eq!(median_blur(&flat, radius), flat, "flat radius {radius}");
    }
    // Single white impulse on a 5x5 black canvas: the median is always black.
    for radius in [1u32, 2, 3] {
        let mut image = Surface::new(5, 5, Rgba8::BLACK);
        image.set(Point::new(2, 2), Rgba8::WHITE);
        let out = median_blur(&image, radius);
        assert!(
            out.pixels()
                .iter()
                .all(|pixel| pixel.to_array() == [0, 0, 0, 255]),
            "impulse radius {radius} must be completely black"
        );
    }
    // 3x1 example: per-channel medians are taken per column window.
    let row = surface_of(
        3,
        1,
        vec![
            pixel(0, 255, 10, 255),
            pixel(255, 0, 20, 255),
            pixel(0, 0, 30, 255),
        ],
    );
    let out = median_blur(&row, 1);
    assert_surfaces_equal(&out, &reference_median_blur(&row, 1), "3x1 row");
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = median_blur(&empty, 2);
        assert_eq!((out.width(), out.height()), (width, height));
    }
    // Metadata: mode 36 / label / serde / never identity.
    let spec = EffectSpec::MedianBlur {
        radius: MEDIAN_BLUR_DEFAULT_RADIUS,
    };
    assert_eq!(spec.mode_id(), 36);
    assert_eq!(spec.label(), "Median Blur");
    assert_eq!(
        EffectSpec::from_mode_id(36),
        Some(EffectSpec::MedianBlur { radius: 2 })
    );
    assert!(!spec.is_identity());
    assert_eq!(
        serde_json::to_string(&spec).unwrap(),
        "{\"median_blur\":{\"radius\":2}}"
    );
}

#[test]
fn bw_and_median_dispatch_without_mutating_the_input() {
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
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
        EffectSpec::MedianBlur { radius: 1 },
        EffectSpec::MedianBlur { radius: 5 },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::BlackAndWhite { red, green, blue } => {
                black_and_white(&input, red, green, blue)
            }
            EffectSpec::MedianBlur { radius } => median_blur(&input, radius),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
        // Both effects preserve alpha byte-identically.
        for (index, (source, result)) in input.pixels().iter().zip(out.pixels()).enumerate() {
            assert_eq!(source.a, result.a, "{spec:?} alpha at pixel {index}");
        }
    }
}

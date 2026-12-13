//! CPU reference tests for `SurfaceBlur` (mode 37) and `RedEyeRemoval`
//! (mode 38), task-248 / 39th effect.
//!
//! * SurfaceBlur: `luma255 = 255·(0.299r+0.587g+0.114b)`; for every pixel the
//!   `(2r+1)²` window (edge-repeat) averages RGB over neighbours whose luma
//!   differs from the centre by at most `threshold` (the centre always counts);
//!   only RGB is averaged (f32 sum/count, rounded once), alpha byte-identical.
//!   Radius clamps 1…5 (0→1); never an identity.
//! * RedEyeRemoval: `redness = (R − max(G,B))/255`; for `redness > 0.15`,
//!   `t = clamp((redness−0.15)/0.85)·amount` and
//!   `R' = round(R·(1−t) + ((G+B)/2)·t)`; G/B/alpha unchanged. Amount 0…1
//!   (NaN→1); identity exactly `amount <= 0`.

mod common;

use vpaint_core::{
    EffectSpec, Point, RED_EYE_DEFAULT_AMOUNT, Rgba8, SURFACE_BLUR_DEFAULT_RADIUS,
    SURFACE_BLUR_DEFAULT_THRESHOLD, SURFACE_BLUR_MAX_RADIUS, SURFACE_BLUR_MIN_RADIUS, Surface,
    apply_effect, luma, red_eye_removal, sanitize_red_eye_amount, sanitize_surface_blur_radius,
    surface_blur,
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

fn luma255(pixel: Rgba8) -> f32 {
    luma(pixel) * 255.0
}

fn reference_surface_blur(input: &Surface, radius: u32, threshold: u8) -> Surface {
    let radius = sanitize_surface_blur_radius(radius);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let (width, height) = (input.width() as i64, input.height() as i64);
    let reach = i64::from(radius);
    let threshold = f32::from(threshold);
    let plane: Vec<f32> = input.pixels().iter().map(|pixel| luma255(*pixel)).collect();
    let luma_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        plane[y * width as usize + x]
    };
    for y in 0..height {
        for x in 0..width {
            let centre_luma = luma_at(x, y);
            let mut sum = [0.0f32; 3];
            let mut count = 0.0f32;
            for dy in -reach..=reach {
                let sample_y = (y + dy).clamp(0, height - 1) as usize;
                for dx in -reach..=reach {
                    let sample_x = (x + dx).clamp(0, width - 1) as usize;
                    if (luma_at(x + dx, y + dy) - centre_luma).abs() > threshold {
                        continue;
                    }
                    let [r, g, b, _] =
                        input.pixels()[sample_y * width as usize + sample_x].to_f32();
                    sum[0] += r;
                    sum[1] += g;
                    sum[2] += b;
                    count += 1.0;
                }
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = if count > 0.0 {
                Rgba8::from_f32([
                    sum[0] / count,
                    sum[1] / count,
                    sum[2] / count,
                    f32::from(alpha) / 255.0,
                ])
                .with_alpha(alpha)
            } else {
                input.pixels()[index]
            };
        }
    }
    out
}

fn reference_red_eye(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        RED_EYE_DEFAULT_AMOUNT
    } else {
        amount.clamp(0.0, 1.0)
    };
    let mut out = input.clone();
    if amount <= 0.0 {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let red = f32::from(pixel.r);
        let green = f32::from(pixel.g);
        let blue = f32::from(pixel.b);
        let redness = (red - green.max(blue)) / 255.0;
        if redness <= 0.15 {
            continue;
        }
        let t = ((redness - 0.15) / 0.85).clamp(0.0, 1.0) * amount;
        let replacement = (green + blue) / 2.0;
        let new_red = (red * (1.0 - t) + replacement * t)
            .round()
            .clamp(0.0, 255.0) as u8;
        out.pixels_mut()[index] = Rgba8::new(new_red, pixel.g, pixel.b, pixel.a);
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
// SurfaceBlur
// ---------------------------------------------------------------------------

#[test]
fn surface_blur_reference_impulse_and_luma_threshold_cases() {
    assert_eq!(SURFACE_BLUR_MIN_RADIUS, 1);
    assert_eq!(SURFACE_BLUR_MAX_RADIUS, 5);
    assert_eq!(SURFACE_BLUR_DEFAULT_RADIUS, 2);
    assert_eq!(SURFACE_BLUR_DEFAULT_THRESHOLD, 32);

    // 5x5 black canvas with a white impulse, threshold 255 (all neighbours).
    let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
    impulse.set(Point::new(2, 2), Rgba8::WHITE);
    assert_eq!(
        surface_blur(&impulse, 1, 255).get(Point::new(2, 2)),
        Some(pixel(28, 28, 28, 255)),
        "radius 1: 255/9 = 28.3 -> 28"
    );
    assert_eq!(
        surface_blur(&impulse, 2, 255).get(Point::new(2, 2)),
        Some(pixel(10, 10, 10, 255)),
        "radius 2: 255/25 = 10.2 -> 10"
    );
    // threshold 0 leaves the impulse untouched (only the centre qualifies).
    assert_eq!(surface_blur(&impulse, 2, 0), impulse);

    // 3x1 grey row 100/110/100: threshold 10 averages, threshold 9 does not.
    let row = surface_of(
        3,
        1,
        vec![
            pixel(100, 100, 100, 255),
            pixel(110, 110, 110, 255),
            pixel(100, 100, 100, 255),
        ],
    );
    let included = surface_blur(&row, 1, 10);
    assert_eq!(
        included.get(Point::new(1, 0)).unwrap().r,
        103,
        "mean of 100/110/100"
    );
    let excluded = surface_blur(&row, 1, 9);
    assert_eq!(excluded.get(Point::new(1, 0)).unwrap().r, 110);
    assert_eq!(excluded.get(Point::new(0, 0)).unwrap().r, 100);
    // Flat images are byte-exact.
    let flat = Surface::new(7, 5, pixel(64, 100, 200, 77));
    for (radius, threshold) in [(1u32, 0u8), (2, 32), (5, 255)] {
        assert_eq!(surface_blur(&flat, radius, threshold), flat);
    }
}

#[test]
fn surface_blur_matches_the_independent_reference() {
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for radius in [0u32, 1, 2, 3, 5, 6, 100] {
            for threshold in [0u8, 1, 10, 32, 64, 128, 255] {
                let expected = reference_surface_blur(&input, radius, threshold);
                let actual = surface_blur(&input, radius, threshold);
                assert_surfaces_equal(
                    &actual,
                    &expected,
                    &format!("{width}x{height} radius {radius} threshold {threshold}"),
                );
                for (index, (source, result)) in
                    input.pixels().iter().zip(actual.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "alpha at pixel {index}");
                }
            }
        }
    }
    // Sanitizers: radius 0 -> 1, clamp 1..=5.
    assert_eq!(sanitize_surface_blur_radius(0), 1);
    assert_eq!(sanitize_surface_blur_radius(1), 1);
    assert_eq!(sanitize_surface_blur_radius(5), 5);
    assert_eq!(sanitize_surface_blur_radius(100), 5);
    // Metadata: mode 37 / label / serde / never identity.
    let default = EffectSpec::SurfaceBlur {
        radius: SURFACE_BLUR_DEFAULT_RADIUS,
        threshold: SURFACE_BLUR_DEFAULT_THRESHOLD,
    };
    assert_eq!(default.mode_id(), 37);
    assert_eq!(default.label(), "Surface Blur");
    assert_eq!(EffectSpec::from_mode_id(37), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(!default.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"surface_blur\":{\"radius\":2,\"threshold\":32}}"
    );
}

// ---------------------------------------------------------------------------
// RedEyeRemoval
// ---------------------------------------------------------------------------

#[test]
fn red_eye_removal_reference_values_and_independent_reference() {
    assert_eq!(RED_EYE_DEFAULT_AMOUNT, 1.0);
    let red = Surface::new(2, 2, pixel(200, 50, 50, 77));
    // amount 1 -> 123; amount 0.5 -> 161; G/B/alpha unchanged.
    assert_eq!(
        red_eye_removal(&red, 1.0).pixels()[0],
        pixel(123, 50, 50, 77)
    );
    assert_eq!(
        red_eye_removal(&red, 0.5).pixels()[0],
        pixel(161, 50, 50, 77)
    );
    // Lower red contrast: (200,100,50) -> 164.
    let softer = Surface::new(1, 1, pixel(200, 100, 50, 255));
    assert_eq!(
        red_eye_removal(&softer, 1.0).pixels()[0],
        pixel(164, 100, 50, 255)
    );
    // redness <= 0.15 is untouched; borderline (145,100,100) -> 144.
    let unchanged = Surface::new(1, 1, pixel(138, 100, 100, 255));
    assert_eq!(red_eye_removal(&unchanged, 1.0), unchanged);
    let borderline = Surface::new(1, 1, pixel(145, 100, 100, 255));
    assert_eq!(
        red_eye_removal(&borderline, 1.0).pixels()[0],
        pixel(144, 100, 100, 255)
    );
    // Independent reference over patterns and amounts incl. NaN/clamps.
    for (width, height, seed) in [(1u32, 1u32, 0u8), (5, 4, 1), (9, 7, 3), (13, 5, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for amount in [
            0.0f32,
            0.1,
            0.25,
            0.5,
            0.75,
            1.0,
            -1.0,
            2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let expected = reference_red_eye(&input, amount);
            let actual = red_eye_removal(&input, amount);
            assert_surfaces_equal(&actual, &expected, &format!("amount {amount}"));
            for (index, (source, result)) in input.pixels().iter().zip(actual.pixels()).enumerate()
            {
                assert_eq!(source.a, result.a, "alpha at pixel {index}");
                assert_eq!(
                    (source.g, source.b),
                    (result.g, result.b),
                    "G/B at pixel {index}"
                );
            }
        }
    }
    // Identity: amount <= 0 (NaN sanitizes to 1, not an identity).
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(red_eye_removal(&input, 0.0), input);
    assert_eq!(red_eye_removal(&input, -1.0), input);
    assert_eq!(
        red_eye_removal(&input, f32::NAN),
        red_eye_removal(&input, 1.0)
    );
    assert_eq!(sanitize_red_eye_amount(f32::NAN), 1.0);
    assert_eq!(sanitize_red_eye_amount(-1.0), 0.0);
    assert_eq!(sanitize_red_eye_amount(5.0), 1.0);
    // Metadata: mode 38 / label / serde / identity rules.
    let default = EffectSpec::RedEyeRemoval {
        amount: RED_EYE_DEFAULT_AMOUNT,
    };
    assert_eq!(default.mode_id(), 38);
    assert_eq!(default.label(), "Red Eye Removal");
    assert_eq!(EffectSpec::from_mode_id(38), Some(default));
    assert!(!default.is_identity());
    assert!(EffectSpec::RedEyeRemoval { amount: 0.0 }.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"red_eye_removal\":{\"amount\":1.0}}"
    );
}

#[test]
fn surface_blur_and_red_eye_dispatch_keep_alpha() {
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::SurfaceBlur {
            radius: 2,
            threshold: 32,
        },
        EffectSpec::SurfaceBlur {
            radius: 5,
            threshold: 255,
        },
        EffectSpec::RedEyeRemoval { amount: 0.5 },
        EffectSpec::RedEyeRemoval { amount: 1.0 },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::SurfaceBlur { radius, threshold } => {
                surface_blur(&input, radius, threshold)
            }
            EffectSpec::RedEyeRemoval { amount } => red_eye_removal(&input, amount),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
        for (index, (source, result)) in input.pixels().iter().zip(out.pixels()).enumerate() {
            assert_eq!(source.a, result.a, "{spec:?} alpha at pixel {index}");
        }
    }
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = surface_blur(&empty, 2, 32);
        assert_eq!((out.width(), out.height()), (width, height));
        let out = red_eye_removal(&empty, 1.0);
        assert_eq!((out.width(), out.height()), (width, height));
    }
}

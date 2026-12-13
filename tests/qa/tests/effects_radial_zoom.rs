//! CPU reference tests for `RadialBlur` (mode 31) and `ZoomBlur` (mode 32),
//! task-229 / 33rd effect.
//!
//! Both use `BLUR_SAMPLE_COUNT = 16` nearest-neighbour samples around the centre
//! `((w−1)/2, (h−1)/2)`: radial rotates the radius vector by `t·angle`
//! (`t = k/15`, screen coordinates, positive rotation), zoom samples
//! `c + v·(1 − t·amount)`. Sampling rounds with `NEAREST_SAMPLE_BIAS`
//! (`+1e-4`, deterministic `.5` tie-break) and clamps to the surface; **RGBA is
//! averaged (alpha included)** and quantized with `Rgba8::from_f32`. Angle
//! clamps 0…360 (NaN→15), amount 0…1 (NaN→0.1); `<= 0` is a byte-exact clone
//! (identity). Flat/1×1 images are byte-exact and deterministic.

mod common;

use vpaint_core::{
    BLUR_SAMPLE_COUNT, EffectSpec, NEAREST_SAMPLE_BIAS, Point, RADIAL_BLUR_ANGLE_MAX,
    RADIAL_BLUR_DEFAULT_ANGLE, Rgba8, Surface, ZOOM_BLUR_AMOUNT_MAX, ZOOM_BLUR_DEFAULT_AMOUNT,
    apply_effect, radial_blur, sanitize_radial_blur_angle, sanitize_zoom_blur_amount, zoom_blur,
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
// Independent sampling/averaging reference
// ---------------------------------------------------------------------------

fn reference_sample_nearest(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let index_x = ((x + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width - 1) as usize;
    let index_y = ((y + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height - 1) as usize;
    surface.pixels()[index_y * width as usize + index_x]
}

fn reference_average(surface: &Surface, coordinates: impl Iterator<Item = (f32, f32)>) -> Rgba8 {
    let mut sum = [0.0f32; 4];
    let mut count = 0.0f32;
    for (x, y) in coordinates.take(BLUR_SAMPLE_COUNT as usize) {
        let [r, g, b, a] = reference_sample_nearest(surface, x, y).to_f32();
        sum[0] += r;
        sum[1] += g;
        sum[2] += b;
        sum[3] += a;
        count += 1.0;
    }
    Rgba8::from_f32([
        sum[0] / count,
        sum[1] / count,
        sum[2] / count,
        sum[3] / count,
    ])
}

fn reference_radial_blur(input: &Surface, angle_degrees: f32) -> Surface {
    let angle_degrees = if angle_degrees.is_nan() {
        RADIAL_BLUR_DEFAULT_ANGLE
    } else {
        angle_degrees.clamp(0.0, RADIAL_BLUR_ANGLE_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || angle_degrees <= 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let last = (BLUR_SAMPLE_COUNT - 1) as f32;
    let angle = angle_degrees.to_radians();
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let position = y as usize * width as usize + x as usize;
            out.pixels_mut()[position] = reference_average(
                input,
                (0..BLUR_SAMPLE_COUNT as usize).map(|step| {
                    let t = step as f32 / last;
                    let (sin, cos) = (t * angle).sin_cos();
                    (
                        centre_x + vector_x * cos - vector_y * sin,
                        centre_y + vector_x * sin + vector_y * cos,
                    )
                }),
            );
        }
    }
    out
}

fn reference_zoom_blur(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        ZOOM_BLUR_DEFAULT_AMOUNT
    } else {
        amount.clamp(0.0, ZOOM_BLUR_AMOUNT_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || amount <= 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let last = (BLUR_SAMPLE_COUNT - 1) as f32;
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let position = y as usize * width as usize + x as usize;
            out.pixels_mut()[position] = reference_average(
                input,
                (0..BLUR_SAMPLE_COUNT as usize).map(|step| {
                    let factor = 1.0 - (step as f32 / last) * amount;
                    (centre_x + vector_x * factor, centre_y + vector_y * factor)
                }),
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
// References / flat / centre / alpha
// ---------------------------------------------------------------------------

#[test]
fn radial_blur_matches_the_independent_reference() {
    assert_eq!(BLUR_SAMPLE_COUNT, 16);
    assert_eq!(RADIAL_BLUR_ANGLE_MAX, 360.0);
    assert_eq!(RADIAL_BLUR_DEFAULT_ANGLE, 15.0);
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
            0.5,
            15.0,
            45.0,
            90.0,
            180.0,
            270.0,
            360.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1000.0,
            -1.0,
        ] {
            let expected = reference_radial_blur(&input, angle);
            let actual = radial_blur(&input, angle);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} radial angle {angle}"),
            );
        }
    }
    // Sanitizing constants/behaviour.
    assert_eq!(sanitize_radial_blur_angle(f32::NAN), 15.0);
    assert_eq!(sanitize_radial_blur_angle(-1.0), 0.0);
    assert_eq!(sanitize_radial_blur_angle(1000.0), 360.0);
    assert_eq!(sanitize_radial_blur_angle(45.0), 45.0);
    // 1000 clamps to 360: identical outputs; -1 clamps to 0 = identity.
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(radial_blur(&input, 1000.0), radial_blur(&input, 360.0));
    assert_eq!(radial_blur(&input, -1.0), input);
}

#[test]
fn zoom_blur_matches_the_independent_reference() {
    assert_eq!(ZOOM_BLUR_AMOUNT_MAX, 1.0);
    assert_eq!(ZOOM_BLUR_DEFAULT_AMOUNT, 0.1);
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 3, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for amount in [
            0.0f32,
            0.05,
            0.1,
            0.25,
            0.5,
            1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1000.0,
            -1.0,
        ] {
            let expected = reference_zoom_blur(&input, amount);
            let actual = zoom_blur(&input, amount);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} zoom amount {amount}"),
            );
        }
    }
    assert_eq!(sanitize_zoom_blur_amount(f32::NAN), 0.1);
    assert_eq!(sanitize_zoom_blur_amount(-1.0), 0.0);
    assert_eq!(sanitize_zoom_blur_amount(1000.0), 1.0);
    assert_eq!(sanitize_zoom_blur_amount(0.25), 0.25);
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(zoom_blur(&input, 1000.0), zoom_blur(&input, 1.0));
    assert_eq!(zoom_blur(&input, -1.0), input);
}

#[test]
fn flat_one_pixel_and_centre_pixels_are_stable() {
    for (width, height) in [(1u32, 1u32), (7, 5), (8, 4)] {
        let flat = Surface::new(width, height, pixel(64, 100, 200, 77));
        for angle in [0.0f32, 15.0, 90.0, 360.0, f32::NAN] {
            assert_eq!(
                radial_blur(&flat, angle),
                flat,
                "flat radial {width}x{height} {angle}"
            );
        }
        for amount in [0.0f32, 0.1, 0.5, 1.0, f32::NAN] {
            assert_eq!(
                zoom_blur(&flat, amount),
                flat,
                "flat zoom {width}x{height} {amount}"
            );
        }
    }
    // Odd-sized centre pixel has vector 0 -> all 16 samples are the centre.
    let mut gradient = surface_of(5, 5, pattern(5, 5, 7));
    gradient.set(Point::new(2, 2), pixel(1, 2, 3, 4));
    for angle in [15.0f32, 90.0, 360.0] {
        let out = radial_blur(&gradient, angle);
        assert_eq!(
            out.get(Point::new(2, 2)),
            Some(pixel(1, 2, 3, 4)),
            "radial centre angle {angle}"
        );
    }
    for amount in [0.1f32, 0.5, 1.0] {
        let out = zoom_blur(&gradient, amount);
        assert_eq!(
            out.get(Point::new(2, 2)),
            Some(pixel(1, 2, 3, 4)),
            "zoom centre amount {amount}"
        );
    }
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(
            (
                radial_blur(&empty, 90.0).width(),
                radial_blur(&empty, 90.0).height()
            ),
            (width, height)
        );
        assert_eq!(
            (
                zoom_blur(&empty, 0.5).width(),
                zoom_blur(&empty, 0.5).height()
            ),
            (width, height)
        );
    }
}

#[test]
fn radial_and_zoom_average_alpha_and_are_deterministic() {
    // Checkerboard alpha 0/255; the sampled average must land strictly between.
    let mut surface = Surface::transparent(5, 5);
    for y in 0..5 {
        for x in 0..5 {
            surface.set(
                Point::new(x, y),
                pixel(
                    if (x + y) % 2 == 0 { 255 } else { 0 },
                    (x * 20) as u8,
                    (y * 30) as u8,
                    if (x + y) % 2 == 0 { 255 } else { 0 },
                ),
            );
        }
    }
    let radial = radial_blur(&surface, 180.0);
    let zoom = zoom_blur(&surface, 0.75);
    let intermediate = |output: &Surface| {
        output
            .pixels()
            .iter()
            .filter(|pixel| pixel.a > 0 && pixel.a < 255)
            .count()
    };
    assert!(
        intermediate(&radial) > 0,
        "radial blur must average alpha (not byte-preserving)"
    );
    assert!(
        intermediate(&zoom) > 0,
        "zoom blur must average alpha (not byte-preserving)"
    );
    // Deterministic and independent of repeated calls.
    assert_eq!(radial_blur(&surface, 180.0), radial);
    assert_eq!(zoom_blur(&surface, 0.75), zoom);
    // Alpha is part of the 16-sample average: compare with the reference.
    assert_surfaces_equal(
        &radial,
        &reference_radial_blur(&surface, 180.0),
        "radial alpha",
    );
    assert_surfaces_equal(&zoom, &reference_zoom_blur(&surface, 0.75), "zoom alpha");
}

#[test]
fn blur_metadata_sanitizers_and_dispatch() {
    assert_eq!(NEAREST_SAMPLE_BIAS, 1e-4);
    assert_eq!(EffectSpec::RadialBlur { angle_degrees: 0.0 }.mode_id(), 31);
    assert_eq!(
        EffectSpec::RadialBlur {
            angle_degrees: 15.0
        }
        .label(),
        "Radial Blur"
    );
    assert_eq!(
        EffectSpec::from_mode_id(31),
        Some(EffectSpec::RadialBlur {
            angle_degrees: 15.0
        })
    );
    assert_eq!(EffectSpec::ZoomBlur { amount: 0.0 }.mode_id(), 32);
    assert_eq!(EffectSpec::ZoomBlur { amount: 0.1 }.label(), "Zoom Blur");
    assert_eq!(
        EffectSpec::from_mode_id(32),
        Some(EffectSpec::ZoomBlur { amount: 0.1 })
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&EffectSpec::RadialBlur {
            angle_degrees: 45.0
        })
        .unwrap(),
        "{\"radial_blur\":{\"angle_degrees\":45.0}}"
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::ZoomBlur { amount: 0.25 }).unwrap(),
        "{\"zoom_blur\":{\"amount\":0.25}}"
    );
    // Identity rules: angle/amount <= 0 only.
    assert!(EffectSpec::RadialBlur { angle_degrees: 0.0 }.is_identity());
    assert!(
        EffectSpec::RadialBlur {
            angle_degrees: -5.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::RadialBlur {
            angle_degrees: 0.01
        }
        .is_identity()
    );
    assert!(EffectSpec::ZoomBlur { amount: 0.0 }.is_identity());
    assert!(EffectSpec::ZoomBlur { amount: -1.0 }.is_identity());
    assert!(!EffectSpec::ZoomBlur { amount: 0.01 }.is_identity());
    // Dispatch through apply_effect equals the direct functions, input unchanged.
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::RadialBlur {
            angle_degrees: 45.0,
        },
        EffectSpec::RadialBlur {
            angle_degrees: 360.0,
        },
        EffectSpec::ZoomBlur { amount: 0.25 },
        EffectSpec::ZoomBlur { amount: 1.0 },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::RadialBlur { angle_degrees } => radial_blur(&input, angle_degrees),
            EffectSpec::ZoomBlur { amount } => zoom_blur(&input, amount),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
}

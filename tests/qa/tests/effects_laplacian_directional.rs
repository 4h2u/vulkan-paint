//! CPU reference tests for the additive effects `SharpenLaplacian` (mode 29)
//! and `DirectionalEmboss` (mode 30), task-224.
//!
//! * SharpenLaplacian: 4-neighbour Laplacian per RGB channel:
//!   `c' = clamp(c + amount * (4c - l - r - u - d))` on normalized sRGB values
//!   (edge-repeat); amount clamps to `[0, 10]` (NaN→0), `amount <= 0` is a
//!   byte-exact clone. Alpha byte-identical.
//! * DirectionalEmboss: luma difference along a direction:
//!   `ox=round(cos θ)`, `oy=round(sin θ)`, `v = clamp(128 + (luma(x-ox,y-oy) −
//!   luma(x+ox,y+oy)) * strength)` on 0…255 luma (edge-repeat); output grey RGB,
//!   source alpha preserved. angle 0…360 (NaN→45), strength 0…10 (NaN→1);
//!   never an identity.

mod common;

use vpaint_core::{
    DIRECTIONAL_EMBOSS_ANGLE_MAX, DIRECTIONAL_EMBOSS_DEFAULT_ANGLE,
    DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH, DIRECTIONAL_EMBOSS_STRENGTH_MAX, EffectSpec,
    LAPLACIAN_SHARPEN_AMOUNT_MAX, LAPLACIAN_SHARPEN_DEFAULT_AMOUNT, Point, Rgba8, Surface,
    apply_effect, directional_emboss, luma, sanitize_directional_emboss_angle,
    sanitize_directional_emboss_strength, sanitize_laplacian_sharpen_amount, sharpen_laplacian,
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
                if (x + y) % 3 == 0 {
                    seed
                } else {
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8
                },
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

fn reference_sharpen_laplacian(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(0.0, LAPLACIAN_SHARPEN_AMOUNT_MAX)
    };
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let channels = |x: i64, y: i64| -> [f32; 3] {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        let [r, g, b, _] = input.pixels()[y * width as usize + x].to_f32();
        [r, g, b]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let centre = channels(x, y);
            let left = channels(x - 1, y);
            let right = channels(x + 1, y);
            let up = channels(x, y - 1);
            let down = channels(x, y + 1);
            let mut result = [0.0f32; 3];
            for channel in 0..3 {
                let laplacian = 4.0 * centre[channel]
                    - left[channel]
                    - right[channel]
                    - up[channel]
                    - down[channel];
                result[channel] = (centre[channel] + amount * laplacian).clamp(0.0, 1.0);
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] =
                Rgba8::from_f32([result[0], result[1], result[2], f32::from(alpha) / 255.0])
                    .with_alpha(alpha);
        }
    }
    out
}

fn reference_directional_emboss(input: &Surface, angle: f32, strength: f32) -> Surface {
    let angle = if angle.is_nan() {
        DIRECTIONAL_EMBOSS_DEFAULT_ANGLE
    } else {
        angle.clamp(0.0, DIRECTIONAL_EMBOSS_ANGLE_MAX)
    };
    let strength = if strength.is_nan() {
        DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH
    } else {
        strength.clamp(0.0, DIRECTIONAL_EMBOSS_STRENGTH_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let (sin, cos) = angle.to_radians().sin_cos();
    let offset_x = cos.round() as i64;
    let offset_y = sin.round() as i64;
    let plane: Vec<f32> = input
        .pixels()
        .iter()
        .map(|pixel| luma(*pixel) * 255.0)
        .collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        plane[y * width as usize + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let minus = sample(x - offset_x, y - offset_y);
            let plus = sample(x + offset_x, y + offset_y);
            let value = (128.0 + (minus - plus) * strength).clamp(0.0, 255.0);
            let grey = value.round().clamp(0.0, 255.0) as u8;
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(grey, grey, grey, alpha);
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
// SharpenLaplacian
// ---------------------------------------------------------------------------

#[test]
fn sharpen_laplacian_reference_pixels_and_flat_identity() {
    assert_eq!(LAPLACIAN_SHARPEN_AMOUNT_MAX, 10.0);
    assert_eq!(LAPLACIAN_SHARPEN_DEFAULT_AMOUNT, 1.0);
    // 5x5 grey 128 with a white centre.
    let mut image = Surface::new(5, 5, pixel(128, 128, 128, 200));
    image.set(Point::new(2, 2), pixel(255, 255, 255, 200));
    let out = sharpen_laplacian(&image, 1.0);
    assert_eq!(out.get(Point::new(2, 2)), Some(pixel(255, 255, 255, 200)));
    // The adjacent 128-pixel becomes 1 (edge darkening) at amount 1 and 65 at 0.5.
    assert_eq!(out.get(Point::new(1, 2)).unwrap().r, 1);
    assert_eq!(out.get(Point::new(1, 2)).unwrap().a, 200);
    let half = sharpen_laplacian(&image, 0.5);
    assert_eq!(half.get(Point::new(1, 2)).unwrap().r, 65);
    // Flat images are byte-exact for every amount (and alpha is preserved).
    let flat = Surface::new(7, 5, pixel(64, 100, 200, 77));
    for amount in [0.0f32, 0.25, 1.0, 5.0, 10.0, f32::NAN, -3.0] {
        assert_eq!(sharpen_laplacian(&flat, amount), flat, "flat {amount}");
    }
}

#[test]
fn sharpen_laplacian_matches_the_independent_laplacian_reference() {
    for (width, height, seed) in [(1u32, 1u32, 0u8), (5, 5, 1), (9, 7, 3), (13, 5, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for amount in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.5,
            10.0,
            f32::NAN,
            f32::INFINITY,
            -1.0,
        ] {
            let expected = reference_sharpen_laplacian(&input, amount);
            let actual = sharpen_laplacian(&input, amount);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} amount {amount}"),
            );
            for (index, (source, result)) in input.pixels().iter().zip(actual.pixels()).enumerate()
            {
                assert_eq!(source.a, result.a, "alpha at pixel {index}");
            }
        }
    }
    // Sanitizing/identity rules.
    assert_eq!(sanitize_laplacian_sharpen_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_laplacian_sharpen_amount(-1.0), 0.0);
    assert_eq!(sanitize_laplacian_sharpen_amount(99.0), 10.0);
    assert_eq!(sanitize_laplacian_sharpen_amount(2.5), 2.5);
    assert!(EffectSpec::SharpenLaplacian { amount: 0.0 }.is_identity());
    assert!(EffectSpec::SharpenLaplacian { amount: f32::NAN }.is_identity());
    assert!(!EffectSpec::SharpenLaplacian { amount: 0.01 }.is_identity());
    assert_eq!(
        EffectSpec::SharpenLaplacian { amount: 1.0 }.label(),
        "Sharpen (Laplacian)"
    );
    assert_eq!(EffectSpec::SharpenLaplacian { amount: 1.0 }.mode_id(), 29);
    assert_eq!(
        EffectSpec::from_mode_id(29),
        Some(EffectSpec::SharpenLaplacian { amount: 1.0 })
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&EffectSpec::SharpenLaplacian { amount: 2.0 }).unwrap(),
        "{\"sharpen_laplacian\":{\"amount\":2.0}}"
    );
}

#[test]
fn sharpen_laplacian_dispatches_without_mutating_the_input() {
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for amount in [0.0f32, 0.5, 1.0, 5.0, 10.0] {
        let spec = EffectSpec::SharpenLaplacian { amount };
        let out = apply_effect(&input, &spec);
        assert_eq!(out, sharpen_laplacian(&input, amount), "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
    // Empty surfaces stay empty (byte-exact).
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = sharpen_laplacian(&empty, 2.0);
        assert_eq!((out.width(), out.height()), (width, height));
        assert!(out.pixels().is_empty());
    }
    // Old `sharpen` (mode 11) is unchanged and still distinct.
    assert_eq!(EffectSpec::Sharpen { amount: 1.0 }.mode_id(), 11);
    assert_eq!(
        serde_json::to_string(&EffectSpec::Sharpen { amount: 1.0 }).unwrap(),
        "{\"sharpen\":{\"amount\":1.0}}"
    );
}

// ---------------------------------------------------------------------------
// DirectionalEmboss
// ---------------------------------------------------------------------------

#[test]
fn directional_emboss_reference_grays_and_wedge() {
    assert_eq!(DIRECTIONAL_EMBOSS_ANGLE_MAX, 360.0);
    assert_eq!(DIRECTIONAL_EMBOSS_DEFAULT_ANGLE, 45.0);
    assert_eq!(DIRECTIONAL_EMBOSS_STRENGTH_MAX, 10.0);
    assert_eq!(DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH, 1.0);

    // Flat surface -> neutral 128 grey (source alpha preserved).
    let flat = Surface::new(6, 4, pixel(10, 20, 30, 77));
    let out = directional_emboss(&flat, 0.0, 1.0);
    for pixel in out.pixels() {
        assert_eq!((pixel.r, pixel.g, pixel.b), (128, 128, 128));
        assert_eq!(pixel.a, 77);
    }

    // Grayscale wedge 0/64/128/192/255 on a 1-row surface.
    let wedge = surface_of(
        5,
        1,
        vec![
            pixel(0, 0, 0, 255),
            pixel(64, 64, 64, 255),
            pixel(128, 128, 128, 255),
            pixel(192, 192, 192, 255),
            pixel(255, 255, 255, 255),
        ],
    );
    let grey_row =
        |surface: &Surface| -> Vec<u8> { surface.pixels().iter().map(|pixel| pixel.r).collect() };
    assert_eq!(
        grey_row(&directional_emboss(&wedge, 0.0, 1.0)),
        vec![64, 0, 0, 1, 65]
    );
    assert_eq!(
        grey_row(&directional_emboss(&wedge, 180.0, 1.0)),
        vec![192, 255, 255, 255, 191]
    );
    // Vertical direction samples the same row (height 1, edge-repeat) -> 128.
    assert_eq!(
        grey_row(&directional_emboss(&wedge, 90.0, 1.0)),
        vec![128; 5]
    );

    // 1x1 gets the neutral grey with the source alpha.
    let single = Surface::new(1, 1, pixel(9, 9, 9, 123));
    assert_eq!(
        directional_emboss(&single, 45.0, 1.0),
        Surface::new(1, 1, pixel(128, 128, 128, 123))
    );
    // Never a parameter-level identity.
    for (angle, strength) in [(45.0f32, 0.0f32), (0.0, 1.0), (360.0, 10.0)] {
        assert!(!EffectSpec::DirectionalEmboss { angle, strength }.is_identity());
    }
    assert_eq!(
        EffectSpec::DirectionalEmboss {
            angle: 45.0,
            strength: 1.0
        }
        .label(),
        "Emboss (Directional)"
    );
    assert_eq!(
        EffectSpec::DirectionalEmboss {
            angle: 45.0,
            strength: 1.0
        }
        .mode_id(),
        30
    );
    assert_eq!(
        EffectSpec::from_mode_id(30),
        Some(EffectSpec::DirectionalEmboss {
            angle: 45.0,
            strength: 1.0
        })
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::DirectionalEmboss {
            angle: 120.0,
            strength: 2.0
        })
        .unwrap(),
        "{\"directional_emboss\":{\"angle\":120.0,\"strength\":2.0}}"
    );
}

#[test]
fn directional_emboss_matches_the_independent_reference_and_dispatch() {
    for (width, height, seed) in [(1u32, 1u32, 0u8), (7, 5, 1), (13, 7, 3), (5, 9, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for angle in [
            0.0f32,
            45.0,
            90.0,
            120.0,
            180.0,
            270.0,
            360.0,
            f32::NAN,
            400.0,
            -45.0,
        ] {
            for strength in [0.0f32, 0.5, 1.0, 2.5, 10.0, f32::NAN, f32::INFINITY, -1.0] {
                let expected = reference_directional_emboss(&input, angle, strength);
                let actual = directional_emboss(&input, angle, strength);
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
                let spec = EffectSpec::DirectionalEmboss { angle, strength };
                assert_eq!(apply_effect(&input, &spec), actual, "{spec:?}");
            }
        }
    }
    // Sanitizers.
    assert_eq!(sanitize_directional_emboss_angle(f32::NAN), 45.0);
    assert_eq!(sanitize_directional_emboss_angle(-10.0), 0.0);
    assert_eq!(sanitize_directional_emboss_angle(400.0), 360.0);
    assert_eq!(sanitize_directional_emboss_strength(f32::NAN), 1.0);
    assert_eq!(sanitize_directional_emboss_strength(-1.0), 0.0);
    assert_eq!(sanitize_directional_emboss_strength(99.0), 10.0);
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = directional_emboss(&empty, 45.0, 1.0);
        assert_eq!((out.width(), out.height()), (width, height));
    }
    // Inputs are not mutated by dispatch.
    let input = surface_of(6, 6, pattern(6, 6, 5));
    let before = input.clone();
    let out = apply_effect(
        &input,
        &EffectSpec::DirectionalEmboss {
            angle: 90.0,
            strength: 3.0,
        },
    );
    assert_eq!(out.size(), input.size());
    assert_eq!(input, before);
    // Old `emboss` (mode 12) is unchanged and still distinct.
    assert_eq!(EffectSpec::Emboss { amount: 1.0 }.mode_id(), 12);
    assert_eq!(
        serde_json::to_string(&EffectSpec::Emboss { amount: 1.0 }).unwrap(),
        "{\"emboss\":{\"amount\":1.0}}"
    );
}

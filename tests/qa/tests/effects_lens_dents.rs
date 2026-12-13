//! CPU reference tests for `Lens` (mode 45) and `Dents` (mode 46),
//! task-290 / 47th effect.
//!
//! * Lens `{ amount }`: centre `((w−1)/2,(h−1)/2)`, `half_diag` = centre-to-
//!   corner distance, `r = |v|/half_diag`, `r_src = r/(1 + amount·(1−r))`,
//!   sample `c + v·(r_src/r)` (nearest + `1e-4` bias + clamp). `amount == 0`
//!   is a byte-exact clone; centre (`r=0`) and corners (`r=1`) stay fixed.
//! * Dents `{ scale, depth }`: `noise_x = clouds_value(x,y,scale,0)`,
//!   `noise_y = clouds_value(x,y,scale,1)`, offset
//!   `(depth·(noise_x−0.5), depth·(noise_y−0.5))`, nearest sample RGBA.
//!   `depth == 0` is a byte-exact clone.
//!
//! Both sample RGBA including alpha (not alpha-byte-preserving).

mod common;

use vpaint_core::{
    DENTS_DEFAULT_DEPTH, DENTS_DEFAULT_SCALE, DENTS_MAX_DEPTH, DENTS_MAX_SCALE, DENTS_MIN_SCALE,
    DENTS_SEED_X, DENTS_SEED_Y, EffectSpec, LENS_AMOUNT_MAX, NEAREST_SAMPLE_BIAS, Point, Rgba8,
    Surface, apply_effect, clouds_value, dents, lens, sanitize_dents_depth, sanitize_dents_scale,
    sanitize_lens_amount,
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

fn reference_sample(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let index_x = ((x + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width - 1) as usize;
    let index_y = ((y + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height - 1) as usize;
    surface.pixels()[index_y * width as usize + index_x]
}

fn reference_lens(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(-LENS_AMOUNT_MAX, LENS_AMOUNT_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || amount == 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    if width <= 1 && height <= 1 {
        return out;
    }
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let half_diag = (centre_x * centre_x + centre_y * centre_y).sqrt();
    if half_diag <= 0.0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let vx = x as f32 - centre_x;
            let vy = y as f32 - centre_y;
            let radius = (vx * vx + vy * vy).sqrt() / half_diag;
            let factor = if radius <= 0.0 {
                1.0
            } else {
                let source_radius = radius / (1.0 + amount * (1.0 - radius));
                source_radius / radius
            };
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] =
                reference_sample(input, centre_x + vx * factor, centre_y + vy * factor);
        }
    }
    out
}

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_nan() {
        DENTS_DEFAULT_SCALE
    } else {
        scale.clamp(DENTS_MIN_SCALE, DENTS_MAX_SCALE)
    }
}

fn sanitize_depth(depth: f32) -> f32 {
    if depth.is_nan() {
        DENTS_DEFAULT_DEPTH
    } else {
        depth.clamp(0.0, DENTS_MAX_DEPTH)
    }
}

fn reference_dents(input: &Surface, scale: f32, depth: f32) -> Surface {
    let scale = sanitize_scale(scale);
    let depth = sanitize_depth(depth);
    let mut out = input.clone();
    if input.is_empty() || depth == 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    for y in 0..height {
        for x in 0..width {
            let noise_x = clouds_value(x, y, scale, DENTS_SEED_X);
            let noise_y = clouds_value(x, y, scale, DENTS_SEED_Y);
            let offset_x = depth * (noise_x - 0.5);
            let offset_y = depth * (noise_y - 0.5);
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] =
                reference_sample(input, x as f32 + offset_x, y as f32 + offset_y);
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

#[test]
fn lens_reference_and_fixed_points() {
    assert_eq!(LENS_AMOUNT_MAX, 1.0);
    // Flat images are unchanged for every amount.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for amount in [-1.0f32, -0.5, 0.0, 0.5, 1.0, f32::NAN] {
        assert_eq!(lens(&flat, amount), flat, "flat amount {amount}");
    }
    // Centre and the four corners stay fixed for every amount.
    let mut image = surface_of(7, 5, pattern(7, 5, 7));
    image.set(Point::new(3, 2), Rgba8::new(1, 2, 3, 4));
    for amount in [-1.0f32, -0.5, 0.5, 1.0] {
        let out = lens(&image, amount);
        assert_eq!(
            out.get(Point::new(3, 2)),
            Some(Rgba8::new(1, 2, 3, 4)),
            "centre amount {amount}"
        );
        for (x, y) in [(0, 0), (6, 0), (0, 4), (6, 4)] {
            assert_eq!(
                out.get(Point::new(x, y)),
                image.get(Point::new(x, y)),
                "corner ({x},{y}) amount {amount}"
            );
        }
    }
    // +1 and -1 distort differently; amount 0 is a byte-exact clone.
    let positive = lens(&image, 1.0);
    let negative = lens(&image, -1.0);
    assert_ne!(positive, negative);
    assert_eq!(lens(&image, 0.0), image);
    // 1x1/empty are clones.
    let one = Surface::new(1, 1, Rgba8::new(9, 8, 7, 6));
    assert_eq!(lens(&one, 1.0), one);
    for amount in [-1.0f32, 0.5, f32::NAN, 5.0, -5.0] {
        assert_eq!(lens(&one, amount), one);
    }
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(lens(&empty, 1.0), empty);
    }
    // Independent reference over sizes/amounts incl. clamps.
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for amount in [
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
            assert_surfaces_equal(
                &lens(&input, amount),
                &reference_lens(&input, amount),
                &format!("{width}x{height} lens amount {amount}"),
            );
        }
    }
    // Sanitizer and metadata.
    assert_eq!(sanitize_lens_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_lens_amount(-2.0), -1.0);
    assert_eq!(sanitize_lens_amount(2.0), 1.0);
    let default = EffectSpec::Lens { amount: 0.0 };
    assert_eq!(default.mode_id(), 45);
    assert_eq!(default.label(), "Lens");
    assert_eq!(EffectSpec::from_mode_id(45), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(default.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"lens\":{\"amount\":0.0}}"
    );
}

#[test]
fn dents_reference_and_determinism() {
    assert_eq!(DENTS_MIN_SCALE, 4.0);
    assert_eq!(DENTS_MAX_SCALE, 256.0);
    assert_eq!(DENTS_DEFAULT_SCALE, 32.0);
    assert_eq!(DENTS_MAX_DEPTH, 32.0);
    assert_eq!(DENTS_DEFAULT_DEPTH, 4.0);
    assert_eq!((DENTS_SEED_X, DENTS_SEED_Y), (0, 1));
    // Flat images are unchanged; 1x1/empty are clones.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for (scale, depth) in [
        (4.0f32, 4.0f32),
        (32.0, 8.0),
        (256.0, 32.0),
        (22.0, f32::NAN),
    ] {
        assert_eq!(dents(&flat, scale, depth), flat);
    }
    let one = Surface::new(1, 1, Rgba8::new(9, 8, 7, 6));
    assert_eq!(dents(&one, 32.0, 8.0), one);
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(dents(&empty, 32.0, 8.0), empty);
    }
    // depth 0 is a byte-exact clone; depth/scale changes alter the result and
    // repeated calls are deterministic.
    let input = surface_of(9, 7, pattern(9, 7, 3));
    assert_eq!(dents(&input, 32.0, 0.0), input);
    let base = dents(&input, 32.0, 4.0);
    assert_ne!(base, dents(&input, 32.0, 8.0), "different depth");
    assert_ne!(base, dents(&input, 64.0, 4.0), "different scale");
    assert_eq!(base, dents(&input, 32.0, 4.0), "deterministic");
    // Independent reference over sizes/scales/depths incl. clamps.
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 3, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for scale in [
            0.0f32,
            4.0,
            32.0,
            64.0,
            256.0,
            1000.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            for depth in [
                0.0f32,
                1.0,
                4.0,
                8.0,
                32.0,
                100.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                -5.0,
            ] {
                assert_surfaces_equal(
                    &dents(&input, scale, depth),
                    &reference_dents(&input, scale, depth),
                    &format!("{width}x{height} dents scale {scale} depth {depth}"),
                );
            }
        }
    }
    // Sanitizers and metadata.
    assert_eq!(sanitize_dents_scale(0.0), 4.0);
    assert_eq!(sanitize_dents_scale(1000.0), 256.0);
    assert_eq!(sanitize_dents_scale(f32::NAN), 32.0);
    assert_eq!(sanitize_dents_depth(100.0), 32.0);
    assert_eq!(sanitize_dents_depth(-5.0), 0.0);
    assert_eq!(sanitize_dents_depth(f32::NAN), 4.0);
    let default = EffectSpec::Dents {
        scale: DENTS_DEFAULT_SCALE,
        depth: DENTS_DEFAULT_DEPTH,
    };
    assert_eq!(default.mode_id(), 46);
    assert_eq!(default.label(), "Dents");
    assert_eq!(EffectSpec::from_mode_id(46), Some(default));
    assert!(
        EffectSpec::Dents {
            scale: 32.0,
            depth: 0.0
        }
        .is_identity()
    );
    // NaN depth is *not* an identity (it sanitizes to 4), but the effect treats
    // it as the default depth.
    assert!(
        !EffectSpec::Dents {
            scale: 32.0,
            depth: f32::NAN
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"dents\":{\"scale\":32.0,\"depth\":4.0}}"
    );
}

#[test]
fn lens_and_dents_sample_rgba_and_dispatch_without_mutation() {
    let pattern_surface = surface_of(7, 7, pattern(7, 7, 3));
    for output in [
        lens(&pattern_surface, 0.75),
        dents(&pattern_surface, 32.0, 8.0),
    ] {
        assert_ne!(output, pattern_surface);
        let alpha_changed = output
            .pixels()
            .iter()
            .zip(pattern_surface.pixels())
            .any(|(result, source)| result.a != source.a);
        assert!(alpha_changed, "sampled RGBA must carry alpha");
    }
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::Lens { amount: 0.5 },
        EffectSpec::Lens { amount: -1.0 },
        EffectSpec::Dents {
            scale: 32.0,
            depth: 4.0,
        },
        EffectSpec::Dents {
            scale: 64.0,
            depth: 32.0,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::Lens { amount } => lens(&input, amount),
            EffectSpec::Dents { scale, depth } => dents(&input, scale, depth),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
}

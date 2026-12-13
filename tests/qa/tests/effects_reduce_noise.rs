//! CPU reference tests for `ReduceNoise` (mode 50), task-333 / 51st effect.
//!
//! Edge-preserving square-window average: for every pixel the `(2r+1)²` window
//! is sampled with edge-repeat; the centre weighs `1`, a neighbour `q` weighs
//! `w = clamp(1 − strength·|luma255(q) − luma255(centre)|/255, 0, 1)`;
//! `RGB' = Σ(w·RGB)/Σw` (rounded once), alpha byte-identical. Radius 1…5
//! (0→1), strength 0…1 (NaN→0.5), `strength <= 0` is a byte-exact clone.

mod common;

use vpaint_core::{
    EffectSpec, Point, REDUCE_NOISE_DEFAULT_RADIUS, REDUCE_NOISE_DEFAULT_STRENGTH,
    REDUCE_NOISE_MAX_RADIUS, REDUCE_NOISE_MIN_RADIUS, REDUCE_NOISE_STRENGTH_MAX, Rgba8, Surface,
    apply_effect, luma, reduce_noise, sanitize_reduce_noise_radius, sanitize_reduce_noise_strength,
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

fn reference_reduce_noise(input: &Surface, radius: u32, strength: f32) -> Surface {
    let radius = radius.clamp(REDUCE_NOISE_MIN_RADIUS, REDUCE_NOISE_MAX_RADIUS);
    let strength = if strength.is_nan() {
        REDUCE_NOISE_DEFAULT_STRENGTH
    } else {
        strength.clamp(0.0, REDUCE_NOISE_STRENGTH_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || strength <= 0.0 {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let reach = i64::from(radius);
    let luma_plane: Vec<f32> = input
        .pixels()
        .iter()
        .map(|pixel| luma(*pixel) * 255.0)
        .collect();
    let luma_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        luma_plane[y * width as usize + x]
    };
    for y in 0..height {
        for x in 0..width {
            let centre_luma = luma_at(x, y);
            let mut sum = [0.0f32; 3];
            let mut weight_sum = 0.0f32;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let sample_y = (y + dy).clamp(0, height - 1) as usize;
                    let sample_x = (x + dx).clamp(0, width - 1) as usize;
                    let difference = (luma_at(x + dx, y + dy) - centre_luma).abs() / 255.0;
                    let weight = (1.0 - strength * difference).clamp(0.0, 1.0);
                    if weight <= 0.0 {
                        continue;
                    }
                    let [r, g, b, _] =
                        input.pixels()[sample_y * width as usize + sample_x].to_f32();
                    sum[0] += r * weight;
                    sum[1] += g * weight;
                    sum[2] += b * weight;
                    weight_sum += weight;
                }
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = if weight_sum > 0.0 {
                Rgba8::from_f32([
                    sum[0] / weight_sum,
                    sum[1] / weight_sum,
                    sum[2] / weight_sum,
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

fn flat_with_centre(centre: u8) -> Surface {
    let mut pixels = vec![Rgba8::new(100, 100, 100, 255); 81];
    pixels[4 * 9 + 4] = Rgba8::new(centre, centre, centre, 255);
    surface_of(9, 9, pixels)
}

#[test]
fn reduce_noise_reference_values() {
    assert_eq!(REDUCE_NOISE_MIN_RADIUS, 1);
    assert_eq!(REDUCE_NOISE_MAX_RADIUS, 5);
    assert_eq!(REDUCE_NOISE_DEFAULT_RADIUS, 2);
    assert_eq!(REDUCE_NOISE_STRENGTH_MAX, 1.0);
    assert_eq!(REDUCE_NOISE_DEFAULT_STRENGTH, 0.5);
    // 9x9 flat RGB 100 with centre (4,4)=200.
    let image = flat_with_centre(200);
    assert_eq!(
        reduce_noise(&image, 1, 1.0)
            .get(Point::new(4, 4))
            .unwrap()
            .r,
        117
    );
    assert_eq!(
        reduce_noise(&image, 1, 0.5)
            .get(Point::new(4, 4))
            .unwrap()
            .r,
        113
    );
    assert_eq!(
        reduce_noise(&image, 2, 1.0)
            .get(Point::new(4, 4))
            .unwrap()
            .r,
        106
    );
    // Flat images stay byte-exact for every radius/strength.
    let flat = Surface::new(9, 9, Rgba8::new(100, 100, 100, 255));
    for radius in [0u32, 1, 3, 5, 100] {
        for strength in [0.0f32, 0.25, 0.5, 1.0, f32::NAN] {
            assert_eq!(
                reduce_noise(&flat, radius, strength),
                flat,
                "flat r {radius} s {strength}"
            );
        }
    }
    // Black/white edge: strength 1 preserves the white side (255), 0.5 mixes
    // it to about 204.
    let mut edge_pixels = Vec::new();
    for _y in 0..9 {
        for x in 0..9 {
            let value = if x < 4 { 0 } else { 255 };
            edge_pixels.push(Rgba8::new(value, value, value, 255));
        }
    }
    let edge = surface_of(9, 9, edge_pixels);
    let preserved = reduce_noise(&edge, 1, 1.0);
    assert_eq!(preserved.get(Point::new(4, 4)).unwrap().r, 255);
    assert_eq!(preserved.get(Point::new(8, 4)).unwrap().r, 255);
    assert_eq!(preserved.get(Point::new(0, 4)).unwrap().r, 0);
    let mixed = reduce_noise(&edge, 1, 0.5);
    let mixed_edge = mixed.get(Point::new(4, 4)).unwrap().r;
    assert!(
        (mixed_edge as i32 - 204).abs() <= 2,
        "expected ~204, got {mixed_edge}"
    );
}

#[test]
fn reduce_noise_matches_the_independent_reference() {
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for radius in [0u32, 1, 2, 3, 5, 100] {
            for strength in [
                0.0f32,
                0.25,
                0.5,
                0.75,
                1.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                -1.0,
                100.0,
            ] {
                let actual = reduce_noise(&input, radius, strength);
                let expected = reference_reduce_noise(&input, radius, strength);
                assert_surfaces_equal(
                    &actual,
                    &expected,
                    &format!("{width}x{height} r {radius} s {strength}"),
                );
                for (index, (source, result)) in
                    input.pixels().iter().zip(actual.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "alpha at pixel {index}");
                }
            }
        }
    }
    // Radius/strength clamps: 0 == 1, 100 == 5; 100 == 1, -1 identity,
    // NaN == 0.5.
    let image = flat_with_centre(200);
    assert_eq!(reduce_noise(&image, 0, 1.0), reduce_noise(&image, 1, 1.0));
    assert_eq!(reduce_noise(&image, 100, 1.0), reduce_noise(&image, 5, 1.0));
    assert_eq!(reduce_noise(&image, 2, 100.0), reduce_noise(&image, 2, 1.0));
    assert_eq!(
        reduce_noise(&image, 2, f32::NAN),
        reduce_noise(&image, 2, 0.5)
    );
    assert_eq!(reduce_noise(&image, 2, -1.0), image);
    assert_eq!(reduce_noise(&image, 2, 0.0), image);
    // 1x1 and empty surfaces are unchanged.
    let one = Surface::new(1, 1, Rgba8::new(9, 8, 7, 6));
    assert_eq!(reduce_noise(&one, 2, 0.5), one);
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(reduce_noise(&empty, 2, 0.5), empty);
    }
}

#[test]
fn reduce_noise_alpha_sanitizers_metadata_and_dispatch() {
    // Alpha is byte-identical even on a noisy alpha palette.
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let out = reduce_noise(&input, 2, 0.75);
    for (index, (source, result)) in input.pixels().iter().zip(out.pixels()).enumerate() {
        assert_eq!(source.a, result.a, "alpha at pixel {index}");
    }
    // Sanitizers.
    assert_eq!(sanitize_reduce_noise_radius(0), 1);
    assert_eq!(sanitize_reduce_noise_radius(100), 5);
    assert_eq!(sanitize_reduce_noise_radius(3), 3);
    assert_eq!(sanitize_reduce_noise_strength(f32::NAN), 0.5);
    assert_eq!(sanitize_reduce_noise_strength(-1.0), 0.0);
    assert_eq!(sanitize_reduce_noise_strength(100.0), 1.0);
    // Metadata / identity.
    let spec = EffectSpec::ReduceNoise {
        radius: 2,
        strength: 0.5,
    };
    assert_eq!(spec.mode_id(), 50);
    assert_eq!(spec.label(), "Reduce Noise");
    assert_eq!(
        EffectSpec::from_mode_id(50),
        Some(EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.5
        })
    );
    assert!(
        EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::ReduceNoise {
            radius: 2,
            strength: -0.5
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.01
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::ReduceNoise {
            radius: 2,
            strength: f32::NAN
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&spec).unwrap(),
        "{\"reduce_noise\":{\"radius\":2,\"strength\":0.5}}"
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    // Dispatch equals the direct function and does not mutate the input.
    let before = input.clone();
    for spec in [
        EffectSpec::ReduceNoise {
            radius: 1,
            strength: 1.0,
        },
        EffectSpec::ReduceNoise {
            radius: 5,
            strength: 0.25,
        },
        EffectSpec::ReduceNoise {
            radius: 0,
            strength: 0.0,
        },
    ] {
        let actual = apply_effect(&input, &spec);
        let EffectSpec::ReduceNoise { radius, strength } = spec else {
            unreachable!()
        };
        assert_eq!(actual, reduce_noise(&input, radius, strength), "{spec:?}");
        assert_eq!(actual.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
    assert_surfaces_equal(
        &reduce_noise(&input, 2, 0.5),
        &reference_reduce_noise(&input, 2, 0.5),
        "deterministic reference",
    );
}

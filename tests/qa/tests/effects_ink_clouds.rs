//! CPU reference tests for `InkSketch` (mode 25) and `Clouds` (mode 26), task-209.
//!
//! InkSketch: Sobel (edge-repeat) on Rec.601 luma, `mag = |g|/4`,
//! `edge = clamp(mag*strength)`, `c' = c * (1-edge)`, alpha byte-identical;
//! strength clamped to `[0,4]` (NaN→1), `strength <= 0` is a byte-exact clone.
//! Clouds: deterministic 4-octave value-noise fBm (grey RGB, alpha identical,
//! independent of the source RGB), `round(value*255)`, scale clamped to
//! `[4,256]` (NaN→64).

mod common;

use vpaint_core::{
    CLOUDS_DEFAULT_SCALE, CLOUDS_MAX_SCALE, CLOUDS_MIN_SCALE, CLOUDS_OCTAVES, EffectSpec,
    INK_SKETCH_DEFAULT_STRENGTH, Point, Rgba8, Surface, apply_effect, clouds, clouds_hash,
    clouds_value, ink_sketch, sanitize_clouds_scale, sanitize_ink_sketch_strength,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn surface_of(width: u32, height: u32, pixels: Vec<Rgba8>) -> Surface {
    assert_eq!(pixels.len(), (width * height) as usize);
    Surface::from_pixels(width, height, pixels).expect("surface")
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

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn luma(pixel: Rgba8) -> f32 {
    let [r, g, b, _] = pixel.to_f32();
    0.299 * r + 0.587 * g + 0.114 * b
}

fn reference_ink_sketch(input: &Surface, strength: f32) -> Surface {
    let strength = if strength.is_nan() {
        INK_SKETCH_DEFAULT_STRENGTH
    } else {
        strength.clamp(0.0, 4.0)
    };
    let mut out = input.clone();
    if strength <= 0.0 || input.is_empty() {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let plane: Vec<f32> = input.pixels().iter().map(|pixel| luma(*pixel)).collect();
    let sample = |x: i64, y: i64| {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        plane[y * width as usize + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let gx = -sample(x - 1, y - 1) + sample(x + 1, y - 1) - 2.0 * sample(x - 1, y)
                + 2.0 * sample(x + 1, y)
                - sample(x - 1, y + 1)
                + sample(x + 1, y + 1);
            let gy = -sample(x - 1, y - 1) - 2.0 * sample(x, y - 1) - sample(x + 1, y - 1)
                + sample(x - 1, y + 1)
                + 2.0 * sample(x, y + 1)
                + sample(x + 1, y + 1);
            let magnitude = ((gx * gx + gy * gy).sqrt() / 4.0).clamp(0.0, 1.0);
            let edge = (magnitude * strength).clamp(0.0, 1.0);
            let index = y as usize * width as usize + x as usize;
            let source = input.pixels()[index];
            let [r, g, b, _] = source.to_f32();
            let factor = 1.0 - edge;
            out.pixels_mut()[index] = Rgba8::from_f32([
                (r * factor).clamp(0.0, 1.0),
                (g * factor).clamp(0.0, 1.0),
                (b * factor).clamp(0.0, 1.0),
                f32::from(source.a) / 255.0,
            ])
            .with_alpha(source.a);
        }
    }
    out
}

fn reference_hash(ix: i32, iy: i32, seed: u32) -> u32 {
    let mut h = seed ^ 0x9E37_79B9;
    h = h.wrapping_add(ix as u32).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_add(iy as u32).wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x27D4_EB2F);
    h ^ (h >> 15)
}

fn reference_unit(ix: i32, iy: i32, seed: u32) -> f32 {
    reference_hash(ix, iy, seed) as f32 / u32::MAX as f32
}

fn reference_clouds_value(x: u32, y: u32, scale: f32, seed: u32) -> f32 {
    let scale = if scale.is_nan() {
        CLOUDS_DEFAULT_SCALE
    } else {
        scale.clamp(CLOUDS_MIN_SCALE, CLOUDS_MAX_SCALE)
    };
    let mut total = 0.0f32;
    let mut amplitude = 1.0f32;
    let mut amplitude_sum = 0.0f32;
    for octave in 0..CLOUDS_OCTAVES {
        let frequency = (1u32 << octave) as f32 / scale;
        let sample_x = x as f32 * frequency;
        let sample_y = y as f32 * frequency;
        let lattice_x = sample_x.floor();
        let lattice_y = sample_y.floor();
        let tx = sample_x - lattice_x;
        let ty = sample_y - lattice_y;
        let u = tx * tx * (3.0 - 2.0 * tx);
        let v = ty * ty * (3.0 - 2.0 * ty);
        let ix = lattice_x as i32;
        let iy = lattice_y as i32;
        let n00 = reference_unit(ix, iy, seed);
        let n10 = reference_unit(ix + 1, iy, seed);
        let n01 = reference_unit(ix, iy + 1, seed);
        let n11 = reference_unit(ix + 1, iy + 1, seed);
        let top = n00 + (n10 - n00) * u;
        let bottom = n01 + (n11 - n01) * u;
        let value = top + (bottom - top) * v;
        total += value * amplitude;
        amplitude_sum += amplitude;
        amplitude *= 0.5;
    }
    (total / amplitude_sum).clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// InkSketch
// ---------------------------------------------------------------------------

#[test]
fn ink_sketch_flat_images_are_byte_exact_and_identity_rules_hold() {
    assert_eq!(INK_SKETCH_DEFAULT_STRENGTH, 1.0);
    let flat = Surface::new(7, 5, pixel(120, 130, 140, 77));
    for strength in [0.0f32, 0.5, 1.0, 4.0, f32::NAN, -3.0] {
        assert_eq!(
            ink_sketch(&flat, strength),
            flat,
            "flat strength {strength}"
        );
    }
    // strength <= 0 (and NaN sanitizes to 1, which is also flat here).
    assert_eq!(sanitize_ink_sketch_strength(-1.0), 0.0);
    assert_eq!(sanitize_ink_sketch_strength(f32::NAN), 1.0);
    assert_eq!(sanitize_ink_sketch_strength(5.0), 4.0);
    assert_eq!(sanitize_ink_sketch_strength(0.25), 0.25);
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(ink_sketch(&empty, 1.0).size(), empty.size());
    }
}

#[test]
fn ink_sketch_matches_the_independent_sobel_reference() {
    let cases: [(u32, u32, u8); 4] = [(1, 1, 0), (4, 2, 1), (9, 7, 3), (13, 5, 9)];
    for (width, height, seed) in cases {
        let input = surface_of(width, height, pattern(width, height, seed));
        for strength in [0.25f32, 0.5, 1.0, 2.5, 4.0, f32::NAN] {
            let expected = reference_ink_sketch(&input, strength);
            let actual = ink_sketch(&input, strength);
            assert_eq!(actual.size(), input.size());
            for (index, (actual, expected)) in
                actual.pixels().iter().zip(expected.pixels()).enumerate()
            {
                assert_eq!(
                    actual.to_array(),
                    expected.to_array(),
                    "{width}x{height} seed {seed} strength {strength} pixel {index}"
                );
                assert_eq!(actual.a, input.pixels()[index].a, "alpha {index}");
            }
        }
    }
}

#[test]
fn ink_sketch_red_white_edge_darkens_by_the_documented_amount() {
    // 4x2: left half white, right half red -> vertical luma edge at x=2.
    let mut pixels = Vec::new();
    for y in 0..2u32 {
        for x in 0..4u32 {
            pixels.push(if x < 2 {
                Rgba8::WHITE
            } else {
                Rgba8::opaque(255, 0, 0)
            });
            let _ = y;
        }
    }
    let input = surface_of(4, 2, pixels);
    // strength 1: the edge pixel is darkened by its Sobel magnitude; the red
    // channel times (1 - 0.299) ≈ 179, luma-ish red edge ≈ 76 per doc.
    let strength_one = ink_sketch(&input, 1.0);
    let edge_pixel = strength_one.get(Point::new(2, 0)).unwrap();
    assert_eq!(edge_pixel.a, 255);
    assert!(
        (60..=90).contains(&edge_pixel.r),
        "strength 1 edge red channel {edge_pixel:?}"
    );
    // strength 0.5 darkens less: ≈166.
    let strength_half = ink_sketch(&input, 0.5);
    let half_pixel = strength_half.get(Point::new(2, 0)).unwrap();
    assert!(
        (150..=180).contains(&half_pixel.r),
        "strength 0.5 edge red channel {half_pixel:?}"
    );
    assert!(half_pixel.r > edge_pixel.r);
    // Right column red decreases monotonically with strength; white stays white.
    let strength_zero = ink_sketch(&input, 0.0);
    assert_eq!(strength_zero, input);
    // Pixels away from the edge (uniform white/red neighbourhoods) stay as-is.
    assert_eq!(strength_one.get(Point::new(0, 0)), Some(Rgba8::WHITE));
    assert_eq!(
        strength_one.get(Point::new(3, 0)),
        Some(Rgba8::opaque(255, 0, 0))
    );
    assert_eq!(
        strength_one.get(Point::new(3, 1)),
        Some(Rgba8::opaque(255, 0, 0))
    );
    let all = ink_sketch(&input, 1.0);
    for index in 0..8 {
        assert_eq!(all.pixels()[index].a, input.pixels()[index].a);
    }
    // The white side is darkened less than pure red at the same edge amount.
    let white_edge = all.get(Point::new(1, 0)).unwrap();
    assert!(white_edge.r >= edge_pixel.r);
}

// ---------------------------------------------------------------------------
// Clouds
// ---------------------------------------------------------------------------

#[test]
fn clouds_hash_and_value_match_the_documented_references() {
    assert_eq!(CLOUDS_MIN_SCALE, 4.0);
    assert_eq!(CLOUDS_MAX_SCALE, 256.0);
    assert_eq!(CLOUDS_DEFAULT_SCALE, 64.0);
    assert_eq!(CLOUDS_OCTAVES, 4);
    for (ix, iy, seed, expected) in [
        (0, 0, 0u32, 2_746_606_380u32),
        (1, 0, 0, 2_210_810_838),
        (0, 1, 0, 2_331_552_950),
        (1, 1, 0, 729_280_060),
        (0, 0, 7, 50_413_781),
        (-1, 0, 0, 1_758_743_162),
    ] {
        assert_eq!(
            clouds_hash(ix, iy, seed),
            expected,
            "hash({ix},{iy},{seed})"
        );
        assert_eq!(clouds_hash(ix, iy, seed), reference_hash(ix, iy, seed));
    }
    // Sanitizing: 0 -> 4, 1000 -> 256, NaN -> 64.
    assert_eq!(sanitize_clouds_scale(0.0), 4.0);
    assert_eq!(sanitize_clouds_scale(1000.0), 256.0);
    assert_eq!(sanitize_clouds_scale(f32::NAN), 64.0);
    assert_eq!(sanitize_clouds_scale(32.0), 32.0);

    // Value reference over a grid and scales, always in [0, 1].
    for scale in [4.0f32, 16.0, 64.0, 256.0, 0.0, 1000.0, f32::NAN] {
        for seed in [0u32, 1, 7] {
            for y in [0u32, 1, 3, 9] {
                for x in [0u32, 1, 5, 11] {
                    let actual = clouds_value(x, y, scale, seed);
                    let expected = reference_clouds_value(x, y, scale, seed);
                    assert!(
                        (actual - expected).abs() < 1e-6,
                        "value({x},{y},{scale},{seed}): {actual} vs {expected}"
                    );
                    assert!((0.0..=1.0).contains(&actual));
                }
            }
        }
    }
}

#[test]
fn clouds_output_is_deterministic_grey_and_preserves_alpha() {
    // Source RGB is irrelevant: two different colours yield identical output.
    let mut first = Surface::transparent(9, 6);
    let mut second = Surface::transparent(9, 6);
    for (index, (a, b)) in first
        .pixels_mut()
        .iter_mut()
        .zip(second.pixels_mut())
        .enumerate()
    {
        let alpha = ((index * 17) % 256) as u8;
        *a = pixel(10, 20, 30, alpha);
        *b = pixel(200, 100, 50, alpha);
    }
    let out_first = clouds(&first, 64.0, 0);
    let out_second = clouds(&second, 64.0, 0);
    assert_eq!(out_first, out_second, "clouds must ignore the source RGB");
    for (index, (result, source)) in out_first.pixels().iter().zip(first.pixels()).enumerate() {
        assert_eq!(result.a, source.a, "alpha at pixel {index}");
        assert_eq!(
            (result.r, result.g, result.b),
            (result.r, result.r, result.r)
        );
        let expected =
            (clouds_value((index as u32) % 9, (index as u32) / 9, 64.0, 0) * 255.0).round() as u8;
        assert_eq!(result.r, expected, "value-derived grey at pixel {index}");
    }
    // Deterministic: repeat gives identical bytes.
    assert_eq!(clouds(&first, 64.0, 0), out_first);
    // Different seed/scale changes the pattern.
    assert_ne!(clouds(&first, 64.0, 1), out_first);
    assert_ne!(clouds(&first, 32.0, 0), out_first);
    // Scale clamping maps 0 to 4 and 1000 to 256.
    assert_eq!(clouds(&first, 0.0, 0), clouds(&first, 4.0, 0));
    assert_eq!(clouds(&first, 1000.0, 0), clouds(&first, 256.0, 0));
    assert_eq!(
        clouds(&first, f32::NAN, 0),
        clouds(&first, CLOUDS_DEFAULT_SCALE, 0)
    );
    // Empty surfaces stay empty.
    let empty_clouds = clouds(&Surface::transparent(0, 4), 64.0, 0);
    assert_eq!((empty_clouds.width(), empty_clouds.height()), (0, 4));
}

#[test]
fn apply_effect_dispatches_both_new_specs_and_keeps_inputs() {
    let input = surface_of(8, 5, pattern(8, 5, 2));
    let before = input.clone();
    for (spec, expected) in [
        (
            EffectSpec::InkSketch { strength: 1.5 },
            ink_sketch(&input, 1.5),
        ),
        (
            EffectSpec::Clouds {
                scale: 32.0,
                seed: 7,
            },
            clouds(&input, 32.0, 7),
        ),
    ] {
        let out = apply_effect(&input, &spec);
        assert_eq!(out, expected, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
        assert!(spec.mode_id() >= 25);
    }
    // Metadata contract for the new variants.
    assert_eq!(
        EffectSpec::InkSketch { strength: 1.0 }.label(),
        "Ink Sketch"
    );
    assert_eq!(EffectSpec::InkSketch { strength: 1.0 }.mode_id(), 25);
    assert_eq!(
        EffectSpec::from_mode_id(25),
        Some(EffectSpec::InkSketch { strength: 1.0 })
    );
    assert_eq!(
        EffectSpec::Clouds {
            scale: 64.0,
            seed: 0
        }
        .label(),
        "Clouds"
    );
    assert_eq!(
        EffectSpec::Clouds {
            scale: 64.0,
            seed: 0
        }
        .mode_id(),
        26
    );
    assert_eq!(
        EffectSpec::from_mode_id(26),
        Some(EffectSpec::Clouds {
            scale: 64.0,
            seed: 0
        })
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&EffectSpec::InkSketch { strength: 2.0 }).unwrap(),
        "{\"ink_sketch\":{\"strength\":2.0}}"
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::Clouds {
            scale: 32.0,
            seed: 7
        })
        .unwrap(),
        "{\"clouds\":{\"scale\":32.0,\"seed\":7}}"
    );
}

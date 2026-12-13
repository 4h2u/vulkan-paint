//! CPU reference tests for `FragmentBlur` (mode 39) and `Tile` (mode 40),
//! task-253 / 41st effect.
//!
//! * FragmentBlur `{ fragments, distance, rotation_degrees }`: the original plus
//!   `fragments` copies offset by `distance·(cos, sin)` with angles
//!   `rotation + k·360/fragments`, nearest neighbour (`+1e-4` bias, clamp);
//!   **RGBA is averaged over `fragments+1` samples** (alpha included).
//!   `distance <= 0` is a byte-exact clone; fragments clamp 2…50.
//! * Tile `{ tile_size, intensity, rotation_degrees }`: `scale = PI/tile_size`,
//!   `I = sign(intensity)·intensity²/10`,
//!   `dx = I·sin((x·cosθ + y·sinθ)·scale)`,
//!   `dy = I·sin((−x·sinθ + y·cosθ)·scale)`, nearest/clamped sample RGBA
//!   (alpha sampled). `intensity == 0` is a byte-exact clone; size 0→40,
//!   intensity NaN→8, rotation NaN→30.

mod common;

use vpaint_core::{
    EffectSpec, FRAGMENT_BLUR_DEFAULT_DISTANCE, FRAGMENT_BLUR_DEFAULT_FRAGMENTS,
    FRAGMENT_BLUR_DEFAULT_ROTATION, FRAGMENT_BLUR_MAX_FRAGMENTS, FRAGMENT_BLUR_MIN_FRAGMENTS,
    NEAREST_SAMPLE_BIAS, Point, Rgba8, Surface, TILE_DEFAULT_INTENSITY, TILE_DEFAULT_ROTATION,
    TILE_DEFAULT_SIZE, TILE_MAX_SIZE, TILE_MIN_SIZE, apply_effect, fragment_blur,
    sanitize_fragment_blur_count, sanitize_fragment_blur_distance, sanitize_fragment_blur_rotation,
    sanitize_tile_intensity, sanitize_tile_rotation, sanitize_tile_size, tile,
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

fn reference_sample(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let index_x = ((x + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width - 1) as usize;
    let index_y = ((y + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height - 1) as usize;
    surface.pixels()[index_y * width as usize + index_x]
}

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn reference_fragment_blur(
    input: &Surface,
    fragments: u32,
    distance: f32,
    rotation_degrees: f32,
) -> Surface {
    let fragments = sanitize_fragment_blur_count(fragments);
    let distance = if distance.is_nan() {
        FRAGMENT_BLUR_DEFAULT_DISTANCE
    } else {
        distance.clamp(0.0, 100.0)
    };
    let rotation_degrees = if rotation_degrees.is_nan() {
        FRAGMENT_BLUR_DEFAULT_ROTATION
    } else {
        rotation_degrees.clamp(0.0, 360.0)
    };
    let mut out = input.clone();
    if input.is_empty() || distance <= 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let rotation = rotation_degrees.to_radians();
    let step = std::f32::consts::TAU / fragments as f32;
    let sample_count = fragments as f32 + 1.0;
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 4];
            let original = input.pixels()[y as usize * width as usize + x as usize].to_f32();
            for channel in 0..4 {
                sum[channel] += original[channel];
            }
            for fragment in 0..fragments {
                let angle = rotation + step * fragment as f32;
                let (sin, cos) = angle.sin_cos();
                let [r, g, b, a] =
                    reference_sample(input, x as f32 + cos * distance, y as f32 + sin * distance)
                        .to_f32();
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
                sum[3] += a;
            }
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::from_f32([
                sum[0] / sample_count,
                sum[1] / sample_count,
                sum[2] / sample_count,
                sum[3] / sample_count,
            ]);
        }
    }
    out
}

fn reference_tile(
    input: &Surface,
    tile_size: u32,
    intensity: f32,
    rotation_degrees: f32,
) -> Surface {
    let tile_size = sanitize_tile_size(tile_size);
    let intensity = if intensity.is_nan() {
        TILE_DEFAULT_INTENSITY
    } else {
        intensity.clamp(-20.0, 20.0)
    };
    let rotation_degrees = if rotation_degrees.is_nan() {
        TILE_DEFAULT_ROTATION
    } else {
        rotation_degrees.clamp(-45.0, 45.0)
    };
    let mut out = input.clone();
    if input.is_empty() || intensity == 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let scale = std::f32::consts::PI / tile_size as f32;
    let rotation = rotation_degrees.to_radians();
    let (sin_theta, cos_theta) = rotation.sin_cos();
    let sign = if intensity < 0.0 { -1.0 } else { 1.0 };
    let strength = intensity * intensity / 10.0 * sign;
    for y in 0..height {
        for x in 0..width {
            let xf = x as f32;
            let yf = y as f32;
            let offset_x = strength * ((xf * cos_theta + yf * sin_theta) * scale).sin();
            let offset_y = strength * ((-xf * sin_theta + yf * cos_theta) * scale).sin();
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = reference_sample(input, xf + offset_x, yf + offset_y);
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
// FragmentBlur
// ---------------------------------------------------------------------------

#[test]
fn fragment_blur_reference_center_and_independent_reference() {
    assert_eq!(FRAGMENT_BLUR_MIN_FRAGMENTS, 2);
    assert_eq!(FRAGMENT_BLUR_MAX_FRAGMENTS, 50);
    assert_eq!(FRAGMENT_BLUR_DEFAULT_FRAGMENTS, 8);
    assert_eq!(FRAGMENT_BLUR_DEFAULT_DISTANCE, 8.0);
    assert_eq!(FRAGMENT_BLUR_DEFAULT_ROTATION, 0.0);

    // 9x9 black canvas with a red centre: 2 fragments -> 255/3 = 85,
    // 4 fragments -> 255/5 = 51.
    let mut dots = Surface::new(9, 9, Rgba8::BLACK);
    dots.set(Point::new(4, 4), Rgba8::RED);
    assert_eq!(
        fragment_blur(&dots, 2, 2.0, 0.0).get(Point::new(4, 4)),
        Some(pixel(85, 0, 0, 255))
    );
    assert_eq!(
        fragment_blur(&dots, 4, 2.0, 0.0).get(Point::new(4, 4)),
        Some(pixel(51, 0, 0, 255))
    );
    // distance 0 is a byte-exact clone; negative distance clamps to 0.
    assert_eq!(fragment_blur(&dots, 8, 0.0, 0.0), dots);
    assert_eq!(fragment_blur(&dots, 8, -5.0, 0.0), dots);
    // Flat images are byte-exact (average of identical samples).
    let flat = Surface::new(7, 5, pixel(64, 100, 200, 77));
    for (fragments, distance, rotation) in
        [(2u32, 2.0f32, 0.0f32), (8, 8.0, 45.0), (50, 100.0, 360.0)]
    {
        assert_eq!(fragment_blur(&flat, fragments, distance, rotation), flat);
    }
    // Independent reference over sizes/parameters incl. NaN/Inf/clamps.
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (3, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for fragments in [0u32, 2, 3, 8, 50, 100] {
            for distance in [
                0.0f32,
                0.5,
                2.0,
                8.0,
                100.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                -1.0,
            ] {
                for rotation in [
                    0.0f32,
                    30.0,
                    45.0,
                    360.0,
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    -45.0,
                    720.0,
                ] {
                    let expected = reference_fragment_blur(&input, fragments, distance, rotation);
                    let actual = fragment_blur(&input, fragments, distance, rotation);
                    assert_surfaces_equal(
                        &actual,
                        &expected,
                        &format!("{width}x{height} f{fragments} d{distance} r{rotation}"),
                    );
                }
            }
        }
    }
    // Sanitizers: 0 -> 2, clamp 2..=50; NaN distance -> 8; NaN rotation -> 0.
    assert_eq!(sanitize_fragment_blur_count(0), 2);
    assert_eq!(sanitize_fragment_blur_count(100), 50);
    assert_eq!(sanitize_fragment_blur_distance(f32::NAN), 8.0);
    assert_eq!(sanitize_fragment_blur_rotation(f32::NAN), 0.0);
    assert_eq!(sanitize_fragment_blur_distance(-1.0), 0.0);
    assert_eq!(sanitize_fragment_blur_rotation(720.0), 360.0);
    // Metadata: mode 39 / label / serde / identity rules.
    let default = EffectSpec::FragmentBlur {
        fragments: FRAGMENT_BLUR_DEFAULT_FRAGMENTS,
        distance: FRAGMENT_BLUR_DEFAULT_DISTANCE,
        rotation_degrees: FRAGMENT_BLUR_DEFAULT_ROTATION,
    };
    assert_eq!(default.mode_id(), 39);
    assert_eq!(default.label(), "Fragment Blur");
    assert_eq!(EffectSpec::from_mode_id(39), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 0.0,
            rotation_degrees: 0.0
        }
        .is_identity()
    );
    assert!(!default.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"fragment_blur\":{\"fragments\":8,\"distance\":8.0,\"rotation_degrees\":0.0}}"
    );
}

// ---------------------------------------------------------------------------
// Tile
// ---------------------------------------------------------------------------

#[test]
fn tile_matches_the_independent_reference_and_clamps() {
    assert_eq!(TILE_MIN_SIZE, 2);
    assert_eq!(TILE_MAX_SIZE, 200);
    assert_eq!(TILE_DEFAULT_SIZE, 40);
    assert_eq!(TILE_DEFAULT_INTENSITY, 8.0);
    assert_eq!(TILE_DEFAULT_ROTATION, 30.0);
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for tile_size in [0u32, 2, 40, 100, 200, 1000] {
            for intensity in [
                -20.0f32,
                -8.0,
                0.0,
                8.0,
                20.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
            ] {
                for rotation in [
                    -45.0f32,
                    0.0,
                    30.0,
                    45.0,
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    90.0,
                ] {
                    let expected = reference_tile(&input, tile_size, intensity, rotation);
                    let actual = tile(&input, tile_size, intensity, rotation);
                    assert_surfaces_equal(
                        &actual,
                        &expected,
                        &format!("{width}x{height} s{tile_size} i{intensity} r{rotation}"),
                    );
                }
            }
        }
    }
    // intensity 0 is a byte-exact clone; NaN clamps to 8 (not an identity).
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(tile(&input, 40, 0.0, 30.0), input);
    assert_eq!(
        tile(&input, 40, f32::NAN, 30.0),
        tile(&input, 40, 8.0, 30.0)
    );
    assert_ne!(tile(&input, 40, f32::NAN, 30.0), input);
    // Flat images are byte-exact; tile 0 == 40 and 1000 == 200.
    let flat = Surface::new(7, 5, pixel(64, 100, 200, 77));
    for (tile_size, intensity) in [(40u32, 8.0f32), (2, -20.0), (200, 20.0)] {
        assert_eq!(tile(&flat, tile_size, intensity, 30.0), flat);
    }
    assert_eq!(tile(&input, 0, 8.0, 30.0), tile(&input, 40, 8.0, 30.0));
    assert_eq!(tile(&input, 1000, 8.0, 30.0), tile(&input, 200, 8.0, 30.0));
    // Sanitizers: 0 -> 40, clamp 2..=200; NaN defaults.
    assert_eq!(sanitize_tile_size(0), 40);
    assert_eq!(sanitize_tile_size(1), 2);
    assert_eq!(sanitize_tile_size(1000), 200);
    assert_eq!(sanitize_tile_intensity(f32::NAN), 8.0);
    assert_eq!(sanitize_tile_intensity(-100.0), -20.0);
    assert_eq!(sanitize_tile_intensity(100.0), 20.0);
    assert_eq!(sanitize_tile_rotation(f32::NAN), 30.0);
    assert_eq!(sanitize_tile_rotation(-90.0), -45.0);
    assert_eq!(sanitize_tile_rotation(90.0), 45.0);
    // Metadata: mode 40 / label / serde / identity rules.
    let default = EffectSpec::Tile {
        tile_size: TILE_DEFAULT_SIZE,
        intensity: TILE_DEFAULT_INTENSITY,
        rotation_degrees: TILE_DEFAULT_ROTATION,
    };
    assert_eq!(default.mode_id(), 40);
    assert_eq!(default.label(), "Tile");
    assert_eq!(EffectSpec::from_mode_id(40), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(!default.is_identity());
    assert!(
        EffectSpec::Tile {
            tile_size: 40,
            intensity: 0.0,
            rotation_degrees: 30.0
        }
        .is_identity()
    );
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"tile\":{\"tile_size\":40,\"intensity\":8.0,\"rotation_degrees\":30.0}}"
    );
}

#[test]
fn fragment_blur_and_tile_sample_rgba_and_dispatch_without_mutation() {
    // Alpha pattern: both effects sample/average alpha, so alpha changes.
    let pattern_surface = surface_of(7, 7, pattern(7, 7, 3));
    let fragments = fragment_blur(&pattern_surface, 8, 4.0, 30.0);
    let tiled = tile(&pattern_surface, 40, 8.0, 30.0);
    for output in [&fragments, &tiled] {
        assert_ne!(output, &pattern_surface);
        let alpha_changed = output
            .pixels()
            .iter()
            .zip(pattern_surface.pixels())
            .any(|(result, source)| result.a != source.a);
        assert!(alpha_changed, "sampled/averaged alpha must change");
    }
    // Deterministic.
    assert_eq!(fragment_blur(&pattern_surface, 8, 4.0, 30.0), fragments);
    assert_eq!(tile(&pattern_surface, 40, 8.0, 30.0), tiled);
    // Dispatch equals direct and does not mutate the input.
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 8.0,
            rotation_degrees: 0.0,
        },
        EffectSpec::FragmentBlur {
            fragments: 2,
            distance: 2.0,
            rotation_degrees: 45.0,
        },
        EffectSpec::Tile {
            tile_size: 40,
            intensity: 8.0,
            rotation_degrees: 30.0,
        },
        EffectSpec::Tile {
            tile_size: 100,
            intensity: -12.0,
            rotation_degrees: -20.0,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::FragmentBlur {
                fragments,
                distance,
                rotation_degrees,
            } => fragment_blur(&input, fragments, distance, rotation_degrees),
            EffectSpec::Tile {
                tile_size,
                intensity,
                rotation_degrees,
            } => tile(&input, tile_size, intensity, rotation_degrees),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = fragment_blur(&empty, 8, 8.0, 0.0);
        assert_eq!((out.width(), out.height()), (width, height));
        let out = tile(&empty, 40, 8.0, 30.0);
        assert_eq!((out.width(), out.height()), (width, height));
    }
}

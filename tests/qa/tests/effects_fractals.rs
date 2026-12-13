//! CPU reference tests for `JuliaFractal` (mode 43) and `Mandelbrot` (mode 44),
//! task-270 / 45th effect.
//!
//! Mapping: centre `((w−1)/2, (h−1)/2)`, `scale = min(w,h)/2`.
//! * Julia: `z0 = ((x−cx)/scale/zoom, (y−cy)/scale/zoom)`,
//!   `c = 0.7885·(cos θ, sin θ)`; iterations 16…256 (0→64), angle 0…360.
//! * Mandelbrot: `c = center + ((x−cx)/scale, (y−cy)/scale)/zoom`, `z = 0`,
//!   fixed [`MANDELBROT_ITERATIONS`] = 128 iterations.
//!
//! Escape: `z = z² + c`; the first step with `|z|² > 4` yields `escape = step+1`,
//! otherwise `escape = iterations`. Grey = `escape/iterations`, RGB = grey,
//! alpha copied byte-identically.

mod common;

use vpaint_core::{
    EffectSpec, FRACTAL_DEFAULT_ZOOM, FRACTAL_MAX_ZOOM, FRACTAL_MIN_ZOOM, JULIA_DEFAULT_ANGLE,
    JULIA_DEFAULT_ITERATIONS, JULIA_MAX_ITERATIONS, JULIA_MIN_ITERATIONS,
    MANDELBROT_DEFAULT_CENTER_X, MANDELBROT_DEFAULT_CENTER_Y, MANDELBROT_ITERATIONS,
    MANDELBROT_MAX_CENTER, MANDELBROT_MIN_CENTER, Rgba8, Surface, apply_effect, julia_fractal,
    mandelbrot, sanitize_fractal_zoom, sanitize_julia_angle, sanitize_julia_iterations,
    sanitize_mandelbrot_center_x, sanitize_mandelbrot_center_y,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn surface_of(width: u32, height: u32, pixels: Vec<Rgba8>) -> Surface {
    assert_eq!(pixels.len(), (width * height) as usize);
    Surface::from_pixels(width, height, pixels).expect("surface")
}

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn escape_iteration(start: (f32, f32), constant: (f32, f32), iterations: u32) -> u32 {
    let mut z = start;
    for step in 0..iterations {
        z = (
            z.0 * z.0 - z.1 * z.1 + constant.0,
            2.0 * z.0 * z.1 + constant.1,
        );
        if z.0 * z.0 + z.1 * z.1 > 4.0 {
            return step + 1;
        }
    }
    iterations
}

fn fractal_grey(escape: u32, iterations: u32) -> u8 {
    let value = escape as f32 / iterations as f32;
    Rgba8::from_f32([value, value, value, 1.0]).r
}

fn sanitize_zoom(zoom: f32) -> f32 {
    if zoom.is_nan() {
        FRACTAL_DEFAULT_ZOOM
    } else {
        zoom.clamp(FRACTAL_MIN_ZOOM, FRACTAL_MAX_ZOOM)
    }
}

fn reference_julia(input: &Surface, zoom: f32, angle_degrees: f32, iterations: u32) -> Surface {
    let zoom = sanitize_zoom(zoom);
    let angle_degrees = if angle_degrees.is_nan() {
        JULIA_DEFAULT_ANGLE
    } else {
        angle_degrees.clamp(0.0, 360.0)
    };
    let iterations = if iterations == 0 {
        JULIA_DEFAULT_ITERATIONS
    } else {
        iterations.clamp(JULIA_MIN_ITERATIONS, JULIA_MAX_ITERATIONS)
    };
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let scale = width.min(height) as f32 / 2.0;
    let (sin, cos) = angle_degrees.to_radians().sin_cos();
    let constant = (0.7885 * cos, 0.7885 * sin);
    for y in 0..height {
        for x in 0..width {
            let start = (
                (x as f32 - centre_x) / scale / zoom,
                (y as f32 - centre_y) / scale / zoom,
            );
            let grey = fractal_grey(escape_iteration(start, constant, iterations), iterations);
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(grey, grey, grey, alpha);
        }
    }
    out
}

fn reference_mandelbrot(input: &Surface, zoom: f32, center_x: f32, center_y: f32) -> Surface {
    let zoom = sanitize_zoom(zoom);
    let center_x = if center_x.is_nan() {
        MANDELBROT_DEFAULT_CENTER_X
    } else {
        center_x.clamp(MANDELBROT_MIN_CENTER, MANDELBROT_MAX_CENTER)
    };
    let center_y = if center_y.is_nan() {
        MANDELBROT_DEFAULT_CENTER_Y
    } else {
        center_y.clamp(MANDELBROT_MIN_CENTER, MANDELBROT_MAX_CENTER)
    };
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let scale = width.min(height) as f32 / 2.0;
    for y in 0..height {
        for x in 0..width {
            let constant = (
                center_x + (x as f32 - centre_x) / scale / zoom,
                center_y + (y as f32 - centre_y) / scale / zoom,
            );
            let grey = fractal_grey(
                escape_iteration((0.0, 0.0), constant, MANDELBROT_ITERATIONS),
                MANDELBROT_ITERATIONS,
            );
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(grey, grey, grey, alpha);
        }
    }
    out
}

/// Fractal escape counts are sensitive to 1-ULP arithmetic at the set boundary
/// (a step can flip near `|z| = 2`), so grid comparisons allow 2 grey levels.
fn assert_surfaces_close(actual: &Surface, expected: &Surface, tolerance: u8, context: &str) {
    assert_eq!(actual.size(), expected.size(), "{context}: size");
    for (index, (actual, expected)) in actual.pixels().iter().zip(expected.pixels()).enumerate() {
        for channel in 0..3 {
            assert!(
                actual.to_array()[channel].abs_diff(expected.to_array()[channel]) <= tolerance,
                "{context}: pixel {index} channel {channel}: {} vs {}",
                actual.to_array()[channel],
                expected.to_array()[channel]
            );
        }
        assert_eq!(actual.a, expected.a, "{context}: pixel {index} alpha");
    }
}

// ---------------------------------------------------------------------------
// Mandelbrot
// ---------------------------------------------------------------------------

#[test]
fn mandelbrot_known_one_pixel_references() {
    // 1x1: the single pixel samples c = center exactly.
    let input = Surface::new(1, 1, pixel(10, 20, 30, 77));
    for (center_x, center_y, expected) in [
        (-0.5f32, 0.0f32, 255u8),
        (0.0, 0.0, 255),
        (-2.0, 0.0, 255),
        (2.5, 0.0, 2),
        (1.5, 0.0, 4),
        (0.5, 0.0, 10),
    ] {
        let out = mandelbrot(&input, 1.0, center_x, center_y);
        assert_eq!(
            out.pixels()[0],
            pixel(expected, expected, expected, 77),
            "center ({center_x},{center_y})"
        );
    }
    assert_eq!(MANDELBROT_ITERATIONS, 128);
}

#[test]
fn mandelbrot_matches_the_independent_reference() {
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (9, 7), (13, 5)] {
        let input = surface_of(
            width,
            height,
            vec![pixel(1, 2, 3, 200); (width * height) as usize],
        );
        for zoom in [
            0.0f32,
            0.1,
            0.5,
            1.0,
            2.0,
            8.0,
            100.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            for (center_x, center_y) in [
                (-0.5f32, 0.0f32),
                (0.0, 0.0),
                (-2.0, 0.0),
                (2.5, 0.0),
                (1.5, 0.0),
                (0.5, 0.0),
                (-2.5, 2.5),
                (f32::NAN, f32::NAN),
                (f32::INFINITY, f32::NEG_INFINITY),
            ] {
                let expected = reference_mandelbrot(&input, zoom, center_x, center_y);
                let actual = mandelbrot(&input, zoom, center_x, center_y);
                assert_surfaces_close(
                    &actual,
                    &expected,
                    2,
                    &format!("{width}x{height} zoom {zoom} center {center_x}/{center_y}"),
                );
                for (index, (source, result)) in
                    input.pixels().iter().zip(actual.pixels()).enumerate()
                {
                    assert_eq!(source.a, result.a, "alpha at pixel {index}");
                    assert_eq!(
                        (result.r, result.g, result.b),
                        (result.r, result.r, result.r)
                    );
                }
            }
        }
    }
    // Sanitizers and constants.
    assert_eq!(sanitize_fractal_zoom(f32::NAN), 1.0);
    assert_eq!(sanitize_fractal_zoom(0.0), 0.1);
    assert_eq!(sanitize_fractal_zoom(100.0), 8.0);
    assert_eq!(sanitize_mandelbrot_center_x(f32::NAN), -0.5);
    assert_eq!(sanitize_mandelbrot_center_y(f32::NAN), 0.0);
    assert_eq!(sanitize_mandelbrot_center_x(-100.0), -2.5);
    assert_eq!(sanitize_mandelbrot_center_y(100.0), 2.5);
    assert_eq!((MANDELBROT_MIN_CENTER, MANDELBROT_MAX_CENTER), (-2.5, 2.5));
    // Metadata: mode 44 / label / serde / never identity.
    let default = EffectSpec::Mandelbrot {
        zoom: 1.0,
        center_x: -0.5,
        center_y: 0.0,
    };
    assert_eq!(default.mode_id(), 44);
    assert_eq!(default.label(), "Mandelbrot");
    assert_eq!(EffectSpec::from_mode_id(44), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(!default.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"mandelbrot\":{\"zoom\":1.0,\"center_x\":-0.5,\"center_y\":0.0}}"
    );
}

// ---------------------------------------------------------------------------
// Julia
// ---------------------------------------------------------------------------

#[test]
fn julia_center_pixel_is_zoom_independent_and_reference_matches() {
    // The centre pixel has z0 = 0 for every zoom/size; its grey level is fixed.
    for size in [1u32, 3, 5, 9] {
        let input = Surface::new(size, size, Rgba8::TRANSPARENT);
        let reference = julia_fractal(&input, 1.0, 45.0, 64);
        let center = vpaint_core::Point::new((size / 2) as i32, (size / 2) as i32);
        let center_grey = reference.get(center).expect("centre");
        for zoom in [0.1f32, 0.5, 1.0, 2.0, 8.0] {
            let out = julia_fractal(&input, zoom, 45.0, 64);
            assert_eq!(
                out.get(center),
                Some(center_grey),
                "centre must not depend on zoom {zoom} (size {size})"
            );
        }
    }
    for (width, height) in [(1u32, 1u32), (3, 2), (5, 5), (9, 7), (13, 5)] {
        let input = surface_of(
            width,
            height,
            vec![pixel(9, 8, 7, 123); (width * height) as usize],
        );
        for zoom in [0.0f32, 0.1, 1.0, 8.0, 100.0, f32::NAN, f32::INFINITY] {
            for angle in [
                0.0f32,
                45.0,
                90.0,
                180.0,
                360.0,
                f32::NAN,
                f32::INFINITY,
                -45.0,
            ] {
                for iterations in [0u32, 16, 32, 64, 128, 256, 1000] {
                    let expected = reference_julia(&input, zoom, angle, iterations);
                    let actual = julia_fractal(&input, zoom, angle, iterations);
                    assert_surfaces_close(
                        &actual,
                        &expected,
                        2,
                        &format!("{width}x{height} z{zoom} a{angle} i{iterations}"),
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
    // Sanitizers and constants.
    assert_eq!(sanitize_julia_angle(f32::NAN), 45.0);
    assert_eq!(sanitize_julia_angle(-10.0), 0.0);
    assert_eq!(sanitize_julia_angle(400.0), 360.0);
    assert_eq!(sanitize_julia_iterations(0), 64);
    assert_eq!(sanitize_julia_iterations(1), 16);
    assert_eq!(sanitize_julia_iterations(1000), 256);
    assert_eq!(
        (
            JULIA_MIN_ITERATIONS,
            JULIA_MAX_ITERATIONS,
            JULIA_DEFAULT_ITERATIONS
        ),
        (16, 256, 64)
    );
    assert_eq!(JULIA_DEFAULT_ANGLE, 45.0);
    // Metadata: mode 43 / label / serde / never identity.
    let default = EffectSpec::JuliaFractal {
        zoom: 1.0,
        angle_degrees: 45.0,
        iterations: 64,
    };
    assert_eq!(default.mode_id(), 43);
    assert_eq!(default.label(), "Julia Fractal");
    assert_eq!(EffectSpec::from_mode_id(43), Some(default));
    assert!(!default.is_identity());
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"julia_fractal\":{\"zoom\":1.0,\"angle_degrees\":45.0,\"iterations\":64}}"
    );
}

#[test]
fn fractal_dispatch_keeps_alpha_and_respects_empty_surfaces() {
    let input = surface_of(
        9,
        7,
        (0..63)
            .map(|index| pixel((index * 7) as u8, 40, 200, (index * 11) as u8))
            .collect(),
    );
    let before = input.clone();
    for spec in [
        EffectSpec::JuliaFractal {
            zoom: 1.0,
            angle_degrees: 45.0,
            iterations: 64,
        },
        EffectSpec::JuliaFractal {
            zoom: 4.0,
            angle_degrees: 200.0,
            iterations: 16,
        },
        EffectSpec::Mandelbrot {
            zoom: 1.0,
            center_x: -0.5,
            center_y: 0.0,
        },
        EffectSpec::Mandelbrot {
            zoom: 0.5,
            center_x: 1.5,
            center_y: -1.5,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::JuliaFractal {
                zoom,
                angle_degrees,
                iterations,
            } => julia_fractal(&input, zoom, angle_degrees, iterations),
            EffectSpec::Mandelbrot {
                zoom,
                center_x,
                center_y,
            } => mandelbrot(&input, zoom, center_x, center_y),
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
        let out = julia_fractal(&empty, 1.0, 45.0, 64);
        assert_eq!((out.width(), out.height()), (width, height));
        let out = mandelbrot(&empty, 1.0, -0.5, 0.0);
        assert_eq!((out.width(), out.height()), (width, height));
    }
}

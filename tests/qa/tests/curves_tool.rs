//! Cross-crate tests: the Curves effect (`EffectSpec::Curves`).
//!
//! The 256-entry LUT is verified against an independent piecewise-linear
//! reference for identity, S-curve, inverted, flat, non-monotonic and
//! endpoint-constant control points — including the documented last segment
//! span (192..255 = 63). Additionally: `curve_channel` parity, alpha
//! preservation, application through `apply_effect`/`apply_effect_pixel`,
//! masking, identity/no-op semantics and Undo. GPU bit-exact parity lives in
//! `effects_gpu.rs`.

use vpaint_core::{
    CURVE_KNOTS, CURVES_IDENTITY, Document, EffectSpec, History, Point, Rect, Rgba8, Selection,
    Surface, apply_effect, apply_effect_pixel, apply_masked, curve_channel, curves_lut,
};

fn pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8,
                ),
            );
        }
    }
    surface
}

fn ramp_surface() -> Surface {
    // 256x1 surface with every input byte value in R/G/B and a varying alpha.
    let mut surface = Surface::transparent(256, 1);
    for x in 0..256u32 {
        surface.set(
            Point::new(x as i32, 0),
            Rgba8::new(x as u8, (255 - x) as u8, (x * 7 % 256) as u8, x as u8),
        );
    }
    surface
}

/// Independent piecewise-linear reference for the documented Curves mapping.
fn reference_curve(input: u8, points: [u8; 5]) -> u8 {
    // Segment: first index whose right knot is >= input; the last segment
    // (192..255, span 63) is the fallback.
    let mut segment = CURVE_KNOTS.len() - 2;
    for index in 0..CURVE_KNOTS.len() - 1 {
        if u32::from(input) <= u32::from(CURVE_KNOTS[index + 1]) {
            segment = index;
            break;
        }
    }
    let x0 = f64::from(CURVE_KNOTS[segment]);
    let x1 = f64::from(CURVE_KNOTS[segment + 1]);
    let t = (f64::from(input) - x0) / (x1 - x0);
    let y0 = f64::from(points[segment]);
    let y1 = f64::from(points[segment + 1]);
    let value = y0 + (y1 - y0) * t;
    value.round().clamp(0.0, 255.0) as u8
}

fn curves(points: [u8; 5]) -> EffectSpec {
    EffectSpec::Curves { points }
}

fn is_identity_spec(points: [u8; 5]) -> bool {
    curves(points).is_identity()
}

// ---------------------------------------------------------------------------
// LUT reference
// ---------------------------------------------------------------------------

#[test]
fn curves_lut_matches_the_independent_piecewise_linear_reference() {
    let point_sets: [[u8; 5]; 10] = [
        CURVES_IDENTITY,
        [0, 32, 128, 224, 255],    // S-curve
        [255, 191, 127, 63, 0],    // inverted
        [0, 0, 0, 0, 0],           // all black
        [255, 255, 255, 255, 255], // all white
        [0, 255, 128, 255, 0],     // non-monotonic
        [128, 128, 128, 128, 128], // flat mid
        [10, 64, 128, 192, 250],   // clamped endpoints
        [0, 64, 128, 192, 192],    // constant last segment
        [255, 0, 255, 0, 255],     // zig-zag
    ];
    for points in point_sets {
        let lut = curves_lut(points);
        for (input, &output) in lut.iter().enumerate() {
            assert_eq!(
                output,
                reference_curve(input as u8, points),
                "lut[{input}] for {points:?}"
            );
        }
        // `curve_channel` and the LUT must agree for every byte.
        for input in 0..=255u8 {
            assert_eq!(
                curve_channel(input, points),
                lut[input as usize],
                "curve_channel({input}) for {points:?}"
            );
        }
        // Curve metadata is the documented knot grid.
        assert_eq!(CURVE_KNOTS, [0, 64, 128, 192, 255]);
        assert_eq!(CURVES_IDENTITY, CURVE_KNOTS);
    }
}

#[test]
fn curves_reference_values_for_identity_and_s_curve() {
    // Identity is the plain ramp.
    let identity = curves_lut(CURVES_IDENTITY);
    for (input, &output) in identity.iter().enumerate() {
        assert_eq!(output, input as u8);
    }

    // S-curve [0,32,128,224,255]: x=96 is the middle of the first segment.
    let s_curve = [0, 32, 128, 224, 255];
    assert_eq!(curve_channel(0, s_curve), 0);
    assert_eq!(curve_channel(64, s_curve), 32);
    assert_eq!(curve_channel(96, s_curve), 80);
    assert_eq!(curve_channel(128, s_curve), 128);
    assert_eq!(curve_channel(160, s_curve), 176);
    assert_eq!(curve_channel(192, s_curve), 224);
    assert_eq!(curve_channel(255, s_curve), 255);

    // The last segment spans 192..255 (63), not 64: x=254 distinguishes the
    // correct interpolation (254.508 -> 255) from a span-64 variant (254.03 -> 254).
    assert_eq!(curve_channel(254, s_curve), 255);

    // Endpoints are constant for every control-point set.
    for points in [
        [0, 0, 0, 0, 0],
        [255, 255, 255, 255, 255],
        [12, 34, 56, 78, 90],
        [255, 0, 255, 0, 255],
    ] {
        assert_eq!(curve_channel(0, points), points[0]);
        assert_eq!(curve_channel(255, points), points[4]);
    }

    // Non-monotonic control points are allowed and produce a non-monotonic LUT.
    let zig_zag = curves_lut([255, 0, 255, 0, 255]);
    assert!(zig_zag.windows(2).any(|pair| pair[0] > pair[1]));
    assert!(zig_zag.windows(2).any(|pair| pair[0] < pair[1]));
}

// ---------------------------------------------------------------------------
// Effect application / alpha / masking
// ---------------------------------------------------------------------------

#[test]
fn curves_apply_effect_uses_the_lut_and_keeps_alpha() {
    let input = pattern_surface(9, 5, 7);
    let before = input.clone();
    let points = [0, 32, 128, 224, 255];
    let lut = curves_lut(points);
    let out = apply_effect(&input, &curves(points));

    assert_eq!(out.size(), input.size());
    for (source, result) in input.pixels().iter().zip(out.pixels()) {
        assert_eq!(
            (result.r, result.g, result.b),
            (
                lut[source.r as usize],
                lut[source.g as usize],
                lut[source.b as usize]
            ),
            "curves must apply the LUT per RGB channel"
        );
        assert_eq!(
            result.a, source.a,
            "curves must keep alpha byte-identically"
        );
    }
    assert_eq!(input, before, "apply_effect must not mutate its input");

    // The pointwise helper mirrors the LUT for a single pixel.
    let source = Rgba8::new(10, 96, 254, 200);
    let result = apply_effect_pixel(source, &curves(points));
    assert_eq!(
        (result.r, result.g, result.b),
        (
            lut[source.r as usize],
            lut[source.g as usize],
            lut[source.b as usize]
        )
    );
    assert_eq!(result.a, source.a);
}

#[test]
fn curves_apply_to_every_input_byte_via_the_ramp_surface() {
    let input = ramp_surface();
    for points in [
        CURVES_IDENTITY,
        [0, 32, 128, 224, 255],
        [255, 0, 255, 0, 255],
    ] {
        let lut = curves_lut(points);
        let out = apply_effect(&input, &curves(points));
        for x in 0..256usize {
            let result = out.get(Point::new(x as i32, 0)).unwrap();
            assert_eq!(result.r, lut[x], "red ramp byte {x} for {points:?}");
            assert_eq!(result.g, lut[255 - x], "green ramp byte {x} for {points:?}");
            assert_eq!(result.a, x as u8, "alpha must stay byte-identical");
        }
    }
}

#[test]
fn curves_respect_the_selection_mask() {
    let base = pattern_surface(8, 6, 3);
    let points = [0, 32, 128, 224, 255];
    let effected = apply_effect(&base, &curves(points));
    let selection = Selection::rectangle(8, 6, Rect::new(2, 1, 4, 3));
    let out = apply_masked(&base, &effected, Some(&selection));

    for y in 0..6 {
        for x in 0..8 {
            let point = Point::new(x, y);
            let inside = (2..6).contains(&x) && (1..4).contains(&y);
            assert_eq!(
                out.get(point),
                if inside {
                    effected.get(point)
                } else {
                    base.get(point)
                },
                "masked curves at {point:?}"
            );
        }
    }
    // Alpha stays byte-identical through the mask as well.
    for (source, result) in base.pixels().iter().zip(out.pixels()) {
        assert_eq!(source.a, result.a);
    }
}

// ---------------------------------------------------------------------------
// Identity / no-op / UI-near logic
// ---------------------------------------------------------------------------

#[test]
fn curves_identity_is_a_byte_exact_noop() {
    let input = pattern_surface(6, 4, 11);
    let spec = curves(CURVES_IDENTITY);
    assert!(spec.is_identity());
    assert_eq!(
        apply_effect(&input, &spec),
        input,
        "identity curves must be a byte-exact no-op"
    );

    // Any non-neutral control point set reshapes at least one value; use the
    // full 0..=255 ramp so a control point beyond the pattern's value range
    // still has a matching input byte.
    let ramp = ramp_surface();
    for points in [
        [0, 32, 128, 224, 255],
        [0, 64, 128, 192, 192],
        [1, 64, 128, 192, 255],
        [0, 64, 129, 192, 255],
        [0, 64, 128, 192, 254],
    ] {
        let spec = curves(points);
        assert!(!spec.is_identity(), "{points:?} must not be an identity");
        assert_ne!(
            apply_effect(&ramp, &spec),
            ramp,
            "{points:?} must change the ramp image"
        );
    }

    // The UI skip rule is exactly `is_identity()`; identity points serialize to
    // the neutral spec.
    assert!(is_identity_spec(CURVES_IDENTITY));
    assert!(!is_identity_spec([0, 0, 0, 0, 0]));
    assert!(!is_identity_spec([255, 255, 255, 255, 255]));
}

#[test]
fn curves_on_a_document_layer_are_undoable() {
    let mut doc = Document::new(6, 4);
    doc.active_layer_mut().surface = pattern_surface(6, 4, 5);
    doc.add_layer("overlay");
    doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    doc.set_active_index(0);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    let effected = apply_effect(&doc.active_layer().surface, &curves([0, 32, 128, 224, 255]));
    doc.active_layer_mut().surface = effected;
    assert_ne!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.layers()[1].surface, Surface::new(6, 4, Rgba8::BLUE));

    let previous = history.undo(&doc).expect("undo curves");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}

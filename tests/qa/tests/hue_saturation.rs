//! Cross-crate tests: the Hue/Saturation effect and the public HSL helpers.
//!
//! `HueSaturation { hue, saturation, lightness }` converts each sRGB pixel to
//! HSL, shifts `h = (h + hue) mod 360`, adds/clamps saturation and lightness,
//! converts back with the classic hue2rgb formula and keeps alpha byte-identical;
//! all-zero parameters are a byte-exact early-return identity. Shifts are
//! sanitized (hue `[-180, 180]`, saturation/lightness `[-1, 1]`, NaN → 0).

use vpaint_core::{
    Document, EffectSpec, HUE_SATURATION_HUE_LIMIT, History, Point, Rect, Rgba8, Selection,
    Surface, apply_effect, apply_masked,
    effects::{hsl_to_rgb, hue_saturation, rgb_to_hsl, sanitize_hue},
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

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Independent HSL reference
// ---------------------------------------------------------------------------

fn reference_rgb_to_hsl(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    if delta <= f32::EPSILON {
        return [0.0, 0.0, lightness.clamp(0.0, 1.0)];
    }
    let saturation = if lightness > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let mut hue = if (max - r).abs() <= f32::EPSILON {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() <= f32::EPSILON {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    [
        hue.rem_euclid(360.0),
        saturation.clamp(0.0, 1.0),
        lightness.clamp(0.0, 1.0),
    ]
}

fn reference_hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let saturation = saturation.clamp(0.0, 1.0);
    let lightness = lightness.clamp(0.0, 1.0);
    if saturation <= f32::EPSILON {
        return [lightness, lightness, lightness];
    }
    let h = hue.rem_euclid(360.0) / 360.0;
    let q = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let p = 2.0 * lightness - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

fn reference_sanitize_hue(hue: f32) -> f32 {
    // NaN -> 0; infinities saturate at the limit.
    if hue.is_nan() {
        0.0
    } else {
        hue.clamp(-HUE_SATURATION_HUE_LIMIT, HUE_SATURATION_HUE_LIMIT)
    }
}

fn reference_signed(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

fn reference_hue_saturation(input: &Surface, hue: f32, saturation: f32, lightness: f32) -> Surface {
    let hue = reference_sanitize_hue(hue);
    let saturation = reference_signed(saturation);
    let lightness = reference_signed(lightness);
    let mut out = input.clone();
    if (hue == 0.0 && saturation == 0.0 && lightness == 0.0) || input.is_empty() {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        let [pixel_hue, pixel_saturation, pixel_lightness] = reference_rgb_to_hsl(r, g, b);
        let [r, g, b] = reference_hsl_to_rgb(
            (pixel_hue + hue).rem_euclid(360.0),
            (pixel_saturation + saturation).clamp(0.0, 1.0),
            (pixel_lightness + lightness).clamp(0.0, 1.0),
        );
        out.pixels_mut()[index] = Rgba8::new(unorm(r), unorm(g), unorm(b), pixel.a);
    }
    out
}

fn hsl_spec(hue: f32, saturation: f32, lightness: f32) -> EffectSpec {
    EffectSpec::HueSaturation {
        hue,
        saturation,
        lightness,
    }
}

// ---------------------------------------------------------------------------
// HSL helper formulas
// ---------------------------------------------------------------------------

#[test]
fn rgb_to_hsl_reference_values_and_roundtrip() {
    for (name, rgb, expected_hsl) in [
        ("red", [1.0f32, 0.0, 0.0], [0.0f32, 1.0, 0.5]),
        ("green", [0.0, 1.0, 0.0], [120.0, 1.0, 0.5]),
        ("blue", [0.0, 0.0, 1.0], [240.0, 1.0, 0.5]),
        ("yellow", [1.0, 1.0, 0.0], [60.0, 1.0, 0.5]),
        ("cyan", [0.0, 1.0, 1.0], [180.0, 1.0, 0.5]),
        ("magenta", [1.0, 0.0, 1.0], [300.0, 1.0, 0.5]),
        ("white", [1.0, 1.0, 1.0], [0.0, 0.0, 1.0]),
        ("black", [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ("gray", [0.5, 0.5, 0.5], [0.0, 0.0, 0.5]),
    ] {
        let actual = rgb_to_hsl(rgb[0], rgb[1], rgb[2]);
        assert!(
            (actual[0] - expected_hsl[0]).abs() < 1e-4
                && (actual[1] - expected_hsl[1]).abs() < 1e-4
                && (actual[2] - expected_hsl[2]).abs() < 1e-4,
            "{name}: {actual:?} != {expected_hsl:?}"
        );
        // Roundtrip through HSL restores the RGB channels.
        let back = hsl_to_rgb(actual[0], actual[1], actual[2]);
        for channel in 0..3 {
            assert!(
                (back[channel] - rgb[channel]).abs() < 1e-5,
                "{name} roundtrip"
            );
        }
    }

    // Auxiliary function parity and grey handling.
    for value in [0.0f32, 0.1, 0.25, 0.5, 0.75, 1.0] {
        let rgb = [value, value, value];
        assert_eq!(
            rgb_to_hsl(rgb[0], rgb[1], rgb[2]),
            reference_rgb_to_hsl(rgb[0], rgb[1], rgb[2])
        );
        assert_eq!(rgb_to_hsl(value, value, value)[1], 0.0);
        assert_eq!(hsl_to_rgb(37.0, 0.0, value), [value, value, value]);
    }
}

#[test]
fn hsl_to_rgb_reference_values() {
    for (hsl, expected) in [
        ([0.0f32, 1.0, 0.5], [1.0f32, 0.0, 0.0]),
        ([120.0, 1.0, 0.5], [0.0, 1.0, 0.0]),
        ([240.0, 1.0, 0.5], [0.0, 0.0, 1.0]),
        ([60.0, 1.0, 0.5], [1.0, 1.0, 0.0]),
        ([180.0, 1.0, 0.5], [0.0, 1.0, 1.0]),
        ([300.0, 1.0, 0.5], [1.0, 0.0, 1.0]),
        ([0.0, 0.0, 0.5], [0.5, 0.5, 0.5]),
        ([200.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
        ([200.0, 1.0, 1.0], [1.0, 1.0, 1.0]),
    ] {
        let actual = hsl_to_rgb(hsl[0], hsl[1], hsl[2]);
        for channel in 0..3 {
            assert!(
                (actual[channel] - expected[channel]).abs() < 1e-5,
                "hsl {hsl:?}: {actual:?} != {expected:?}"
            );
            assert_eq!(
                actual[channel],
                reference_hsl_to_rgb(hsl[0], hsl[1], hsl[2])[channel]
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Literal reference cases
// ---------------------------------------------------------------------------

fn solid_surface(color: Rgba8, size: u32) -> Surface {
    Surface::new(size, size, color)
}

#[test]
fn hue_shifts_rotate_primary_colors_with_wrapping() {
    // Red +120° -> green, blue +120° -> red (wrap), red -120° -> blue.
    let red = hue_saturation(&solid_surface(Rgba8::RED, 2), 120.0, 0.0, 0.0);
    assert_eq!(red.get(Point::new(0, 0)), Some(Rgba8::opaque(0, 255, 0)));
    let blue = hue_saturation(&solid_surface(Rgba8::BLUE, 2), 120.0, 0.0, 0.0);
    assert_eq!(blue.get(Point::new(0, 0)), Some(Rgba8::opaque(255, 0, 0)));
    let red_to_blue = hue_saturation(&solid_surface(Rgba8::RED, 2), -120.0, 0.0, 0.0);
    assert_eq!(
        red_to_blue.get(Point::new(0, 0)),
        Some(Rgba8::opaque(0, 0, 255))
    );
    // Hue ±180 wrap to the same rotation.
    let plus = hue_saturation(&solid_surface(Rgba8::RED, 2), 180.0, 0.0, 0.0);
    let minus = hue_saturation(&solid_surface(Rgba8::RED, 2), -180.0, 0.0, 0.0);
    assert_eq!(plus, minus);
    // Hue is clamped to [-180, 180] before shifting: +240° behaves like +180°
    // (red -> cyan), not like a full extra rotation.
    let clamped = hue_saturation(&solid_surface(Rgba8::RED, 2), 240.0, 0.0, 0.0);
    assert_eq!(clamped, plus);
    assert_eq!(
        clamped.get(Point::new(0, 0)),
        Some(Rgba8::opaque(0, 255, 255))
    );
    assert_eq!(sanitize_hue(240.0), 180.0);
}

#[test]
fn saturation_and_lightness_reference_cases() {
    // Red with saturation -1 becomes neutral grey (l = 0.5 -> 128).
    let grey = hue_saturation(&solid_surface(Rgba8::RED, 2), 0.0, -1.0, 0.0);
    assert_eq!(
        grey.get(Point::new(0, 0)),
        Some(Rgba8::opaque(128, 128, 128))
    );

    // Lightness extremes: +0.5 -> white, -0.5 -> black.
    let white = hue_saturation(&solid_surface(Rgba8::RED, 2), 0.0, 0.0, 0.5);
    assert_eq!(white.get(Point::new(0, 0)), Some(Rgba8::WHITE));
    let black = hue_saturation(&solid_surface(Rgba8::RED, 2), 0.0, 0.0, -0.5);
    assert_eq!(black.get(Point::new(0, 0)), Some(Rgba8::BLACK));

    // Grey + saturation gains a red tint (hue 0) without changing green/blue.
    let tinted = hue_saturation(
        &solid_surface(Rgba8::opaque(128, 128, 128), 2),
        0.0,
        0.5,
        0.0,
    );
    let pixel = tinted.get(Point::new(0, 0)).unwrap();
    assert!(
        pixel.r > pixel.g,
        "grey+saturation must gain a red tint: {pixel:?}"
    );
    assert_eq!(pixel.g, pixel.b, "grey+sat must stay neutral in G/B");

    // Hue-only leaves greys unchanged.
    let grey_surface = solid_surface(Rgba8::opaque(90, 90, 90), 3);
    assert_eq!(hue_saturation(&grey_surface, 123.0, 0.0, 0.0), grey_surface);
}

#[test]
fn hue_saturation_matches_the_independent_reference() {
    for (width, height) in [(1u32, 1u32), (5, 3), (6, 5), (9, 9), (1, 7)] {
        let input = pattern_surface(width, height, 7);
        let before = input.clone();
        for (hue, saturation, lightness) in [
            (0.0f32, 0.0f32, 0.0f32),
            (120.0, 0.0, 0.0),
            (-90.0, 0.0, 0.0),
            (0.0, 0.5, 0.0),
            (0.0, -1.0, 0.0),
            (0.0, 0.0, 0.5),
            (0.0, 0.0, -0.5),
            (45.0, 0.25, -0.25),
            (180.0, 1.0, 0.5),
            (-180.0, -1.0, -0.5),
            (f32::NAN, f32::NAN, f32::NAN),
            (400.0, 5.0, -5.0),
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY),
        ] {
            assert_eq!(
                hue_saturation(&input, hue, saturation, lightness),
                reference_hue_saturation(&input, hue, saturation, lightness),
                "{width}x{height} hue {hue} sat {saturation} light {lightness}"
            );
        }
        assert_eq!(input, before, "hue/saturation must not mutate its input");
    }
}

// ---------------------------------------------------------------------------
// Identity / sanitizing / alpha / metadata
// ---------------------------------------------------------------------------

#[test]
fn zero_parameters_are_a_byte_exact_identity() {
    let input = pattern_surface(7, 5, 3);
    // Includes transparent pixels: the early return preserves their RGB too.
    assert_eq!(hue_saturation(&input, 0.0, 0.0, 0.0), input);
    assert_eq!(hue_saturation(&input, -0.0, 0.0, 0.0), input);
    // Sanitized neutral (NaN / out-of-range) is handled by the core exactly like
    // zero shifts; the sanitized spec is an identity.
    assert!(hsl_spec(0.0, 0.0, 0.0).is_identity());
    assert!(
        hsl_spec(f32::NAN, f32::NAN, f32::NAN)
            .sanitized()
            .is_identity()
    );
    assert!(!hsl_spec(0.1, 0.0, 0.0).is_identity());
    // A zero-parameter spec returns the input unchanged even with alpha 0 pixels.
    let mut transparent = Surface::transparent(2, 1);
    transparent.set(Point::new(0, 0), Rgba8::new(7, 8, 9, 0));
    assert_eq!(hue_saturation(&transparent, 0.0, 0.0, 0.0), transparent);
}

#[test]
fn shifts_are_sanitized_like_the_effect_spec() {
    assert_eq!(HUE_SATURATION_HUE_LIMIT, 180.0);
    for (hue, expected) in [
        (f32::NAN, 0.0f32),
        (f32::INFINITY, 180.0),
        (f32::NEG_INFINITY, -180.0),
        (200.0, 180.0),
        (-200.0, -180.0),
        (30.0, 30.0),
    ] {
        assert_eq!(sanitize_hue(hue), expected);
    }
    // The effect and the spec sanitizer agree: out-of-range shifts behave like
    // their clamped value, NaN like 0.
    let input = pattern_surface(6, 4, 2);
    assert_eq!(
        hue_saturation(&input, 1000.0, 7.0, -7.0),
        hue_saturation(&input, 180.0, 1.0, -1.0)
    );
    assert_eq!(
        hue_saturation(&input, f32::NAN, f32::NAN, f32::NAN),
        hue_saturation(&input, 0.0, 0.0, 0.0)
    );
    assert_eq!(
        hsl_spec(1000.0, 7.0, -7.0).sanitized(),
        hsl_spec(180.0, 1.0, -1.0)
    );
}

#[test]
fn alpha_is_byte_identical_and_metadata_is_stable() {
    let input = pattern_surface(9, 6, 11);
    for (hue, saturation, lightness) in [(90.0f32, 0.5f32, 0.1f32), (-45.0, -0.5, -0.2)] {
        let out = hue_saturation(&input, hue, saturation, lightness);
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "alpha must be byte-identical");
        }
    }
    let spec = hsl_spec(30.0, 0.5, -0.25);
    assert_eq!(spec.label(), "Hue/Saturation");
    assert_eq!(spec.mode_id(), 18);
    assert_eq!(EffectSpec::from_mode_id(18), Some(hsl_spec(0.0, 0.0, 0.0)));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert!(
        EffectSpec::ALL
            .iter()
            .any(|spec| matches!(spec, EffectSpec::HueSaturation { .. }))
    );
    assert_eq!(
        serde_json::to_string(&spec).unwrap(),
        "{\"hue_saturation\":{\"hue\":30.0,\"saturation\":0.5,\"lightness\":-0.25}}"
    );
    assert_eq!(
        serde_json::from_str::<EffectSpec>(
            "{\"hue_saturation\":{\"hue\":30.0,\"saturation\":0.5,\"lightness\":-0.25}}"
        )
        .unwrap(),
        spec
    );
}

// ---------------------------------------------------------------------------
// Application / masking / undo
// ---------------------------------------------------------------------------

#[test]
fn hue_saturation_dispatches_through_apply_effect() {
    let input = pattern_surface(6, 4, 2);
    assert_eq!(
        apply_effect(&input, &hsl_spec(60.0, 0.25, -0.1)),
        hue_saturation(&input, 60.0, 0.25, -0.1)
    );
}

#[test]
fn hue_saturation_respects_the_selection_mask() {
    let base = pattern_surface(10, 8, 5);
    let spec = hsl_spec(90.0, 0.5, 0.1);
    let effected = apply_effect(&base, &spec);
    let selection = Selection::rectangle(10, 8, Rect::new(2, 1, 5, 4));
    let masked = apply_masked(&base, &effected, Some(&selection));
    for y in 0..8 {
        for x in 0..10 {
            let point = Point::new(x, y);
            let inside = (2..7).contains(&x) && (1..5).contains(&y);
            assert_eq!(
                masked.get(point),
                if inside {
                    effected.get(point)
                } else {
                    base.get(point)
                },
                "masked hue/saturation at {point:?}"
            );
        }
    }
    assert_eq!(
        apply_masked(&base, &effected, Some(&Selection::empty(10, 8))),
        base
    );
}

#[test]
fn hue_saturation_on_a_document_layer_is_undoable() {
    let mut doc = Document::new(8, 6);
    doc.active_layer_mut().surface = pattern_surface(8, 6, 9);
    doc.add_layer("overlay");
    doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    doc.set_active_index(0);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    let effected = apply_effect(&doc.active_layer().surface, &hsl_spec(120.0, 0.0, 0.0));
    doc.active_layer_mut().surface = effected;
    assert_ne!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.layers()[1].surface, Surface::new(8, 6, Rgba8::BLUE));

    let restored = history.undo(&doc).expect("undo hue/saturation");
    doc.restore(restored);
    assert_eq!(doc.snapshot().layers, before.layers);
}

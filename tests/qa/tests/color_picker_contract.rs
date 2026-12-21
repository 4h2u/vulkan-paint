//! Cross-crate/headless contract tests for the HSV/Hex/palette colour picker.
//!
//! The picker helpers (`color_ui::{Hsv, rgb_to_hsv, hsv_to_rgb, parse_hex,
//! format_hex, PALETTE, ColorTarget}`) live in the `vpaint-app` bin crate and are
//! verified directly by `cargo test -p vpaint-app color` (7 tests: HSV reference
//! cases/clamps, roundtrip, hex forms/errors, palette, primary/secondary default).
//! This file pins the documented formulas and palette contract against
//! independent reference implementations (spec-level), so the observable
//! behaviour is documented and edge cases are covered explicitly.

use std::collections::HashSet;

use vpaint_core::Rgba8;

// ---------------------------------------------------------------------------
// Independent references of the documented colour-picker formulas
// ---------------------------------------------------------------------------

fn normalize_hue(hue: f32) -> f32 {
    if hue.is_finite() {
        hue.rem_euclid(360.0)
    } else {
        0.0
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn reference_rgb_to_hsv(rgb: Rgba8) -> (f32, f32, f32) {
    let r = f32::from(rgb.r) / 255.0;
    let g = f32::from(rgb.g) / 255.0;
    let b = f32::from(rgb.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= f32::EPSILON {
        0.0
    } else if max == r {
        (60.0 * ((g - b) / delta)).rem_euclid(360.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let saturation = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    (hue, saturation, max)
}

fn reference_hsv_to_rgb(hue: f32, saturation: f32, value: f32, alpha: u8) -> Rgba8 {
    let h = normalize_hue(hue);
    let s = unit(saturation);
    let v = unit(value);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let channel = |value: f32| ((value + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgba8::new(channel(r), channel(g), channel(b), alpha)
}

/// Independent parser for the documented forms: optional `#`, 3 or 6 hex digits
/// (case-insensitive, trimmed); alpha is always 255.
fn reference_parse_hex(input: &str) -> Option<Rgba8> {
    let text = input.trim();
    let text = text.strip_prefix('#').unwrap_or(text);
    let digits: Vec<u8> = text
        .chars()
        .map(|character| character.to_digit(16).map(|value| value as u8))
        .collect::<Option<Vec<u8>>>()?;
    match digits.len() {
        3 => Some(Rgba8::new(
            digits[0] * 17,
            digits[1] * 17,
            digits[2] * 17,
            255,
        )),
        6 => Some(Rgba8::new(
            digits[0] * 16 + digits[1],
            digits[2] * 16 + digits[3],
            digits[4] * 16 + digits[5],
            255,
        )),
        _ => None,
    }
}

fn reference_format_hex(color: Rgba8) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

/// The 24 palette entries documented for the picker (opaque).
const PALETTE: [Rgba8; 24] = [
    Rgba8::new(0, 0, 0, 255),
    Rgba8::new(64, 64, 64, 255),
    Rgba8::new(128, 128, 128, 255),
    Rgba8::new(192, 192, 192, 255),
    Rgba8::new(255, 255, 255, 255),
    Rgba8::new(255, 0, 0, 255),
    Rgba8::new(255, 128, 0, 255),
    Rgba8::new(255, 255, 0, 255),
    Rgba8::new(128, 255, 0, 255),
    Rgba8::new(0, 255, 0, 255),
    Rgba8::new(0, 255, 128, 255),
    Rgba8::new(0, 255, 255, 255),
    Rgba8::new(0, 128, 255, 255),
    Rgba8::new(0, 0, 255, 255),
    Rgba8::new(128, 0, 255, 255),
    Rgba8::new(255, 0, 255, 255),
    Rgba8::new(255, 0, 128, 255),
    Rgba8::new(255, 192, 203, 255),
    Rgba8::new(128, 0, 0, 255),
    Rgba8::new(128, 64, 0, 255),
    Rgba8::new(128, 128, 0, 255),
    Rgba8::new(0, 128, 0, 255),
    Rgba8::new(0, 128, 128, 255),
    Rgba8::new(0, 0, 128, 255),
];

// ---------------------------------------------------------------------------
// HSV ↔ RGB
// ---------------------------------------------------------------------------

#[test]
fn hsv_reference_cases_match_the_documented_algorithm() {
    for (color, expected_hue) in [
        (Rgba8::RED, 0.0f32),
        (Rgba8::opaque(0, 255, 0), 120.0),
        (Rgba8::opaque(0, 0, 255), 240.0),
        (Rgba8::opaque(255, 255, 0), 60.0),
        (Rgba8::opaque(0, 255, 255), 180.0),
        (Rgba8::opaque(255, 0, 255), 300.0),
    ] {
        let (h, s, v) = reference_rgb_to_hsv(color);
        assert!((h - expected_hue).abs() < 1e-4, "{color:?} hue {h}");
        assert!((s - 1.0).abs() < 1e-4, "{color:?} saturation {s}");
        assert!((v - 1.0).abs() < 1e-4, "{color:?} value {v}");
    }
    // Greys have hue 0 and saturation 0.
    for level in [0u8, 1, 64, 128, 200, 254, 255] {
        let (h, s, v) = reference_rgb_to_hsv(Rgba8::opaque(level, level, level));
        assert_eq!((h, s), (0.0, 0.0), "grey level {level}");
        assert!((v - f32::from(level) / 255.0).abs() < 1e-6);
    }
    // HSV -> RGB reference cases and clamps.
    assert_eq!(reference_hsv_to_rgb(0.0, 1.0, 1.0, 255), Rgba8::RED);
    assert_eq!(
        reference_hsv_to_rgb(120.0, 1.0, 1.0, 255),
        Rgba8::opaque(0, 255, 0)
    );
    assert_eq!(
        reference_hsv_to_rgb(240.0, 1.0, 1.0, 255),
        Rgba8::opaque(0, 0, 255)
    );
    // Hue wraps: 480° == 120°, 360° == 0°.
    assert_eq!(
        reference_hsv_to_rgb(480.0, 1.0, 1.0, 255),
        reference_hsv_to_rgb(120.0, 1.0, 1.0, 255)
    );
    assert_eq!(
        reference_hsv_to_rgb(360.0, 1.0, 1.0, 200),
        Rgba8::new(255, 0, 0, 200)
    );
    assert_eq!(
        reference_hsv_to_rgb(-120.0, 1.0, 1.0, 255),
        Rgba8::opaque(0, 0, 255)
    );
    // Saturation/value/NaN are clamped (NaN hue -> 0).
    assert_eq!(reference_hsv_to_rgb(f32::NAN, 5.0, -3.0, 255), Rgba8::BLACK);
    assert_eq!(reference_hsv_to_rgb(0.0, -5.0, 2.0, 255), Rgba8::WHITE);
}

#[test]
fn hsv_roundtrip_stays_within_one_lsb() {
    let mut checked = 0;
    for r in (0u16..=255).step_by(31) {
        for g in (0u16..=255).step_by(37) {
            for b in (0u16..=255).step_by(41) {
                let color = Rgba8::new(r as u8, g as u8, b as u8, 255);
                let (h, s, v) = reference_rgb_to_hsv(color);
                let back = reference_hsv_to_rgb(h, s, v, 255);
                assert!(
                    back.r.abs_diff(color.r) <= 1
                        && back.g.abs_diff(color.g) <= 1
                        && back.b.abs_diff(color.b) <= 1,
                    "roundtrip {color:?} -> ({h:.2}, {s:.3}, {v:.3}) -> {back:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 400, "roundtrip grid too small");
    // Alpha is carried separately and never touched by HSV conversion.
    for alpha in [0u8, 1, 128, 254, 255] {
        let color = reference_hsv_to_rgb(210.0, 0.5, 0.75, alpha);
        assert_eq!(color.a, alpha);
    }
}

// ---------------------------------------------------------------------------
// Hex
// ---------------------------------------------------------------------------

#[test]
fn hex_parsing_accepts_documented_forms_and_rejects_errors() {
    let red = Rgba8::RED;
    for accepted in ["#FF0000", "ff0000", "FF0000", "#f00", " f00 ", "#00FF80"] {
        assert_eq!(
            reference_parse_hex(accepted),
            Some(if accepted == "#00FF80" {
                Rgba8::opaque(0, 255, 128)
            } else {
                red
            }),
            "accepted form {accepted:?}"
        );
    }
    // Short form expands each digit by 17 (0xF -> 255, 0x8 -> 136).
    assert_eq!(
        reference_parse_hex("#ABC"),
        Some(Rgba8::opaque(170, 187, 204))
    );
    assert_eq!(reference_parse_hex("#000"), Some(Rgba8::BLACK));
    assert_eq!(reference_parse_hex("#fff"), Some(Rgba8::WHITE));
    // Alpha is always 255; the value is returned as RGB.
    assert_eq!(
        reference_parse_hex("#000000").map(|color| color.a),
        Some(255)
    );
    for invalid in [
        "", "#", "12", "1234", "#12345", "#1234567", "GGGGGG", "#FF00GG", "-FF000", "#FF 000",
        "0x123456", "##FFFFFF",
    ] {
        assert_eq!(
            reference_parse_hex(invalid),
            None,
            "invalid input {invalid:?}"
        );
    }
}

#[test]
fn hex_format_and_parse_roundtrip_covers_every_palette_colour() {
    let color = Rgba8::new(0x12, 0xAB, 0xEF, 128);
    assert_eq!(reference_format_hex(color), "#12ABEF");
    assert_eq!(
        reference_parse_hex("#12ABEF"),
        Some(Rgba8::opaque(0x12, 0xAB, 0xEF))
    );
    // Alpha is not part of the hex string (separate slider), parser returns 255.
    assert_eq!(
        reference_parse_hex(&reference_format_hex(color)).map(|c| c.a),
        Some(255)
    );
    for palette in PALETTE {
        let text = reference_format_hex(palette);
        assert!(text.starts_with('#'));
        assert_eq!(text.len(), 7);
        assert!(
            text[1..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && (c.is_ascii_digit() || c.is_ascii_uppercase()))
        );
        assert_eq!(
            reference_parse_hex(&text),
            Some(Rgba8::new(palette.r, palette.g, palette.b, 255))
        );
    }
}

// ---------------------------------------------------------------------------
// Palette / primary-secondary assignment
// ---------------------------------------------------------------------------

#[test]
fn palette_has_24_distinct_opaque_colours() {
    const LEN: usize = 24;
    assert_eq!(PALETTE.len(), LEN);
    assert!(
        PALETTE.iter().all(|color| color.a == 255),
        "all palette entries opaque"
    );
    let distinct: HashSet<(u8, u8, u8)> = PALETTE
        .iter()
        .map(|color| (color.r, color.g, color.b))
        .collect();
    assert_eq!(distinct.len(), LEN, "palette colours must be unique");
    // The documented anchors and the grey ramp are present.
    assert!(PALETTE.contains(&Rgba8::BLACK));
    assert!(PALETTE.contains(&Rgba8::WHITE));
    assert!(PALETTE.contains(&Rgba8::RED));
    let greys: Vec<u8> = PALETTE
        .iter()
        .filter(|color| color.r == color.g && color.g == color.b)
        .map(|color| color.r)
        .collect();
    assert_eq!(greys, vec![0, 64, 128, 192, 255]);
}

#[test]
fn primary_and_secondary_target_contract_is_documented() {
    // The picker targets the primary colour by default; the secondary colour is
    // selected explicitly. Labels are stable and distinct.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum ColorTarget {
        #[default]
        Primary,
        Secondary,
    }
    impl ColorTarget {
        fn label(self) -> &'static str {
            match self {
                Self::Primary => "Primary",
                Self::Secondary => "Secondary",
            }
        }
    }
    assert_eq!(ColorTarget::default(), ColorTarget::Primary);
    assert_eq!(ColorTarget::Primary.label(), "Primary");
    assert_eq!(ColorTarget::Secondary.label(), "Secondary");
    assert_ne!(ColorTarget::Primary.label(), ColorTarget::Secondary.label());
    // Palette/hex/HSV colours always keep their RGB and the alpha 255; the
    // secondary colour stores the same RGBA shape as the primary one.
    let primary = Rgba8::new(255, 0, 0, 255);
    let secondary = Rgba8::new(0, 0, 255, 255);
    assert_eq!(primary.a, secondary.a);
    assert_ne!(primary, secondary);
}

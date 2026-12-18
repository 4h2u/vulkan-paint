//! Erweiterte Farbwahl: HSV↔RGB, Hex-Parsing/-Formatierung und Standardpalette.
//!
//! UI-frei und headless testbar; die Panel-Integration liegt in `panels.rs`.

use vpaint_core::Rgba8;

/// HSV-Farbe: `h` in Grad (0..=360), `s`/`v` in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hsv {
    pub(crate) h: f32,
    pub(crate) s: f32,
    pub(crate) v: f32,
}

pub(crate) fn normalize_hue(hue: f32) -> f32 {
    if !hue.is_finite() {
        return 0.0;
    }
    hue.rem_euclid(360.0)
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// RGB → HSV; Graustufen haben `h = 0`, `s = 0`.
pub(crate) fn rgb_to_hsv(rgb: Rgba8) -> Hsv {
    let r = f32::from(rgb.r) / 255.0;
    let g = f32::from(rgb.g) / 255.0;
    let b = f32::from(rgb.b) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta <= f32::EPSILON {
        0.0
    } else if max == r {
        (60.0 * ((g - b) / delta)).rem_euclid(360.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let s = if max <= f32::EPSILON {
        0.0
    } else {
        delta / max
    };
    Hsv { h, s, v: max }
}

/// HSV → RGB mit separatem Alpha (H wird auf 0..360 gewrappt, S/V geklemmt).
pub(crate) fn hsv_to_rgb(hsv: Hsv, alpha: u8) -> Rgba8 {
    let h = normalize_hue(hsv.h);
    let s = unit(hsv.s);
    let v = unit(hsv.v);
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

/// Parst `#RRGGBB`, `RRGGBB`, `#RGB` oder `RGB` (case-insensitiv, getrimmt).
///
/// Gibt `None` bei ungültiger Länge/Zeichen zurück; Alpha ist immer 255.
pub(crate) fn parse_hex(input: &str) -> Option<Rgba8> {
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

/// Formatiert die RGB-Kanäle als `#RRGGBB` (Alpha wird separat behandelt).
pub(crate) fn format_hex(rgb: Rgba8) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b)
}

/// 24 Farben: kuratierte japanische Palette (桜 Sakura, 紅 Beni/Bordeaux,
/// 墨 Sumi-Tinte, 抹茶 Matcha, 藍 Indigo, 山吹 Yamabuki-Gold, 藤 Fuji-Lila,
/// 和紙 Washi) plus die nötigen Grundfarben. Deckend.
pub(crate) const PALETTE: [Rgba8; 24] = [
    // Reihe 1: Neutraltöne und Rottöne.
    Rgba8::new(0, 0, 0, 255),          // Schwarz
    Rgba8::new(0x3d, 0x27, 0x30, 255), // 墨 Sumi-Tinte
    Rgba8::new(128, 128, 128, 255),    // Grau
    Rgba8::new(192, 192, 192, 255),    // Silber
    Rgba8::new(0xfa, 0xf6, 0xee, 255), // 和紙 Washi
    Rgba8::new(255, 255, 255, 255),    // Weiß
    Rgba8::new(0xf6, 0xc1, 0xcf, 255), // 桜 Sakura
    Rgba8::new(0xe7, 0xa3, 0xb4, 255), // Rosé
    Rgba8::new(0xc7, 0x3e, 0x3a, 255), // 紅 Beni
    Rgba8::new(0x7a, 0x17, 0x3a, 255), // Bordeaux
    Rgba8::new(255, 0, 0, 255),        // Rot
    Rgba8::new(0xe9, 0x54, 0x2b, 255), // 朱 Shu (Vermilion)
    // Reihe 2: Gold, Grün, Blau, Violett.
    Rgba8::new(0xd9, 0xa6, 0x2e, 255), // 山吹 Yamabuki-Gold
    Rgba8::new(255, 200, 0, 255),      // Goldgelb
    Rgba8::new(255, 128, 0, 255),      // Orange
    Rgba8::new(0x8a, 0x9a, 0x5b, 255), // 抹茶 Matcha
    Rgba8::new(0, 128, 0, 255),        // Grün
    Rgba8::new(0, 255, 0, 255),        // Leuchtgrün
    Rgba8::new(0, 128, 128, 255),      // Teal
    Rgba8::new(0, 255, 255, 255),      // Cyan
    Rgba8::new(0, 128, 255, 255),      // Himmelblau
    Rgba8::new(0, 0, 255, 255),        // Blau
    Rgba8::new(0x3b, 0x4a, 0x6b, 255), // 藍 Indigo
    Rgba8::new(0x8a, 0x7b, 0xa8, 255), // 藤 Fuji-Lila
];

/// Ziel des Farb-Pickers im Panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ColorTarget {
    #[default]
    Primary,
    Secondary,
}

impl ColorTarget {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Secondary => "Secondary",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const RED: Rgba8 = Rgba8::new(255, 0, 0, 255);
    const GREEN: Rgba8 = Rgba8::new(0, 255, 0, 255);
    const BLUE: Rgba8 = Rgba8::new(0, 0, 255, 255);

    #[test]
    fn rgb_to_hsv_reference_cases() {
        let hsv = rgb_to_hsv(RED);
        assert!((hsv.h - 0.0).abs() < 1e-4);
        assert!((hsv.s - 1.0).abs() < 1e-4);
        assert!((hsv.v - 1.0).abs() < 1e-4);

        assert!((rgb_to_hsv(GREEN).h - 120.0).abs() < 1e-4);
        assert!((rgb_to_hsv(BLUE).h - 240.0).abs() < 1e-4);

        // Grau/Weiß/Schwarz: H = 0, S = 0.
        let gray = rgb_to_hsv(Rgba8::new(128, 128, 128, 255));
        assert_eq!((gray.h, gray.s), (0.0, 0.0));
        assert!((gray.v - 128.0 / 255.0).abs() < 1e-4);
        let white = rgb_to_hsv(Rgba8::WHITE);
        assert_eq!((white.h, white.s), (0.0, 0.0));
        assert!((white.v - 1.0).abs() < 1e-4);
        let black = rgb_to_hsv(Rgba8::BLACK);
        assert_eq!((black.h, black.s, black.v), (0.0, 0.0, 0.0));
    }

    #[test]
    fn hsv_to_rgb_reference_and_clamps() {
        assert_eq!(
            hsv_to_rgb(
                Hsv {
                    h: 0.0,
                    s: 1.0,
                    v: 1.0
                },
                255
            ),
            RED
        );
        assert_eq!(
            hsv_to_rgb(
                Hsv {
                    h: 120.0,
                    s: 1.0,
                    v: 1.0
                },
                255
            ),
            GREEN
        );
        assert_eq!(
            hsv_to_rgb(
                Hsv {
                    h: 240.0,
                    s: 1.0,
                    v: 1.0
                },
                255
            ),
            BLUE
        );
        // Hue wrap: 480° == 120°; 360° == 0°.
        assert_eq!(
            hsv_to_rgb(
                Hsv {
                    h: 480.0,
                    s: 1.0,
                    v: 1.0
                },
                255
            ),
            GREEN
        );
        assert_eq!(
            hsv_to_rgb(
                Hsv {
                    h: 360.0,
                    s: 1.0,
                    v: 1.0
                },
                200
            ),
            Rgba8::new(255, 0, 0, 200)
        );
        // Sättigung/Wert/NaN werden geklemmt.
        let clamped = hsv_to_rgb(
            Hsv {
                h: f32::NAN,
                s: 5.0,
                v: -3.0,
            },
            255,
        );
        assert_eq!(clamped, Rgba8::BLACK);
    }

    #[test]
    fn hsv_rgb_roundtrip_is_close() {
        for color in [
            RED,
            GREEN,
            BLUE,
            Rgba8::new(12, 200, 99, 255),
            Rgba8::new(250, 120, 10, 255),
            Rgba8::new(128, 128, 128, 255),
            Rgba8::new(1, 1, 2, 255),
        ] {
            let roundtrip = hsv_to_rgb(rgb_to_hsv(color), 255);
            assert!(
                roundtrip.r.abs_diff(color.r) <= 1
                    && roundtrip.g.abs_diff(color.g) <= 1
                    && roundtrip.b.abs_diff(color.b) <= 1,
                "roundtrip for {color:?} gave {roundtrip:?}"
            );
        }
    }

    #[test]
    fn hex_parsing_accepts_forms_and_rejects_invalid() {
        let red = Rgba8::new(255, 0, 0, 255);
        assert_eq!(parse_hex("#FF0000"), Some(red));
        assert_eq!(parse_hex("ff0000"), Some(red));
        assert_eq!(parse_hex("FF0000"), Some(red));
        assert_eq!(parse_hex("#f00"), Some(red));
        assert_eq!(parse_hex(" f00 "), Some(red));
        assert_eq!(parse_hex("#00FF80"), Some(Rgba8::new(0, 255, 128, 255)));
        // Alpha ist immer 255 (separater Regler).
        assert_eq!(parse_hex("#000000").map(|c| c.a), Some(255));

        for invalid in [
            "", "#", "12", "1234", "#12345", "#1234567", "GGGGGG", "#FF00GG", "-FF000", "#FF 000",
        ] {
            assert_eq!(parse_hex(invalid), None, "invalid input: {invalid:?}");
        }
    }

    #[test]
    fn format_hex_matches_parse_roundtrip() {
        assert_eq!(format_hex(RED), "#FF0000");
        assert_eq!(format_hex(BLUE), "#0000FF");
        for color in PALETTE {
            let text = format_hex(color);
            assert_eq!(
                parse_hex(&text),
                Some(Rgba8::new(color.r, color.g, color.b, 255))
            );
        }
    }

    #[test]
    fn palette_has_24_distinct_visible_colors() {
        assert_eq!(PALETTE.len(), 24);
        assert!(PALETTE.iter().all(|color| color.a == 255));
        assert!(PALETTE.contains(&Rgba8::BLACK));
        assert!(PALETTE.contains(&Rgba8::WHITE));
        assert!(PALETTE.contains(&RED));
        let distinct: HashSet<(u8, u8, u8)> = PALETTE
            .iter()
            .map(|color| (color.r, color.g, color.b))
            .collect();
        assert_eq!(distinct.len(), 24, "palette must have unique colors");
        assert_eq!(ColorTarget::default(), ColorTarget::Primary);
        assert_eq!(ColorTarget::Secondary.label(), "Secondary");
    }
}

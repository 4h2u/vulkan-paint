//! Luminance ramps and OkLCh recoloring. Alpha is always copied byte-exactly.

use crate::{Rgba8, Surface};

pub const GRADIENT_MAP_DEFAULT_POSITIONS: [u8; 4] = [0, 85, 170, 255];
pub const GRADIENT_MAP_DEFAULT_COLORS: [Rgba8; 4] = [
    Rgba8::BLACK,
    Rgba8::opaque(50, 40, 110),
    Rgba8::opaque(230, 120, 80),
    Rgba8::WHITE,
];
pub const OKLCH_DEFAULT_HUE: f32 = 25.0;
pub const OKLCH_DEFAULT_CHROMA: f32 = 0.15;
pub const OKLCH_DEFAULT_NEUTRAL_THRESHOLD: f32 = 0.02;
pub const OKLCH_DEFAULT_STRENGTH: f32 = 1.0;

pub fn sanitize_gradient_positions(positions: [u8; 4]) -> [u8; 4] {
    let low = positions[1].min(positions[2]);
    let high = positions[1].max(positions[2]);
    [0, low, high, 255]
}

pub fn sanitize_oklch_hue(hue: f32) -> f32 {
    if hue.is_finite() {
        hue.rem_euclid(360.0)
    } else {
        OKLCH_DEFAULT_HUE
    }
}

pub fn sanitize_oklch_chroma(chroma: f32) -> f32 {
    if chroma.is_finite() {
        chroma.clamp(0.0, 0.4)
    } else {
        OKLCH_DEFAULT_CHROMA
    }
}

pub fn sanitize_oklch_neutral_threshold(threshold: f32) -> f32 {
    if threshold.is_finite() {
        threshold.clamp(0.0, 0.2)
    } else {
        OKLCH_DEFAULT_NEUTRAL_THRESHOLD
    }
}

pub fn sanitize_oklch_strength(strength: f32) -> f32 {
    if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        OKLCH_DEFAULT_STRENGTH
    }
}

fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Linear-light sRGB to OkLab `(L, a, b)`.
pub fn rgb_to_oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let r = srgb_to_linear(r.clamp(0.0, 1.0));
    let g = srgb_to_linear(g.clamp(0.0, 1.0));
    let b = srgb_to_linear(b.clamp(0.0, 1.0));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn oklab_to_linear_rgb(lab: [f32; 3]) -> [f32; 3] {
    let l = lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2];
    let m = lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2];
    let s = lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2];
    let l = l * l * l;
    let m = m * m * m;
    let s = s * s * s;
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

fn inside_gamut(rgb: [f32; 3]) -> bool {
    rgb.iter()
        .all(|value| value.is_finite() && *value >= -0.00001 && *value <= 1.00001)
}

/// Convert with chroma reduction instead of hard RGB clipping, preserving L/hue.
fn oklab_to_rgba_gamut(lab: [f32; 3]) -> Rgba8 {
    let mut scale = 1.0_f32;
    let mut rgb = oklab_to_linear_rgb(lab);
    for _ in 0..24 {
        if inside_gamut(rgb) {
            break;
        }
        scale *= 0.9;
        rgb = oklab_to_linear_rgb([lab[0], lab[1] * scale, lab[2] * scale]);
    }
    Rgba8::opaque(
        (linear_to_srgb(rgb[0]) * 255.0).round() as u8,
        (linear_to_srgb(rgb[1]) * 255.0).round() as u8,
        (linear_to_srgb(rgb[2]) * 255.0).round() as u8,
    )
}

fn color_oklab(color: Rgba8) -> [f32; 3] {
    rgb_to_oklab(
        color.r as f32 / 255.0,
        color.g as f32 / 255.0,
        color.b as f32 / 255.0,
    )
}

/// Build the 256-entry luminance LUT once per effect invocation.
pub fn gradient_map_lut(positions: [u8; 4], colors: [Rgba8; 4]) -> [Rgba8; 256] {
    let positions = sanitize_gradient_positions(positions);
    let labs = colors.map(color_oklab);
    let mut lut = [Rgba8::BLACK; 256];
    for (x, slot) in lut.iter_mut().enumerate() {
        let mut segment = 0usize;
        while segment < 2 && x > positions[segment + 1] as usize {
            segment += 1;
        }
        let start = positions[segment] as usize;
        let end = positions[segment + 1] as usize;
        let t = if end > start {
            ((x.saturating_sub(start)) as f32 / (end - start) as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let lab = [
            labs[segment][0] + (labs[segment + 1][0] - labs[segment][0]) * t,
            labs[segment][1] + (labs[segment + 1][1] - labs[segment][1]) * t,
            labs[segment][2] + (labs[segment + 1][2] - labs[segment][2]) * t,
        ];
        *slot = oklab_to_rgba_gamut(lab);
    }
    // Exact endpoints are a UI contract; conversion roundoff must not alter them.
    lut[0] = colors[0].with_alpha(255);
    lut[255] = colors[3].with_alpha(255);
    lut
}

pub fn gradient_map(
    input: &Surface,
    positions: [u8; 4],
    colors: [Rgba8; 4],
    amount: f32,
) -> Surface {
    let amount = super::effects::blend_amount_byte(amount);
    let mut out = input.clone();
    if amount == 0 || input.is_empty() {
        return out;
    }
    let lut = gradient_map_lut(positions, colors);
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let luma = super::effects::luma_byte(pixel.r, pixel.g, pixel.b) as usize;
        let mapped = lut[luma];
        *pixel = Rgba8::new(
            super::effects::blend_byte(original.r, mapped.r, amount),
            super::effects::blend_byte(original.g, mapped.g, amount),
            super::effects::blend_byte(original.b, mapped.b, amount),
            original.a,
        );
    }
    out
}

fn smoothstep01(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Set target hue/chroma while preserving OkLab L. Neutral pixels can be tinted
/// selectively; pure black/white remain neutral through a 0.04 luminance knee.
pub fn oklch_tint(
    input: &Surface,
    hue: f32,
    chroma: f32,
    neutral_threshold: f32,
    strength: f32,
    neutrals_only: bool,
) -> Surface {
    let hue = sanitize_oklch_hue(hue).to_radians();
    let chroma = sanitize_oklch_chroma(chroma);
    let threshold = sanitize_oklch_neutral_threshold(neutral_threshold);
    let strength = sanitize_oklch_strength(strength);
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let lab = rgb_to_oklab(
            pixel.r as f32 / 255.0,
            pixel.g as f32 / 255.0,
            pixel.b as f32 / 255.0,
        );
        let original_chroma = lab[1].hypot(lab[2]);
        let neutral = original_chroma <= threshold;
        if neutrals_only && !neutral {
            continue;
        }
        let target_chroma = if neutral {
            let knee = smoothstep01(lab[0] / 0.04) * smoothstep01((1.0 - lab[0]) / 0.04);
            chroma * knee
        } else {
            original_chroma * (chroma / OKLCH_DEFAULT_CHROMA)
        };
        let target_a = target_chroma * hue.cos();
        let target_b = target_chroma * hue.sin();
        let a = lab[1] + (target_a - lab[1]) * strength;
        let b = lab[2] + (target_b - lab[2]) * strength;
        let mapped = oklab_to_rgba_gamut([lab[0], a, b]);
        *pixel = mapped.with_alpha(original.a);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Point, Selection, apply_effect, apply_masked};

    fn gray(value: u8, alpha: u8) -> Rgba8 {
        Rgba8::new(value, value, value, alpha)
    }

    #[test]
    fn gradient_lut_has_exact_endpoints_ordered_stops_and_monotonic_default_luma() {
        let lut = gradient_map_lut(GRADIENT_MAP_DEFAULT_POSITIONS, GRADIENT_MAP_DEFAULT_COLORS);
        assert_eq!(lut[0], GRADIENT_MAP_DEFAULT_COLORS[0]);
        assert_eq!(lut[255], GRADIENT_MAP_DEFAULT_COLORS[3]);
        for pair in lut.windows(2) {
            let a = super::super::effects::luma_byte(pair[0].r, pair[0].g, pair[0].b);
            let b = super::super::effects::luma_byte(pair[1].r, pair[1].g, pair[1].b);
            assert!(b >= a, "non-monotonic {a} -> {b}");
        }
        let duplicate = gradient_map_lut([200, 180, 20, 0], GRADIENT_MAP_DEFAULT_COLORS);
        assert_eq!(duplicate.len(), 256);
    }

    #[test]
    fn gradient_map_handles_gray_and_color_preserves_alpha_and_masks_selection() {
        let colors = [Rgba8::BLACK, Rgba8::BLUE, Rgba8::RED, Rgba8::WHITE];
        let positions = [0, 85, 170, 255];
        let lut = gradient_map_lut(positions, colors);
        let mut surface = Surface::transparent(5, 1);
        for (x, value) in [0u8, 64, 128, 192, 255].into_iter().enumerate() {
            surface.set(Point::new(x as i32, 0), gray(value, 40 + x as u8));
        }
        let result = gradient_map(&surface, positions, colors, 1.0);
        for (index, pixel) in result.pixels().iter().enumerate() {
            assert_eq!(pixel.a, surface.pixels()[index].a);
            let source = surface.pixels()[index];
            assert_eq!(*pixel, lut[source.r as usize].with_alpha(source.a));
        }
        let colored = Surface::new(1, 1, Rgba8::new(20, 100, 200, 77));
        let colored_result = gradient_map(&colored, positions, colors, 1.0);
        assert_eq!(colored_result.pixels()[0].a, 77);
        assert_ne!(colored_result.pixels()[0].r, 20);
        assert_eq!(gradient_map(&surface, positions, colors, 0.0), surface);
        let selection = Selection::rectangle(5, 1, crate::Rect::new(1, 0, 1, 1));
        let masked = apply_masked(&surface, &result, Some(&selection));
        assert_eq!(masked.pixels()[0], surface.pixels()[0]);
        assert_eq!(masked.pixels()[1], result.pixels()[1]);
        let spec = crate::EffectSpec::GradientMap {
            positions,
            colors,
            amount: 1.0,
        };
        assert_eq!(apply_effect(&surface, &spec), result);
    }

    #[test]
    fn oklch_tint_colors_neutral_preserves_l_alpha_and_black_white() {
        let surface = Surface::from_pixels(
            4,
            1,
            vec![
                gray(0, 10),
                gray(128, 20),
                gray(255, 30),
                Rgba8::new(180, 40, 20, 40),
            ],
        )
        .expect("surface");
        let result = oklch_tint(&surface, 30.0, 0.15, 0.02, 1.0, false);
        assert_eq!(result.pixels()[0], gray(0, 10));
        assert_eq!(result.pixels()[2], gray(255, 30));
        assert_ne!(result.pixels()[1].r, result.pixels()[1].g);
        for (before, after) in surface.pixels().iter().zip(result.pixels()) {
            assert_eq!(before.a, after.a);
        }
        let before = color_oklab(surface.pixels()[1]);
        let after = color_oklab(result.pixels()[1]);
        assert!(
            (before[0] - after[0]).abs() < 0.025,
            "{} vs {}",
            before[0],
            after[0]
        );
        assert_eq!(oklch_tint(&surface, 30.0, 0.15, 0.02, 0.0, false), surface);
    }

    #[test]
    fn oklch_neutral_only_skips_colored_and_parameters_are_sanitized() {
        let surface =
            Surface::from_pixels(2, 1, vec![gray(120, 100), Rgba8::new(200, 20, 10, 120)])
                .expect("surface");
        let result = oklch_tint(&surface, 240.0, 0.2, 0.03, 1.0, true);
        assert_ne!(result.pixels()[0], surface.pixels()[0]);
        assert_eq!(result.pixels()[1], surface.pixels()[1]);
        assert_eq!(
            sanitize_gradient_positions([9, 200, 20, 8]),
            [0, 20, 200, 255]
        );
        assert_eq!(sanitize_oklch_hue(-30.0), 330.0);
        assert_eq!(sanitize_oklch_chroma(2.0), 0.4);
        assert_eq!(sanitize_oklch_neutral_threshold(-1.0), 0.0);
        assert_eq!(sanitize_oklch_strength(f32::NAN), 1.0);
        let extreme = oklch_tint(&surface, f32::NAN, f32::INFINITY, f32::NAN, 2.0, false);
        assert!(
            extreme
                .pixels()
                .iter()
                .all(|pixel| pixel.a == 100 || pixel.a == 120)
        );
    }
}

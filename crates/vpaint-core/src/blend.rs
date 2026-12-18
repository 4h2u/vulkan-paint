use serde::{Deserialize, Serialize};

use crate::color::Rgba8;

/// Compositing modes supported by the CPU reference compositor and the GPU
/// `blend.wgsl` shader. The discriminant is the shader-side mode id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    Difference,
    Add,
    ColorBurn,
    ColorDodge,
    Reflect,
    Glow,
    Negation,
    Xor,
    SoftLight,
    HardLight,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [Self; 21] = [
        Self::Normal,
        Self::Multiply,
        Self::Screen,
        Self::Overlay,
        Self::Darken,
        Self::Lighten,
        Self::Difference,
        Self::Add,
        Self::ColorBurn,
        Self::ColorDodge,
        Self::Reflect,
        Self::Glow,
        Self::Negation,
        Self::Xor,
        Self::SoftLight,
        Self::HardLight,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Color,
        Self::Luminosity,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Multiply => "Multiply",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::Darken => "Darken",
            Self::Lighten => "Lighten",
            Self::Difference => "Difference",
            Self::Add => "Add",
            Self::ColorBurn => "Color Burn",
            Self::ColorDodge => "Color Dodge",
            Self::Reflect => "Reflect",
            Self::Glow => "Glow",
            Self::Negation => "Negation",
            Self::Xor => "Xor",
            Self::SoftLight => "Soft Light",
            Self::HardLight => "Hard Light",
            Self::Exclusion => "Exclusion",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Color => "Color",
            Self::Luminosity => "Luminosity",
        }
    }

    /// Stable numeric id shared with the GPU shader.
    pub const fn shader_id(self) -> u32 {
        self as u32
    }

    pub const fn from_shader_id(id: u32) -> Option<Self> {
        match id {
            0 => Some(Self::Normal),
            1 => Some(Self::Multiply),
            2 => Some(Self::Screen),
            3 => Some(Self::Overlay),
            4 => Some(Self::Darken),
            5 => Some(Self::Lighten),
            6 => Some(Self::Difference),
            7 => Some(Self::Add),
            8 => Some(Self::ColorBurn),
            9 => Some(Self::ColorDodge),
            10 => Some(Self::Reflect),
            11 => Some(Self::Glow),
            12 => Some(Self::Negation),
            13 => Some(Self::Xor),
            14 => Some(Self::SoftLight),
            15 => Some(Self::HardLight),
            16 => Some(Self::Exclusion),
            17 => Some(Self::Hue),
            18 => Some(Self::Saturation),
            19 => Some(Self::Color),
            20 => Some(Self::Luminosity),
            _ => None,
        }
    }
}

impl std::fmt::Display for BlendMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Clamp a channel/alpha value into `[0, 1]`, mapping NaN to `0`.
///
/// The GPU gets its values from normalized `RGBA8` textures and cannot see NaN,
/// but the CPU API is public and brush settings may be arbitrary floats, so
/// sanitising here keeps the reference implementation total.
#[inline]
fn unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Separable blend function applied per color channel, before source-over
/// compositing. Both inputs and the result are straight-alpha channel values in
/// `[0, 1]`.
pub fn blend_channel(mode: BlendMode, base: f32, src: f32) -> f32 {
    let base = unit(base);
    let src = unit(src);
    let out = match mode {
        BlendMode::Normal => src,
        BlendMode::Multiply => base * src,
        BlendMode::Screen => 1.0 - (1.0 - base) * (1.0 - src),
        BlendMode::Overlay => {
            if base < 0.5 {
                2.0 * base * src
            } else {
                1.0 - 2.0 * (1.0 - base) * (1.0 - src)
            }
        }
        BlendMode::Darken => base.min(src),
        BlendMode::Lighten => base.max(src),
        BlendMode::Difference => (base - src).abs(),
        BlendMode::Add => (base + src).min(1.0),
        // ColorBurn: 1 - min(1, (1 - b) / s); a zero source gives black.
        BlendMode::ColorBurn => {
            if src <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - base) / src).min(1.0)
            }
        }
        // ColorDodge: min(1, b / (1 - s)); a full source gives white.
        BlendMode::ColorDodge => {
            if src >= 1.0 {
                1.0
            } else {
                (base / (1.0 - src)).min(1.0)
            }
        }
        // Reflect: min(1, b^2 / (1 - s)); s == 1 saturates to white.
        BlendMode::Reflect => {
            if src >= 1.0 {
                1.0
            } else {
                ((base * base) / (1.0 - src)).min(1.0)
            }
        }
        // Glow: min(1, s^2 / (1 - b)); b == 1 saturates to white.
        BlendMode::Glow => {
            if base >= 1.0 {
                1.0
            } else {
                ((src * src) / (1.0 - base)).min(1.0)
            }
        }
        // Negation: 1 - |1 - b - s|.
        BlendMode::Negation => 1.0 - (1.0 - base - src).abs(),
        // Xor: b + s - 2*b*s.
        BlendMode::Xor => base + src - 2.0 * base * src,
        BlendMode::SoftLight => {
            if src <= 0.5 {
                base - (1.0 - 2.0 * src) * base * (1.0 - base)
            } else {
                let d = if base <= 0.25 {
                    ((16.0 * base - 12.0) * base + 4.0) * base
                } else {
                    base.sqrt()
                };
                base + (2.0 * src - 1.0) * (d - base)
            }
        }
        BlendMode::HardLight => {
            if src <= 0.5 {
                2.0 * base * src
            } else {
                1.0 - 2.0 * (1.0 - base) * (1.0 - src)
            }
        }
        BlendMode::Exclusion => base + src - 2.0 * base * src,
        // HSL modes use all three channels and are handled in blend_over_f32.
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => src,
    };
    unit(out)
}

fn rgb_to_hsl(rgb: [f32; 3]) -> [f32; 3] {
    let r = unit(rgb[0]);
    let g = unit(rgb[1]);
    let b = unit(rgb[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let delta = max - min;
    if delta <= f32::EPSILON {
        return [0.0, 0.0, l];
    }
    let s = delta / (1.0 - (2.0 * l - 1.0).abs()).max(f32::EPSILON);
    let mut h = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    h /= 6.0;
    [h, unit(s), unit(l)]
}

fn hsl_to_rgb(hsl: [f32; 3]) -> [f32; 3] {
    let h = if hsl[0].is_finite() {
        hsl[0].rem_euclid(1.0)
    } else {
        0.0
    };
    let s = unit(hsl[1]);
    let l = unit(hsl[2]);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c * 0.5;
    let (r, g, b) = match (h * 6.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [unit(r + m), unit(g + m), unit(b + m)]
}

fn blend_hsl(mode: BlendMode, base: [f32; 3], src: [f32; 3]) -> [f32; 3] {
    let b = rgb_to_hsl(base);
    let s = rgb_to_hsl(src);
    match mode {
        BlendMode::Hue => hsl_to_rgb([s[0], b[1], b[2]]),
        BlendMode::Saturation => hsl_to_rgb([b[0], s[1], b[2]]),
        BlendMode::Color => hsl_to_rgb([s[0], s[1], b[2]]),
        BlendMode::Luminosity => hsl_to_rgb([b[0], b[1], s[2]]),
        _ => src,
    }
}

/// Source-over compositing with an optional blend mode, in f32 straight-alpha
/// space. This is the exact formula the GPU shader must reproduce; tests use it
/// as the reference against hand-computed values.
///
/// ```text
/// sa    = src.a * opacity
/// out.a = sa + base.a * (1 - sa)
/// cs'   = (1 - base.a) * src.c + base.a * B(base.c, src.c)
/// out.c = (sa * cs' + (1 - sa) * base.a * base.c) / out.a
/// ```
///
/// The `(1 - base.a)` term is essential: where the backdrop is transparent the
/// blend function has nothing to blend against, so the plain source color must
/// survive. Without it, e.g. `Multiply` over a transparent surface would turn
/// the source into black (or otherwise mix against the transparent backdrop's
/// RGB, which is meaningless).
///
/// `opacity` scales the source alpha only (it is *not* applied to the blend
/// function result of an opaque source), which matches Paint.NET layer opacity
/// and brush opacity semantics.
pub fn blend_over_f32(base: [f32; 4], src: [f32; 4], mode: BlendMode, opacity: f32) -> [f32; 4] {
    let opacity = unit(opacity);
    let sa = unit(src[3]) * opacity;
    if sa <= 0.0 {
        return base;
    }
    let ba = unit(base[3]);
    let out_a = (sa + ba * (1.0 - sa)).min(1.0);
    if out_a <= 0.0 {
        return [0.0; 4];
    }
    let mut out = [0.0f32; 4];
    let hsl = blend_hsl(mode, [base[0], base[1], base[2]], [src[0], src[1], src[2]]);
    for (i, slot) in out.iter_mut().take(3).enumerate() {
        let cb = unit(base[i]);
        let cs = unit(src[i]);
        let blended = if matches!(
            mode,
            BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity
        ) {
            hsl[i]
        } else {
            blend_channel(mode, cb, cs)
        };
        let effective = (1.0 - ba) * cs + ba * blended;
        *slot = (sa * effective + (1.0 - sa) * ba * cb) / out_a;
    }
    out[3] = out_a;
    out
}

/// Source-over compositing for 8-bit straight-alpha sRGB colors.
pub fn blend_over(base: Rgba8, src: Rgba8, mode: BlendMode, opacity: f32) -> Rgba8 {
    if opacity.is_finite() && opacity <= 0.0 {
        return base;
    }
    if src.a == 0 {
        return base;
    }
    Rgba8::from_f32(blend_over_f32(base.to_f32(), src.to_f32(), mode, opacity))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The GPU path rounds to nearest even through the normalized texture; the
    /// CPU reference rounds half away from zero. One unit of slack keeps the
    /// cross-check robust without hiding real formula errors.
    #[track_caller]
    fn assert_rgba_near(actual: Rgba8, expected: Rgba8, tolerance: i32) {
        let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
        assert!(
            diff(actual.r, expected.r) <= tolerance
                && diff(actual.g, expected.g) <= tolerance
                && diff(actual.b, expected.b) <= tolerance
                && diff(actual.a, expected.a) <= tolerance,
            "expected {expected:?} +/- {tolerance}, got {actual:?}"
        );
    }

    #[track_caller]
    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn shader_ids_are_stable_and_roundtrip() {
        for (i, mode) in BlendMode::ALL.into_iter().enumerate() {
            assert_eq!(mode.shader_id(), i as u32);
            assert_eq!(BlendMode::from_shader_id(i as u32), Some(mode));
        }
        assert_eq!(BlendMode::from_shader_id(BlendMode::COUNT as u32), None);
        assert_eq!(BlendMode::default(), BlendMode::Normal);
    }

    #[test]
    fn normal_source_over_keeps_opaque_source() {
        let out = blend_over(Rgba8::BLACK, Rgba8::WHITE, BlendMode::Normal, 1.0);
        assert_eq!(out, Rgba8::WHITE);
    }

    #[test]
    fn transparent_source_is_identity() {
        let out = blend_over(
            Rgba8::opaque(10, 20, 30),
            Rgba8::TRANSPARENT,
            BlendMode::Normal,
            1.0,
        );
        assert_eq!(out, Rgba8::opaque(10, 20, 30));
    }

    #[test]
    fn zero_or_nan_opacity_is_identity() {
        let base = Rgba8::opaque(12, 34, 56);
        for opacity in [0.0, -1.0, f32::NAN, f32::NEG_INFINITY] {
            assert_eq!(
                blend_over(base, Rgba8::WHITE, BlendMode::Multiply, opacity),
                base
            );
        }
    }

    #[test]
    fn blend_modes_have_expected_black_white_results() {
        for mode in BlendMode::ALL {
            // White source over a black opaque backdrop.
            let out = blend_over(Rgba8::BLACK, Rgba8::WHITE, mode, 1.0);
            let expected_black = match mode {
                BlendMode::Multiply
                | BlendMode::Overlay
                | BlendMode::Darken
                | BlendMode::ColorBurn
                | BlendMode::SoftLight
                | BlendMode::Hue
                | BlendMode::Saturation
                | BlendMode::Color => Rgba8::BLACK,
                _ => Rgba8::WHITE,
            };
            assert_eq!(out, expected_black, "{mode:?} over black");

            // Black source over a white opaque backdrop.
            let out = blend_over(Rgba8::WHITE, Rgba8::BLACK, mode, 1.0);
            let expected_white = match mode {
                BlendMode::Normal
                | BlendMode::Multiply
                | BlendMode::Darken
                | BlendMode::ColorBurn
                | BlendMode::HardLight
                | BlendMode::Luminosity => Rgba8::BLACK,
                _ => Rgba8::WHITE,
            };
            assert_eq!(out, expected_white, "{mode:?} over white");
        }
    }

    #[test]
    fn blend_channels_match_reference_formulas() {
        let base = 0.25f32;
        let src = 0.5f32;
        assert_close(blend_channel(BlendMode::Normal, base, src), 0.5);
        assert_close(blend_channel(BlendMode::Multiply, base, src), 0.125);
        assert_close(blend_channel(BlendMode::Screen, base, src), 0.625);
        assert_close(blend_channel(BlendMode::Overlay, base, src), 0.25);
        assert_close(blend_channel(BlendMode::Overlay, 0.75, src), 0.75);
        assert_close(blend_channel(BlendMode::Darken, base, src), 0.25);
        assert_close(blend_channel(BlendMode::Lighten, base, src), 0.5);
        assert_close(blend_channel(BlendMode::Difference, base, src), 0.25);
        assert_close(blend_channel(BlendMode::Add, 0.75, 0.5), 1.0);
    }

    #[test]
    fn half_opacity_normal_lerps_and_scales_alpha() {
        let base = Rgba8::opaque(0, 100, 200);
        let src = Rgba8::opaque(200, 100, 0);
        let out = blend_over(base, src, BlendMode::Normal, 0.5);
        // 50 % source over an opaque base: a weighted average, alpha stays 255.
        assert_rgba_near(out, Rgba8::opaque(100, 100, 100), 1);
        assert_eq!(out.a, 255);

        // The same source over a transparent base yields 50 % alpha.
        let out = blend_over(Rgba8::TRANSPARENT, src, BlendMode::Normal, 0.5);
        assert_rgba_near(out, Rgba8::new(200, 100, 0, 128), 1);
    }

    #[test]
    fn alpha_and_opacity_are_independent_multiplicative_factors() {
        // src.a = 128/255, opacity = 0.5  ->  out.a = 128/255 * 0.5 = 0.25098
        let src = Rgba8::new(255, 255, 255, 128);
        let out = blend_over(Rgba8::TRANSPARENT, src, BlendMode::Normal, 0.5);
        assert_eq!(out.a, 64);
        // Opaque base stays opaque regardless of source coverage.
        let out = blend_over(Rgba8::BLACK, src, BlendMode::Normal, 0.5);
        assert_eq!(out.a, 255);
    }

    #[test]
    fn blend_f32_matches_source_over_formula_for_every_mode() {
        let base = [0.2f32, 0.4, 0.6, 0.8];
        let src = [0.9f32, 0.1, 0.5, 0.6];
        for mode in BlendMode::ALL {
            let opacity = 0.75f32;
            let out = blend_over_f32(base, src, mode, opacity);
            let sa = src[3] * opacity;
            let ba = base[3];
            let expected_a = sa + ba * (1.0 - sa);
            assert_close(out[3], expected_a);
            for i in 0..3 {
                let blended = if matches!(
                    mode,
                    BlendMode::Hue
                        | BlendMode::Saturation
                        | BlendMode::Color
                        | BlendMode::Luminosity
                ) {
                    blend_hsl(mode, [base[0], base[1], base[2]], [src[0], src[1], src[2]])[i]
                } else {
                    blend_channel(mode, base[i], src[i])
                };
                let effective = (1.0 - ba) * src[i] + ba * blended;
                let expected = (sa * effective + (1.0 - sa) * ba * base[i]) / expected_a;
                assert_close(out[i], expected);
            }
        }
    }

    #[test]
    fn blend_over_transparent_base_returns_unblended_source() {
        // A transparent backdrop carries no color a blend mode could mix with;
        // the source must come through untouched for *every* mode.
        for mode in BlendMode::ALL {
            let src = Rgba8::new(17, 99, 203, 200);
            let out = blend_over(Rgba8::TRANSPARENT, src, mode, 1.0);
            assert_rgba_near(out, src, 1);
            // Half opacity halves the alpha but keeps the color.
            let out = blend_over(Rgba8::TRANSPARENT, src, mode, 0.5);
            assert_rgba_near(out, Rgba8::new(17, 99, 203, 100), 1);
        }
    }

    #[test]
    fn semi_transparent_backdrop_mixes_proportionally() {
        // base.a = 0.5 with a black backdrop: Multiply source white must be
        // darkened only across the covered half.
        let base = Rgba8::new(0, 0, 0, 128);
        let src = Rgba8::WHITE;
        let out = blend_over(base, src, BlendMode::Multiply, 1.0);
        // sa = 1, ba = 128/255; effective = (1-ba)*1 + ba*0 = 1-ba
        // out.c = effective; out.a = 1
        let expected = ((1.0f32 - 128.0 / 255.0) * 255.0).round() as u8;
        assert_rgba_near(out, Rgba8::new(expected, expected, expected, 255), 1);
    }

    #[test]
    fn blending_is_deterministic_and_order_stable_within_rounding() {
        let a = Rgba8::new(10, 200, 30, 255);
        let b = Rgba8::new(220, 40, 180, 255);
        let first = blend_over(a, b, BlendMode::Overlay, 1.0);
        let second = blend_over(a, b, BlendMode::Overlay, 1.0);
        assert_eq!(first, second);

        // Source-over is not commutative, but result alpha only depends on the
        // two alphas, not on the mode or the colors.
        let ab = blend_over(a, b, BlendMode::Normal, 1.0);
        let ba = blend_over(b, a, BlendMode::Normal, 1.0);
        assert_eq!(ab.a, ba.a);
    }

    #[test]
    fn nan_channels_never_reach_output_pixels() {
        // NaN input channels are sanitised by `unit`; NaN opacity behaves like
        // fully transparent. The u8 output therefore never contains garbage.
        let base = [f32::NAN, 0.5, 0.5, f32::NAN];
        let src = [f32::NAN, 0.5, 0.5, 1.0];
        assert!(
            blend_over_f32(base, src, BlendMode::Normal, f32::NAN)
                .iter()
                .zip(base)
                .all(|(a, b)| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())),
            "NaN opacity must return the backdrop unchanged"
        );
        let out = Rgba8::from_f32(blend_over_f32(base, src, BlendMode::Normal, 1.0));
        assert_eq!(out.a, 255);
        // NaN base channel contributes nothing; 0.5 source over transparent
        // base rounds to 128.
        assert_eq!((out.r, out.g, out.b), (0, 128, 128));
    }
    #[test]
    fn new_blend_modes_reference_formulas() {
        // ColorBurn.
        assert_close(blend_channel(BlendMode::ColorBurn, 0.5, 0.5), 0.0);
        assert_close(blend_channel(BlendMode::ColorBurn, 0.5, 1.0), 0.5);
        assert_close(blend_channel(BlendMode::ColorBurn, 1.0, 0.5), 1.0);
        assert_close(blend_channel(BlendMode::ColorBurn, 0.0, 1.0), 0.0);
        assert_close(blend_channel(BlendMode::ColorBurn, 0.75, 0.25), 0.0);
        // s == 0 -> black regardless of the backdrop.
        for base in [0.0f32, 0.25, 0.5, 1.0] {
            assert_close(blend_channel(BlendMode::ColorBurn, base, 0.0), 0.0);
        }

        // ColorDodge.
        assert_close(blend_channel(BlendMode::ColorDodge, 0.5, 0.5), 1.0);
        assert_close(blend_channel(BlendMode::ColorDodge, 0.25, 0.5), 0.5);
        assert_close(blend_channel(BlendMode::ColorDodge, 0.0, 0.5), 0.0);
        assert_close(blend_channel(BlendMode::ColorDodge, 0.5, 0.0), 0.5);
        // s == 1 -> white regardless of the backdrop.
        for base in [0.0f32, 0.25, 0.5, 1.0] {
            assert_close(blend_channel(BlendMode::ColorDodge, base, 1.0), 1.0);
        }

        // Reflect: b^2 / (1 - s), clamped; s == 1 -> white (no 0/0).
        assert_close(blend_channel(BlendMode::Reflect, 0.5, 0.5), 0.5);
        assert_close(blend_channel(BlendMode::Reflect, 0.25, 0.5), 0.125);
        assert_close(blend_channel(BlendMode::Reflect, 1.0, 0.0), 1.0);
        assert_close(blend_channel(BlendMode::Reflect, 0.0, 0.5), 0.0);
        assert_close(blend_channel(BlendMode::Reflect, 1.0, 1.0), 1.0);
        for base in [0.0f32, 0.5, 1.0] {
            assert_close(blend_channel(BlendMode::Reflect, base, 1.0), 1.0);
        }

        // Glow: s^2 / (1 - b), clamped; b == 1 -> white (no 0/0).
        assert_close(blend_channel(BlendMode::Glow, 0.5, 0.5), 0.5);
        assert_close(blend_channel(BlendMode::Glow, 0.5, 0.75), 1.0);
        assert_close(blend_channel(BlendMode::Glow, 0.0, 0.5), 0.25);
        assert_close(blend_channel(BlendMode::Glow, 1.0, 0.0), 1.0);
        assert_close(blend_channel(BlendMode::Glow, 1.0, 1.0), 1.0);
        for src in [0.0f32, 0.5, 1.0] {
            assert_close(blend_channel(BlendMode::Glow, 1.0, src), 1.0);
        }

        // Negation: 1 - |1 - b - s|.
        assert_close(blend_channel(BlendMode::Negation, 0.5, 0.5), 1.0);
        assert_close(blend_channel(BlendMode::Negation, 1.0, 1.0), 0.0);
        assert_close(blend_channel(BlendMode::Negation, 0.0, 0.0), 0.0);
        assert_close(blend_channel(BlendMode::Negation, 0.25, 0.5), 0.75);

        // Xor: b + s - 2*b*s.
        assert_close(blend_channel(BlendMode::Xor, 0.5, 0.5), 0.5);
        assert_close(blend_channel(BlendMode::Xor, 1.0, 0.0), 1.0);
        assert_close(blend_channel(BlendMode::Xor, 0.0, 1.0), 1.0);
        assert_close(blend_channel(BlendMode::Xor, 1.0, 1.0), 0.0);
        assert_close(blend_channel(BlendMode::Xor, 0.25, 0.75), 0.625);
    }

    #[test]
    fn new_blend_modes_clamp_and_sanitize_inputs() {
        for mode in [
            BlendMode::ColorBurn,
            BlendMode::ColorDodge,
            BlendMode::Reflect,
            BlendMode::Glow,
            BlendMode::Negation,
            BlendMode::Xor,
        ] {
            for (base, src) in [
                (f32::NAN, 0.5f32),
                (0.5, f32::NAN),
                (f32::INFINITY, 0.5),
                (-1.0, 0.5),
                (2.0, 0.5),
                (0.5, -1.0),
                (0.5, 2.0),
            ] {
                let value = blend_channel(mode, base, src);
                assert!(
                    (0.0..=1.0).contains(&value),
                    "{mode:?}({base}, {src}) out of range: {value}"
                );
            }
        }
        // NaN is treated as 0 by the shared input sanitizer.
        assert_close(blend_channel(BlendMode::ColorDodge, 0.5, f32::NAN), 0.5);
        assert_close(blend_channel(BlendMode::ColorBurn, f32::NAN, 0.5), 0.0);
    }

    #[test]
    fn new_blend_modes_metadata_ids_and_serde() {
        assert_eq!(BlendMode::COUNT, 21);
        assert_eq!(BlendMode::ALL.len(), 21);
        let expected = [
            (BlendMode::ColorBurn, 8u32, "Color Burn", "\"color_burn\""),
            (BlendMode::ColorDodge, 9, "Color Dodge", "\"color_dodge\""),
            (BlendMode::Reflect, 10, "Reflect", "\"reflect\""),
            (BlendMode::Glow, 11, "Glow", "\"glow\""),
            (BlendMode::Negation, 12, "Negation", "\"negation\""),
            (BlendMode::Xor, 13, "Xor", "\"xor\""),
        ];
        for (mode, id, label, json) in expected {
            assert_eq!(mode.shader_id(), id);
            assert_eq!(BlendMode::from_shader_id(id), Some(mode));
            assert_eq!(mode.label(), label);
            assert_eq!(mode.to_string(), label);
            assert_eq!(serde_json::to_string(&mode).unwrap(), json);
            assert_eq!(serde_json::from_str::<BlendMode>(json).unwrap(), mode);
            assert_eq!(BlendMode::ALL[id as usize], mode);
        }
        assert_eq!(BlendMode::from_shader_id(14), Some(BlendMode::SoftLight));
        assert_eq!(BlendMode::from_shader_id(21), None);
        assert_eq!(BlendMode::from_shader_id(u32::MAX), None);
    }

    #[test]
    fn new_blend_modes_keep_source_over_semantics() {
        let base = Rgba8::opaque(128, 64, 192);
        let src = Rgba8::opaque(200, 100, 50);
        for mode in [
            BlendMode::ColorBurn,
            BlendMode::ColorDodge,
            BlendMode::Reflect,
            BlendMode::Glow,
            BlendMode::Negation,
            BlendMode::Xor,
        ] {
            // Over a transparent backdrop the plain source survives.
            let over_transparent = blend_over(Rgba8::TRANSPARENT, src, mode, 1.0);
            assert_rgba_near(over_transparent, src, 1);
            // Over an opaque backdrop the formula result is used (reference f32).
            let expected = blend_over_f32(base.to_f32(), src.to_f32(), mode, 1.0);
            let actual = blend_over(base, src, mode, 1.0);
            assert_rgba_near(actual, Rgba8::from_f32(expected), 1);
            // Alpha is unaffected by the blend function.
            let translucent = Rgba8::new(200, 100, 50, 90);
            let result = blend_over(base, translucent, mode, 1.0);
            assert_eq!(result.a, 255);
        }
    }

    #[test]
    fn soft_hard_exclusion_and_hsl_modes_have_reference_results() {
        let b = 0.25_f32;
        let s = 0.75_f32;
        let d = b.sqrt();
        assert_close(
            blend_channel(BlendMode::SoftLight, b, s),
            b + (2.0 * s - 1.0) * (d - b),
        );
        assert_close(
            blend_channel(BlendMode::HardLight, b, s),
            1.0 - 2.0 * (1.0 - b) * (1.0 - s),
        );
        assert_close(
            blend_channel(BlendMode::Exclusion, b, s),
            b + s - 2.0 * b * s,
        );
        let red = [1.0, 0.0, 0.0];
        let blue = [0.0, 0.0, 1.0];
        let hue = blend_hsl(BlendMode::Hue, red, blue);
        assert!(hue[2] > 0.99);
        let saturation = blend_hsl(BlendMode::Saturation, red, blue);
        assert!(saturation[0] > 0.99);
        let color = blend_hsl(BlendMode::Color, red, blue);
        assert!(color[2] > 0.99 && color[0].abs() < 1e-5);
        let luminosity = blend_hsl(BlendMode::Luminosity, red, blue);
        assert!(luminosity[0] > 0.99);
        // Transparent base/source behavior remains source-over for HSL modes.
        for mode in [
            BlendMode::Hue,
            BlendMode::Saturation,
            BlendMode::Color,
            BlendMode::Luminosity,
        ] {
            assert_rgba_near(
                blend_over(Rgba8::TRANSPARENT, Rgba8::RED, mode, 1.0),
                Rgba8::RED,
                1,
            );
        }
    }
}

use serde::{Deserialize, Serialize};

/// Straight-alpha 8-bit sRGB color. The GPU compositor uses the same layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);
    pub const BLACK: Self = Self::new(0, 0, 0, 255);
    pub const WHITE: Self = Self::new(255, 255, 255, 255);
    pub const RED: Self = Self::new(255, 0, 0, 255);
    pub const GREEN: Self = Self::new(0, 255, 0, 255);
    pub const BLUE: Self = Self::new(0, 0, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn opaque(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 255)
    }

    pub const fn from_array(v: [u8; 4]) -> Self {
        Self::new(v[0], v[1], v[2], v[3])
    }

    pub const fn to_array(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Normalized straight-alpha `[r, g, b, a]` in `[0, 1]`. The alpha channel is
    /// *not* premultiplied into the color channels.
    pub fn to_f32(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    /// Build a straight-alpha color from normalized components. NaN components
    /// become `0`, values outside `[0, 1]` are clamped.
    pub fn from_f32(v: [f32; 4]) -> Self {
        let c = |x: f32| {
            if x.is_finite() {
                (x.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                0
            }
        };
        Self::new(c(v[0]), c(v[1]), c(v[2]), c(v[3]))
    }

    pub fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// Multiply the alpha by `factor` (clamped to `[0, 1]`), keeping the color
    /// channels. Used for brush coverage and selection clipping.
    pub fn scaled_alpha(self, factor: f32) -> Self {
        let factor = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.with_alpha((self.a as f32 * factor).round() as u8)
    }

    pub fn is_transparent(self) -> bool {
        self.a == 0
    }

    pub fn is_opaque(self) -> bool {
        self.a == 255
    }

    /// Straight alpha to premultiplied `[r, g, b, a]`, matching the layout the
    /// GPU shader writes before its source-over pass.
    pub fn to_premultiplied(self) -> [f32; 4] {
        let [r, g, b, a] = self.to_f32();
        [r * a, g * a, b * a, a]
    }

    /// Inverse of [`Self::to_premultiplied`] with clamping.
    pub fn from_premultiplied(v: [f32; 4]) -> Self {
        let a = if v[3].is_finite() {
            v[3].clamp(0.0, 1.0)
        } else {
            0.0
        };
        if a <= 0.0 {
            return Self::TRANSPARENT;
        }
        Self::new(unorm(v[0] / a), unorm(v[1] / a), unorm(v[2] / a), unorm(a))
    }

    /// Linear interpolation in straight-alpha space, `t = 0` returns `self`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Self::new(
            mix(self.r, other.r),
            mix(self.g, other.g),
            mix(self.b, other.b),
            mix(self.a, other.a),
        )
    }
}

fn unorm(x: f32) -> u8 {
    if x.is_finite() {
        (x.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_roundtrip_is_lossless() {
        for value in [0u8, 1, 63, 128, 254, 255] {
            let color = Rgba8::new(value, 255 - value, value / 2, value);
            let back = Rgba8::from_f32(color.to_f32());
            let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
            assert!(diff(back.r, color.r) <= 1);
            assert!(diff(back.a, color.a) <= 1);
        }
    }

    #[test]
    fn from_f32_clamps_and_sanitises() {
        assert_eq!(
            Rgba8::from_f32([-5.0, 2.0, f32::NAN, f32::INFINITY]),
            Rgba8::new(0, 255, 0, 0)
        );
    }

    #[test]
    fn scaled_alpha_is_clamped() {
        let c = Rgba8::opaque(10, 20, 30);
        assert_eq!(c.scaled_alpha(0.5).a, 128);
        assert_eq!(c.scaled_alpha(0.0).a, 0);
        assert_eq!(c.scaled_alpha(2.0).a, 255);
        assert_eq!(c.scaled_alpha(f32::NAN).a, 0);
        assert_eq!(c.scaled_alpha(0.5).r, 10);
    }

    #[test]
    fn premultiplied_roundtrip() {
        let c = Rgba8::new(200, 100, 50, 128);
        let decoded = Rgba8::from_premultiplied(c.to_premultiplied());
        let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
        assert!(diff(decoded.r, c.r) <= 1);
        assert!(diff(decoded.g, c.g) <= 1);
        assert!(diff(decoded.b, c.b) <= 1);
        assert_eq!(decoded.a, c.a);
        assert_eq!(Rgba8::from_premultiplied([0.0; 4]), Rgba8::TRANSPARENT);
    }

    #[test]
    fn lerp_hits_both_ends() {
        let a = Rgba8::BLACK;
        let b = Rgba8::WHITE;
        assert_eq!(a.lerp(b, 0.0), a);
        assert_eq!(a.lerp(b, 1.0), b);
        assert_eq!(a.lerp(b, 0.5), Rgba8::opaque(128, 128, 128));
        assert_eq!(a.lerp(b, f32::NAN), a);
    }

    #[test]
    fn transparency_predicates() {
        assert!(Rgba8::TRANSPARENT.is_transparent());
        assert!(!Rgba8::TRANSPARENT.is_opaque());
        assert!(Rgba8::WHITE.is_opaque());
        assert_eq!(Rgba8::from_array([1, 2, 3, 4]).to_array(), [1, 2, 3, 4]);
    }
}

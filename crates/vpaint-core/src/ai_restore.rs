//! Shader-side AI restore tools. Not neural nets and not downloaded weights.
//!
//! Denoise is a luma-gated 3×3 average (Anime4K-style edge preservation, MIT
//! idea, original integer weights). Sharpen is an unsharp mask against the
//! same 3×3 box. Alpha is copied from the source. The GPU shader in
//! `vpaint-gpu` uses this exact integer recipe.

use crate::color::Rgba8;
use crate::geom::Point;
use crate::surface::Surface;

pub const AI_RESTORE_ATTRIBUTION: &str =
    "AI Denoise / AI Sharpen are local shader filters inspired by Anime4K's MIT denoise and line tools (bloc97). No model is downloaded.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiRestoreKind {
    Denoise,
    Sharpen,
}

impl AiRestoreKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Denoise => "AI Denoise",
            Self::Sharpen => "AI Sharpen",
        }
    }
}

pub fn sanitize_strength(kind: AiRestoreKind, strength: f32) -> f32 {
    let strength = if strength.is_finite() { strength } else { 0.0 };
    match kind {
        AiRestoreKind::Denoise => strength.clamp(0.0, 1.0),
        AiRestoreKind::Sharpen => strength.clamp(0.0, 1.5),
    }
}

pub fn denoise_threshold(strength: f32) -> i32 {
    8 + (sanitize_strength(AiRestoreKind::Denoise, strength) * 40.0).round() as i32
}

pub fn sharpen_amount_q(strength: f32) -> i32 {
    (sanitize_strength(AiRestoreKind::Sharpen, strength) * 256.0).round() as i32
}

pub fn ai_restore(source: &Surface, kind: AiRestoreKind, strength: f32) -> Surface {
    match kind {
        AiRestoreKind::Denoise => denoise(source, denoise_threshold(strength)),
        AiRestoreKind::Sharpen => sharpen(source, sharpen_amount_q(strength)),
    }
}

fn luma(px: Rgba8) -> i32 {
    (i32::from(px.r) * 77 + i32::from(px.g) * 150 + i32::from(px.b) * 29) >> 8
}

fn sample(source: &Surface, x: i32, y: i32) -> Rgba8 {
    let x = x.clamp(0, source.width() as i32 - 1);
    let y = y.clamp(0, source.height() as i32 - 1);
    source
        .get(Point::new(x, y))
        .unwrap_or(Rgba8::TRANSPARENT)
}

fn denoise(source: &Surface, threshold: i32) -> Surface {
    if source.is_empty() || threshold <= 0 {
        return source.clone();
    }
    let mut out = source.clone();
    for y in 0..source.height() as i32 {
        for x in 0..source.width() as i32 {
            let center = sample(source, x, y);
            let center_luma = luma(center);
            let mut acc_r = 0i32;
            let mut acc_g = 0i32;
            let mut acc_b = 0i32;
            let mut weight = 0i32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let px = sample(source, x + dx, y + dy);
                    let diff = (luma(px) - center_luma).abs();
                    if diff <= threshold {
                        let w = threshold + 1 - diff;
                        acc_r += i32::from(px.r) * w;
                        acc_g += i32::from(px.g) * w;
                        acc_b += i32::from(px.b) * w;
                        weight += w;
                    }
                }
            }
            if weight > 0 {
                out.set(
                    Point::new(x, y),
                    Rgba8::new(
                        (acc_r / weight) as u8,
                        (acc_g / weight) as u8,
                        (acc_b / weight) as u8,
                        center.a,
                    ),
                );
            }
        }
    }
    out
}

fn sharpen(source: &Surface, amount_q: i32) -> Surface {
    if source.is_empty() || amount_q == 0 {
        return source.clone();
    }
    let mut out = source.clone();
    for y in 0..source.height() as i32 {
        for x in 0..source.width() as i32 {
            let center = sample(source, x, y);
            let mut acc_r = 0i32;
            let mut acc_g = 0i32;
            let mut acc_b = 0i32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let px = sample(source, x + dx, y + dy);
                    acc_r += i32::from(px.r);
                    acc_g += i32::from(px.g);
                    acc_b += i32::from(px.b);
                }
            }
            let blur_r = acc_r / 9;
            let blur_g = acc_g / 9;
            let blur_b = acc_b / 9;
            out.set(
                Point::new(x, y),
                Rgba8::new(
                    unsharp(i32::from(center.r), blur_r, amount_q),
                    unsharp(i32::from(center.g), blur_g, amount_q),
                    unsharp(i32::from(center.b), blur_b, amount_q),
                    center.a,
                ),
            );
        }
    }
    out
}

fn unsharp(src: i32, blur: i32, amount_q: i32) -> u8 {
    let delta = src - blur;
    (src + amount_q * delta / 256).clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denoise_keeps_alpha_and_flat_fields() {
        let flat = Surface::new(4, 3, Rgba8::new(40, 80, 120, 200));
        let out = ai_restore(&flat, AiRestoreKind::Denoise, 0.5);
        assert_eq!(out.pixels(), flat.pixels());
        let mut noisy = flat.clone();
        noisy.set(Point::new(1, 1), Rgba8::new(48, 80, 120, 10));
        let denoised = ai_restore(&noisy, AiRestoreKind::Denoise, 1.0);
        assert_eq!(denoised.get(Point::new(1, 1)).unwrap().a, 10);
        assert_eq!(denoised.width(), 4);
    }

    #[test]
    fn sharpen_zero_is_identity_and_alpha_is_copied() {
        let mut source = Surface::new(3, 3, Rgba8::new(10, 10, 10, 255));
        source.set(Point::new(1, 1), Rgba8::new(200, 200, 200, 30));
        assert_eq!(
            ai_restore(&source, AiRestoreKind::Sharpen, 0.0).pixels(),
            source.pixels()
        );
        let sharp = ai_restore(&source, AiRestoreKind::Sharpen, 1.0);
        assert_eq!(sharp.get(Point::new(1, 1)).unwrap().a, 30);
        assert!(sharp.get(Point::new(1, 1)).unwrap().r >= 200);
    }
}

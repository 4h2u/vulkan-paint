//! Shader-side AI restore tools. Not neural nets and not downloaded weights.
//!
//! Denoise is a per-channel 3×3 median, blended by strength. A luma-weighted
//! average is the wrong tool for this noise: Rec.601 under-weights blue, so
//! the average kept green speckles, dropped blue ones, and painted a yellow
//! cast while the high-amplitude chroma stayed. A median treats R, G and B
//! the same, rejects an isolated speckle, and leaves a step edge in place.
//! Sharpen is an equal-channel unsharp mask. Alpha is copied. The GPU shader
//! uses this integer recipe.

use crate::color::Rgba8;
use crate::geom::Point;
use crate::surface::Surface;

pub const AI_RESTORE_ATTRIBUTION: &str = "AI Denoise / AI Sharpen are local shader filters inspired by Anime4K's MIT denoise and line tools (bloc97). No model is downloaded.";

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

/// 8.8 blend toward the 3×3 per-channel median. Zero is identity.
pub fn denoise_amount_q(strength: f32) -> i32 {
    (sanitize_strength(AiRestoreKind::Denoise, strength) * 256.0).round() as i32
}

pub fn sharpen_amount_q(strength: f32) -> i32 {
    (sanitize_strength(AiRestoreKind::Sharpen, strength) * 256.0).round() as i32
}

pub fn ai_restore(source: &Surface, kind: AiRestoreKind, strength: f32) -> Surface {
    match kind {
        AiRestoreKind::Denoise => denoise(source, denoise_amount_q(strength)),
        AiRestoreKind::Sharpen => sharpen(source, sharpen_amount_q(strength)),
    }
}

fn sample(source: &Surface, x: i32, y: i32) -> Rgba8 {
    let x = x.clamp(0, source.width() as i32 - 1);
    let y = y.clamp(0, source.height() as i32 - 1);
    source.get(Point::new(x, y)).unwrap_or(Rgba8::TRANSPARENT)
}

fn denoise(source: &Surface, amount_q: i32) -> Surface {
    if source.is_empty() || amount_q == 0 {
        return source.clone();
    }
    let mut out = source.clone();
    for y in 0..source.height() as i32 {
        for x in 0..source.width() as i32 {
            let center = sample(source, x, y);
            let mut red = [0u8; 9];
            let mut green = [0u8; 9];
            let mut blue = [0u8; 9];
            let mut index = 0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let px = sample(source, x + dx, y + dy);
                    red[index] = px.r;
                    green[index] = px.g;
                    blue[index] = px.b;
                    index += 1;
                }
            }
            out.set(
                Point::new(x, y),
                Rgba8::new(
                    blend_median(center.r, median9(red), amount_q),
                    blend_median(center.g, median9(green), amount_q),
                    blend_median(center.b, median9(blue), amount_q),
                    center.a,
                ),
            );
        }
    }
    out
}

fn median9(mut values: [u8; 9]) -> u8 {
    values.sort_unstable();
    values[4]
}

fn blend_median(src: u8, median: u8, amount_q: i32) -> u8 {
    let src = i32::from(src);
    (src + (i32::from(median) - src) * amount_q / 256).clamp(0, 255) as u8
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
    fn strength_zero_is_identity() {
        let mut source = Surface::new(5, 5, Rgba8::new(10, 20, 30, 40));
        source.set(Point::new(2, 2), Rgba8::new(200, 10, 80, 255));
        assert_eq!(
            ai_restore(&source, AiRestoreKind::Denoise, 0.0).pixels(),
            source.pixels()
        );
    }

    #[test]
    fn chroma_noise_on_gray_drops_and_stays_neutral() {
        let mut source = Surface::new(16, 16, Rgba8::new(128, 128, 128, 255));
        for y in 0..16 {
            for x in 0..16 {
                let n = (x + y * 3) % 6;
                let (r, g, b) = match n {
                    0 => (168, 128, 88),
                    1 => (88, 128, 168),
                    2 => (128, 168, 88),
                    3 => (128, 88, 168),
                    4 => (168, 88, 128),
                    _ => (88, 168, 128),
                };
                source.set(Point::new(x, y), Rgba8::new(r, g, b, 200));
            }
        }
        let before = high_frequency(&source);
        let out = ai_restore(&source, AiRestoreKind::Denoise, 1.0);
        let after = high_frequency(&out);
        assert!(
            after * 2 < before,
            "noise energy {before} -> {after} did not drop"
        );
        let mut sum_r = 0i32;
        let mut sum_g = 0i32;
        let mut sum_b = 0i32;
        for px in out.pixels() {
            assert_eq!(px.a, 200);
            sum_r += i32::from(px.r);
            sum_g += i32::from(px.g);
            sum_b += i32::from(px.b);
        }
        let n = out.pixels().len() as i32;
        let mean_r = sum_r / n;
        let mean_g = sum_g / n;
        let mean_b = sum_b / n;
        assert!(
            (mean_r - mean_g).abs() <= 4 && (mean_g - mean_b).abs() <= 4,
            "yellow cast {mean_r},{mean_g},{mean_b}"
        );
    }

    #[test]
    fn black_white_edge_is_not_smeared() {
        let mut source = Surface::new(8, 4, Rgba8::BLACK);
        for y in 0..4 {
            for x in 4..8 {
                source.set(Point::new(x, y), Rgba8::WHITE);
            }
        }
        let out = ai_restore(&source, AiRestoreKind::Denoise, 1.0);
        assert_eq!(out.get(Point::new(0, 1)).unwrap(), Rgba8::BLACK);
        assert_eq!(out.get(Point::new(7, 1)).unwrap(), Rgba8::WHITE);
    }

    #[test]
    fn sharpen_of_neutral_noise_does_not_tint() {
        let mut source = Surface::new(8, 8, Rgba8::new(140, 140, 140, 255));
        source.set(Point::new(3, 3), Rgba8::new(180, 100, 140, 255));
        let out = ai_restore(&source, AiRestoreKind::Sharpen, 1.0);
        let center = out.get(Point::new(1, 1)).unwrap();
        assert!((i32::from(center.r) - i32::from(center.g)).abs() <= 1);
        assert!((i32::from(center.g) - i32::from(center.b)).abs() <= 1);
        assert_eq!(out.get(Point::new(3, 3)).unwrap().a, 255);
    }

    fn high_frequency(source: &Surface) -> i32 {
        let mut energy = 0i32;
        for y in 0..source.height() as i32 {
            for x in 0..source.width() as i32 - 1 {
                let a = source.get(Point::new(x, y)).unwrap();
                let b = source.get(Point::new(x + 1, y)).unwrap();
                energy += (i32::from(a.r) - i32::from(b.r)).abs();
                energy += (i32::from(a.g) - i32::from(b.g)).abs();
                energy += (i32::from(a.b) - i32::from(b.b)).abs();
            }
        }
        energy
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

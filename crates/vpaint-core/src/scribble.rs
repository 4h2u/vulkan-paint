//! Scribble colorization in the spirit of Levin, Lischinski and Weiss (2004).
//!
//! Marked pixels keep the scribble chrominance. Unmarked pixels diffuse `a` and
//! `b` in OkLab toward neighbors with similar luminance. Original `L` and alpha
//! are copied. This is an original bidirectional diffusion iteration, not paper code.

use crate::color::Rgba8;
use crate::recolor_effects::rgba_to_oklab;
use crate::surface::Surface;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScribbleParams {
    pub iterations: u32,
    pub strength: f32,
    pub sigma: f32,
    pub neutral_guard: f32,
}

impl Default for ScribbleParams {
    fn default() -> Self {
        Self {
            iterations: 12,
            strength: 1.0,
            sigma: 0.08,
            neutral_guard: 0.15,
        }
    }
}

impl ScribbleParams {
    pub fn sanitized(self) -> Self {
        let defaults = Self::default();
        Self {
            iterations: self.iterations.clamp(1, 48),
            strength: finite_or(self.strength, defaults.strength).clamp(0.0, 1.0),
            sigma: finite_or(self.sigma, defaults.sigma).clamp(0.01, 0.5),
            neutral_guard: finite_or(self.neutral_guard, defaults.neutral_guard).clamp(0.0, 1.0),
        }
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn diffusion_weight(delta: f32, sigma2: f32) -> f32 {
    const STEPS: usize = 1024;
    const CUTOFF: f32 = 8.0;
    static WEIGHTS: OnceLock<[f32; STEPS + 1]> = OnceLock::new();
    let exponent = delta * delta / sigma2;
    if exponent >= CUTOFF {
        return 0.0;
    }
    let weights = WEIGHTS.get_or_init(|| {
        std::array::from_fn(|index| (-(index as f32) * CUTOFF / STEPS as f32).exp())
    });
    let index = (exponent * STEPS as f32 / CUTOFF).round() as usize;
    weights[index]
}

fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab_to_rgb(lab: [f32; 3]) -> [u8; 3] {
    let l = lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2];
    let m = lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2];
    let s = lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    let mut rgb = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ];
    let mut chroma = 1.0_f32;
    for _ in 0..12 {
        if rgb.iter().all(|channel| (0.0..=1.0).contains(channel)) {
            break;
        }
        chroma *= 0.85;
        let scaled = [lab[0], lab[1] * chroma, lab[2] * chroma];
        let l = scaled[0] + 0.3963377774 * scaled[1] + 0.2158037573 * scaled[2];
        let m = scaled[0] - 0.1055613458 * scaled[1] - 0.0638541728 * scaled[2];
        let s = scaled[0] - 0.0894841775 * scaled[1] - 1.2914855480 * scaled[2];
        let (l, m, s) = (l * l * l, m * m * m, s * s * s);
        rgb = [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
        ];
    }
    rgb.map(|channel| (linear_to_srgb(channel) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Propagate scribble chrominance. `marks` uses alpha > 0 as a fixed stroke.
/// `selection` coverage `0` keeps the source pixel. Neither input is modified.
pub fn propagate(
    source: &Surface,
    marks: &Surface,
    selection: Option<&[u8]>,
    params: ScribbleParams,
) -> Surface {
    let params = params.sanitized();
    if source.width() != marks.width() || source.height() != marks.height() || source.is_empty() {
        return source.clone();
    }
    let width = source.width() as i32;
    let height = source.height() as i32;
    let count = source.pixels().len();
    if selection.is_some_and(|mask| mask.len() != count) {
        return source.clone();
    }
    let mut luminance = vec![0.0_f32; count];
    let mut chroma_a = vec![0.0_f32; count];
    let mut chroma_b = vec![0.0_f32; count];
    let mut original_a = vec![0.0_f32; count];
    let mut original_b = vec![0.0_f32; count];
    let mut fixed = vec![false; count];
    let mut confidence = vec![0.0_f32; count];
    let mut marked = 0_usize;
    for (index, pixel) in source.pixels().iter().enumerate() {
        let lab = rgba_to_oklab(*pixel);
        luminance[index] = lab[0];
        original_a[index] = lab[1];
        original_b[index] = lab[2];
        let mark = marks
            .pixels()
            .get(index)
            .copied()
            .unwrap_or(Rgba8::TRANSPARENT);
        if mark.a > 0 {
            let stroke = rgba_to_oklab(mark);
            chroma_a[index] = stroke[1];
            chroma_b[index] = stroke[2];
            fixed[index] = true;
            confidence[index] = 1.0;
            marked += 1;
        }
    }
    if marked == 0 || params.strength <= 0.0 {
        return source.clone();
    }
    let sigma2 = params.sigma * params.sigma * 2.0;
    let neighbors = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    for _ in 0..params.iterations {
        for pass in 0..2 {
            for step in 0..count {
                let index = if pass == 0 { step } else { count - 1 - step };
                let x = index as i32 % width;
                let y = index as i32 / width;
                if fixed[index] {
                    continue;
                }
                let mut weight_sum = 0.0_f32;
                let mut acc_a = 0.0_f32;
                let mut acc_b = 0.0_f32;
                let mut acc_c = 0.0_f32;
                for (dx, dy) in neighbors {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx < 0 || ny < 0 || nx >= width || ny >= height {
                        continue;
                    }
                    let neighbor = (ny * width + nx) as usize;
                    if confidence[neighbor] <= 0.0 {
                        continue;
                    }
                    let delta = luminance[index] - luminance[neighbor];
                    let weight = diffusion_weight(delta, sigma2);
                    weight_sum += weight;
                    acc_a += weight * chroma_a[neighbor];
                    acc_b += weight * chroma_b[neighbor];
                    acc_c += weight * confidence[neighbor];
                }
                if weight_sum > 1e-6 {
                    chroma_a[index] = acc_a / weight_sum;
                    chroma_b[index] = acc_b / weight_sum;
                    confidence[index] = if acc_c > 0.0 { 1.0 } else { 0.0 };
                }
            }
        }
    }
    let mut output = source.clone();
    for (index, pixel) in output.pixels_mut().iter_mut().enumerate() {
        let coverage = selection
            .and_then(|mask| mask.get(index).copied())
            .unwrap_or(255);
        if coverage == 0 {
            continue;
        }
        let use_solved = confidence[index] >= params.neutral_guard;
        let solved_a = if use_solved {
            chroma_a[index]
        } else {
            original_a[index]
        };
        let solved_b = if use_solved {
            chroma_b[index]
        } else {
            original_b[index]
        };
        let blend = params.strength * f32::from(coverage) / 255.0;
        let lab = [
            luminance[index],
            original_a[index] + (solved_a - original_a[index]) * blend,
            original_b[index] + (solved_b - original_b[index]) * blend,
        ];
        let rgb = oklab_to_rgb(lab);
        let alpha = pixel.a;
        *pixel = Rgba8::new(rgb[0], rgb[1], rgb[2], alpha);
    }
    output
}

pub fn stamp_mark(marks: &mut Surface, x: i32, y: i32, radius: i32, color: Rgba8) {
    let radius = radius.clamp(0, 64);
    let width = marks.width() as i32;
    let height = marks.height() as i32;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let px = x + dx;
            let py = y + dy;
            if px >= 0 && py >= 0 && px < width && py < height {
                let _ = marks.set(crate::geom::Point::new(px, py), color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;
    use crate::recolor_effects::rgb_to_oklab;

    fn gray(width: u32, height: u32, value: u8) -> Surface {
        Surface::new(width, height, Rgba8::opaque(value, value, value))
    }

    #[test]
    fn no_scribbles_is_identity() {
        let source = gray(8, 8, 140);
        let marks = Surface::new(8, 8, Rgba8::TRANSPARENT);
        let out = propagate(&source, &marks, None, ScribbleParams::default());
        assert_eq!(out.pixels(), source.pixels());
    }

    #[test]
    fn alpha_is_preserved_and_luminance_stays_close() {
        let mut source = gray(6, 4, 120);
        source.set(Point::new(1, 1), Rgba8::new(120, 120, 120, 80));
        let mut marks = Surface::new(6, 4, Rgba8::TRANSPARENT);
        stamp_mark(&mut marks, 0, 1, 0, Rgba8::opaque(220, 40, 40));
        let out = propagate(&source, &marks, None, ScribbleParams::default());
        assert_eq!(out.pixels()[1 * 6 + 1].a, 80);
        let lab_in = rgb_to_oklab(120.0 / 255.0, 120.0 / 255.0, 120.0 / 255.0);
        let pixel = out.get(Point::new(3, 1)).unwrap();
        let lab_out = rgb_to_oklab(
            f32::from(pixel.r) / 255.0,
            f32::from(pixel.g) / 255.0,
            f32::from(pixel.b) / 255.0,
        );
        assert!((lab_out[0] - lab_in[0]).abs() < 0.04, "{lab_out:?}");
        assert!(
            pixel.r > pixel.b,
            "chroma should lean toward the red scribble"
        );
    }

    #[test]
    fn selection_mask_keeps_outside_pixels() {
        let source = gray(4, 2, 100);
        let mut marks = Surface::new(4, 2, Rgba8::TRANSPARENT);
        stamp_mark(&mut marks, 0, 0, 0, Rgba8::opaque(40, 40, 220));
        let mask = [255_u8, 0, 0, 0, 0, 0, 0, 0];
        let out = propagate(&source, &marks, Some(&mask), ScribbleParams::default());
        assert_eq!(out.pixels()[1], source.pixels()[1]);
        assert_ne!(out.pixels()[0], source.pixels()[0]);
    }

    #[test]
    fn params_clamp_and_zero_strength_is_identity() {
        let wild = ScribbleParams {
            iterations: 1000,
            strength: f32::NAN,
            sigma: -1.0,
            neutral_guard: 4.0,
        }
        .sanitized();
        assert_eq!(wild.iterations, 48);
        assert_eq!(wild.strength, 1.0);
        assert_eq!(wild.sigma, 0.01);
        assert_eq!(wild.neutral_guard, 1.0);
        let source = gray(3, 3, 90);
        let mut marks = Surface::new(3, 3, Rgba8::TRANSPARENT);
        stamp_mark(&mut marks, 1, 1, 0, Rgba8::opaque(255, 0, 0));
        let out = propagate(
            &source,
            &marks,
            None,
            ScribbleParams {
                strength: 0.0,
                ..ScribbleParams::default()
            },
        );
        assert_eq!(out.pixels(), source.pixels());
    }

    #[test]
    fn diffusion_reaches_across_strip_and_rejects_short_selection() {
        let source = gray(100, 1, 128);
        let mut marks = Surface::transparent(100, 1);
        stamp_mark(&mut marks, 0, 0, 0, Rgba8::RED);
        let out = propagate(
            &source,
            &marks,
            None,
            ScribbleParams {
                iterations: 48,
                ..ScribbleParams::default()
            },
        );
        let changed = source
            .pixels()
            .iter()
            .zip(out.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 90, "only {changed} pixels changed");

        let masked = propagate(&source, &marks, Some(&[255]), ScribbleParams::default());
        assert_eq!(masked, source);
    }

    #[test]
    fn diffusion_weight_table_tracks_exponential_reference() {
        let sigma2 = 0.08_f32 * 0.08 * 2.0;
        for step in 0..=100 {
            let delta = step as f32 * 0.01;
            let expected = (-delta * delta / sigma2).exp();
            assert!((diffusion_weight(delta, sigma2) - expected).abs() < 0.004);
        }
    }
}

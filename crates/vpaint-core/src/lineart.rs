//! Line-art filters. Formulas are reimplemented here; no paper or library code.
//!
//! Alpha is always copied from the source pixel. NaN parameters are clamped by
//! the caller before these functions run.

use crate::color::Rgba8;
use crate::geom::Point;
use crate::surface::Surface;

fn luma(pixel: Rgba8) -> f32 {
    (0.299 * f32::from(pixel.r) + 0.587 * f32::from(pixel.g) + 0.114 * f32::from(pixel.b)) / 255.0
}

fn clamp_index(value: i32, max: u32) -> u32 {
    if value < 0 {
        0
    } else if value as u32 >= max {
        max.saturating_sub(1)
    } else {
        value as u32
    }
}

fn plane(input: &Surface) -> Vec<f32> {
    input.pixels().iter().copied().map(luma).collect()
}

fn blur_plane(
    src: &[f32],
    width: u32,
    height: u32,
    sigma: f32,
    scratch: Vec<f32>,
) -> (Vec<f32>, Vec<f32>) {
    let sigma = sigma.max(0.4);
    let radius = (sigma * 3.0).ceil() as i32;
    let radius = radius.clamp(1, 24);
    let mut kernel = Vec::with_capacity((radius as usize) * 2 + 1);
    let mut sum = 0.0_f32;
    for offset in -radius..=radius {
        let x = offset as f32;
        let weight = (-0.5 * (x * x) / (sigma * sigma)).exp();
        kernel.push(weight);
        sum += weight;
    }
    for weight in &mut kernel {
        *weight /= sum;
    }
    let w = width as usize;
    let h = height as usize;
    let mut horizontal = scratch;
    horizontal.clear();
    horizontal.resize(src.len(), 0.0);
    let threads = if src.len() >= 262_144 {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
            .min(h.max(1))
    } else {
        1
    };
    let rows_per_chunk = h.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk, destination) in horizontal.chunks_mut(rows_per_chunk * w).enumerate() {
            let base_y = chunk * rows_per_chunk;
            let source = &src[base_y * w..base_y * w + destination.len()];
            let kernel = &kernel;
            scope.spawn(move || {
                for (local_y, destination) in destination.chunks_mut(w).enumerate() {
                    let source = &source[local_y * w..(local_y + 1) * w];
                    for x in 0..w {
                        let center = clamp_index(x as i32, width) as usize;
                        let mut acc = source[center] * kernel[radius as usize];
                        for offset in 1..=radius {
                            let weight = kernel[(radius + offset) as usize];
                            let left = clamp_index(x as i32 - offset, width) as usize;
                            let right = clamp_index(x as i32 + offset, width) as usize;
                            acc += (source[left] + source[right]) * weight;
                        }
                        destination[x] = acc;
                    }
                }
            });
        }
    });
    let mut vertical = vec![0.0_f32; src.len()];
    std::thread::scope(|scope| {
        for (chunk, destination) in vertical.chunks_mut(rows_per_chunk * w).enumerate() {
            let base_y = chunk * rows_per_chunk;
            let horizontal = &horizontal;
            let kernel = &kernel;
            scope.spawn(move || {
                for (local_y, destination) in destination.chunks_mut(w).enumerate() {
                    let y = base_y + local_y;
                    for x in 0..w {
                        let center = clamp_index(y as i32, height) as usize;
                        let mut acc = horizontal[center * w + x] * kernel[radius as usize];
                        for offset in 1..=radius {
                            let weight = kernel[(radius + offset) as usize];
                            let top = clamp_index(y as i32 - offset, height) as usize;
                            let bottom = clamp_index(y as i32 + offset, height) as usize;
                            acc += (horizontal[top * w + x] + horizontal[bottom * w + x]) * weight;
                        }
                        destination[x] = acc;
                    }
                }
            });
        }
    });
    (vertical, horizontal)
}

fn paint(input: &Surface, ink: &[f32], paper_original: bool) -> Surface {
    let mut out = input.clone();
    for (pixel, amount) in out.pixels_mut().iter_mut().zip(ink.iter().copied()) {
        let amount = amount.clamp(0.0, 1.0);
        if paper_original {
            pixel.r = (f32::from(pixel.r) * (1.0 - amount))
                .round()
                .clamp(0.0, 255.0) as u8;
            pixel.g = (f32::from(pixel.g) * (1.0 - amount))
                .round()
                .clamp(0.0, 255.0) as u8;
            pixel.b = (f32::from(pixel.b) * (1.0 - amount))
                .round()
                .clamp(0.0, 255.0) as u8;
        } else {
            let paper = 255.0 * (1.0 - amount);
            pixel.r = paper.round().clamp(0.0, 255.0) as u8;
            pixel.g = pixel.r;
            pixel.b = pixel.r;
        }
    }
    out
}

/// Extended difference-of-Gaussians ink. `paper == 0` is white paper, otherwise
/// the source colour is darkened by the ink mask.
pub fn xdog_ink(
    input: &Surface,
    sigma: f32,
    tau: f32,
    epsilon: f32,
    phi: f32,
    paper: u8,
) -> Surface {
    let width = input.width();
    let height = input.height();
    if width == 0 || height == 0 {
        return input.clone();
    }
    let src = plane(input);
    let (fine, scratch) = blur_plane(&src, width, height, sigma, Vec::new());
    let (mut ink, _) = blur_plane(&src, width, height, sigma * 1.6, scratch);
    for (slot, fine) in ink.iter_mut().zip(fine.iter()) {
        // Signed DoG, then a soft step on its magnitude so flats stay paper
        // and the zero-crossing ridge becomes ink.
        let dog = fine - tau * *slot;
        let ridge = (dog.abs() - epsilon).max(0.0) * phi;
        *slot = ridge.tanh().clamp(0.0, 1.0);
    }
    paint(input, &ink, paper != 0)
}

fn sobel_mag(src: &[f32], width: u32, height: u32) -> Vec<f32> {
    let w = width as usize;
    let mut mag = vec![0.0_f32; src.len()];
    for y in 0..height {
        for x in 0..width {
            let sample = |ox: i32, oy: i32| {
                let sx = clamp_index(x as i32 + ox, width) as usize;
                let sy = clamp_index(y as i32 + oy, height) as usize;
                src[sy * w + sx]
            };
            let gx = -sample(-1, -1) + sample(1, -1) - 2.0 * sample(-1, 0) + 2.0 * sample(1, 0)
                - sample(-1, 1)
                + sample(1, 1);
            let gy = -sample(-1, -1) - 2.0 * sample(0, -1) - sample(1, -1)
                + sample(-1, 1)
                + 2.0 * sample(0, 1)
                + sample(1, 1);
            mag[y as usize * w + x as usize] = (gx * gx + gy * gy).sqrt();
        }
    }
    mag
}

/// Binary-ish Sobel lines on white paper, or darkened source when `paper != 0`.
pub fn sobel_lines(input: &Surface, strength: f32, threshold: f32, paper: u8) -> Surface {
    let width = input.width();
    let height = input.height();
    if width == 0 || height == 0 {
        return input.clone();
    }
    let mag = sobel_mag(&plane(input), width, height);
    let mut ink = vec![0.0_f32; mag.len()];
    for (slot, value) in ink.iter_mut().zip(mag.iter().copied()) {
        let edge = (value / 4.0 * strength).clamp(0.0, 1.0);
        *slot = if edge > threshold { edge } else { 0.0 };
    }
    paint(input, &ink, paper != 0)
}

/// Parallel (and optional crossed) hatching. Density follows darkness.
pub fn hatching(
    input: &Surface,
    angle_deg: f32,
    spacing: f32,
    thickness: f32,
    density: f32,
    cross: u8,
) -> Surface {
    let width = input.width();
    let height = input.height();
    if width == 0 || height == 0 {
        return input.clone();
    }
    let angle = angle_deg.to_radians();
    let (cos, sin) = (angle.cos(), angle.sin());
    let (cos2, sin2) = (
        (angle + std::f32::consts::FRAC_PI_2).cos(),
        (angle + std::f32::consts::FRAC_PI_2).sin(),
    );
    let spacing = spacing.max(2.0);
    let mut ink = vec![0.0_f32; input.pixels().len()];
    for y in 0..height {
        for x in 0..width {
            let pixel = input
                .get(Point::new(x as i32, y as i32))
                .unwrap_or(Rgba8::TRANSPARENT);
            let darkness = 1.0 - luma(pixel);
            let width_frac = ((thickness / spacing) * darkness * density).clamp(0.0, 0.65);
            let proj = x as f32 * cos + y as f32 * sin;
            let band = (proj / spacing).rem_euclid(1.0);
            let mut draw = band < width_frac;
            if cross != 0 {
                let proj2 = x as f32 * cos2 + y as f32 * sin2;
                draw = draw || (proj2 / spacing).rem_euclid(1.0) < width_frac;
            }
            ink[y as usize * width as usize + x as usize] = if draw { 1.0 } else { 0.0 };
        }
    }
    paint(input, &ink, false)
}

/// Lines where neighbouring luminance bands differ.
pub fn contour(input: &Surface, levels: u32, thickness: u32) -> Surface {
    let width = input.width();
    let height = input.height();
    if width == 0 || height == 0 {
        return input.clone();
    }
    let levels = levels.clamp(2, 12);
    let src = plane(input);
    let w = width as usize;
    let band = |index: usize| ((src[index] * levels as f32).floor() as u32).min(levels - 1);
    let mut edge = vec![0_u8; src.len()];
    for y in 0..height {
        for x in 0..width {
            let here = band(y as usize * w + x as usize);
            let mut boundary = false;
            for (ox, oy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let sx = clamp_index(x as i32 + ox, width) as usize;
                let sy = clamp_index(y as i32 + oy, height) as usize;
                if band(sy * w + sx) != here {
                    boundary = true;
                    break;
                }
            }
            if boundary {
                edge[y as usize * w + x as usize] = 1;
            }
        }
    }
    let radius = thickness.clamp(1, 3).saturating_sub(1) as i32;
    let mut ink = vec![0.0_f32; src.len()];
    if radius == 0 {
        for (slot, flag) in ink.iter_mut().zip(edge.iter().copied()) {
            *slot = f32::from(flag);
        }
    } else {
        for y in 0..height {
            for x in 0..width {
                let mut hit = false;
                for oy in -radius..=radius {
                    for ox in -radius..=radius {
                        let sx = clamp_index(x as i32 + ox, width) as usize;
                        let sy = clamp_index(y as i32 + oy, height) as usize;
                        if edge[sy * w + sx] != 0 {
                            hit = true;
                        }
                    }
                }
                if hit {
                    ink[y as usize * w + x as usize] = 1.0;
                }
            }
        }
    }
    paint(input, &ink, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step() -> Surface {
        let mut surface = Surface::new(32, 8, Rgba8::opaque(240, 240, 240));
        for y in 0..8 {
            for x in 16..32 {
                surface.set(Point::new(x, y), Rgba8::opaque(16, 16, 16));
            }
        }
        surface
    }

    #[test]
    fn xdog_darkens_a_step_edge_and_keeps_alpha() {
        let input = step();
        let out = xdog_ink(&input, 1.2, 0.98, 0.0, 10.0, 0);
        assert_eq!(out.width(), 32);
        assert_eq!(out.pixels()[0].a, 255);
        let flat = out.get(Point::new(2, 4)).unwrap().r;
        let edge = out.get(Point::new(15, 4)).unwrap().r;
        assert!(edge < flat, "edge {edge} should be darker than flat {flat}");
    }

    #[test]
    fn symmetric_xdog_blur_matches_original_accumulation() {
        let src: Vec<f32> = (0..17 * 5)
            .map(|index| ((index * 37) % 101) as f32 / 100.0)
            .collect();
        for sigma in [0.4, 1.2, 1.92] {
            let (actual, _) = blur_plane(&src, 17, 5, sigma, Vec::new());
            let sigma = sigma.max(0.4);
            let radius = ((sigma * 3.0).ceil() as i32).clamp(1, 24);
            let mut kernel = Vec::new();
            let mut sum = 0.0;
            for offset in -radius..=radius {
                let x = offset as f32;
                let weight = (-0.5 * (x * x) / (sigma * sigma)).exp();
                kernel.push(weight);
                sum += weight;
            }
            for weight in &mut kernel {
                *weight /= sum;
            }
            let mut horizontal = vec![0.0; src.len()];
            for y in 0..5usize {
                for x in 0..17usize {
                    for (index, weight) in kernel.iter().enumerate() {
                        let sample_x = clamp_index(x as i32 + index as i32 - radius, 17) as usize;
                        horizontal[y * 17 + x] += src[y * 17 + sample_x] * weight;
                    }
                }
            }
            let mut expected = vec![0.0; src.len()];
            for y in 0..5usize {
                for x in 0..17usize {
                    for (index, weight) in kernel.iter().enumerate() {
                        let sample_y = clamp_index(y as i32 + index as i32 - radius, 5) as usize;
                        expected[y * 17 + x] += horizontal[sample_y * 17 + x] * weight;
                    }
                }
            }
            for (actual, expected) in actual.iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-5, "{actual} vs {expected}");
            }
        }
    }

    #[test]
    fn hatching_is_deterministic_and_cross_adds_ink() {
        let input = Surface::new(16, 16, Rgba8::opaque(30, 30, 30));
        let once = hatching(&input, 45.0, 5.0, 1.2, 0.8, 0);
        let twice = hatching(&input, 45.0, 5.0, 1.2, 0.8, 0);
        assert_eq!(once.pixels(), twice.pixels());
        let crossed = hatching(&input, 45.0, 5.0, 1.2, 0.8, 1);
        let ink = |surface: &Surface| {
            surface
                .pixels()
                .iter()
                .filter(|pixel| pixel.r < 128)
                .count()
        };
        assert!(ink(&crossed) >= ink(&once));
    }

    #[test]
    fn contour_marks_a_luminance_boundary() {
        let out = contour(&step(), 4, 1);
        assert!(out.get(Point::new(15, 4)).unwrap().r < 200);
        assert!(out.get(Point::new(2, 4)).unwrap().r > 200);
    }
}

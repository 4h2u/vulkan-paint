//! Deterministic patch-based content-aware fill (no AI, no external code).

use crate::{
    geom::{Point, Rect},
    selection::Selection,
    surface::Surface,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentFillOptions {
    pub sample_radius: u32,
    pub patch_size: u32,
    pub seed: u64,
    pub blend: f32,
}

impl Default for ContentFillOptions {
    fn default() -> Self {
        Self {
            sample_radius: 32,
            patch_size: 2,
            seed: 0,
            blend: 1.0,
        }
    }
}

pub fn content_aware_fill(
    surface: &mut Surface,
    selection: &Selection,
    options: ContentFillOptions,
) -> Option<Rect> {
    let bounds = selection.bounds()?.intersect(surface.bounds())?;
    let sample_radius = options.sample_radius.clamp(1, 256) as i32;
    let patch_radius = (options.patch_size.clamp(1, 32) / 2) as i32;
    let blend = if options.blend.is_finite() {
        options.blend.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut result = surface.clone();
    let mut dirty: Option<Rect> = None;
    for y in bounds.y..bounds.bottom() {
        for x in bounds.x..bounds.right() {
            let point = Point::new(x, y);
            let coverage = selection.coverage(point);
            if coverage == 0 {
                continue;
            }
            let hash = options.seed ^ ((x as u64) << 32) ^ y as u64;
            let offset_x = (hash % (sample_radius as u64 * 2 + 1)) as i32 - sample_radius;
            let offset_y = ((hash >> 16) % (sample_radius as u64 * 2 + 1)) as i32 - sample_radius;
            let mut candidate = Point::new(x + offset_x, y + offset_y);
            if selection.coverage(candidate) != 0 {
                candidate = Point::new(x + sample_radius, y);
            }
            if !surface.bounds().contains(candidate) || selection.coverage(candidate) != 0 {
                continue;
            }
            let mut sum = [0.0_f32; 3];
            let mut count = 0.0_f32;
            for py in candidate.y - patch_radius..=candidate.y + patch_radius {
                for px in candidate.x - patch_radius..=candidate.x + patch_radius {
                    if let Some(pixel) = surface.get(Point::new(px, py)) {
                        sum[0] += pixel.r as f32;
                        sum[1] += pixel.g as f32;
                        sum[2] += pixel.b as f32;
                        count += 1.0;
                    }
                }
            }
            if count == 0.0 {
                continue;
            }
            let Some(original) = surface.get(point) else {
                continue;
            };
            let amount = blend * coverage as f32 / 255.0;
            let mix = |old: u8, average: f32| {
                (old as f32 + (average / count - old as f32) * amount)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            result.set(
                point,
                crate::Rgba8::new(
                    mix(original.r, sum[0]),
                    mix(original.g, sum[1]),
                    mix(original.b, sum[2]),
                    original.a,
                ),
            );
            let rect = Rect::new(x, y, 1, 1);
            dirty = Some(match dirty {
                Some(current) => current.union(rect).unwrap_or(current),
                None => rect,
            });
        }
    }
    if let Some(dirty) = dirty {
        surface.copy_from(&result.cropped(dirty)?, Point::new(dirty.x, dirty.y));
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgba8;

    #[test]
    fn fill_is_deterministic_and_preserves_alpha() {
        let mut surface = Surface::new(4, 1, Rgba8::new(10, 20, 30, 200));
        surface.set(Point::new(3, 0), Rgba8::new(100, 120, 140, 255));
        let mut selection = Selection::empty(4, 1);
        selection.set_coverage(Point::new(1, 0), 255);
        let options = ContentFillOptions {
            sample_radius: 1,
            patch_size: 2,
            seed: 7,
            blend: 1.0,
        };
        let mut first = surface.clone();
        let mut second = surface.clone();
        assert!(content_aware_fill(&mut first, &selection, options).is_some());
        assert_eq!(
            content_aware_fill(&mut second, &selection, options),
            Some(Rect::new(1, 0, 1, 1))
        );
        assert_eq!(first, second);
        assert_eq!(first.pixels()[1].a, 200);
    }
}

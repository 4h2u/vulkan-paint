//! Healing/spot repair: weighted clone from a source region, preserving alpha.

use crate::{
    brush::{BrushSettings, DabGeometry},
    color::Rgba8,
    geom::{Point, Rect},
    surface::Surface,
};

/// Apply one healing dab. The source is sampled through `source - target` and
/// blended with the existing destination by falloff × opacity × strength.
pub fn healing_stamp(
    surface: &mut Surface,
    source: &Surface,
    source_origin: Point,
    target: Point,
    settings: &BrushSettings,
    strength: f32,
) -> Option<Rect> {
    if surface.is_empty() || source.is_empty() {
        return None;
    }
    let geometry = DabGeometry::new(settings);
    let strength = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.8
    };
    let clip = geometry.bounds(target).intersect(surface.bounds())?;
    let offset_x = source_origin.x - target.x;
    let offset_y = source_origin.y - target.y;
    let mut dirty: Option<Rect> = None;
    for y in clip.y..clip.bottom() {
        for x in clip.x..clip.right() {
            let point = Point::new(x, y);
            let Some(coverage) = geometry.coverage(target, point) else {
                continue;
            };
            let Some(original) = surface.get(point) else {
                continue;
            };
            let Some(sample) = source.get(Point::new(x + offset_x, y + offset_y)) else {
                continue;
            };
            let amount = (coverage * strength).clamp(0.0, 1.0);
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
            let updated = Rgba8::new(
                mix(original.r, sample.r),
                mix(original.g, sample.g),
                mix(original.b, sample.b),
                original.a,
            );
            if updated != original {
                surface.set(point, updated);
                let rect = Rect::new(x, y, 1, 1);
                dirty = Some(match dirty {
                    Some(current) => current.union(rect).unwrap_or(current),
                    None => rect,
                });
            }
        }
    }
    dirty
}

pub fn healing_line(
    surface: &mut Surface,
    source: &Surface,
    source_origin: Point,
    from: Point,
    to: Point,
    settings: &BrushSettings,
    strength: f32,
) -> Option<Rect> {
    let distance = ((to.x - from.x) as f32).hypot((to.y - from.y) as f32);
    let step = (settings.sanitized().radius * settings.sanitized().spacing).max(1.0);
    let steps = (distance / step).ceil().clamp(1.0, 100_000.0) as usize;
    let mut dirty: Option<Rect> = None;
    for index in 0..=steps {
        let t = index as f32 / steps as f32;
        let point = Point::new(
            (from.x as f32 + (to.x - from.x) as f32 * t).round() as i32,
            (from.y as f32 + (to.y - from.y) as f32 * t).round() as i32,
        );
        let source_point = Point::new(
            point.x + source_origin.x - from.x,
            point.y + source_origin.y - from.y,
        );
        if let Some(rect) = healing_stamp(surface, source, source_point, point, settings, strength)
        {
            dirty = Some(match dirty {
                Some(current) => current.union(rect).unwrap_or(current),
                None => rect,
            });
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healing_blends_source_and_preserves_alpha() {
        let source = Surface::new(1, 1, Rgba8::new(100, 0, 0, 255));
        let mut target = Surface::new(1, 1, Rgba8::new(0, 100, 0, 128));
        let settings = BrushSettings {
            radius: 1.0,
            hardness: 1.0,
            opacity: 1.0,
            ..BrushSettings::default()
        };
        assert!(
            healing_stamp(
                &mut target,
                &source,
                Point::ZERO,
                Point::ZERO,
                &settings,
                0.5
            )
            .is_some()
        );
        let pixel = target.pixels()[0];
        assert_eq!(pixel, Rgba8::new(50, 50, 0, 128));
        assert!(
            healing_stamp(
                &mut target,
                &source,
                Point::new(10, 10),
                Point::ZERO,
                &settings,
                1.0
            )
            .is_none()
        );
    }
}

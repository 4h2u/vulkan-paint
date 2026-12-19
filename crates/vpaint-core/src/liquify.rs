//! Interactive liquify warp brush: push, twirl and pinch with inverse mapping.

use crate::{
    color::Rgba8,
    geom::{Point, Rect},
    surface::Surface,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiquifyMode {
    #[default]
    Push,
    Twirl,
    Pinch,
}

impl LiquifyMode {
    pub const ALL: [Self; 3] = [Self::Push, Self::Twirl, Self::Pinch];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Push => "Push",
            Self::Twirl => "Twirl",
            Self::Pinch => "Pinch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiquifyOptions {
    pub radius: f32,
    pub strength: f32,
    pub hardness: f32,
}
impl Default for LiquifyOptions {
    fn default() -> Self {
        Self {
            radius: 32.0,
            strength: 0.5,
            hardness: 0.5,
        }
    }
}

fn sample(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let get = |px, py| {
        surface
            .get(Point::new(px, py))
            .unwrap_or(Rgba8::TRANSPARENT)
    };
    let a = get(x0, y0);
    let b = get(x0 + 1, y0);
    let c = get(x0, y0 + 1);
    let d = get(x0 + 1, y0 + 1);
    let channel = |select: fn(Rgba8) -> u8| {
        let top = select(a) as f32 * (1.0 - fx) + select(b) as f32 * fx;
        let bottom = select(c) as f32 * (1.0 - fx) + select(d) as f32 * fx;
        (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8
    };
    Rgba8::new(
        channel(|p| p.r),
        channel(|p| p.g),
        channel(|p| p.b),
        channel(|p| p.a),
    )
}

pub fn liquify_dab(
    surface: &mut Surface,
    center: Point,
    delta: Point,
    mode: LiquifyMode,
    options: LiquifyOptions,
) -> Option<Rect> {
    if options.radius.is_nan() || options.strength.is_nan() || options.hardness.is_nan() {
        return None;
    }
    let radius = options.radius.clamp(1.0, 512.0);
    let strength = options.strength.clamp(0.0, 1.0);
    let hardness = options.hardness.clamp(0.0, 1.0);
    if strength == 0.0 {
        return None;
    }
    let extent = (radius * 2.0).ceil() as i64 + 1;
    let left = center.x as i64 - radius.ceil() as i64;
    let top = center.y as i64 - radius.ceil() as i64;
    if left >= surface.width() as i64
        || top >= surface.height() as i64
        || left + extent <= 0
        || top + extent <= 0
    {
        return None;
    }
    let bounds = Rect::new(
        left.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        top.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        extent as u32,
        extent as u32,
    )
    .intersect(surface.bounds())?;
    let original = surface.clone();
    for y in bounds.y..bounds.bottom() {
        for x in bounds.x..bounds.right() {
            let dx = x as f32 - center.x as f32;
            let dy = y as f32 - center.y as f32;
            let distance = dx.hypot(dy);
            if distance > radius {
                continue;
            }
            let falloff = (1.0 - distance / radius).powf(1.0 + hardness * 4.0);
            let (sx, sy) = match mode {
                LiquifyMode::Push => (
                    x as f32 - delta.x as f32 * strength * falloff,
                    y as f32 - delta.y as f32 * strength * falloff,
                ),
                LiquifyMode::Twirl => {
                    let angle = strength * falloff * 1.5;
                    let (sin, cos) = angle.sin_cos();
                    (
                        center.x as f32 + dx * cos - dy * sin,
                        center.y as f32 + dx * sin + dy * cos,
                    )
                }
                LiquifyMode::Pinch => {
                    let factor = 1.0 + strength * falloff;
                    (center.x as f32 + dx * factor, center.y as f32 + dy * factor)
                }
            };
            surface.set(Point::new(x, y), sample(&original, sx, sy));
        }
    }
    Some(bounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn liquify_push_and_twirl_change_pixels_without_resizing() {
        let mut surface = Surface::transparent(8, 8);
        surface.set(Point::new(4, 4), Rgba8::RED);
        let mut pushed = surface.clone();
        assert!(
            liquify_dab(
                &mut pushed,
                Point::new(4, 4),
                Point::new(2, 0),
                LiquifyMode::Push,
                LiquifyOptions::default()
            )
            .is_some()
        );
        assert_eq!((pushed.width(), pushed.height()), (8, 8));
        assert_ne!(pushed, surface);
        let mut twirled = surface;
        assert!(
            liquify_dab(
                &mut twirled,
                Point::new(4, 4),
                Point::ZERO,
                LiquifyMode::Twirl,
                LiquifyOptions::default()
            )
            .is_some()
        );
    }

    #[test]
    fn liquify_nan_and_extreme_centers_are_safe_noops() {
        let original = Surface::new(1, 1, Rgba8::RED);
        for options in [
            LiquifyOptions {
                radius: f32::NAN,
                ..LiquifyOptions::default()
            },
            LiquifyOptions {
                strength: f32::NAN,
                ..LiquifyOptions::default()
            },
            LiquifyOptions {
                hardness: f32::NAN,
                ..LiquifyOptions::default()
            },
        ] {
            let mut surface = original.clone();
            assert_eq!(
                liquify_dab(
                    &mut surface,
                    Point::ZERO,
                    Point::ZERO,
                    LiquifyMode::Push,
                    options
                ),
                None
            );
            assert_eq!(surface, original);
        }
        let mut surface = original.clone();
        assert_eq!(
            liquify_dab(
                &mut surface,
                Point::new(i32::MIN, i32::MAX),
                Point::ZERO,
                LiquifyMode::Push,
                LiquifyOptions::default()
            ),
            None
        );
        assert_eq!(surface, original);
    }
}

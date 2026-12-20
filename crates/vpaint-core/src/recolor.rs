//! Recolor ("replace colour") tool: recolour pixels that are close to a target
//! colour through the normal brush dab.
//!
//! A pixel matches when the largest per-channel distance over R, G, B and A to
//! `target` is at most `tolerance` (`0` matches only the exact colour). Matching
//! pixels blend their RGB channels towards `color` by the brush falloff/opacity
//! times the selection coverage; the destination alpha is never modified.
//! Both helpers return the dirty rectangle of actually changed pixels.

use crate::{
    brush::{BrushSettings, DabGeometry, MAX_LINE_STAMPS},
    color::Rgba8,
    geom::{Point, Rect},
    selection::Selection,
    surface::Surface,
};

/// Largest absolute per-channel difference over R, G, B and A.
fn channel_distance(a: Rgba8, b: Rgba8) -> u8 {
    let delta = |x: u8, y: u8| i32::from(x).abs_diff(i32::from(y)) as u8;
    delta(a.r, b.r)
        .max(delta(a.g, b.g))
        .max(delta(a.b, b.b))
        .max(delta(a.a, b.a))
}

/// `true` when `current` is within `tolerance` of `target` on every channel
/// (R, G, B, A). `tolerance == 0` matches only the exact colour.
pub fn recolor_matches(current: Rgba8, target: Rgba8, tolerance: u8) -> bool {
    channel_distance(current, target) <= tolerance
}

/// Linearly blend one colour channel towards `destination` by `coverage`,
/// rounding half away from zero like [`Rgba8::from_f32`].
fn lerp_channel(source: u8, destination: u8, coverage: f32) -> u8 {
    let value = f32::from(source) + (f32::from(destination) - f32::from(source)) * coverage;
    value.round().clamp(0.0, 255.0) as u8
}

fn merge_dirty(dirty: &mut Option<Rect>, dab: Rect) {
    *dirty = Some(match *dirty {
        Some(accumulated) => accumulated.union(dab).unwrap_or(accumulated),
        None => dab,
    });
}

/// Recolour one brush dab centred on `center`.
///
/// Every surface pixel inside the dab whose colour matches `target` within
/// `tolerance` is blended towards `color` (RGB only) by `falloff * opacity *
/// selection coverage`. Alpha is never changed. Returns the dirty rectangle of
/// changed pixels, or `None` when nothing matched/changed.
#[allow(clippy::too_many_arguments)]
pub fn recolor_stamp(
    surface: &mut Surface,
    selection: Option<&Selection>,
    target: Rgba8,
    color: Rgba8,
    tolerance: u8,
    settings: &BrushSettings,
    center: Point,
) -> Option<Rect> {
    let geometry = DabGeometry::new(settings);
    recolor_stamp_with_geometry(
        surface, selection, target, color, tolerance, &geometry, center,
    )
}

fn recolor_stamp_with_geometry(
    surface: &mut Surface,
    selection: Option<&Selection>,
    target: Rgba8,
    color: Rgba8,
    tolerance: u8,
    geometry: &DabGeometry,
    center: Point,
) -> Option<Rect> {
    if surface.is_empty() || geometry.opacity() <= 0.0 {
        return None;
    }
    let clip = geometry.bounds(center).intersect(surface.bounds())?;
    let width = surface.width() as usize;
    let pixels = surface.pixels_mut();
    let mut dirty: Option<Rect> = None;
    for y in clip.y..clip.bottom() {
        for x in clip.x..clip.right() {
            let point = Point::new(x, y);
            let Some(brush_coverage) = geometry.coverage(center, point) else {
                continue;
            };
            let current = pixels[y as usize * width + x as usize];
            if !recolor_matches(current, target, tolerance) {
                continue;
            }
            let selection_coverage =
                selection.map_or(1.0, |mask| f32::from(mask.coverage(point)) / 255.0);
            let coverage = (brush_coverage * selection_coverage).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let updated = Rgba8::new(
                lerp_channel(current.r, color.r, coverage),
                lerp_channel(current.g, color.g, coverage),
                lerp_channel(current.b, color.b, coverage),
                current.a,
            );
            if updated != current {
                pixels[y as usize * width + x as usize] = updated;
                merge_dirty(&mut dirty, Rect::new(x, y, 1, 1));
            }
        }
    }
    dirty
}

/// Recolour along a straight line from `from` to `to`.
///
/// Stamps are placed every `radius * spacing` pixels (at least one pixel apart,
/// capped for degenerate input lengths); both endpoints are always stamped. The
/// dirty rectangle is the union of the individual dabs.
#[allow(clippy::too_many_arguments)]
pub fn recolor_line(
    surface: &mut Surface,
    selection: Option<&Selection>,
    target: Rgba8,
    color: Rgba8,
    tolerance: u8,
    settings: &BrushSettings,
    from: Point,
    to: Point,
) -> Option<Rect> {
    if surface.is_empty() {
        return None;
    }
    let geometry = DabGeometry::new(settings);
    if geometry.opacity() <= 0.0 {
        return None;
    }
    let spacing = settings.sanitized().spacing;
    let mut dirty = recolor_stamp_with_geometry(
        surface, selection, target, color, tolerance, &geometry, from,
    );
    let dx = f64::from(to.x) - f64::from(from.x);
    let dy = f64::from(to.y) - f64::from(from.y);
    let distance = dx.hypot(dy);
    let step = f64::from((geometry.radius() * spacing).max(1.0));
    let requested = if distance > 0.0 {
        (distance / step).ceil()
    } else {
        0.0
    };
    let steps = if requested > 0.0 {
        (requested as u64).min(MAX_LINE_STAMPS)
    } else {
        0
    };
    for index in 1..=steps {
        let t = index as f64 / steps as f64;
        let center = Point::new(
            (f64::from(from.x) + dx * t).round() as i32,
            (f64::from(from.y) + dy * t).round() as i32,
        );
        if let Some(dab) = recolor_stamp_with_geometry(
            surface, selection, target, color, tolerance, &geometry, center,
        ) {
            merge_dirty(&mut dirty, dab);
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geom::Point, selection::Selection, surface::Surface, tool::Tool};

    fn hard(radius: f32) -> BrushSettings {
        BrushSettings {
            radius,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        }
    }

    fn alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn recolr_matches_distances_and_tolerance() {
        assert!(recolor_matches(
            Rgba8::opaque(10, 20, 30),
            Rgba8::opaque(10, 20, 30),
            0
        ));
        assert!(recolor_matches(
            Rgba8::opaque(11, 20, 30),
            Rgba8::opaque(10, 20, 30),
            1
        ));
        assert!(!recolor_matches(
            Rgba8::opaque(12, 20, 30),
            Rgba8::opaque(10, 20, 30),
            1
        ));
        // Alpha participates in the distance.
        assert!(!recolor_matches(
            Rgba8::new(10, 20, 30, 200),
            Rgba8::new(10, 20, 30, 255),
            0
        ));
        assert!(recolor_matches(
            Rgba8::new(10, 20, 30, 250),
            Rgba8::new(10, 20, 30, 255),
            5
        ));
        // The largest channel difference decides.
        assert!(!recolor_matches(
            Rgba8::opaque(10, 20, 60),
            Rgba8::opaque(10, 20, 30),
            10
        ));
        assert!(recolor_matches(
            Rgba8::opaque(10, 20, 40),
            Rgba8::opaque(10, 20, 30),
            10
        ));
    }

    #[test]
    fn tool_recolor_metadata() {
        assert_eq!(Tool::Recolor.label(), "Recolor");
        assert_eq!(Tool::Recolor.shortcut(), Some('r'));
        assert_eq!(Tool::from_shortcut('r'), Some(Tool::Recolor));
        assert!(Tool::Recolor.is_paint());
        assert!(!Tool::Recolor.is_selection());
        assert!(!Tool::Recolor.is_shape());
        assert_eq!(Tool::COUNT, 33);
        assert!(Tool::ALL.contains(&Tool::Recolor));
        assert_eq!(
            serde_json::to_string(&Tool::Recolor).unwrap(),
            "\"recolor\""
        );
    }

    #[test]
    fn recolor_stamp_replaces_matching_pixels_and_keeps_alpha() {
        let mut surface = Surface::new(5, 5, Rgba8::opaque(10, 20, 30));
        // A pixel just outside the tolerance must not change.
        surface.set(Point::new(0, 0), Rgba8::opaque(10, 20, 40));
        let target = Rgba8::opaque(10, 20, 30);
        let color = Rgba8::opaque(200, 100, 50);
        let dirty = recolor_stamp(
            &mut surface,
            None,
            target,
            color,
            2,
            &hard(1.0),
            Point::new(2, 2),
        )
        .expect("recoloured");
        assert!(dirty.contains(Point::new(2, 2)));
        let centre = surface.get(Point::new(2, 2)).unwrap();
        assert_eq!((centre.r, centre.g, centre.b), (200, 100, 50));
        assert_eq!(centre.a, 255, "alpha unchanged");
        // The out-of-tolerance pixel stays untouched (outside the dab anyway).
        assert_eq!(
            surface.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(10, 20, 40)
        );
        // Outside the radius is unchanged.
        assert_eq!(
            surface.get(Point::new(4, 4)).unwrap(),
            Rgba8::opaque(10, 20, 30)
        );
    }

    #[test]
    fn recolor_stamp_keeps_alpha_and_applies_falloff() {
        let mut surface = Surface::new(9, 9, Rgba8::new(10, 20, 30, 200));
        let dirty = recolor_stamp(
            &mut surface,
            None,
            Rgba8::new(10, 20, 30, 200),
            Rgba8::opaque(200, 100, 50),
            0,
            &hard(3.0),
            Point::new(4, 4),
        )
        .expect("dab");
        assert!(dirty.contains(Point::new(4, 4)));
        let centre = surface.get(Point::new(4, 4)).unwrap();
        assert_eq!((centre.r, centre.g, centre.b), (200, 100, 50));
        assert_eq!(centre.a, 200);
        // A soft brush produces partial recolouring at the edge.
        let mut soft = Surface::new(9, 9, Rgba8::new(10, 20, 30, 128));
        let soft_settings = BrushSettings {
            radius: 3.0,
            hardness: 0.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        recolor_stamp(
            &mut soft,
            None,
            Rgba8::new(10, 20, 30, 128),
            Rgba8::opaque(200, 100, 50),
            0,
            &soft_settings,
            Point::new(4, 4),
        );
        let centre = soft.get(Point::new(4, 4)).unwrap();
        let edge = soft.get(Point::new(6, 4)).unwrap();
        assert_eq!(centre.r, 200);
        assert!(edge.r > 10 && edge.r < 200, "soft edge {edge:?}");
        assert_eq!(edge.a, 128);
        assert_eq!(
            soft.get(Point::new(0, 0)).unwrap(),
            Rgba8::new(10, 20, 30, 128)
        );
    }

    #[test]
    fn recolor_respects_selection_coverage() {
        let mut surface = Surface::new(8, 8, Rgba8::opaque(10, 20, 30));
        let selection = Selection::rectangle(8, 8, Rect::new(0, 0, 4, 8));
        let dirty = recolor_stamp(
            &mut surface,
            Some(&selection),
            Rgba8::opaque(10, 20, 30),
            Rgba8::opaque(255, 0, 0),
            0,
            &hard(4.0),
            Point::new(4, 4),
        )
        .expect("dab");
        assert!(dirty.contains(Point::new(3, 4)));
        assert_eq!(surface.get(Point::new(3, 4)).unwrap().r, 255);
        // Unselected side stays untouched.
        assert_eq!(
            surface.get(Point::new(5, 4)).unwrap(),
            Rgba8::opaque(10, 20, 30)
        );

        // Fractional coverage scales the interpolation.
        let mut surface = Surface::new(2, 2, Rgba8::opaque(0, 0, 0));
        let mut mask = Selection::empty(2, 2);
        mask.set_coverage(Point::new(1, 1), 128);
        recolor_stamp(
            &mut surface,
            Some(&mask),
            Rgba8::opaque(0, 0, 0),
            Rgba8::opaque(255, 255, 255),
            0,
            &hard(4.0),
            Point::new(1, 1),
        );
        let value = surface.get(Point::new(1, 1)).unwrap().r;
        assert!((127..=128).contains(&value), "half coverage {value}");
    }

    #[test]
    fn recolor_tolerance_zero_only_matches_the_exact_colour() {
        let mut surface = Surface::new(3, 1, Rgba8::opaque(10, 20, 30));
        surface.set(Point::new(1, 0), Rgba8::opaque(10, 20, 31));
        surface.set(Point::new(2, 0), Rgba8::new(10, 20, 30, 100));
        let target = Rgba8::opaque(10, 20, 30);
        let dirty = recolor_stamp(
            &mut surface,
            None,
            target,
            Rgba8::opaque(255, 0, 0),
            0,
            &hard(0.4),
            Point::new(0, 0),
        );
        assert_eq!(dirty, Some(Rect::new(0, 0, 1, 1)));
        assert_eq!(surface.get(Point::new(0, 0)).unwrap().r, 255);
        // Slightly different RGB or alpha does not match at tolerance 0.
        assert_eq!(surface.get(Point::new(1, 0)).unwrap().r, 10);
        assert_eq!(surface.get(Point::new(2, 0)).unwrap().r, 10);
    }

    #[test]
    fn recolor_line_stamps_continuously() {
        // Row of matching colour with a non-matching separator in the middle.
        let mut surface = Surface::new(10, 1, Rgba8::opaque(10, 20, 30));
        surface.set(Point::new(5, 0), Rgba8::opaque(200, 200, 200));
        let target = Rgba8::opaque(10, 20, 30);
        let color = Rgba8::opaque(255, 0, 0);
        let dirty = recolor_line(
            &mut surface,
            None,
            target,
            color,
            0,
            &hard(0.4),
            Point::new(0, 0),
            Point::new(9, 0),
        )
        .expect("line painted");
        assert!(dirty.contains(Point::new(0, 0)));
        assert!(dirty.contains(Point::new(9, 0)));
        for x in [0, 1, 2, 3, 4, 6, 7, 8, 9] {
            assert_eq!(
                surface.get(Point::new(x, 0)).unwrap().r,
                255,
                "painted column {x}"
            );
        }
        // The non-matching separator is skipped.
        assert_eq!(
            surface.get(Point::new(5, 0)).unwrap(),
            Rgba8::opaque(200, 200, 200)
        );
        // from == to stamps once.
        let mut surface = Surface::new(3, 3, Rgba8::opaque(10, 20, 30));
        let dirty = recolor_line(
            &mut surface,
            None,
            target,
            color,
            0,
            &hard(0.4),
            Point::new(1, 1),
            Point::new(1, 1),
        );
        assert_eq!(dirty, Some(Rect::new(1, 1, 1, 1)));
        assert_eq!(surface.get(Point::new(1, 1)).unwrap().r, 255);
    }

    #[test]
    fn recolor_handles_zero_sizes_and_no_matches() {
        let target = Rgba8::opaque(10, 20, 30);
        let color = Rgba8::opaque(255, 0, 0);
        // Empty surface or source.
        assert_eq!(
            recolor_stamp(
                &mut Surface::transparent(0, 0),
                None,
                target,
                color,
                0,
                &hard(1.0),
                Point::new(0, 0)
            ),
            None
        );
        assert_eq!(
            recolor_line(
                &mut Surface::transparent(0, 0),
                None,
                target,
                color,
                0,
                &hard(1.0),
                Point::new(0, 0),
                Point::new(0, 0)
            ),
            None
        );
        // Nothing matches -> no dirty rect.
        let mut surface = Surface::new(4, 4, Rgba8::opaque(200, 10, 10));
        assert_eq!(
            recolor_stamp(
                &mut surface,
                None,
                target,
                color,
                0,
                &hard(2.0),
                Point::new(2, 2)
            ),
            None
        );
        assert_eq!(surface, Surface::new(4, 4, Rgba8::opaque(200, 10, 10)));
        // Opacity 0 / dab outside the surface.
        assert_eq!(
            recolor_stamp(
                &mut surface,
                None,
                target,
                color,
                255,
                &BrushSettings {
                    opacity: 0.0,
                    ..hard(2.0)
                },
                Point::new(2, 2)
            ),
            None
        );
        assert_eq!(
            recolor_stamp(
                &mut surface,
                None,
                target,
                color,
                0,
                &hard(1.0),
                Point::new(100, 100)
            ),
            None
        );
        // NaN settings sanitize to a no-op (opacity NaN -> 0).
        let nan = BrushSettings {
            radius: f32::NAN,
            hardness: f32::NAN,
            opacity: f32::NAN,
            spacing: f32::NAN,
            ..BrushSettings::default()
        };
        assert_eq!(
            recolor_stamp(&mut surface, None, target, color, 0, &nan, Point::new(2, 2)),
            None
        );
        // 1x1 surface still works.
        let mut single = Surface::new(1, 1, Rgba8::opaque(10, 20, 30));
        assert!(
            recolor_stamp(
                &mut single,
                None,
                target,
                color,
                0,
                &hard(1.0),
                Point::new(0, 0)
            )
            .is_some()
        );
        assert_eq!(
            single.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(255, 0, 0)
        );
        assert_eq!(alpha_at(&single, 0, 0), 255);
    }

    #[test]
    fn recolor_does_not_feedback_through_the_target_buffer() {
        // The target colour is a parameter, not sampled from the surface: a line
        // over already recoloured pixels simply stops matching them.
        let mut surface = Surface::new(6, 1, Rgba8::opaque(10, 20, 30));
        let target = Rgba8::opaque(10, 20, 30);
        let color = Rgba8::opaque(200, 100, 50);
        recolor_line(
            &mut surface,
            None,
            target,
            color,
            0,
            &hard(0.4),
            Point::new(0, 0),
            Point::new(5, 0),
        );
        for x in 0..6 {
            let pixel = surface.get(Point::new(x, 0)).unwrap();
            assert_eq!((pixel.r, pixel.g, pixel.b), (200, 100, 50));
            assert_eq!(pixel.a, 255);
        }
    }
}

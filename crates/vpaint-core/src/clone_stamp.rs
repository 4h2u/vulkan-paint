//! Clone-stamp tool: copy pixels from a source snapshot through the normal
//! brush dab.
//!
//! `offset` is the vector from the first destination point to the source anchor
//! (`source_anchor - destination_anchor`), so destination pixel `p` samples
//! `source[p + offset]`. The source is passed as an immutable snapshot, which
//! makes feedback impossible by construction: the stamp never reads pixels it
//! just painted.
//!
//! Coverage is the regular brush dab (`falloff * opacity`, see
//! [`crate::brush::BrushSettings`]) multiplied by the selection coverage; the
//! sampled source color is composited with [`BlendMode::Normal`], so the source
//! alpha is respected. Destination and source pixels outside their surfaces are
//! skipped. Both helpers return the dirty rectangle of actually changed pixels.

use crate::{
    blend::BlendMode,
    brush::{BrushSettings, DabGeometry, MAX_LINE_STAMPS},
    geom::{Point, Rect},
    selection::Selection,
    surface::Surface,
};

/// Destination pixel -> source pixel mapping for one stamp pixel.
fn sample_point(destination: Point, offset: Point) -> Option<Point> {
    let x = i64::from(destination.x) + i64::from(offset.x);
    let y = i64::from(destination.y) + i64::from(offset.y);
    let x = i32::try_from(x).ok()?;
    let y = i32::try_from(y).ok()?;
    Some(Point::new(x, y))
}

fn merge_dirty(dirty: &mut Option<Rect>, dab: Rect) {
    *dirty = Some(match *dirty {
        Some(accumulated) => accumulated.union(dab).unwrap_or(accumulated),
        None => dab,
    });
}

/// Clone-stamp one dab centred on `center`.
///
/// Samples `source[center + offset]` for every destination pixel of the dab,
/// composites it with the brush falloff/opacity, selection coverage and
/// [`BlendMode::Normal`], and returns the dirty rectangle of changed pixels
/// (`None` when nothing was painted). Out-of-bounds source or destination
/// pixels are skipped.
pub fn clone_stamp(
    surface: &mut Surface,
    selection: Option<&Selection>,
    source: &Surface,
    offset: Point,
    settings: &BrushSettings,
    center: Point,
) -> Option<Rect> {
    let geometry = DabGeometry::new(settings);
    clone_stamp_with_geometry(surface, selection, source, offset, &geometry, center)
}

fn clone_stamp_with_geometry(
    surface: &mut Surface,
    selection: Option<&Selection>,
    source: &Surface,
    offset: Point,
    geometry: &DabGeometry,
    center: Point,
) -> Option<Rect> {
    if surface.is_empty() || source.is_empty() || geometry.opacity() <= 0.0 {
        return None;
    }
    let clip = geometry.bounds(center).intersect(surface.bounds())?;
    let mut dirty: Option<Rect> = None;
    for y in clip.y..clip.bottom() {
        for x in clip.x..clip.right() {
            let destination = Point::new(x, y);
            let Some(brush_coverage) = geometry.coverage(center, destination) else {
                continue;
            };
            let Some(sample) = sample_point(destination, offset) else {
                continue;
            };
            let Some(source_color) = source.get(sample) else {
                continue;
            };
            // A fully transparent source pixel cannot change the destination.
            if source_color.a == 0 {
                continue;
            }
            let selection_coverage =
                selection.map_or(1.0, |mask| f32::from(mask.coverage(destination)) / 255.0);
            let coverage = (brush_coverage * selection_coverage).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let Some(before) = surface.get(destination) else {
                continue;
            };
            let _ = surface.blend_pixel(destination, source_color, BlendMode::Normal, coverage);
            if surface.get(destination) != Some(before) {
                merge_dirty(&mut dirty, Rect::new(x, y, 1, 1));
            }
        }
    }
    dirty
}

/// Clone-stamp along a straight line from `from` to `to`.
///
/// Stamps are placed every `radius * spacing` pixels (at least one pixel apart,
/// capped for degenerate input lengths); both endpoints are always stamped. The
/// dirty rectangle is the union of the individual dabs.
pub fn clone_line(
    surface: &mut Surface,
    selection: Option<&Selection>,
    source: &Surface,
    offset: Point,
    settings: &BrushSettings,
    from: Point,
    to: Point,
) -> Option<Rect> {
    if surface.is_empty() || source.is_empty() {
        return None;
    }
    let geometry = DabGeometry::new(settings);
    if geometry.opacity() <= 0.0 {
        return None;
    }
    let spacing = settings.sanitized().spacing;
    let mut dirty = clone_stamp_with_geometry(surface, selection, source, offset, &geometry, from);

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
        if let Some(dab) =
            clone_stamp_with_geometry(surface, selection, source, offset, &geometry, center)
        {
            merge_dirty(&mut dirty, dab);
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::Rgba8, surface::Surface};

    /// Deterministic pattern: `(r, g, b, a)` encode the coordinates.
    fn pattern(width: u32, height: u32) -> Surface {
        let mut surface = Surface::transparent(width, height);
        for y in 0..height {
            for x in 0..width {
                surface.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::new((x * 10) as u8, (y * 10) as u8, (x + y) as u8, 255),
                );
            }
        }
        surface
    }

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
    fn tool_clone_stamp_metadata() {
        use crate::tool::Tool;
        assert_eq!(Tool::CloneStamp.label(), "Clone Stamp");
        assert_eq!(Tool::CloneStamp.shortcut(), Some('l'));
        assert_eq!(Tool::from_shortcut('l'), Some(Tool::CloneStamp));
        // `S` is the Paint.NET selection group, not Clone Stamp.
        assert_eq!(Tool::from_shortcut('s'), Some(Tool::RectSelect));
        assert!(Tool::CloneStamp.is_paint());
        assert!(!Tool::CloneStamp.is_selection());
        assert!(!Tool::CloneStamp.is_shape());
        assert!(Tool::ALL.contains(&Tool::CloneStamp));
        assert_eq!(Tool::COUNT, 33);
        assert_eq!(
            serde_json::to_string(&Tool::CloneStamp).unwrap(),
            "\"clone_stamp\""
        );
    }

    #[test]
    fn clone_stamp_maps_destination_to_source_through_the_offset() {
        let source = pattern(8, 8);
        let mut destination = Surface::transparent(8, 8);
        // Small hard brush -> exactly the centre pixel is painted.
        let offset = Point::new(2, 1);
        let dirty = clone_stamp(
            &mut destination,
            None,
            &source,
            offset,
            &hard(0.4),
            Point::new(4, 4),
        );
        assert_eq!(dirty, Some(Rect::new(4, 4, 1, 1)));
        let expected = source.get(Point::new(6, 5)).unwrap();
        assert_eq!(destination.get(Point::new(4, 4)), Some(expected));
        // The rest of the destination stays transparent.
        assert_eq!(alpha_at(&destination, 3, 4), 0);
        assert_eq!(alpha_at(&destination, 5, 4), 0);
    }

    #[test]
    fn clone_stamp_respects_source_alpha_and_destination_blending() {
        let mut source = Surface::transparent(4, 4);
        source.set(Point::new(1, 1), Rgba8::new(200, 100, 50, 128));
        let mut destination = Surface::transparent(4, 4);
        let dirty = clone_stamp(
            &mut destination,
            None,
            &source,
            Point::new(-1, -1),
            &hard(0.4),
            Point::new(2, 2),
        );
        assert_eq!(dirty, Some(Rect::new(2, 2, 1, 1)));
        // Source alpha 128 over a transparent destination -> alpha 128.
        let copied = destination.get(Point::new(2, 2)).unwrap();
        assert_eq!((copied.r, copied.g, copied.b), (200, 100, 50));
        assert!((127..=128).contains(&copied.a), "source alpha {copied:?}");

        // Over an opaque destination the source blends with its alpha.
        let mut destination = Surface::new(4, 4, Rgba8::BLACK);
        clone_stamp(
            &mut destination,
            None,
            &source,
            Point::new(-1, -1),
            &hard(0.4),
            Point::new(2, 2),
        );
        let blended = destination.get(Point::new(2, 2)).unwrap();
        assert!(
            (99..=101).contains(&blended.r),
            "50 % of 200 over black {blended:?}"
        );
        assert_eq!(blended.a, 255);
    }

    #[test]
    fn clone_stamp_skips_out_of_bounds_source_and_destination() {
        let source = pattern(4, 4);
        let mut destination = Surface::transparent(4, 4);
        let dirty = clone_stamp(
            &mut destination,
            None,
            &source,
            Point::new(3, 3),
            &hard(2.0),
            Point::new(0, 0),
        );
        // Only the destination pixels whose source sample exists are painted.
        assert_eq!(dirty, Some(Rect::new(0, 0, 1, 1)));
        assert_eq!(
            destination.get(Point::new(0, 0)),
            source.get(Point::new(3, 3))
        );
        assert_eq!(alpha_at(&destination, 1, 1), 0);

        // A dab fully outside both surfaces paints nothing.
        let mut destination = Surface::transparent(4, 4);
        assert_eq!(
            clone_stamp(
                &mut destination,
                None,
                &source,
                Point::ZERO,
                &hard(1.0),
                Point::new(100, 100)
            ),
            None
        );
        // Empty source or destination is a no-op.
        assert_eq!(
            clone_stamp(
                &mut destination,
                None,
                &Surface::transparent(0, 0),
                Point::ZERO,
                &hard(1.0),
                Point::new(1, 1)
            ),
            None
        );
        assert_eq!(
            clone_stamp(
                &mut Surface::transparent(0, 0),
                None,
                &source,
                Point::ZERO,
                &hard(1.0),
                Point::new(1, 1)
            ),
            None
        );
    }

    #[test]
    fn clone_stamp_uses_the_brush_falloff_and_opacity() {
        let mut source = Surface::transparent(9, 9);
        source.fill(Rgba8::WHITE);
        let mut destination = Surface::transparent(9, 9);
        let mut settings = hard(3.0);
        settings.opacity = 0.5;
        let dirty = clone_stamp(
            &mut destination,
            None,
            &source,
            Point::ZERO,
            &settings,
            Point::new(4, 4),
        )
        .expect("dab painted");
        assert!(dirty.contains(Point::new(4, 4)));
        let centre = destination.get(Point::new(4, 4)).unwrap();
        assert!((127..=129).contains(&centre.a), "opacity alpha {centre:?}");
        // Everything outside the dab remains transparent.
        assert_eq!(alpha_at(&destination, 0, 0), 0);
        assert_eq!(alpha_at(&destination, 8, 8), 0);

        // Soft brush: edge coverage is lower than the centre.
        let mut destination = Surface::transparent(9, 9);
        let soft = BrushSettings {
            radius: 3.0,
            hardness: 0.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        clone_stamp(
            &mut destination,
            None,
            &source,
            Point::ZERO,
            &soft,
            Point::new(4, 4),
        );
        let centre = alpha_at(&destination, 4, 4);
        let edge = alpha_at(&destination, 6, 4);
        assert!(
            edge > 0 && edge < centre,
            "soft edge {edge} vs centre {centre}"
        );
    }

    #[test]
    fn clone_stamp_respects_the_selection_coverage() {
        let mut source = Surface::new(8, 8, Rgba8::WHITE);
        source.set(Point::new(0, 0), Rgba8::WHITE);
        let mut destination = Surface::transparent(8, 8);
        let selection = Selection::rectangle(8, 8, Rect::new(0, 0, 4, 8));
        let dirty = clone_stamp(
            &mut destination,
            Some(&selection),
            &source,
            Point::ZERO,
            &hard(2.0),
            Point::new(5, 4),
        );
        // Only the selected half receives paint.
        assert_eq!(alpha_at(&destination, 3, 4), 255);
        assert_eq!(alpha_at(&destination, 5, 4), 0);
        // Radius-2 dab around (5,4): only (3,4) lies in the selected half.
        assert_eq!(dirty, Some(Rect::new(3, 4, 1, 1)));

        // Fractional selection coverage scales the resulting alpha.
        let mut destination = Surface::transparent(2, 2);
        let mut soft_selection = Selection::empty(2, 2);
        soft_selection.set_coverage(Point::new(1, 1), 128);
        clone_stamp(
            &mut destination,
            Some(&soft_selection),
            &source,
            Point::new(-1, -1),
            &hard(4.0),
            Point::new(1, 1),
        );
        let alpha = alpha_at(&destination, 1, 1);
        assert!((127..=129).contains(&alpha), "coverage alpha {alpha}");
    }

    #[test]
    fn clone_line_stamps_continuously_between_the_endpoints() {
        let mut source = Surface::transparent(12, 12);
        for x in 0..12 {
            source.set(Point::new(x, 8), Rgba8::new((x * 20) as u8, 50, 100, 255));
        }
        let mut destination = Surface::transparent(12, 12);
        let dirty = clone_line(
            &mut destination,
            None,
            &source,
            Point::new(0, 6),
            &hard(1.0),
            Point::new(2, 2),
            Point::new(8, 2),
        )
        .expect("line painted");
        // Row 2 samples source row 8. Radius 1 extends the dabs one pixel
        // beyond the endpoints, so x = 1..=9 are painted.
        for x in 1..=9 {
            assert!(alpha_at(&destination, x, 2) > 0, "gap at x={x}");
            assert_eq!(
                destination.get(Point::new(x, 2)).unwrap().r,
                (x * 20) as u8,
                "source mapping at x={x}"
            );
        }
        assert_eq!(alpha_at(&destination, 0, 2), 0);
        assert_eq!(alpha_at(&destination, 10, 2), 0);
        assert!(dirty.contains(Point::new(2, 2)));
        assert!(dirty.contains(Point::new(8, 2)));
        // Endpoints always produce a dab even for sub-step lines.
        let mut destination = Surface::transparent(6, 6);
        clone_line(
            &mut destination,
            None,
            &source,
            Point::new(2, 7),
            &hard(0.4),
            Point::new(1, 1),
            Point::new(2, 1),
        );
        assert_eq!(alpha_at(&destination, 1, 1), 255);
        assert_eq!(alpha_at(&destination, 2, 1), 255);
    }

    #[test]
    fn clone_line_handles_zero_length_and_degenerate_settings() {
        let source = Surface::new(4, 4, Rgba8::WHITE);
        let mut destination = Surface::transparent(4, 4);
        let dirty = clone_line(
            &mut destination,
            None,
            &source,
            Point::ZERO,
            &hard(0.4),
            Point::new(2, 2),
            Point::new(2, 2),
        );
        assert_eq!(dirty, Some(Rect::new(2, 2, 1, 1)));
        assert_eq!(alpha_at(&destination, 2, 2), 255);

        // NaN/zero settings sanitize to a no-op instead of panicking.
        let mut destination = Surface::transparent(4, 4);
        let nan = BrushSettings {
            radius: f32::NAN,
            hardness: f32::NAN,
            opacity: f32::NAN,
            spacing: f32::NAN,
            ..BrushSettings::default()
        };
        assert_eq!(
            clone_line(
                &mut destination,
                None,
                &source,
                Point::ZERO,
                &nan,
                Point::new(0, 0),
                Point::new(3, 3)
            ),
            None
        );
        assert_eq!(
            clone_stamp(
                &mut destination,
                None,
                &source,
                Point::ZERO,
                &hard(0.4),
                Point::new(i32::MIN, i32::MIN)
            ),
            None
        );
    }

    #[test]
    fn clone_stamp_never_reads_painted_pixels() {
        // Destination and source are different surfaces: overlapping regions can
        // never feed back into the stamp, even when the offset makes source and
        // destination coordinates coincide.
        let source = pattern(6, 6);
        let mut destination = pattern(6, 6);
        let before = destination.clone();
        clone_stamp(
            &mut destination,
            None,
            &source,
            Point::new(1, 1),
            &hard(2.0),
            Point::new(2, 2),
        );
        // Every changed pixel is exactly the unmodified source sample.
        for y in 0..6 {
            for x in 0..6 {
                let destination_pixel = destination.get(Point::new(x, y)).unwrap();
                if destination_pixel != before.get(Point::new(x, y)).unwrap() {
                    let sample = source.get(Point::new(x + 1, y + 1));
                    assert_eq!(Some(destination_pixel), sample, "({x},{y})");
                }
            }
        }
    }
}

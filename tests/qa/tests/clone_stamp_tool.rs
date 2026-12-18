//! Cross-crate tests: the Clone Stamp tool (`clone_stamp`/`clone_line`).
//!
//! Verified against an independent re-implementation of the documented dab +
//! blend pipeline: destination pixel `p` samples `source[p + offset]`; the sample
//! is composited with `falloff * opacity * selection_coverage` via straight-alpha
//! Normal blending; fully transparent source pixels and out-of-bounds source /
//! destination pixels are skipped. The source is an immutable snapshot, so
//! feedback is impossible by construction. Also covers line stamping, dirty
//! rectangles, alpha, extreme coordinates, tool metadata and editor Undo.

use vpaint_core::{
    BlendMode, BrushSettings, Document, History, MAX_BRUSH_RADIUS, Point, Rect, Rgba8, Selection,
    Surface, Tool, blend_over, clone_line, clone_stamp,
};

fn pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8,
                ),
            );
        }
    }
    surface
}

fn opaque_pattern(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    255,
                ),
            );
        }
    }
    surface
}

fn brush_settings(radius: f32, hardness: f32, opacity: f32, spacing: f32) -> BrushSettings {
    BrushSettings {
        radius,
        hardness,
        opacity,
        spacing,
        ..BrushSettings::default()
    }
}

// ---------------------------------------------------------------------------
// Independent reference implementation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Geo {
    radius: f32,
    inner: f32,
    edge_span: f32,
    opacity: f32,
}

fn geometry(settings: &BrushSettings) -> Geo {
    let settings = settings.sanitized();
    let radius = settings.radius.max(0.1);
    let inner = radius * settings.hardness;
    Geo {
        radius,
        inner,
        edge_span: (radius - inner).max(0.001),
        opacity: settings.opacity,
    }
}

fn coverage(geo: &Geo, center: Point, point: Point) -> Option<f32> {
    if geo.opacity <= 0.0 {
        return None;
    }
    let dx = point.x as f32 + 0.5 - (center.x as f32 + 0.5);
    let dy = point.y as f32 + 0.5 - (center.y as f32 + 0.5);
    let distance = (dx * dx + dy * dy).sqrt();
    if distance > geo.radius {
        return None;
    }
    let falloff = if distance <= geo.inner {
        1.0
    } else {
        1.0 - ((distance - geo.inner) / geo.edge_span).clamp(0.0, 1.0)
    };
    Some((falloff * geo.opacity).clamp(0.0, 1.0))
}

fn dab_bounds(geo: &Geo, center: Point) -> Rect {
    let reach = geo.radius.ceil() as i64;
    let reach = reach.clamp(0, i64::from(i32::MAX)) as i32;
    let size = 2u32.saturating_mul(reach as u32).saturating_add(1);
    Rect::new(
        center.x.saturating_sub(reach),
        center.y.saturating_sub(reach),
        size,
        size,
    )
}

fn sample_point(destination: Point, offset: Point) -> Option<Point> {
    let x = i64::from(destination.x) + i64::from(offset.x);
    let y = i64::from(destination.y) + i64::from(offset.y);
    Some(Point::new(i32::try_from(x).ok()?, i32::try_from(y).ok()?))
}

fn merge_dirty(dirty: &mut Option<Rect>, dab: Rect) {
    *dirty = Some(match *dirty {
        Some(accumulated) => accumulated.union(dab).unwrap_or(accumulated),
        None => dab,
    });
}

/// Apply cloned dabs at `centers` to a copy of `surface`; returns the result and
/// the exact bounding box of changed pixels.
fn reference_clone(
    surface: &Surface,
    selection: Option<&Selection>,
    source: &Surface,
    offset: Point,
    settings: &BrushSettings,
    centers: &[Point],
) -> (Surface, Option<Rect>) {
    let mut out = surface.clone();
    let geo = geometry(settings);
    let mut dirty: Option<Rect> = None;
    if out.is_empty() || source.is_empty() || geo.opacity <= 0.0 {
        return (out, None);
    }
    for center in centers {
        let Some(clip) = dab_bounds(&geo, *center).intersect(out.bounds()) else {
            continue;
        };
        for y in clip.y..clip.bottom() {
            for x in clip.x..clip.right() {
                let destination = Point::new(x, y);
                let Some(brush_coverage) = coverage(&geo, *center, destination) else {
                    continue;
                };
                let Some(sample) = sample_point(destination, offset) else {
                    continue;
                };
                let Some(source_color) = source.get(sample) else {
                    continue;
                };
                if source_color.a == 0 {
                    continue;
                }
                let selection_coverage =
                    selection.map_or(1.0, |mask| f32::from(mask.coverage(destination)) / 255.0);
                let combined = (brush_coverage * selection_coverage).clamp(0.0, 1.0);
                if combined <= 0.0 {
                    continue;
                }
                let before = out.get(destination).expect("in bounds");
                let after = blend_over(before, source_color, BlendMode::Normal, combined);
                out.set(destination, after);
                if after != before {
                    merge_dirty(&mut dirty, Rect::new(x, y, 1, 1));
                }
            }
        }
    }
    (out, dirty)
}

/// Documented `clone_line` stamp-centre sequence (both endpoints included).
fn line_centers(from: Point, to: Point, settings: &BrushSettings) -> Vec<Point> {
    let geo = geometry(settings);
    let spacing = settings.sanitized().spacing;
    let mut centers = vec![from];
    let dx = f64::from(to.x) - f64::from(from.x);
    let dy = f64::from(to.y) - f64::from(from.y);
    let distance = dx.hypot(dy);
    let step = f64::from((geo.radius * spacing).max(1.0));
    let requested = if distance > 0.0 {
        (distance / step).ceil()
    } else {
        0.0
    };
    let steps = if requested > 0.0 {
        (requested as u64).min(100_000)
    } else {
        0
    };
    for index in 1..=steps {
        let t = index as f64 / steps as f64;
        centers.push(Point::new(
            (f64::from(from.x) + dx * t).round() as i32,
            (f64::from(from.y) + dy * t).round() as i32,
        ));
    }
    centers
}

// ---------------------------------------------------------------------------
// Offset mapping / no feedback
// ---------------------------------------------------------------------------

#[test]
fn clone_maps_destination_to_source_through_the_offset() {
    // Opaque source + full coverage: every painted pixel must equal
    // source[destination + offset], independently of the dab shape.
    let source = opaque_pattern(16, 12, 3);
    let mut surface = Surface::transparent(16, 12);
    let settings = brush_settings(2.5, 1.0, 1.0, 0.5);
    let offset = Point::new(4, -3);
    let center = Point::new(7, 6);
    let dirty = clone_stamp(&mut surface, None, &source, offset, &settings, center)
        .expect("the dab must paint something");
    let mut painted = 0;
    for y in 0..12 {
        for x in 0..16 {
            let point = Point::new(x, y);
            if surface.get(point).unwrap().a != 0 {
                painted += 1;
                assert_eq!(
                    surface.get(point),
                    source.get(Point::new(x + offset.x, y + offset.y)),
                    "destination {point:?} must sample source[{x}+{}, {y}+{}]",
                    offset.x,
                    offset.y
                );
            }
        }
    }
    assert!(painted > 0);
    let expected = reference_clone(
        &Surface::transparent(16, 12),
        None,
        &source,
        offset,
        &settings,
        &[center],
    );
    assert_eq!(Some(dirty), expected.1);
    // Painted pixels are inside the dirty rectangle.
    assert!(dirty.right() > dirty.x && dirty.bottom() > dirty.y);
}

#[test]
fn clone_never_reads_pixels_it_just_painted() {
    // The source is an immutable snapshot: overlapping stamps on opaque input
    // stay pure source mappings (no smearing/feedback).
    let source = opaque_pattern(20, 14, 11);
    let mut surface = Surface::transparent(20, 14);
    let settings = brush_settings(2.0, 1.0, 1.0, 0.5);
    let offset = Point::new(5, 2);
    for center in [
        Point::new(3, 3),
        Point::new(6, 4),
        Point::new(9, 5),
        Point::new(12, 6),
    ] {
        clone_stamp(&mut surface, None, &source, offset, &settings, center).expect("stamp paints");
    }
    for y in 0..14 {
        for x in 0..20 {
            let point = Point::new(x, y);
            if surface.get(point).unwrap().a != 0 {
                assert_eq!(
                    surface.get(point),
                    source.get(Point::new(x + offset.x, y + offset.y)),
                    "overlap at {point:?} must remain a pure source mapping"
                );
            }
        }
    }
}

#[test]
fn clone_matches_the_independent_reference_across_settings() {
    let source = pattern_surface(18, 14, 5);
    let base = pattern_surface(18, 14, 11);
    let centers = [Point::new(6, 5), Point::new(7, 6), Point::new(9, 7)];
    for radius in [0.6f32, 1.0, 2.5, 3.7, 8.0] {
        for (hardness, opacity) in [(1.0f32, 1.0f32), (0.5, 0.5), (0.0, 0.25), (0.8, 0.9)] {
            for selection in [
                None,
                Some(Selection::rectangle(18, 14, Rect::new(2, 2, 12, 9))),
                Some(Selection::ellipse(18, 14, Rect::new(1, 1, 10, 8))),
            ] {
                let settings = brush_settings(radius, hardness, opacity, 0.5);
                for offset in [Point::new(2, 1), Point::new(-3, 2), Point::new(0, 0)] {
                    let (expected, expected_dirty) = reference_clone(
                        &base,
                        selection.as_ref(),
                        &source,
                        offset,
                        &settings,
                        &centers,
                    );
                    let mut actual = base.clone();
                    let mut actual_dirty: Option<Rect> = None;
                    for center in centers {
                        if let Some(dab) = clone_stamp(
                            &mut actual,
                            selection.as_ref(),
                            &source,
                            offset,
                            &settings,
                            center,
                        ) {
                            actual_dirty = Some(match actual_dirty {
                                Some(acc) => acc.union(dab).unwrap_or(acc),
                                None => dab,
                            });
                        }
                    }
                    assert_eq!(
                        actual, expected,
                        "r{radius} h{hardness} o{opacity} offset {offset:?}"
                    );
                    assert_eq!(actual_dirty, expected_dirty);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Falloff / opacity / alpha
// ---------------------------------------------------------------------------

#[test]
fn clone_uses_the_brush_falloff_and_opacity() {
    let source = opaque_pattern(9, 9, 2);
    let mut surface = Surface::transparent(9, 9);
    let settings = brush_settings(4.0, 0.0, 1.0, 0.5); // fully soft falloff
    clone_stamp(
        &mut surface,
        None,
        &source,
        Point::new(0, 0),
        &settings,
        Point::new(4, 4),
    )
    .expect("stamp paints");

    // Soft falloff: centre alpha is the maximum, edge alpha lower, outside zero.
    let center_alpha = surface.get(Point::new(4, 4)).unwrap().a;
    let edge_alpha = surface.get(Point::new(8, 4)).unwrap().a;
    assert_eq!(center_alpha, 255);
    assert!(
        edge_alpha < center_alpha,
        "edge {edge_alpha} must be softer"
    );
    assert_eq!(surface.get(Point::new(0, 0)).unwrap().a, 0);

    // Opacity scales the whole dab: alpha at opacity 0.5 is ~half of full.
    let mut half = Surface::transparent(9, 9);
    let half_settings = brush_settings(4.0, 1.0, 0.5, 0.5);
    clone_stamp(
        &mut half,
        None,
        &source,
        Point::new(0, 0),
        &half_settings,
        Point::new(4, 4),
    )
    .expect("stamp paints");
    let full = {
        let mut full = Surface::transparent(9, 9);
        let full_settings = brush_settings(4.0, 1.0, 1.0, 0.5);
        clone_stamp(
            &mut full,
            None,
            &source,
            Point::new(0, 0),
            &full_settings,
            Point::new(4, 4),
        )
        .expect("stamp paints");
        full
    };
    let half_center = half.get(Point::new(4, 4)).unwrap().a;
    let full_center = full.get(Point::new(4, 4)).unwrap().a;
    assert_eq!(full_center, 255);
    assert!(
        (126..=129).contains(&half_center),
        "opacity 0.5 should give ~128 alpha, got {half_center}"
    );

    // Opacity 0 is a no-op that returns None.
    let mut untouched = Surface::new(9, 9, Rgba8::opaque(10, 20, 30));
    let before = untouched.clone();
    assert!(
        clone_stamp(
            &mut untouched,
            None,
            &source,
            Point::new(0, 0),
            &brush_settings(4.0, 1.0, 0.0, 0.5),
            Point::new(4, 4)
        )
        .is_none()
    );
    assert_eq!(untouched, before);
}

#[test]
fn clone_respects_source_alpha() {
    // Source column 3: transparent / semi-transparent / opaque samples.
    let mut source = Surface::transparent(8, 8);
    source.set(Point::new(0, 0), Rgba8::TRANSPARENT);
    source.set(Point::new(1, 0), Rgba8::new(200, 100, 50, 128));
    source.set(Point::new(2, 0), Rgba8::new(30, 60, 90, 255));
    let settings = brush_settings(1.5, 1.0, 1.0, 0.5);
    let base = Rgba8::opaque(100, 100, 100);

    // Stamp centred on (2,0) with offset (0,0): dest p samples source p.
    let mut surface = Surface::new(8, 8, base);
    clone_stamp(
        &mut surface,
        None,
        &source,
        Point::new(0, 0),
        &settings,
        Point::new(2, 0),
    )
    .expect("opaque sample paints");

    // Opaque sample: destination equals the source pixel exactly.
    assert_eq!(
        surface.get(Point::new(2, 0)),
        Some(Rgba8::opaque(30, 60, 90))
    );
    // Semi-transparent sample blends over the opaque destination (alpha stays 255).
    let expected_semi = blend_over(base, Rgba8::new(200, 100, 50, 128), BlendMode::Normal, 1.0);
    assert_eq!(surface.get(Point::new(1, 0)), Some(expected_semi));
    assert_eq!(surface.get(Point::new(1, 0)).unwrap().a, 255);
    // Fully transparent sample: destination stays untouched.
    assert_eq!(surface.get(Point::new(0, 0)), Some(base));

    // A source with only transparent pixels is a no-op.
    let mut transparent_source = Surface::transparent(4, 4);
    transparent_source.set(Point::new(1, 1), Rgba8::new(9, 9, 9, 0));
    let mut untouched = Surface::new(8, 8, base);
    assert!(
        clone_stamp(
            &mut untouched,
            None,
            &transparent_source,
            Point::new(0, 0),
            &settings,
            Point::new(1, 1)
        )
        .is_none()
    );
    assert_eq!(untouched, Surface::new(8, 8, base));
}

// ---------------------------------------------------------------------------
// Selection / out-of-bounds / dirty rect
// ---------------------------------------------------------------------------

#[test]
fn clone_respects_the_selection_mask() {
    let source = opaque_pattern(12, 10, 7);
    let surface = Surface::new(12, 10, Rgba8::opaque(0, 0, 0));
    let settings = brush_settings(3.0, 1.0, 1.0, 0.5);
    let selection = Selection::rectangle(12, 10, Rect::new(3, 2, 5, 4));
    let offset = Point::new(2, 1);
    let centers = [Point::new(5, 4), Point::new(6, 4)];
    let (expected, expected_dirty) = reference_clone(
        &surface,
        Some(&selection),
        &source,
        offset,
        &settings,
        &centers,
    );
    let mut actual = surface.clone();
    let mut dirty: Option<Rect> = None;
    for center in centers {
        if let Some(dab) = clone_stamp(
            &mut actual,
            Some(&selection),
            &source,
            offset,
            &settings,
            center,
        ) {
            dirty = Some(match dirty {
                Some(acc) => acc.union(dab).unwrap_or(acc),
                None => dab,
            });
        }
    }
    assert_eq!(actual, expected);
    assert_eq!(dirty, expected_dirty);
    // Outside the hard selection nothing changed.
    for y in 0..10 {
        for x in 0..12 {
            let inside = (3..8).contains(&x) && (2..6).contains(&y);
            if !inside {
                assert_eq!(
                    actual.get(Point::new(x, y)),
                    Some(Rgba8::opaque(0, 0, 0)),
                    "outside selection ({x},{y})"
                );
            }
        }
    }

    // Empty selection: no-op.
    let mut untouched = surface.clone();
    assert!(
        clone_stamp(
            &mut untouched,
            Some(&Selection::empty(12, 10)),
            &source,
            offset,
            &settings,
            Point::new(5, 4)
        )
        .is_none()
    );
    assert_eq!(untouched, surface);
}

#[test]
fn clone_out_of_bounds_and_extreme_coordinates_are_safe() {
    let source = opaque_pattern(6, 6, 1);
    let settings = brush_settings(2.0, 1.0, 1.0, 0.5);
    let mut surface = Surface::new(6, 6, Rgba8::opaque(10, 10, 10));
    let before = surface.clone();

    // Destination entirely outside the surface.
    for center in [
        Point::new(-100, -100),
        Point::new(100, 3),
        Point::new(3, -50),
        Point::new(i32::MIN, i32::MIN),
        Point::new(i32::MAX, i32::MAX),
    ] {
        assert!(
            clone_stamp(
                &mut surface,
                None,
                &source,
                Point::new(0, 0),
                &settings,
                center
            )
            .is_none(),
            "centre {center:?} must not paint"
        );
    }
    assert_eq!(surface, before);

    // Source region partially outside: only in-bounds samples may be painted.
    let mut partial = Surface::new(6, 6, Rgba8::opaque(10, 10, 10));
    clone_stamp(
        &mut partial,
        None,
        &source,
        Point::new(5, 0),
        &settings,
        Point::new(0, 3),
    )
    .expect("in-bounds source pixels paint");
    for y in 0..6 {
        for x in 0..6 {
            let sample = Point::new(x + 5, y);
            if sample.x >= 6 {
                assert_eq!(
                    partial.get(Point::new(x, y)),
                    Some(Rgba8::opaque(10, 10, 10)),
                    "out-of-bounds source ({x},{y}) must stay untouched"
                );
            }
        }
    }

    // Extreme offsets must not panic (i64 mapping + try_from) and paint nothing
    // when the mapped source is outside.
    for offset in [
        Point::new(i32::MIN, 0),
        Point::new(i32::MAX, 0),
        Point::new(0, i32::MIN),
        Point::new(i32::MAX, i32::MIN),
    ] {
        let mut extreme = Surface::new(6, 6, Rgba8::opaque(10, 10, 10));
        assert!(
            clone_stamp(
                &mut extreme,
                None,
                &source,
                offset,
                &settings,
                Point::new(3, 3)
            )
            .is_none(),
            "offset {offset:?} maps outside the source"
        );
        assert_eq!(extreme, before);
    }
}

#[test]
fn clone_dirty_rect_is_the_exact_changed_bbox() {
    let source = opaque_pattern(12, 10, 4);
    let settings = brush_settings(2.3, 0.6, 0.7, 0.5);
    let mut surface = pattern_surface(12, 10, 9);
    let before = surface.clone();
    let dirty = clone_stamp(
        &mut surface,
        None,
        &source,
        Point::new(2, 1),
        &settings,
        Point::new(5, 4),
    )
    .expect("paints something");
    // Compute the exact bbox of changed pixels.
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for y in 0..10 {
        for x in 0..12 {
            let point = Point::new(x, y);
            if surface.get(point) != before.get(point) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    assert_eq!(
        dirty,
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x + 1) as u32,
            (max_y - min_y + 1) as u32
        )
    );
    // The dirty rect is clipped to the surface.
    assert!(dirty.right() <= 12 && dirty.bottom() <= 10);
}

// ---------------------------------------------------------------------------
// Line stamping
// ---------------------------------------------------------------------------

#[test]
fn clone_line_stamps_endpoints_and_matches_the_reference() {
    let source = pattern_surface(20, 14, 3);
    let base = pattern_surface(20, 14, 8);
    let settings = brush_settings(1.5, 0.8, 1.0, 0.5);
    for (from, to, offset) in [
        (Point::new(2, 3), Point::new(17, 3), Point::new(3, 1)),
        (Point::new(3, 2), Point::new(3, 12), Point::new(-2, 3)),
        (Point::new(1, 1), Point::new(16, 11), Point::new(2, 2)),
        (Point::new(6, 3), Point::new(6, 3), Point::new(1, 1)),
    ] {
        let centers = line_centers(from, to, &settings);
        let (expected, expected_dirty) =
            reference_clone(&base, None, &source, offset, &settings, &centers);
        let mut actual = base.clone();
        let dirty = clone_line(&mut actual, None, &source, offset, &settings, from, to)
            .expect("line paints");
        assert_eq!(actual, expected, "line {from:?}->{to:?} offset {offset:?}");
        assert_eq!(Some(dirty), expected_dirty);
        // Both endpoints are always stamped: they change and lie in the dirty
        // rectangle (overlapping later dabs may add partial coverage, so the
        // exact pixel is only guaranteed by the reference comparison above).
        for endpoint in [from, to] {
            let sample = Point::new(endpoint.x + offset.x, endpoint.y + offset.y);
            if source.get(sample).is_some() {
                assert_ne!(
                    actual.get(endpoint),
                    base.get(endpoint),
                    "in-bounds endpoint {endpoint:?} must be stamped"
                );
                assert!(
                    dirty.contains(endpoint),
                    "endpoint {endpoint:?} must be inside the dirty rect"
                );
            } else {
                // Out-of-bounds source samples are skipped by design.
                assert_eq!(
                    actual.get(endpoint),
                    base.get(endpoint),
                    "endpoint {endpoint:?} with OOB source must stay untouched"
                );
            }
        }
    }
}

#[test]
fn clone_line_degenerate_and_oob_are_safe() {
    let source = opaque_pattern(8, 8, 2);
    let settings = brush_settings(1.0, 1.0, 1.0, 0.5);

    // Degenerate line == one dab.
    let mut one = Surface::transparent(8, 8);
    let mut two = Surface::transparent(8, 8);
    let single = clone_stamp(
        &mut one,
        None,
        &source,
        Point::new(0, 0),
        &settings,
        Point::new(3, 3),
    );
    let line = clone_line(
        &mut two,
        None,
        &source,
        Point::new(0, 0),
        &settings,
        Point::new(3, 3),
        Point::new(3, 3),
    );
    assert_eq!(one, two);
    assert_eq!(single.is_some(), line.is_some());

    // Fully outside the surface: no-op.
    let mut surface = Surface::new(8, 8, Rgba8::opaque(0, 0, 0));
    let before = surface.clone();
    assert!(
        clone_line(
            &mut surface,
            None,
            &source,
            Point::new(0, 0),
            &settings,
            Point::new(-100, -100),
            Point::new(-50, -50)
        )
        .is_none()
    );
    assert_eq!(surface, before);

    // Empty surface or empty source: no-op, no panic.
    let mut empty = Surface::transparent(0, 0);
    assert!(
        clone_line(
            &mut empty,
            None,
            &source,
            Point::new(0, 0),
            &settings,
            Point::new(0, 0),
            Point::new(5, 5)
        )
        .is_none()
    );
    assert!(
        clone_line(
            &mut surface,
            None,
            &Surface::transparent(0, 0),
            Point::new(0, 0),
            &settings,
            Point::new(1, 1),
            Point::new(5, 5)
        )
        .is_none()
    );
}

// ---------------------------------------------------------------------------
// Tool metadata / editor integration / headless UI state
// ---------------------------------------------------------------------------

#[test]
fn clone_stamp_tool_metadata_is_stable() {
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert_eq!(Tool::COUNT, 33);
    assert!(Tool::ALL.contains(&Tool::CloneStamp));
    assert_eq!(Tool::CloneStamp.label(), "Clone Stamp");
    assert_eq!(Tool::CloneStamp.shortcut(), Some('l'));
    assert_eq!(Tool::from_shortcut('l'), Some(Tool::CloneStamp));
    assert_eq!(Tool::from_shortcut('L'), Some(Tool::CloneStamp));
    assert!(Tool::CloneStamp.is_paint());
    assert!(!Tool::CloneStamp.is_selection());
    assert!(!Tool::CloneStamp.is_shape());
    assert!(!Tool::CloneStamp.is_text());
    assert_eq!(
        serde_json::to_string(&Tool::CloneStamp).unwrap(),
        "\"clone_stamp\""
    );
    assert_eq!(
        serde_json::from_str::<Tool>("\"clone_stamp\"").unwrap(),
        Tool::CloneStamp
    );
    // Settings sanitizing caps the dab geometry.
    let extreme = brush_settings(f32::INFINITY, f32::NAN, 2.0, 0.0).sanitized();
    assert!(extreme.radius <= MAX_BRUSH_RADIUS);
    assert_eq!(extreme.hardness, 1.0);
    assert_eq!(extreme.opacity, 1.0);
    assert_eq!(extreme.spacing, 0.01);
}

#[test]
fn clone_on_a_document_layer_is_undoable_and_skips_empty_steps() {
    let mut doc = Document::new(14, 10);
    doc.active_layer_mut().surface = pattern_surface(14, 10, 5);
    let source = doc.active_layer().surface.clone();
    doc.add_layer("overlay");
    doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    doc.set_active_index(0);

    let mut history = History::new(4);
    let before = doc.snapshot();
    // A stamp entirely outside paints nothing -> the editor must not record an
    // undo step (simulated here by only recording when the dab is Some).
    let settings = brush_settings(2.0, 1.0, 1.0, 0.5);
    let mut applied = false;
    {
        let surface = &mut doc.active_layer_mut().surface;
        if let Some(_dirty) = clone_stamp(
            surface,
            None,
            &source,
            Point::new(0, 0),
            &settings,
            Point::new(-50, -50),
        ) {
            applied = true;
        }
    }
    assert!(!applied);
    assert_eq!(
        doc.snapshot().layers,
        before.layers,
        "no empty history step"
    );

    history.record(before.clone());
    {
        let surface = &mut doc.active_layer_mut().surface;
        let dirty = clone_stamp(
            surface,
            None,
            &source,
            Point::new(3, 2),
            &settings,
            Point::new(6, 5),
        );
        assert!(dirty.is_some());
    }
    assert_ne!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.layers()[1].surface, Surface::new(14, 10, Rgba8::BLUE));

    let previous = history.undo(&doc).expect("undo clone stamp");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn ui_clone_state_contract_is_mirrored() {
    // Headless mirror of the app helpers: offset = anchor - first destination,
    // source position of the first pixel equals the anchor, later destinations
    // reuse the same offset, and an unset anchor is not ready.
    let clone_stroke_offset =
        |anchor: Point, first: Point| Point::new(anchor.x - first.x, anchor.y - first.y);
    let clone_source_position = |destination: Point, offset: Point| {
        Point::new(destination.x + offset.x, destination.y + offset.y)
    };
    let clone_source_ready = |anchor: Option<Point>| anchor.is_some();

    assert!(!clone_source_ready(None));
    assert!(clone_source_ready(Some(Point::new(0, 0))));

    let anchor = Point::new(100, 50);
    let first = Point::new(70, 20);
    let offset = clone_stroke_offset(anchor, first);
    assert_eq!(offset, Point::new(30, 30));
    assert_eq!(clone_source_position(first, offset), anchor);
    // Consecutive destinations keep the same offset.
    for next in [Point::new(80, 25), Point::new(90, 30)] {
        assert_eq!(
            clone_source_position(next, offset),
            Point::new(next.x + 30, next.y + 30)
        );
    }

    // The core mapping agrees with the UI helper: stamping at `first` with
    // `offset` samples the anchor pixel.
    let mut source = Surface::new(120, 70, Rgba8::opaque(11, 22, 33));
    source.set(anchor, Rgba8::opaque(200, 100, 50));
    let mut surface = Surface::new(120, 70, Rgba8::opaque(0, 0, 0));
    let settings = brush_settings(0.5, 1.0, 1.0, 0.5);
    clone_stamp(&mut surface, None, &source, offset, &settings, first).expect("stamp paints");
    assert_eq!(
        surface.get(first),
        Some(Rgba8::opaque(200, 100, 50)),
        "the first stamped pixel must come from the anchor"
    );
}

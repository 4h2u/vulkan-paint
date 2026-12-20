//! Cross-crate QA for the Recolor tool (`task-203`, tool 16).
//!
//! Contract: a pixel matches when the largest per-channel distance over R, G, B
//! **and A** is `<= tolerance` (`0` = exact colour incl. alpha). Matching pixels
//! blend their RGB towards `color` by brush falloff × opacity × selection
//! coverage; **alpha is never changed**. The helpers return the dirty rectangle
//! of actually changed pixels; empty/clipped/zero-sized input yields `None`.

mod common;

use vpaint_core::{
    BlendMode, BrushSettings, EffectSpec, Point, Rect, Rgba8, Selection, Surface, Tool,
    recolor_line, recolor_matches, recolor_stamp,
};

fn hard(radius: f32) -> BrushSettings {
    BrushSettings {
        radius,
        hardness: 1.0,
        opacity: 1.0,
        spacing: 0.5,
        ..BrushSettings::default()
    }
}

fn soft(radius: f32, hardness: f32, opacity: f32) -> BrushSettings {
    BrushSettings {
        radius,
        hardness,
        opacity,
        spacing: 0.5,
        ..BrushSettings::default()
    }
}

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

/// Number of pixels differing from `before` inside `surface`.
fn changed_pixels(surface: &Surface, before: &Surface) -> Vec<Point> {
    let mut points = Vec::new();
    for y in 0..surface.height() as i32 {
        for x in 0..surface.width() as i32 {
            let point = Point::new(x, y);
            if surface.get(point) != before.get(point) {
                points.push(point);
            }
        }
    }
    points
}

// ---------------------------------------------------------------------------
// Tool metadata
// ---------------------------------------------------------------------------

#[test]
fn recolor_tool_metadata_contract() {
    assert_eq!(Tool::COUNT, 33);
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert!(Tool::ALL.contains(&Tool::Recolor));
    assert_eq!(Tool::Recolor.label(), "Recolor");
    assert_eq!(Tool::Recolor.shortcut(), Some('r'));
    assert_eq!(Tool::from_shortcut('r'), Some(Tool::Recolor));
    assert_eq!(Tool::from_shortcut('R'), Some(Tool::Recolor));
    assert!(Tool::Recolor.is_paint());
    assert!(!Tool::Recolor.is_selection());
    assert!(!Tool::Recolor.is_shape());
    assert!(!Tool::Recolor.is_text());
    assert_eq!(
        serde_json::to_string(&Tool::Recolor).unwrap(),
        "\"recolor\""
    );
    let back: Tool = serde_json::from_str("\"recolor\"").unwrap();
    assert_eq!(back, Tool::Recolor);
    // Group members share their key; unique tools stay unique.
    let mut shortcuts = std::collections::HashSet::new();
    for tool in Tool::ALL {
        let Some(key) = tool.shortcut() else { continue };
        if let Some(group) = tool.shortcut_group() {
            assert!(group.contains(&tool), "{tool:?} in its group");
            assert_eq!(Tool::from_shortcut(key), Some(group[0]));
            assert_eq!(
                Tool::from_shortcut(key.to_ascii_uppercase()),
                Some(group[0])
            );
        } else {
            assert!(shortcuts.insert(key), "duplicate shortcut {key:?}");
            assert_eq!(Tool::from_shortcut(key), Some(tool));
            assert_eq!(Tool::from_shortcut(key.to_ascii_uppercase()), Some(tool));
        }
    }
    let labels: std::collections::HashSet<&str> =
        Tool::ALL.iter().map(|tool| tool.label()).collect();
    assert_eq!(labels.len(), Tool::COUNT);
    assert_eq!(Tool::default(), Tool::Brush);
    // Unrelated catalogues are unaffected by the tool addition.
    assert_eq!(BlendMode::COUNT, 21);
        assert_eq!(EffectSpec::COUNT, 95);
}

// ---------------------------------------------------------------------------
// Match / tolerance
// ---------------------------------------------------------------------------

#[test]
fn recolor_matches_uses_max_channel_distance_over_rgba() {
    let target = pixel(10, 20, 30, 255);
    assert!(recolor_matches(target, target, 0));
    // Each channel participates: R, G, B and A.
    for delta in [1u8, 2, 5, 255] {
        assert!(recolor_matches(
            pixel(10 + delta.min(245), 20, 30, 255),
            target,
            delta
        ));
        assert!(recolor_matches(
            pixel(10, 20 + delta.min(235), 30, 255),
            target,
            delta
        ));
        assert!(recolor_matches(
            pixel(10, 20, 30 + delta.min(225), 255),
            target,
            delta
        ));
    }
    assert!(recolor_matches(pixel(10, 20, 30, 255), target, 0));
    assert!(recolor_matches(
        pixel(10, 20, 30, 250),
        pixel(10, 20, 30, 255),
        5
    ));
    assert!(!recolor_matches(pixel(10, 20, 30, 254), target, 0));
    assert!(!recolor_matches(
        pixel(10, 20, 30, 249),
        pixel(10, 20, 30, 255),
        5
    ));
    // The largest difference decides, not the sum.
    assert!(!recolor_matches(
        pixel(10, 20, 60, 255),
        pixel(10, 20, 30, 255),
        10
    ));
    assert!(recolor_matches(
        pixel(10, 20, 40, 255),
        pixel(10, 20, 30, 255),
        10
    ));
    assert!(recolor_matches(
        pixel(10, 20, 40, 255),
        pixel(10, 20, 30, 255),
        10
    ));
    // Tolerance 0 is exact on all four channels.
    assert!(!recolor_matches(pixel(10, 20, 31, 255), target, 0));
    assert!(!recolor_matches(pixel(10, 20, 30, 254), target, 0));
    // Symmetry and full-tolerance acceptance.
    assert_eq!(
        recolor_matches(pixel(1, 2, 3, 4), pixel(200, 100, 50, 0), 0),
        recolor_matches(pixel(200, 100, 50, 0), pixel(1, 2, 3, 4), 0)
    );
    assert!(recolor_matches(
        pixel(0, 0, 0, 0),
        pixel(255, 255, 255, 255),
        255
    ));
}

// ---------------------------------------------------------------------------
// Stamp: pixels / alpha / dirty rect
// ---------------------------------------------------------------------------

#[test]
fn recolor_stamp_replaces_matching_pixels_and_never_touches_alpha() {
    let mut surface = Surface::new(5, 5, pixel(10, 20, 30, 255));
    surface.set(Point::new(0, 0), pixel(10, 20, 30, 128));
    let before = surface.clone();
    let dirty = recolor_stamp(
        &mut surface,
        None,
        pixel(10, 20, 30, 255),
        pixel(200, 100, 50, 255),
        0,
        &hard(1.0),
        Point::new(2, 2),
    )
    .expect("recolor dab");
    assert!(dirty.contains(Point::new(2, 2)));
    assert_eq!(
        surface.get(Point::new(2, 2)),
        Some(pixel(200, 100, 50, 255))
    );
    // Alpha-128 pixel does not match the tolerance-0 opaque target.
    assert_eq!(surface.get(Point::new(0, 0)), Some(pixel(10, 20, 30, 128)));
    // Outside the dirty rect nothing changed; all changed pixels are inside it.
    let changed = changed_pixels(&surface, &before);
    assert!(!changed.is_empty());
    for point in &changed {
        assert!(
            dirty.contains(*point),
            "{point:?} changed outside {dirty:?}"
        );
        assert_eq!(
            surface.get(*point).unwrap().a,
            before.get(*point).unwrap().a,
            "alpha changed at {point:?}"
        );
    }
    // The result never feeds back: recolored pixels are not matched against the
    // new colour (one dab only touches the target colour).
    assert_eq!(surface.get(Point::new(2, 2)).unwrap().r, 200);
    assert_eq!(surface.get(Point::new(3, 2)).unwrap().r, 200);
}

#[test]
fn tolerance_zero_matches_only_exact_pixels_and_dirty_rect_is_exact() {
    let mut surface = Surface::new(3, 1, pixel(10, 20, 30, 255));
    surface.set(Point::new(1, 0), pixel(10, 20, 31, 255)); // RGB +1
    surface.set(Point::new(2, 0), pixel(10, 20, 30, 254)); // alpha -1
    let dirty = recolor_stamp(
        &mut surface,
        None,
        pixel(10, 20, 30, 255),
        pixel(255, 0, 0, 255),
        0,
        &hard(0.4),
        Point::new(0, 0),
    );
    assert_eq!(dirty, Some(Rect::new(0, 0, 1, 1)));
    assert_eq!(surface.get(Point::new(0, 0)).unwrap().r, 255);
    assert_eq!(surface.get(Point::new(1, 0)).unwrap().r, 10);
    assert_eq!(surface.get(Point::new(2, 0)).unwrap().r, 10);

    // Tolerance 2 pulls in the +1 RGB and alpha neighbours.
    let mut surface = Surface::new(3, 1, pixel(10, 20, 30, 255));
    surface.set(Point::new(1, 0), pixel(10, 20, 31, 255));
    surface.set(Point::new(2, 0), pixel(10, 20, 30, 253));
    let dirty = recolor_stamp(
        &mut surface,
        None,
        pixel(10, 20, 30, 255),
        pixel(255, 0, 0, 255),
        2,
        &hard(2.0),
        Point::new(1, 0),
    )
    .expect("tolerance dab");
    assert!(dirty.contains(Point::new(0, 0)));
    assert!(dirty.contains(Point::new(1, 0)));
    assert!(dirty.contains(Point::new(2, 0)));
    assert_eq!(surface.get(Point::new(1, 0)).unwrap().r, 255);
    // Alpha stays untouched even though it participated in the match.
    assert_eq!(surface.get(Point::new(2, 0)).unwrap().a, 253);

    // No matching pixels -> None and no changes.
    let mut surface = Surface::new(2, 2, pixel(0, 0, 0, 255));
    let before = surface.clone();
    assert!(
        recolor_stamp(
            &mut surface,
            None,
            pixel(10, 20, 30, 255),
            pixel(255, 0, 0, 255),
            0,
            &hard(3.0),
            Point::new(0, 0)
        )
        .is_none()
    );
    assert_eq!(surface, before);
}

#[test]
fn selection_coverage_and_soft_falloff_scale_the_rgb_lerp() {
    // Rect selection: only the covered half is recolored.
    let mut surface = Surface::new(8, 8, pixel(10, 20, 30, 255));
    let selection = Selection::rectangle(8, 8, Rect::new(0, 0, 4, 8));
    let dirty = recolor_stamp(
        &mut surface,
        Some(&selection),
        pixel(10, 20, 30, 255),
        pixel(255, 0, 0, 255),
        0,
        &hard(4.0),
        Point::new(4, 4),
    )
    .expect("selected dab");
    assert!(dirty.contains(Point::new(3, 4)));
    assert_eq!(surface.get(Point::new(3, 4)).unwrap().r, 255);
    assert_eq!(surface.get(Point::new(5, 4)), Some(pixel(10, 20, 30, 255)));

    // Fractional coverage (128/255) halves the interpolation.
    let mut surface = Surface::new(2, 2, pixel(0, 0, 0, 255));
    let mut mask = Selection::empty(2, 2);
    mask.set_coverage(Point::new(1, 1), 128);
    recolor_stamp(
        &mut surface,
        Some(&mask),
        pixel(0, 0, 0, 255),
        pixel(255, 255, 255, 255),
        0,
        &hard(4.0),
        Point::new(1, 1),
    );
    let value = surface.get(Point::new(1, 1)).unwrap().r;
    assert!((127..=128).contains(&value), "half coverage {value}");

    // Soft brush: centre full, edge partial, alpha unchanged.
    let mut surface = Surface::new(9, 9, pixel(10, 20, 30, 200));
    recolor_stamp(
        &mut surface,
        None,
        pixel(10, 20, 30, 200),
        pixel(200, 100, 50, 255),
        0,
        &soft(3.0, 0.0, 1.0),
        Point::new(4, 4),
    );
    let centre = surface.get(Point::new(4, 4)).unwrap();
    let edge = surface.get(Point::new(6, 4)).unwrap();
    assert_eq!(centre.r, 200);
    assert!(edge.r > 10 && edge.r < 200, "soft edge {edge:?}");
    assert_eq!(edge.a, 200);

    // Opacity 0.5 halves the lerp; opacity 0 is a no-op (None).
    let mut surface = Surface::new(3, 3, pixel(0, 0, 0, 255));
    recolor_stamp(
        &mut surface,
        None,
        pixel(0, 0, 0, 255),
        pixel(200, 0, 0, 255),
        0,
        &{
            let mut settings = hard(4.0);
            settings.opacity = 0.5;
            settings
        },
        Point::new(1, 1),
    );
    let value = surface.get(Point::new(1, 1)).unwrap().r;
    assert!((99..=101).contains(&value), "half opacity {value}");
    let mut surface = Surface::new(3, 3, pixel(0, 0, 0, 255));
    let before = surface.clone();
    assert!(
        recolor_stamp(
            &mut surface,
            None,
            pixel(0, 0, 0, 255),
            pixel(200, 0, 0, 255),
            0,
            &soft(4.0, 1.0, 0.0),
            Point::new(1, 1)
        )
        .is_none()
    );
    assert_eq!(surface, before);
}

// ---------------------------------------------------------------------------
// Line / limits
// ---------------------------------------------------------------------------

#[test]
fn recolor_line_stamps_endpoints_continuously_and_skips_non_matching_pixels() {
    let mut surface = Surface::new(10, 1, pixel(10, 20, 30, 255));
    surface.set(Point::new(5, 0), pixel(200, 200, 200, 255));
    let dirty = recolor_line(
        &mut surface,
        None,
        pixel(10, 20, 30, 255),
        pixel(255, 0, 0, 255),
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
    assert_eq!(
        surface.get(Point::new(5, 0)),
        Some(pixel(200, 200, 200, 255)),
        "non-matching separator stays"
    );
    // Thick line covers a band vertically.
    let mut surface = Surface::new(7, 7, pixel(0, 0, 0, 255));
    recolor_line(
        &mut surface,
        None,
        pixel(0, 0, 0, 255),
        pixel(255, 255, 255, 255),
        0,
        &hard(2.0),
        Point::new(1, 3),
        Point::new(5, 3),
    )
    .expect("thick line");
    assert_eq!(surface.get(Point::new(3, 1)).unwrap().r, 255);
    assert_eq!(surface.get(Point::new(3, 5)).unwrap().r, 255);
    assert_eq!(surface.get(Point::new(3, 0)).unwrap().r, 0);
}

#[test]
fn degenerate_and_clipped_inputs_return_none_without_panicking() {
    // Empty surfaces (all variants).
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let mut surface = Surface::transparent(width, height);
        assert!(
            recolor_stamp(
                &mut surface,
                None,
                pixel(0, 0, 0, 255),
                pixel(255, 0, 0, 255),
                0,
                &hard(1.0),
                Point::new(0, 0)
            )
            .is_none()
        );
        assert!(
            recolor_line(
                &mut surface,
                None,
                pixel(0, 0, 0, 255),
                pixel(255, 0, 0, 255),
                0,
                &hard(1.0),
                Point::new(0, 0),
                Point::new(5, 5)
            )
            .is_none()
        );
    }
    // Dab fully outside the surface clips away.
    let mut surface = Surface::new(2, 2, pixel(10, 20, 30, 255));
    let before = surface.clone();
    assert!(
        recolor_stamp(
            &mut surface,
            None,
            pixel(10, 20, 30, 255),
            pixel(255, 0, 0, 255),
            0,
            &hard(0.4),
            Point::new(50, 50)
        )
        .is_none()
    );
    assert_eq!(surface, before);
    // Dab at the corner clips to the surface bounds (no out-of-bounds writes).
    let dirty = recolor_stamp(
        &mut surface,
        None,
        pixel(10, 20, 30, 255),
        pixel(255, 0, 0, 255),
        0,
        &hard(2.0),
        Point::new(0, 0),
    )
    .expect("corner dab");
    assert!(dirty.x >= 0 && dirty.y >= 0);
    assert!(dirty.right() <= 2 && dirty.bottom() <= 2);
    // from == to stamps exactly once.
    let mut surface = Surface::new(3, 3, pixel(10, 20, 30, 255));
    let dirty = recolor_line(
        &mut surface,
        None,
        pixel(10, 20, 30, 255),
        pixel(255, 0, 0, 255),
        0,
        &hard(0.4),
        Point::new(1, 1),
        Point::new(1, 1),
    );
    assert_eq!(dirty, Some(Rect::new(1, 1, 1, 1)));
}

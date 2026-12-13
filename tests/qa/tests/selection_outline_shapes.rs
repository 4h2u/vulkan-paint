//! QA for the selection outline across shape tools (`task-274/275/276`).
//!
//! Every shape (rectangle, ellipse, lasso polygon, magic wand) is backed by a
//! coverage mask; `Selection::boundary_segments(threshold)` must return the
//! true boundary of that mask (selected := `coverage > 0 && coverage >=
//! threshold`) and stay inside the shape's bounding box. The app maps the
//! segments with `SELECTION_OUTLINE_THRESHOLD = 128` to screen coordinates; the
//! headless mirror checks the transformed segments.

mod common;

use std::collections::HashSet;

use vpaint_core::{MagicWandOptions, Point, Rect, Rgba8, Selection, Surface, magic_wand};

const OUTLINE_THRESHOLD: u8 = 128;

/// Independent boundary-edge count of the documented rule.
fn reference_boundary_count(selection: &Selection, threshold: u8) -> usize {
    let (width, height) = (selection.width() as i32, selection.height() as i32);
    let selected = |x: i32, y: i32| -> bool {
        if x < 0 || y < 0 || x >= width || y >= height {
            return false;
        }
        let coverage = selection.coverage(Point::new(x, y));
        coverage > 0 && coverage >= threshold
    };
    let mut count = 0;
    for y in 0..height {
        for x in 0..width {
            if !selected(x, y) {
                continue;
            }
            count += usize::from(!selected(x, y - 1));
            count += usize::from(!selected(x, y + 1));
            count += usize::from(!selected(x - 1, y));
            count += usize::from(!selected(x + 1, y));
        }
    }
    count
}

fn bounding_box(selection: &Selection) -> Option<(i32, i32, i32, i32)> {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..selection.height() as i32 {
        for x in 0..selection.width() as i32 {
            if selection.coverage(Point::new(x, y)) > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    (min_x <= max_x).then_some((min_x, min_y, max_x, max_y))
}

fn selected(selection: &Selection, x: i32, y: i32, threshold: u8) -> bool {
    if x < 0 || y < 0 || x >= selection.width() as i32 || y >= selection.height() as i32 {
        return false;
    }
    let coverage = selection.coverage(Point::new(x, y));
    coverage > 0 && coverage >= threshold
}

/// Validates each segment is a unit edge separating exactly one selected pixel
/// from an unselected neighbour/outside, is unique, and stays inside the bbox.
fn assert_outline(selection: &Selection, expected_count: Option<usize>, context: &str) {
    for threshold in [1u8, OUTLINE_THRESHOLD, 255] {
        let segments = selection.boundary_segments(threshold);
        assert_eq!(
            segments.len(),
            reference_boundary_count(selection, threshold),
            "{context}: threshold {threshold} count"
        );
        if let Some(expected) = expected_count {
            assert_eq!(segments.len(), expected, "{context}: count");
        }
        let mut keys = HashSet::new();
        for [a, b] in &segments {
            assert!(
                (a.y == b.y && (a.x - b.x).abs() == 1) || (a.x == b.x && (a.y - b.y).abs() == 1),
                "{context}: not a unit edge {a:?}..{b:?}"
            );
            assert!(
                keys.insert(((a.x, a.y), (b.x, b.y))),
                "{context}: duplicate edge"
            );
            // The edge must separate a selected pixel from an unselected side.
            let (horizontal, constant, from, to) = if a.y == b.y {
                (true, a.y, a.x.min(b.x), a.x.max(b.x))
            } else {
                (false, a.x, a.y.min(b.y), a.y.max(b.y))
            };
            let (selected_above, selected_below) = if horizontal {
                (
                    selected(selection, from, constant - 1, threshold),
                    selected(selection, from, constant, threshold),
                )
            } else {
                (
                    selected(selection, constant - 1, from, threshold),
                    selected(selection, constant, from, threshold),
                )
            };
            assert_ne!(
                selected_above, selected_below,
                "{context}: edge {a:?}..{b:?} does not separate selected/unselected"
            );
            let _ = to;
        }
        if let Some((min_x, min_y, max_x, max_y)) = bounding_box(selection) {
            for segment in &segments {
                for point in segment {
                    assert!(
                        (min_x..=max_x + 1).contains(&point.x)
                            && (min_y..=max_y + 1).contains(&point.y),
                        "{context}: segment {segment:?} outside bbox ({min_x},{min_y})..({max_x},{max_y})"
                    );
                }
            }
        }
    }
}

#[test]
fn rectangle_shape_outline_matches_its_bounding_box() {
    // 4x3 rectangle at (2,2) inside a 10x8 mask.
    let selection = Selection::rectangle(10, 8, Rect::new(2, 2, 4, 3));
    assert_eq!(bounding_box(&selection), Some((2, 2, 5, 4)));
    assert_outline(&selection, Some(2 * (4 + 3)), "rectangle");
    // 1x1 selection: four sides on the pixel corners.
    let single = Selection::rectangle(5, 5, Rect::new(1, 1, 1, 1));
    assert_outline(&single, Some(4), "single");
    let segments = single.boundary_segments(OUTLINE_THRESHOLD);
    assert_eq!(
        segments,
        vec![
            [Point::new(1, 1), Point::new(2, 1)],
            [Point::new(1, 2), Point::new(2, 2)],
            [Point::new(1, 1), Point::new(1, 2)],
            [Point::new(2, 1), Point::new(2, 2)],
        ]
    );
}

#[test]
fn ellipse_shape_outline_stays_inside_the_bounding_box() {
    // Ellipse in a 20x14 mask with a 10x8 bounding box.
    let selection = Selection::ellipse(20, 14, Rect::new(4, 3, 10, 8));
    let bbox = bounding_box(&selection).expect("ellipse has pixels");
    assert_outline(&selection, None, "ellipse");
    // The rasterised ellipse never leaves its bounding box; its perimeter has no
    // interior edges (each boundary edge appears once).
    assert!(bbox.0 >= 4 && bbox.1 >= 3 && bbox.2 <= 13 && bbox.3 <= 10);
    // Corners of the bounding box are not selected by an inscribed ellipse.
    assert_eq!(selection.coverage(Point::new(4, 3)), 0);
    assert_eq!(selection.coverage(Point::new(13, 10)), 0);
    // Thresholds are monotonic: lower threshold selects more (antialiased) pixels.
    let count_1 = selection.boundary_segments(1).len();
    let count_128 = selection.boundary_segments(OUTLINE_THRESHOLD).len();
    let count_255 = selection.boundary_segments(255).len();
    assert!(count_1 >= count_128 && count_128 >= count_255);
    // Empty/zero-size ellipses produce no segments.
    assert!(
        Selection::ellipse(0, 0, Rect::new(0, 0, 4, 4))
            .boundary_segments(OUTLINE_THRESHOLD)
            .is_empty()
    );
    assert!(
        Selection::ellipse(4, 4, Rect::new(10, 10, 3, 3))
            .boundary_segments(OUTLINE_THRESHOLD)
            .is_empty()
    );
}

#[test]
fn lasso_polygon_and_magic_wand_outlines_are_true_boundaries() {
    // Lasso: rasterise a triangle polygon into coverage manually.
    let (width, height) = (12u32, 10u32);
    let polygon = [(2, 2), (9, 2), (5, 8)];
    let mut lasso = Selection::empty(width, height);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            // Crossing-number point-in-polygon on the triangle.
            let mut inside = false;
            let mut j = polygon.len() - 1;
            for i in 0..polygon.len() {
                let (xi, yi) = (polygon[i].0 as f32, polygon[i].1 as f32);
                let (xj, yj) = (polygon[j].0 as f32, polygon[j].1 as f32);
                if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                    inside = !inside;
                }
                j = i;
            }
            if inside {
                assert!(lasso.set_coverage(Point::new(x, y), 255));
            }
        }
    }
    assert!(lasso.boundary_segments(OUTLINE_THRESHOLD).len() > 4);
    assert_outline(&lasso, None, "lasso");
    // Magic wand on a white rectangle over a black 8x6 surface: the wand selects
    // exactly the white rectangle; its outline is the rectangle perimeter.
    let mut surface = Surface::new(8, 6, Rgba8::BLACK);
    for y in 1..4 {
        for x in 2..6 {
            surface.set(Point::new(x, y), Rgba8::WHITE);
        }
    }
    for options in MagicWandOptions::ALL {
        let wand = magic_wand(&surface, Point::new(3, 2), 0, options);
        assert_eq!(wand.boundary_segments(OUTLINE_THRESHOLD).len(), 2 * (4 + 3));
        assert_outline(&wand, Some(2 * (4 + 3)), "magic wand");
        // Wand on an empty/zero surface is empty, never panics.
        assert!(
            magic_wand(&Surface::transparent(0, 0), Point::new(0, 0), 0, options)
                .boundary_segments(OUTLINE_THRESHOLD)
                .is_empty()
        );
    }
}

#[test]
fn screen_outline_helper_maps_true_boundary_segments() {
    // Mirror of `selection_outline_screen` with an offset/scale camera mapping.
    fn outline_screen(
        selection: &Selection,
        to_screen: impl Fn(Point) -> (f32, f32),
    ) -> Vec<[(f32, f32); 2]> {
        selection
            .boundary_segments(OUTLINE_THRESHOLD)
            .into_iter()
            .map(|[start, end]| [to_screen(start), to_screen(end)])
            .collect()
    }
    let selection = Selection::rectangle(10, 8, Rect::new(2, 2, 3, 2));
    let mapped = outline_screen(&selection, |point| {
        (point.x as f32 * 2.0 + 10.0, point.y as f32 * 2.0 + 20.0)
    });
    assert_eq!(
        mapped.len(),
        selection.boundary_segments(OUTLINE_THRESHOLD).len()
    );
    assert_eq!(mapped.len(), 10);
    for [start, end] in &mapped {
        // Unit edges scale to length 2, axis-aligned, shifted into screen space.
        assert!(
            (start.0 == end.0 && (start.1 - end.1).abs() == 2.0)
                || (start.1 == end.1 && (start.0 - end.0).abs() == 2.0)
        );
        assert!(start.0 >= 10.0 && start.1 >= 20.0 && end.0 >= 10.0 && end.1 >= 20.0);
    }
    // Threshold 128 is the app's outline threshold (half coverage); a 127
    // coverage pixel is not outlined, 128 is.
    let mut mask = Selection::empty(4, 1);
    assert!(mask.set_coverage(Point::new(0, 0), 127));
    assert!(mask.set_coverage(Point::new(1, 0), 128));
    assert!(mask.set_coverage(Point::new(2, 0), 255));
    let outline = outline_screen(&mask, |point| (point.x as f32, point.y as f32));
    assert_eq!(outline.len(), 6, "128 and 255 form a domino, 127 excluded");
}

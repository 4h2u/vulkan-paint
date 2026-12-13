//! Regression tests for `Selection::boundary_segments(threshold)` (`task-274`).
//!
//! Selected := `coverage > 0 && coverage >= threshold`. For every selected pixel
//! each of its four sides is emitted iff the neighbour is missing (outside the
//! mask) or not selected, so interior edges between two selected pixels are
//! omitted. Coordinates are pixel corners `0..=width`/`0..=height` and every
//! segment is a unit edge; the order is deterministic (row-major, then
//! top/bottom/left/right).

mod common;

use std::collections::HashSet;

use vpaint_core::{Point, Selection};

fn pixel_selection(width: u32, height: u32, selected: &[(u32, u32)]) -> Selection {
    let mut selection = Selection::empty(width, height);
    for &(x, y) in selected {
        assert!(selection.set_coverage(Point::new(x as i32, y as i32), 255));
    }
    selection
}

fn rectangle(width: u32, height: u32, x0: u32, y0: u32, w: u32, h: u32) -> Selection {
    let mut selection = Selection::empty(width, height);
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            assert!(selection.set_coverage(Point::new(x as i32, y as i32), 255));
        }
    }
    selection
}

fn row(coverages: &[u8]) -> Selection {
    let mut selection = Selection::empty(coverages.len() as u32, 1);
    for (x, &coverage) in coverages.iter().enumerate() {
        assert!(selection.set_coverage(Point::new(x as i32, 0), coverage));
    }
    selection
}

fn segment_key(segment: &[Point; 2]) -> ((i32, i32), (i32, i32)) {
    ((segment[0].x, segment[0].y), (segment[1].x, segment[1].y))
}

#[test]
fn reference_edge_counts() {
    // 3x2 rectangle inside a 6x5 mask: perimeter 10.
    let rect = rectangle(6, 5, 1, 1, 3, 2);
    assert_eq!(rect.boundary_segments(128).len(), 10);
    assert_eq!(rect.boundary_segments(1).len(), 10);
    // 2x1 domino: perimeter 6.
    let domino = rectangle(4, 3, 1, 1, 2, 1);
    assert_eq!(domino.boundary_segments(128).len(), 6);
    // Full 4x3 mask: perimeter 14.
    assert_eq!(Selection::full(4, 3).boundary_segments(128).len(), 14);
    // Single pixel: 4 sides.
    assert_eq!(
        pixel_selection(3, 3, &[(1, 1)])
            .boundary_segments(255)
            .len(),
        4
    );
    // Full 2x2 block: 8.
    assert_eq!(Selection::full(2, 2).boundary_segments(128).len(), 8);
    // Full 4x4 (magic-wand-like rectangle): 16.
    assert_eq!(Selection::full(4, 4).boundary_segments(128).len(), 16);
    // Rectangle touching the mask border omits no outer sides (still perimeter).
    let border = rectangle(4, 3, 0, 0, 4, 3);
    assert_eq!(border.boundary_segments(128).len(), 14);
}

#[test]
fn threshold_semantics_and_row_references() {
    let selection = row(&[255, 128, 64, 0]);
    // Selected first three pixels at threshold 0 -> outer perimeter 8.
    assert_eq!(selection.boundary_segments(0).len(), 8);
    // >=128 selects the first two -> 6.
    assert_eq!(selection.boundary_segments(128).len(), 6);
    // >=129 selects only 255 -> 4.
    assert_eq!(selection.boundary_segments(129).len(), 4);
    assert_eq!(selection.boundary_segments(255).len(), 4);
    // threshold 0 excludes coverage == 0 (not "select everything").
    assert!(row(&[0, 0, 0]).boundary_segments(0).is_empty());
    // coverage == threshold is selected; one above is not.
    let single = row(&[1]);
    assert_eq!(single.boundary_segments(0).len(), 4);
    assert_eq!(single.boundary_segments(1).len(), 4);
    assert!(single.boundary_segments(2).is_empty());
    let mid = row(&[128]);
    assert_eq!(mid.boundary_segments(128).len(), 4);
    assert!(mid.boundary_segments(129).is_empty());
}

#[test]
fn empty_and_zero_sized_masks_are_safe() {
    let empty = Selection::empty(6, 5);
    for threshold in [0u8, 1, 128, 255] {
        assert!(
            empty.boundary_segments(threshold).is_empty(),
            "empty mask threshold {threshold}"
        );
    }
    let all_zero = row(&[0, 0, 0, 0]);
    assert!(all_zero.boundary_segments(0).is_empty());
    for (width, height) in [(0u32, 0u32), (0, 5), (5, 0)] {
        let zero = Selection::empty(width, height);
        assert!(zero.boundary_segments(0).is_empty());
        assert!(zero.boundary_segments(255).is_empty());
    }
    // Calling twice stays empty/deterministic (no panic).
    assert_eq!(empty.boundary_segments(128), empty.boundary_segments(128));
}

#[test]
fn interior_edges_are_omitted_and_every_edge_is_unique() {
    // Full 5x4 block: only the outer perimeter (2*(5+4) = 18), no interior lines.
    let block = Selection::full(5, 4);
    let segments = block.boundary_segments(128);
    assert_eq!(segments.len(), 18);
    for segment in &segments {
        let ((x0, y0), (x1, y1)) = segment_key(segment);
        let horizontal = y0 == y1 && (x1 - x0).abs() == 1;
        let vertical = x0 == x1 && (y1 - y0).abs() == 1;
        assert!(horizontal || vertical, "not a unit edge: {segment:?}");
        assert!((0..=5).contains(&x0) && (0..=5).contains(&x1));
        assert!((0..=4).contains(&y0) && (0..=4).contains(&y1));
    }
    let unique: HashSet<_> = segments.iter().map(segment_key).collect();
    assert_eq!(
        unique.len(),
        segments.len(),
        "each edge emitted exactly once"
    );
    // An interior edge (between two selected pixels) is absent: e.g. the
    // vertical edge x=2 from y=1..2 inside the block.
    assert!(!unique.contains(&((2, 1), (2, 2))));
    // A fully selected row has no vertical interior edges between neighbours.
    let band = rectangle(6, 1, 1, 0, 4, 1);
    let band_segments = band.boundary_segments(1);
    assert_eq!(band_segments.len(), 10);
    let band_keys: HashSet<_> = band_segments.iter().map(segment_key).collect();
    for x in 1..4 {
        assert!(!band_keys.contains(&((x + 1, 0), (x + 1, 1))));
    }
}

#[test]
fn segment_order_is_deterministic_row_major() {
    // Two disjoint pixels: first the left one (row-major), each top/bottom/left/right.
    let mut selection = Selection::empty(4, 2);
    assert!(selection.set_coverage(Point::new(1, 0), 255));
    assert!(selection.set_coverage(Point::new(3, 0), 255));
    let first = selection.boundary_segments(128);
    let second = selection.boundary_segments(128);
    assert_eq!(first, second, "deterministic order");
    assert_eq!(first.len(), 8);
    // Top edges of the two pixels are the first segments of their groups, in
    // row-major (x=1 before x=3), then bottom, left, right.
    assert_eq!(segment_key(&first[0]), ((1, 0), (2, 0)));
    assert_eq!(segment_key(&first[1]), ((1, 1), (2, 1)));
    assert_eq!(segment_key(&first[2]), ((1, 0), (1, 1)));
    assert_eq!(segment_key(&first[3]), ((2, 0), (2, 1)));
    assert_eq!(segment_key(&first[4]), ((3, 0), (4, 0)));
    assert_eq!(segment_key(&first[5]), ((3, 1), (4, 1)));
    assert_eq!(segment_key(&first[6]), ((3, 0), (3, 1)));
    assert_eq!(segment_key(&first[7]), ((4, 0), (4, 1)));
}

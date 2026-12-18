//! Cross-crate tests: selection masks, brush stamping and selection-aware fill.

mod common;

use common::assert_close;
use vpaint_core::brush::{BrushKind, paint_line, stamp};
use vpaint_core::{BrushSettings, Document, Point, Rect, Rgba8, Selection, Surface, Tool};

fn hard_brush(radius: f32) -> BrushSettings {
    BrushSettings {
        radius,
        hardness: 1.0,
        opacity: 1.0,
        spacing: 0.5,
        ..BrushSettings::default()
    }
}

// ---------------------------------------------------------------------------
// Selection masks
// ---------------------------------------------------------------------------

#[test]
fn rectangle_selection_covers_exactly_its_rect() {
    let sel = Selection::rectangle(10, 10, Rect::new(2, 2, 4, 3));
    assert_eq!(sel.coverage(Point::new(2, 2)), 255);
    assert_eq!(sel.coverage(Point::new(5, 4)), 255);
    assert_eq!(sel.coverage(Point::new(6, 2)), 0);
    assert_eq!(sel.coverage(Point::new(2, 5)), 0);
    assert_eq!(
        sel.coverage(Point::new(-1, 2)),
        0,
        "outside the mask is 0 coverage"
    );
    assert_eq!(sel.coverage(Point::new(100, 100)), 0);
    assert_eq!(sel.bounds(), Some(Rect::new(2, 2, 4, 3)));
    assert!(!sel.is_empty());
}

#[test]
fn empty_and_full_selection_masks() {
    let empty = Selection::empty(4, 3);
    assert!(empty.is_empty());
    assert_eq!(empty.bounds(), None);
    assert_eq!(empty.coverage(Point::new(0, 0)), 0);

    let full = Selection::full(4, 3);
    assert!(!full.is_empty());
    assert_eq!(full.coverage(Point::new(3, 2)), 255);
    assert_eq!(full.bounds(), Some(Rect::new(0, 0, 4, 3)));
}

#[test]
fn selection_union_and_clear() {
    let mut sel = Selection::rectangle(10, 10, Rect::new(0, 0, 2, 2));
    sel.add_rect(Rect::new(6, 6, 2, 2));
    assert_eq!(sel.coverage(Point::new(1, 1)), 255);
    assert_eq!(sel.coverage(Point::new(6, 6)), 255);
    assert_eq!(
        sel.coverage(Point::new(3, 3)),
        0,
        "gap between the two rects stays empty"
    );
    assert_eq!(sel.bounds(), Some(Rect::new(0, 0, 8, 8)));

    sel.clear();
    assert!(sel.is_empty());
    assert_eq!(sel.bounds(), None);
}

#[test]
fn selection_from_mask_validates_length() {
    assert!(Selection::from_mask(2, 2, vec![0u8; 4]).is_some());
    assert!(Selection::from_mask(2, 2, vec![0u8; 3]).is_none());
    let sel = Selection::from_mask(2, 2, vec![0, 255, 255, 0]).unwrap();
    assert_eq!(sel.coverage(Point::new(1, 0)), 255);
    assert_eq!(sel.coverage(Point::new(0, 0)), 0);
}

#[test]
fn ellipse_selection_has_soft_edge_and_empty_corners() {
    let sel = Selection::ellipse(10, 10, Rect::new(0, 0, 10, 10));
    assert_eq!(
        sel.coverage(Point::new(5, 5)),
        255,
        "centre is fully selected"
    );
    assert_eq!(
        sel.coverage(Point::new(0, 0)),
        0,
        "corner outside the ellipse"
    );
    assert_eq!(
        sel.coverage(Point::new(9, 9)),
        0,
        "corner outside the ellipse"
    );
    // Anti-aliased edge: at least one mask cell must be partially covered.
    assert!(
        sel.mask().iter().any(|&v| v > 0 && v < 255),
        "ellipse must be anti-aliased"
    );
    // Bounding box spans the full requested rect.
    assert_eq!(sel.bounds(), Some(Rect::new(0, 0, 10, 10)));
}

// ---------------------------------------------------------------------------
// Brush engine
// ---------------------------------------------------------------------------

#[test]
fn paint_line_is_continuous_horizontal() {
    let mut surface = Surface::transparent(20, 20);
    paint_line(
        &mut surface,
        None,
        Rgba8::WHITE,
        &hard_brush(1.0),
        BrushKind::Paint,
        Point::new(2, 8),
        Point::new(17, 8),
    );
    for x in 2..=17 {
        assert_eq!(
            surface.get(Point::new(x, 8)),
            Some(Rgba8::WHITE),
            "gap in painted line at x={x}"
        );
    }
    assert_eq!(surface.get(Point::new(0, 8)), Some(Rgba8::TRANSPARENT));
    assert_eq!(surface.get(Point::new(19, 8)), Some(Rgba8::TRANSPARENT));
}

#[test]
fn paint_line_is_continuous_diagonal() {
    let mut surface = Surface::transparent(16, 16);
    paint_line(
        &mut surface,
        None,
        Rgba8::WHITE,
        &hard_brush(1.0),
        BrushKind::Paint,
        Point::new(0, 0),
        Point::new(15, 15),
    );
    for i in 0..=15 {
        assert_eq!(
            surface.get(Point::new(i, i)),
            Some(Rgba8::WHITE),
            "diagonal gap at {i},{i}"
        );
    }
}

#[test]
fn paint_line_respects_selection_mask() {
    let mut surface = Surface::transparent(10, 10);
    let selection = Selection::rectangle(10, 10, Rect::new(0, 0, 4, 10));
    paint_line(
        &mut surface,
        Some(&selection),
        Rgba8::WHITE,
        &hard_brush(1.0),
        BrushKind::Paint,
        Point::new(0, 5),
        Point::new(9, 5),
    );
    for x in 0..4 {
        assert_eq!(
            surface.get(Point::new(x, 5)),
            Some(Rgba8::WHITE),
            "inside-selection pixel x={x} must be painted"
        );
    }
    for x in 4..10 {
        assert_eq!(
            surface.get(Point::new(x, 5)),
            Some(Rgba8::TRANSPARENT),
            "outside-selection pixel x={x} must stay untouched"
        );
    }
}

#[test]
fn brush_opacity_sets_partial_alpha() {
    let mut surface = Surface::transparent(11, 11);
    let settings = BrushSettings {
        radius: 2.0,
        hardness: 1.0,
        opacity: 0.5,
        spacing: 0.5,
        ..BrushSettings::default()
    };
    stamp(
        &mut surface,
        None,
        Rgba8::WHITE,
        &settings,
        BrushKind::Paint,
        Point::new(5, 5),
    );
    let center = surface.get(Point::new(5, 5)).expect("painted pixel");
    assert_close(center.a, 127.5, 2.0, "50% opacity alpha");
    assert_eq!((center.r, center.g, center.b), (255, 255, 255));
}

#[test]
fn eraser_reduces_alpha_to_zero_at_centre() {
    let mut surface = Surface::new(9, 9, Rgba8::WHITE);
    stamp(
        &mut surface,
        None,
        Rgba8::WHITE,
        &hard_brush(2.0),
        BrushKind::Erase,
        Point::new(4, 4),
    );
    assert_eq!(
        surface.get(Point::new(4, 4)).unwrap().a,
        0,
        "eraser must fully clear the centre at full opacity"
    );
    assert_eq!(
        surface.get(Point::new(8, 8)),
        Some(Rgba8::WHITE),
        "eraser must not touch far-away pixels"
    );
}

#[test]
fn soft_brush_falloff_is_monotonic() {
    let settings = BrushSettings {
        radius: 4.0,
        hardness: 0.0,
        opacity: 1.0,
        spacing: 0.5,
        ..BrushSettings::default()
    };
    let mut surface = Surface::transparent(21, 21);
    stamp(
        &mut surface,
        None,
        Rgba8::WHITE,
        &settings,
        BrushKind::Paint,
        Point::new(10, 10),
    );
    // Alpha decreases outward from the centre and is zero beyond the radius.
    let alphas: Vec<u8> = (0..=6)
        .map(|d| surface.get(Point::new(10 + d, 10)).map_or(0, |c| c.a))
        .collect();
    assert_eq!(alphas[0], 255);
    for pair in alphas.windows(2) {
        assert!(pair[0] >= pair[1], "falloff must be monotonic: {alphas:?}");
    }
}

#[test]
fn brush_clips_outside_canvas_without_panicking() {
    let mut surface = Surface::transparent(8, 8);
    paint_line(
        &mut surface,
        None,
        Rgba8::WHITE,
        &hard_brush(2.0),
        BrushKind::Paint,
        Point::new(-20, -20),
        Point::new(40, 40),
    );
    assert!(
        surface.pixels().iter().any(|p| p.a > 0),
        "line should cross the canvas"
    );

    // A stamp fully outside the canvas must be a no-op.
    let mut off = Surface::transparent(4, 4);
    stamp(
        &mut off,
        None,
        Rgba8::WHITE,
        &hard_brush(1.0),
        BrushKind::Paint,
        Point::new(-10, -10),
    );
    assert!(off.pixels().iter().all(|p| p.a == 0));
}

#[test]
fn fill_area_is_limited_by_selection() {
    let mut doc = Document::new(6, 6);
    doc.set_selection(Some(Selection::rectangle(6, 6, Rect::new(1, 1, 2, 2))));
    assert!(doc.fill_area(Rect::new(0, 0, 6, 6), Rgba8::opaque(255, 0, 0)));
    assert_eq!(
        doc.active_layer().surface.get(Point::new(1, 1)),
        Some(Rgba8::opaque(255, 0, 0))
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(2, 2)),
        Some(Rgba8::opaque(255, 0, 0))
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::WHITE)
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(3, 3)),
        Some(Rgba8::WHITE)
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(5, 5)),
        Some(Rgba8::WHITE)
    );
}

#[test]
fn fill_area_without_selection_paints_the_rect_only() {
    let mut doc = Document::new(6, 6);
    doc.fill_area(Rect::new(2, 2, 2, 2), Rgba8::BLACK);
    let surface = &doc.active_layer().surface;
    assert_eq!(surface.get(Point::new(2, 2)), Some(Rgba8::BLACK));
    assert_eq!(surface.get(Point::new(3, 3)), Some(Rgba8::BLACK));
    assert_eq!(surface.get(Point::new(1, 1)), Some(Rgba8::WHITE));
    assert_eq!(surface.get(Point::new(4, 4)), Some(Rgba8::WHITE));
}

#[test]
fn brush_edits_are_undoable_through_document_snapshots() {
    use vpaint_core::History;

    let mut doc = Document::new(8, 8);
    let mut history = History::new(4);
    history.record(doc.snapshot());
    paint_line(
        &mut doc.active_layer_mut().surface,
        None,
        Rgba8::BLACK,
        &hard_brush(2.0),
        BrushKind::Paint,
        Point::new(1, 1),
        Point::new(6, 6),
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(3, 3)),
        Some(Rgba8::BLACK)
    );
    let snapshot = history.undo(&doc).expect("undo brush stroke");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(3, 3)),
        Some(Rgba8::WHITE),
        "undo must restore the pixels before the stroke"
    );
}

#[test]
fn tool_enum_covers_the_contract_and_is_unique() {
    // The contract names these seven tools; further tools (e.g. lasso) are
    // allowed to be additive, so assert the subset instead of an exact count.
    for tool in [
        Tool::Brush,
        Tool::Eraser,
        Tool::RectSelect,
        Tool::EllipseSelect,
        Tool::Move,
        Tool::Fill,
        Tool::Eyedropper,
    ] {
        assert!(Tool::ALL.contains(&tool), "Tool::ALL is missing {tool:?}");
    }
    assert_eq!(Tool::ALL.len(), Tool::COUNT, "ALL and COUNT must agree");

    let labels: Vec<&str> = Tool::ALL.iter().map(|t| t.label()).collect();
    let mut sorted = labels.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), labels.len(), "tool labels must be unique");

    let mut names: Vec<String> = Tool::ALL
        .iter()
        .map(|t| serde_json::to_string(t).unwrap())
        .collect();
    names.sort();
    names.dedup();
    assert_eq!(
        names.len(),
        Tool::ALL.len(),
        "tool serde names must be unique"
    );
}

#[test]
fn polygon_selection_covers_its_interior() {
    // Right triangle with corners (0,0), (8,0), (0,8) inside a 10x10 mask.
    let triangle = [Point::new(0, 0), Point::new(8, 0), Point::new(0, 8)];
    let sel = Selection::from_polygon(10, 10, &triangle);
    assert_eq!(sel.coverage(Point::new(0, 0)), 255, "vertex is inside");
    assert_eq!(sel.coverage(Point::new(3, 3)), 255, "centroid is inside");
    assert_eq!(sel.coverage(Point::new(0, 5)), 255, "left edge is inside");
    assert_eq!(
        sel.coverage(Point::new(7, 7)),
        0,
        "hypotenuse corner is outside"
    );
    assert_eq!(sel.coverage(Point::new(9, 9)), 0);
    assert!(!sel.is_empty());
}

#[test]
fn selection_subtract_and_invert() {
    let mut sel = Selection::rectangle(8, 8, Rect::new(0, 0, 8, 8));
    sel.subtract_rect(Rect::new(2, 2, 2, 2));
    assert_eq!(sel.coverage(Point::new(0, 0)), 255);
    assert_eq!(
        sel.coverage(Point::new(2, 2)),
        0,
        "subtracted area is cleared"
    );

    sel.invert();
    assert_eq!(
        sel.coverage(Point::new(2, 2)),
        255,
        "invert re-selects the hole"
    );
    assert_eq!(sel.coverage(Point::new(0, 0)), 0);
}

#[test]
fn document_level_selection_clips_paint_stroke() {
    // End-to-end path used by the UI: select a rect, paint a stroke, verify the
    // clipped result, then undo it.
    use vpaint_core::{History, brush::BrushKind};

    let mut doc = Document::new(16, 16);
    let mut history = History::new(4);
    history.record(doc.snapshot());
    doc.select_rect(Rect::new(0, 0, 8, 16));
    doc.paint_stroke(
        Rgba8::BLACK,
        &hard_brush(2.0),
        BrushKind::Paint,
        Point::new(2, 8),
        Point::new(13, 8),
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(4, 8)),
        Some(Rgba8::BLACK)
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(12, 8)),
        Some(Rgba8::WHITE),
        "paint_stroke must respect the document selection"
    );

    let previous = history.undo(&doc).expect("undo stroke");
    doc.restore(previous);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(4, 8)),
        Some(Rgba8::WHITE)
    );
}

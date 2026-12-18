//! CPU reference tests for the Pencil and Freeform-Shape tools
//! (`task-278/279/280`): `paint_pencil_line`, `paint_polygon_shape` and the
//! `Tool::COUNT = 18` catalogue.
//!
//! Pencil paints a hard 1-pixel Bresenham line, clipped to the surface, with
//! the optional selection coverage multiplying the source alpha; fully masked
//! pixels, transparent colours and empty surfaces paint nothing (`None`).
//! Freeform shape fills the `Selection::from_polygon` mask or strokes every
//! polygon edge (including the closing edge) with `paint_line_shape_dirty`.

mod common;

use std::collections::BTreeSet;

use vpaint_core::{
    BlendMode, Point, Rect, Rgba8, Selection, Surface, Tool, paint_pencil_line, paint_polygon_shape,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
    surface.get(Point::new(x, y)).map_or(0, |pixel| pixel.a)
}

fn painted_pixels(surface: &Surface) -> BTreeSet<(i32, i32)> {
    let mut result = BTreeSet::new();
    for y in 0..surface.height() as i32 {
        for x in 0..surface.width() as i32 {
            if surface
                .get(Point::new(x, y))
                .is_some_and(|pixel| pixel.a > 0)
            {
                result.insert((x, y));
            }
        }
    }
    result
}

// ---------------------------------------------------------------------------
// Pencil
// ---------------------------------------------------------------------------

#[test]
fn pencil_bresenham_references_and_dirty_rects() {
    // Horizontal line (1,2)->(6,2) on 8x5: 6 pixels, dirty 6x1, rows 1/3 untouched.
    let mut surface = Surface::transparent(8, 5);
    let dirty = paint_pencil_line(
        &mut surface,
        None,
        Rgba8::WHITE,
        Point::new(1, 2),
        Point::new(6, 2),
    )
    .expect("visible line paints");
    assert_eq!(dirty, Rect::new(1, 2, 6, 1));
    for x in 1..=6 {
        assert_eq!(surface.get(Point::new(x, 2)), Some(Rgba8::WHITE), "x {x}");
    }
    assert_eq!(painted_pixels(&surface).len(), 6);
    for x in 0..8 {
        assert_eq!(alpha_at(&surface, x, 1), 0);
        assert_eq!(alpha_at(&surface, x, 3), 0);
    }

    // (0,0)->(3,1): documented Bresenham pixel set, reverse identical.
    let mut forward = Surface::transparent(5, 3);
    paint_pencil_line(
        &mut forward,
        None,
        Rgba8::WHITE,
        Point::new(0, 0),
        Point::new(3, 1),
    );
    let expected: BTreeSet<(i32, i32)> = [(0, 0), (1, 0), (2, 1), (3, 1)].into();
    assert_eq!(painted_pixels(&forward), expected);
    let mut reverse = Surface::transparent(5, 3);
    paint_pencil_line(
        &mut reverse,
        None,
        Rgba8::WHITE,
        Point::new(3, 1),
        Point::new(0, 0),
    );
    assert_eq!(painted_pixels(&reverse), expected, "direction independent");

    // Diagonal (0,0)->(4,4): 5 pixels along the diagonal.
    let mut diagonal = Surface::transparent(6, 6);
    let dirty = paint_pencil_line(
        &mut diagonal,
        None,
        Rgba8::WHITE,
        Point::new(0, 0),
        Point::new(4, 4),
    )
    .expect("diagonal");
    assert_eq!(dirty, Rect::new(0, 0, 5, 5));
    assert_eq!(painted_pixels(&diagonal).len(), 5);
    for i in 0..=4 {
        assert_eq!(alpha_at(&diagonal, i, i), 255);
    }

    // Zero-length line paints one pixel with a 1x1 dirty rect.
    let mut dot_surface = Surface::transparent(4, 4);
    let dirty = paint_pencil_line(
        &mut dot_surface,
        None,
        Rgba8::WHITE,
        Point::new(2, 3),
        Point::new(2, 3),
    )
    .expect("dot");
    assert_eq!(dirty, Rect::new(2, 3, 1, 1));
    assert_eq!(alpha_at(&dot_surface, 2, 3), 255);
    assert_eq!(painted_pixels(&dot_surface).len(), 1);
}

#[test]
fn pencil_selection_coverage_clipping_and_none_cases() {
    // Selection: x=0..=2 coverage 255, x=3 coverage 128, nothing beyond.
    let mut selection = Selection::empty(6, 1);
    for x in 0..3 {
        assert!(selection.set_coverage(Point::new(x, 0), 255));
    }
    assert!(selection.set_coverage(Point::new(3, 0), 128));
    let mut surface = Surface::transparent(6, 1);
    let dirty = paint_pencil_line(
        &mut surface,
        Some(&selection),
        Rgba8::WHITE,
        Point::new(0, 0),
        Point::new(5, 0),
    )
    .expect("partially selected line");
    // x=0..=2 fully selected, x=3 coverage 128 -> alpha 128, x=4/5 untouched.
    assert_eq!(dirty, Rect::new(0, 0, 4, 1));
    for x in 0..3 {
        assert_eq!(alpha_at(&surface, x, 0), 255);
    }
    assert_eq!(alpha_at(&surface, 3, 0), 128);
    assert_eq!(alpha_at(&surface, 4, 0), 0);
    assert_eq!(alpha_at(&surface, 5, 0), 0);

    // Fully masked-out (empty) selection -> nothing.
    let mut masked = Surface::transparent(4, 3);
    let before = masked.clone();
    assert!(
        paint_pencil_line(
            &mut masked,
            Some(&Selection::empty(4, 3)),
            Rgba8::WHITE,
            Point::new(0, 0),
            Point::new(3, 2),
        )
        .is_none()
    );
    assert_eq!(masked, before);
    // Transparent colour, empty surface -> nothing.
    assert!(
        paint_pencil_line(
            &mut Surface::transparent(4, 3),
            None,
            Rgba8::new(1, 2, 3, 0),
            Point::new(0, 0),
            Point::new(3, 2),
        )
        .is_none()
    );
    assert!(
        paint_pencil_line(
            &mut Surface::transparent(0, 0),
            None,
            Rgba8::WHITE,
            Point::new(0, 0),
            Point::new(2, 2),
        )
        .is_none()
    );

    // Off-screen line is clipped: (-10,2)->(10,2) on 5x4 paints the full row.
    let mut clipped = Surface::transparent(5, 4);
    let dirty = paint_pencil_line(
        &mut clipped,
        None,
        Rgba8::WHITE,
        Point::new(-10, 2),
        Point::new(10, 2),
    )
    .expect("clipped line");
    assert_eq!(dirty, Rect::new(0, 2, 5, 1));
    assert_eq!(painted_pixels(&clipped).len(), 5);
    for x in 0..5 {
        assert_eq!(alpha_at(&clipped, x, 2), 255);
    }
    // Completely outside -> None; extreme i32 coordinates do not panic.
    let mut outside = Surface::transparent(5, 4);
    assert!(
        paint_pencil_line(
            &mut outside,
            None,
            Rgba8::WHITE,
            Point::new(-10, -10),
            Point::new(-5, -5),
        )
        .is_none()
    );
    for (from, to) in [
        (
            Point::new(i32::MIN, i32::MIN),
            Point::new(i32::MAX, i32::MAX),
        ),
        (Point::new(i32::MAX, 0), Point::new(i32::MIN, 3)),
        (Point::new(0, i32::MAX), Point::new(4, i32::MIN)),
    ] {
        let mut surface = Surface::transparent(5, 4);
        let _ = paint_pencil_line(&mut surface, None, Rgba8::WHITE, from, to);
    }
}

#[test]
fn pencil_and_freeform_tool_metadata_is_stable() {
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert_eq!(Tool::COUNT, 33);
    // Additive: the two new tools are at the end of ALL and keep old indices.
    assert_eq!(Tool::ALL[16], Tool::Pencil);
    assert_eq!(Tool::ALL[17], Tool::FreeformShape);
    assert_eq!(Tool::Pencil.label(), "Pencil");
    assert_eq!(Tool::FreeformShape.label(), "Freeform Shape");
    assert_eq!(Tool::Pencil.shortcut(), Some('p'));
    assert_eq!(Tool::FreeformShape.shortcut(), Some('o'));
    assert_eq!(Tool::from_shortcut('p'), Some(Tool::Pencil));
    assert_eq!(Tool::from_shortcut('P'), Some(Tool::Pencil));
    // FreeformShape shares the Paint.NET shape group key `O` (from_shortcut
    // returns the group's first member, Line).
    assert_eq!(Tool::from_shortcut('o'), Some(Tool::LineShape));
    assert!(Tool::Pencil.is_paint());
    assert!(!Tool::Pencil.is_shape());
    assert!(!Tool::Pencil.is_selection());
    assert!(!Tool::Pencil.is_text());
    assert!(Tool::FreeformShape.is_shape());
    assert!(!Tool::FreeformShape.is_paint());
    assert!(!Tool::FreeformShape.is_selection());
    assert!(!Tool::FreeformShape.is_text());
    assert_eq!(serde_json::to_string(&Tool::Pencil).unwrap(), "\"pencil\"");
    assert_eq!(
        serde_json::to_string(&Tool::FreeformShape).unwrap(),
        "\"freeform_shape\""
    );
    assert_eq!(
        serde_json::from_str::<Tool>("\"pencil\"").unwrap(),
        Tool::Pencil
    );
    assert_eq!(
        serde_json::from_str::<Tool>("\"freeform_shape\"").unwrap(),
        Tool::FreeformShape
    );
    // Unique keys stay unique; group members (S/O/M) share their key.
    let mut shortcuts = BTreeSet::new();
    for tool in Tool::ALL {
        if let Some(key) = tool.shortcut()
            && tool.shortcut_group().is_none()
        {
            assert!(shortcuts.insert(key), "duplicate shortcut {key:?}");
        }
    }
    let labels: BTreeSet<&str> = Tool::ALL.iter().map(|tool| tool.label()).collect();
    assert_eq!(labels.len(), Tool::ALL.len());
}

// ---------------------------------------------------------------------------
// Freeform shape (polygon)
// ---------------------------------------------------------------------------

#[test]
fn polygon_fill_matches_the_polygon_selection_and_alpha() {
    let triangle = [Point::new(1, 1), Point::new(8, 1), Point::new(1, 8)];
    let mask = Selection::from_polygon(10, 10, &triangle);
    let mut surface = Surface::transparent(10, 10);
    let dirty =
        paint_polygon_shape(&mut surface, None, &triangle, Rgba8::WHITE, true, 1.0).expect("fill");
    let painted = painted_pixels(&surface);
    let expected: BTreeSet<(i32, i32)> = (0..10)
        .flat_map(|y| (0..10).map(move |x| (x, y)))
        .filter(|&(x, y)| mask.coverage(Point::new(x, y)) > 0)
        .collect();
    assert_eq!(painted, expected, "fill set equals polygon coverage");
    assert_eq!(
        surface.get(Point::new(2, 2)),
        Some(Rgba8::WHITE),
        "interior pixel"
    );
    assert_eq!(alpha_at(&surface, 8, 8), 0);
    assert_eq!(alpha_at(&surface, 7, 7), 0);
    // Dirty is exactly the bounding box of the painted pixels.
    let min_x = painted.iter().map(|(x, _)| *x).min().unwrap();
    let min_y = painted.iter().map(|(_, y)| *y).min().unwrap();
    let max_x = painted.iter().map(|(x, _)| *x).max().unwrap();
    let max_y = painted.iter().map(|(_, y)| *y).max().unwrap();
    assert_eq!(
        dirty,
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x + 1) as u32,
            (max_y - min_y + 1) as u32
        )
    );
    // Fill with alpha 128 on transparent: interior alpha is 128.
    let mut translucent = Surface::transparent(10, 10);
    paint_polygon_shape(
        &mut translucent,
        None,
        &triangle,
        pixel(255, 0, 0, 128),
        true,
        1.0,
    )
    .expect("translucent fill");
    assert_eq!(alpha_at(&translucent, 2, 2), 128);
    // <3 points, empty surface, transparent colour and a fully empty selection
    // paint nothing.
    assert!(
        paint_polygon_shape(
            &mut Surface::transparent(5, 5),
            None,
            &[Point::new(0, 0), Point::new(4, 4)],
            Rgba8::WHITE,
            true,
            1.0,
        )
        .is_none()
    );
    assert!(
        paint_polygon_shape(
            &mut Surface::transparent(0, 0),
            None,
            &triangle,
            Rgba8::WHITE,
            true,
            1.0,
        )
        .is_none()
    );
    assert!(
        paint_polygon_shape(
            &mut Surface::transparent(10, 10),
            None,
            &triangle,
            pixel(1, 2, 3, 0),
            true,
            1.0,
        )
        .is_none()
    );
    let mut empty_selected = Surface::transparent(10, 10);
    let before = empty_selected.clone();
    assert!(
        paint_polygon_shape(
            &mut empty_selected,
            Some(&Selection::empty(10, 10)),
            &triangle,
            Rgba8::WHITE,
            true,
            1.0,
        )
        .is_none()
    );
    assert_eq!(empty_selected, before);
}

#[test]
fn polygon_selection_clipping_and_stroke_widths() {
    let triangle = [Point::new(1, 1), Point::new(8, 1), Point::new(1, 8)];
    // Selection clipping: only x < 5 painted.
    let mut selection = Selection::empty(10, 10);
    for y in 0..10 {
        for x in 0..5 {
            assert!(selection.set_coverage(Point::new(x, y), 255));
        }
    }
    let mut clipped = Surface::transparent(10, 10);
    paint_polygon_shape(
        &mut clipped,
        Some(&selection),
        &triangle,
        Rgba8::WHITE,
        true,
        1.0,
    )
    .expect("clipped fill");
    for y in 0..10 {
        for x in 5..10 {
            assert_eq!(
                alpha_at(&clipped, x, y),
                0,
                "x {x}, y {y} outside selection"
            );
        }
    }
    assert!(
        painted_pixels(&clipped)
            .iter()
            .all(|&(x, _)| (0..5).contains(&x))
    );

    // Stroke (fill = false, width 1): interior stays empty, edges incl. the
    // closing edge are painted.
    let mut stroke = Surface::transparent(10, 10);
    let dirty = paint_polygon_shape(&mut stroke, None, &triangle, Rgba8::WHITE, false, 1.0)
        .expect("stroke");
    assert_eq!(alpha_at(&stroke, 3, 3), 0, "interior stays empty");
    for (x, y) in [(1, 1), (5, 1), (1, 8), (8, 1)] {
        assert!(painted_pixels(&stroke).contains(&(x, y)) || alpha_at(&stroke, x, y) > 0);
    }
    // Closing edge (1,1)-(1,8) and hypotenuse are painted.
    assert!(painted_pixels(&stroke).contains(&(1, 8)));
    assert!(painted_pixels(&stroke).contains(&(2, 7)) || painted_pixels(&stroke).contains(&(3, 6)));
    // Dirty contains every painted pixel.
    for &(x, y) in &painted_pixels(&stroke) {
        assert!(
            dirty.x <= x && x < dirty.right() && dirty.y <= y && y < dirty.bottom(),
            "dirty {dirty:?} misses ({x},{y})"
        );
    }
    // Width 3 paints more pixels than width 1; width 0/NaN behave like width 1.
    let mut wide = Surface::transparent(10, 10);
    paint_polygon_shape(&mut wide, None, &triangle, Rgba8::WHITE, false, 3.0).expect("wide stroke");
    let mut zero = Surface::transparent(10, 10);
    paint_polygon_shape(&mut zero, None, &triangle, Rgba8::WHITE, false, 0.0).expect("width 0");
    let mut nan = Surface::transparent(10, 10);
    paint_polygon_shape(&mut nan, None, &triangle, Rgba8::WHITE, false, f32::NAN)
        .expect("NaN width");
    assert!(painted_pixels(&wide).len() > painted_pixels(&stroke).len());
    assert_eq!(painted_pixels(&zero), painted_pixels(&stroke));
    assert_eq!(painted_pixels(&nan), painted_pixels(&stroke));
}

#[test]
fn polygon_offscreen_and_metadata_dispatch() {
    let offscreen = [
        Point::new(-20, -20),
        Point::new(-10, -20),
        Point::new(-20, -10),
    ];
    let mut surface = Surface::transparent(5, 5);
    let before = surface.clone();
    assert!(
        paint_polygon_shape(&mut surface, None, &offscreen, Rgba8::WHITE, false, 1.0,).is_none()
    );
    assert!(
        paint_polygon_shape(&mut surface, None, &offscreen, Rgba8::WHITE, true, 1.0,).is_none()
    );
    assert_eq!(surface, before);
    // Stroke of an off-screen polygon with extreme coordinates does not panic.
    let extreme = [
        Point::new(i32::MIN, i32::MIN),
        Point::new(i32::MAX, i32::MIN),
        Point::new(0, i32::MAX),
    ];
    let _ = paint_polygon_shape(
        &mut Surface::transparent(5, 5),
        None,
        &extreme,
        Rgba8::WHITE,
        false,
        1.0,
    );
    let _ = paint_polygon_shape(
        &mut Surface::transparent(5, 5),
        None,
        &extreme,
        Rgba8::WHITE,
        true,
        1.0,
    );
    // `BlendMode`/tool catalogue sanity around the new tool.
    assert_eq!(Tool::FreeformShape, Tool::ALL[17]);
    assert_eq!(Tool::ALL[18], Tool::Zoom);
    assert_eq!(Tool::ALL[19], Tool::Pan);
    assert_eq!(Tool::ALL[20], Tool::MoveSelection);
    assert!(Tool::FreeformShape.is_shape());
    assert_eq!(Tool::from_shortcut('K'), Some(Tool::Eyedropper));
    assert_eq!(BlendMode::COUNT, 21);
}

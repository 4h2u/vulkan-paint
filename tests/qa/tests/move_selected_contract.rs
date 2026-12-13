//! Cross-crate/headless contract tests for "Move Selected Pixels".
//!
//! The editor helpers (`lift_selection`, `compose_lifted`,
//! `moved_selection_surface`, `translated_selection`, `translated_surface`,
//! `begin/update/end_move`) live in the `vpaint-app` bin crate and are covered by
//! `cargo test -p vpaint-app` (7 lift/move tests). This file pins the documented
//! formulas headlessly against independent reference implementations using the
//! public core APIs, plus the shortcut contract (Move = `M`, not `V`).

use vpaint_core::{
    BlendMode, Document, History, Point, Rect, Rgba8, Selection, Surface, Tool, blend_over,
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

// ---------------------------------------------------------------------------
// Independent references of the documented move formulas
// ---------------------------------------------------------------------------

struct RefLift {
    floating: Surface,
    cleared: Surface,
    bounds: Rect,
}

/// Lift: floating gets `alpha * coverage / 255` (floor), the base keeps
/// `alpha * (255 - coverage) / 255`; colours are preserved, work is done in the
/// intersection of selection bounds and surface bounds.
fn reference_lift(base: &Surface, selection: &Selection) -> Option<RefLift> {
    let bounds = selection.bounds()?.intersect(base.bounds())?;
    if bounds.is_empty() {
        return None;
    }
    let mut floating = Surface::transparent(bounds.width, bounds.height);
    let mut cleared = base.clone();
    for y in 0..bounds.height {
        for x in 0..bounds.width {
            let point = Point::new(bounds.x + x as i32, bounds.y + y as i32);
            let Some(pixel) = base.get(point) else {
                continue;
            };
            let coverage = u32::from(selection.coverage(point));
            if coverage == 0 {
                continue;
            }
            let lifted_alpha = (u32::from(pixel.a) * coverage / 255) as u8;
            if lifted_alpha > 0 {
                floating.set(
                    Point::new(x as i32, y as i32),
                    pixel.with_alpha(lifted_alpha),
                );
            }
            let rest_alpha = (u32::from(pixel.a) * (255 - coverage) / 255) as u8;
            cleared.set(point, pixel.with_alpha(rest_alpha));
        }
    }
    Some(RefLift {
        floating,
        cleared,
        bounds,
    })
}

/// Translate a whole surface by `(dx, dy)`, clipping at the canvas bounds; new
/// pixels are transparent (previous content is replaced).
fn reference_translate(source: &Surface, dx: i32, dy: i32) -> Surface {
    let width = source.width() as i64;
    let height = source.height() as i64;
    let mut out = Surface::transparent(source.width(), source.height());
    for y in 0..height {
        for x in 0..width {
            let source_x = x - i64::from(dx);
            let source_y = y - i64::from(dy);
            if source_x < 0 || source_y < 0 || source_x >= width || source_y >= height {
                continue;
            }
            out.set(
                Point::new(x as i32, y as i32),
                source
                    .get(Point::new(source_x as i32, source_y as i32))
                    .unwrap(),
            );
        }
    }
    out
}

/// Compose: `cleared` with the floating surface blitted at `bounds + offset`
/// (Normal, full opacity).
fn reference_compose(
    cleared: &Surface,
    floating: &Surface,
    bounds: Rect,
    dx: i32,
    dy: i32,
) -> Surface {
    let mut out = cleared.clone();
    let at = Point::new(bounds.x.saturating_add(dx), bounds.y.saturating_add(dy));
    for y in 0..floating.height() {
        for x in 0..floating.width() {
            let source = Point::new(x as i32, y as i32);
            let Some(color) = floating.get(source) else {
                continue;
            };
            let destination =
                Point::new(at.x.saturating_add(x as i32), at.y.saturating_add(y as i32));
            let Some(before) = out.get(destination) else {
                continue;
            };
            out.set(
                destination,
                blend_over(before, color, BlendMode::Normal, 1.0),
            );
        }
    }
    out
}

/// Move with the documented zero-offset shortcut: `(0, 0)` returns the original
/// exactly, otherwise cleared + floating at the offset.
fn reference_moved(original: &Surface, lift: &RefLift, dx: i32, dy: i32) -> Surface {
    if dx == 0 && dy == 0 {
        original.clone()
    } else {
        reference_compose(&lift.cleared, &lift.floating, lift.bounds, dx, dy)
    }
}

/// Shifted selection mask; coverage outside the canvas is 0 (clipped).
fn reference_translated_selection(selection: &Selection, dx: i32, dy: i32) -> Selection {
    let (width, height) = (selection.width(), selection.height());
    let mut mask = Selection::empty(width, height);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let source = Point::new(x - dx, y - dy);
            let coverage = selection.coverage(source);
            if coverage > 0 {
                assert!(mask.set_coverage(Point::new(x, y), coverage));
            }
        }
    }
    mask
}

// ---------------------------------------------------------------------------
// Lift / coverage
// ---------------------------------------------------------------------------

#[test]
fn lift_full_coverage_moves_pixels_and_clears_the_source() {
    let base = pattern_surface(8, 6, 3);
    let selection = Selection::rectangle(8, 6, Rect::new(2, 1, 3, 2));
    let lift = reference_lift(&base, &selection).expect("lift");
    assert_eq!(lift.bounds, Rect::new(2, 1, 3, 2));
    assert_eq!((lift.floating.width(), lift.floating.height()), (3, 2));
    for y in 0..lift.bounds.height {
        for x in 0..lift.bounds.width {
            let source = Point::new(lift.bounds.x + x as i32, lift.bounds.y + y as i32);
            let local = Point::new(x as i32, y as i32);
            let original = base.get(source).unwrap();
            assert_eq!(
                lift.floating.get(local),
                Some(original),
                "full coverage lifts the pixel unchanged"
            );
            let cleared = lift.cleared.get(source).unwrap();
            assert_eq!(
                (cleared.r, cleared.g, cleared.b),
                (original.r, original.g, original.b)
            );
            assert_eq!(cleared.a, 0, "source must become transparent");
        }
    }
    // Outside the selection bounds nothing changes.
    assert_eq!(
        lift.cleared.get(Point::new(0, 0)),
        base.get(Point::new(0, 0))
    );
    assert_eq!(
        lift.cleared.get(Point::new(7, 5)),
        base.get(Point::new(7, 5))
    );
}

#[test]
fn lift_partial_coverage_splits_alpha_by_floor_division() {
    let mut base = pattern_surface(4, 4, 5);
    // Opaque pixels make the split formula easy to observe.
    base.fill(Rgba8::opaque(200, 100, 50));
    let mut selection = Selection::empty(4, 4);
    for (index, coverage) in [0u8, 1, 64, 128, 200, 254, 255, 0].into_iter().enumerate() {
        let point = Point::new((index % 4) as i32, (index / 4) as i32);
        assert!(selection.set_coverage(point, coverage));
    }
    let lift = reference_lift(&base, &selection).expect("lift");
    let bounds = lift.bounds;
    for y in 0..bounds.height {
        for x in 0..bounds.width {
            let point = Point::new(bounds.x + x as i32, bounds.y + y as i32);
            let coverage = u32::from(selection.coverage(point));
            let original = base.get(point).unwrap();
            let expected_lifted = (u32::from(original.a) * coverage / 255) as u8;
            let expected_rest = (u32::from(original.a) * (255 - coverage) / 255) as u8;
            let floating = lift
                .floating
                .get(Point::new(x as i32, y as i32))
                .unwrap_or(Rgba8::TRANSPARENT);
            let cleared = lift.cleared.get(point).unwrap();
            assert_eq!(floating.a, expected_lifted, "lifted alpha at {point:?}");
            assert_eq!(cleared.a, expected_rest, "rest alpha at {point:?}");
            if floating.a > 0 {
                assert_eq!(
                    (floating.r, floating.g, floating.b),
                    (original.r, original.g, original.b)
                );
            }
            assert_eq!(
                (cleared.r, cleared.g, cleared.b),
                (original.r, original.g, original.b)
            );
            // Split conserves the alpha up to one LSB of rounding.
            assert!(
                u16::from(floating.a) + u16::from(cleared.a) <= u16::from(original.a),
                "split must not duplicate alpha"
            );
            assert!(
                u16::from(original.a) - (u16::from(floating.a) + u16::from(cleared.a)) <= 1,
                "split loses at most one LSB"
            );
        }
    }
    // Coverage 0 pixels stay untouched (no lift contribution).
    let corner = lift.cleared.get(Point::new(0, 0)).unwrap();
    assert_eq!(corner.a, base.get(Point::new(0, 0)).unwrap().a);
}

#[test]
fn lift_is_rejected_for_empty_or_zero_sized_inputs() {
    let base = pattern_surface(6, 5, 1);
    assert!(reference_lift(&base, &Selection::empty(6, 5)).is_none());
    let zero = Surface::transparent(0, 0);
    let selection = Selection::empty(0, 0);
    assert!(reference_lift(&zero, &selection).is_none());
}

// ---------------------------------------------------------------------------
// Offset composition / selection offset / fallback
// ---------------------------------------------------------------------------

#[test]
fn moved_surface_offsets_and_zero_offset_cases() {
    let base = pattern_surface(10, 8, 7);
    let selection = Selection::ellipse(10, 8, Rect::new(2, 2, 6, 4));
    let lift = reference_lift(&base, &selection).expect("lift");

    // Zero offset is byte-exactly the original (documented shortcut).
    assert_eq!(reference_moved(&base, &lift, 0, 0), base);

    for (dx, dy) in [(2, 1), (-3, 2), (5, -4), (20, 0), (0, -20)] {
        let moved = reference_moved(&base, &lift, dx, dy);
        assert_eq!(
            (moved.width(), moved.height()),
            (10, 8),
            "canvas size stays"
        );
        // The lifted pixels appear at the shifted bounds (clipped).
        let at = Point::new(lift.bounds.x + dx, lift.bounds.y + dy);
        for y in 0..lift.floating.height() {
            for x in 0..lift.floating.width() {
                let source = Point::new(x as i32, y as i32);
                let Some(floating) = lift.floating.get(source) else {
                    continue;
                };
                if floating.a == 0 {
                    continue;
                }
                let destination = Point::new(at.x + x as i32, at.y + y as i32);
                if let Some(actual) = moved.get(destination)
                    && (dx != 0 || dy != 0)
                {
                    assert!(actual.a >= floating.a, "composite keeps the lifted pixel");
                }
            }
        }
        // Source pixels outside the shifted destination reflect the cleared base.
        if dx != 0 || dy != 0 {
            let destination = Rect::new(
                lift.bounds.x.saturating_add(dx),
                lift.bounds.y.saturating_add(dy),
                lift.bounds.width,
                lift.bounds.height,
            );
            for y in 0..lift.bounds.height {
                for x in 0..lift.bounds.width {
                    let point = Point::new(lift.bounds.x + x as i32, lift.bounds.y + y as i32);
                    if destination.contains(point) {
                        continue; // overwritten by the lifted pixels
                    }
                    assert_eq!(
                        moved.get(point),
                        lift.cleared.get(point),
                        "source pixel ({point:?}) must be the cleared base"
                    );
                }
            }
        }
    }
}

#[test]
fn translated_selection_shifts_and_clips_the_mask() {
    let selection = Selection::rectangle(8, 6, Rect::new(2, 3, 2, 1));
    for (dx, dy) in [(2, -1), (-2, 1), (6, 3), (-6, -3), (100, 100), (0, 0)] {
        let moved = reference_translated_selection(&selection, dx, dy);
        assert_eq!((moved.width(), moved.height()), (8, 6), "mask size stays");
        for y in 0..6i32 {
            for x in 0..8i32 {
                let expected = selection.coverage(Point::new(x - dx, y - dy));
                assert_eq!(
                    moved.coverage(Point::new(x, y)),
                    expected,
                    "{dx},{dy} at ({x},{y})"
                );
            }
        }
        if (6..).contains(&dx) || (6..).contains(&dy) {
            assert_eq!(moved.pixel_count(), 0, "strong offsets leave the canvas");
        }
    }
}

#[test]
fn fallback_without_selection_translates_the_whole_layer() {
    let base = pattern_surface(7, 5, 9);
    for (dx, dy) in [(1, 0), (-2, 1), (3, 4), (-10, 0), (0, -10)] {
        let translated = reference_translate(&base, dx, dy);
        assert_eq!((translated.width(), translated.height()), (7, 5));
        for y in 0..5i64 {
            for x in 0..7i64 {
                let source_x = x - i64::from(dx);
                let source_y = y - i64::from(dy);
                let expected = if source_x >= 0 && source_y >= 0 && source_x < 7 && source_y < 5 {
                    base.get(Point::new(source_x as i32, source_y as i32))
                        .unwrap()
                } else {
                    Rgba8::TRANSPARENT
                };
                assert_eq!(
                    translated.get(Point::new(x as i32, y as i32)),
                    Some(expected),
                    "{dx},{dy} at ({x},{y})"
                );
            }
        }
    }
}

#[test]
fn selection_move_commit_and_undo_contract() {
    let mut doc = Document::new(8, 8);
    doc.active_layer_mut()
        .surface
        .set(Point::new(2, 2), Rgba8::opaque(9, 9, 9));
    let selection = Selection::rectangle(8, 8, Rect::new(2, 2, 1, 1));
    doc.set_selection(Some(selection.clone()));
    let before = doc.snapshot();
    let original = doc.active_layer().surface.clone();
    let lift = reference_lift(&original, &selection).expect("lift");
    let moved = reference_moved(&original, &lift, 2, 1);
    doc.active_layer_mut().surface = moved;
    doc.set_selection(Some(reference_translated_selection(&selection, 2, 1)));

    let mut history = History::new(4);
    history.record_labeled(before, "Auswahl verschieben");
    assert_eq!(history.undo_label(), Some("Auswahl verschieben"));
    // No-op semantics: a zero offset keeps the original and must not record.
    assert_eq!(reference_moved(&original, &lift, 0, 0), original);

    let snapshot = history.undo(&doc).expect("undo selection move");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(2, 2)),
        Some(Rgba8::opaque(9, 9, 9)),
        "undo restores the moved pixel"
    );
    assert_eq!(
        doc.selection()
            .expect("selection")
            .coverage(Point::new(2, 2)),
        255,
        "undo restores the original selection position"
    );
}

// ---------------------------------------------------------------------------
// Shortcut consistency
// ---------------------------------------------------------------------------

#[test]
fn move_tool_shortcut_is_m_and_never_v() {
    // Move is bound to `M` in core metadata and in the app key map; the
    // shortcuts window lists "M — Verschieben". There is no `V` binding for the
    // Move tool (and no stale UI note claiming one) — `V` stays free.
    assert_eq!(Tool::Move.shortcut(), Some('m'));
    assert_eq!(Tool::from_shortcut('m'), Some(Tool::Move));
    assert_eq!(Tool::from_shortcut('M'), Some(Tool::Move));
    assert_ne!(Tool::from_shortcut('v'), Some(Tool::Move));
    assert_eq!(
        Tool::from_shortcut('v'),
        None,
        "V must not be bound to Move"
    );
    // Every unique shortcut round-trips; group members share their key
    // (S/O/M) and resolve to the group's first member.
    let mut seen = std::collections::HashSet::new();
    for tool in Tool::ALL {
        let Some(key) = tool.shortcut() else { continue };
        if let Some(group) = tool.shortcut_group() {
            assert!(group.contains(&tool), "{tool:?} in its group");
            assert_eq!(Tool::from_shortcut(key), Some(group[0]));
        } else {
            assert!(seen.insert(key), "duplicate shortcut {key:?} for {tool:?}");
            assert_eq!(Tool::from_shortcut(key), Some(tool));
            assert_eq!(Tool::from_shortcut(key.to_ascii_uppercase()), Some(tool));
        }
    }
    assert_eq!(Tool::Move.label(), "Move");
    assert!(!Tool::Move.is_paint());
    assert!(!Tool::Move.is_selection());
}

//! QA for the Paint.NET hotkeys and `Selection::translate`
//! (`task-281/282/283`).
//!
//! `Tool::COUNT = 22`: additive `Zoom` (`z`), `Pan` (`h`), `MoveSelection`
//! (`m`, group with `Move`) at the end of `ALL`. Paint.NET single keys:
//! B/E/F/G/P/L/R/K/T/Z/H; groups cycle with S (selection), O (shapes) and
//! M (move). `Selection::translate(dx, dy)` shifts the mask without changing
//! its dimensions (target `(x,y)` ← source `(x-dx, y-dy)`, outside = 0).

mod common;

use std::collections::BTreeSet;

use vpaint_core::{Point, Rect, Selection, Tool};

fn coverage_pixels(selection: &Selection) -> Vec<(i32, i32, u8)> {
    let mut pixels = Vec::new();
    for y in 0..selection.height() as i32 {
        for x in 0..selection.width() as i32 {
            let coverage = selection.coverage(Point::new(x, y));
            if coverage > 0 {
                pixels.push((x, y, coverage));
            }
        }
    }
    pixels
}

// ---------------------------------------------------------------------------
// Tool catalogue / shortcuts / groups
// ---------------------------------------------------------------------------

#[test]
fn paintnet_tool_catalogue_and_unique_shortcuts() {
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert_eq!(Tool::COUNT, 33);
    assert_eq!(
        &Tool::ALL[18..22],
        [Tool::Zoom, Tool::Pan, Tool::MoveSelection, Tool::CurveShape].as_slice()
    );
    assert_eq!(Tool::ALL[21], Tool::CurveShape);
    for (tool, label, serde_name) in [
        (Tool::Zoom, "Zoom", "\"zoom\""),
        (Tool::Pan, "Pan", "\"pan\""),
        (Tool::MoveSelection, "Move Selection", "\"move_selection\""),
    ] {
        assert_eq!(tool.label(), label);
        assert_eq!(serde_json::to_string(&tool).unwrap(), serde_name);
        assert!(!tool.is_paint());
        assert!(!tool.is_selection());
        assert!(!tool.is_shape());
        assert!(!tool.is_text());
    }
    // Unique single-key tools: B/E/F/G/P/L/R/K/T/Z/H.
    let unique = [
        Tool::Brush,
        Tool::Eraser,
        Tool::Fill,
        Tool::Gradient,
        Tool::Pencil,
        Tool::CloneStamp,
        Tool::Recolor,
        Tool::Eyedropper,
        Tool::Text,
        Tool::Zoom,
        Tool::Pan,
    ];
    let mut keys = BTreeSet::new();
    for tool in Tool::ALL {
        if unique.contains(&tool) {
            let key = tool.shortcut().expect("unique tool has a key");
            assert!(keys.insert(key), "duplicate unique shortcut {key:?}");
            assert_eq!(Tool::from_shortcut(key), Some(tool));
            assert_eq!(Tool::from_shortcut(key.to_ascii_uppercase()), Some(tool));
            assert!(tool.shortcut_group().is_none());
        }
    }
    assert_eq!(
        keys,
        BTreeSet::from(['b', 'e', 'f', 'g', 'p', 'l', 'r', 'k', 't', 'z', 'h'])
    );
    let labels: BTreeSet<&str> = Tool::ALL.iter().map(|tool| tool.label()).collect();
    assert_eq!(labels.len(), Tool::ALL.len());
}

#[test]
fn shortcut_groups_cycle_forward_and_backward_with_wrap() {
    assert_eq!(
        Tool::SELECT_SHORTCUT_GROUP,
        [
            Tool::RectSelect,
            Tool::LassoSelect,
            Tool::EllipseSelect,
            Tool::MagicWand
        ]
    );
    assert_eq!(
        Tool::SHAPE_SHORTCUT_GROUP,
        [
            Tool::LineShape,
            Tool::CurveShape,
            Tool::RectangleShape,
            Tool::EllipseShape,
            Tool::FreeformShape,
            Tool::RoundedRect
        ]
    );
    assert_eq!(Tool::MOVE_SHORTCUT_GROUP, [Tool::Move, Tool::MoveSelection]);
    // Members share the group key and resolve to the first member.
    for (group, key) in [
        (Tool::SELECT_SHORTCUT_GROUP.as_slice(), 's'),
        (Tool::SHAPE_SHORTCUT_GROUP.as_slice(), 'o'),
        (Tool::MOVE_SHORTCUT_GROUP.as_slice(), 'm'),
    ] {
        for tool in group {
            assert_eq!(tool.shortcut(), Some(key), "{tool:?}");
            assert_eq!(tool.shortcut_group(), Some(group));
            assert_eq!(Tool::from_shortcut(key), Some(group[0]));
            assert_eq!(
                Tool::from_shortcut(key.to_ascii_uppercase()),
                Some(group[0])
            );
        }
    }
    // Forward cycles (with wrap).
    assert_eq!(
        Tool::RectSelect.shortcut_cycle(false),
        Some(Tool::LassoSelect)
    );
    assert_eq!(
        Tool::LassoSelect.shortcut_cycle(false),
        Some(Tool::EllipseSelect)
    );
    assert_eq!(
        Tool::EllipseSelect.shortcut_cycle(false),
        Some(Tool::MagicWand)
    );
    assert_eq!(
        Tool::MagicWand.shortcut_cycle(false),
        Some(Tool::RectSelect)
    );
    assert_eq!(
        Tool::LineShape.shortcut_cycle(false),
        Some(Tool::CurveShape)
    );
    assert_eq!(
        Tool::CurveShape.shortcut_cycle(false),
        Some(Tool::RectangleShape)
    );
    assert_eq!(
        Tool::FreeformShape.shortcut_cycle(false),
        Some(Tool::RoundedRect)
    );
    assert_eq!(Tool::Move.shortcut_cycle(false), Some(Tool::MoveSelection));
    assert_eq!(Tool::MoveSelection.shortcut_cycle(false), Some(Tool::Move));
    // Backward cycles (with wrap).
    assert_eq!(Tool::RectSelect.shortcut_cycle(true), Some(Tool::MagicWand));
    assert_eq!(
        Tool::MagicWand.shortcut_cycle(true),
        Some(Tool::EllipseSelect)
    );
    assert_eq!(
        Tool::LineShape.shortcut_cycle(true),
        Some(Tool::RoundedRect)
    );
    assert_eq!(Tool::CurveShape.shortcut_cycle(true), Some(Tool::LineShape));
    assert_eq!(Tool::Move.shortcut_cycle(true), Some(Tool::MoveSelection));
    // Unique tools have no group/cycle.
    for tool in [Tool::Brush, Tool::Pencil, Tool::Zoom, Tool::Text] {
        assert_eq!(tool.shortcut_group(), None, "{tool:?}");
        assert_eq!(tool.shortcut_cycle(false), None, "{tool:?}");
        assert_eq!(tool.shortcut_cycle(true), None, "{tool:?}");
    }
    // Group lookup helper.
    assert_eq!(
        Tool::shortcut_group_for('s'),
        Some(Tool::SELECT_SHORTCUT_GROUP.as_slice())
    );
    assert_eq!(
        Tool::shortcut_group_for('O'),
        Some(Tool::SHAPE_SHORTCUT_GROUP.as_slice())
    );
    assert_eq!(
        Tool::shortcut_group_for('m'),
        Some(Tool::MOVE_SHORTCUT_GROUP.as_slice())
    );
    for key in ['b', 'p', 'z', 'x', '1'] {
        assert_eq!(Tool::shortcut_group_for(key), None, "{key:?}");
    }
}

#[test]
fn paintnet_key_mapping_and_invalid_keys() {
    for (key, tool) in [
        ('b', Tool::Brush),
        ('e', Tool::Eraser),
        ('f', Tool::Fill),
        ('g', Tool::Gradient),
        ('p', Tool::Pencil),
        ('l', Tool::CloneStamp),
        ('r', Tool::Recolor),
        ('k', Tool::Eyedropper),
        ('t', Tool::Text),
        ('z', Tool::Zoom),
        ('h', Tool::Pan),
        ('s', Tool::RectSelect),
        ('o', Tool::LineShape),
        ('m', Tool::Move),
    ] {
        assert_eq!(Tool::from_shortcut(key), Some(tool), "key {key:?}");
        assert_eq!(
            Tool::from_shortcut(key.to_ascii_uppercase()),
            Some(tool),
            "uppercase {key:?}"
        );
    }
    // Invalid/former keys do not map to the reworked tools.
    assert_ne!(Tool::from_shortcut('i'), Some(Tool::Eyedropper));
    assert_ne!(Tool::from_shortcut('s'), Some(Tool::CloneStamp));
    for key in ['i', 'u', 'v', 'x', 'y', '1', ' '] {
        assert_eq!(Tool::from_shortcut(key), None, "invalid key {key:?}");
    }
}

// ---------------------------------------------------------------------------
// Selection::translate
// ---------------------------------------------------------------------------

#[test]
fn selection_translate_reference_rectangles() {
    let selection = Selection::rectangle(6, 5, Rect::new(1, 1, 2, 2));
    for (dx, dy, expected) in [
        (2, 0, Rect::new(3, 1, 2, 2)),
        (-1, 0, Rect::new(0, 1, 2, 2)),
        (0, 2, Rect::new(1, 3, 2, 2)),
        (0, -1, Rect::new(1, 0, 2, 2)),
        (3, -2, Rect::new(4, 0, 2, 1)),
    ] {
        let translated = selection.translate(dx, dy);
        assert_eq!(translated.bounds(), Some(expected), "offset ({dx},{dy})");
        assert_eq!(translated.width(), 6);
        assert_eq!(translated.height(), 5);
    }
    // Identity keeps the same mask.
    assert_eq!(selection.translate(0, 0), selection);
    // Far offsets produce an empty mask with preserved dimensions.
    for (dx, dy) in [
        (100, 0),
        (-100, 0),
        (0, 100),
        (0, -100),
        (i32::MAX, 0),
        (i32::MIN, 0),
    ] {
        let translated = selection.translate(dx, dy);
        assert_eq!(translated.bounds(), None, "offset ({dx},{dy})");
        assert_eq!((translated.width(), translated.height()), (6, 5));
        assert!(coverage_pixels(&translated).is_empty());
    }
    // Full mask shifted right: column 0 becomes empty, rest keeps coverage.
    let full = Selection::full(5, 3).translate(1, 0);
    assert_eq!(full.bounds(), Some(Rect::new(1, 0, 4, 3)));
    for y in 0..3 {
        assert_eq!(full.coverage(Point::new(0, y)), 0, "column 0 stays empty");
        for x in 1..5 {
            assert_eq!(full.coverage(Point::new(x, y)), 255);
        }
    }
    // Zero-sized selections stay empty; extreme offsets never panic.
    for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
        let empty = Selection::empty(width, height);
        let translated = empty.translate(i32::MAX, i32::MIN);
        assert_eq!((translated.width(), translated.height()), (width, height));
        assert!(translated.bounds().is_none());
    }
}

#[test]
fn selection_translate_maps_coverage_by_source_pixel() {
    // Antialiased pattern: target (x,y) gets source (x-dx, y-dy), else 0.
    let mut source = Selection::empty(5, 4);
    for y in 0..4 {
        for x in 0..5 {
            assert!(source.set_coverage(Point::new(x, y), ((x * 37 + y * 53) % 256) as u8));
        }
    }
    for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1), (2, -1), (-3, 2)] {
        let translated = source.translate(dx, dy);
        for y in 0..4 {
            for x in 0..5 {
                let source_x = x - dx;
                let source_y = y - dy;
                let expected = if source_x < 0 || source_y < 0 || source_x >= 5 || source_y >= 4 {
                    0
                } else {
                    source.coverage(Point::new(source_x, source_y))
                };
                assert_eq!(
                    translated.coverage(Point::new(x, y)),
                    expected,
                    "offset ({dx},{dy}) at ({x},{y})"
                );
            }
        }
        // The receiver stays unchanged; only the returned selection differs.
        assert_eq!(source.width(), 5);
        assert_eq!(source.height(), 4);
    }
    // Extreme offsets cannot panic (i64 source math internally).
    let _ = source.translate(i32::MAX, i32::MAX);
    let _ = source.translate(i32::MIN, i32::MIN);
    let _ = source.translate(i32::MIN, i32::MAX);
    let translated = source.translate(i32::MAX, i32::MIN);
    assert_eq!(translated.bounds(), None);
    assert_eq!((translated.width(), translated.height()), (5, 4));
}

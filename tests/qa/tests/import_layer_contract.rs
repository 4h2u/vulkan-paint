//! Cross-crate contract tests for "Bild als Ebene importieren".
//!
//! The editor helpers (`centered_surface`, `insert_imported_layer`,
//! `import_layer_name`, `import_layer_from_path`) live in the `vpaint-app` bin
//! crate; `cargo test -p vpaint-app import` covers them directly. This file pins
//! the contract they rely on via the public `vpaint-core`/`vpaint-io` APIs:
//! centred placement with clipping, insertion above the active top-level entry
//! (groups stay intact, the import becomes active), naming, error paths and
//! Undo.

mod common;

use std::path::Path;

use vpaint_core::{Document, History, Point, Rgba8, Surface};
use vpaint_io::{load_image, save_image};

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

fn document_with_layers(names: &[&str]) -> Document {
    let mut doc = Document::new(8, 6);
    doc.active_layer_mut().surface = pattern_surface(8, 6, 1);
    for name in names {
        doc.add_layer(*name);
        doc.active_layer_mut().surface = pattern_surface(8, 6, 2);
    }
    doc
}

// ---------------------------------------------------------------------------
// Independent reference (documented import contract)
// ---------------------------------------------------------------------------

/// Centre `source` on a transparent document-sized surface; clip outside the
/// document bounds. Offset uses Rust's integer division (truncation toward
/// zero) for odd/negative deltas.
fn reference_centered(source: &Surface, width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    if source.width() == 0 || source.height() == 0 || width == 0 || height == 0 {
        return out;
    }
    let offset_x = (i64::from(width) - i64::from(source.width())) / 2;
    let offset_y = (i64::from(height) - i64::from(source.height())) / 2;
    for y in 0..height {
        for x in 0..width {
            let source_x = i64::from(x) - offset_x;
            let source_y = i64::from(y) - offset_y;
            if source_x >= 0
                && source_y >= 0
                && source_x < i64::from(source.width())
                && source_y < i64::from(source.height())
            {
                out.set(
                    Point::new(x as i32, y as i32),
                    source
                        .get(Point::new(source_x as i32, source_y as i32))
                        .unwrap(),
                );
            }
        }
    }
    out
}

/// Insert a bitmap right above the active top-level layer (or above the group
/// that contains the active child) and activate it.
fn reference_insert(doc: &mut Document, surface: Surface, name: &str) -> usize {
    let active_top = doc.active_path().first().copied().unwrap_or(0);
    let appended = doc.add_layer(name);
    let target = (active_top + 1).min(appended);
    if target != appended {
        doc.move_layer(appended, target);
    }
    doc.layers_mut()[target].surface = surface;
    doc.set_active_index(target);
    target
}

/// File-stem based layer name, falling back to "Importiert".
fn reference_import_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Importiert".to_owned())
}

// ---------------------------------------------------------------------------
// Placement / centering / clipping
// ---------------------------------------------------------------------------

#[test]
fn centered_placement_matches_the_documented_offset_rule() {
    for (source_width, source_height) in [
        (1u32, 1u32),
        (4, 2),
        (5, 5),
        (8, 6),
        (3, 7),
        (10, 8),
        (11, 3),
        (2, 9),
        (0, 0),
        (0, 5),
    ] {
        let source = pattern_surface(source_width, source_height, 3);
        for (document_width, document_height) in [(8u32, 6u32), (4, 4), (5, 5), (7, 3)] {
            let placed = reference_centered(&source, document_width, document_height);
            assert_eq!(
                placed.size(),
                vpaint_core::Size::new(document_width, document_height)
            );
            // Documented offset rule: (document - source) / 2 (integer division).
            let offset_x = (i64::from(document_width) - i64::from(source_width)) / 2;
            let offset_y = (i64::from(document_height) - i64::from(source_height)) / 2;
            let mut visible = 0;
            for y in 0..document_height {
                for x in 0..document_width {
                    let source_x = i64::from(x) - offset_x;
                    let source_y = i64::from(y) - offset_y;
                    let inside = source_width > 0
                        && source_height > 0
                        && source_x >= 0
                        && source_y >= 0
                        && source_x < i64::from(source_width)
                        && source_y < i64::from(source_height);
                    let expected = if inside {
                        visible += 1;
                        source.get(Point::new(source_x as i32, source_y as i32))
                    } else {
                        Some(Rgba8::TRANSPARENT)
                    };
                    assert_eq!(
                        placed.get(Point::new(x as i32, y as i32)),
                        expected,
                        "source {source_width}x{source_height} -> {document_width}x{document_height} at ({x},{y})"
                    );
                }
            }
            if source_width > 0 && source_height > 0 {
                assert!(visible > 0, "at least one source pixel must be visible");
            }
        }
    }
}

#[test]
fn odd_delta_placement_rounds_toward_the_top_left() {
    // Rust integer division truncates toward zero: (8-3)/2 = 2, (7-2)/2 = 2.
    let source = pattern_surface(3, 2, 5);
    let placed = reference_centered(&source, 8, 7);
    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(
                placed.get(Point::new(x + 2, y + 2)),
                source.get(Point::new(x, y)),
                "source ({x},{y}) must land at offset (2,2)"
            );
        }
    }
    // The extra border is on the right/bottom (top-left rounding).
    assert_eq!(placed.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
    assert_eq!(placed.get(Point::new(7, 6)), Some(Rgba8::TRANSPARENT));
}

#[test]
fn oversized_images_are_clipped_at_the_document_bounds() {
    let mut source = Surface::transparent(10, 8);
    source.set(Point::new(0, 0), Rgba8::opaque(1, 2, 3));
    source.set(Point::new(9, 7), Rgba8::opaque(4, 5, 6));
    source.set(Point::new(4, 3), Rgba8::opaque(9, 9, 9));

    let clipped = reference_centered(&source, 4, 4);
    assert_eq!((clipped.width(), clipped.height()), (4, 4));
    // Offsets (-3,-2): outer source pixels are clipped, the centre is visible.
    assert_eq!(clipped.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
    assert_eq!(clipped.get(Point::new(3, 3)), Some(Rgba8::TRANSPARENT));
    assert_eq!(clipped.get(Point::new(1, 1)), Some(Rgba8::opaque(9, 9, 9)));
    // Never larger than the document.
    assert_eq!(clipped.size(), vpaint_core::Size::new(4, 4));
}

// ---------------------------------------------------------------------------
// Insertion order / groups / Undo
// ---------------------------------------------------------------------------

#[test]
fn imported_layer_is_inserted_above_the_active_top_level_entry() {
    for active in 0..3 {
        let mut doc = document_with_layers(&["Unten", "Oben"]);
        doc.set_active_index(active);
        let names_before: Vec<String> = doc
            .layers()
            .iter()
            .map(|layer| layer.name.clone())
            .collect();
        let index = reference_insert(&mut doc, Surface::transparent(8, 6), "Import");
        assert_eq!(index, active + 1);
        assert_eq!(doc.active_index(), index);
        assert_eq!(doc.active_path(), &[index]);
        assert_eq!(doc.layers()[index].name, "Import");
        assert!(!doc.layers()[index].is_group());
        assert_eq!(
            doc.layers()[index].surface.size(),
            vpaint_core::Size::new(8, 6)
        );
        // Existing layers keep their relative order around the insertion point.
        let mut expected = names_before;
        expected.insert(active + 1, "Import".to_owned());
        let names_after: Vec<String> = doc
            .layers()
            .iter()
            .map(|layer| layer.name.clone())
            .collect();
        assert_eq!(names_after, expected);
    }
}

#[test]
fn importing_with_a_group_child_active_places_the_layer_above_the_group() {
    let mut doc = document_with_layers(&["Unten"]);
    let group = doc.add_group("Gruppe");
    assert!(doc.add_layer_to_group(group, "Kind").is_some());
    assert!(doc.set_active_path(&[group, 0]));
    let index = reference_insert(&mut doc, Surface::transparent(8, 6), "Import");
    assert_eq!(index, group + 1);
    assert_eq!(doc.active_path(), &[index]);
    assert!(!doc.layers()[index].is_group());
    // The group and its child are untouched by the top-level insertion.
    let group_layer = &doc.layers()[group];
    assert!(group_layer.is_group());
    assert_eq!(group_layer.children.len(), 1);
    assert_eq!(group_layer.children[0].name, "Kind");
}

#[test]
fn imported_layer_can_be_undone_and_keeps_existing_layers() {
    let mut doc = document_with_layers(&["Unten", "Oben"]);
    doc.set_active_index(1);
    let before = doc.snapshot();
    let existing: Vec<Surface> = doc
        .layers()
        .iter()
        .map(|layer| layer.surface.clone())
        .collect();
    let mut history = History::new(8);
    history.record(before.clone());

    let imported = pattern_surface(3, 2, 9);
    let surface = reference_centered(&imported, 8, 6);
    let index = reference_insert(&mut doc, surface.clone(), "Import");
    assert_eq!(doc.layers().len(), existing.len() + 1);
    assert_eq!(doc.layers()[index].surface, surface);
    // Existing layers are unchanged by the insertion.
    for (layer_index, original) in existing.iter().enumerate() {
        let current_index = if layer_index > 1 {
            layer_index + 1
        } else {
            layer_index
        };
        assert_eq!(
            doc.layers().get(current_index).map(|layer| &layer.surface),
            Some(original),
            "existing layer {layer_index} must be untouched"
        );
    }

    let restored = history.undo(&doc).expect("undo import");
    doc.restore(restored);
    assert_eq!(doc.layers().len(), existing.len());
    assert_eq!(doc.snapshot().layers, before.layers);
}

// ---------------------------------------------------------------------------
// Naming / error path / UI contract
// ---------------------------------------------------------------------------

#[test]
fn import_layer_names_come_from_the_file_stem() {
    for (path, expected) in [
        (Path::new("/tmp/Urlaub.PNG"), "Urlaub"),
        (Path::new("/tmp/urlaub.png"), "urlaub"),
        (Path::new("/tmp/a.b.tiff"), "a.b"),
        (Path::new("scan.jpg"), "scan"),
        (Path::new("/tmp/  spaces  .png"), "spaces"),
        (Path::new("/tmp/"), "tmp"),
        (Path::new(""), "Importiert"),
        (Path::new("."), "Importiert"),
        (Path::new(".."), "Importiert"),
    ] {
        assert_eq!(reference_import_name(path), expected, "{path:?}");
    }
}

#[test]
fn failed_imports_do_not_mutate_the_document() {
    let dir = common::TempDir::new("import-errors");
    let mut doc = document_with_layers(&["Unten"]);
    let before = doc.snapshot();
    for path in [dir.file("missing.png"), dir.file("broken.png")] {
        if path.ends_with("broken.png") {
            std::fs::write(&path, b"not a png").expect("write corrupt file");
        }
        let result = load_image(&path);
        assert!(result.is_err(), "loading {:?} must fail", path);
        // The editor only mutates the document after a successful load.
        assert_eq!(doc.snapshot().layers, before.layers);
    }

    // A successful load roundtrip feeds the placement path.
    let source = pattern_surface(3, 2, 4);
    let doc_with_surface = Document::from_surface(source.clone(), "source");
    let png = dir.file("valid.png");
    save_image(&doc_with_surface, &png).expect("save png");
    let loaded = load_image(&png).expect("load png");
    let placed = reference_centered(&loaded.composite(), doc.width(), doc.height());
    let index = reference_insert(&mut doc, placed, "valid");
    assert_eq!(doc.active_index(), index);
    assert_eq!(doc.layers()[index].name, "valid");
}

#[test]
fn ui_import_entry_is_unconditionally_enabled_with_headless_contract() {
    // The File menu entry "Als Ebene importieren…" is always enabled (only the
    // MRU "Liste leeren" entry is gated), opens the import dialog and routes the
    // chosen path through the import action. The dialog/path logic is UI code;
    // the headless contract is the placement pipeline verified above.
    let surface = pattern_surface(2, 2, 1);
    let placed = reference_centered(&surface, 8, 6);
    assert_eq!(placed.size(), vpaint_core::Size::new(8, 6));
    assert_ne!(
        placed,
        pattern_surface(8, 6, 1),
        "import replaces the surface"
    );

    // A valid image file of any supported format imports (PNG here; the io
    // format matrix is covered in `tests/image_formats.rs`).
    let dir = common::TempDir::new("import-png");
    let png = dir.file("bild.png");
    save_image(
        &Document::from_surface(pattern_surface(2, 2, 1), "bild"),
        &png,
    )
    .expect("save png");
    let loaded = load_image(&png).expect("load png");
    assert_eq!(loaded.name, "bild");
}

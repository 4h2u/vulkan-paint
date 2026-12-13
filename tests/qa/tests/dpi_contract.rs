//! Cross-crate tests: document resolution (DPI) metadata.
//!
//! Core: `DPI_DEFAULT`/`DPI_MIN`/`DPI_MAX`, `sanitize_dpi`, constructors,
//! `set_dpi`, snapshots/history and image operations preserving DPI. IO: project
//! schema v1 stores no resolution (loads at 96 dpi, extra fields ignored), schema
//! v2 stores optional `dpi_x`/`dpi_y` (default 96, invalid values clamped,
//! non-float values are a schema error) and custom DPI forces v2 on save.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use serde_json::{Value, json};
use vpaint_core::{
    CanvasAnchor, DPI_DEFAULT, DPI_MAX, DPI_MIN, Document, History, Layer, Point, Rect, Rgba8,
    Selection, Surface,
};
use vpaint_io::{
    IoError, PROJECT_FILE_VERSION, PROJECT_FILE_VERSION_V1, load_project, save_project,
};

fn pattern(width: u32, height: u32, seed: u8) -> Surface {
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

fn save_project_json(doc: &Document, dir: &TempDir, name: &str) -> (PathBuf, Value) {
    let path = dir.file(name);
    save_project(doc, &path).expect("save project");
    let value: Value =
        serde_json::from_slice(&fs::read(&path).expect("read project")).expect("project json");
    (path, value)
}

fn write_project_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec_pretty(value).expect("serialize")).expect("write project");
}

fn downcast_io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got: {other:?}"))
}

// ---------------------------------------------------------------------------
// Core defaults / sanitizing
// ---------------------------------------------------------------------------

#[test]
fn dpi_constants_defaults_and_sanitizing() {
    assert_eq!(DPI_DEFAULT, 96.0);
    assert_eq!(DPI_MIN, 1.0);
    assert_eq!(DPI_MAX, 1000.0);
    // Every constructor starts at the 96 DPI default.
    for doc in [
        Document::new(4, 3),
        Document::from_surface(Surface::transparent(4, 3), "surface"),
        Document::from_layers(
            4,
            3,
            "layers",
            vec![Layer::new(1, "L", Surface::transparent(4, 3))],
        )
        .expect("document"),
    ] {
        assert_eq!(doc.dpi(), (DPI_DEFAULT, DPI_DEFAULT));
        assert_eq!((doc.dpi_x(), doc.dpi_y()), (DPI_DEFAULT, DPI_DEFAULT));
    }
    // `new_with_dpi` sanitizes both axes independently.
    let custom = Document::new_with_dpi(5, 4, 300.0, 150.0);
    assert_eq!(custom.dpi(), (300.0, 150.0));
    let clamped = Document::new_with_dpi(5, 4, 0.0, 5000.0);
    assert_eq!(clamped.dpi(), (DPI_MIN, DPI_MAX));
    let nan = Document::new_with_dpi(5, 4, f32::NAN, f32::NAN);
    assert_eq!(nan.dpi(), (DPI_DEFAULT, DPI_DEFAULT));
    let infinite = Document::new_with_dpi(2, 2, f32::INFINITY, f32::NEG_INFINITY);
    assert_eq!(infinite.dpi(), (DPI_MAX, DPI_MIN));

    // set_dpi clamps/repairs and never touches pixels, size or layer count.
    let mut doc = Document::new(3, 2);
    doc.active_layer_mut().surface = pattern(3, 2, 5);
    let pixels = doc.active_layer().surface.clone();
    doc.set_dpi(f32::NAN, 0.5);
    assert_eq!(doc.dpi(), (DPI_DEFAULT, DPI_MIN));
    doc.set_dpi(1000.0, 72.5);
    assert_eq!(doc.dpi(), (DPI_MAX, 72.5));
    assert_eq!(doc.active_layer().surface, pixels);
    assert_eq!(doc.size(), vpaint_core::Size::new(3, 2));
    assert_eq!(doc.total_layer_count(), 1);
}

#[test]
fn dpi_survives_snapshots_and_invalid_snapshots_are_repaired() {
    let mut doc = Document::new(4, 4);
    doc.set_dpi(300.0, 150.0);
    let snapshot = doc.snapshot();
    assert_eq!((snapshot.dpi_x, snapshot.dpi_y), (300.0, 150.0));
    doc.set_dpi(72.0, 72.0);
    doc.restore(snapshot);
    assert_eq!(doc.dpi(), (300.0, 150.0));

    // Invalid values in old/hand-written snapshots are sanitized on restore.
    let mut snapshot = doc.snapshot();
    snapshot.dpi_x = f32::NAN;
    snapshot.dpi_y = 0.0;
    doc.restore(snapshot);
    assert_eq!(doc.dpi(), (DPI_DEFAULT, DPI_MIN));

    // DPI is independent of size snapshots: resizing keeps the snapshot DPI.
    let mut doc = Document::new_with_dpi(8, 6, 200.0, 100.0);
    let before = doc.snapshot();
    assert!(doc.resize_image(4, 3, vpaint_core::ResampleFilter::Bilinear));
    doc.restore(before);
    assert_eq!(doc.dpi(), (200.0, 100.0));
    assert_eq!(doc.size(), vpaint_core::Size::new(8, 6));
}

#[test]
fn history_undo_and_redo_restore_dpi() {
    let mut doc = Document::new_with_dpi(3, 3, 300.0, 200.0);
    let mut history = History::new(4);
    history.record(doc.snapshot());
    doc.set_dpi(72.0, 96.0);
    history.record(doc.snapshot());
    doc.set_dpi(600.0, 600.0);

    let snapshot = history.undo(&doc).expect("undo DPI change");
    doc.restore(snapshot);
    assert_eq!(doc.dpi(), (72.0, 96.0));
    let snapshot = history.undo(&doc).expect("undo to initial DPI");
    doc.restore(snapshot);
    assert_eq!(doc.dpi(), (300.0, 200.0));
    let snapshot = history.redo(&doc).expect("redo DPI change");
    doc.restore(snapshot);
    assert_eq!(doc.dpi(), (72.0, 96.0));
}

// ---------------------------------------------------------------------------
// Operations preserve DPI
// ---------------------------------------------------------------------------

#[test]
fn image_and_layer_operations_preserve_dpi() {
    let mut doc = Document::new_with_dpi(8, 6, 300.0, 150.0);
    doc.active_layer_mut().surface = pattern(8, 6, 3);
    doc.set_selection(Some(Selection::rectangle(8, 6, Rect::new(1, 1, 3, 3))));

    let operations: Vec<(&str, bool)> = vec![
        (
            "resize_image",
            doc.resize_image(5, 4, vpaint_core::ResampleFilter::Bilinear),
        ),
        (
            "resize_canvas_anchored",
            doc.resize_canvas_anchored(9, 7, CanvasAnchor::Center),
        ),
        (
            "resize_canvas_with_fill",
            doc.resize_canvas_anchored_with_fill(8, 6, CanvasAnchor::TopLeft, Rgba8::RED),
        ),
        ("rotate_90_cw", doc.rotate_90_cw()),
        ("rotate_90_ccw", doc.rotate_90_ccw()),
        ("rotate", doc.rotate(37.0)),
        ("flip_horizontal", doc.flip_horizontal()),
        ("flip_vertical", doc.flip_vertical()),
        (
            "transform_active_layer",
            doc.transform_active_layer(45.0, 1.5),
        ),
        ("rotate_active_layer", doc.rotate_active_layer(90.0)),
        ("flip_active_layer", doc.flip_active_layer_horizontal()),
        ("invert_selection", doc.invert_selection()),
        ("select_rect", {
            doc.select_rect(Rect::new(0, 0, 2, 2));
            true
        }),
    ];
    for (name, changed) in operations {
        assert!(changed, "{name} should report a change");
        assert_eq!(doc.dpi(), (300.0, 150.0), "{name} must preserve DPI");
    }

    // Layer structure operations keep the resolution too.
    let _extra = doc.add_layer("Oben");
    assert_eq!(doc.dpi(), (300.0, 150.0), "add_layer");
    let group = doc.add_group("Gruppe");
    assert_eq!(doc.dpi(), (300.0, 150.0), "add_group");
    assert!(doc.add_layer_to_group(group, "Kind").is_some());
    assert_eq!(doc.dpi(), (300.0, 150.0), "add_layer_to_group");
    doc.flatten();
    assert_eq!(doc.dpi(), (300.0, 150.0), "flatten");
    if doc.layers().len() > 1 {
        let last = doc.layers().len() - 1;
        assert!(doc.remove_layer(last));
        assert_eq!(doc.dpi(), (300.0, 150.0), "remove_layer");
    }
}

// ---------------------------------------------------------------------------
// Project schema v1 / v2
// ---------------------------------------------------------------------------

#[test]
fn project_v1_has_no_resolution_and_loads_at_96_dpi() {
    let dir = TempDir::new("dpi-v1");
    let doc = Document::new(4, 3); // default 96 DPI, group-free -> v1
    let (path, mut value) = save_project_json(&doc, &dir, "flat.vpaint");
    assert_eq!(value["version"], json!(PROJECT_FILE_VERSION_V1));
    assert!(value.get("dpi_x").is_none() && value.get("dpi_y").is_none());
    // Even if a hand-written v1 file carries resolution fields, they are ignored.
    value["dpi_x"] = json!(300.0);
    value["dpi_y"] = json!(150.0);
    write_project_json(&path, &value);
    let loaded = load_project(&path).expect("load v1");
    assert_eq!(loaded.dpi(), (DPI_DEFAULT, DPI_DEFAULT));
    assert_eq!(loaded.size(), vpaint_core::Size::new(4, 3));
}

#[test]
fn project_v2_roundtrips_custom_dpi_and_defaults_missing_fields_to_96() {
    let dir = TempDir::new("dpi-v2");
    let doc = Document::new_with_dpi(5, 4, 300.0, 150.0);
    let (path, value) = save_project_json(&doc, &dir, "custom.vpaint");
    assert_eq!(value["version"], json!(PROJECT_FILE_VERSION));
    assert_eq!(value["dpi_x"], json!(300.0));
    assert_eq!(value["dpi_y"], json!(150.0));
    let loaded = load_project(&path).expect("load v2");
    assert_eq!(loaded.dpi(), (300.0, 150.0));
    assert_eq!(loaded.size(), vpaint_core::Size::new(5, 4));

    // Fractional DPI roundtrips exactly (documented f32 fields).
    let fractional = Document::new_with_dpi(3, 2, 72.5, 144.25);
    let (path, _) = save_project_json(&fractional, &dir, "fractional.vpaint");
    assert_eq!(
        load_project(&path).expect("load fractional").dpi(),
        (72.5, 144.25)
    );

    // Groups also keep the custom DPI.
    let mut grouped = Document::new_with_dpi(6, 5, 200.0, 100.0);
    let group = grouped.add_group("Gruppe");
    assert!(grouped.add_layer_to_group(group, "Kind").is_some());
    let (path, value) = save_project_json(&grouped, &dir, "grouped.vpaint");
    assert_eq!(value["version"], json!(PROJECT_FILE_VERSION));
    assert_eq!(
        load_project(&path).expect("load grouped").dpi(),
        (200.0, 100.0)
    );

    // Removing the optional fields from a v2 file defaults to 96 DPI.
    let mut value = value;
    value.as_object_mut().expect("object").remove("dpi_x");
    value.as_object_mut().expect("object").remove("dpi_y");
    let stripped = dir.file("stripped.vpaint");
    write_project_json(&stripped, &value);
    assert_eq!(
        load_project(&stripped).expect("load stripped").dpi(),
        (DPI_DEFAULT, DPI_DEFAULT)
    );
}

#[test]
fn custom_dpi_forces_schema_v2_even_without_groups() {
    let dir = TempDir::new("dpi-forces-v2");
    let flat_default = Document::new(4, 4);
    let (_, value) = save_project_json(&flat_default, &dir, "default.vpaint");
    assert_eq!(value["version"], json!(PROJECT_FILE_VERSION_V1));

    let mut flat_custom = Document::new(4, 4);
    flat_custom.set_dpi(DPI_DEFAULT + 1.0, 72.0);
    let (path, value) = save_project_json(&flat_custom, &dir, "custom.vpaint");
    assert_eq!(value["version"], json!(PROJECT_FILE_VERSION));
    assert_eq!(value["dpi_x"], json!(97.0));
    assert_eq!(value["dpi_y"], json!(72.0));
    assert_eq!(load_project(&path).expect("load").dpi(), (97.0, 72.0));

    // Only the Y axis deviating also forces v2.
    let mut y_only = Document::new(4, 4);
    y_only.set_dpi(DPI_DEFAULT, 150.0);
    let (_, value) = save_project_json(&y_only, &dir, "y.vpaint");
    assert_eq!(value["version"], json!(PROJECT_FILE_VERSION));
    assert_eq!(value["dpi_y"], json!(150.0));
}

#[test]
fn project_dpi_is_clamped_on_load_and_non_float_values_are_schema_errors() {
    let dir = TempDir::new("dpi-invalid");
    let doc = Document::new_with_dpi(5, 4, 300.0, 150.0);
    let (path, value) = save_project_json(&doc, &dir, "invalid.vpaint");

    // Out-of-range values are clamped on load.
    let mut clamped = value.clone();
    clamped["dpi_x"] = json!(5000.0);
    clamped["dpi_y"] = json!(-3.0);
    let clamped_path = dir.file("clamped.vpaint");
    write_project_json(&clamped_path, &clamped);
    assert_eq!(
        load_project(&clamped_path).expect("load clamped").dpi(),
        (DPI_MAX, DPI_MIN)
    );

    // Non-numeric DPI values are rejected as schema/JSON errors, never a panic.
    let mut broken = value;
    broken["dpi_x"] = json!("not-a-number");
    let broken_path = dir.file("broken.vpaint");
    write_project_json(&broken_path, &broken);
    let error = load_project(&broken_path).expect_err("non-float DPI must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::ProjectJson { .. }
    ));
    assert!(path.is_file());
}

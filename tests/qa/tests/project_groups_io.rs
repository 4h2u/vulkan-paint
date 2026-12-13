//! Cross-crate tests: `.vpaint` project schema v2 with layer groups.
//!
//! Covers the v2 round trip (group tree, metadata, pixel losslessness), the
//! `kind`-tagged JSON schema, empty/hidden groups, the one-nesting-level rule
//! (nested groups are rejected with a clear error), v1 backward compatibility
//! for group-free documents and the malformed-input error paths.

mod common;

use std::fs;
use std::path::PathBuf;

use common::TempDir;
use vpaint_core::{Document, Layer, Point, Rgba8, Surface};
use vpaint_io::{
    IoError, PROJECT_FILE_VERSION, PROJECT_FILE_VERSION_V1, load_project, save_project,
};

const PNG_SIGNATURE_B64_PREFIX: &str = "iVBORw0KGgo";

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

/// Bitmap + group (two children) + bitmap, with metadata set for every node.
fn grouped_document() -> Document {
    let width = 4;
    let height = 3;

    let mut background = Layer::new(1, "Background", pattern_surface(width, height, 3));
    background.opacity = 0.9;

    let mut group = Layer::group(
        2,
        "Folder",
        width,
        height,
        vec![
            {
                let mut child = Layer::new(10, "red", pattern_surface(width, height, 7));
                child.visible = false;
                child.opacity = 0.5;
                child.blend_mode = vpaint_core::BlendMode::Add;
                child
            },
            {
                let mut child = Layer::new(11, "blue", pattern_surface(width, height, 9));
                child.opacity = 0.75;
                child.blend_mode = vpaint_core::BlendMode::Multiply;
                child
            },
        ],
    );
    group.visible = true;
    group.opacity = 0.4;
    group.blend_mode = vpaint_core::BlendMode::Screen;

    let mut top = Layer::new(3, "Top", pattern_surface(width, height, 13));
    top.blend_mode = vpaint_core::BlendMode::Overlay;
    top.opacity = 0.6;

    Document::from_layers(
        width,
        height,
        "Gruppenprojekt",
        vec![background, group, top],
    )
    .expect("document")
}

fn write_json(dir: &TempDir, name: &str, value: &serde_json::Value) -> PathBuf {
    let path = dir.file(name);
    fs::write(&path, serde_json::to_vec(value).unwrap()).expect("write json fixture");
    path
}

fn downcast_io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got: {other:?}"))
}

#[test]
fn v2_group_roundtrip_preserves_tree_metadata_and_pixels() {
    let dir = TempDir::new("v2-roundtrip");
    let path = dir.file("grouped.vpaint");
    let doc = grouped_document();

    save_project(&doc, &path).expect("save v2");
    let loaded = load_project(&path).expect("load v2");

    assert_eq!(loaded.name, "Gruppenprojekt");
    assert_eq!(loaded.size(), doc.size());
    assert_eq!(loaded.layer_count(), 3);
    assert_eq!(loaded.total_layer_count(), doc.total_layer_count());

    // Top-level bitmap metadata + pixels.
    assert_eq!(loaded.layers()[0].id, 1);
    assert_eq!(loaded.layers()[0].name, "Background");
    assert!((loaded.layers()[0].opacity - 0.9).abs() < 1e-6);
    assert_eq!(loaded.layers()[0].surface, doc.layers()[0].surface);

    // Group metadata.
    let group = &loaded.layers()[1];
    assert!(group.is_group());
    assert_eq!(group.id, 2);
    assert_eq!(group.name, "Folder");
    assert!(group.visible);
    assert!((group.opacity - 0.4).abs() < 1e-6);
    assert_eq!(group.blend_mode, vpaint_core::BlendMode::Screen);
    assert_eq!(
        group.surface,
        Surface::transparent(4, 3),
        "placeholder surface"
    );
    assert_eq!(group.children.len(), 2);

    // Child metadata + pixels (lossless PNG per child).
    let red = &group.children[0];
    assert_eq!((red.id, red.name.as_str()), (10, "red"));
    assert!(!red.visible);
    assert!((red.opacity - 0.5).abs() < 1e-6);
    assert_eq!(red.blend_mode, vpaint_core::BlendMode::Add);
    assert_eq!(red.surface, doc.layers()[1].children[0].surface);
    let blue = &group.children[1];
    assert_eq!((blue.id, blue.name.as_str()), (11, "blue"));
    assert_eq!(blue.blend_mode, vpaint_core::BlendMode::Multiply);
    assert_eq!(blue.surface, doc.layers()[1].children[1].surface);

    // Top bitmap + whole composite stay identical.
    assert_eq!(
        loaded.layers()[2].blend_mode,
        vpaint_core::BlendMode::Overlay
    );
    assert_eq!(loaded.layers()[2].surface, doc.layers()[2].surface);
    assert_eq!(
        loaded.composite(),
        doc.composite(),
        "composite must be preserved"
    );
    // The active path points at a valid node.
    assert!(!loaded.active_path().is_empty());
}

#[test]
fn v2_json_schema_uses_kind_entries_and_plain_children() {
    let dir = TempDir::new("v2-schema");
    let path = dir.file("schema.vpaint");
    save_project(&grouped_document(), &path).expect("save");

    let raw = fs::read(&path).expect("read");
    assert!(raw.ends_with(b"\n"), "project files end with a newline");
    let value: serde_json::Value = serde_json::from_slice(&raw).expect("json");
    assert_eq!(value["version"], serde_json::json!(PROJECT_FILE_VERSION));
    assert_eq!(value["version"], serde_json::json!(2));

    let entries = value["layers"].as_array().expect("layers array");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["kind"], serde_json::json!("layer"));
    assert_eq!(entries[2]["kind"], serde_json::json!("layer"));
    assert_eq!(entries[1]["kind"], serde_json::json!("group"));
    assert_eq!(entries[1]["name"], serde_json::json!("Folder"));
    assert_eq!(entries[1]["blend_mode"], serde_json::json!("screen"));
    assert_eq!(entries[1]["opacity"], serde_json::json!(0.4));

    let children = entries[1]["children"].as_array().expect("children array");
    assert_eq!(children.len(), 2);
    for child in children {
        // v2 writes plain bitmap child entries (no `kind` tag) with a PNG payload.
        assert!(child.get("kind").is_none(), "child must be plain: {child}");
        let payload = child["png_base64"].as_str().expect("png_base64");
        assert!(payload.starts_with(PNG_SIGNATURE_B64_PREFIX));
    }
    assert_eq!(children[0]["blend_mode"], serde_json::json!("add"));
    assert_eq!(children[1]["blend_mode"], serde_json::json!("multiply"));
}

#[test]
fn group_free_documents_stay_v1_compatible() {
    let dir = TempDir::new("v1-still");
    let path = dir.file("flat.vpaint");
    let mut doc = Document::new(3, 2);
    doc.active_layer_mut().surface = pattern_surface(3, 2, 1);
    doc.add_layer("paint");
    doc.active_layer_mut().surface = pattern_surface(3, 2, 2);

    save_project(&doc, &path).expect("save flat");
    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
    assert_eq!(
        raw["version"],
        serde_json::json!(PROJECT_FILE_VERSION_V1),
        "group-free documents stay schema v1"
    );
    for entry in raw["layers"].as_array().expect("layers") {
        assert!(entry.get("kind").is_none(), "v1 entries have no kind");
    }

    // A handcrafted v1 file (version edited, schema unchanged) still loads.
    let mut v1 = raw.clone();
    v1["name"] = serde_json::json!("v1-heritage");
    let heritage = write_json(&dir, "heritage.vpaint", &v1);
    let loaded = load_project(&heritage).expect("load handcrafted v1");
    assert_eq!(loaded.name, "v1-heritage");
    assert_eq!(loaded.layer_count(), 2);
    assert!(loaded.layers().iter().all(|layer| !layer.is_group()));
    assert_eq!(loaded.composite(), doc.composite());
}

#[test]
fn empty_and_hidden_groups_roundtrip() {
    let dir = TempDir::new("v2-empty");
    let path = dir.file("empty.vpaint");
    let mut doc = Document::new(3, 3);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    let index = doc.add_group("Empty");
    doc.layers_mut()[index].visible = false;
    doc.layers_mut()[index].opacity = 0.25;
    doc.layers_mut()[index].blend_mode = vpaint_core::BlendMode::Difference;

    save_project(&doc, &path).expect("save empty group");
    let loaded = load_project(&path).expect("load empty group");
    assert_eq!(loaded.layer_count(), 2);
    let group = &loaded.layers()[1];
    assert!(group.is_group());
    assert!(group.children.is_empty());
    assert!(!group.visible);
    assert!((group.opacity - 0.25).abs() < 1e-6);
    assert_eq!(group.blend_mode, vpaint_core::BlendMode::Difference);
    assert_eq!(loaded.composite(), doc.composite());
}

#[test]
fn nested_groups_are_rejected_with_a_clear_error() {
    let dir = TempDir::new("v2-nested");
    let path = write_json(
        &dir,
        "nested.vpaint",
        &serde_json::json!({
            "version": 2,
            "width": 2,
            "height": 2,
            "name": "nested",
            "layers": [{
                "kind": "group",
                "id": 1,
                "name": "outer",
                "visible": true,
                "opacity": 1.0,
                "blend_mode": "normal",
                "children": [{
                    "id": 2,
                    "name": "inner",
                    "visible": true,
                    "opacity": 1.0,
                    "blend_mode": "normal",
                    "children": []
                }]
            }]
        }),
    );
    let error = load_project(&path).expect_err("nested groups must be rejected");
    match downcast_io_error(error) {
        IoError::NestedGroup { path } => {
            assert!(
                path.contains("children"),
                "error path should point at the nested child, got {path}"
            );
        }
        other => panic!("expected NestedGroup, got {other:?}"),
    }
}

#[test]
fn group_child_payload_errors_are_reported() {
    let dir = TempDir::new("v2-bad-child");
    let empty = serde_json::json!([]);

    // Invalid Base64 in a child.
    let path = write_json(
        &dir,
        "bad64.vpaint",
        &serde_json::json!({
            "version": 2, "width": 2, "height": 2, "name": "bad64",
            "layers": [{
                "kind": "group", "id": 1, "name": "g", "visible": true,
                "opacity": 1.0, "blend_mode": "normal",
                "children": [{
                    "id": 2, "name": "c", "visible": true, "opacity": 1.0,
                    "blend_mode": "normal", "png_base64": "!!! not base64 !!!"
                }]
            }]
        }),
    );
    let error = load_project(&path).expect_err("invalid base64 child must fail");
    match downcast_io_error(error) {
        IoError::InvalidBase64 { path, .. } => assert!(path.contains("children[0]")),
        other => panic!("expected InvalidBase64, got {other:?}"),
    }

    // Valid Base64 that is not a PNG (payload of "hello").
    let path = write_json(
        &dir,
        "notpng.vpaint",
        &serde_json::json!({
            "version": 2, "width": 2, "height": 2, "name": "notpng",
            "layers": [{
                "kind": "group", "id": 1, "name": "g", "visible": true,
                "opacity": 1.0, "blend_mode": "normal",
                "children": [{
                    "id": 2, "name": "c", "visible": true, "opacity": 1.0,
                    "blend_mode": "normal", "png_base64": "aGVsbG8="
                }]
            }]
        }),
    );
    let error = load_project(&path).expect_err("non-PNG child must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::LayerDecode { .. }
    ));

    // A child PNG that does not match the document dimensions.
    let small = dir.file("small.vpaint");
    let mut small_doc = Document::new(1, 1);
    small_doc.active_layer_mut().surface.fill(Rgba8::RED);
    save_project(&small_doc, &small).expect("save small");
    let small_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&small).expect("read")).expect("json");
    let payload = small_value["layers"][0]["png_base64"]
        .as_str()
        .expect("payload")
        .to_owned();
    let path = write_json(
        &dir,
        "mismatch.vpaint",
        &serde_json::json!({
            "version": 2, "width": 2, "height": 2, "name": "mismatch",
            "layers": [{
                "kind": "group", "id": 1, "name": "g", "visible": true,
                "opacity": 1.0, "blend_mode": "normal",
                "children": [{
                    "id": 2, "name": "c", "visible": true, "opacity": 1.0,
                    "blend_mode": "normal", "png_base64": payload
                }]
            }]
        }),
    );
    let error = load_project(&path).expect_err("child size mismatch must fail");
    match downcast_io_error(error) {
        IoError::LayerSizeMismatch {
            expected_width,
            expected_height,
            found_width,
            found_height,
            ..
        } => {
            assert_eq!((expected_width, expected_height), (2, 2));
            assert_eq!((found_width, found_height), (1, 1));
        }
        other => panic!("expected LayerSizeMismatch, got {other:?}"),
    }

    // Unsupported schema version.
    let path = write_json(
        &dir,
        "v3.vpaint",
        &serde_json::json!({"version": 3, "width": 1, "height": 1, "name": "x", "layers": empty}),
    );
    match downcast_io_error(load_project(&path).expect_err("v3 must fail")) {
        IoError::UnsupportedProjectVersion { found, supported } => {
            assert_eq!((found, supported), (3, PROJECT_FILE_VERSION));
        }
        other => panic!("expected UnsupportedProjectVersion, got {other:?}"),
    }
}

#[test]
fn v2_group_project_save_is_atomic() {
    let dir = TempDir::new("v2-atomic");
    let path = dir.file("atomic.vpaint");
    save_project(&grouped_document(), &path).expect("first save");
    save_project(&grouped_document(), &path).expect("second save");
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries.len(), 1, "no temporary files must be left behind");
}

#[test]
fn group_document_undo_keeps_the_tree_intact() {
    use vpaint_core::History;

    let mut doc = grouped_document();
    let mut history = History::new(8);
    let before = doc.snapshot();
    history.record(before.clone());
    assert!(doc.ungroup(1));
    assert_eq!(doc.total_layer_count(), 4);
    let previous = history.undo(&doc).expect("undo ungroup");
    doc.restore(previous);
    assert_eq!(doc.total_layer_count(), 5);
    assert_eq!(doc.snapshot().layers, before.layers);
    assert!(doc.layers()[1].is_group());
}

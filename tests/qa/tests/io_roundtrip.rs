//! Cross-crate tests: image and `.vpaint` project round trips.
//!
//! These exercise `vpaint-io` through its public API together with the
//! `vpaint-core` document model, i.e. the exact path the editor uses for
//! Open/Save. Pixel equality is asserted strictly for PNG and the project
//! format (both are lossless); composite equality is asserted after flattening.

mod common;

use std::fs;
use std::path::PathBuf;

use common::TempDir;
use vpaint_core::{BlendMode, Document, Layer, Point, Rgba8, Surface};
use vpaint_io::{
    IoError, MAX_DECODED_BYTES, MAX_IMAGE_DIMENSION, PROJECT_FILE_VERSION, PROJECT_FILE_VERSION_V1,
    load_image, load_project, save_image, save_project,
};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// Base64 of the PNG signature — every `png_base64` payload must start with it.
const PNG_SIGNATURE_B64_PREFIX: &str = "iVBORw0KGgo";

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// 5x4 surface with alpha variation and one fully transparent pixel.
///
/// The fully transparent pixel keeps a non-zero RGB value on purpose: the
/// project format must preserve it exactly, while a flattened PNG export is
/// allowed to normalise it (fully transparent pixels are invisible and
/// `blend_over` short-circuits `src.a == 0`).
fn patterned_surface(width: u32, height: u32) -> Surface {
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let alpha = if x == width - 1 && y == height - 1 {
                0
            } else {
                (x * 37 + y * 61 + 40) as u8
            };
            pixels.push(Rgba8::new(
                (x * 53 + 20) as u8,
                (y * 71 + 30) as u8,
                ((x + y) * 29 + 10) as u8,
                alpha,
            ));
        }
    }
    Surface::from_pixels(width, height, pixels).expect("patterned surface")
}

/// Like [`patterned_surface`] but every pixel is at least partially opaque.
///
/// Only such pixels are visible, so a flattened PNG export must reproduce them
/// bit-exactly (PNG is lossless).
fn visible_pattern_surface(width: u32, height: u32) -> Surface {
    let mut surface = patterned_surface(width, height);
    for pixel in surface.pixels_mut() {
        if pixel.a == 0 {
            pixel.a = 1;
        }
    }
    surface
}

/// Document with three layers covering metadata, opacity, blend mode and
/// visibility combinations.
fn layered_document() -> Document {
    let width = 5;
    let height = 4;

    let mut background = Layer::new(1, "Background", Surface::new(width, height, Rgba8::BLACK));
    background.opacity = 1.0;

    let mut paint = Layer::new(2, "Paint", patterned_surface(width, height));
    paint.blend_mode = BlendMode::Multiply;
    paint.opacity = 0.6;

    let mut hidden = Layer::new(3, "Hidden", patterned_surface(width, height));
    hidden.blend_mode = BlendMode::Add;
    hidden.opacity = 0.0;
    hidden.visible = false;

    Document::from_layers(width, height, "QA-Projekt", vec![background, paint, hidden])
        .expect("layered document")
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

// ---------------------------------------------------------------------------
// PNG round trip
// ---------------------------------------------------------------------------

#[test]
fn png_roundtrip_is_lossless_and_names_document_from_file_stem() {
    let dir = TempDir::new("png-roundtrip");
    let path = dir.file("photo.png");
    let surface = visible_pattern_surface(5, 4);
    let doc = Document::from_surface(surface.clone(), "original-name");

    save_image(&doc, &path).expect("save png");
    let raw = fs::read(&path).expect("read png");
    assert!(
        raw.starts_with(&PNG_SIGNATURE),
        "saved file must be a real PNG (magic bytes)"
    );

    let loaded = load_image(&path).expect("load png");
    assert_eq!((loaded.width(), loaded.height()), (5, 4));
    assert_eq!(
        loaded.name, "photo",
        "document name comes from the file stem"
    );
    assert_eq!(loaded.layers().len(), 1, "flat images load as one layer");
    assert_eq!(
        loaded.layers()[0].surface,
        surface,
        "PNG export/import must preserve every visible pixel and alpha value exactly"
    );
}

#[test]
fn png_export_may_normalise_fully_transparent_pixel_rgb() {
    // Documented limitation: `save_image` writes the composite, and compositing
    // short-circuits fully transparent source pixels. The alpha stays 0 (the
    // pixel is invisible); its RGB is not part of the exported contract.
    let dir = TempDir::new("png-transparent");
    let path = dir.file("transparent.png");
    let mut surface = Surface::transparent(2, 2);
    surface.set(Point::new(0, 0), Rgba8::new(200, 100, 50, 0));
    let doc = Document::from_surface(surface, "transparent");
    save_image(&doc, &path).expect("save png");
    let loaded = load_image(&path).expect("load png");
    let pixel = loaded.layers()[0].surface.get(Point::new(0, 0)).unwrap();
    assert_eq!(
        pixel.a, 0,
        "fully transparent pixels stay fully transparent"
    );
}

#[test]
fn png_export_flattens_layers_to_the_visible_composite() {
    let dir = TempDir::new("png-flatten");
    let path = dir.file("flatten.png");
    let mut doc = Document::new(4, 3);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.add_layer("Red");
    doc.active_layer_mut()
        .surface
        .fill(Rgba8::opaque(255, 0, 0));
    doc.add_layer("Half blue");
    doc.active_layer_mut()
        .surface
        .fill(Rgba8::opaque(0, 0, 255));
    doc.active_layer_mut().opacity = 0.5;
    let expected = doc.composite();

    save_image(&doc, &path).expect("save png");
    let loaded = load_image(&path).expect("load png");
    assert_eq!(loaded.layers().len(), 1);
    assert_eq!(
        loaded.layers()[0].surface,
        expected,
        "exported PNG must equal the CPU composite of all visible layers"
    );
}

#[test]
fn load_image_detects_format_from_content_not_extension() {
    let dir = TempDir::new("png-sniff");
    let png_path = dir.file("source.png");
    let disguised = dir.file("disguised.dat");
    save_image(&patterned_document(), &png_path).expect("save png");
    fs::copy(&png_path, &disguised).expect("copy png");

    let loaded = load_image(&disguised).expect("content sniffing must accept the PNG");
    assert_eq!((loaded.width(), loaded.height()), (5, 4));
    assert_eq!(loaded.name, "disguised");
}

fn patterned_document() -> Document {
    Document::from_surface(patterned_surface(5, 4), "pattern")
}

// ---------------------------------------------------------------------------
// .vpaint project round trip
// ---------------------------------------------------------------------------

#[test]
fn project_roundtrip_preserves_layers_metadata_and_pixels() {
    let dir = TempDir::new("project-roundtrip");
    let path = dir.file("roundtrip.vpaint");
    let doc = layered_document();

    save_project(&doc, &path).expect("save project");
    let loaded = load_project(&path).expect("load project");

    assert_eq!(loaded.name, "QA-Projekt");
    assert_eq!((loaded.width(), loaded.height()), (5, 4));
    assert_eq!(loaded.layers().len(), 3);

    for (loaded_layer, original) in loaded.layers().iter().zip(doc.layers()) {
        assert_eq!(loaded_layer.id, original.id);
        assert_eq!(loaded_layer.name, original.name);
        assert_eq!(loaded_layer.visible, original.visible);
        assert_eq!(loaded_layer.blend_mode, original.blend_mode);
        assert!(
            (loaded_layer.opacity - original.opacity).abs() < 1e-6,
            "opacity {} != {}",
            loaded_layer.opacity,
            original.opacity
        );
        assert_eq!(
            loaded_layer.surface, original.surface,
            "layer '{}' pixels changed in the project round trip",
            original.name
        );
    }
}

#[test]
fn project_roundtrip_keeps_composite_identical() {
    let dir = TempDir::new("project-composite");
    let path = dir.file("composite.vpaint");
    let mut doc = layered_document();
    // Make the hidden layer visible so the composite exercises all blend modes.
    doc.layers_mut()[2].visible = true;
    doc.layers_mut()[2].opacity = 0.35;
    let before = doc.composite();

    save_project(&doc, &path).expect("save project");
    let loaded = load_project(&path).expect("load project");
    assert_eq!(
        loaded.composite(),
        before,
        "project round trip must reproduce the same composite"
    );
}

#[test]
fn project_file_matches_the_documented_v1_schema() {
    let dir = TempDir::new("project-schema");
    let path = dir.file("schema.vpaint");
    let doc = layered_document();
    save_project(&doc, &path).expect("save project");

    let raw = fs::read(&path).expect("read project");
    assert!(
        raw.ends_with(b"\n"),
        "project files end with a trailing newline"
    );
    let value: serde_json::Value = serde_json::from_slice(&raw).expect("valid JSON");

    assert_eq!(
        value["version"],
        serde_json::json!(PROJECT_FILE_VERSION_V1),
        "group-free documents stay schema v1"
    );
    assert_eq!(value["width"], serde_json::json!(5));
    assert_eq!(value["height"], serde_json::json!(4));
    assert_eq!(value["name"], serde_json::json!("QA-Projekt"));

    let layers = value["layers"].as_array().expect("layers array");
    assert_eq!(layers.len(), 3);
    let expected_modes = ["normal", "multiply", "add"];
    for (index, (stored, mode)) in layers.iter().zip(expected_modes.iter()).enumerate() {
        for key in [
            "id",
            "name",
            "visible",
            "opacity",
            "blend_mode",
            "png_base64",
        ] {
            assert!(
                stored.get(key).is_some(),
                "layer {index} is missing `{key}`: {stored}"
            );
        }
        assert_eq!(
            stored["blend_mode"],
            serde_json::json!(mode),
            "blend modes are stored as snake_case strings"
        );
        let payload = stored["png_base64"].as_str().expect("png_base64 string");
        assert!(
            payload.starts_with(PNG_SIGNATURE_B64_PREFIX),
            "layer {index} payload must be Base64 of a PNG"
        );
    }
}

#[test]
fn project_roundtrip_preserves_every_blend_mode() {
    let dir = TempDir::new("project-all-modes");
    let path = dir.file("modes.vpaint");
    let width = 3;
    let height = 2;

    let mut layers = Vec::new();
    for (index, mode) in BlendMode::ALL.iter().enumerate() {
        let mut layer = Layer::new(
            index as u64 + 1,
            format!("mode-{}", mode.label()),
            Surface::new(
                width,
                height,
                Rgba8::opaque((index as u32 * 20 % 256) as u8, 40, 60),
            ),
        );
        layer.blend_mode = *mode;
        // Project save clamps opacity to 0..=1: keep every layer in range.
        layer.opacity = 0.3 + index as f32 * 0.05;
        layers.push(layer);
    }
    let doc = Document::from_layers(width, height, "all-modes", layers).expect("document");

    save_project(&doc, &path).expect("save project");
    let loaded = load_project(&path).expect("load project");
    assert_eq!(loaded.layers().len(), BlendMode::ALL.len());
    for (loaded_layer, original) in loaded.layers().iter().zip(doc.layers()) {
        assert_eq!(
            loaded_layer.blend_mode, original.blend_mode,
            "blend mode changed: {:?} != {:?}",
            loaded_layer.blend_mode, original.blend_mode
        );
        assert!((loaded_layer.opacity - original.opacity.clamp(0.0, 1.0)).abs() < 1e-6);
        assert_eq!(loaded_layer.surface, original.surface);
    }
}

#[test]
fn project_save_is_atomic_and_leaves_no_temporary_files() {
    let dir = TempDir::new("project-atomic");
    let path = dir.file("atomic.vpaint");
    let doc = layered_document();
    save_project(&doc, &path).expect("first save");
    save_project(&doc, &path).expect("second save");

    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("dir entry").file_name())
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "exactly one file expected, got {entries:?}"
    );
    assert_eq!(entries[0], "atomic.vpaint");
}

#[test]
fn small_project_roundtrip_of_one_pixel_document() {
    let dir = TempDir::new("project-tiny");
    let path = dir.file("tiny.vpaint");
    let mut doc = Document::new(1, 1);
    doc.active_layer_mut().surface.fill(Rgba8::new(1, 2, 3, 4));
    save_project(&doc, &path).expect("save");
    let loaded = load_project(&path).expect("load");
    assert_eq!(
        loaded.layers()[0].surface.get(Point::new(0, 0)),
        Some(Rgba8::new(1, 2, 3, 4))
    );
}

// ---------------------------------------------------------------------------
// Invalid input handling (public API must return errors, never panic)
// ---------------------------------------------------------------------------

#[test]
fn missing_files_report_errors() {
    let dir = TempDir::new("missing");
    let image = load_image(&dir.file("nope.png")).expect_err("missing image must fail");
    assert!(matches!(downcast_io_error(image), IoError::ReadFile { .. }));

    let project = load_project(&dir.file("nope.vpaint")).expect_err("missing project must fail");
    assert!(matches!(
        downcast_io_error(project),
        IoError::ReadFile { .. }
    ));
}

#[test]
fn corrupt_image_reports_decode_error() {
    let dir = TempDir::new("corrupt-png");
    let path = dir.file("corrupt.png");
    let mut bytes = PNG_SIGNATURE.to_vec();
    bytes.extend_from_slice(b"this is not a png body");
    fs::write(&path, bytes).expect("write corrupt png");

    let error = load_image(&path).expect_err("corrupt PNG must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::DecodeImage { .. }
    ));
}

#[test]
fn unsupported_output_extension_is_rejected_without_writing() {
    let dir = TempDir::new("bad-extension");
    let path = dir.file("out.exr");
    let error = save_image(&patterned_document(), &path).expect_err("exr is unsupported");
    assert!(matches!(
        downcast_io_error(error),
        IoError::UnsupportedExtension { .. }
    ));
    assert!(!path.exists(), "no file may be created for a rejected save");
}

#[test]
fn invalid_project_json_is_reported() {
    let dir = TempDir::new("bad-json");
    let path = dir.file("broken.vpaint");
    fs::write(&path, b"{ this is not json").expect("write");
    let error = load_project(&path).expect_err("broken JSON must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::ProjectJson { .. }
    ));
}

#[test]
fn unsupported_project_version_is_reported() {
    let dir = TempDir::new("bad-version");
    let path = write_json(
        &dir,
        "v3.vpaint",
        &serde_json::json!({
            "version": 3, "width": 1, "height": 1, "name": "x", "layers": []
        }),
    );
    let error = load_project(&path).expect_err("unsupported version must fail");
    match downcast_io_error(error) {
        IoError::UnsupportedProjectVersion { found, supported } => {
            assert_eq!(found, 3);
            assert_eq!(supported, PROJECT_FILE_VERSION);
        }
        other => panic!("expected UnsupportedProjectVersion, got {other:?}"),
    }
}

#[test]
fn empty_project_layer_list_is_rejected() {
    let dir = TempDir::new("empty-project");
    let path = write_json(
        &dir,
        "empty.vpaint",
        &serde_json::json!({
            "version": 1, "width": 2, "height": 2, "name": "empty", "layers": []
        }),
    );
    let error = load_project(&path).expect_err("a project needs at least one layer");
    assert!(matches!(downcast_io_error(error), IoError::EmptyProject));
}

#[test]
fn invalid_base64_layer_payload_is_rejected() {
    let dir = TempDir::new("bad-base64");
    let path = write_json(
        &dir,
        "bad64.vpaint",
        &serde_json::json!({
            "version": 1, "width": 1, "height": 1, "name": "x",
            "layers": [{
                "id": 1, "name": "l", "visible": true, "opacity": 1.0,
                "blend_mode": "normal", "png_base64": "!!! not base64 !!!"
            }]
        }),
    );
    let error = load_project(&path).expect_err("invalid base64 must fail");
    match downcast_io_error(error) {
        IoError::InvalidBase64 { path, .. } => {
            assert!(path.contains("layers[0]"), "error path: {path}");
        }
        other => panic!("expected InvalidBase64, got {other:?}"),
    }
}

#[test]
fn non_png_layer_payload_is_rejected() {
    let dir = TempDir::new("bad-layer");
    // Base64("hello") is not a PNG.
    let path = write_json(
        &dir,
        "notpng.vpaint",
        &serde_json::json!({
            "version": 1, "width": 1, "height": 1, "name": "x",
            "layers": [{
                "id": 1, "name": "l", "visible": true, "opacity": 1.0,
                "blend_mode": "normal", "png_base64": "aGVsbG8="
            }]
        }),
    );
    let error = load_project(&path).expect_err("non-PNG payload must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::LayerDecode { .. }
    ));
}

#[test]
fn layer_size_mismatch_is_rejected() {
    let dir = TempDir::new("layer-size");
    // Produce a valid project for a 1x1 document and steal its layer payload.
    let small = dir.file("small.vpaint");
    let mut doc = Document::new(1, 1);
    doc.active_layer_mut().surface.fill(Rgba8::opaque(1, 2, 3));
    save_project(&doc, &small).expect("save small project");
    let small_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&small).expect("read")).expect("json");
    let payload = small_value["layers"][0]["png_base64"]
        .as_str()
        .expect("payload")
        .to_owned();

    // Claim 2x2 while embedding a 1x1 layer PNG.
    let path = write_json(
        &dir,
        "mismatch.vpaint",
        &serde_json::json!({
            "version": 1, "width": 2, "height": 2, "name": "x",
            "layers": [{
                "id": 1, "name": "l", "visible": true, "opacity": 1.0,
                "blend_mode": "normal", "png_base64": payload
            }]
        }),
    );
    let error = load_project(&path).expect_err("layer size mismatch must fail");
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
}

#[test]
fn project_dimensions_above_the_limit_are_rejected() {
    let dir = TempDir::new("project-dimensions");
    let path = write_json(
        &dir,
        "huge.vpaint",
        &serde_json::json!({
            "version": 1,
            "width": MAX_IMAGE_DIMENSION + 1,
            "height": 1,
            "name": "huge",
            "layers": []
        }),
    );
    let error = load_project(&path).expect_err("oversized dimensions must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::DimensionTooLarge { .. }
    ));
}

#[test]
fn project_byte_budget_is_enforced_before_decoding() {
    let dir = TempDir::new("project-budget");
    // 16384*16384*4 = 1 GiB > 512 MiB budget; only the JSON header is written.
    let path = write_json(
        &dir,
        "budget.vpaint",
        &serde_json::json!({
            "version": 1,
            "width": MAX_IMAGE_DIMENSION,
            "height": MAX_IMAGE_DIMENSION,
            "name": "budget",
            "layers": []
        }),
    );
    let error = load_project(&path).expect_err("byte budget must fail");
    match downcast_io_error(error) {
        IoError::ByteBudgetExceeded { bytes, max } => {
            assert!(bytes > MAX_DECODED_BYTES);
            assert_eq!(max, MAX_DECODED_BYTES);
        }
        other => panic!("expected ByteBudgetExceeded, got {other:?}"),
    }
}

//! The native `.vpaint` project format (JSON schema version 1).
//!
//! A project is a single UTF-8 JSON file:
//!
//! ```json
//! {
//!   "version": 1,
//!   "width": 4,
//!   "height": 3,
//!   "name": "Untitled",
//!   "layers": [
//!     {
//!       "id": 1,
//!       "name": "Background",
//!       "visible": true,
//!       "opacity": 1.0,
//!       "blend_mode": "normal",
//!       "png_base64": "iVBORw0KGgo..."
//!     }
//!   ]
//! }
//! ```
//!
//! Layer order is bottom-to-top, matching [`vpaint_core::Document::layers`].
//! Every layer is stored as a Base64 encoded lossless PNG so alpha, exact pixel
//! values and all layer metadata (id, name, visibility, opacity, blend mode)
//! survive a save/load round trip. Files are written atomically via a sibling
//! temp file and `rename`.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use vpaint_core::{BlendMode, Document, Layer, Surface};

use crate::atomic::write_atomic;
use crate::error::IoError;
use crate::image_io::{encode_png, surface_from_rgba};
use crate::limits::{MAX_DECODED_BYTES, MAX_PROJECT_FILE_BYTES, validate_document};

/// Schema version written and accepted by this build.
pub const PROJECT_FILE_VERSION: u32 = 1;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

#[derive(Debug, Serialize, Deserialize)]
struct ProjectFile {
    version: u32,
    width: u32,
    height: u32,
    name: String,
    layers: Vec<ProjectLayer>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ProjectLayer {
    id: u64,
    name: String,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    png_base64: String,
}

/// Load a `.vpaint` project.
///
/// The schema version must be exactly [`PROJECT_FILE_VERSION`]. Every layer PNG
/// must match the document dimensions and the decoded pixels of all layers must
/// fit the [`crate::MAX_DECODED_BYTES`] budget.
pub fn load_project(path: &Path) -> anyhow::Result<Document> {
    let metadata = fs::metadata(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > MAX_PROJECT_FILE_BYTES {
        return Err(IoError::ProjectTooLarge {
            path: path.to_path_buf(),
            bytes: metadata.len(),
            max: MAX_PROJECT_FILE_BYTES,
        }
        .into());
    }
    let data = fs::read(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    // Re-check after reading in case the file grew between `metadata` and `read`.
    if data.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(IoError::ProjectTooLarge {
            path: path.to_path_buf(),
            bytes: data.len() as u64,
            max: MAX_PROJECT_FILE_BYTES,
        }
        .into());
    }
    let project: ProjectFile =
        serde_json::from_slice(&data).map_err(|source| IoError::ProjectJson {
            path: path.to_path_buf(),
            source,
        })?;

    if project.version != PROJECT_FILE_VERSION {
        return Err(IoError::UnsupportedProjectVersion {
            found: project.version,
            supported: PROJECT_FILE_VERSION,
        }
        .into());
    }
    // Dimensions, per-surface limits and the total decoded budget are checked
    // before any Base64 or PNG payload is touched.
    validate_document(project.width, project.height, project.layers.len())?;
    if project.layers.is_empty() {
        return Err(IoError::EmptyProject.into());
    }

    let mut layers = Vec::with_capacity(project.layers.len());
    for (index, stored) in project.layers.iter().enumerate() {
        if !stored.opacity.is_finite() {
            return Err(IoError::InvalidOpacity {
                index,
                value: stored.opacity,
            }
            .into());
        }
        let png = decode_base64(index, &stored.png_base64)?;
        let surface = decode_layer_png(index, &png, project.width, project.height)?;

        let mut layer = Layer::new(stored.id, stored.name.clone(), surface);
        layer.visible = stored.visible;
        layer.opacity = stored.opacity.clamp(0.0, 1.0);
        layer.blend_mode = stored.blend_mode;
        layers.push(layer);
    }

    Document::from_layers(project.width, project.height, project.name, layers).ok_or_else(|| {
        IoError::InvalidDocument {
            reason: "layers do not match the document size",
        }
        .into()
    })
}

/// Save a project atomically as JSON schema version 1.
///
/// All layer metadata is preserved. Opacities outside `0.0..=1.0` are clamped so
/// the file always satisfies the schema.
pub fn save_project(doc: &Document, path: &Path) -> anyhow::Result<()> {
    validate_document(doc.width(), doc.height(), doc.layers().len())?;

    let mut layers = Vec::with_capacity(doc.layers().len());
    for (index, layer) in doc.layers().iter().enumerate() {
        if layer.surface.width() != doc.width() || layer.surface.height() != doc.height() {
            return Err(IoError::LayerSizeMismatch {
                index,
                expected_width: doc.width(),
                expected_height: doc.height(),
                found_width: layer.surface.width(),
                found_height: layer.surface.height(),
            }
            .into());
        }
        let png = encode_png(&layer.surface).map_err(|source| IoError::EncodeImage {
            path: path.to_path_buf(),
            source,
        })?;
        layers.push(ProjectLayer {
            id: layer.id,
            name: layer.name.clone(),
            visible: layer.visible,
            opacity: layer.opacity.clamp(0.0, 1.0),
            blend_mode: layer.blend_mode,
            png_base64: STANDARD.encode(&png),
        });
    }

    let project = ProjectFile {
        version: PROJECT_FILE_VERSION,
        width: doc.width(),
        height: doc.height(),
        name: doc.name.clone(),
        layers,
    };
    let mut json = serde_json::to_vec_pretty(&project).map_err(|source| IoError::ProjectJson {
        path: path.to_path_buf(),
        source,
    })?;
    json.push(b'\n');
    write_atomic(path, &json).map_err(|source| IoError::WriteFile {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn decode_base64(index: usize, encoded: &str) -> Result<Vec<u8>, IoError> {
    // Tolerate line breaks/indentation that other JSON writers may introduce.
    let cleaned: String = encoded
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect();
    STANDARD
        .decode(cleaned)
        .map_err(|source| IoError::InvalidBase64 { index, source })
}

fn decode_layer_png(index: usize, png: &[u8], width: u32, height: u32) -> anyhow::Result<Surface> {
    if png.is_empty() {
        return Err(IoError::LayerDecode {
            index,
            source: image::ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "empty PNG payload",
            )),
        }
        .into());
    }
    if !png.starts_with(&PNG_SIGNATURE) {
        return Err(IoError::LayerDecode {
            index,
            source: image::ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "layer payload is not a PNG image",
            )),
        }
        .into());
    }

    // Header check before the actual decode: a layer may not be larger than the
    // document (and a wrong size is a schema violation, not a puzzle to resample).
    let (found_width, found_height) = ImageReader::new(Cursor::new(png))
        .with_guessed_format()
        .map_err(|source| IoError::LayerDecode {
            index,
            source: image::ImageError::IoError(source),
        })?
        .into_dimensions()
        .map_err(|source| IoError::LayerDecode { index, source })?;
    if found_width != width || found_height != height {
        return Err(IoError::LayerSizeMismatch {
            index,
            expected_width: width,
            expected_height: height,
            found_width,
            found_height,
        }
        .into());
    }

    let mut reader = ImageReader::new(Cursor::new(png))
        .with_guessed_format()
        .map_err(|source| IoError::LayerDecode {
            index,
            source: image::ImageError::IoError(source),
        })?;
    debug_assert_eq!(reader.format(), Some(ImageFormat::Png));
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|source| IoError::LayerDecode { index, source })?;
    let rgba = image.into_rgba8();
    let (decoded_width, decoded_height) = rgba.dimensions();
    if decoded_width != width || decoded_height != height {
        return Err(IoError::LayerSizeMismatch {
            index,
            expected_width: width,
            expected_height: height,
            found_width: decoded_width,
            found_height: decoded_height,
        }
        .into());
    }
    surface_from_rgba(width, height, rgba.into_raw()).map_err(|_| {
        IoError::InvalidDocument {
            reason: "layer pixel buffer mismatch",
        }
        .into()
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};
    use vpaint_core::{Point, Rgba8};

    use super::*;
    use crate::testutil::{TestDir, layered_document, png_bytes};

    fn io_error(error: anyhow::Error) -> IoError {
        match error.downcast::<IoError>() {
            Ok(io) => io,
            Err(other) => panic!("expected IoError, got: {other:?}"),
        }
    }

    fn layer_png_base64() -> String {
        let surface = vpaint_core::Surface::from_pixels(
            2,
            2,
            vec![
                Rgba8::opaque(255, 0, 0),
                Rgba8::TRANSPARENT,
                Rgba8::opaque(0, 255, 0),
                Rgba8::opaque(0, 0, 255),
            ],
        )
        .expect("surface");
        STANDARD.encode(png_bytes(&surface))
    }

    fn write_project_json(dir: &TestDir, name: &str, value: &Value) -> std::path::PathBuf {
        let path = dir.file(name);
        fs::write(&path, serde_json::to_vec(value).expect("serialize")).expect("write json");
        path
    }

    #[test]
    fn project_roundtrip_preserves_layers_and_metadata() {
        let dir = TestDir::new("project-roundtrip");
        let path = dir.file("roundtrip.vpaint");
        let doc = layered_document();

        save_project(&doc, &path).expect("save project");
        let loaded = load_project(&path).expect("load project");

        assert_eq!(loaded.name, "Projektdatei");
        assert_eq!((loaded.width(), loaded.height()), (3, 2));
        assert_eq!(loaded.layers().len(), doc.layers().len());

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
            assert_eq!(loaded_layer.surface, original.surface);
        }
    }

    #[test]
    fn project_file_matches_schema_v1() {
        let dir = TestDir::new("project-schema");
        let path = dir.file("schema.vpaint");
        let doc = layered_document();
        save_project(&doc, &path).expect("save project");

        let raw = fs::read(&path).expect("read project");
        assert!(raw.ends_with(b"\n"), "file ends with a newline");
        let value: Value = serde_json::from_slice(&raw).expect("valid json");

        assert_eq!(value["version"], json!(1));
        assert_eq!(value["width"], json!(3));
        assert_eq!(value["height"], json!(2));
        assert_eq!(value["name"], json!("Projektdatei"));

        let layers = value["layers"].as_array().expect("layers array");
        assert_eq!(layers.len(), doc.layers().len());
        for (stored, original) in layers.iter().zip(doc.layers()) {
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
                    "layer object is missing `{key}`: {stored}"
                );
            }
            assert_eq!(stored["id"], json!(original.id));
            assert_eq!(stored["name"], json!(original.name));
            assert_eq!(stored["visible"], json!(original.visible));

            let encoded = stored["png_base64"].as_str().expect("base64 string");
            let png = STANDARD.decode(encoded).expect("valid base64");
            assert!(png.starts_with(&PNG_SIGNATURE), "payload is a PNG");
        }
    }

    #[test]
    fn project_roundtrip_keeps_pixels_and_semantic_blend_modes() {
        let dir = TestDir::new("project-blend");
        let path = dir.file("blend.vpaint");
        let doc = layered_document();
        save_project(&doc, &path).expect("save");
        let loaded = load_project(&path).expect("load");

        assert_eq!(loaded.layers()[1].blend_mode, BlendMode::Multiply);
        assert_eq!(loaded.layers()[2].blend_mode, BlendMode::Add);
        assert_eq!(
            loaded.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(10, 20, 30))
        );
        assert!(!loaded.layers()[1].visible);

        let raw: Value = serde_json::from_slice(&fs::read(&path).expect("read")).expect("json");
        assert_eq!(raw["layers"][1]["blend_mode"], json!("multiply"));
        assert_eq!(raw["layers"][2]["blend_mode"], json!("add"));
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let dir = TestDir::new("project-version");
        let path = write_project_json(
            &dir,
            "v2.vpaint",
            &json!({"version": 2, "width": 1, "height": 1, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(
                error,
                IoError::UnsupportedProjectVersion {
                    found: 2,
                    supported: 1
                }
            ),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn invalid_dimensions_are_rejected() {
        let dir = TestDir::new("project-dims");
        let path = write_project_json(
            &dir,
            "zero.vpaint",
            &json!({"version": 1, "width": 0, "height": 4, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(
                error,
                IoError::InvalidDimensions {
                    width: 0,
                    height: 4
                }
            ),
            "unexpected error: {error:?}"
        );

        let path = write_project_json(
            &dir,
            "huge.vpaint",
            &json!({"version": 1, "width": 40_000, "height": 1, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::DimensionTooLarge { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn empty_layer_list_is_rejected() {
        let dir = TestDir::new("project-empty");
        let path = write_project_json(
            &dir,
            "empty.vpaint",
            &json!({"version": 1, "width": 2, "height": 2, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::EmptyProject),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn project_budget_is_checked_before_payload_decoding() {
        let dir = TestDir::new("project-budget");
        // 16384x4096 RGBA is 256 MiB per layer; three layers exceed the budget.
        let layers: Vec<Value> = (0..3)
            .map(|index| {
                json!({
                    "id": index + 1,
                    "name": "L",
                    "visible": true,
                    "opacity": 1.0,
                    "blend_mode": "normal",
                    "png_base64": "AAAA"
                })
            })
            .collect();
        let path = write_project_json(
            &dir,
            "big.vpaint",
            &json!({"version": 1, "width": 16_384, "height": 4_096, "name": "x", "layers": layers}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ByteBudgetExceeded { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn invalid_base64_is_rejected() {
        let dir = TestDir::new("project-base64");
        let path = write_project_json(
            &dir,
            "bad.vpaint",
            &json!({
                "version": 1, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "id": 1, "name": "L", "visible": true, "opacity": 1.0,
                    "blend_mode": "normal", "png_base64": "!!!!"
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::InvalidBase64 { index: 0, .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn layer_size_mismatch_is_rejected() {
        let dir = TestDir::new("project-mismatch");
        let path = write_project_json(
            &dir,
            "mismatch.vpaint",
            &json!({
                "version": 1, "width": 4, "height": 4, "name": "x",
                "layers": [{
                    "id": 1, "name": "L", "visible": true, "opacity": 1.0,
                    "blend_mode": "normal", "png_base64": layer_png_base64()
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(
                error,
                IoError::LayerSizeMismatch {
                    index: 0,
                    expected_width: 4,
                    expected_height: 4,
                    found_width: 2,
                    found_height: 2
                }
            ),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn non_png_payload_is_rejected() {
        let dir = TestDir::new("project-jpeg-payload");
        let encoded = STANDARD.encode(b"not a png at all");
        let path = write_project_json(
            &dir,
            "jpeg.vpaint",
            &json!({
                "version": 1, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "id": 1, "name": "L", "visible": true, "opacity": 1.0,
                    "blend_mode": "normal", "png_base64": encoded
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::LayerDecode { index: 0, .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn unknown_blend_mode_is_a_schema_error() {
        let dir = TestDir::new("project-blend-mode");
        let path = write_project_json(
            &dir,
            "blend.vpaint",
            &json!({
                "version": 1, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "id": 1, "name": "L", "visible": true, "opacity": 1.0,
                    "blend_mode": "soft_light", "png_base64": layer_png_base64()
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ProjectJson { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn opacity_is_clamped_on_load_and_save() {
        let dir = TestDir::new("project-opacity");
        let path = write_project_json(
            &dir,
            "opacity.vpaint",
            &json!({
                "version": 1, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "id": 1, "name": "L", "visible": true, "opacity": 2.0,
                    "blend_mode": "normal", "png_base64": layer_png_base64()
                }]
            }),
        );
        let loaded = load_project(&path).expect("load");
        assert_eq!(loaded.layers()[0].opacity, 1.0);

        let saved_back = dir.file("saved.vpaint");
        save_project(&loaded, &saved_back).expect("save");
        let raw: Value =
            serde_json::from_slice(&fs::read(&saved_back).expect("read")).expect("json");
        assert_eq!(raw["layers"][0]["opacity"], json!(1.0));
    }

    #[test]
    fn non_finite_opacity_is_rejected() {
        let dir = TestDir::new("project-nan");
        let path = write_project_json(
            &dir,
            "nan.vpaint",
            &json!({
                "version": 1, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "id": 1, "name": "L", "visible": true, "opacity": 1e39,
                    "blend_mode": "normal", "png_base64": layer_png_base64()
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::InvalidOpacity { index: 0, .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn corrupt_json_is_rejected() {
        let dir = TestDir::new("project-corrupt");
        let path = dir.file("corrupt.vpaint");
        fs::write(&path, b"{ this is not json").expect("write");
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ProjectJson { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn oversized_file_is_rejected_without_reading_it() {
        let dir = TestDir::new("project-too-large");
        let path = dir.file("big.vpaint");
        let file = fs::File::create(&path).expect("create");
        // Sparse file: reports the size without writing a GiB of data.
        file.set_len(MAX_PROJECT_FILE_BYTES + 1).expect("set_len");
        drop(file);

        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ProjectTooLarge { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn missing_project_reports_read_error() {
        let dir = TestDir::new("project-missing");
        let path = dir.file("nope.vpaint");
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ReadFile { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn saving_is_atomic_and_overwrites() {
        let dir = TestDir::new("project-atomic");
        let path = dir.file("doc.vpaint");
        save_project(&layered_document(), &path).expect("first save");
        save_project(&layered_document(), &path).expect("second save");

        let entries = fs::read_dir(dir.path()).expect("read dir").count();
        assert_eq!(entries, 1, "temp file was left behind");
        load_project(&path).expect("load after overwrite");
    }
}

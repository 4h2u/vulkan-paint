//! The native `.vpaint` project format.
//!
//! A project is a single UTF-8 JSON file. Version 1 is a flat layer list, version
//! 2 adds one level of layer groups:
//!
//! ```json
//! {
//!   "version": 2,
//!   "width": 4,
//!   "height": 3,
//!   "name": "Gruppiert",
//!   "dpi_x": 300,
//!   "dpi_y": 300,
//!   "layers": [
//!     {
//!       "kind": "layer",
//!       "id": 1, "name": "Background", "visible": true, "opacity": 1.0,
//!       "blend_mode": "normal", "png_base64": "iVBORw0KGgo..."
//!     },
//!     {
//!       "kind": "group",
//!       "id": 5, "name": "Effekte", "visible": true, "opacity": 0.8,
//!       "blend_mode": "screen",
//!       "children": [
//!         {"id": 6, "name": "Glow", "visible": true, "opacity": 1.0,
//!          "blend_mode": "normal", "png_base64": "iVBORw0KGgo..."}
//!       ]
//!     }
//!   ]
//! }
//! ```
//!
//! Top-level `layers` entries carry `kind` (`"layer"` or `"group"`); group
//! `children` are plain bitmap entries (a `kind:"layer"` child is accepted too).
//! Only one nesting level exists in v0.4, so nested groups are rejected.
//!
//! Every bitmap layer is stored as a Base64 encoded lossless PNG so alpha, exact
//! pixel values and all layer metadata (id, name, visibility, opacity, blend
//! mode) survive a save/load round trip. Group surfaces are computed placeholders
//! and are not stored; only their metadata and children are.
//!
//! [`save_project`] writes version 2 as soon as the document contains a group or a
//! non-default resolution (`dpi_x`/`dpi_y`) and keeps writing the flat version 1
//! for group-free 96 DPI documents, so old readers keep working for the common
//! case. The optional v2 resolution fields default to 96; schema-v1 files have no
//! resolution and always load as 96×96 DPI. [`load_project`] accepts both
//! versions.
//!
//! Files are written atomically via a sibling temp file and `rename`.

use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use vpaint_core::{BlendMode, DPI_DEFAULT, Document, EffectSpec, Layer, LayerMask, Surface};

use crate::atomic::write_atomic;
use crate::error::IoError;
use crate::image_io::{encode_png, surface_from_rgba};
use crate::limits::{
    MAX_DECODED_BYTES, MAX_PROJECT_FILE_BYTES, validate_dimensions, validate_document,
};

/// Latest schema version written and accepted by this build (layer groups).
pub const PROJECT_FILE_VERSION: u32 = 2;

/// Legacy flat schema version; still read and still written for group-free documents.
pub const PROJECT_FILE_VERSION_V1: u32 = 1;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Serde default for the optional v2 `dpi_x`/`dpi_y` fields (96 DPI).
fn default_dpi() -> f32 {
    DPI_DEFAULT
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// Version-agnostic header; `layers` is decoded once the version is known.
///
/// `dpi_x`/`dpi_y` are optional in schema v2 and default to 96; schema-v1 files
/// have no resolution and always load as 96×96 DPI.
#[derive(Debug, Deserialize)]
struct ProjectHeader {
    version: u32,
    width: u32,
    height: u32,
    name: String,
    #[serde(default = "default_dpi")]
    dpi_x: f32,
    #[serde(default = "default_dpi")]
    dpi_y: f32,
    layers: serde_json::Value,
}

/// A bitmap layer entry (v1 top-level entry or v2 layer/child entry).
#[derive(Debug, Deserialize)]
struct LayerIn {
    id: u64,
    name: String,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    png_base64: String,
    #[serde(default)]
    mask: Option<LayerMaskIn>,
    #[serde(default)]
    adjustment: Option<EffectSpec>,
    #[serde(default = "default_adjustment_enabled")]
    adjustment_enabled: bool,
}

fn default_adjustment_enabled() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct LayerMaskIn {
    density: f32,
    feather: f32,
    invert: bool,
    enabled: bool,
    png_base64: String,
}

/// A v2 top-level entry.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EntryIn {
    Layer(LayerIn),
    Group(GroupIn),
}

#[derive(Debug, Deserialize)]
struct GroupIn {
    id: u64,
    name: String,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    children: Vec<ChildIn>,
}

/// A group child. `kind:"layer"` and untagged bitmap objects are both accepted;
/// a group-shaped child exists only so it can be rejected with a clear error.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
#[allow(dead_code)] // the group payload only marks a nested group for rejection
enum ChildIn {
    Group(NestedGroupSignal),
    Layer(LayerIn),
}

/// Matches any child object that has a `children` field, i.e. a nested group.
#[derive(Debug, Deserialize)]
struct NestedGroupSignal {
    #[serde(rename = "children")]
    #[allow(dead_code)]
    children: serde_json::Value,
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct ProjectFileV1 {
    version: u32,
    width: u32,
    height: u32,
    name: String,
    layers: Vec<LayerOut>,
}

#[derive(Debug, Serialize)]
struct ProjectFileV2 {
    version: u32,
    width: u32,
    height: u32,
    name: String,
    /// Resolution in dots per inch (schema v2, optional on read, default 96).
    dpi_x: f32,
    /// Resolution in dots per inch (schema v2, optional on read, default 96).
    dpi_y: f32,
    layers: Vec<EntryOut>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EntryOut {
    Layer(LayerOut),
    Group(GroupOut),
}

#[derive(Debug, Serialize)]
struct LayerOut {
    id: u64,
    name: String,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    png_base64: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    mask: Option<LayerMaskOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    adjustment: Option<EffectSpec>,
    adjustment_enabled: bool,
}

#[derive(Debug, Serialize)]
struct LayerMaskOut {
    density: f32,
    feather: f32,
    invert: bool,
    enabled: bool,
    png_base64: String,
}

#[derive(Debug, Serialize)]
struct GroupOut {
    id: u64,
    name: String,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    children: Vec<LayerOut>,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Load a `.vpaint` project (schema version 1 or 2) or a Paint.NET `.pdn` file.
///
/// Top-level and nested surfaces must match the document dimensions and the
/// decoded pixels of all surfaces must fit the [`crate::MAX_DECODED_BYTES`]
/// budget. Groups own a transparent placeholder surface, so they count towards
/// the budget as well.
pub fn load_project(path: &Path) -> anyhow::Result<Document> {
    // `.pdn` files are project documents as well (MS-NRBF based, not JSON).
    if crate::pdn::is_pdn_path(path) {
        return crate::pdn::load_pdn(path);
    }
    let data = read_project_bytes(path)?;
    let header: ProjectHeader =
        serde_json::from_slice(&data).map_err(|source| IoError::ProjectJson {
            path: path.to_path_buf(),
            source,
        })?;
    match header.version {
        PROJECT_FILE_VERSION_V1 => load_v1(header, path),
        PROJECT_FILE_VERSION => load_v2(header, path),
        found => Err(IoError::UnsupportedProjectVersion {
            found,
            supported: PROJECT_FILE_VERSION,
        }
        .into()),
    }
}

/// Save a project atomically (`.vpaint` JSON, or Paint.NET `.pdn`).
///
/// Documents with groups — or with a non-default resolution — are written as
/// schema version 2 (which stores `dpi_x`/`dpi_y`); group-free documents at the
/// default 96×96 DPI stay on the flat version 1 for backward compatibility. All
/// layer metadata is preserved and opacities outside `0.0..=1.0` are clamped so
/// the file always satisfies the schema.
pub fn save_project(doc: &Document, path: &Path) -> anyhow::Result<()> {
    if crate::pdn::is_pdn_path(path) {
        return crate::pdn::save_pdn(doc, path);
    }
    validate_document(doc.width(), doc.height(), doc.total_layer_count())?;
    let contains_groups = doc
        .layers()
        .iter()
        .any(|layer| layer.is_group() || !layer.children().is_empty());
    let (dpi_x, dpi_y) = doc.dpi();
    let has_custom_dpi = dpi_x != DPI_DEFAULT || dpi_y != DPI_DEFAULT;

    let json = if contains_groups || has_custom_dpi {
        let mut entries = Vec::with_capacity(doc.layers().len());
        for (index, layer) in doc.layers().iter().enumerate() {
            entries.push(encode_entry(layer, index, path)?);
        }
        serialize(
            &ProjectFileV2 {
                version: PROJECT_FILE_VERSION,
                width: doc.width(),
                height: doc.height(),
                name: doc.name.clone(),
                dpi_x,
                dpi_y,
                layers: entries,
            },
            path,
        )?
    } else {
        let mut layers = Vec::with_capacity(doc.layers().len());
        for (index, layer) in doc.layers().iter().enumerate() {
            layers.push(encode_layer(layer, &format!("layers[{index}]"), path)?);
        }
        serialize(
            &ProjectFileV1 {
                version: PROJECT_FILE_VERSION_V1,
                width: doc.width(),
                height: doc.height(),
                name: doc.name.clone(),
                layers,
            },
            path,
        )?
    };

    write_atomic(path, &json).map_err(|source| IoError::WriteFile {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Loading helpers
// ---------------------------------------------------------------------------

fn read_project_bytes(path: &Path) -> anyhow::Result<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > MAX_PROJECT_FILE_BYTES {
        return Err(project_too_large(path, metadata.len()).into());
    }
    let file = fs::File::open(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    let mut data = Vec::new();
    file.take(MAX_PROJECT_FILE_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|source| IoError::ReadFile {
            path: path.to_path_buf(),
            source,
        })?;
    // Re-check after reading in case the file grew between `metadata` and `read`.
    if data.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(project_too_large(path, data.len() as u64).into());
    }
    Ok(data)
}

fn project_too_large(path: &Path, bytes: u64) -> IoError {
    IoError::ProjectTooLarge {
        path: path.to_path_buf(),
        bytes,
        max: MAX_PROJECT_FILE_BYTES,
    }
}

fn load_v1(header: ProjectHeader, path: &Path) -> anyhow::Result<Document> {
    validate_dimensions(header.width, header.height)?;
    let layers: Vec<LayerIn> =
        serde_json::from_value(header.layers).map_err(|source| IoError::ProjectJson {
            path: path.to_path_buf(),
            source,
        })?;
    if layers.is_empty() {
        return Err(IoError::EmptyProject.into());
    }
    validate_document(header.width, header.height, layers.len())?;

    let mut built = Vec::with_capacity(layers.len());
    for (index, layer) in layers.into_iter().enumerate() {
        built.push(decode_bitmap_layer(
            layer,
            &format!("layers[{index}]"),
            header.width,
            header.height,
        )?);
    }
    // Schema v1 has no resolution field: documents load at the 96 DPI default.
    build_document(
        header.width,
        header.height,
        header.name,
        built,
        (DPI_DEFAULT, DPI_DEFAULT),
    )
}

fn load_v2(header: ProjectHeader, path: &Path) -> anyhow::Result<Document> {
    validate_dimensions(header.width, header.height)?;
    let entries: Vec<EntryIn> =
        serde_json::from_value(header.layers).map_err(|source| IoError::ProjectJson {
            path: path.to_path_buf(),
            source,
        })?;
    if entries.is_empty() {
        return Err(IoError::EmptyProject.into());
    }
    // One surface per bitmap layer and one placeholder surface per group.
    let surfaces = entries
        .iter()
        .map(|entry| match entry {
            EntryIn::Layer(_) => 1,
            EntryIn::Group(group) => 1 + group.children.len(),
        })
        .sum::<usize>();
    validate_document(header.width, header.height, surfaces)?;

    let mut built = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        built.push(decode_entry(
            entry,
            &format!("layers[{index}]"),
            header.width,
            header.height,
        )?);
    }
    build_document(
        header.width,
        header.height,
        header.name,
        built,
        (header.dpi_x, header.dpi_y),
    )
}

fn decode_entry(entry: EntryIn, path: &str, width: u32, height: u32) -> anyhow::Result<Layer> {
    match entry {
        EntryIn::Layer(layer) => decode_bitmap_layer(layer, path, width, height),
        EntryIn::Group(group) => {
            let opacity = checked_opacity(group.opacity, path)?;
            let mut children = Vec::with_capacity(group.children.len());
            for (index, child) in group.children.into_iter().enumerate() {
                let child_path = format!("{path}.children[{index}]");
                match child {
                    ChildIn::Layer(layer) => {
                        children.push(decode_bitmap_layer(layer, &child_path, width, height)?);
                    }
                    ChildIn::Group(_) => {
                        return Err(IoError::NestedGroup { path: child_path }.into());
                    }
                }
            }

            let mut layer = Layer::group(group.id, group.name, width, height, children);
            layer.visible = group.visible;
            layer.opacity = opacity;
            layer.blend_mode = group.blend_mode;
            Ok(layer)
        }
    }
}

fn decode_bitmap_layer(
    layer: LayerIn,
    path: &str,
    width: u32,
    height: u32,
) -> anyhow::Result<Layer> {
    let LayerIn {
        id,
        name,
        visible,
        opacity,
        blend_mode,
        png_base64,
        mask,
        adjustment,
        adjustment_enabled,
    } = layer;
    let opacity = checked_opacity(opacity, path)?;
    let png = decode_base64(path, &png_base64)?;
    let surface = decode_layer_png(path, &png, width, height)?;

    let mut layer = Layer::new(id, name, surface);
    layer.visible = visible;
    layer.opacity = opacity;
    layer.blend_mode = blend_mode;
    layer.mask = match mask {
        Some(mask) => {
            let png = decode_base64(path, &mask.png_base64)?;
            Some(LayerMask {
                surface: decode_layer_png(path, &png, width, height)?,
                density: mask.density.clamp(0.0, 1.0),
                feather: mask.feather.clamp(0.0, 64.0),
                invert: mask.invert,
                enabled: mask.enabled,
            })
        }
        None => None,
    };
    layer.adjustment = adjustment;
    layer.adjustment_enabled = adjustment_enabled;
    Ok(layer)
}

fn checked_opacity(opacity: f32, path: &str) -> Result<f32, IoError> {
    if !opacity.is_finite() {
        return Err(IoError::InvalidOpacity {
            path: path.to_owned(),
            value: opacity,
        });
    }
    Ok(opacity.clamp(0.0, 1.0))
}

fn build_document(
    width: u32,
    height: u32,
    name: String,
    layers: Vec<Layer>,
    dpi: (f32, f32),
) -> anyhow::Result<Document> {
    let mut document =
        Document::from_layers(width, height, name, layers).ok_or(IoError::InvalidDocument {
            reason: "layers do not match the document size",
        })?;
    // Clamps into 1..=1000 and maps NaN to 96.
    document.set_dpi(dpi.0, dpi.1);
    Ok(document)
}

fn decode_base64(path: &str, encoded: &str) -> Result<Vec<u8>, IoError> {
    // Tolerate line breaks/indentation that other JSON writers may introduce.
    let cleaned: String = encoded
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect();
    STANDARD
        .decode(cleaned)
        .map_err(|source| IoError::InvalidBase64 {
            path: path.to_owned(),
            source,
        })
}

fn decode_layer_png(path: &str, png: &[u8], width: u32, height: u32) -> Result<Surface, IoError> {
    if png.is_empty() {
        return Err(IoError::LayerDecode {
            path: path.to_owned(),
            source: image::ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "empty PNG payload",
            )),
        });
    }
    if !png.starts_with(&PNG_SIGNATURE) {
        return Err(IoError::LayerDecode {
            path: path.to_owned(),
            source: image::ImageError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "layer payload is not a PNG image",
            )),
        });
    }

    // Header check before the actual decode: a layer may not be larger than the
    // document (and a wrong size is a schema violation, not a puzzle to resample).
    let (found_width, found_height) = ImageReader::new(Cursor::new(png))
        .with_guessed_format()
        .map_err(|source| IoError::LayerDecode {
            path: path.to_owned(),
            source: image::ImageError::IoError(source),
        })?
        .into_dimensions()
        .map_err(|source| IoError::LayerDecode {
            path: path.to_owned(),
            source,
        })?;
    if found_width != width || found_height != height {
        return Err(IoError::LayerSizeMismatch {
            path: path.to_owned(),
            expected_width: width,
            expected_height: height,
            found_width,
            found_height,
        });
    }

    let mut reader = ImageReader::new(Cursor::new(png))
        .with_guessed_format()
        .map_err(|source| IoError::LayerDecode {
            path: path.to_owned(),
            source: image::ImageError::IoError(source),
        })?;
    debug_assert_eq!(reader.format(), Some(ImageFormat::Png));
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let image = reader.decode().map_err(|source| IoError::LayerDecode {
        path: path.to_owned(),
        source,
    })?;
    let rgba = image.into_rgba8();
    let (decoded_width, decoded_height) = rgba.dimensions();
    if decoded_width != width || decoded_height != height {
        return Err(IoError::LayerSizeMismatch {
            path: path.to_owned(),
            expected_width: width,
            expected_height: height,
            found_width: decoded_width,
            found_height: decoded_height,
        });
    }
    surface_from_rgba(width, height, rgba.into_raw()).map_err(|_| IoError::InvalidDocument {
        reason: "layer pixel buffer mismatch",
    })
}

// ---------------------------------------------------------------------------
// Saving helpers
// ---------------------------------------------------------------------------

fn encode_entry(layer: &Layer, index: usize, target: &Path) -> anyhow::Result<EntryOut> {
    if layer.is_group() {
        let mut children = Vec::new();
        for (child_index, child) in bitmap_children(layer).into_iter().enumerate() {
            children.push(encode_layer(
                child,
                &format!("layers[{index}].children[{child_index}]"),
                target,
            )?);
        }
        Ok(EntryOut::Group(GroupOut {
            id: layer.id,
            name: layer.name.clone(),
            visible: layer.visible,
            opacity: layer.opacity.clamp(0.0, 1.0),
            blend_mode: layer.blend_mode,
            children,
        }))
    } else {
        Ok(EntryOut::Layer(encode_layer(
            layer,
            &format!("layers[{index}]"),
            target,
        )?))
    }
}

fn encode_layer(layer: &Layer, layer_path: &str, target: &Path) -> anyhow::Result<LayerOut> {
    debug_assert!(
        !layer.is_group(),
        "{layer_path} must be stored as a bitmap entry"
    );
    let png = encode_png(&layer.surface).map_err(|source| IoError::EncodeImage {
        path: target.to_path_buf(),
        source,
    })?;
    Ok(LayerOut {
        id: layer.id,
        name: layer.name.clone(),
        visible: layer.visible,
        opacity: layer.opacity.clamp(0.0, 1.0),
        blend_mode: layer.blend_mode,
        png_base64: STANDARD.encode(&png),
        mask: layer
            .mask
            .as_ref()
            .map(|mask| -> anyhow::Result<LayerMaskOut> {
                let png = encode_png(&mask.surface).map_err(|source| IoError::EncodeImage {
                    path: target.to_path_buf(),
                    source,
                })?;
                Ok(LayerMaskOut {
                    density: mask.density.clamp(0.0, 1.0),
                    feather: mask.feather.clamp(0.0, 64.0),
                    invert: mask.invert,
                    enabled: mask.enabled,
                    png_base64: STANDARD.encode(&png),
                })
            })
            .transpose()?,
        adjustment: layer.adjustment,
        adjustment_enabled: layer.adjustment_enabled,
    })
}

/// Flatten the children of `group` into bitmap layers (bottom to top).
///
/// Core groups already enforce one nesting level; flattening here keeps the file
/// format valid even if that invariant is ever violated.
fn bitmap_children(group: &Layer) -> Vec<&Layer> {
    fn walk<'a>(layers: &'a [Layer], out: &mut Vec<&'a Layer>) {
        for layer in layers {
            if layer.is_group() {
                walk(layer.children(), out);
            } else {
                out.push(layer);
            }
        }
    }

    let mut out = Vec::new();
    walk(group.children(), &mut out);
    out
}

fn serialize<T: Serialize>(project: &T, path: &Path) -> anyhow::Result<Vec<u8>> {
    let mut json = serde_json::to_vec_pretty(project).map_err(|source| IoError::ProjectJson {
        path: path.to_path_buf(),
        source,
    })?;
    json.push(b'\n');
    Ok(json)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use serde_json::{Value, json};
    use vpaint_core::{Point, Rgba8};

    use super::*;
    use crate::testutil::{
        TestDir, empty_group_document, grouped_document, layered_document, png_bytes,
    };

    fn io_error(error: anyhow::Error) -> IoError {
        match error.downcast::<IoError>() {
            Ok(io) => io,
            Err(other) => panic!("expected IoError, got: {other:?}"),
        }
    }

    fn layer_png_base64() -> String {
        let surface = surface_from_colors(2, 2);
        STANDARD.encode(png_bytes(&surface))
    }

    fn surface_from_colors(width: u32, height: u32) -> Surface {
        let mut surface = Surface::transparent(width, height);
        surface.fill(Rgba8::opaque(7, 8, 9));
        surface
    }

    fn write_project_json(dir: &TestDir, name: &str, value: &Value) -> PathBuf {
        let path = dir.file(name);
        fs::write(&path, serde_json::to_vec(value).expect("serialize")).expect("write json");
        path
    }

    fn read_json(path: &std::path::Path) -> Value {
        serde_json::from_slice(&fs::read(path).expect("read project")).expect("valid json")
    }

    fn assert_layers_equal(actual: &[Layer], expected: &[Layer], prefix: &str) {
        assert_eq!(actual.len(), expected.len(), "{prefix}: layer count");
        for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
            let path = format!("{prefix}[{index}]");
            assert_eq!(actual.id, expected.id, "{path}: id");
            assert_eq!(actual.name, expected.name, "{path}: name");
            assert_eq!(actual.visible, expected.visible, "{path}: visible");
            assert!(
                (actual.opacity - expected.opacity).abs() < 1e-6,
                "{path}: opacity {} != {}",
                actual.opacity,
                expected.opacity
            );
            assert_eq!(actual.blend_mode, expected.blend_mode, "{path}: blend_mode");
            assert_eq!(actual.is_group(), expected.is_group(), "{path}: is_group");
            assert_eq!(actual.surface, expected.surface, "{path}: surface");
            assert_layers_equal(
                actual.children(),
                expected.children(),
                &format!("{path}.children"),
            );
        }
    }

    // ------------------------------------------------------------ version 1

    #[test]
    fn project_roundtrip_preserves_layers_and_metadata() {
        let dir = TestDir::new("project-roundtrip");
        let path = dir.file("roundtrip.vpaint");
        let doc = layered_document();

        save_project(&doc, &path).expect("save project");
        let loaded = load_project(&path).expect("load project");

        assert_eq!(loaded.name, "Projektdatei");
        assert_eq!((loaded.width(), loaded.height()), (3, 2));
        assert_eq!(loaded.dpi(), (DPI_DEFAULT, DPI_DEFAULT));
        assert_layers_equal(loaded.layers(), doc.layers(), "layers");
    }

    #[test]
    fn project_file_matches_schema_v1() {
        let dir = TestDir::new("project-schema");
        let path = dir.file("schema.vpaint");
        let doc = layered_document();
        save_project(&doc, &path).expect("save project");

        let raw = fs::read(&path).expect("read project");
        assert!(raw.ends_with(b"\n"), "file ends with a newline");
        let value = read_json(&path);

        assert_eq!(value["version"], json!(1), "flat documents stay v1");
        assert_eq!(value["width"], json!(3));
        assert_eq!(value["height"], json!(2));
        assert_eq!(value["name"], json!("Projektdatei"));
        assert!(
            value.get("dpi_x").is_none() && value.get("dpi_y").is_none(),
            "schema v1 has no resolution fields: {value}"
        );
        assert_eq!(
            load_project(&path).expect("reload").dpi(),
            (DPI_DEFAULT, DPI_DEFAULT)
        );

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
            assert!(
                stored.get("kind").is_none(),
                "v1 entries have no kind: {stored}"
            );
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

        let raw = read_json(&path);
        assert_eq!(raw["layers"][1]["blend_mode"], json!("multiply"));
        assert_eq!(raw["layers"][2]["blend_mode"], json!("add"));
    }

    // ------------------------------------------------------------ version 2

    #[test]
    fn v2_group_roundtrip_preserves_tree_metadata_and_pixels() {
        let dir = TestDir::new("project-v2-roundtrip");
        let path = dir.file("grouped.vpaint");
        let doc = grouped_document();

        save_project(&doc, &path).expect("save project");
        let loaded = load_project(&path).expect("load project");

        assert_eq!(loaded.name, "Gruppiert");
        assert_eq!((loaded.width(), loaded.height()), (3, 2));
        assert_eq!(loaded.total_layer_count(), doc.total_layer_count());
        assert_layers_equal(loaded.layers(), doc.layers(), "layers");

        let group = &loaded.layers()[1];
        assert!(group.is_group());
        assert_eq!(group.name, "Effekte");
        assert_eq!(group.children().len(), 2);
        assert_eq!(group.blend_mode, BlendMode::Screen);
        assert!((group.opacity - 0.8).abs() < 1e-6);
        assert_eq!(group.children()[0].name, "Glow");
        assert_eq!(group.children()[1].name, "Schatten");
        assert!(!group.children()[1].visible);
        assert!((group.children()[1].opacity - 0.4).abs() < 1e-6);
        assert_eq!(group.children()[1].blend_mode, BlendMode::Multiply);
        // Group surfaces are computed placeholders, never serialized pixels.
        assert_eq!(
            group.surface.get(Point::new(0, 0)),
            Some(Rgba8::TRANSPARENT)
        );
    }

    #[test]
    fn v2_file_uses_kind_entries_and_plain_children() {
        let dir = TestDir::new("project-v2-schema");
        let path = dir.file("grouped.vpaint");
        save_project(&grouped_document(), &path).expect("save project");

        let value = read_json(&path);
        assert_eq!(value["version"], json!(2));
        assert_eq!(value["dpi_x"], json!(96.0));
        assert_eq!(value["dpi_y"], json!(96.0));
        let layers = value["layers"].as_array().expect("layers array");
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[0]["kind"], json!("layer"));
        assert_eq!(layers[1]["kind"], json!("group"));
        assert_eq!(layers[2]["kind"], json!("layer"));
        assert!(
            layers[1].get("png_base64").is_none(),
            "groups have no surface payload"
        );
        assert!(layers[0].get("children").is_none());

        let children = layers[1]["children"].as_array().expect("children array");
        assert_eq!(children.len(), 2);
        for child in children {
            assert!(
                child.get("kind").is_none(),
                "children are plain bitmap entries: {child}"
            );
            assert!(child.get("png_base64").is_some());
            for key in ["id", "name", "visible", "opacity", "blend_mode"] {
                assert!(child.get(key).is_some(), "child misses `{key}`: {child}");
            }
        }
    }

    #[test]
    fn v2_empty_group_roundtrip() {
        let dir = TestDir::new("project-v2-empty-group");
        let path = dir.file("empty-group.vpaint");
        let doc = empty_group_document();

        save_project(&doc, &path).expect("save");
        let value = read_json(&path);
        assert_eq!(value["version"], json!(2));
        assert_eq!(value["layers"][1]["kind"], json!("group"));
        assert_eq!(value["layers"][1]["children"], json!([]));

        let loaded = load_project(&path).expect("load");
        let group = &loaded.layers()[1];
        assert!(group.is_group(), "empty groups stay groups");
        assert!(group.children().is_empty());
        assert!((group.opacity - 0.25).abs() < 1e-6);

        // A second save keeps the document on version 2.
        let again = dir.file("empty-group-2.vpaint");
        save_project(&loaded, &again).expect("re-save");
        assert_eq!(read_json(&again)["version"], json!(2));
        assert_layers_equal(
            load_project(&again).expect("reload").layers(),
            doc.layers(),
            "layers",
        );
    }

    #[test]
    fn v2_flat_layer_entries_load() {
        let dir = TestDir::new("project-v2-flat");
        let path = write_project_json(
            &dir,
            "flat.vpaint",
            &json!({
                "version": 2, "width": 2, "height": 2, "name": "flach",
                "layers": [
                    {"kind": "layer", "id": 1, "name": "L", "visible": true,
                     "opacity": 1.0, "blend_mode": "normal", "png_base64": layer_png_base64()}
                ]
            }),
        );
        let loaded = load_project(&path).expect("load v2 flat project");
        assert_eq!(loaded.name, "flach");
        assert_eq!(loaded.layers().len(), 1);
        assert!(!loaded.layers()[0].is_group());
        assert_eq!(
            loaded.dpi(),
            (DPI_DEFAULT, DPI_DEFAULT),
            "missing v2 dpi fields default to 96"
        );
    }

    #[test]
    fn v2_children_may_carry_layer_kind() {
        let dir = TestDir::new("project-v2-kinded-child");
        let path = write_project_json(
            &dir,
            "kinded.vpaint",
            &json!({
                "version": 2, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "kind": "group", "id": 1, "name": "G", "visible": true,
                    "opacity": 1.0, "blend_mode": "normal",
                    "children": [{
                        "kind": "layer", "id": 2, "name": "Child", "visible": true,
                        "opacity": 1.0, "blend_mode": "normal",
                        "png_base64": layer_png_base64()
                    }]
                }]
            }),
        );
        let loaded = load_project(&path).expect("load");
        assert!(loaded.layers()[0].is_group());
        assert_eq!(loaded.layers()[0].children()[0].name, "Child");
    }

    #[test]
    fn nested_group_child_is_rejected() {
        let dir = TestDir::new("project-v2-nested");
        let path = write_project_json(
            &dir,
            "nested.vpaint",
            &json!({
                "version": 2, "width": 2, "height": 2, "name": "x",
                "layers": [{
                    "kind": "group", "id": 1, "name": "Outer", "visible": true,
                    "opacity": 1.0, "blend_mode": "normal",
                    "children": [{
                        "kind": "group", "id": 2, "name": "Inner", "visible": true,
                        "opacity": 1.0, "blend_mode": "normal",
                        "children": [{
                            "kind": "layer", "id": 3, "name": "Leaf", "visible": true,
                            "opacity": 1.0, "blend_mode": "normal",
                            "png_base64": layer_png_base64()
                        }]
                    }]
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject nesting"));
        assert_eq!(
            error.to_string(),
            "group `layers[0].children[0]` contains nested groups; only one nesting level is supported"
        );
        match error {
            IoError::NestedGroup { path } => assert_eq!(path, "layers[0].children[0]"),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn v2_group_child_size_mismatch_is_rejected() {
        let dir = TestDir::new("project-v2-child-size");
        let path = write_project_json(
            &dir,
            "child-size.vpaint",
            &json!({
                "version": 2, "width": 4, "height": 4, "name": "x",
                "layers": [{
                    "kind": "group", "id": 1, "name": "G", "visible": true,
                    "opacity": 1.0, "blend_mode": "normal",
                    "children": [{
                        "id": 2, "name": "Child", "visible": true,
                        "opacity": 1.0, "blend_mode": "normal",
                        "png_base64": layer_png_base64()
                    }]
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        match error {
            IoError::LayerSizeMismatch {
                path,
                expected_width: 4,
                expected_height: 4,
                found_width: 2,
                found_height: 2,
            } => assert_eq!(path, "layers[0].children[0]"),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn v2_budget_counts_group_placeholders() {
        let dir = TestDir::new("project-v2-budget");
        // One group placeholder plus two children at 256 MiB each exceed 512 MiB.
        let path = write_project_json(
            &dir,
            "big.vpaint",
            &json!({
                "version": 2, "width": 16_384, "height": 4_096, "name": "x",
                "layers": [{
                    "kind": "group", "id": 1, "name": "G", "visible": true,
                    "opacity": 1.0, "blend_mode": "normal",
                    "children": [
                        {"id": 2, "name": "A", "visible": true, "opacity": 1.0,
                         "blend_mode": "normal", "png_base64": "AAAA"},
                        {"id": 3, "name": "B", "visible": true, "opacity": 1.0,
                         "blend_mode": "normal", "png_base64": "AAAA"}
                    ]
                }]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ByteBudgetExceeded { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn v2_unknown_entry_kind_is_a_schema_error() {
        let dir = TestDir::new("project-v2-kind");
        let path = write_project_json(
            &dir,
            "kind.vpaint",
            &json!({
                "version": 2, "width": 2, "height": 2, "name": "x",
                "layers": [{"kind": "mask", "id": 1, "name": "M", "visible": true,
                            "opacity": 1.0, "blend_mode": "normal",
                            "png_base64": layer_png_base64()}]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ProjectJson { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn v2_empty_layer_list_is_rejected() {
        let dir = TestDir::new("project-v2-empty");
        let path = write_project_json(
            &dir,
            "empty.vpaint",
            &json!({"version": 2, "width": 2, "height": 2, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::EmptyProject),
            "unexpected error: {error:?}"
        );
    }

    // ------------------------------------------------------------- DPI

    #[test]
    fn custom_dpi_forces_v2_and_roundtrips() {
        let dir = TestDir::new("project-dpi-roundtrip");
        let path = dir.file("dpi.vpaint");
        let doc = Document::new_with_dpi(3, 2, 300.0, 150.0);

        save_project(&doc, &path).expect("save");
        let value = read_json(&path);
        assert_eq!(value["version"], json!(2), "custom DPI needs schema v2");
        assert_eq!(value["dpi_x"], json!(300.0));
        assert_eq!(value["dpi_y"], json!(150.0));

        let loaded = load_project(&path).expect("load");
        assert_eq!(loaded.dpi(), (300.0, 150.0));
        assert_eq!((loaded.width(), loaded.height()), (3, 2));
        assert_eq!(loaded.dpi_x(), 300.0);
        assert_eq!(loaded.dpi_y(), 150.0);
    }

    #[test]
    fn grouped_project_roundtrip_preserves_dpi() {
        let dir = TestDir::new("project-dpi-grouped");
        let path = dir.file("grouped-dpi.vpaint");
        let mut doc = grouped_document();
        doc.set_dpi(144.0, 288.0);

        save_project(&doc, &path).expect("save");
        assert_eq!(read_json(&path)["version"], json!(2));
        let loaded = load_project(&path).expect("load");
        assert_eq!(loaded.dpi(), (144.0, 288.0));
        assert_layers_equal(loaded.layers(), doc.layers(), "layers");
    }

    #[test]
    fn v2_without_dpi_fields_defaults_to_96() {
        let dir = TestDir::new("project-dpi-v2-default");
        let path = write_project_json(
            &dir,
            "flat.vpaint",
            &json!({
                "version": 2, "width": 2, "height": 2, "name": "x",
                "layers": [
                    {"kind": "layer", "id": 1, "name": "L", "visible": true,
                     "opacity": 1.0, "blend_mode": "normal", "png_base64": layer_png_base64()}
                ]
            }),
        );
        let loaded = load_project(&path).expect("load");
        assert_eq!(loaded.dpi(), (DPI_DEFAULT, DPI_DEFAULT));
    }

    #[test]
    fn v1_files_load_at_96_dpi_and_ignore_resolution_fields() {
        let dir = TestDir::new("project-dpi-v1");
        let path = write_project_json(
            &dir,
            "v1.vpaint",
            &json!({
                "version": 1, "width": 2, "height": 2, "name": "alt",
                // Not part of schema v1; must be ignored on load.
                "dpi_x": 300.0, "dpi_y": 300.0,
                "layers": [
                    {"id": 1, "name": "L", "visible": true, "opacity": 1.0,
                     "blend_mode": "normal", "png_base64": layer_png_base64()}
                ]
            }),
        );
        let loaded = load_project(&path).expect("load v1");
        assert_eq!(
            loaded.dpi(),
            (DPI_DEFAULT, DPI_DEFAULT),
            "schema v1 always loads at 96 DPI"
        );
    }

    #[test]
    fn invalid_dpi_values_are_clamped_on_load() {
        let dir = TestDir::new("project-dpi-clamp");
        let cases = [
            (0.0, 5_000.0, (1.0, 1_000.0)),
            (-5.0, 1e39, (1.0, 1_000.0)), // 1e39 overflows f32 to +Inf -> 1000
            (0.5, 999.5, (1.0, 999.5)),
        ];
        for (index, (dpi_x, dpi_y, expected)) in cases.into_iter().enumerate() {
            let path = write_project_json(
                &dir,
                &format!("dpi-{index}.vpaint"),
                &json!({
                    "version": 2, "width": 2, "height": 2, "name": "x",
                    "dpi_x": dpi_x, "dpi_y": dpi_y,
                    "layers": [
                        {"kind": "layer", "id": 1, "name": "L", "visible": true,
                         "opacity": 1.0, "blend_mode": "normal",
                         "png_base64": layer_png_base64()}
                    ]
                }),
            );
            let loaded = load_project(&path).expect("load");
            assert_eq!(loaded.dpi(), expected, "case {index}: {dpi_x}/{dpi_y}");
        }
    }

    #[test]
    fn non_float_dpi_is_a_schema_error() {
        let dir = TestDir::new("project-dpi-type");
        let path = write_project_json(
            &dir,
            "bad-dpi.vpaint",
            &json!({
                "version": 2, "width": 2, "height": 2, "name": "x",
                "dpi_x": "high", "dpi_y": 96,
                "layers": [
                    {"kind": "layer", "id": 1, "name": "L", "visible": true,
                     "opacity": 1.0, "blend_mode": "normal", "png_base64": layer_png_base64()}
                ]
            }),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ProjectJson { .. }),
            "unexpected error: {error:?}"
        );
    }

    // ------------------------------------------------------- shared failures

    #[test]
    fn unsupported_version_is_rejected() {
        let dir = TestDir::new("project-version");
        let path = write_project_json(
            &dir,
            "v3.vpaint",
            &json!({"version": 3, "width": 1, "height": 1, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        match error {
            IoError::UnsupportedProjectVersion {
                found: 3,
                supported: 2,
            } => {}
            other => panic!("unexpected error: {other:?}"),
        }

        let path = write_project_json(
            &dir,
            "v0.vpaint",
            &json!({"version": 0, "width": 1, "height": 1, "name": "x", "layers": []}),
        );
        let error = io_error(load_project(&path).expect_err("must reject"));
        assert!(
            matches!(
                error,
                IoError::UnsupportedProjectVersion {
                    found: 0,
                    supported: 2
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
        match error {
            IoError::InvalidBase64 { path, .. } => assert_eq!(path, "layers[0]"),
            other => panic!("unexpected error: {other:?}"),
        }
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
        match error {
            IoError::LayerSizeMismatch {
                path,
                expected_width: 4,
                expected_height: 4,
                found_width: 2,
                found_height: 2,
            } => assert_eq!(path, "layers[0]"),
            other => panic!("unexpected error: {other:?}"),
        }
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
            matches!(error, IoError::LayerDecode { ref path, .. } if path == "layers[0]"),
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
                    "blend_mode": "not_a_blend_mode", "png_base64": layer_png_base64()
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
        let raw = read_json(&saved_back);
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
        match error {
            IoError::InvalidOpacity { path, .. } => assert_eq!(path, "layers[0]"),
            other => panic!("unexpected error: {other:?}"),
        }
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

    #[test]
    fn grouped_saving_is_atomic_and_overwrites() {
        let dir = TestDir::new("project-atomic-grouped");
        let path = dir.file("doc.vpaint");
        save_project(&grouped_document(), &path).expect("first save");
        save_project(&grouped_document(), &path).expect("second save");

        let entries = fs::read_dir(dir.path()).expect("read dir").count();
        assert_eq!(entries, 1, "temp file was left behind");
        load_project(&path).expect("load after overwrite");
    }

    #[test]
    fn project_roundtrip_preserves_layer_mask_pixels_and_options() {
        let dir = TestDir::new("layer-mask");
        let mut doc = Document::new(2, 1);
        let mut selection = vpaint_core::Selection::empty(2, 1);
        selection.set_coverage(Point::new(0, 0), 255);
        let mut mask = LayerMask::from_selection(&selection);
        mask.density = 0.5;
        mask.feather = 1.0;
        mask.invert = true;
        doc.active_layer_mut().mask = Some(mask);
        let path = dir.file("mask.vpaint");
        save_project(&doc, &path).expect("save mask");
        let loaded = load_project(&path).expect("load mask");
        let mask = loaded.active_layer().mask.as_ref().expect("mask");
        assert_eq!(mask.density, 0.5);
        assert_eq!(mask.feather, 1.0);
        assert!(mask.invert && mask.enabled);
        assert_eq!(mask.surface.pixels()[0].a, 255);
        assert_eq!(mask.surface.pixels()[1].a, 0);
    }
}

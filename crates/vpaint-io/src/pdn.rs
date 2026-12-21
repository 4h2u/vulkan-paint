//! Paint.NET (`.pdn`) import and export via the `jflib-img-pdn` codec.
//!
//! The codec parses Paint.NET's MS-NRBF object graph (layers, XML header, deferred
//! pixel payloads, EXIF-based resolution/ICC metadata); this module only adapts
//! between its records and the editor's [`Document`]:
//!
//! * **Import** ([`load_pdn`]): every layer bottom-up, BGRA (`FMT_ARGB`, stride may
//!   be padded) → straight RGBA8; layer name (UTF-8 lossy), opacity (`u8 / 255`),
//!   visibility, blend mode (`PDNB_*` → 8 supported [`BlendMode`]s), document DPI
//!   (unit + dots-per-unit) and the embedded ICC profile (converted to sRGB via
//!   [`vpaint_color`], best effort). Groups do not exist in PDN.
//! * **Export** ([`save_pdn`]): `DocRef` from the rendered layer stack, each layer as
//!   an `FMT_ARGB` surface (RGBA → BGRA), metadata name/opacity/visibility/blend,
//!   document DPI as inches and the sRGB ICC profile; encoded by `jflib-img-pdn`
//!   and written atomically (temp file + rename).
//!
//! Limits: the file must be at most 1 GiB, decoding is capped with
//! `ImgDec.maxpx = 16384²`, and the decoded layers must fit the crate's
//! per-surface/byte-budget limits. Codec failures (negative jflib error codes)
//! become [`IoError::PdnDecode`] / [`IoError::PdnEncode`].
//!
//! Layer order in PDN files is bottom first, matching
//! [`vpaint_core::Document::layers`]. All 14 Paint.NET blend modes have an editor
//! equivalent and are mapped one-to-one; only the `u8` opacity quantization is
//! lossy.

use std::fs;
use std::io::Read;
use std::path::Path;

use gfx::{FMT_ARGB, Surface as GfxSurface};
use img_core::ImgDec;
use img_pdn::{
    DocRef, LayerRef, PDNB_ADDITIVE, PDNB_COLORBURN, PDNB_COLORDODGE, PDNB_DARKEN, PDNB_DIFFERENCE,
    PDNB_GLOW, PDNB_LIGHTEN, PDNB_MULTIPLY, PDNB_NEGATION, PDNB_NORMAL, PDNB_OVERLAY, PDNB_REFLECT,
    PDNB_SCREEN, PDNB_XOR, PDU_CM, PDU_INCH, PDU_PIXEL, PdnDoc,
};
use vpaint_core::{BlendMode, DPI_DEFAULT, Document, Layer, Rgba8, Surface};

use crate::atomic::write_atomic;
use crate::error::IoError;
use crate::image_io::document_name;
use crate::limits::{MAX_IMAGE_DIMENSION, MAX_PROJECT_FILE_BYTES, validate_document};

/// Maximum number of layers a hand-written PDN helper accepted historically.
///
/// The jflib-based importer is limited by the decoded-pixel budget instead of an
/// artificial layer cap; the constant is kept for API compatibility.
pub const MAX_PDN_LAYERS: u32 = 64;

/// Decode cap handed to `jflib-img-pdn` (16384 × 16384 pixels).
const PDN_MAX_PIXELS: u64 = MAX_IMAGE_DIMENSION as u64 * MAX_IMAGE_DIMENSION as u64;

/// Whether `path` is a `.pdn` file (extension match, case-insensitive).
pub(crate) fn is_pdn_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdn"))
}

/// Import a Paint.NET (`.pdn`) document with all layers and their metadata.
pub fn load_pdn(path: &Path) -> anyhow::Result<Document> {
    let data = read_pdn_file(path)?;
    let decode_options = ImgDec {
        maxpx: PDN_MAX_PIXELS,
        ..ImgDec::default()
    };
    let pdn = img_pdn::decode(&data, Some(&decode_options))
        .map_err(|code| IoError::PdnDecode { code })?;
    convert_pdn_document(path, pdn)
}

/// Export a document as a Paint.NET (`.pdn`) file, atomically.
pub fn save_pdn(doc: &Document, path: &Path) -> anyhow::Result<()> {
    // PDN has no groups: render them to bitmaps (group opacity/blend stays as the
    // rendered layer's metadata) and validate the resulting surface budget.
    let rendered = if doc.has_adjustments() {
        vec![Layer::new(1, "Composite", doc.composite())]
    } else {
        doc.render_layers()
    };
    if rendered.is_empty() {
        return Err(IoError::InvalidDocument {
            reason: "PDN export needs at least one layer",
        }
        .into());
    }
    validate_document(doc.width(), doc.height(), rendered.len())?;

    // The jflib writer borrows the surfaces, so they have to live here.
    let mut surfaces = Vec::with_capacity(rendered.len());
    for layer in &rendered {
        surfaces.push(layer_to_gfx_surface(&layer.surface)?);
    }
    let names: Vec<Vec<u8>> = rendered
        .iter()
        .map(|layer| layer_name_bytes(&layer.name))
        .collect();
    let (dpi_x, dpi_y) = doc.dpi();
    let icc = vpaint_color::srgb_profile_bytes().unwrap_or_default();

    let layer_refs = surfaces
        .iter()
        .zip(names.iter())
        .zip(rendered.iter())
        .enumerate()
        .map(|(index, ((surface, name), layer))| LayerRef {
            sf: surface,
            name,
            opacity: (layer.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            visible: u8::from(layer.visible),
            blend: blend_to_pdn(layer.blend_mode),
            // Paint.NET expects the bottom layer to be the background.
            isbg: u8::from(index == 0),
            meta: &[],
        })
        .collect();

    let document = DocRef {
        w: doc.width(),
        h: doc.height(),
        unit: PDU_INCH,
        dpux: f64::from(dpi_x),
        dpuy: f64::from(dpi_y),
        layers: layer_refs,
        nvc: &[],
        icc: &icc,
    };
    let bytes = img_pdn::encode(&document, None).map_err(|code| IoError::PdnEncode { code })?;
    write_atomic(path, &bytes).map_err(|source| IoError::WriteFile {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn read_pdn_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > MAX_PROJECT_FILE_BYTES {
        return Err(IoError::PdnTooLarge {
            path: path.to_path_buf(),
            bytes: metadata.len(),
            max: MAX_PROJECT_FILE_BYTES,
        }
        .into());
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
    if data.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(IoError::PdnTooLarge {
            path: path.to_path_buf(),
            bytes: data.len() as u64,
            max: MAX_PROJECT_FILE_BYTES,
        }
        .into());
    }
    Ok(data)
}

fn convert_pdn_document(path: &Path, pdn: PdnDoc) -> anyhow::Result<Document> {
    if pdn.layers.is_empty() {
        return Err(IoError::PdnFormat {
            detail: "PDN document contains no layers".to_owned(),
        }
        .into());
    }
    validate_document(pdn.w, pdn.h, pdn.layers.len())?;

    let icc = pdn
        .meta
        .as_ref()
        .map(|meta| meta.icc.clone())
        .unwrap_or_default();
    let (dpi_x, dpi_y) = pdn_dpi(pdn.unit, pdn.dpux, pdn.dpuy);

    let mut layers = Vec::with_capacity(pdn.layers.len());
    for (index, stored) in pdn.layers.into_iter().enumerate() {
        let mut rgba = layer_rgba(&stored.sf, pdn.w, pdn.h, index)?;
        if !icc.is_empty() {
            // Best effort: unusable profiles keep the decoded pixels.
            let _ = vpaint_color::convert_to_srgb(&icc, &mut rgba);
        }
        let pixels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| Rgba8::new(pixel[0], pixel[1], pixel[2], pixel[3]))
            .collect::<Vec<_>>();
        let surface =
            Surface::from_pixels(pdn.w, pdn.h, pixels).ok_or(IoError::InvalidDocument {
                reason: "PDN layer pixel buffer does not match its dimensions",
            })?;
        let mut layer = Layer::new(
            index as u64 + 1,
            String::from_utf8_lossy(&stored.name).into_owned(),
            surface,
        );
        layer.visible = stored.visible != 0;
        layer.opacity = f32::from(stored.opacity) / 255.0;
        layer.blend_mode = blend_from_pdn(stored.blend);
        layers.push(layer);
    }

    let mut document = Document::from_layers(pdn.w, pdn.h, document_name(path), layers).ok_or(
        IoError::InvalidDocument {
            reason: "PDN layers do not match the document size",
        },
    )?;
    document.set_dpi(dpi_x, dpi_y);
    Ok(document)
}

/// Copy one decoded `FMT_ARGB` layer (BGRA bytes, padded stride) into RGBA8.
fn layer_rgba(sf: &GfxSurface, width: u32, height: u32, index: usize) -> Result<Vec<u8>, IoError> {
    if sf.w as u32 != width || sf.h as u32 != height || sf.stride <= 0 {
        return Err(IoError::PdnFormat {
            detail: format!("PDN layer {index} has unexpected dimensions or stride"),
        });
    }
    if sf.fmt != FMT_ARGB {
        return Err(IoError::PdnFormat {
            detail: format!("PDN layer {index} is not 8-bit BGRA"),
        });
    }
    let stride = sf.stride as usize;
    let row_bytes = width as usize * 4;
    let needed = stride
        .checked_mul(height as usize)
        .filter(|needed| *needed <= sf.px.len())
        .ok_or(IoError::PdnFormat {
            detail: format!("PDN layer {index} pixel buffer is truncated"),
        })?;
    let _ = needed;

    let mut rgba = Vec::with_capacity(row_bytes * height as usize);
    for row_index in 0..height as usize {
        let start = row_index * stride;
        let row = &sf.px[start..start + row_bytes];
        for pixel in row.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    Ok(rgba)
}

fn layer_to_gfx_surface(surface: &Surface) -> Result<GfxSurface, IoError> {
    let width = i32::try_from(surface.width()).map_err(|_| IoError::PdnEncode {
        code: img_core::ERR_DIMS,
    })?;
    let height = i32::try_from(surface.height()).map_err(|_| IoError::PdnEncode {
        code: img_core::ERR_DIMS,
    })?;
    let mut target = GfxSurface::new(width, height, FMT_ARGB);
    if target.px.is_empty() || target.w != width || target.h != height {
        return Err(IoError::PdnEncode {
            code: img_core::ERR_NOMEM,
        });
    }
    let stride = target.stride as usize;
    let row_bytes = width as usize * 4;
    let source = surface.pixels();
    for row_index in 0..height as usize {
        let source_row = &source[row_index * width as usize..(row_index + 1) * width as usize];
        let target_row = &mut target.px[row_index * stride..row_index * stride + row_bytes];
        for (pixel, rgba) in target_row.as_chunks_mut::<4>().0.iter_mut().zip(source_row) {
            *pixel = [rgba.b, rgba.g, rgba.r, rgba.a];
        }
    }
    Ok(target)
}

/// Sanitize a layer name for the NUL-terminated PDN strings (UTF-8, no NUL).
fn layer_name_bytes(name: &str) -> Vec<u8> {
    let mut bytes: Vec<u8> = name.replace('\0', " ").into_bytes();
    if bytes.is_empty() {
        bytes.extend_from_slice(b"layer");
    }
    bytes
}

/// Convert PDN resolution (`MeasurementUnit` + dots per unit) to dots per inch.
fn pdn_dpi(unit: u32, dpux: f64, dpuy: f64) -> (f32, f32) {
    match unit {
        PDU_INCH => (dpux as f32, dpuy as f32),
        PDU_CM => ((dpux * 2.54) as f32, (dpuy * 2.54) as f32),
        PDU_PIXEL => (DPI_DEFAULT, DPI_DEFAULT),
        _ => (DPI_DEFAULT, DPI_DEFAULT),
    }
}

fn blend_from_pdn(blend: u8) -> BlendMode {
    match blend {
        PDNB_NORMAL => BlendMode::Normal,
        PDNB_MULTIPLY => BlendMode::Multiply,
        PDNB_ADDITIVE => BlendMode::Add,
        PDNB_COLORBURN => BlendMode::ColorBurn,
        PDNB_COLORDODGE => BlendMode::ColorDodge,
        PDNB_REFLECT => BlendMode::Reflect,
        PDNB_GLOW => BlendMode::Glow,
        PDNB_OVERLAY => BlendMode::Overlay,
        PDNB_DIFFERENCE => BlendMode::Difference,
        PDNB_NEGATION => BlendMode::Negation,
        PDNB_LIGHTEN => BlendMode::Lighten,
        PDNB_DARKEN => BlendMode::Darken,
        PDNB_SCREEN => BlendMode::Screen,
        PDNB_XOR => BlendMode::Xor,
        // paint.net stores blend values > PDNB_XOR as Normal.
        _ => BlendMode::Normal,
    }
}

fn blend_to_pdn(blend: BlendMode) -> u8 {
    match blend {
        BlendMode::Normal => PDNB_NORMAL,
        BlendMode::Multiply => PDNB_MULTIPLY,
        BlendMode::Screen => PDNB_SCREEN,
        BlendMode::Overlay => PDNB_OVERLAY,
        BlendMode::Darken => PDNB_DARKEN,
        BlendMode::Lighten => PDNB_LIGHTEN,
        BlendMode::Difference => PDNB_DIFFERENCE,
        BlendMode::Add => PDNB_ADDITIVE,
        BlendMode::ColorBurn => PDNB_COLORBURN,
        BlendMode::ColorDodge => PDNB_COLORDODGE,
        BlendMode::Reflect => PDNB_REFLECT,
        BlendMode::Glow => PDNB_GLOW,
        BlendMode::Negation => PDNB_NEGATION,
        BlendMode::Xor => PDNB_XOR,
        // PDN has no codes for the additional modes; export falls back safely.
        _ => PDNB_NORMAL,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use gfx::Surface as GfxSurface;
    use img_pdn::{PDNB_COLORBURN, PDNB_GLOW};
    use vpaint_core::{Point, Surface};

    use super::*;
    use crate::testutil::{LINEAR_RGB_ICC, TestDir};

    // ------------------------------------------------------------- helpers

    /// A jflib surface with straight BGRA pixels (row-major, padded stride).
    fn gfx_surface(width: u32, height: u32, colors: &[[u8; 4]]) -> GfxSurface {
        assert_eq!(colors.len(), (width * height) as usize);
        let mut surface = GfxSurface::new(width as i32, height as i32, FMT_ARGB);
        let stride = surface.stride as usize;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let [b, g, r, a] = colors[y * width as usize + x];
                let offset = y * stride + x * 4;
                surface.px[offset..offset + 4].copy_from_slice(&[b, g, r, a]);
            }
        }
        surface
    }

    #[derive(Clone)]
    struct SyntheticLayer {
        name: &'static str,
        colors: Vec<[u8; 4]>,
        opacity: u8,
        visible: u8,
        blend: u8,
    }

    fn synthetic_pdn(
        width: u32,
        height: u32,
        unit: u32,
        dpux: f64,
        dpuy: f64,
        icc: &[u8],
        layers: &[SyntheticLayer],
    ) -> Vec<u8> {
        let surfaces: Vec<GfxSurface> = layers
            .iter()
            .map(|layer| gfx_surface(width, height, &layer.colors))
            .collect();
        let layer_refs: Vec<LayerRef> = surfaces
            .iter()
            .zip(layers.iter())
            .enumerate()
            .map(|(index, (surface, layer))| LayerRef {
                sf: surface,
                name: layer.name.as_bytes(),
                opacity: layer.opacity,
                visible: layer.visible,
                blend: layer.blend,
                isbg: u8::from(index == 0),
                meta: &[],
            })
            .collect();
        let doc = DocRef {
            w: width,
            h: height,
            unit,
            dpux,
            dpuy,
            layers: layer_refs,
            nvc: &[],
            icc,
        };
        img_pdn::encode(&doc, None).expect("encode synthetic PDN")
    }

    fn write(dir: &TestDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.file(name);
        fs::write(&path, bytes).expect("write pdn");
        path
    }

    fn io_error(error: anyhow::Error) -> IoError {
        match error.downcast::<IoError>() {
            Ok(io) => io,
            Err(other) => panic!("expected IoError, got: {other:?}"),
        }
    }

    fn document_with_two_layers() -> Document {
        let base = Layer::new(
            3,
            "Base",
            Surface::from_pixels(
                3,
                2,
                vec![
                    Rgba8::opaque(10, 20, 30),
                    Rgba8::opaque(40, 50, 60),
                    Rgba8::new(70, 80, 90, 128),
                    Rgba8::TRANSPARENT,
                    Rgba8::opaque(200, 100, 50),
                    Rgba8::opaque(1, 2, 3),
                ],
            )
            .expect("surface"),
        );
        let mut top = Layer::new(
            7,
            "Top",
            Surface::from_pixels(
                3,
                2,
                vec![
                    Rgba8::new(255, 0, 0, 77),
                    Rgba8::opaque(0, 255, 0),
                    Rgba8::opaque(0, 0, 255),
                    Rgba8::opaque(255, 255, 0),
                    Rgba8::opaque(0, 255, 255),
                    Rgba8::opaque(255, 0, 255),
                ],
            )
            .expect("surface"),
        );
        top.visible = false;
        top.opacity = 128.0 / 255.0;
        top.blend_mode = BlendMode::Screen;
        let mut document =
            Document::from_layers(3, 2, "PDN-Test", vec![base, top]).expect("document");
        document.set_dpi(300.0, 150.0);
        document
    }

    // -------------------------------------------------------------- tests

    #[test]
    fn roundtrip_two_layers_keeps_pixels_metadata_and_dpi() {
        let dir = TestDir::new("pdn-jflib-roundtrip");
        let path = dir.file("roundtrip.pdn");
        let document = document_with_two_layers();

        save_pdn(&document, &path).expect("save PDN");
        let loaded = load_pdn(&path).expect("load PDN");

        assert_eq!((loaded.width(), loaded.height()), (3, 2));
        assert_eq!(loaded.name, "roundtrip");
        assert_eq!(loaded.layers().len(), 2);
        assert!((loaded.dpi_x() - 300.0).abs() < 0.01, "dpi x");
        assert!((loaded.dpi_y() - 150.0).abs() < 0.01, "dpi y");

        for (index, (actual, expected)) in loaded.layers().iter().zip(document.layers()).enumerate()
        {
            assert_eq!(actual.name, expected.name, "layer {index} name");
            assert_eq!(actual.visible, expected.visible, "layer {index} visible");
            assert_eq!(
                actual.blend_mode, expected.blend_mode,
                "layer {index} blend"
            );
            assert!(
                (actual.opacity - expected.opacity).abs() <= 1.0 / 255.0,
                "layer {index} opacity {} vs {}",
                actual.opacity,
                expected.opacity
            );
            let actual_pixels = actual.surface.pixels();
            let expected_pixels = expected.surface.pixels();
            assert_eq!(actual_pixels.len(), expected_pixels.len());
            for (pixel_index, (actual, expected)) in
                actual_pixels.iter().zip(expected_pixels).enumerate()
            {
                assert_eq!(
                    actual.a, expected.a,
                    "layer {index} pixel {pixel_index} alpha"
                );
                for channel in 0..3 {
                    let (actual, expected) =
                        (actual.to_array()[channel], expected.to_array()[channel]);
                    // sRGB ICC roundtrip may shift by one LSB.
                    assert!(
                        actual.abs_diff(expected) <= 1,
                        "layer {index} pixel {pixel_index} channel {channel}: {actual} vs {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn import_maps_layer_metadata_and_all_blend_modes() {
        let dir = TestDir::new("pdn-jflib-metadata");
        let colors_a = vec![[10u8, 20, 30, 255]; 4];
        let colors_b = vec![[200u8, 100, 50, 128]; 4];
        let colors_c = vec![[1u8, 2, 3, 0]; 4];
        let pdn = synthetic_pdn(
            2,
            2,
            PDU_INCH,
            144.0,
            72.0,
            &[],
            &[
                SyntheticLayer {
                    name: "Background",
                    colors: colors_a,
                    opacity: 255,
                    visible: 1,
                    blend: PDNB_NORMAL,
                },
                SyntheticLayer {
                    name: "Multiply",
                    colors: colors_b,
                    opacity: 128,
                    visible: 0,
                    blend: PDNB_MULTIPLY,
                },
                SyntheticLayer {
                    name: "Burn",
                    colors: colors_c.clone(),
                    opacity: 0,
                    visible: 1,
                    blend: PDNB_COLORBURN,
                },
                SyntheticLayer {
                    name: "Glow",
                    colors: colors_c,
                    opacity: 255,
                    visible: 1,
                    blend: PDNB_GLOW,
                },
            ],
        );
        let path = write(&dir, "metadata.pdn", &pdn);
        let document = load_pdn(&path).expect("load PDN");

        assert_eq!(document.layers().len(), 4);
        assert!((document.dpi_x() - 144.0).abs() < 0.01);
        assert!((document.dpi_y() - 72.0).abs() < 0.01);
        let layers = document.layers();
        assert_eq!(layers[0].name, "Background");
        assert!(layers[0].visible);
        assert_eq!(layers[0].opacity, 1.0);
        assert_eq!(layers[0].blend_mode, BlendMode::Normal);
        assert_eq!(layers[1].name, "Multiply");
        assert!(!layers[1].visible);
        assert!((layers[1].opacity - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(layers[1].blend_mode, BlendMode::Multiply);
        assert_eq!(layers[2].blend_mode, BlendMode::ColorBurn);
        assert_eq!(layers[2].opacity, 0.0);
        assert_eq!(layers[3].blend_mode, BlendMode::Glow);
        // Pixels survive the BGRA → RGBA conversion with straight alpha.
        assert_eq!(
            layers[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::new(30, 20, 10, 255))
        );
        assert_eq!(
            layers[1].surface.get(Point::new(0, 0)),
            Some(Rgba8::new(50, 100, 200, 128))
        );
        assert_eq!(
            layers[2].surface.get(Point::new(1, 1)),
            Some(Rgba8::new(3, 2, 1, 0))
        );
    }

    #[test]
    fn import_converts_embedded_linear_icc_to_srgb() {
        if !vpaint_color::available() {
            eprintln!("skipping PDN ICC test: liblcms2 is not available");
            return;
        }
        let dir = TestDir::new("pdn-jflib-icc");
        // Pixels stored as linear light: 128 → ~188 sRGB, 64 → ~138 sRGB.
        let colors = vec![[128u8, 128, 128, 255]; 4];
        let pdn = synthetic_pdn(
            2,
            2,
            PDU_INCH,
            96.0,
            96.0,
            LINEAR_RGB_ICC,
            &[SyntheticLayer {
                name: "Linear",
                colors,
                opacity: 255,
                visible: 1,
                blend: PDNB_NORMAL,
            }],
        );
        let path = write(&dir, "linear.pdn", &pdn);
        let document = load_pdn(&path).expect("load PDN");
        let pixel = document.layers()[0]
            .surface
            .get(Point::new(0, 0))
            .expect("pixel");
        assert_eq!(pixel.a, 255);
        assert!(
            (175..=200).contains(&pixel.r),
            "linear 128 → sRGB ~188, got {pixel:?}"
        );
    }

    #[test]
    fn centimeter_resolution_is_converted_to_dpi() {
        let dir = TestDir::new("pdn-jflib-cm");
        let pdn = synthetic_pdn(
            2,
            2,
            PDU_CM,
            100.0,
            50.0,
            &[],
            &[SyntheticLayer {
                name: "Layer",
                colors: vec![[0u8, 0, 0, 255]; 4],
                opacity: 255,
                visible: 1,
                blend: PDNB_NORMAL,
            }],
        );
        let path = write(&dir, "cm.pdn", &pdn);
        let document = load_pdn(&path).expect("load PDN");
        assert!((document.dpi_x() - 254.0).abs() < 0.1, "dpi x");
        assert!((document.dpi_y() - 127.0).abs() < 0.1, "dpi y");
    }

    #[test]
    fn pdn_blend_modes_roundtrip_and_new_modes_fall_back_to_normal() {
        let dir = TestDir::new("pdn-jflib-blends");
        let path = dir.file("blends.pdn");
        // PDN stores the original 14; newer editor modes fall back to Normal.
        let mut layers = Vec::new();
        for (index, mode) in BlendMode::ALL.into_iter().enumerate() {
            let mut layer = Layer::new(
                index as u64 + 1,
                format!("Mode {}", mode.label()),
                Surface::new(2, 1, Rgba8::opaque(index as u8, 0, 0)),
            );
            layer.blend_mode = mode;
            layers.push(layer);
        }
        let document = Document::from_layers(2, 1, "Blends", layers).expect("document");

        save_pdn(&document, &path).expect("save PDN");
        let loaded = load_pdn(&path).expect("load PDN");
        assert_eq!(loaded.layers().len(), BlendMode::ALL.len());
        for (index, mode) in BlendMode::ALL.into_iter().enumerate() {
            let expected = if index < 14 { mode } else { BlendMode::Normal };
            assert_eq!(loaded.layers()[index].blend_mode, expected, "blend {index}");
            assert_eq!(
                loaded.layers()[index].name,
                format!("Mode {}", mode.label())
            );
        }
    }

    #[test]
    fn load_project_and_load_image_route_pdn_files() {
        let dir = TestDir::new("pdn-jflib-routing");
        let path = dir.file("routed.pdn");
        let document = document_with_two_layers();
        save_pdn(&document, &path).expect("save PDN");

        let via_project = crate::load_project(&path).expect("load_project routes .pdn");
        assert_eq!(via_project.layers().len(), 2);
        let via_image = crate::load_image(&path).expect("load_image routes .pdn");
        assert_eq!(via_image.layers().len(), 2);
        assert_eq!(via_image.name, "routed");
    }

    #[test]
    fn save_project_routes_pdn_files_and_roundtrips() {
        let dir = TestDir::new("pdn-jflib-save-project");
        let path = dir.file("project.pdn");
        let document = document_with_two_layers();
        crate::save_project(&document, &path).expect("save_project routes .pdn");

        let loaded = crate::load_project(&path).expect("load project");
        assert_eq!(loaded.layers().len(), 2);
        assert!((loaded.dpi_x() - 300.0).abs() < 0.01);
    }

    #[test]
    fn export_overwrites_atomically() {
        let dir = TestDir::new("pdn-jflib-atomic");
        let path = dir.file("doc.pdn");
        let document = document_with_two_layers();
        save_pdn(&document, &path).expect("first save");
        save_pdn(&document, &path).expect("second save");

        let entries: Vec<_> = fs::read_dir(dir.path())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            entries.len(),
            1,
            "no temp file may be left behind: {entries:?}"
        );
        load_pdn(&path).expect("load after overwrite");
    }

    #[test]
    fn save_image_still_rejects_pdn_export() {
        let dir = TestDir::new("pdn-jflib-save-image");
        let path = dir.file("out.pdn");
        let error = io_error(
            crate::save_image(&document_with_two_layers(), &path)
                .expect_err("save_image does not export PDN"),
        );
        assert!(
            matches!(error, IoError::UnsupportedExtension { .. }),
            "unexpected error: {error:?}"
        );
        assert!(!path.exists());
    }

    #[test]
    fn corrupt_pdn_data_is_a_decode_error() {
        let dir = TestDir::new("pdn-jflib-corrupt");
        for (name, bytes) in [
            ("empty.pdn", Vec::new()),
            ("garbage.pdn", b"definitely not a pdn file".to_vec()),
        ] {
            let path = write(&dir, name, &bytes);
            match io_error(load_pdn(&path).expect_err(name)) {
                IoError::PdnDecode { code } => assert!(code < 0, "jflib error code {code}"),
                other => panic!("{name}: unexpected error: {other:?}"),
            }
        }

        // Truncating a valid file must be rejected, not panic.
        let valid = synthetic_pdn(
            4,
            3,
            PDU_INCH,
            96.0,
            96.0,
            &[],
            &[SyntheticLayer {
                name: "Layer",
                colors: vec![[1u8, 2, 3, 255]; 12],
                opacity: 255,
                visible: 1,
                blend: PDNB_NORMAL,
            }],
        );
        let truncated = write(&dir, "truncated.pdn", &valid[..valid.len() / 2]);
        assert!(matches!(
            io_error(load_pdn(&truncated).expect_err("truncated")),
            IoError::PdnDecode { .. }
        ));
    }

    #[test]
    fn oversized_file_is_rejected_without_reading_it() {
        let dir = TestDir::new("pdn-jflib-large");
        let path = dir.file("big.pdn");
        let file = fs::File::create(&path).expect("create");
        file.set_len(MAX_PROJECT_FILE_BYTES + 1).expect("set_len");
        drop(file);
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("too large")),
            IoError::PdnTooLarge { .. }
        ));
    }

    #[test]
    fn dimension_limits_are_enforced_on_import_and_export() {
        let dir = TestDir::new("pdn-jflib-limits");
        // A synthetically encoded file can exceed the editor's dimension limit;
        // decoding must reject it before allocating a surface.
        let pdn = synthetic_pdn(
            MAX_IMAGE_DIMENSION + 1,
            1,
            PDU_INCH,
            96.0,
            96.0,
            &[],
            &[SyntheticLayer {
                name: "Wide",
                colors: vec![[0u8; 4]; (MAX_IMAGE_DIMENSION + 1) as usize],
                opacity: 255,
                visible: 1,
                blend: PDNB_NORMAL,
            }],
        );
        let path = write(&dir, "wide.pdn", &pdn);
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("wide")),
            IoError::DimensionTooLarge { .. }
        ));

        // Export validates the document limits first.
        let wide = Document::from_surface(Surface::transparent(MAX_IMAGE_DIMENSION + 1, 1), "wide");
        let target = dir.file("wide-out.pdn");
        assert!(matches!(
            io_error(save_pdn(&wide, &target).expect_err("wide export")),
            IoError::DimensionTooLarge { .. }
        ));
        assert!(!target.exists());
    }
}

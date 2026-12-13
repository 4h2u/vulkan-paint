//! Cross-crate tests: Paint.NET 3 (`.pdn`) import — **multi-layer** (v1.29).
//!
//! QA builds synthetic PDN3 containers (magic + u24 XML length + XML +
//! concatenated gzip streams, BGRA8 pixels, layers × width × height × 4 bytes in
//! container order). Documented semantics: up to [`MAX_PDN_LAYERS`] layers,
//! each named "Ebene 1"…"Ebene N", visible, opaque and Normal; per-layer
//! metadata is approximated. Fewer/more pixel bytes are a
//! `PdnLengthMismatch`, too many layers a `PdnTooManyLayers`.

mod common;

use std::fs;
use std::io::Write;
use std::path::PathBuf;

use common::TempDir;
use flate2::Compression;
use flate2::write::GzEncoder;
use vpaint_core::{Document, Point, Rgba8, Surface};
use vpaint_io::{
    IoError, MAX_DECODED_BYTES, MAX_IMAGE_DIMENSION, MAX_PDN_LAYERS, MAX_PROJECT_FILE_BYTES,
    load_image, load_pdn, save_image,
};

const MAGIC: [u8; 4] = *b"PDN3";

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("gzip write");
    encoder.finish().expect("gzip finish")
}

fn xml(width: u32, height: u32, layers: u32) -> String {
    format!(
        "<pdnImage width=\"{width}\" height=\"{height}\" layers=\"{layers}\" \
         savedWithVersion=\"3.36.7.0\" />"
    )
}

fn pdn_raw(xml_bytes: &[u8], chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    let length = u32::try_from(xml_bytes.len()).expect("xml length");
    out.extend_from_slice(&length.to_le_bytes()[..3]);
    out.extend_from_slice(xml_bytes);
    for chunk in chunks {
        out.extend_from_slice(chunk);
    }
    out
}

fn pdn(xml_text: &str, chunks: &[Vec<u8>]) -> Vec<u8> {
    pdn_raw(xml_text.as_bytes(), chunks)
}

/// PDN stores straight-alpha BGRA.
fn bgra(colors: &[[u8; 4]]) -> Vec<u8> {
    colors
        .iter()
        .flat_map(|[r, g, b, a]| [*b, *g, *r, *a])
        .collect()
}

fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.file(name);
    fs::write(&path, bytes).expect("write pdn");
    path
}

fn io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got {other:?}"))
}

/// Distinct colours per layer seed (RGBA); every fourth pixel gets a layer-
/// specific alpha, so layer order and alpha survive the BGRA conversion.
fn palette(seed: u8, count: usize) -> Vec<[u8; 4]> {
    (0..count)
        .map(|index| {
            let index = index as u8;
            [
                index.wrapping_mul(17).wrapping_add(seed.wrapping_mul(29)),
                index.wrapping_mul(31).wrapping_add(seed.wrapping_mul(53)),
                index.wrapping_mul(47).wrapping_add(seed.wrapping_mul(11)),
                if index.is_multiple_of(4) { seed } else { 255 },
            ]
        })
        .collect()
}

fn concat_layers(layers: &[Vec<[u8; 4]>]) -> Vec<u8> {
    let mut raw = Vec::new();
    for layer in layers {
        raw.extend_from_slice(&bgra(layer));
    }
    raw
}

fn assert_layer(doc: &Document, index: usize, width: u32, height: u32, expected: &[[u8; 4]]) {
    let layer = &doc.layers()[index];
    assert_eq!(
        layer.name,
        format!("Ebene {}", index + 1),
        "layer {index} name"
    );
    assert!(layer.visible, "layer {index} visible");
    assert_eq!(layer.opacity, 1.0, "layer {index} opacity");
    assert_eq!(
        layer.blend_mode,
        vpaint_core::BlendMode::Normal,
        "layer {index} blend mode"
    );
    assert_eq!(
        (layer.surface.width(), layer.surface.height()),
        (width, height)
    );
    assert_eq!(layer.surface.pixels().len(), expected.len());
    for (pixel_index, (pixel, color)) in layer.surface.pixels().iter().zip(expected).enumerate() {
        assert_eq!(
            pixel.to_array(),
            *color,
            "layer {index} pixel {pixel_index} (BGRA→RGBA)"
        );
    }
}

// ---------------------------------------------------------------------------
// Single/multi-layer success
// ---------------------------------------------------------------------------

#[test]
fn single_layer_pdn_still_imports_with_documented_naming() {
    let dir = TempDir::new("pdn-single");
    let colors = palette(7, 15);
    let path = write(
        &dir,
        "My-Image.pdn",
        &pdn(&xml(5, 3, 1), &[gzip(&bgra(&colors))]),
    );
    let doc = load_pdn(&path).expect("load single-layer PDN");
    assert_eq!(doc.name, "My-Image");
    assert_eq!(doc.total_layer_count(), 1);
    assert_eq!(doc.active_layer().name, "Ebene 1");
    assert_layer(&doc, 0, 5, 3, &colors);
    // Fully transparent pixels keep their RGB channels and alpha 0.
    let transparent = [10u8, 20, 30, 0];
    let path = write(
        &dir,
        "alpha.pdn",
        &pdn(&xml(1, 1, 1), &[gzip(&bgra(&[transparent]))]),
    );
    let doc = load_pdn(&path).expect("load transparent PDN");
    assert_eq!(
        doc.layers()[0].surface.get(Point::new(0, 0)),
        Some(Rgba8::new(10, 20, 30, 0))
    );
}

#[test]
fn two_layers_are_split_in_container_order_with_names() {
    let dir = TempDir::new("pdn-two");
    let (width, height) = (4, 3);
    let bottom = palette(1, (width * height) as usize);
    let top = palette(2, (width * height) as usize);
    let raw = concat_layers(&[bottom.clone(), top.clone()]);
    // Split across the layer boundary: first chunk ends inside layer 1.
    let split = width as usize * height as usize * 4;
    let chunks = vec![
        gzip(&raw[..split - 5]),
        gzip(&raw[split - 5..split + 9]),
        gzip(&raw[split + 9..]),
    ];
    let path = write(&dir, "two.pdn", &pdn(&xml(width, height, 2), &chunks));
    let doc = load_pdn(&path).expect("load two-layer PDN");
    assert_eq!(doc.layers().len(), 2);
    assert_eq!(doc.name, "two");
    assert_layer(&doc, 0, width, height, &bottom);
    assert_layer(&doc, 1, width, height, &top);
    // The layers are visually distinct, so swapping is detectable.
    assert_ne!(
        doc.layers()[0].surface.pixels(),
        doc.layers()[1].surface.pixels()
    );
}

#[test]
fn three_layers_with_alpha_import_in_order() {
    let dir = TempDir::new("pdn-three");
    let (width, height) = (3, 2);
    let layers = vec![palette(3, 6), palette(9, 6), palette(21, 6)];
    let raw = concat_layers(&layers);
    let chunks: Vec<Vec<u8>> = raw.chunks(7).map(gzip).collect();
    let path = write(&dir, "three.pdn", &pdn(&xml(width, height, 3), &chunks));
    let doc = load_pdn(&path).expect("load three-layer PDN");
    assert_eq!(doc.layers().len(), 3);
    for (index, expected) in layers.iter().enumerate() {
        assert_layer(&doc, index, width, height, expected);
    }
    // Alpha is per layer/per pixel preserved (palette sets seed alpha every 4th px).
    for (index, expected) in layers.iter().enumerate() {
        for (pixel_index, color) in expected.iter().enumerate() {
            if pixel_index.is_multiple_of(4) {
                assert_eq!(
                    doc.layers()[index].surface.pixels()[pixel_index].a,
                    color[3],
                    "layer {index} pixel {pixel_index} alpha"
                );
            }
        }
    }
}

#[test]
fn leading_junk_and_junk_between_chunks_are_skipped() {
    let dir = TempDir::new("pdn-junk");
    let colors = palette(5, 8);
    let raw = bgra(&colors);
    let chunks = vec![
        b"leading junk".to_vec(),
        gzip(&raw[..5]),
        b"between chunks".to_vec(),
        gzip(&raw[5..]),
    ];
    let path = write(&dir, "junk.pdn", &pdn(&xml(4, 2, 1), &chunks));
    let doc = load_pdn(&path).expect("scanner skips junk");
    assert_layer(&doc, 0, 4, 2, &colors);
}

// ---------------------------------------------------------------------------
// Length mismatch / layer cap / bomb
// ---------------------------------------------------------------------------

#[test]
fn pixel_length_mismatch_is_rejected_in_both_directions() {
    let dir = TempDir::new("pdn-length");
    let (width, height) = (3, 2);
    let layer_bytes = (width * height * 4) as usize;
    let one = palette(1, (width * height) as usize);
    let two = palette(2, (width * height) as usize);

    // Two layers declared, only one layer of bytes -> actual < expected.
    let path = write(
        &dir,
        "short.pdn",
        &pdn(&xml(width, height, 2), &[gzip(&bgra(&one))]),
    );
    match io_error(load_pdn(&path).expect_err("missing second layer")) {
        IoError::PdnLengthMismatch { expected, actual } => {
            assert_eq!(expected, 2 * layer_bytes);
            assert!(actual < expected, "actual {actual} vs expected {expected}");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // One layer declared, two layers of bytes -> actual > expected.
    let path = write(
        &dir,
        "long.pdn",
        &pdn(&xml(width, height, 1), &[gzip(&concat_layers(&[one, two]))]),
    );
    match io_error(load_pdn(&path).expect_err("too many pixel bytes")) {
        IoError::PdnLengthMismatch { expected, actual } => {
            assert_eq!(expected, layer_bytes);
            assert!(actual > expected, "actual {actual} vs expected {expected}");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // Empty payload -> mismatch with actual 0.
    let path = write(&dir, "empty.pdn", &pdn(&xml(width, height, 1), &[]));
    match io_error(load_pdn(&path).expect_err("empty payload")) {
        IoError::PdnLengthMismatch { expected, actual } => {
            assert_eq!(expected, layer_bytes);
            assert_eq!(actual, 0);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn gzip_bomb_is_rejected_without_growing_the_buffer() {
    let dir = TempDir::new("pdn-bomb");
    // 4 MiB for a 2x2 single-layer surface (16 bytes).
    let bomb = vec![0xABu8; 4 * 1024 * 1024];
    let path = write(&dir, "bomb.pdn", &pdn(&xml(2, 2, 1), &[gzip(&bomb)]));
    match io_error(load_pdn(&path).expect_err("single-layer bomb")) {
        IoError::PdnLengthMismatch { expected, actual } => {
            assert_eq!(expected, 16);
            assert!(actual > expected);
        }
        other => panic!("unexpected error: {other:?}"),
    }
    // Same bomb for a two-layer surface (32 bytes expected).
    let path = write(&dir, "bomb2.pdn", &pdn(&xml(2, 2, 2), &[gzip(&bomb)]));
    match io_error(load_pdn(&path).expect_err("two-layer bomb")) {
        IoError::PdnLengthMismatch { expected, actual } => {
            assert_eq!(expected, 32);
            assert!(actual > expected);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn layer_cap_is_enforced_and_the_boundary_is_accepted() {
    let dir = TempDir::new("pdn-layers");
    let payload = gzip(&[0u8; 16]);
    // 0 layers is a format error.
    let path = write(
        &dir,
        "zero.pdn",
        &pdn(&xml(2, 2, 0), std::slice::from_ref(&payload)),
    );
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("zero layers")),
        IoError::PdnFormat { .. }
    ));
    // Above MAX_PDN_LAYERS is rejected before decompression.
    for layers in [MAX_PDN_LAYERS + 1, MAX_PDN_LAYERS * 10, 1000] {
        let path = write(
            &dir,
            &format!("cap-{layers}.pdn"),
            &pdn(&xml(2, 2, layers), std::slice::from_ref(&payload)),
        );
        match io_error(load_pdn(&path).expect_err("layer cap")) {
            IoError::PdnTooManyLayers { layers: found, max } => {
                assert_eq!(found, layers);
                assert_eq!(max, MAX_PDN_LAYERS);
            }
            other => panic!("{layers} layers: unexpected error: {other:?}"),
        }
    }
    // Exactly MAX_PDN_LAYERS 1x1 layers import successfully in order.
    let layers = MAX_PDN_LAYERS;
    let raw: Vec<u8> = (0..layers as u8)
        .flat_map(|seed| bgra(&[[seed, 1, 2, 255]]))
        .collect();
    let path = write(&dir, "max.pdn", &pdn(&xml(1, 1, layers), &[gzip(&raw)]));
    let doc = load_pdn(&path).expect("boundary layer count accepted");
    assert_eq!(doc.layers().len(), layers as usize);
    for index in 0..layers as usize {
        assert_eq!(doc.layers()[index].name, format!("Ebene {}", index + 1));
        assert_eq!(
            doc.layers()[index].surface.get(Point::new(0, 0)),
            Some(Rgba8::new(index as u8, 1, 2, 255))
        );
    }
}

// ---------------------------------------------------------------------------
// Header/XML/gzip/dimension limits
// ---------------------------------------------------------------------------

#[test]
fn magic_xml_and_length_errors_are_rejected() {
    let dir = TempDir::new("pdn-header-errors");
    let payload = gzip(&[0u8; 16]);

    let mut bad_magic = pdn(&xml(2, 2, 1), std::slice::from_ref(&payload));
    bad_magic[..4].copy_from_slice(b"PDN2");
    for (name, bytes) in [
        ("magic.pdn", bad_magic),
        ("short.pdn", b"PDN".to_vec()),
        ("empty.pdn", Vec::new()),
        ("header-only.pdn", MAGIC.to_vec()),
    ] {
        let path = write(&dir, name, &bytes);
        assert!(
            matches!(
                io_error(load_pdn(&path).expect_err(name)),
                IoError::PdnFormat { .. }
            ),
            "{name} must be a format error"
        );
    }

    let mut zero_length = MAGIC.to_vec();
    zero_length.extend_from_slice(&[0, 0, 0]);
    zero_length.extend_from_slice(&payload);
    let path = write(&dir, "zero-xml.pdn", &zero_length);
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("zero xml")),
        IoError::PdnFormat { .. }
    ));
    let mut beyond = MAGIC.to_vec();
    beyond.extend_from_slice(&[100, 0, 0]);
    beyond.extend_from_slice(b"<pdnImage");
    let path = write(&dir, "beyond.pdn", &beyond);
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("xml beyond file")),
        IoError::PdnFormat { .. }
    ));
    let mut huge_xml = Vec::new();
    huge_xml.extend_from_slice(&MAGIC);
    let declared: u32 = 1024 * 1024 + 1;
    huge_xml.extend_from_slice(&declared.to_le_bytes()[..3]);
    let path = write(&dir, "huge-xml.pdn", &huge_xml);
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("xml limit")),
        IoError::PdnFormat { .. }
    ));

    let invalid_utf8 = pdn_raw(&[0xff, 0xfe, 0xfd], std::slice::from_ref(&payload));
    let path = write(&dir, "utf8.pdn", &invalid_utf8);
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("invalid utf8")),
        IoError::PdnFormat { .. }
    ));
    for (index, header) in [
        "no root element",
        "<pdnImageX width=\"2\" height=\"2\" layers=\"1\" />",
        "<pdnImage height=\"2\" layers=\"1\" />",
        "<pdnImage width=\"2\" layers=\"1\" />",
        "<pdnImage width=\"2\" height=\"2\" />",
        "<pdnImage width=\"two\" height=\"2\" layers=\"1\" />",
        "<pdnImage width=\"2\" height=\"2\" layers=\"-1\" />",
    ]
    .iter()
    .enumerate()
    {
        let path = write(
            &dir,
            &format!("xml-{index}.pdn"),
            &pdn(header, std::slice::from_ref(&payload)),
        );
        assert!(
            matches!(
                io_error(load_pdn(&path).expect_err(header)),
                IoError::PdnFormat { .. }
            ),
            "header {index}: {header}"
        );
    }
}

#[test]
fn gzip_and_pixel_errors_are_rejected() {
    let dir = TempDir::new("pdn-gzip-errors");
    let colors = palette(4, 6);
    let raw = bgra(&colors);

    // No gzip stream at all -> incomplete pixel data (length mismatch).
    let path = write(
        &dir,
        "plain.pdn",
        &pdn(&xml(3, 2, 1), &[b"not gzip".to_vec()]),
    );
    match io_error(load_pdn(&path).expect_err("no gzip stream")) {
        IoError::PdnLengthMismatch { expected, actual } => {
            assert_eq!(expected, 24);
            assert_eq!(actual, 0);
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // Valid but too short decompressed data -> length mismatch.
    let path = write(
        &dir,
        "short-pixels.pdn",
        &pdn(&xml(3, 2, 1), &[gzip(&raw[..10])]),
    );
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("incomplete pixels")),
        IoError::PdnLengthMismatch { .. }
    ));

    // Corrupt deflate body / truncated trailer -> PdnPixels.
    let mut corrupt = gzip(&raw);
    let body_offset = 10usize.min(corrupt.len() - 1);
    corrupt[body_offset] ^= 0xFF;
    let path = write(&dir, "corrupt.pdn", &pdn(&xml(3, 2, 1), &[corrupt]));
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("corrupt gzip")),
        IoError::PdnPixels { .. }
    ));
    let mut truncated = gzip(&raw);
    truncated.truncate(truncated.len() / 2);
    let path = write(&dir, "truncated.pdn", &pdn(&xml(3, 2, 1), &[truncated]));
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("truncated gzip")),
        IoError::PdnPixels { .. }
    ));
}

#[test]
fn dimension_budget_and_file_limits_are_enforced() {
    let dir = TempDir::new("pdn-limits");
    let payload = gzip(&[0u8; 16]);

    for (width, height) in [
        (MAX_IMAGE_DIMENSION + 1, 1),
        (1, MAX_IMAGE_DIMENSION + 1),
        (u32::MAX, 2),
    ] {
        let path = write(
            &dir,
            &format!("dim-{width}x{height}.pdn"),
            &pdn(&xml(width, height, 1), std::slice::from_ref(&payload)),
        );
        match io_error(load_pdn(&path).expect_err("dimension limit")) {
            IoError::DimensionTooLarge {
                width: found_width,
                height: found_height,
                max,
            } => {
                assert_eq!((found_width, found_height), (width, height));
                assert_eq!(max, MAX_IMAGE_DIMENSION);
            }
            other => panic!("unexpected dimension error: {other:?}"),
        }
    }

    // Full 16384² single-layer surface exceeds the decoded byte budget
    // (1 GiB > 512 MiB) and is rejected before decompression.
    let path = write(
        &dir,
        "budget.pdn",
        &pdn(
            &xml(MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION, 1),
            std::slice::from_ref(&payload),
        ),
    );
    match io_error(load_pdn(&path).expect_err("byte budget")) {
        IoError::ByteBudgetExceeded { max, .. } => assert_eq!(max, MAX_DECODED_BYTES),
        other => panic!("unexpected budget error: {other:?}"),
    }
    // Two layers of 8192² (also 1 GiB total) exceed the budget as well.
    let path = write(
        &dir,
        "budget-layers.pdn",
        &pdn(&xml(8192, 8193, 2), std::slice::from_ref(&payload)),
    );
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("layer byte budget")),
        IoError::ByteBudgetExceeded { .. }
    ));

    // Files above MAX_PROJECT_FILE_BYTES are rejected by metadata only (sparse).
    let sparse = dir.file("huge.pdn");
    let file = fs::File::create(&sparse).expect("create sparse");
    file.set_len(MAX_PROJECT_FILE_BYTES + 1)
        .expect("set sparse length");
    match io_error(load_pdn(&sparse).expect_err("file size limit")) {
        IoError::PdnTooLarge { bytes, max, .. } => {
            assert_eq!(bytes, MAX_PROJECT_FILE_BYTES + 1);
            assert_eq!(max, MAX_PROJECT_FILE_BYTES);
        }
        other => panic!("unexpected file-size error: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Routing / regressions
// ---------------------------------------------------------------------------

#[test]
fn pdn_routing_is_case_insensitive_and_export_is_rejected() {
    let dir = TempDir::new("pdn-routing");
    let (width, height) = (2, 2);
    let bottom = palette(1, 4);
    let top = palette(2, 4);
    let bytes = pdn(
        &xml(width, height, 2),
        &[gzip(&concat_layers(&[bottom.clone(), top.clone()]))],
    );
    for name in ["routed.pdn", "routed.PDN", "routed.Pdn"] {
        let path = write(&dir, name, &bytes);
        let doc = load_image(&path).expect("load_image routes .pdn");
        assert_eq!(doc.name, "routed");
        assert_eq!(doc.layers().len(), 2);
        assert_layer(&doc, 0, width, height, &bottom);
        assert_layer(&doc, 1, width, height, &top);
    }

    let doc = Document::from_surface(Surface::new(2, 2, Rgba8::opaque(1, 2, 3)), "out");
    let target = dir.file("out.pdn");
    match io_error(save_image(&doc, &target).expect_err("pdn export unsupported")) {
        IoError::UnsupportedExtension { .. } => {}
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(!target.exists());
}

#[test]
fn other_formats_are_unaffected_by_the_pdn_path() {
    let dir = TempDir::new("pdn-regression");
    let surface = {
        let mut surface = Surface::transparent(4, 3);
        for y in 0..3 {
            for x in 0..4 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(x as u8 * 60, y as u8 * 80, 40, 255),
                );
            }
        }
        surface
    };
    let doc = Document::from_surface(surface, "regression");
    for extension in ["png", "tga", "qoi", "bmp", "tiff"] {
        let path = dir.file(&format!("regression.{extension}"));
        save_image(&doc, &path).unwrap_or_else(|error| panic!(".{extension} save: {error}"));
        let loaded = load_image(&path).unwrap_or_else(|error| panic!(".{extension} load: {error}"));
        assert_eq!((loaded.width(), loaded.height()), (4, 3), ".{extension}");
    }
    let project = dir.file("regression.vpaint");
    vpaint_io::save_project(&doc, &project).expect("save project");
    let loaded = vpaint_io::load_project(&project).expect("load project");
    assert_eq!((loaded.width(), loaded.height()), (4, 3));
}

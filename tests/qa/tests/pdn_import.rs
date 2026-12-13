//! Cross-crate tests: Paint.NET 3 (`.pdn`) single-layer import.
//!
//! QA builds its own synthetic PDN3 containers (magic + u24 XML length + XML +
//! concatenated gzip streams, BGRA8 pixels) and checks the documented contract:
//! BGRA→RGBA + alpha, one/multiple chunks, name/routing, multi-layer rejection,
//! magic/XML/gzip/length errors, dimension/file limits and no format
//! regressions.

mod common;

use std::fs;
use std::io::Write;
use std::path::PathBuf;

use common::TempDir;
use flate2::Compression;
use flate2::write::GzEncoder;
use vpaint_core::{Document, Point, Rgba8, Surface};
use vpaint_io::{
    IoError, MAX_IMAGE_DIMENSION, MAX_PROJECT_FILE_BYTES, load_image, load_pdn, save_image,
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

/// Build a PDN3 container from raw XML bytes and already-compressed chunks.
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

/// PDN pixel storage is straight-alpha BGRA.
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

fn pattern_colors(width: u32, height: u32, seed: u8) -> Vec<[u8; 4]> {
    let mut colors = Vec::new();
    for y in 0..height {
        for x in 0..width {
            colors.push([
                (x as u8).wrapping_mul(31).wrapping_add(seed),
                (y as u8).wrapping_mul(47).wrapping_add(seed),
                ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                ((x * 23 + y * 41 + seed as u32) % 256) as u8,
            ]);
        }
    }
    colors
}

fn assert_surface_matches(doc: &Document, width: u32, height: u32, expected: &[[u8; 4]]) {
    assert_eq!((doc.width(), doc.height()), (width, height));
    let pixels = doc.layers()[0].surface.pixels();
    assert_eq!(pixels.len(), expected.len());
    for (index, (pixel, color)) in pixels.iter().zip(expected).enumerate() {
        assert_eq!(pixel.to_array(), *color, "pixel {index} (BGRA→RGBA)");
    }
}

// ---------------------------------------------------------------------------
// Success cases
// ---------------------------------------------------------------------------

#[test]
fn single_layer_pdn_imports_bgra_alpha_and_name() {
    let dir = TempDir::new("pdn-single");
    let colors = pattern_colors(5, 3, 7);
    let path = write(
        &dir,
        "My-Image.pdn",
        &pdn(&xml(5, 3, 1), &[gzip(&bgra(&colors))]),
    );
    let doc = load_pdn(&path).expect("load PDN");
    assert_eq!(doc.name, "My-Image");
    assert_eq!(doc.total_layer_count(), 1);
    assert_surface_matches(&doc, 5, 3, &colors);
    assert_eq!(doc.layers()[0].blend_mode, vpaint_core::BlendMode::Normal);
    // Transparent pixels keep alpha 0 and their RGB channels.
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
fn multiple_gzip_chunks_and_leading_junk_are_concatenated() {
    let dir = TempDir::new("pdn-chunks");
    let colors = pattern_colors(6, 4, 3);
    let raw = bgra(&colors);
    // Split at odd byte offsets and put junk between the streams.
    let chunks = vec![
        gzip(&raw[..7]),
        b"not gzip data".to_vec(),
        gzip(&raw[7..31]),
        gzip(&raw[31..raw.len() - 5]),
        gzip(&raw[raw.len() - 5..]),
    ];
    let path = write(&dir, "chunks.pdn", &pdn(&xml(6, 4, 1), &chunks));
    let doc = load_pdn(&path).expect("load multi-chunk PDN");
    assert_surface_matches(&doc, 6, 4, &colors);
}

#[test]
fn extra_pixels_are_truncated_and_gzip_bombs_are_capped() {
    let dir = TempDir::new("pdn-caps");
    let colors = pattern_colors(2, 2, 1);
    let mut raw = bgra(&colors);
    raw.extend_from_slice(&[9u8; 32]);
    let path = write(&dir, "extra.pdn", &pdn(&xml(2, 2, 1), &[gzip(&raw)]));
    let doc = load_pdn(&path).expect("extra bytes ignored");
    assert_surface_matches(&doc, 2, 2, &colors);

    // A gzip stream with far more data than the surface needs is capped at
    // width * height * 4 bytes (gzip-bomb safe) and succeeds.
    let bomb = vec![0xABu8; 4 * 1024 * 1024];
    let path = write(&dir, "bomb.pdn", &pdn(&xml(2, 2, 1), &[gzip(&bomb)]));
    let doc = load_pdn(&path).expect("gzip bomb is capped");
    assert_surface_matches(&doc, 2, 2, &[[0xAB, 0xAB, 0xAB, 0xAB]; 4]);
}

#[test]
fn xml_attribute_variants_are_accepted() {
    let dir = TempDir::new("pdn-xml-variants");
    let colors = pattern_colors(2, 1, 0);
    let variants = [
        // Single quotes.
        "<pdnImage width='2' height='1' layers='1' savedWithVersion='3.36.7.0' />".to_owned(),
        // Extra attributes and different order.
        "<pdnImage savedWithVersion=\"3.36.7.0\" layers=\"1\" height=\"1\" \
         width=\"2\" extra=\"ignored\"></pdnImage>"
            .to_owned(),
    ];
    for (index, header) in variants.iter().enumerate() {
        let path = write(
            &dir,
            &format!("variant-{index}.pdn"),
            &pdn(header, &[gzip(&bgra(&colors))]),
        );
        let doc = load_pdn(&path).expect("xml variant");
        assert_surface_matches(&doc, 2, 1, &colors);
    }
}

// ---------------------------------------------------------------------------
// Rejections: multi-layer, magic, XML, gzip, limits
// ---------------------------------------------------------------------------

#[test]
fn multi_layer_pdn_is_rejected_with_the_declared_layer_count() {
    let dir = TempDir::new("pdn-multilayer");
    let colors = pattern_colors(2, 2, 1);
    for layers in [2u32, 3, 10, 1000] {
        let path = write(
            &dir,
            &format!("layers-{layers}.pdn"),
            &pdn(&xml(2, 2, layers), &[gzip(&bgra(&colors))]),
        );
        match io_error(load_pdn(&path).expect_err("multi-layer rejected")) {
            IoError::PdnLayeredUnsupported { layers: found } => assert_eq!(found, layers),
            other => panic!("unexpected error for {layers} layers: {other:?}"),
        }
    }
}

#[test]
fn magic_xml_and_length_errors_are_rejected() {
    let dir = TempDir::new("pdn-header-errors");
    let colors = pattern_colors(2, 2, 1);
    let payload = gzip(&bgra(&colors));

    // Wrong magic / too short / empty file.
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

    // Zero XML length and XML length beyond the file.
    let mut zero_length = MAGIC.to_vec();
    zero_length.extend_from_slice(&[0, 0, 0]);
    zero_length.extend_from_slice(&payload);
    let path = write(&dir, "zero-xml.pdn", &zero_length);
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("zero xml length")),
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

    // XML header over the 1 MiB limit is rejected before parsing.
    let mut huge_xml = Vec::new();
    huge_xml.extend_from_slice(&MAGIC);
    let declared: u32 = 1024 * 1024 + 1;
    huge_xml.extend_from_slice(&declared.to_le_bytes()[..3]);
    let path = write(&dir, "huge-xml.pdn", &huge_xml);
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("xml limit")),
        IoError::PdnFormat { .. }
    ));

    // Invalid UTF-8 and malformed roots/attributes.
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
        "<pdnImage width=\"2\" height=\"2\" layers=\"0\" />",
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
    let colors = pattern_colors(3, 2, 2);
    let raw = bgra(&colors);

    // No gzip stream at all -> incomplete pixel data.
    let path = write(
        &dir,
        "plain.pdn",
        &pdn(&xml(3, 2, 1), &[b"not gzip".to_vec()]),
    );
    match io_error(load_pdn(&path).expect_err("no gzip stream")) {
        IoError::PdnPixels { detail } => {
            assert!(detail.contains("incomplete"), "detail: {detail}");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    // Valid but too short decompressed data.
    let path = write(
        &dir,
        "short-pixels.pdn",
        &pdn(&xml(3, 2, 1), &[gzip(&raw[..10])]),
    );
    assert!(matches!(
        io_error(load_pdn(&path).expect_err("incomplete pixels")),
        IoError::PdnPixels { .. }
    ));

    // Corrupt deflate body and truncated gzip trailer.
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
fn dimension_and_file_limits_are_enforced() {
    let dir = TempDir::new("pdn-limits");
    let colors = pattern_colors(1, 1, 0);
    let payload = gzip(&bgra(&colors));

    // Dimensions above MAX_IMAGE_DIMENSION are rejected before decompression.
    for (width, height) in [
        (MAX_IMAGE_DIMENSION + 1, 1),
        (1, MAX_IMAGE_DIMENSION + 1),
        (MAX_IMAGE_DIMENSION + 1, MAX_IMAGE_DIMENSION + 1),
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
    let colors = pattern_colors(2, 2, 5);
    let bytes = pdn(&xml(2, 2, 1), &[gzip(&bgra(&colors))]);
    for name in ["routed.pdn", "routed.PDN", "routed.Pdn"] {
        let path = write(&dir, name, &bytes);
        let doc = load_image(&path).expect("load_image routes .pdn");
        assert_eq!(doc.name, "routed");
        assert_surface_matches(&doc, 2, 2, &colors);
    }

    // `.pdn` export stays unsupported and creates no file.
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
    let doc = Document::from_surface(surface.clone(), "regression");
    for extension in ["png", "tga", "qoi", "bmp", "tiff"] {
        let path = dir.file(&format!("regression.{extension}"));
        save_image(&doc, &path).unwrap_or_else(|error| panic!(".{extension} save: {error}"));
        let loaded = load_image(&path).unwrap_or_else(|error| panic!(".{extension} load: {error}"));
        assert_eq!((loaded.width(), loaded.height()), (4, 3), ".{extension}");
    }
    // A `.vpaint` project still loads through its own path.
    let project = dir.file("regression.vpaint");
    vpaint_io::save_project(&doc, &project).expect("save project");
    let loaded = vpaint_io::load_project(&project).expect("load project");
    assert_eq!((loaded.width(), loaded.height()), (4, 3));
}

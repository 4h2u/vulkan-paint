//! Cross-crate tests: uncompressed BGRA DDS export (task-106).
//!
//! The exporter writes a plain `DDS ` + 124-byte header file with
//! `DDSD_CAPS|HEIGHT|WIDTH|PITCH|PIXELFORMAT`, `DDPF_RGB|ALPHAPIXELS`, 32 bpp,
//! standard BGRA masks and top-down BGRA rows; the matching fallback reader
//! decodes exactly that layout because `image` only handles DXT. These tests
//! validate the header bytes independently, the export -> re-import roundtrip,
//! atomic overwrite, content detection, error paths and DXT-import regressions.

mod common;

use std::fs;

use common::TempDir;
use vpaint_core::{Document, Point, Rgba8, Surface};
use vpaint_io::{IoError, MAX_IMAGE_DIMENSION, load_image, save_image};

// Header offsets from the DDS spec.
const DDS_MAGIC: &[u8; 4] = b"DDS ";
const DDS_HEADER_SIZE: u32 = 124;
const DDS_PIXELFORMAT_SIZE: u32 = 32;
const DDSD_CAPS: u32 = 0x1;
const DDSD_HEIGHT: u32 = 0x2;
const DDSD_WIDTH: u32 = 0x4;
const DDSD_PITCH: u32 = 0x8;
const DDSD_PIXELFORMAT: u32 = 0x1000;
const DDPF_ALPHAPIXELS: u32 = 0x1;
const DDPF_RGB: u32 = 0x40;
const DDSCAPS_TEXTURE: u32 = 0x1000;

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn visible_pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            // Visible alphas only: `save_image` writes the composite, which
            // normalizes RGB under alpha 0.
            let alpha = match (x + y) % 4 {
                0 => 1,
                1 => 128,
                2 => 254,
                _ => 255,
            };
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    alpha,
                ),
            );
        }
    }
    surface
}

fn document(width: u32, height: u32) -> Document {
    Document::from_surface(visible_pattern_surface(width, height, 5), "dds-test")
}

fn downcast_io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got: {other:?}"))
}

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
}

// ---------------------------------------------------------------------------
// Header layout
// ---------------------------------------------------------------------------

#[test]
fn dds_header_matches_the_documented_uncompressed_bgra_layout() {
    let dir = TempDir::new("dds-header");
    let path = dir.file("header.dds");
    let doc = document(3, 2);
    save_image(&doc, &path).expect("save dds");
    let bytes = fs::read(&path).expect("read dds");

    // Magic + fixed header + 3x2 BGRA pixels.
    assert_eq!(bytes.len(), 128 + 3 * 2 * 4);
    assert_eq!(&bytes[0..4], DDS_MAGIC);
    assert_eq!(u32_at(&bytes, 4), DDS_HEADER_SIZE);
    assert_eq!(
        u32_at(&bytes, 8),
        DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PITCH | DDSD_PIXELFORMAT
    );
    assert_eq!(u32_at(&bytes, 12), 2, "height");
    assert_eq!(u32_at(&bytes, 16), 3, "width");
    assert_eq!(u32_at(&bytes, 20), 3 * 4, "pitch = width * 4 bytes");
    assert_eq!(u32_at(&bytes, 24), 0, "depth");
    assert_eq!(u32_at(&bytes, 28), 0, "one mip level (count 0)");
    // reserved1[11] (44 bytes) is zeroed.
    assert!(bytes[32..76].iter().all(|byte| *byte == 0));

    // DDS_PIXELFORMAT.
    assert_eq!(u32_at(&bytes, 76), DDS_PIXELFORMAT_SIZE);
    assert_eq!(
        u32_at(&bytes, 80),
        DDPF_RGB | DDPF_ALPHAPIXELS,
        "uncompressed RGB with alpha pixels"
    );
    assert_eq!(u32_at(&bytes, 84), 0, "no FourCC (uncompressed)");
    assert_eq!(u32_at(&bytes, 88), 32, "32 bits per pixel");
    assert_eq!(u32_at(&bytes, 92), 0x00ff_0000, "R mask");
    assert_eq!(u32_at(&bytes, 96), 0x0000_ff00, "G mask");
    assert_eq!(u32_at(&bytes, 100), 0x0000_00ff, "B mask");
    assert_eq!(u32_at(&bytes, 104), 0xff00_0000, "A mask");
    assert_eq!(u32_at(&bytes, 108), DDSCAPS_TEXTURE);
    assert!(bytes[112..128].iter().all(|byte| *byte == 0));

    // Pixel payload: top-down rows, BGRA order, straight alpha.
    let composite = doc.composite();
    for y in 0..2i32 {
        for x in 0..3i32 {
            let pixel = composite.get(Point::new(x, y)).unwrap();
            let index = 128 + (y as usize * 3 + x as usize) * 4;
            assert_eq!(
                &bytes[index..index + 4],
                &[pixel.b, pixel.g, pixel.r, pixel.a],
                "BGRA pixel at ({x},{y})"
            );
        }
    }
    assert!(bytes[112..128].iter().all(|byte| *byte == 0));
}

// ---------------------------------------------------------------------------
// Roundtrip / re-import
// ---------------------------------------------------------------------------

#[test]
fn dds_export_import_roundtrip_keeps_pixels_alpha_and_size() {
    let dir = TempDir::new("dds-roundtrip");
    let path = dir.file("rounded.dds");
    let doc = document(6, 4);
    save_image(&doc, &path).expect("save dds");
    let loaded = load_image(&path).expect("load own dds export");
    assert_eq!((loaded.width(), loaded.height()), (6, 4));
    assert_eq!(loaded.name, "rounded");
    assert_eq!(loaded.layers().len(), 1);
    let original = doc.composite();
    assert_eq!(loaded.layers()[0].surface, original);
    // Alpha is preserved byte-identically (straight, non-premultiplied).
    for (source, result) in original
        .pixels()
        .iter()
        .zip(loaded.layers()[0].surface.pixels())
    {
        assert_eq!(source.a, result.a);
    }
}

#[test]
fn dds_roundtrip_works_for_tiny_and_odd_sizes() {
    let dir = TempDir::new("dds-sizes");
    for (width, height) in [(1u32, 1u32), (1, 7), (7, 1), (5, 3), (13, 2)] {
        let path = dir.file(&format!("size-{width}x{height}.dds"));
        let doc = document(width, height);
        save_image(&doc, &path).expect("save dds");
        let bytes = fs::read(&path).expect("read dds");
        assert_eq!(bytes.len(), 128 + width as usize * height as usize * 4);
        assert_eq!(u32_at(&bytes, 20), width * 4);
        let loaded = load_image(&path).expect("load dds");
        assert_eq!((loaded.width(), loaded.height()), (width, height));
        assert_eq!(loaded.layers()[0].surface, doc.composite());
    }
}

#[test]
fn dds_export_writes_the_composite_of_layered_documents() {
    let dir = TempDir::new("dds-composite");
    let path = dir.file("layered.dds");
    let mut doc = Document::new(5, 4);
    doc.active_layer_mut().surface = Surface::new(5, 4, Rgba8::opaque(10, 20, 30));
    let top = doc.add_layer("Oben");
    doc.layers_mut()[top].surface = Surface::new(5, 4, Rgba8::new(200, 100, 50, 128));
    save_image(&doc, &path).expect("save dds");
    let loaded = load_image(&path).expect("load dds");
    assert_eq!(loaded.layers()[0].surface, doc.composite());
}

#[test]
fn dds_extension_matching_is_case_insensitive() {
    let dir = TempDir::new("dds-case");
    let path = dir.file("BILD.DDS");
    save_image(&document(2, 2), &path).expect("save uppercase dds");
    assert!(&fs::read(&path).expect("read")[0..4] == DDS_MAGIC);
    assert_eq!(load_image(&path).expect("load").width(), 2);
}

// ---------------------------------------------------------------------------
// Atomic overwrite / content detection
// ---------------------------------------------------------------------------

#[test]
fn dds_export_is_atomic_and_overwrites_without_leftovers() {
    let dir = TempDir::new("dds-atomic");
    let path = dir.file("overwrite.dds");
    // Pre-existing garbage file is replaced.
    fs::write(&path, b"old garbage").expect("write garbage");
    save_image(&document(3, 2), &path).expect("first save");
    assert_eq!(load_image(&path).expect("load first").width(), 3);
    // Larger document overwrites the file completely (no trailing old bytes).
    save_image(&document(4, 5), &path).expect("second save");
    let bytes = fs::read(&path).expect("read");
    assert_eq!(bytes.len(), 128 + 4 * 5 * 4);
    let loaded = load_image(&path).expect("load second");
    assert_eq!((loaded.width(), loaded.height()), (4, 5));
    // Exactly one file (no temp leftovers).
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries.len(), 1, "no temporary files: {entries:?}");
}

#[test]
fn dds_is_detected_from_content_not_extension() {
    let dir = TempDir::new("dds-detection");
    let source = dir.file("source.dds");
    save_image(&document(4, 3), &source).expect("save dds");
    let disguised = dir.file("disguised.dat");
    fs::copy(&source, &disguised).expect("copy");
    let loaded = load_image(&disguised).expect("content detection for uncompressed DDS");
    assert_eq!((loaded.width(), loaded.height()), (4, 3));
    assert_eq!(loaded.layers()[0].surface, document(4, 3).composite());
}

// ---------------------------------------------------------------------------
// Errors and DXT regression
// ---------------------------------------------------------------------------

#[test]
fn corrupt_and_truncated_dds_files_are_rejected() {
    let dir = TempDir::new("dds-corrupt");
    let valid = dir.file("valid.dds");
    save_image(&document(3, 3), &valid).expect("save valid");
    let bytes = fs::read(&valid).expect("read valid");

    // Truncated header.
    let short = dir.file("short.dds");
    fs::write(&short, &bytes[..40]).expect("write short");
    assert!(load_image(&short).is_err());
    // Header only, no pixel payload (report the expected uncompressed layout).
    let header_only = dir.file("header-only.dds");
    fs::write(&header_only, &bytes[..128]).expect("write header only");
    assert!(load_image(&header_only).is_err());
    // Corrupt masks: the fallback detector refuses the layout and `image` fails.
    let mut bad_masks = bytes.clone();
    bad_masks[92..96].copy_from_slice(&0u32.to_le_bytes()); // R mask invalid
    let bad = dir.file("bad-masks.dds");
    fs::write(&bad, &bad_masks).expect("write bad masks");
    assert!(load_image(&bad).is_err());
    // Every failure is a structured IoError, never a panic.
    for path in [short, header_only, bad] {
        let error = load_image(&path).expect_err("must be rejected");
        let _: IoError = downcast_io_error(error);
    }
}

#[test]
fn oversized_uncompressed_dds_is_rejected_before_decoding() {
    let dir = TempDir::new("dds-oversized");
    let valid = dir.file("valid.dds");
    save_image(&document(2, 2), &valid).expect("save dds");
    let mut bytes = fs::read(&valid).expect("read");
    let too_large = MAX_IMAGE_DIMENSION + 50;
    bytes[12..16].copy_from_slice(&too_large.to_le_bytes()); // height
    bytes[16..20].copy_from_slice(&too_large.to_le_bytes()); // width
    let path = dir.file("huge.dds");
    fs::write(&path, bytes).expect("write huge");
    let error = load_image(&path).expect_err("oversized DDS must fail");
    assert!(
        matches!(downcast_io_error(error), IoError::DimensionTooLarge { .. }),
        "expected DimensionTooLarge"
    );
}

#[test]
fn missing_dds_and_missing_parent_directories_are_structured_errors() {
    let dir = TempDir::new("dds-errors");
    let missing = dir.file("missing.dds");
    assert!(matches!(
        downcast_io_error(load_image(&missing).expect_err("missing file")),
        IoError::ReadFile { .. }
    ));
    let save_path = dir.path().join("no-such-dir").join("out.dds");
    let error = save_image(&document(2, 2), &save_path).expect_err("missing parent dir");
    assert!(matches!(
        downcast_io_error(error),
        IoError::WriteFile { .. }
    ));
    assert!(!save_path.exists());
}

#[test]
fn dxt_compressed_dds_import_still_works() {
    // Regression: the fixture is DXT1 (FourCC) and must keep going through the
    // `image` decoder, not the uncompressed fallback.
    let dir = TempDir::new("dds-dxt-regression");
    let path = dir.file("tiny.dds");
    fs::copy(fixture("tiny.dds"), &path).expect("copy fixture");
    let loaded = load_image(&path).expect("load DXT fixture");
    assert_eq!((loaded.width(), loaded.height()), (4, 4));
    let pixel = loaded.layers()[0].surface.get(Point::new(0, 0)).unwrap();
    assert_eq!(pixel.a, 255);
    assert!(pixel.r > 200 && pixel.g < 60 && pixel.b < 60);
    // Content detection for DXT with a .dat extension as well.
    let disguised = dir.file("tiny-dxt.dat");
    fs::copy(fixture("tiny.dds"), &disguised).expect("copy");
    assert_eq!(
        load_image(&disguised)
            .expect("DXT content detection")
            .width(),
        4
    );
}

//! Cross-crate tests: extended image formats.
//!
//! Covers the new lossless export/import formats (TGA, TIFF, QOI), the
//! DXT-compressed DDS via fixture and import-only AVIF (default feature),
//! content-vs-extension detection, atomic writes, corrupt/oversized input
//! handling and regressions for the pre-existing PNG/JPEG/WebP/BMP support.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use vpaint_core::{Document, Point, Rgba8, Surface};
use vpaint_io::{IoError, MAX_IMAGE_DIMENSION, load_image, save_image};

fn px(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

/// 5x4 pattern with varied RGB and visible alpha values (all >= 1).
///
/// `save_image` writes the composite; `blend_over` normalizes fully transparent
/// pixels, so exact-lossless roundtrip assertions use only visible pixels.
fn pattern_surface() -> Surface {
    let mut surface = Surface::transparent(5, 4);
    for y in 0..4 {
        for x in 0..5 {
            let alpha = match (x + y) % 4 {
                0 => 1,
                1 => 128,
                2 => 254,
                _ => 255,
            };
            surface.set(
                Point::new(x, y),
                Rgba8::new(
                    (x * 40 + 10) as u8,
                    (y * 50 + 20) as u8,
                    ((x + y) * 25 + 5) as u8,
                    alpha,
                ),
            );
        }
    }
    surface
}

fn pattern_document() -> Document {
    Document::from_surface(pattern_surface(), "format-test")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
}

fn downcast_io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got: {other:?}"))
}

fn assert_document_matches(doc: &Document, context: &str) {
    assert_eq!((doc.width(), doc.height()), (5, 4), "{context}");
    assert_eq!(doc.layers().len(), 1, "{context}");
    assert_eq!(
        doc.layers()[0].surface,
        pattern_surface(),
        "{context}: pixels/alpha must survive the roundtrip"
    );
}

// ---------------------------------------------------------------------------
// New lossless export/import formats
// ---------------------------------------------------------------------------

#[test]
fn tga_roundtrip_is_lossless() {
    let dir = TempDir::new("tga-roundtrip");
    let path = dir.file("image.tga");
    save_image(&pattern_document(), &path).expect("save tga");
    assert!(path.exists());
    let loaded = load_image(&path).expect("load tga");
    assert_eq!(loaded.name, "image");
    assert_document_matches(&loaded, "tga");
}

#[test]
fn tiff_roundtrip_is_lossless_for_both_extensions() {
    for extension in ["tif", "tiff", "TIF"] {
        let dir = TempDir::new("tiff-roundtrip");
        let path = dir.file(&format!("photo.{extension}"));
        save_image(&pattern_document(), &path).expect("save tiff");
        let loaded = load_image(&path).expect("load tiff");
        assert_eq!(loaded.name, "photo");
        assert_document_matches(&loaded, &format!("tiff .{extension}"));
    }
}

#[test]
fn qoi_roundtrip_is_lossless() {
    let dir = TempDir::new("qoi-roundtrip");
    let path = dir.file("image.qoi");
    save_image(&pattern_document(), &path).expect("save qoi");
    let loaded = load_image(&path).expect("load qoi");
    assert_document_matches(&loaded, "qoi");
    // QOI magic must be present in the saved file.
    assert!(
        fs::read(&path).expect("read").starts_with(b"qoif"),
        "QOI magic bytes expected"
    );
}

#[test]
fn new_formats_roundtrip_1x1_and_flat_alpha() {
    let dir = TempDir::new("tiny-formats");
    for (extension, color) in [
        ("tga", Rgba8::new(1, 2, 3, 1)),
        ("tiff", Rgba8::new(200, 100, 50, 128)),
        ("qoi", Rgba8::new(255, 255, 255, 255)),
    ] {
        let path = dir.file(&format!("tiny.{extension}"));
        let doc = Document::from_surface(Surface::new(1, 1, color), "tiny");
        save_image(&doc, &path).expect("save tiny");
        let loaded = load_image(&path).expect("load tiny");
        assert_eq!(loaded.width(), 1);
        assert_eq!(loaded.height(), 1);
        assert_eq!(
            loaded.layers()[0].surface.get(Point::new(0, 0)),
            Some(color)
        );
    }
}

#[test]
fn fully_transparent_pixels_stay_transparent_in_export_formats() {
    // The composite normalizes RGB under alpha 0; the exported files must at
    // least preserve the zero alpha (invisible pixel) for all formats.
    let dir = TempDir::new("transparent-formats");
    let mut surface = Surface::transparent(2, 2);
    surface.set(Point::new(0, 0), Rgba8::new(200, 100, 50, 0));
    surface.set(Point::new(1, 0), Rgba8::WHITE);
    let doc = Document::from_surface(surface, "transparent");
    for extension in ["png", "tga", "tiff", "qoi", "webp", "bmp"] {
        let path = dir.file(&format!("transparent.{extension}"));
        save_image(&doc, &path).expect("save");
        let loaded = load_image(&path).expect("load");
        assert_eq!(
            loaded.layers()[0].surface.get(Point::new(0, 0)).unwrap().a,
            0,
            ".{extension}: fully transparent pixel must stay transparent"
        );
    }
}

#[test]
fn new_format_export_is_atomic_and_has_no_leftovers() {
    for extension in ["tga", "tiff", "qoi"] {
        let dir = TempDir::new("atomic-new-formats");
        let path = dir.file(&format!("atomic.{extension}"));
        save_image(&pattern_document(), &path).expect("first save");
        save_image(&pattern_document(), &path).expect("second save");
        assert!(path.exists());
        let entries: Vec<_> = fs::read_dir(dir.path())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            entries.len(),
            1,
            ".{extension}: no temporary files may be left behind ({entries:?})"
        );
    }
}

// ---------------------------------------------------------------------------
// Fixture-based DDS (DXT) + import-only AVIF
// ---------------------------------------------------------------------------

#[test]
fn dds_import_fixture_is_decoded() {
    let dir = TempDir::new("dds-import");
    let path = dir.file("tiny.dds");
    fs::copy(fixture("tiny.dds"), &path).expect("copy fixture");

    let loaded = load_image(&path).expect("load dds");
    assert_eq!((loaded.width(), loaded.height()), (4, 4));
    assert_eq!(loaded.name, "tiny");
    assert_eq!(loaded.layers().len(), 1);
    let pixel = loaded.layers()[0].surface.get(Point::new(0, 0)).unwrap();
    assert_eq!(pixel.a, 255);
    assert!(
        pixel.r > 200 && pixel.g < 60 && pixel.b < 60,
        "expected red-ish DXT1 pixel, got {pixel:?}"
    );
    // All pixels of the 4x4 DXT1 block are decoded.
    assert_eq!(loaded.layers()[0].surface.pixels().len(), 16);
}

#[test]
fn avif_import_fixture_is_decoded() {
    let dir = TempDir::new("avif-import");
    let path = dir.file("tiny.avif");
    fs::copy(fixture("tiny.avif"), &path).expect("copy fixture");

    let loaded = load_image(&path).expect("load avif (default feature)");
    assert_eq!((loaded.width(), loaded.height()), (2, 2));
    assert_eq!(loaded.name, "tiny");
    let pixel = loaded.layers()[0].surface.get(Point::new(0, 0)).unwrap();
    assert_eq!(pixel.a, 255);
    let near = |actual: u8, expected: u8| actual.abs_diff(expected) <= 12;
    assert!(
        near(pixel.r, 200) && near(pixel.g, 60) && near(pixel.b, 30),
        "expected rgb(200,60,30) ±12 from the AVIF fixture, got {pixel:?}"
    );
}

fn avifenc_available() -> bool {
    std::process::Command::new("avifenc")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[test]
fn avif_export_uses_the_external_tool_or_fails_cleanly_without_it() {
    // AVIF import is still image-crate based; export now goes through the
    // optional `avifenc` tool (task-135). Without the tool only .avif export
    // fails (structured IoError), every other format is unaffected.
    let dir = TempDir::new("avif-export-tool");
    for extension in ["avif", "AVIF"] {
        let path = dir.file(&format!("out.{extension}"));
        if avifenc_available() {
            save_image(&pattern_document(), &path)
                .unwrap_or_else(|error| panic!(".{extension} export failed: {error}"));
            let bytes = fs::read(&path).expect("read avif");
            assert!(
                bytes.len() >= 12
                    && bytes[4..8] == *b"ftyp"
                    && (bytes[8..12] == *b"avif" || bytes[8..12] == *b"avis"),
                ".{extension}: ISO-BMFF ftyp/avif magic expected, got {:02x?}",
                &bytes[..12]
            );
            let loaded = load_image(&path).expect("load avif");
            assert_eq!((loaded.width(), loaded.height()), (5, 4));
        } else {
            let error = save_image(&pattern_document(), &path)
                .expect_err("avif export without avifenc must fail");
            assert!(
                matches!(
                    downcast_io_error(error),
                    IoError::ExternalToolNotFound { .. } | IoError::ExternalToolFailed { .. }
                ),
                ".{extension}: expected an external-tool error"
            );
            assert!(!path.exists(), ".{extension}: no file may be created");
        }
    }
}

// ---------------------------------------------------------------------------
// Content detection vs. extension hint
// ---------------------------------------------------------------------------

#[test]
fn tga_requires_the_extension_for_detection() {
    let dir = TempDir::new("tga-detection");
    let tga = dir.file("source.tga");
    let disguised = dir.file("disguised.dat");
    save_image(&pattern_document(), &tga).expect("save tga");
    fs::copy(&tga, &disguised).expect("copy");

    // TGA has no magic bytes: content sniffing alone cannot identify it.
    let error = load_image(&disguised).expect_err("TGA without .tga must be rejected");
    assert!(matches!(
        downcast_io_error(error),
        IoError::UnsupportedFormat { .. }
    ));

    // Same content with the .tga extension loads normally.
    assert_eq!(load_image(&tga).expect("load tga").width(), 5);
}

#[test]
fn magic_formats_are_detected_from_content_not_extension() {
    let dir = TempDir::new("content-detection");
    // TIFF, QOI and DDS have magic bytes -> load even with a .dat extension.
    for (extension, expected_width) in [("tiff", 5u32), ("qoi", 5)] {
        let source = dir.file(&format!("source.{extension}"));
        save_image(&pattern_document(), &source).expect("save source");
        let disguised = dir.file(&format!("disguised-{extension}.dat"));
        fs::copy(&source, &disguised).expect("copy");
        let loaded = load_image(&disguised).expect("content detection");
        assert_eq!(
            loaded.width(),
            expected_width,
            ".{extension} content sniffing"
        );
        assert_eq!(loaded.height(), 4);
    }
    // DDS fixture with a .dat extension.
    let source = fixture("tiny.dds");
    let disguised = dir.file("disguised-dds.dat");
    fs::copy(source, &disguised).expect("copy");
    let loaded = load_image(&disguised).expect("dds content detection");
    assert_eq!((loaded.width(), loaded.height()), (4, 4));
}

#[test]
fn extension_matching_is_case_insensitive() {
    let dir = TempDir::new("case-insensitive");
    for extension in ["TGA", "TIFF", "QOI", "PNG", "BMP"] {
        let path = dir.file(&format!("case.{extension}"));
        save_image(&pattern_document(), &path)
            .unwrap_or_else(|error| panic!(".{extension} save failed: {error}"));
        let loaded =
            load_image(&path).unwrap_or_else(|error| panic!(".{extension} load failed: {error}"));
        assert_eq!((loaded.width(), loaded.height()), (5, 4), ".{extension}");
    }
}

// ---------------------------------------------------------------------------
// Corrupt / oversized input
// ---------------------------------------------------------------------------

#[test]
fn corrupt_new_format_files_are_rejected_without_panicking() {
    let dir = TempDir::new("corrupt-new-formats");
    for (name, bytes) in [
        ("broken.qoi", b"qoif this is not a qoi file".to_vec()),
        ("broken.tga", vec![0u8; 18]), // header-only, no pixel data
        ("broken.tiff", b"II*\0garbage".to_vec()),
        ("broken.dds", b"DDS not a dds header".to_vec()),
        ("broken.avif", b"\0\0\0 ftypavif garbage".to_vec()),
    ] {
        let path = dir.file(name);
        fs::write(&path, bytes).expect("write corrupt file");
        let error = load_image(&path).expect_err("corrupt file must be rejected");
        // All failures are IoError variants (decode/format), never a panic.
        let _: IoError = downcast_io_error(error);
    }
}

#[test]
fn oversized_dimensions_are_rejected_before_decoding() {
    let dir = TempDir::new("oversized-formats");
    let too_large = MAX_IMAGE_DIMENSION + 100;

    // QOI header: magic + width/height (big-endian) + channels/colorspace.
    let mut qoi = Vec::new();
    qoi.extend_from_slice(b"qoif");
    qoi.extend_from_slice(&too_large.to_be_bytes());
    qoi.extend_from_slice(&1u32.to_be_bytes());
    qoi.push(4); // channels
    qoi.push(0); // sRGB
    qoi.extend_from_slice(&[0u8; 8]); // bogus pixels
    let qoi_path = dir.file("huge.qoi");
    fs::write(&qoi_path, qoi).expect("write oversized qoi");
    let error = load_image(&qoi_path).expect_err("oversized QOI must fail");
    assert!(
        matches!(downcast_io_error(error), IoError::DimensionTooLarge { .. }),
        "expected DimensionTooLarge for QOI"
    );

    // TGA header with oversized dimensions and no pixel data.
    let mut tga = vec![0u8; 18];
    tga[2] = 2; // uncompressed true-color
    let width: u16 = u16::MAX;
    let height: u16 = u16::MAX;
    tga[12..14].copy_from_slice(&width.to_le_bytes());
    tga[14..16].copy_from_slice(&height.to_le_bytes());
    tga[16] = 32; // bpp
    let tga_path = dir.file("huge.tga");
    fs::write(&tga_path, tga).expect("write oversized tga");
    let error = load_image(&tga_path).expect_err("oversized TGA must fail");
    assert!(
        matches!(downcast_io_error(error), IoError::DimensionTooLarge { .. }),
        "expected DimensionTooLarge for TGA"
    );

    // Patch the valid DDS fixture's height/width fields (offsets 12/16) to an
    // oversized value: the rest of the header stays valid so the dimension
    // check is guaranteed to run before pixel decoding.
    let mut dds = fs::read(fixture("tiny.dds")).expect("read dds fixture");
    assert_eq!(&dds[0..4], b"DDS ");
    dds[12..16].copy_from_slice(&too_large.to_le_bytes()); // height
    dds[16..20].copy_from_slice(&too_large.to_le_bytes()); // width
    let dds_path = dir.file("huge.dds");
    fs::write(&dds_path, dds).expect("write oversized dds");
    let error = load_image(&dds_path).expect_err("oversized DDS must fail");
    assert!(
        matches!(downcast_io_error(error), IoError::DimensionTooLarge { .. }),
        "expected DimensionTooLarge for DDS"
    );
}

#[test]
fn missing_new_format_files_report_read_errors() {
    let dir = TempDir::new("missing-new-formats");
    for name in ["nope.tga", "nope.tiff", "nope.qoi", "nope.dds", "nope.avif"] {
        let error = load_image(&dir.file(name)).expect_err("missing file must fail");
        assert!(
            matches!(downcast_io_error(error), IoError::ReadFile { .. }),
            "{name}: expected ReadFile"
        );
    }
}

// ---------------------------------------------------------------------------
// Regressions for the pre-existing formats
// ---------------------------------------------------------------------------

#[test]
fn existing_formats_still_roundtrip() {
    let dir = TempDir::new("format-regression");
    // PNG: lossless incl. alpha.
    let png = dir.file("regression.png");
    save_image(&pattern_document(), &png).expect("save png");
    assert_document_matches(&load_image(&png).expect("load png"), "png");

    // WebP: the io crate writes lossless WebP -> exact.
    let webp = dir.file("regression.webp");
    save_image(&pattern_document(), &webp).expect("save webp");
    assert_document_matches(&load_image(&webp).expect("load webp"), "webp");

    // BMP: RGBA roundtrip incl. alpha.
    let bmp = dir.file("regression.bmp");
    save_image(&pattern_document(), &bmp).expect("save bmp");
    assert_document_matches(&load_image(&bmp).expect("load bmp"), "bmp");

    // JPEG: lossy but opaque and dimension-stable.
    let jpeg = dir.file("regression.jpg");
    save_image(&pattern_document(), &jpeg).expect("save jpeg");
    let loaded = load_image(&jpeg).expect("load jpeg");
    assert_eq!((loaded.width(), loaded.height()), (5, 4));
    for pixel in loaded.layers()[0].surface.pixels() {
        assert_eq!(pixel.a, 255, "JPEG must be opaque");
    }
}

#[test]
fn png_is_still_the_default_lossless_project_payload_format() {
    // The project format embeds PNG per layer; the new formats must not have
    // changed that (a project roundtrip keeps pixels byte-exactly).
    use vpaint_io::{load_project, save_project};

    let dir = TempDir::new("project-after-formats");
    let path = dir.file("formats.vpaint");
    let mut doc = pattern_document();
    doc.add_layer("second");
    doc.active_layer_mut().surface = Surface::new(5, 4, px(9, 8, 7, 6));
    save_project(&doc, &path).expect("save project");
    let loaded = load_project(&path).expect("load project");
    assert_eq!(loaded.layers().len(), 2);
    assert_eq!(loaded.composite(), doc.composite());
}

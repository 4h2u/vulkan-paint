//! Cross-crate tests: optional AVIF export via the external `avifenc` tool.
//!
//! Import stays on the `image` crate (`avif-native`/dav1d); export writes the
//! composite as a temporary PNG and runs `avifenc -q 90 --qalpha 100` into a
//! temporary `.avif`, then renames atomically. RGB is lossy (small tolerances),
//! alpha is lossless, temporary files (`.vpaint-tool-*`) live next to the target
//! and are removed on success and every error. Without `avifenc` only `.avif`
//! export fails (structured `IoError`); every other format keeps working.

mod common;

use std::fs;
use std::path::PathBuf;

use common::TempDir;
use vpaint_core::{Document, Point, Rgba8, Surface};
use vpaint_io::{IoError, load_image, save_image};

fn avifenc_available() -> bool {
    std::process::Command::new("avifenc")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn downcast_io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got: {other:?}"))
}

/// ISO-BMFF: box size + `ftyp` + brand `avif` (still image) / `avis`.
fn is_avif_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 12
        && bytes[4..8] == *b"ftyp"
        && (bytes[8..12] == *b"avif" || bytes[8..12] == *b"avis")
}

fn fixture(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
}

/// Smooth RGB gradient with a smooth alpha ramp: q90 keeps colours close and
/// `--qalpha 100` must preserve alpha exactly.
fn gradient_document(width: u32, height: u32) -> Document {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            let alpha = 64 + (x * 191 / width.max(1)) as u8;
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new((x * 8).min(255) as u8, (y * 8).min(255) as u8, 128, alpha),
            );
        }
    }
    Document::from_surface(surface, "gradient")
}

fn assert_no_tool_temp_files(dir: &TempDir) {
    let leftovers: Vec<String> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name.starts_with(".vpaint-tool-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "temp files must be removed: {leftovers:?}"
    );
}

// ---------------------------------------------------------------------------
// Roundtrip / magic / alpha
// ---------------------------------------------------------------------------

#[test]
fn avif_gradient_roundtrip_keeps_size_name_and_magic() {
    if !avifenc_available() {
        eprintln!("skipping AVIF roundtrip: avifenc not installed (libavif-tools)");
        return;
    }
    let dir = TempDir::new("avif-gradient");
    let path = dir.file("roundtrip.avif");
    let doc = gradient_document(32, 32);
    save_image(&doc, &path).expect("save avif");

    let bytes = fs::read(&path).expect("read avif");
    assert!(bytes.len() > 8);
    assert!(
        is_avif_magic(&bytes),
        "unexpected AVIF magic: {:02x?}",
        &bytes[..12]
    );

    let loaded = load_image(&path).expect("load avif");
    assert_eq!((loaded.width(), loaded.height()), (32, 32));
    assert_eq!(loaded.name, "roundtrip");
    assert_eq!(loaded.layers().len(), 1);

    let expected = doc.composite();
    let decoded = &loaded.layers()[0].surface;
    let mut total_delta = 0u64;
    let mut max_delta = 0u8;
    for y in 0..32i32 {
        for x in 0..32i32 {
            let point = Point::new(x, y);
            let actual = decoded.get(point).expect("pixel");
            let wanted = expected.get(point).expect("pixel");
            assert_eq!(actual.a, wanted.a, "AVIF alpha is lossless at {point:?}");
            for (actual, wanted) in [
                (actual.r, wanted.r),
                (actual.g, wanted.g),
                (actual.b, wanted.b),
            ] {
                let delta = actual.abs_diff(wanted);
                max_delta = max_delta.max(delta);
                total_delta += u64::from(delta);
            }
        }
    }
    assert!(max_delta <= 24, "q90 max channel delta {max_delta}");
    let mean_delta = total_delta as f64 / (32.0 * 32.0 * 3.0);
    assert!(mean_delta <= 6.0, "q90 mean channel delta {mean_delta:.3}");

    assert_no_tool_temp_files(&dir);
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("roundtrip.avif")]);
}

#[test]
fn avif_alpha_is_lossless_for_all_alpha_values() {
    if !avifenc_available() {
        eprintln!("skipping AVIF alpha roundtrip: avifenc not installed");
        return;
    }
    let dir = TempDir::new("avif-alpha");
    let path = dir.file("alpha.avif");
    let surface = Surface::from_pixels(
        2,
        2,
        vec![
            Rgba8::TRANSPARENT,
            Rgba8::opaque(200, 60, 30),
            Rgba8::new(10, 20, 30, 128),
            Rgba8::new(0, 0, 0, 1),
        ],
    )
    .expect("surface");
    let doc = Document::from_surface(surface, "alpha");
    save_image(&doc, &path).expect("save avif");
    let loaded = load_image(&path).expect("load avif");
    let decoded = &loaded.layers()[0].surface;
    for (index, expected_alpha) in [0u8, 255, 128, 1].iter().enumerate() {
        let point = Point::new((index % 2) as i32, (index / 2) as i32);
        assert_eq!(
            decoded.get(point).expect("pixel").a,
            *expected_alpha,
            "alpha at {point:?}"
        );
    }
    assert_no_tool_temp_files(&dir);
}

#[test]
fn avif_roundtrip_works_for_1x1_and_tiny_documents() {
    if !avifenc_available() {
        eprintln!("skipping AVIF tiny roundtrip: avifenc not installed");
        return;
    }
    let dir = TempDir::new("avif-tiny");
    for (width, height) in [(1u32, 1u32), (3, 2), (7, 1), (1, 5)] {
        let path = dir.file(&format!("tiny-{width}x{height}.avif"));
        let mut surface = Surface::transparent(width, height);
        surface.set(Point::new(0, 0), Rgba8::opaque(200, 100, 50));
        let doc = Document::from_surface(surface, "tiny");
        save_image(&doc, &path).expect("save avif");
        let loaded = load_image(&path).expect("load avif");
        assert_eq!((loaded.width(), loaded.height()), (width, height));
        assert_eq!(loaded.name, format!("tiny-{width}x{height}"));
    }
    assert_no_tool_temp_files(&dir);
}

// ---------------------------------------------------------------------------
// Extension routing / atomic overwrite
// ---------------------------------------------------------------------------

#[test]
fn avif_extension_is_routed_case_insensitively() {
    if !avifenc_available() {
        eprintln!("skipping AVIF extension routing: avifenc not installed");
        return;
    }
    let dir = TempDir::new("avif-routing");
    let upper = dir.file("UPPER.AVIF");
    save_image(&gradient_document(8, 6), &upper).expect("save uppercase avif");
    assert!(is_avif_magic(&fs::read(&upper).expect("read")));
    let loaded = load_image(&upper).expect("load uppercase avif");
    assert_eq!((loaded.width(), loaded.height()), (8, 6));
    // Other extensions never reach the AVIF tool path.
    let png = dir.file("plain.png");
    save_image(&gradient_document(8, 6), &png).expect("save png");
    assert!(
        fs::read(&png)
            .expect("read")
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    assert_no_tool_temp_files(&dir);
}

#[test]
fn avif_export_is_atomic_and_overwrites() {
    if !avifenc_available() {
        eprintln!("skipping AVIF atomic export: avifenc not installed");
        return;
    }
    let dir = TempDir::new("avif-atomic");
    let path = dir.file("overwrite.avif");
    fs::write(&path, b"old garbage").expect("write garbage");
    save_image(&gradient_document(16, 12), &path).expect("first save");
    assert_eq!(load_image(&path).expect("load first").width(), 16);
    // Second, larger document replaces the file completely.
    save_image(&gradient_document(24, 10), &path).expect("second save");
    let loaded = load_image(&path).expect("load second");
    assert_eq!((loaded.width(), loaded.height()), (24, 10));
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries.len(), 1, "no temp files: {entries:?}");
}

// ---------------------------------------------------------------------------
// Errors / regression
// ---------------------------------------------------------------------------

#[test]
fn avif_error_paths_are_structured_without_panics() {
    if !avifenc_available() {
        eprintln!("skipping AVIF error paths: avifenc not installed");
        return;
    }
    let dir = TempDir::new("avif-errors");
    // Missing target directory: the temporary PNG cannot be written.
    let missing = dir.path().join("no-such-dir").join("out.avif");
    let error =
        save_image(&gradient_document(4, 4), &missing).expect_err("missing parent dir must fail");
    assert!(matches!(
        downcast_io_error(error),
        IoError::WriteFile { .. }
    ));
    assert!(!missing.exists());

    // Corrupt AVIF import: structured decode error, no panic.
    let corrupt = dir.file("corrupt.avif");
    fs::write(&corrupt, b"not an avif file").expect("write corrupt");
    let error = load_image(&corrupt).expect_err("corrupt AVIF must fail");
    let _: IoError = downcast_io_error(error);
    assert_no_tool_temp_files(&dir);
}

#[test]
fn avif_import_fixture_and_other_formats_still_work() {
    if !avifenc_available() {
        eprintln!("skipping AVIF regression: avifenc not installed");
        return;
    }
    let dir = TempDir::new("avif-regression");
    // Import regression: the 2x2 AVIF fixture still decodes via the image crate.
    let fixture_copy = dir.file("fixture.avif");
    fs::copy(fixture("tiny.avif"), &fixture_copy).expect("copy fixture");
    let loaded = load_image(&fixture_copy).expect("load avif fixture");
    assert_eq!((loaded.width(), loaded.height()), (2, 2));
    assert_eq!(loaded.name, "fixture");

    // All other export formats keep working in the same directory.
    let doc = gradient_document(6, 5);
    for extension in ["png", "webp", "bmp", "tiff", "qoi", "tga", "dds"] {
        let path = dir.file(&format!("regression.{extension}"));
        save_image(&doc, &path).unwrap_or_else(|error| panic!(".{extension} save failed: {error}"));
        let loaded =
            load_image(&path).unwrap_or_else(|error| panic!(".{extension} load failed: {error}"));
        assert_eq!(
            (loaded.width(), loaded.height()),
            (6, 5),
            ".{extension} regression"
        );
    }
    // And an AVIF export next to them is loadable.
    let avif = dir.file("alongside.avif");
    save_image(&doc, &avif).expect("save avif");
    assert_eq!(load_image(&avif).expect("load avif").width(), 6);
    assert_no_tool_temp_files(&dir);
}

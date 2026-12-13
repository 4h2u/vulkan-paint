//! Cross-crate tests: ICC color management (`vpaint-color`) and the PNG `iCCP`
//! import path in `vpaint-io`.
//!
//! `vpaint-color` talks to the system liblcms2 via `libloading`; if the library
//! is missing every entry point reports `ColorError::LibraryMissing` and image
//! import keeps the original pixels. Conversion is in-place straight-alpha
//! RGBA8, alpha is copied through, buffers must be whole pixels and the sRGB
//! roundtrip is near-identity. PNG files with an `iCCP` chunk are converted on a
//! best-effort basis; malformed/corrupt profiles leave the pixels unchanged.

mod common;

use std::fs;
use std::io::Write;
use std::sync::Arc;
use std::thread;

use common::TempDir;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use vpaint_color::{ColorError, LIBRARY_NAMES, available, convert_to_srgb, srgb_profile_bytes};
use vpaint_core::{Document, Point, Rgba8, Surface};
use vpaint_io::{load_image, save_image};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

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

/// sRGB profile bytes, or `None` (with a skip reason) when lcms2 is unavailable.
fn srgb_profile_or_skip(context: &str) -> Option<Vec<u8>> {
    if !available() {
        eprintln!("[icc] skipping {context}: liblcms2 is not available");
        return None;
    }
    match srgb_profile_bytes() {
        Some(bytes) => Some(bytes),
        None => {
            eprintln!("[icc] skipping {context}: lcms2 could not serialize sRGB");
            None
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// Build an `iCCP` chunk: keyword + NUL + compression 0 + zlib(profile).
fn iccp_chunk(keyword: &str, profile: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(profile).expect("zlib compress");
    let compressed = encoder.finish().expect("zlib finish");
    let mut data = Vec::with_capacity(keyword.len() + 3 + compressed.len());
    data.extend_from_slice(keyword.as_bytes());
    data.push(0);
    data.push(0); // compression method: zlib
    data.extend_from_slice(&compressed);
    png_chunk(b"iCCP", &data)
}

/// Insert a chunk directly after the PNG IHDR (spec: iCCP before IDAT).
fn png_with_iccp(png: &[u8], keyword: &str, profile: &[u8]) -> Vec<u8> {
    // Signature (8) + IHDR length/type (8) + 13 data + CRC (4) = 33 bytes.
    assert!(png.len() > 33 && &png[12..16] == b"IHDR");
    let mut out = Vec::with_capacity(png.len() + 64 + profile.len() / 2);
    out.extend_from_slice(&png[..33]);
    out.extend_from_slice(&iccp_chunk(keyword, profile));
    out.extend_from_slice(&png[33..]);
    out
}

fn write_png(dir: &TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.file(name);
    fs::write(&path, bytes).expect("write png");
    path
}

fn save_base_png(dir: &TempDir, name: &str, surface: Surface) -> (std::path::PathBuf, Vec<u8>) {
    let doc = Document::from_surface(surface, "icc");
    let path = dir.file(name);
    save_image(&doc, &path).expect("save png");
    let bytes = fs::read(&path).expect("read png");
    (path, bytes)
}

fn assert_pixels_near(expected: &Surface, actual: &Surface, tolerance: u8, context: &str) {
    assert_eq!(actual.size(), expected.size(), "{context}: size");
    for (index, (before, after)) in expected.pixels().iter().zip(actual.pixels()).enumerate() {
        assert_eq!(before.a, after.a, "{context}: alpha at pixel {index}");
        for channel in 0..3 {
            let (before, after) = (before.to_array()[channel], after.to_array()[channel]);
            assert!(
                before.abs_diff(after) <= tolerance,
                "{context}: pixel {index} channel {channel}: {before} vs {after}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// vpaint-color: identity / errors / threads
// ---------------------------------------------------------------------------

#[test]
fn library_names_and_availability_contract() {
    assert_eq!(LIBRARY_NAMES, ["liblcms2.so.2", "liblcms2.so"]);
    // The reference system has liblcms2 installed; a missing library is a
    // supported configuration (best-effort color management), not an error.
    println!("[icc] liblcms2 available: {}", available());
    if !available() {
        let mut buffer = vec![0u8; 4];
        assert!(matches!(
            convert_to_srgb(b"profile", &mut buffer),
            Err(ColorError::LibraryMissing { .. })
        ));
        assert!(srgb_profile_bytes().is_none());
    }
}

#[test]
fn srgb_profile_serialization_has_a_valid_icc_header() {
    let Some(profile) = srgb_profile_or_skip("sRGB profile header") else {
        return;
    };
    assert!(
        profile.len() >= 128,
        "ICC profile must have the 128-byte header"
    );
    let declared = u32::from_be_bytes([profile[0], profile[1], profile[2], profile[3]]) as usize;
    assert!(
        declared <= profile.len(),
        "declared size {declared} vs {}",
        profile.len()
    );
    assert_eq!(&profile[16..20], b"RGB ", "RGB color space");
    assert_eq!(&profile[36..40], b"acsp", "ICC profile signature");
}

#[test]
fn srgb_conversion_is_near_identity_and_preserves_alpha() {
    let Some(profile) = srgb_profile_or_skip("sRGB conversion") else {
        return;
    };
    // Colour grid with edge values and every interesting alpha.
    let mut rgba = Vec::new();
    for (r, g, b, a) in [
        (0u8, 0u8, 0u8, 0u8),
        (255, 255, 255, 255),
        (1, 2, 3, 4),
        (128, 64, 32, 128),
        (10, 200, 30, 1),
        (254, 0, 127, 254),
        (51, 102, 153, 200),
        (200, 100, 50, 255),
    ] {
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    let original = rgba.clone();
    convert_to_srgb(&profile, &mut rgba).expect("sRGB conversion");
    for (index, (before, after)) in original
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba.as_chunks::<4>().0)
        .enumerate()
    {
        assert_eq!(before[3], after[3], "alpha at pixel {index}");
        for channel in 0..3 {
            assert!(
                before[channel].abs_diff(after[channel]) <= 1,
                "pixel {index} channel {channel}: {} vs {}",
                before[channel],
                after[channel]
            );
        }
    }

    // Empty buffer is a no-op; whole-pixel requirement is enforced.
    let mut empty: Vec<u8> = Vec::new();
    convert_to_srgb(&profile, &mut empty).expect("empty buffer");
    assert!(empty.is_empty());
    let mut bad = vec![0u8; 3];
    assert!(matches!(
        convert_to_srgb(&profile, &mut bad),
        Err(ColorError::Size { len: 3 })
    ));
}

#[test]
fn corrupt_and_empty_profiles_are_rejected_without_panicking() {
    if !available() {
        eprintln!("[icc] skipping corrupt-profile test: liblcms2 not available");
        return;
    }
    let mut buffer = vec![128u8; 16]; // four opaque pixels
    assert!(matches!(
        convert_to_srgb(&[], &mut buffer),
        Err(ColorError::Profile { .. })
    ));
    for corrupt in [
        b"not an icc profile".to_vec(),
        vec![0u8; 128],     // header-sized but all zeros
        vec![0xABu8; 4096], // garbage
        b"acsp".to_vec(),   // too short to be a profile
    ] {
        let error =
            convert_to_srgb(&corrupt, &mut buffer).expect_err("corrupt profile must be rejected");
        assert!(
            matches!(
                error,
                ColorError::Profile { .. } | ColorError::Transform { .. }
            ),
            "unexpected error {error:?}"
        );
    }
    // The buffer was not modified by failed conversions.
    assert!(buffer.iter().all(|byte| *byte == 128));
}

#[test]
fn conversion_is_thread_safe_and_deterministic() {
    let Some(profile) = srgb_profile_or_skip("threaded conversion") else {
        return;
    };
    let inputs: Vec<Vec<u8>> = (0..8u8)
        .map(|index| {
            let mut buffer = Vec::new();
            for step in 0..64u8 {
                buffer.extend_from_slice(&[
                    step.wrapping_mul(7).wrapping_add(index),
                    step.wrapping_mul(13),
                    step.wrapping_mul(29).wrapping_add(index),
                    255 - step,
                ]);
            }
            buffer
        })
        .collect();
    // Sequential reference results.
    let expected: Vec<Vec<u8>> = inputs
        .iter()
        .map(|input| {
            let mut buffer = input.clone();
            convert_to_srgb(profile.as_slice(), &mut buffer).expect("sequential conversion");
            buffer
        })
        .collect();

    let profile = Arc::new(profile);
    let mut handles = Vec::new();
    for (index, input) in inputs.iter().enumerate() {
        let profile = Arc::clone(&profile);
        let input = input.clone();
        handles.push(thread::spawn(move || {
            let mut buffer = input;
            convert_to_srgb(profile.as_slice(), &mut buffer).expect("threaded conversion");
            (index, buffer)
        }));
    }
    for handle in handles {
        let (index, buffer) = handle.join().expect("conversion thread must not panic");
        assert_eq!(buffer, expected[index], "thread {index} result differs");
    }
}

// ---------------------------------------------------------------------------
// PNG iCCP import
// ---------------------------------------------------------------------------

#[test]
fn png_without_icc_profile_is_byte_unchanged() {
    let dir = TempDir::new("icc-png-none");
    let surface = pattern_surface(5, 4, 3);
    let (_path, bytes) = save_base_png(&dir, "plain.png", surface.clone());
    let path = write_png(&dir, "plain.png", &bytes);
    let loaded = load_image(&path).expect("load plain png");
    assert_eq!(loaded.layers()[0].surface, surface);
}

#[test]
fn png_with_srgb_iccp_chunk_stays_close_to_the_original() {
    let Some(profile) = srgb_profile_or_skip("PNG iCCP sRGB") else {
        return;
    };
    let dir = TempDir::new("icc-png-srgb");
    let surface = pattern_surface(6, 5, 7);
    let (_plain, bytes) = save_base_png(&dir, "base.png", surface.clone());
    let with_profile = png_with_iccp(&bytes, "sRGB", &profile);
    let path = write_png(&dir, "srgb.png", &with_profile);
    let loaded = load_image(&path).expect("load PNG with synthetic iCCP chunk");
    assert_pixels_near(
        &surface,
        &loaded.layers()[0].surface,
        1,
        "synthetic sRGB iCCP",
    );
    assert_eq!(loaded.name, "srgb");
}

#[test]
fn png_with_corrupt_or_malformed_icc_profile_keeps_the_pixels() {
    if !available() {
        eprintln!("[icc] skipping corrupt iCCP test: liblcms2 not available");
        return;
    }
    let dir = TempDir::new("icc-png-corrupt");
    let surface = pattern_surface(4, 3, 9);
    let (_plain, bytes) = save_base_png(&dir, "base.png", surface.clone());

    // Too short to be a profile (decode_iccp rejects <128 bytes).
    let small_garbage = png_with_iccp(&bytes, "broken", b"not a profile");
    let path = write_png(&dir, "small.png", &small_garbage);
    let loaded = load_image(&path).expect("load PNG with tiny corrupt profile");
    assert_eq!(loaded.layers()[0].surface, surface, "tiny corrupt profile");

    // Header-sized garbage: lcms2 rejects it, pixels stay unchanged.
    let header_garbage = png_with_iccp(&bytes, "garbage", &vec![0xCDu8; 256]);
    let path = write_png(&dir, "garbage.png", &header_garbage);
    let loaded = load_image(&path).expect("load PNG with corrupt ICC profile");
    assert_eq!(loaded.layers()[0].surface, surface, "corrupt ICC profile");

    // Keyword longer than 79 bytes: the iCCP chunk is ignored as malformed.
    let long_keyword = "k".repeat(120);
    let malformed = png_with_iccp(&bytes, &long_keyword, &vec![0u8; 256]);
    let path = write_png(&dir, "keyword.png", &malformed);
    let loaded = load_image(&path).expect("load PNG with overlong iCCP keyword");
    assert_eq!(loaded.layers()[0].surface, surface, "overlong keyword");

    // An iCCP chunk after the IDAT is ignored (profile must precede image data).
    let mut late = bytes.clone();
    let iccp = iccp_chunk("sRGB", &vec![0u8; 256]);
    let iend = late
        .windows(4)
        .rposition(|window| window == b"IEND")
        .expect("IEND")
        - 4;
    late.splice(iend..iend, iccp);
    let path = write_png(&dir, "late.png", &late);
    let loaded = load_image(&path).expect("load PNG with late iCCP chunk");
    assert_eq!(loaded.layers()[0].surface, surface, "late iCCP chunk");
}

#[test]
fn other_formats_are_unaffected_by_the_icc_path() {
    let dir = TempDir::new("icc-regression");
    let doc = Document::from_surface(pattern_surface(6, 4, 2), "regression");
    for extension in ["tga", "qoi", "bmp", "tiff"] {
        let path = dir.file(&format!("regression.{extension}"));
        save_image(&doc, &path).unwrap_or_else(|error| panic!(".{extension} save failed: {error}"));
        let loaded =
            load_image(&path).unwrap_or_else(|error| panic!(".{extension} load failed: {error}"));
        assert_eq!((loaded.width(), loaded.height()), (6, 4), ".{extension}");
    }
    // AVIF import (fixture) still works too.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("tiny.avif");
    assert_eq!(load_image(&fixture).expect("load AVIF fixture").width(), 2);
}

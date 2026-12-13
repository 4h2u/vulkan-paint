//! Import and export of flat raster images.
//!
//! * Import: PNG, JPEG, WebP, BMP, TGA, TIFF, QOI, DDS and — when the default
//!   `avif` feature is enabled — AVIF. The format is detected from the file
//!   content ([`image::ImageFormat`]); TGA has no magic bytes and therefore
//!   relies on the `.tga` file extension. Animated formats (GIF, AVIF) are
//!   imported as their first frame; GIF is not a supported import format.
//! * Export: PNG, JPEG, WebP, BMP, TGA, TIFF, QOI.
//! * DDS and AVIF are import-only: `image` ships no DDS encoder, and the AVIF
//!   encoder (ravif/rav1e) is deliberately not built. Saving to `.dds`/`.avif`
//!   is rejected with [`crate::IoError::UnsupportedExtension`].
//!
//! Import always yields a single-layer [`Document`] with straight-alpha RGBA8
//! pixels; metadata such as ICC profiles or EXIF is ignored. Export writes the
//! document composite (what the user sees) and therefore flattens layers.
//!
//! JPEG has no alpha channel: transparent areas are composited over white so
//! they do not turn black.

use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;

use image::codecs::bmp::BmpEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::qoi::QoiEncoder;
use image::codecs::tga::TgaEncoder;
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, Limits};
use vpaint_core::blend::blend_over;
use vpaint_core::{BlendMode, Document, Rgba8, Surface};

use crate::atomic::write_atomic;
use crate::error::IoError;
use crate::limits::{MAX_DECODED_BYTES, surface_bytes, validate_dimensions};

/// JPEG quality used by [`save_image`].
const JPEG_QUALITY: u8 = 90;

/// Whether [`load_image`] accepts this container format.
///
/// DDS and AVIF are import-only; TGA, TIFF and QOI are importable and exportable.
fn is_supported_import_format(format: ImageFormat) -> bool {
    match format {
        ImageFormat::Png
        | ImageFormat::Jpeg
        | ImageFormat::WebP
        | ImageFormat::Bmp
        | ImageFormat::Tga
        | ImageFormat::Tiff
        | ImageFormat::Qoi
        | ImageFormat::Dds => true,
        #[cfg(feature = "avif")]
        ImageFormat::Avif => true,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Png,
    Jpeg,
    WebP,
    Bmp,
    Tga,
    Tiff,
    Qoi,
}

/// Load an image file into a one-layer document.
///
/// The format is detected from the file content (with the extension as a hint);
/// TGA has no magic bytes and requires a `.tga` extension. The document is named
/// after the file stem. Pixels are interpreted as sRGB; ICC profiles and EXIF
/// orientation are not applied (v0.1).
pub fn load_image(path: &Path) -> anyhow::Result<Document> {
    let dimensions_reader = open_supported_reader(path)?;
    let (width, height) =
        dimensions_reader
            .into_dimensions()
            .map_err(|source| IoError::DecodeImage {
                path: path.to_path_buf(),
                source,
            })?;
    // Check the header before any pixel buffer is allocated.
    validate_dimensions(width, height)?;

    let mut reader = open_supported_reader(path)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let image = reader.decode().map_err(|source| IoError::DecodeImage {
        path: path.to_path_buf(),
        source,
    })?;
    if image.width() != width || image.height() != height {
        return Err(IoError::InvalidDocument {
            reason: "image dimensions changed between header and decode",
        }
        .into());
    }

    let surface = surface_from_rgba(width, height, image.into_rgba8().into_raw())?;
    Ok(Document::from_surface(surface, document_name(path)))
}

/// Save the visible composite of `doc` to an image file.
///
/// Supported extensions: `.png`, `.jpg`, `.jpeg`, `.webp`, `.bmp`, `.tga`,
/// `.tif`, `.tiff`, `.qoi`. The file is written atomically (temp file + rename).
/// Pixel values are written as sRGB, without an embedded ICC profile. DDS and
/// AVIF are import-only and have no writable extension.
pub fn save_image(doc: &Document, path: &Path) -> anyhow::Result<()> {
    validate_dimensions(doc.width(), doc.height())?;
    let format = output_format_from_extension(path)?;
    let composite = doc.composite();
    let bytes = encode_surface(&composite, format).map_err(|source| IoError::EncodeImage {
        path: path.to_path_buf(),
        source,
    })?;
    write_atomic(path, &bytes).map_err(|source| IoError::WriteFile {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

/// Encode a surface as PNG (used for the per-layer payload of `.vpaint`).
pub(crate) fn encode_png(surface: &Surface) -> image::ImageResult<Vec<u8>> {
    encode_surface(surface, OutputFormat::Png)
}

/// Convert raw RGBA8 bytes into a surface, verifying the length.
pub(crate) fn surface_from_rgba(
    width: u32,
    height: u32,
    bytes: Vec<u8>,
) -> Result<Surface, IoError> {
    let expected = usize::try_from(surface_bytes(width, height)).unwrap_or(usize::MAX);
    if bytes.len() != expected {
        return Err(IoError::InvalidDocument {
            reason: "decoded pixel buffer has an unexpected length",
        });
    }
    let pixels = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| Rgba8::new(pixel[0], pixel[1], pixel[2], pixel[3]))
        .collect::<Vec<_>>();
    Surface::from_pixels(width, height, pixels).ok_or(IoError::InvalidDocument {
        reason: "decoded pixel buffer does not match the surface size",
    })
}

fn open_supported_reader(path: &Path) -> anyhow::Result<ImageReader<BufReader<File>>> {
    let path_buf = path.to_path_buf();
    let reader = ImageReader::open(path)
        .map_err(|source| IoError::ReadFile {
            path: path_buf.clone(),
            source,
        })?
        .with_guessed_format()
        .map_err(|source| IoError::ReadFile {
            path: path_buf.clone(),
            source,
        })?;
    match reader.format() {
        Some(format) if is_supported_import_format(format) => Ok(reader),
        _ => Err(IoError::UnsupportedFormat { path: path_buf }.into()),
    }
}

fn output_format_from_extension(path: &Path) -> Result<OutputFormat, IoError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => Ok(OutputFormat::Png),
        Some("jpg" | "jpeg") => Ok(OutputFormat::Jpeg),
        Some("webp") => Ok(OutputFormat::WebP),
        Some("bmp") => Ok(OutputFormat::Bmp),
        Some("tga") => Ok(OutputFormat::Tga),
        Some("tif" | "tiff") => Ok(OutputFormat::Tiff),
        Some("qoi") => Ok(OutputFormat::Qoi),
        _ => Err(IoError::UnsupportedExtension {
            path: path.to_path_buf(),
        }),
    }
}

fn document_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("Untitled")
        .to_owned()
}

fn encode_surface(surface: &Surface, format: OutputFormat) -> image::ImageResult<Vec<u8>> {
    let (width, height) = (surface.width(), surface.height());
    let mut out = Vec::new();
    match format {
        OutputFormat::Png => {
            PngEncoder::new(&mut out).write_image(
                surface.as_bytes(),
                width,
                height,
                ExtendedColorType::Rgba8,
            )?;
        }
        OutputFormat::WebP => {
            WebPEncoder::new_lossless(&mut out).write_image(
                surface.as_bytes(),
                width,
                height,
                ExtendedColorType::Rgba8,
            )?;
        }
        OutputFormat::Bmp => {
            BmpEncoder::new(&mut out).write_image(
                surface.as_bytes(),
                width,
                height,
                ExtendedColorType::Rgba8,
            )?;
        }
        OutputFormat::Tga => {
            TgaEncoder::new(&mut out).write_image(
                surface.as_bytes(),
                width,
                height,
                ExtendedColorType::Rgba8,
            )?;
        }
        OutputFormat::Tiff => {
            // The TIFF encoder needs a seekable writer.
            TiffEncoder::new(Cursor::new(&mut out)).write_image(
                surface.as_bytes(),
                width,
                height,
                ExtendedColorType::Rgba8,
            )?;
        }
        OutputFormat::Qoi => {
            QoiEncoder::new(&mut out).write_image(
                surface.as_bytes(),
                width,
                height,
                ExtendedColorType::Rgba8,
            )?;
        }
        OutputFormat::Jpeg => {
            let rgb = flatten_over_white(surface);
            JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).write_image(
                &rgb,
                width,
                height,
                ExtendedColorType::Rgb8,
            )?;
        }
    }
    Ok(out)
}

/// Composite a straight-alpha surface over an opaque white background and
/// return packed RGB8 bytes (for formats without an alpha channel).
fn flatten_over_white(surface: &Surface) -> Vec<u8> {
    let mut out = Vec::with_capacity(surface.pixels().len() * 3);
    for &pixel in surface.pixels() {
        let flattened = blend_over(Rgba8::WHITE, pixel, BlendMode::Normal, 1.0);
        out.push(flattened.r);
        out.push(flattened.g);
        out.push(flattened.b);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vpaint_core::{Point, Rgba8};

    use super::*;
    use crate::testutil::{
        AVIF_FIXTURE, DDS_FIXTURE, SAMPLE_COLORS, TestDir, pixel_document, png_header, qoi_header,
        tga_header,
    };

    fn io_error(error: anyhow::Error) -> IoError {
        match error.downcast::<IoError>() {
            Ok(io) => io,
            Err(other) => panic!("expected IoError, got: {other:?}"),
        }
    }

    fn assert_surface_matches(doc: &Document, expected: &[[u8; 4]]) {
        assert_eq!(doc.layers().len(), 1);
        let surface = &doc.layers()[0].surface;
        assert_eq!(surface.width() * surface.height(), expected.len() as u32);
        for (index, color) in expected.iter().enumerate() {
            let point = Point::new(
                (index as u32 % surface.width()) as i32,
                (index as u32 / surface.width()) as i32,
            );
            assert_eq!(
                surface.get(point),
                Some(Rgba8::from_array(*color)),
                "pixel {index} at {point:?}"
            );
        }
    }

    #[test]
    fn png_roundtrip_is_lossless_and_sets_name() {
        let dir = TestDir::new("png-roundtrip");
        let path = dir.file("roundtrip.png");
        let doc = pixel_document("roundtrip");
        save_image(&doc, &path).expect("save png");

        let loaded = load_image(&path).expect("load png");
        assert_eq!(loaded.width(), 4);
        assert_eq!(loaded.height(), 3);
        assert_eq!(loaded.name, "roundtrip");
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn webp_roundtrip_is_lossless() {
        let dir = TestDir::new("webp-roundtrip");
        let path = dir.file("roundtrip.webp");
        let doc = pixel_document("roundtrip");
        save_image(&doc, &path).expect("save webp");

        let loaded = load_image(&path).expect("load webp");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn bmp_roundtrip_keeps_alpha() {
        let dir = TestDir::new("bmp-roundtrip");
        let path = dir.file("roundtrip.bmp");
        let doc = pixel_document("roundtrip");
        save_image(&doc, &path).expect("save bmp");

        let loaded = load_image(&path).expect("load bmp");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn jpeg_roundtrip_is_lossy_but_opaque() {
        let dir = TestDir::new("jpeg-roundtrip");
        let path = dir.file("roundtrip.jpg");
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(200, 60, 30));
        save_image(&doc, &path).expect("save jpeg");

        let loaded = load_image(&path).expect("load jpeg");
        assert_eq!((loaded.width(), loaded.height()), (8, 8));
        assert_eq!(loaded.layers().len(), 1);
        let pixel = loaded.layers()[0]
            .surface
            .get(Point::new(4, 4))
            .expect("pixel");
        assert_eq!(pixel.a, 255, "jpeg output is opaque");
        for (actual, expected) in [(pixel.r, 200u8), (pixel.g, 60), (pixel.b, 30)] {
            let delta = actual.abs_diff(expected);
            assert!(
                delta <= 24,
                "channel {actual} vs {expected} differs by {delta}"
            );
        }
    }

    #[test]
    fn jpeg_composites_transparency_over_white() {
        let dir = TestDir::new("jpeg-white");
        let path = dir.file("white.jpg");
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::TRANSPARENT);
        save_image(&doc, &path).expect("save jpeg");

        let loaded = load_image(&path).expect("load jpeg");
        let pixel = loaded.layers()[0]
            .surface
            .get(Point::new(0, 0))
            .expect("pixel");
        for channel in [pixel.r, pixel.g, pixel.b] {
            assert!(channel >= 250, "expected near-white, got {channel}");
        }
    }

    #[test]
    fn save_image_flattens_layers() {
        let dir = TestDir::new("flatten");
        let path = dir.file("flatten.png");
        let mut doc = Document::new(2, 2);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        doc.add_layer("Red");
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(255, 0, 0));
        save_image(&doc, &path).expect("save png");

        let loaded = load_image(&path).expect("load png");
        assert_eq!(
            loaded.layers()[0].surface.get(Point::new(1, 1)),
            Some(Rgba8::opaque(255, 0, 0))
        );
    }

    #[test]
    fn format_is_detected_from_content_not_extension() {
        let dir = TestDir::new("magic");
        let png_path = dir.file("source.png");
        let disguised = dir.file("disguised.dat");
        save_image(&pixel_document("source"), &png_path).expect("save png");
        fs::copy(&png_path, &disguised).expect("copy");

        let loaded = load_image(&disguised).expect("content sniffing must work");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_eq!(loaded.name, "disguised");
    }

    #[test]
    fn oversized_dimensions_are_rejected_before_decoding() {
        let dir = TestDir::new("too-wide");
        let path = dir.file("too-wide.png");
        fs::write(&path, png_header(20_000, 1)).expect("write header");

        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(
                error,
                IoError::DimensionTooLarge {
                    width: 20_000,
                    height: 1,
                    ..
                }
            ),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn oversized_pixel_budget_is_rejected_before_decoding() {
        let dir = TestDir::new("too-big");
        let path = dir.file("too-big.png");
        // Both dimensions are inside the 16384 limit, but 16384*8193*4 bytes
        // exceed the 512 MiB budget.
        fs::write(&path, png_header(16_384, 8_193)).expect("write header");

        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ByteBudgetExceeded { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn corrupt_image_reports_decode_error() {
        let dir = TestDir::new("corrupt");
        let path = dir.file("corrupt.png");
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(b"this is not a png");
        fs::write(&path, bytes).expect("write");

        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::DecodeImage { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn unsupported_input_format_is_rejected() {
        let dir = TestDir::new("gif");
        let path = dir.file("anim.gif");
        fs::write(&path, b"GIF89a.......").expect("write");

        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::UnsupportedFormat { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn unknown_output_extension_is_rejected_without_writing() {
        let dir = TestDir::new("extension");
        let path = dir.file("out.exr"); // EXR codec features are not enabled
        let error = io_error(save_image(&pixel_document("x"), &path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::UnsupportedExtension { .. }),
            "unexpected error: {error:?}"
        );
        assert!(!path.exists(), "no file may be created on error");
    }

    #[test]
    fn missing_input_file_reports_read_error() {
        let dir = TestDir::new("missing");
        let path = dir.file("nope.png");
        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::ReadFile { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn tga_roundtrip_keeps_pixels_and_alpha() {
        let dir = TestDir::new("tga-roundtrip");
        let path = dir.file("roundtrip.TGA"); // extension matching is case-insensitive
        save_image(&pixel_document("roundtrip"), &path).expect("save tga");

        let loaded = load_image(&path).expect("load tga");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_eq!(loaded.name, "roundtrip");
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn tiff_roundtrip_keeps_pixels_and_alpha() {
        let dir = TestDir::new("tiff-roundtrip");
        let path = dir.file("roundtrip.tiff");
        save_image(&pixel_document("roundtrip"), &path).expect("save tiff");

        let loaded = load_image(&path).expect("load tiff");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn qoi_roundtrip_keeps_pixels_and_alpha() {
        let dir = TestDir::new("qoi-roundtrip");
        let path = dir.file("roundtrip.qoi");
        save_image(&pixel_document("roundtrip"), &path).expect("save qoi");

        let loaded = load_image(&path).expect("load qoi");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn tga_needs_an_extension_for_detection() {
        let dir = TestDir::new("tga-magic");
        let tga_path = dir.file("source.tga");
        let disguised = dir.file("source.bin");
        save_image(&pixel_document("source"), &tga_path).expect("save tga");
        fs::copy(&tga_path, &disguised).expect("copy");

        // TGA has no magic bytes, so content detection alone cannot identify it.
        let error = io_error(load_image(&disguised).expect_err("must reject"));
        assert!(
            matches!(error, IoError::UnsupportedFormat { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn dds_import_fixture_is_decoded() {
        let dir = TestDir::new("dds-import");
        let path = dir.file("tiny.dds");
        fs::write(&path, DDS_FIXTURE).expect("write fixture");

        let loaded = load_image(&path).expect("load dds");
        assert_eq!((loaded.width(), loaded.height()), (4, 4));
        let pixel = loaded.layers()[0]
            .surface
            .get(Point::new(0, 0))
            .expect("pixel");
        assert_eq!(pixel.a, 255);
        assert!(
            pixel.r > 200 && pixel.g < 60 && pixel.b < 60,
            "expected red-ish DXT1 pixel, got {pixel:?}"
        );
    }

    #[test]
    fn dds_export_is_rejected_as_import_only() {
        let dir = TestDir::new("dds-save");
        let path = dir.file("out.dds");
        let error =
            io_error(save_image(&pixel_document("x"), &path).expect_err("dds is import-only"));
        assert!(
            matches!(error, IoError::UnsupportedExtension { .. }),
            "unexpected error: {error:?}"
        );
        assert!(!path.exists(), "no file may be created on error");
    }

    #[cfg(feature = "avif")]
    #[test]
    fn avif_import_fixture_is_decoded() {
        let dir = TestDir::new("avif-import");
        let path = dir.file("tiny.avif");
        fs::write(&path, AVIF_FIXTURE).expect("write fixture");

        let loaded = load_image(&path).expect("load avif");
        assert_eq!((loaded.width(), loaded.height()), (2, 2));
        let pixel = loaded.layers()[0]
            .surface
            .get(Point::new(0, 0))
            .expect("pixel");
        assert_eq!(pixel.a, 255);
        let near = |actual: u8, expected: u8| actual.abs_diff(expected) <= 12;
        assert!(
            near(pixel.r, 200) && near(pixel.g, 60) && near(pixel.b, 30),
            "expected rgb(200, 60, 30), got {pixel:?}"
        );
    }

    #[cfg(not(feature = "avif"))]
    #[test]
    fn avif_import_is_skipped_without_the_feature() {
        // Without the `avif` feature AVIF is detected from its magic bytes but
        // rejected as unsupported instead of failing inside the decoder.
        assert!(!is_supported_import_format(ImageFormat::Avif));

        let dir = TestDir::new("avif-disabled");
        let path = dir.file("tiny.avif");
        fs::write(&path, AVIF_FIXTURE).expect("write fixture");
        let error = io_error(load_image(&path).expect_err("avif feature is disabled"));
        assert!(
            matches!(error, IoError::UnsupportedFormat { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[cfg(feature = "avif")]
    #[test]
    fn avif_export_is_rejected_as_import_only() {
        let dir = TestDir::new("avif-save");
        let path = dir.file("out.avif");
        let error =
            io_error(save_image(&pixel_document("x"), &path).expect_err("avif is import-only"));
        assert!(
            matches!(error, IoError::UnsupportedExtension { .. }),
            "unexpected error: {error:?}"
        );
        assert!(!path.exists(), "no file may be created on error");
    }

    #[test]
    fn corrupt_new_format_files_are_rejected() {
        let dir = TestDir::new("corrupt-new");
        let cases: [(&str, Vec<u8>); 4] = [
            // Valid QOI header for 4x4 RGBA but no pixel/end data.
            ("bad.qoi", qoi_header(4, 4)),
            // TIFF byte order mark followed by zeros instead of a valid IFD.
            ("bad.tif", [b"II*\0".as_slice(), &[0u8; 32]].concat()),
            // DDS magic followed by an invalid header.
            ("bad.dds", [b"DDS ".as_slice(), &[0u8; 128]].concat()),
            // Valid TGA header but no pixel data.
            ("bad.tga", tga_header(4, 4)),
        ];
        for (name, bytes) in cases {
            let path = dir.file(name);
            fs::write(&path, bytes).expect("write corrupt file");
            let error = io_error(load_image(&path).expect_err(name));
            assert!(
                matches!(error, IoError::DecodeImage { .. }),
                "{name}: unexpected error: {error:?}"
            );
        }
    }

    #[test]
    fn oversized_tga_is_rejected_before_decoding() {
        let dir = TestDir::new("tga-too-wide");
        let path = dir.file("wide.tga");
        fs::write(&path, tga_header(20_000, 1)).expect("write header");

        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::DimensionTooLarge { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn oversized_qoi_is_rejected_before_decoding() {
        let dir = TestDir::new("qoi-too-wide");
        let path = dir.file("wide.qoi");
        fs::write(&path, qoi_header(20_000, 1)).expect("write header");

        let error = io_error(load_image(&path).expect_err("must reject"));
        assert!(
            matches!(error, IoError::DimensionTooLarge { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn new_formats_export_atomically() {
        let dir = TestDir::new("atomic-new");
        let doc = pixel_document("atomic");
        for extension in ["tga", "tif", "qoi"] {
            let path = dir.file(&format!("atomic.{extension}"));
            save_image(&doc, &path).expect("first save");
            save_image(&doc, &path).expect("second save");
            assert_surface_matches(&load_image(&path).expect("reload"), &SAMPLE_COLORS);
        }
        let entries = fs::read_dir(dir.path()).expect("read dir").count();
        assert_eq!(entries, 3, "no temp files may be left behind");
    }

    #[test]
    fn save_overwrites_existing_file_without_leftovers() {
        let dir = TestDir::new("overwrite");
        let path = dir.file("image.png");
        save_image(&pixel_document("first"), &path).expect("first save");
        save_image(&pixel_document("second"), &path).expect("second save");

        let entries = fs::read_dir(dir.path()).expect("read dir").count();
        assert_eq!(entries, 1, "temp file was left behind");
        assert_eq!(load_image(&path).expect("load").name, "image");
    }
}

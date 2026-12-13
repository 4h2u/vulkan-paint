//! Import and export of flat raster images (PNG, JPEG, WebP, BMP).
//!
//! Import always yields a single-layer [`Document`] with straight-alpha RGBA8
//! pixels; metadata such as ICC profiles or EXIF is ignored. Export writes the
//! document composite (what the user sees) and therefore flattens layers.
//!
//! JPEG has no alpha channel: transparent areas are composited over white so
//! they do not turn black.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use image::codecs::bmp::BmpEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, Limits};
use vpaint_core::blend::blend_over;
use vpaint_core::{BlendMode, Document, Rgba8, Surface};

use crate::atomic::write_atomic;
use crate::error::IoError;
use crate::limits::{MAX_DECODED_BYTES, surface_bytes, validate_dimensions};

/// JPEG quality used by [`save_image`].
const JPEG_QUALITY: u8 = 90;

/// Formats accepted by [`load_image`] and [`save_image`].
const SUPPORTED_FORMATS: [ImageFormat; 4] = [
    ImageFormat::Png,
    ImageFormat::Jpeg,
    ImageFormat::WebP,
    ImageFormat::Bmp,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Png,
    Jpeg,
    WebP,
    Bmp,
}

/// Load an image file into a one-layer document.
///
/// The format is detected from the file content (with the extension as a hint).
/// The document is named after the file stem. Pixels are interpreted as sRGB;
/// ICC profiles and EXIF orientation are not applied (v0.1).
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
/// Supported extensions: `.png`, `.jpg`, `.jpeg`, `.webp`, `.bmp`. The file is
/// written atomically (temp file + rename). Pixel values are written as sRGB,
/// without an embedded ICC profile.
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
        Some(format) if SUPPORTED_FORMATS.contains(&format) => Ok(reader),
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
    use crate::testutil::{SAMPLE_COLORS, TestDir, pixel_document, png_header};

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
        let path = dir.file("out.tiff");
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

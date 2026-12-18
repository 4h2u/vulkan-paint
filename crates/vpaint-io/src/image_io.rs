//! Import and export of flat raster images.
//!
//! * Import: PNG, JPEG, WebP, BMP, TGA, TIFF, QOI, DDS and — when the default
//!   `avif` feature is enabled — AVIF. The format is detected from the file
//!   content ([`image::ImageFormat`]); TGA has no magic bytes and therefore
//!   relies on the `.tga` file extension. Animated formats (GIF, AVIF) are
//!   imported as their first frame; GIF is not a supported import format.
//! * Export: PNG, JPEG, WebP, BMP, TGA, TIFF, QOI and uncompressed DDS.
//! * DDS: the `image` crate decodes only DXT-compressed files, so export writes
//!   an uncompressed 32-bit BGRA file and import falls back to a small built-in
//!   reader for exactly that layout. DXT-compressed DDS import still goes
//!   through `image` unchanged.
//! * AVIF import uses `image`/`avif-native` (default `avif` feature); export is
//!   handled by the optional `avif` module through the external `avifenc` tool.
//! * JPEG XL (`.jxl`) is handled by the optional `jxl` module through the
//!   external `djxl`/`cjxl` tools; no other format depends on them.
//! * Paint.NET (`.pdn`) import is routed by file extension to
//!   [`crate::load_pdn`] (all layers + metadata via `jflib-img-pdn`); PDN export
//!   goes through [`crate::save_pdn`] / [`crate::save_project`], not
//!   [`save_image`].
//!
//! Import always yields a single-layer [`Document`] with straight-alpha RGBA8
//! pixels. A PNG `iCCP` ICC profile is converted to sRGB on a best-effort basis
//! via the system liblcms2 (`vpaint_color`); EXIF metadata is ignored. Export
//! writes the document composite (what the user sees) and therefore flattens
//! layers.
//!
//! JPEG has no alpha channel: transparent areas are composited over white so
//! they do not turn black.

use std::fs::File;
use std::io::{BufReader, Cursor, Read};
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
use crate::avif;
use crate::error::IoError;
use crate::jxl;
use crate::limits::{MAX_DECODED_BYTES, surface_bytes, validate_dimensions};
use crate::pdn;

/// JPEG quality used by [`save_image`].
const JPEG_QUALITY: u8 = 90;

// DDS container constants for the uncompressed BGRA layout written below.
// See https://learn.microsoft.com/windows/win32/direct3ddds/dds-header.
const DDS_MAGIC: [u8; 4] = *b"DDS ";
/// Magic (4 bytes) plus the fixed 124-byte `DDS_HEADER`.
const DDS_FILE_HEADER_SIZE: usize = 128;
const DDS_HEADER_SIZE: u32 = 124;
const DDS_PIXELFORMAT_SIZE: u32 = 32;
const DDSD_CAPS: u32 = 0x1;
const DDSD_HEIGHT: u32 = 0x2;
const DDSD_WIDTH: u32 = 0x4;
const DDSD_PITCH: u32 = 0x8;
const DDSD_PIXELFORMAT: u32 = 0x1000;
const DDPF_ALPHAPIXELS: u32 = 0x1;
const DDPF_FOURCC: u32 = 0x4;
const DDPF_RGB: u32 = 0x40;
const DDSCAPS_TEXTURE: u32 = 0x1000;
const DDS_R_MASK: u32 = 0x00ff_0000;
const DDS_G_MASK: u32 = 0x0000_ff00;
const DDS_B_MASK: u32 = 0x0000_00ff;
const DDS_A_MASK: u32 = 0xff00_0000;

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
    Dds,
}

/// Load an image file into a one-layer document.
///
/// The format is detected from the file content (with the extension as a hint);
/// TGA has no magic bytes and requires a `.tga` extension. The document is named
/// after the file stem. Pixels are interpreted as sRGB; ICC profiles and EXIF
/// orientation are not applied (v0.1).
///
/// DXT-compressed DDS files are decoded by `image`; the uncompressed BGRA files
/// written by [`save_image`] are read by a small built-in fallback reader.
/// `.jxl` files are converted with the external `djxl` tool (see the `jxl` module)
/// and `.pdn` files go through [`crate::load_pdn`].
pub fn load_image(path: &Path) -> anyhow::Result<Document> {
    if crate::ora::is_ora_path(path) {
        return crate::ora::load_ora(path);
    }
    if crate::psd::is_psd_path(path) {
        return crate::psd::load_psd(path);
    }
    if jxl::is_jxl_path(path) {
        return jxl::load_jxl(path);
    }
    if pdn::is_pdn_path(path) {
        return pdn::load_pdn(path);
    }
    match load_image_with_image_crate(path) {
        Ok(document) => Ok(document),
        Err(error) => {
            // `image` only decodes DXT/BC compressed DDS. If the header is the
            // uncompressed BGRA layout that `save_image` writes, decode it here.
            let is_decode_error = matches!(
                error.downcast_ref::<IoError>(),
                Some(IoError::DecodeImage { .. })
            );
            if is_decode_error && uncompressed_dds_header(path).is_some() {
                return load_uncompressed_dds(path);
            }
            Err(error)
        }
    }
}

fn load_image_with_image_crate(path: &Path) -> anyhow::Result<Document> {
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
    let is_png = reader.format() == Some(ImageFormat::Png);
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

    let mut rgba = image.into_rgba8().into_raw();
    if is_png {
        // Best effort: an embedded ICC profile is converted to sRGB. Missing
        // liblcms2, malformed profiles or transform failures keep the pixels.
        if let Some(profile) = crate::png_icc::read_icc_profile(path) {
            let _ = vpaint_color::convert_to_srgb(&profile, &mut rgba);
        }
    }
    let surface = surface_from_rgba(width, height, rgba)?;
    Ok(Document::from_surface(surface, document_name(path)))
}

/// Save the visible composite of `doc` to an image file.
///
/// Supported extensions: `.png`, `.jpg`, `.jpeg`, `.webp`, `.bmp`, `.tga`,
/// `.tif`, `.tiff`, `.qoi`, `.dds`. The file is written atomically (temp file +
/// rename). Pixel values are written as sRGB, without an embedded ICC profile.
/// DDS is written as an uncompressed 32-bit BGRA texture. `.jxl` and `.avif` are
/// encoded with the external `cjxl`/`avifenc` tools (see the `jxl`/`avif`
/// modules).
pub fn save_image(doc: &Document, path: &Path) -> anyhow::Result<()> {
    if jxl::is_jxl_path(path) {
        return jxl::save_jxl(doc, path);
    }
    if avif::is_avif_path(path) {
        return avif::save_avif(doc, path);
    }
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

/// Save with an optional PNG ICC profile. Other formats retain their existing
/// behavior; the caller can surface the PNG-only limitation in its UI.
pub fn save_image_with_icc(
    doc: &Document,
    path: &Path,
    profile: Option<&[u8]>,
) -> anyhow::Result<()> {
    let is_png = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
    let Some(profile) = profile.filter(|_| is_png) else {
        return save_image(doc, path);
    };
    validate_dimensions(doc.width(), doc.height())?;
    let bytes = encode_surface(&doc.composite(), OutputFormat::Png).map_err(|source| {
        IoError::EncodeImage {
            path: path.to_path_buf(),
            source,
        }
    })?;
    let bytes = crate::png_icc::embed_icc_profile(&bytes, profile).ok_or_else(|| {
        IoError::InvalidDocument {
            reason: "could not embed ICC profile in PNG",
        }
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
        Some("dds") => Ok(OutputFormat::Dds),
        _ => Err(IoError::UnsupportedExtension {
            path: path.to_path_buf(),
        }),
    }
}

pub(crate) fn document_name(path: &Path) -> String {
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
        OutputFormat::Dds => {
            out = encode_dds(surface);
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
/// return packed RGB8 bytes (for formats without an alpha channel, e.g. JPEG and
/// PDF).
pub(crate) fn flatten_over_white(surface: &Surface) -> Vec<u8> {
    let mut out = Vec::with_capacity(surface.pixels().len() * 3);
    for &pixel in surface.pixels() {
        let flattened = blend_over(Rgba8::WHITE, pixel, BlendMode::Normal, 1.0);
        out.push(flattened.r);
        out.push(flattened.g);
        out.push(flattened.b);
    }
    out
}

// ---------------------------------------------------------------------------
// DDS (uncompressed BGRA export + matching fallback import)
// ---------------------------------------------------------------------------

/// Dimensions of an uncompressed DDS that matches the layout [`encode_dds`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UncompressedDds {
    width: u32,
    height: u32,
}

/// Encode a surface as an uncompressed 32-bit BGRA DDS texture.
///
/// Layout: `DDS_HEADER` with `DDSD_CAPS|HEIGHT|WIDTH|PITCH|PIXELFORMAT`,
/// `DDPF_RGB|DDPF_ALPHAPIXELS`, 32 bpp, standard BGRA masks, pitch `width*4`,
/// one mip level and `DDSCAPS_TEXTURE`. Pixels follow the surface row order with
/// straight (non-premultiplied) alpha.
fn encode_dds(surface: &Surface) -> Vec<u8> {
    let (width, height) = (surface.width(), surface.height());
    let mut out = Vec::with_capacity(DDS_FILE_HEADER_SIZE + surface.pixels().len() * 4);
    out.extend_from_slice(&DDS_MAGIC);
    out.extend_from_slice(&DDS_HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(
        &(DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PITCH | DDSD_PIXELFORMAT).to_le_bytes(),
    );
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&width.saturating_mul(4).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // depth
    out.extend_from_slice(&0u32.to_le_bytes()); // mip map count
    out.extend_from_slice(&[0u8; 44]); // reserved1[11]
    out.extend_from_slice(&DDS_PIXELFORMAT_SIZE.to_le_bytes());
    out.extend_from_slice(&(DDPF_RGB | DDPF_ALPHAPIXELS).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]); // fourCC: none, uncompressed RGB
    out.extend_from_slice(&32u32.to_le_bytes()); // RGB bit count
    out.extend_from_slice(&DDS_R_MASK.to_le_bytes());
    out.extend_from_slice(&DDS_G_MASK.to_le_bytes());
    out.extend_from_slice(&DDS_B_MASK.to_le_bytes());
    out.extend_from_slice(&DDS_A_MASK.to_le_bytes());
    out.extend_from_slice(&DDSCAPS_TEXTURE.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // caps2, caps3, caps4, reserved2
    for pixel in surface.pixels() {
        out.extend_from_slice(&[pixel.b, pixel.g, pixel.r, pixel.a]);
    }
    out
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Recognize the uncompressed BGRA layout [`encode_dds`] writes.
///
/// DXT/FourCC files are deliberately not matched so they keep going through the
/// `image` decoder.
fn uncompressed_dds_info(header: &[u8; DDS_FILE_HEADER_SIZE]) -> Option<UncompressedDds> {
    if header[..4] != DDS_MAGIC {
        return None;
    }
    if read_u32_le(header, 4) != DDS_HEADER_SIZE {
        return None;
    }
    let required = DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PIXELFORMAT;
    if read_u32_le(header, 8) & required != required {
        return None;
    }
    if read_u32_le(header, 76) != DDS_PIXELFORMAT_SIZE {
        return None;
    }
    let pixel_flags = read_u32_le(header, 80);
    if pixel_flags & DDPF_FOURCC != 0 || pixel_flags & DDPF_RGB == 0 {
        return None;
    }
    if read_u32_le(header, 88) != 32 {
        return None;
    }
    let masks = (
        read_u32_le(header, 92),
        read_u32_le(header, 96),
        read_u32_le(header, 100),
        read_u32_le(header, 104),
    );
    if masks != (DDS_R_MASK, DDS_G_MASK, DDS_B_MASK, DDS_A_MASK) {
        return None;
    }
    if read_u32_le(header, 28) > 1 {
        return None;
    }
    Some(UncompressedDds {
        width: read_u32_le(header, 16),
        height: read_u32_le(header, 12),
    })
}

fn uncompressed_dds_header(path: &Path) -> Option<UncompressedDds> {
    let mut header = [0u8; DDS_FILE_HEADER_SIZE];
    let mut file = File::open(path).ok()?;
    file.read_exact(&mut header).ok()?;
    uncompressed_dds_info(&header)
}

fn dds_decode_error(path: &Path, error: std::io::Error) -> IoError {
    IoError::DecodeImage {
        path: path.to_path_buf(),
        source: image::ImageError::IoError(error),
    }
}

fn load_uncompressed_dds(path: &Path) -> anyhow::Result<Document> {
    let file = File::open(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    let mut reader = BufReader::new(file);
    let mut header = [0u8; DDS_FILE_HEADER_SIZE];
    reader
        .read_exact(&mut header)
        .map_err(|source| dds_decode_error(path, source))?;
    let info = uncompressed_dds_info(&header).ok_or_else(|| {
        dds_decode_error(
            path,
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "unsupported uncompressed DDS layout",
            ),
        )
    })?;
    validate_dimensions(info.width, info.height)?;

    let expected = usize::try_from(surface_bytes(info.width, info.height)).unwrap_or(usize::MAX);
    let mut bgra = vec![0u8; expected];
    reader
        .read_exact(&mut bgra)
        .map_err(|source| dds_decode_error(path, source))?;
    let pixels = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| Rgba8::new(pixel[2], pixel[1], pixel[0], pixel[3]))
        .collect::<Vec<_>>();
    let surface =
        Surface::from_pixels(info.width, info.height, pixels).ok_or(IoError::InvalidDocument {
            reason: "DDS pixel buffer does not match its dimensions",
        })?;
    Ok(Document::from_surface(surface, document_name(path)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use vpaint_core::{Point, Rgba8, Surface};

    use super::*;
    use crate::testutil::{
        AVIF_FIXTURE, DDS_FIXTURE, LINEAR_RGB_ICC, SAMPLE_COLORS, TestDir, pixel_document,
        png_bytes, png_header, png_with_chunk_after_ihdr, png_with_icc_profile, qoi_header,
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

    fn word(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }

    #[test]
    fn dds_export_header_matches_uncompressed_bgra_layout() {
        let dir = TestDir::new("dds-header");
        let path = dir.file("header.dds");
        save_image(&pixel_document("header"), &path).expect("save dds");
        let bytes = fs::read(&path).expect("read dds");

        assert_eq!(&bytes[..4], b"DDS ");
        assert_eq!(bytes.len(), 128 + 4 * 3 * 4, "128-byte header + 4x3x4 RGBA");
        assert_eq!(word(&bytes, 4), 124, "DDS_HEADER length");
        assert_eq!(
            word(&bytes, 8),
            0x100f,
            "DDSD_CAPS|HEIGHT|WIDTH|PITCH|PIXELFORMAT"
        );
        assert_eq!(word(&bytes, 12), 3, "height");
        assert_eq!(word(&bytes, 16), 4, "width");
        assert_eq!(word(&bytes, 20), 16, "pitch = width * 4");
        assert_eq!(word(&bytes, 24), 0, "depth");
        assert_eq!(word(&bytes, 28), 0, "no mip maps");
        assert_eq!(word(&bytes, 76), 32, "DDS_PIXELFORMAT size");
        assert_eq!(word(&bytes, 80), 0x41, "DDPF_RGB|DDPF_ALPHAPIXELS");
        assert_eq!(word(&bytes, 84), 0, "fourCC: uncompressed");
        assert_eq!(word(&bytes, 88), 32, "RGB bit count");
        assert_eq!(word(&bytes, 92), 0x00ff_0000, "R mask");
        assert_eq!(word(&bytes, 96), 0x0000_ff00, "G mask");
        assert_eq!(word(&bytes, 100), 0x0000_00ff, "B mask");
        assert_eq!(word(&bytes, 104), 0xff00_0000, "A mask");
        assert_eq!(word(&bytes, 108), 0x1000, "DDSCAPS_TEXTURE");
        for offset in [112, 116, 120, 124] {
            assert_eq!(word(&bytes, offset), 0, "caps2..4/reserved2 at {offset}");
        }

        // Pixels are BGRA in the surface row order, straight alpha.
        for (index, color) in SAMPLE_COLORS.iter().enumerate() {
            let offset = 128 + index * 4;
            assert_eq!(
                &bytes[offset..offset + 4],
                &[color[2], color[1], color[0], color[3]],
                "pixel {index}"
            );
        }
    }

    #[test]
    fn dds_roundtrip_export_import_keeps_pixels_alpha_and_size() {
        let dir = TestDir::new("dds-roundtrip");
        let path = dir.file("roundtrip.dds");
        save_image(&pixel_document("roundtrip"), &path).expect("save dds");

        let loaded = load_image(&path).expect("load own dds export");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_eq!(loaded.name, "roundtrip");
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
    }

    #[test]
    fn dds_export_1x1() {
        let dir = TestDir::new("dds-1x1");
        let path = dir.file("pixel.dds");
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::new(12, 34, 56, 78));
        save_image(&doc, &path).expect("save dds");

        let bytes = fs::read(&path).expect("read dds");
        assert_eq!(bytes.len(), 128 + 4);
        assert_eq!(word(&bytes, 12), 1, "height");
        assert_eq!(word(&bytes, 16), 1, "width");
        assert_eq!(word(&bytes, 20), 4, "pitch");
        assert_eq!(&bytes[128..132], &[56, 34, 12, 78], "BGRA pixel");

        let loaded = load_image(&path).expect("load dds");
        assert_eq!(
            loaded.layers()[0].surface.get(Point::new(0, 0)),
            Some(Rgba8::new(12, 34, 56, 78))
        );
    }

    #[test]
    fn dds_export_wide_surface() {
        let width = 16_384u32;
        let mut surface = Surface::transparent(width, 1);
        for x in [0u32, 1, 4_096, 8_191, width - 1] {
            surface.set(
                Point::new(x as i32, 0),
                Rgba8::new((x % 251) as u8, 17, 33, if x % 2 == 0 { 255 } else { 128 }),
            );
        }
        let doc = Document::from_surface(surface.clone(), "wide");
        let dir = TestDir::new("dds-wide");
        let path = dir.file("wide.dds");
        save_image(&doc, &path).expect("save wide dds");

        let bytes = fs::read(&path).expect("read dds");
        assert_eq!(word(&bytes, 16), width, "width");
        assert_eq!(word(&bytes, 20), width * 4, "pitch");

        let loaded = load_image(&path).expect("load wide dds");
        assert_eq!(loaded.layers()[0].surface, surface);
    }

    #[test]
    fn dds_export_rejects_zero_sized_document() {
        let dir = TestDir::new("dds-zero");
        let path = dir.file("zero.dds");
        let doc = Document::from_surface(Surface::transparent(0, 0), "zero");
        let error = io_error(save_image(&doc, &path).expect_err("must reject"));
        assert!(
            matches!(
                error,
                IoError::InvalidDimensions {
                    width: 0,
                    height: 0
                }
            ),
            "unexpected error: {error:?}"
        );
        assert!(!path.exists(), "no file may be created on error");
    }

    #[test]
    fn truncated_uncompressed_dds_is_rejected() {
        let dir = TestDir::new("dds-truncated");
        let full = dir.file("full.dds");
        save_image(&pixel_document("truncated"), &full).expect("save dds");
        let mut bytes = fs::read(&full).expect("read dds");
        bytes.truncate(bytes.len() - 2);
        let truncated = dir.file("truncated.dds");
        fs::write(&truncated, bytes).expect("write truncated");

        let error = io_error(load_image(&truncated).expect_err("must reject"));
        assert!(
            matches!(error, IoError::DecodeImage { .. }),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn dds_content_detection_works_without_extension() {
        let dir = TestDir::new("dds-magic");
        let path = dir.file("texture.dds");
        save_image(&pixel_document("magic"), &path).expect("save dds");
        let disguised = dir.file("texture.bin");
        fs::copy(&path, &disguised).expect("copy");

        let loaded = load_image(&disguised).expect("load DDS by magic bytes");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_surface_matches(&loaded, &SAMPLE_COLORS);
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
        for extension in ["tga", "tif", "qoi", "dds"] {
            let path = dir.file(&format!("atomic.{extension}"));
            save_image(&doc, &path).expect("first save");
            save_image(&doc, &path).expect("second save");
            assert_surface_matches(&load_image(&path).expect("reload"), &SAMPLE_COLORS);
        }
        let entries = fs::read_dir(dir.path()).expect("read dir").count();
        assert_eq!(entries, 4, "no temp files may be left behind");
    }

    // ------------------------------------------------------------ PNG iCCP

    fn write_png(dir: &TestDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.file(name);
        fs::write(&path, bytes).expect("write png");
        path
    }

    #[test]
    fn png_linear_icc_profile_is_converted_to_srgb() {
        if !vpaint_color::available() {
            eprintln!("skipping PNG iCCP test: liblcms2 is not available");
            return;
        }
        let dir = TestDir::new("png-icc-linear");
        let surface = Surface::from_pixels(
            3,
            1,
            vec![
                // Stored as linear light: 128/255 linear encodes to ~188 sRGB.
                Rgba8::opaque(128, 128, 128),
                // 64/255 linear encodes to ~138 sRGB.
                Rgba8::opaque(64, 64, 64),
                // Endpoints and alpha must survive the transform.
                Rgba8::new(255, 0, 0, 77),
            ],
        )
        .expect("surface");
        let path = write_png(
            &dir,
            "linear.png",
            &png_with_icc_profile(&surface, "linear-rgb", LINEAR_RGB_ICC),
        );

        let loaded = load_image(&path).expect("load PNG with iCCP");
        let pixels = loaded.layers()[0].surface.pixels();
        assert_eq!(pixels.len(), 3);
        assert_eq!(pixels[0].r, pixels[0].g, "gray stays gray");
        assert!(
            (175..=200).contains(&pixels[0].r),
            "linear 128 -> sRGB ~188, got {}",
            pixels[0].r
        );
        assert!(
            (125..=150).contains(&pixels[1].r),
            "linear 64 -> sRGB ~138, got {}",
            pixels[1].r
        );
        assert_eq!(pixels[2].r, 255, "linear endpoint 255 stays 255");
        assert_eq!(pixels[2].g, 0);
        assert_eq!(pixels[2].a, 77, "alpha is preserved");
    }

    #[test]
    fn png_srgb_icc_profile_stays_close_to_original() {
        if !vpaint_color::available() {
            eprintln!("skipping PNG iCCP test: liblcms2 is not available");
            return;
        }
        let Some(profile) = vpaint_color::srgb_profile_bytes() else {
            eprintln!("skipping PNG iCCP test: lcms2 did not serialize sRGB");
            return;
        };
        let dir = TestDir::new("png-icc-srgb");
        let doc = pixel_document("icc");
        let surface = doc.layers()[0].surface.clone();
        let path = write_png(
            &dir,
            "srgb.png",
            &png_with_icc_profile(&surface, "sRGB", &profile),
        );

        let loaded = load_image(&path).expect("load PNG with sRGB profile");
        let pixels = loaded.layers()[0].surface.pixels();
        for (index, (before, after)) in surface.pixels().iter().zip(pixels).enumerate() {
            assert_eq!(before.a, after.a, "alpha at pixel {index}");
            for channel in 0..3 {
                let (before, after) = (before.to_array()[channel], after.to_array()[channel]);
                assert!(
                    before.abs_diff(after) <= 1,
                    "pixel {index} channel {channel}: {before} vs {after}"
                );
            }
        }
    }

    #[test]
    fn png_without_icc_profile_is_unchanged() {
        let dir = TestDir::new("png-icc-none");
        let doc = pixel_document("plain");
        let surface = doc.layers()[0].surface.clone();
        let path = write_png(&dir, "plain.png", &png_bytes(&surface));

        let loaded = load_image(&path).expect("load plain PNG");
        assert_eq!(&loaded.layers()[0].surface, &surface);
    }

    #[test]
    fn invalid_icc_profile_keeps_original_pixels() {
        let dir = TestDir::new("png-icc-invalid");
        let doc = pixel_document("invalid");
        let surface = doc.layers()[0].surface.clone();
        let path = write_png(
            &dir,
            "invalid.png",
            &png_with_icc_profile(&surface, "broken", b"this is not an ICC profile"),
        );

        let loaded = load_image(&path).expect("invalid profile must not fail the load");
        assert_eq!(
            &loaded.layers()[0].surface,
            &surface,
            "pixels stay unchanged on color-management errors"
        );
    }

    #[test]
    fn malformed_iccp_chunks_keep_original_pixels() {
        let dir = TestDir::new("png-icc-malformed");
        let doc = pixel_document("malformed");
        let surface = doc.layers()[0].surface.clone();
        let cases: [(&str, Vec<u8>); 3] = [
            // Compression method 1 is not defined by the PNG spec.
            ("bad-method.png", b"name\0\x01payload".to_vec()),
            // Compression method 0 but the payload is not a zlib stream.
            ("bad-zlib.png", b"name\0\x00payload".to_vec()),
            // No keyword terminator at all.
            ("no-nul.png", b"no terminator".to_vec()),
        ];
        for (name, data) in cases {
            let png = png_with_chunk_after_ihdr(&surface, b"iCCP", &data);
            let path = write_png(&dir, name, &png);
            let loaded = load_image(&path).expect("malformed iCCP must be ignored");
            assert_eq!(
                &loaded.layers()[0].surface,
                &surface,
                "{name}: pixels stay unchanged"
            );
        }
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

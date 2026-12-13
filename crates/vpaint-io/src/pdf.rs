//! Single-page PDF 1.4 export.
//!
//! The document composite (visible layers flattened on the CPU) is embedded as
//! one RGB image XObject with `FlateDecode` compression. Transparent pixels are
//! composited over white, because PDF export targets print/paper output.
//!
//! File layout (5 indirect objects):
//!
//! ```text
//! 1: Catalog   -> Pages 2
//! 2: Pages     -> Kids [3] /Count 1
//! 3: Page      -> MediaBox, Resources << /XObject << /Im0 5 >> >>, Contents 4
//! 4: Contents  -> Flate-less content stream: q / cm / Im0 Do / Q
//! 5: Image     -> RGB8 XObject, /Filter /FlateDecode
//! ```
//!
//! Page sizes: A4 and Letter place the image proportionally inside the page
//! minus a uniform margin and center it; [`PdfPageSize::ImageSize`] makes the
//! page exactly as large as the image with 1 pixel = 1 point and ignores the
//! margin. PDF 1.4 user space is limited to 14,400 pt per side
//! ([`MAX_PDF_PAGE_POINTS`]).
//!
//! The output is written atomically (sibling temp file + rename) and no external
//! tools are used.

use std::io::Write;
use std::path::Path;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use vpaint_core::Document;

use crate::atomic::write_atomic;
use crate::error::IoError;
use crate::image_io::flatten_over_white;
use crate::limits::validate_dimensions;

/// Largest page side supported by PDF 1.4 user space, in points (14,400 pt =
/// 200 inch).
pub const MAX_PDF_PAGE_POINTS: f32 = 14_400.0;

const PDF_VERSION: &str = "1.4";
const A4_WIDTH_PT: f32 = 595.28;
const A4_HEIGHT_PT: f32 = 841.89;
const LETTER_WIDTH_PT: f32 = 612.0;
const LETTER_HEIGHT_PT: f32 = 792.0;

/// Number of indirect objects: Catalog, Pages, Page, Contents, Image.
const OBJECT_COUNT: usize = 5;
/// Default margin used by [`PdfOptions::default`], in points.
const DEFAULT_MARGIN_PT: f32 = 18.0;

/// Page geometry for PDF export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PdfPageSize {
    /// ISO A4, portrait: 595.28 x 841.89 pt (210 x 297 mm).
    #[default]
    A4,
    /// US Letter, portrait: 612 x 792 pt (8.5 x 11 inch).
    Letter,
    /// Page exactly as large as the document image; 1 pixel = 1 point.
    ImageSize,
}

impl PdfPageSize {
    /// Page dimensions in points for an image of the given pixel size.
    ///
    /// [`PdfPageSize::ImageSize`] returns the image size itself; the other
    /// variants are fixed.
    pub fn size_pt(self, image_width: u32, image_height: u32) -> (f32, f32) {
        match self {
            Self::A4 => (A4_WIDTH_PT, A4_HEIGHT_PT),
            Self::Letter => (LETTER_WIDTH_PT, LETTER_HEIGHT_PT),
            Self::ImageSize => (image_width as f32, image_height as f32),
        }
    }
}

/// Options for [`save_pdf`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PdfOptions {
    /// Target page size.
    pub page: PdfPageSize,
    /// Uniform margin around the image in points (ignored for
    /// [`PdfPageSize::ImageSize`]). Must be finite and non-negative.
    pub margin_pt: f32,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            page: PdfPageSize::A4,
            margin_pt: DEFAULT_MARGIN_PT,
        }
    }
}

/// Image placement on the page, in PDF points (origin bottom-left).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    width: f32,
    height: f32,
    x: f32,
    y: f32,
}

/// Export `doc` as a single-page PDF 1.4 file.
///
/// The visible composite is embedded as an RGB image with transparent pixels
/// flattened over white. The file is written atomically (temp file + rename).
pub fn save_pdf(doc: &Document, path: &Path, options: PdfOptions) -> anyhow::Result<()> {
    let pdf = build_pdf(doc, options, path)?;
    write_atomic(path, &pdf).map_err(|source| IoError::WriteFile {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn build_pdf(doc: &Document, options: PdfOptions, path: &Path) -> Result<Vec<u8>, IoError> {
    let image_width = doc.width();
    let image_height = doc.height();
    // Same hard limits as the raster import/export paths.
    validate_dimensions(image_width, image_height)?;
    let margin = validate_margin(options.margin_pt)?;

    let (page_width, page_height) = options.page.size_pt(image_width, image_height);
    if page_width > MAX_PDF_PAGE_POINTS || page_height > MAX_PDF_PAGE_POINTS {
        return Err(IoError::PdfPageTooLarge {
            width: page_width,
            height: page_height,
            max: MAX_PDF_PAGE_POINTS,
        });
    }
    let placement = layout(
        options.page,
        page_width,
        page_height,
        image_width,
        image_height,
        margin,
    )?;

    let composite = doc.composite();
    let rgb = flatten_over_white(&composite);
    let compressed = deflate(&rgb).map_err(|source| IoError::PdfWrite {
        path: path.to_path_buf(),
        source,
    })?;

    // Content stream: scale the image XObject's unit square to the placement
    // rectangle and paint it. `w 0 0 h x y cm` maps (0,0)..(1,1) to the rect.
    let content = format!(
        "q\n{} 0 0 {} {} {} cm\n/Im0 Do\nQ\n",
        format_pt(placement.width),
        format_pt(placement.height),
        format_pt(placement.x),
        format_pt(placement.y),
    );

    let mut out = Vec::with_capacity(1024 + compressed.len());
    out.extend_from_slice(format!("%PDF-{PDF_VERSION}\n").as_bytes());
    // Binary marker comment so transfer tools treat the file as binary.
    out.extend_from_slice(b"%\xE2\xE3\xCF\xD3\n");

    let mut offsets = Vec::with_capacity(OBJECT_COUNT);
    push_object(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_object(
        &mut out,
        &mut offsets,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    );
    push_object(
        &mut out,
        &mut offsets,
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] \
             /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>",
            format_pt(page_width),
            format_pt(page_height),
        )
        .as_bytes(),
    );
    push_object(
        &mut out,
        &mut offsets,
        format!(
            "<< /Length {} >>\nstream\n{}endstream",
            content.len(),
            content
        )
        .as_bytes(),
    );
    let mut image_body = Vec::with_capacity(compressed.len() + 160);
    image_body.extend_from_slice(
        format!(
            "<< /Type /XObject /Subtype /Image /Width {image_width} /Height {image_height} \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            compressed.len()
        )
        .as_bytes(),
    );
    image_body.extend_from_slice(&compressed);
    image_body.extend_from_slice(b"\nendstream");
    push_object(&mut out, &mut offsets, &image_body);

    // Cross-reference table and trailer.
    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", OBJECT_COUNT + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            OBJECT_COUNT + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

fn push_object(out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]) {
    let number = offsets.len() + 1;
    offsets.push(out.len());
    out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendobj\n");
}

fn validate_margin(margin_pt: f32) -> Result<f32, IoError> {
    if !margin_pt.is_finite() || margin_pt < 0.0 {
        return Err(IoError::InvalidPdfOptions {
            reason: "margin must be finite and non-negative",
        });
    }
    Ok(margin_pt)
}

fn layout(
    page: PdfPageSize,
    page_width: f32,
    page_height: f32,
    image_width: u32,
    image_height: u32,
    margin: f32,
) -> Result<Placement, IoError> {
    let image_width = image_width as f32;
    let image_height = image_height as f32;
    if page == PdfPageSize::ImageSize {
        // 1 px = 1 pt, margin intentionally ignored.
        return Ok(Placement {
            width: image_width,
            height: image_height,
            x: 0.0,
            y: 0.0,
        });
    }

    let available_width = page_width - 2.0 * margin;
    let available_height = page_height - 2.0 * margin;
    if available_width <= 0.0 || available_height <= 0.0 {
        return Err(IoError::InvalidPdfOptions {
            reason: "margin leaves no content area on the page",
        });
    }

    // Fit proportionally (may upscale small images) and center in the area.
    let scale = (available_width / image_width).min(available_height / image_height);
    let width = image_width * scale;
    let height = image_height * scale;
    Ok(Placement {
        width,
        height,
        x: (page_width - width) / 2.0,
        y: (page_height - height) / 2.0,
    })
}

fn deflate(data: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data)?;
    encoder.finish()
}

/// Format a PDF user-space number with at most 3 decimals and without trailing
/// zeros, keeping the file compact and deterministic.
fn format_pt(value: f32) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    let mut text = format!("{rounded:.3}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text.is_empty() || text == "-0" {
        text = "0".to_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;

    use vpaint_core::blend::blend_over;
    use vpaint_core::{BlendMode, Point, Rgba8, Surface};

    use super::*;
    use crate::testutil::{SAMPLE_COLORS, TestDir, pixel_document};

    // ------------------------------------------------------------- helpers

    fn save_and_read(dir: &TestDir, name: &str, doc: &Document, options: PdfOptions) -> Vec<u8> {
        let path = dir.file(name);
        save_pdf(doc, &path, options).expect("save pdf");
        fs::read(&path).expect("read pdf")
    }

    fn find(haystack: &[u8], needle: &[u8]) -> usize {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
            .unwrap_or_else(|| panic!("missing {:?}", String::from_utf8_lossy(needle)))
    }

    fn count(haystack: &[u8], needle: &[u8]) -> usize {
        haystack
            .windows(needle.len())
            .filter(|window| *window == needle)
            .count()
    }

    fn parse_number_at(bytes: &[u8], start: usize) -> (f32, usize) {
        let end = bytes[start..]
            .iter()
            .position(|byte| !(byte.is_ascii_digit() || *byte == b'.' || *byte == b'-'))
            .map(|offset| start + offset)
            .unwrap_or(bytes.len());
        let text = std::str::from_utf8(&bytes[start..end]).expect("ascii number");
        (text.parse().expect("number"), end)
    }

    fn numbers_in(bytes: &[u8]) -> Vec<f32> {
        let text = String::from_utf8_lossy(bytes);
        text.split_whitespace()
            .map(|part| part.parse::<f32>().expect("number"))
            .collect()
    }

    /// MediaBox as `(width, height)` in points.
    fn media_box(pdf: &[u8]) -> (f32, f32) {
        let start = find(pdf, b"/MediaBox [");
        let content = start + b"/MediaBox [".len();
        let end = content + find(&pdf[content..], b"]");
        let numbers = numbers_in(&pdf[content..end]);
        assert_eq!(numbers.len(), 4, "MediaBox has four numbers");
        assert_eq!(numbers[0], 0.0);
        assert_eq!(numbers[1], 0.0);
        (numbers[2], numbers[3])
    }

    /// Uncompressed content stream of object 4.
    fn content_stream(pdf: &[u8]) -> &[u8] {
        let object = find(pdf, b"4 0 obj");
        let stream = find(&pdf[object..], b"stream\n") + object + b"stream\n".len();
        let end = stream + find(&pdf[stream..], b"\nendstream");
        &pdf[stream..end]
    }

    /// `w 0 0 h x y` operands of the `cm` operator in the content stream.
    fn image_placement(pdf: &[u8]) -> Placement {
        let content = String::from_utf8_lossy(content_stream(pdf));
        let tokens: Vec<&str> = content.split_whitespace().collect();
        let cm = tokens.iter().position(|token| *token == "cm").expect("cm");
        assert_eq!(tokens[cm - 5], "0");
        assert_eq!(tokens[cm - 4], "0");
        Placement {
            width: tokens[cm - 6].parse().expect("width"),
            height: tokens[cm - 3].parse().expect("height"),
            x: tokens[cm - 2].parse().expect("x"),
            y: tokens[cm - 1].parse().expect("y"),
        }
    }

    /// Inflate the RGB samples of image object 5.
    fn image_rgb(pdf: &[u8]) -> Vec<u8> {
        let object = find(pdf, b"5 0 obj");
        let length_marker = find(&pdf[object..], b"/Length ") + object + b"/Length ".len();
        let (length_float, _) = parse_number_at(pdf, length_marker);
        let length = length_float as usize;
        let stream = find(&pdf[object..], b"stream\n") + object + b"stream\n".len();
        let compressed = &pdf[stream..stream + length];

        let mut decoder = flate2::read::ZlibDecoder::new(compressed);
        let mut rgb = Vec::new();
        decoder.read_to_end(&mut rgb).expect("inflate image stream");
        rgb
    }

    fn assert_close(actual: f32, expected: f32, context: &str) {
        assert!(
            (actual - expected).abs() < 0.01,
            "{context}: {actual} != {expected}"
        );
    }

    fn xref_offset(pdf: &[u8]) -> usize {
        let start = find(pdf, b"startxref\n") + b"startxref\n".len();
        let (value, _) = parse_number_at(pdf, start);
        value as usize
    }

    // -------------------------------------------------------------- tests

    #[test]
    fn pdf_header_objects_and_trailer() {
        let dir = TestDir::new("pdf-header");
        let pdf = save_and_read(
            &dir,
            "header.pdf",
            &pixel_document("header"),
            PdfOptions::default(),
        );

        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        assert_eq!(count(&pdf, b"/Type /Catalog"), 1);
        assert_eq!(count(&pdf, b"/Type /Pages "), 1);
        assert_eq!(count(&pdf, b"/Count 1"), 1);
        assert_eq!(count(&pdf, b"/Type /Page "), 1);
        assert_eq!(count(&pdf, b"/Type /XObject /Subtype /Image"), 1);
        assert_eq!(count(&pdf, b"/ColorSpace /DeviceRGB"), 1);
        assert_eq!(count(&pdf, b"/BitsPerComponent 8"), 1);
        assert_eq!(count(&pdf, b"/Filter /FlateDecode"), 1);
        assert!(find(&pdf, b"/Width 4 /Height 3") > 0);
        assert_eq!(count(&pdf, b"/Im0"), 2, "resource name and paint operator");

        let trailer = find(&pdf, b"trailer\n<< /Size 6 /Root 1 0 R >>");
        assert!(trailer > 0);
        assert!(find(&pdf, b"startxref\n") > 0);
    }

    #[test]
    fn pdf_xref_offsets_point_to_objects() {
        let dir = TestDir::new("pdf-xref");
        let pdf = save_and_read(
            &dir,
            "xref.pdf",
            &pixel_document("xref"),
            PdfOptions::default(),
        );

        let xref = xref_offset(&pdf);
        assert_eq!(&pdf[xref..xref + b"xref\n0 6\n".len()], b"xref\n0 6\n");

        let entries = xref + b"xref\n0 6\n".len();
        let free = &pdf[entries..entries + 20];
        assert_eq!(free, b"0000000000 65535 f \n");
        for number in 1..=5usize {
            let start = entries + number * 20;
            let entry = &pdf[start..start + 20];
            assert_eq!(entry[17], b'n', "entry {number} is in use: {entry:?}");
            let offset: usize = std::str::from_utf8(&entry[..10])
                .expect("ascii offset")
                .parse()
                .expect("offset");
            let expected = format!("{number} 0 obj\n");
            assert!(
                pdf[offset..].starts_with(expected.as_bytes()),
                "entry {number} points at {:?}",
                String::from_utf8_lossy(&pdf[offset..offset + 16])
            );
        }
    }

    #[test]
    fn pdf_a4_scales_and_centers_image() {
        let dir = TestDir::new("pdf-a4");
        let doc = Document::new(400, 200);
        let pdf = save_and_read(
            &dir,
            "a4.pdf",
            &doc,
            PdfOptions {
                page: PdfPageSize::A4,
                margin_pt: 36.0,
            },
        );

        let (page_width, page_height) = media_box(&pdf);
        assert_close(page_width, 595.28, "A4 width");
        assert_close(page_height, 841.89, "A4 height");

        let placement = image_placement(&pdf);
        // Content area 523.28 x 769.89; width is the limiting dimension.
        let scale = 523.28 / 400.0;
        assert_close(placement.width, 400.0 * scale, "scaled width");
        assert_close(placement.height, 200.0 * scale, "scaled height");
        assert_close(placement.x, 36.0, "x margin");
        assert_close(
            placement.y,
            (841.89 - 200.0 * scale) / 2.0,
            "vertical centering",
        );
    }

    #[test]
    fn pdf_letter_scales_and_centers_image() {
        let dir = TestDir::new("pdf-letter");
        let doc = Document::new(100, 100);
        let pdf = save_and_read(
            &dir,
            "letter.pdf",
            &doc,
            PdfOptions {
                page: PdfPageSize::Letter,
                margin_pt: 18.0,
            },
        );

        let (page_width, page_height) = media_box(&pdf);
        assert_close(page_width, 612.0, "Letter width");
        assert_close(page_height, 792.0, "Letter height");

        let placement = image_placement(&pdf);
        assert_close(placement.width, 576.0, "scaled width");
        assert_close(placement.height, 576.0, "scaled height");
        assert_close(placement.x, 18.0, "x margin");
        assert_close(placement.y, 108.0, "vertical centering");
    }

    #[test]
    fn pdf_image_size_uses_one_pixel_per_point() {
        let dir = TestDir::new("pdf-image-size");
        let doc = Document::new(37, 23);
        let pdf = save_and_read(
            &dir,
            "image-size.pdf",
            &doc,
            PdfOptions {
                page: PdfPageSize::ImageSize,
                // Margins are ignored for image-sized pages.
                margin_pt: 12.5,
            },
        );

        assert_eq!(media_box(&pdf), (37.0, 23.0));
        let placement = image_placement(&pdf);
        assert_close(placement.width, 37.0, "1 px = 1 pt width");
        assert_close(placement.height, 23.0, "1 px = 1 pt height");
        assert_close(placement.x, 0.0, "no x offset");
        assert_close(placement.y, 0.0, "no y offset");
    }

    #[test]
    fn pdf_alpha_is_flattened_over_white() {
        let dir = TestDir::new("pdf-alpha");
        let surface = Surface::from_pixels(
            2,
            2,
            vec![
                Rgba8::TRANSPARENT,
                Rgba8::BLACK,
                Rgba8::new(255, 0, 0, 128),
                Rgba8::opaque(0, 0, 255),
            ],
        )
        .expect("surface");
        let doc = Document::from_surface(surface, "alpha");
        let pdf = save_and_read(
            &dir,
            "alpha.pdf",
            &doc,
            PdfOptions {
                page: PdfPageSize::ImageSize,
                margin_pt: 0.0,
            },
        );

        let rgb = image_rgb(&pdf);
        assert_eq!(rgb.len(), 2 * 2 * 3);
        assert_eq!(&rgb[0..3], &[255, 255, 255], "transparent -> white");
        assert_eq!(&rgb[3..6], &[0, 0, 0], "opaque black stays black");
        assert_eq!(&rgb[6..9], &[255, 127, 127], "50% red over white");
        assert_eq!(&rgb[9..12], &[0, 0, 255], "opaque blue stays blue");
    }

    #[test]
    fn pdf_flate_stream_decodes_to_rgb() {
        let dir = TestDir::new("pdf-flate");
        let doc = pixel_document("flate");
        let pdf = save_and_read(
            &dir,
            "flate.pdf",
            &doc,
            PdfOptions {
                page: PdfPageSize::ImageSize,
                margin_pt: 0.0,
            },
        );

        let rgb = image_rgb(&pdf);
        assert_eq!(rgb.len(), 4 * 3 * 3);
        for (index, color) in SAMPLE_COLORS.iter().enumerate() {
            let expected = blend_over(
                Rgba8::WHITE,
                Rgba8::from_array(*color),
                BlendMode::Normal,
                1.0,
            );
            let offset = index * 3;
            assert_eq!(
                &rgb[offset..offset + 3],
                &[expected.r, expected.g, expected.b],
                "pixel {index}"
            );
        }
    }

    #[test]
    fn pdf_1x1_document() {
        let dir = TestDir::new("pdf-1x1");
        let mut doc = Document::new(1, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::opaque(10, 20, 30));
        let pdf = save_and_read(
            &dir,
            "1x1.pdf",
            &doc,
            PdfOptions {
                page: PdfPageSize::ImageSize,
                margin_pt: 0.0,
            },
        );

        assert_eq!(media_box(&pdf), (1.0, 1.0));
        assert_eq!(image_rgb(&pdf), vec![10, 20, 30]);
    }

    #[test]
    fn pdf_rejects_zero_sized_document() {
        let dir = TestDir::new("pdf-zero");
        let path = dir.file("zero.pdf");
        let doc = Document::from_surface(Surface::transparent(0, 0), "zero");
        let error = save_pdf(&doc, &path, PdfOptions::default()).expect_err("must reject");
        let io = error
            .downcast::<IoError>()
            .unwrap_or_else(|other| panic!("expected IoError, got {other:?}"));
        assert!(
            matches!(
                io,
                IoError::InvalidDimensions {
                    width: 0,
                    height: 0
                }
            ),
            "unexpected error: {io:?}"
        );
        assert!(!path.exists(), "no file may be created on error");
    }

    #[test]
    fn pdf_rejects_oversized_image_size_page() {
        let dir = TestDir::new("pdf-page-limit");
        let path = dir.file("wide.pdf");
        let doc = Document::from_surface(Surface::transparent(16_384, 1), "wide");
        let error = save_pdf(
            &doc,
            &path,
            PdfOptions {
                page: PdfPageSize::ImageSize,
                margin_pt: 0.0,
            },
        )
        .expect_err("must reject");
        let io = error
            .downcast::<IoError>()
            .unwrap_or_else(|other| panic!("expected IoError, got {other:?}"));
        match io {
            IoError::PdfPageTooLarge { width, height, max } => {
                assert_eq!(width, 16_384.0);
                assert_eq!(height, 1.0);
                assert_eq!(max, MAX_PDF_PAGE_POINTS);
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!path.exists(), "no file may be created on error");
    }

    #[test]
    fn pdf_rejects_invalid_margin() {
        let dir = TestDir::new("pdf-margin");
        let doc = Document::new(10, 10);
        for (name, margin) in [
            ("nan.pdf", f32::NAN),
            ("infinite.pdf", f32::INFINITY),
            ("negative.pdf", -1.0),
            ("too-large.pdf", 400.0),
        ] {
            let path = dir.file(name);
            let error = save_pdf(
                &doc,
                &path,
                PdfOptions {
                    page: PdfPageSize::A4,
                    margin_pt: margin,
                },
            )
            .expect_err(name);
            let io = error
                .downcast::<IoError>()
                .unwrap_or_else(|other| panic!("expected IoError, got {other:?}"));
            assert!(
                matches!(io, IoError::InvalidPdfOptions { .. }),
                "{name}: unexpected error: {io:?}"
            );
            assert!(!path.exists(), "{name}: no file may be created on error");
        }
    }

    #[test]
    fn pdf_overwrites_atomically_without_temp_files() {
        let dir = TestDir::new("pdf-atomic");
        let path = dir.file("doc.pdf");
        let doc = pixel_document("atomic");
        save_pdf(&doc, &path, PdfOptions::default()).expect("first save");
        save_pdf(&doc, &path, PdfOptions::default()).expect("second save");

        let entries: Vec<_> = fs::read_dir(dir.path())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            entries.len(),
            1,
            "no temp file may be left behind: {entries:?}"
        );
        let pdf = fs::read(&path).expect("read pdf");
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
    }
}

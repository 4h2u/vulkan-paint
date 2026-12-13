//! Cross-crate tests: single-page PDF 1.4 export (`vpaint-io::save_pdf`).
//!
//! Verifies the PDF container independently: header, five indirect objects,
//! correct xref offsets/trailer/startxref, page sizes (A4/Letter/ImageSize) and
//! the independent layout formula (fit + center, margin ignored for image size),
//! the image XObject's FlateDecode payload against the composite flattened over
//! white, 1x1 documents, atomic overwrite and error paths.

mod common;

use std::fs;
use std::io::Read;

use common::TempDir;
use flate2::read::ZlibDecoder;
use vpaint_core::{BlendMode, Document, Point, Rgba8, Surface, blend_over};
use vpaint_io::{
    IoError, MAX_IMAGE_DIMENSION, MAX_PDF_PAGE_POINTS, PdfOptions, PdfPageSize, save_pdf,
};

const A4: (f32, f32) = (595.28, 841.89);
const LETTER: (f32, f32) = (612.0, 792.0);

// ---------------------------------------------------------------------------
// Helpers (independent PDF parsing)
// ---------------------------------------------------------------------------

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

/// Format a PDF number exactly like the exporter (3 decimals, no trailing zeros).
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

fn object_offset_for(bytes: &[u8], number: usize, xref: &[(usize, usize)]) -> usize {
    let offset = xref
        .get(number)
        .unwrap_or_else(|| panic!("xref has no object {number}"))
        .0;
    let expected = format!("{number} 0 obj");
    assert_eq!(
        &bytes[offset..offset + expected.len()],
        expected.as_bytes(),
        "xref offset does not point at object {number}"
    );
    offset
}

/// Object body between `N 0 obj\n` and `\nendobj`.
fn object_body<'a>(bytes: &'a [u8], number: usize, xref: &[(usize, usize)]) -> &'a [u8] {
    let offset = object_offset_for(bytes, number, xref);
    let start = find(&bytes[offset..], b"obj\n") + offset + 4;
    let end = find(&bytes[start..], b"\nendobj") + start;
    &bytes[start..end]
}

fn read_u32_ascii(bytes: &[u8]) -> usize {
    String::from_utf8_lossy(bytes)
        .parse::<usize>()
        .expect("number")
}

/// Parse the xref table + trailer from a saved PDF.
fn parse_xref(bytes: &[u8]) -> (Vec<(usize, usize)>, usize, usize) {
    let startxref = find(bytes, b"startxref\n") + "startxref\n".len();
    let xref_offset =
        read_u32_ascii(&bytes[startxref..find(&bytes[startxref..], b"\n") + startxref]);

    let table = &bytes[xref_offset..];
    assert!(table.starts_with(b"xref\n"), "xref must start at startxref");
    let header_end = find(table, b"\n") + 1; // "xref"
    let count_line_end = find(&table[header_end..], b"\n") + header_end;
    let count_text = String::from_utf8_lossy(&table[header_end..count_line_end]);
    let mut parts = count_text.split_whitespace();
    let first: usize = parts.next().unwrap().parse().unwrap();
    let total: usize = parts.next().unwrap().parse().unwrap();
    assert_eq!(first, 0);

    let mut entries = Vec::with_capacity(total);
    let mut cursor = count_line_end + 1;
    for _ in 0..total {
        let end = find(&table[cursor..], b"\n") + cursor;
        let line = &table[cursor..end];
        let text = String::from_utf8_lossy(line);
        let offset: usize = text[0..10].parse().expect("xref offset");
        let generation: usize = text[11..16].parse().expect("xref generation");
        let kind = line[17];
        entries.push((offset, generation));
        assert!(
            kind == b'n' || kind == b'f',
            "invalid xref entry kind {kind}"
        );
        cursor = end + 1;
    }
    // entries[0] is the free entry.
    let trailer_offset = xref_offset + cursor - 1;
    let trailer_end = find(&bytes[trailer_offset..], b"startxref") + trailer_offset;
    let trailer = String::from_utf8_lossy(&bytes[trailer_offset..trailer_end]);
    assert!(trailer.contains("/Size"), "trailer must have /Size");
    assert!(
        trailer.contains("/Root 1 0 R"),
        "trailer must point at catalog"
    );
    let size_text = trailer
        .split("/Size ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    let size: usize = size_text.parse().unwrap();
    assert_eq!(size, total);
    (entries, xref_offset, size)
}

fn assert_pdf_skeleton(bytes: &[u8]) -> (Vec<(usize, usize)>, usize) {
    assert!(bytes.starts_with(b"%PDF-1.4\n"), "PDF 1.4 header");
    assert!(bytes.ends_with(b"%%EOF\n"), "PDF EOF marker");
    assert_eq!(count(bytes, b"/Type /Catalog"), 1);
    assert_eq!(count(bytes, b"/Type /Pages"), 1);
    // "/Type /Pages" contains "/Type /Page", so pin the page object precisely.
    assert_eq!(count(bytes, b"/Type /Page /Parent"), 1);
    assert_eq!(count(bytes, b"/Subtype /Image"), 1);
    assert_eq!(count(bytes, b" obj\n"), 5, "five indirect objects");
    let (entries, xref_offset, size) = parse_xref(bytes);
    assert_eq!(entries.len(), size);
    // The free entry is defined; every following entry points at its object.
    for number in 1..=5 {
        object_offset_for(bytes, number, &entries);
    }
    (entries, xref_offset)
}

/// Decoded content stream (object 4) and image stream (object 5).
fn streams(bytes: &[u8], xref: &[(usize, usize)]) -> (String, Vec<u8>) {
    let content_body = object_body(bytes, 4, xref);
    let length_start = find(content_body, b"/Length ") + b"/Length ".len();
    let length_end = find(&content_body[length_start..], b" ") + length_start;
    let length: usize = String::from_utf8_lossy(&content_body[length_start..length_end])
        .parse()
        .expect("content length");
    let content = &content_body
        [find(content_body, b"stream\n") + 7..find(content_body, b"stream\n") + 7 + length];
    let content = String::from_utf8(content.to_vec()).expect("UTF-8 content stream");

    let image_body = object_body(bytes, 5, xref);
    let length_start = find(image_body, b"/Length ") + b"/Length ".len();
    let length_end = find(&image_body[length_start..], b" >>") + length_start;
    let length: usize = String::from_utf8_lossy(&image_body[length_start..length_end])
        .parse()
        .expect("image stream length");
    let stream_start = find(image_body, b"stream\n") + 7;
    let mut decoder = ZlibDecoder::new(&image_body[stream_start..stream_start + length]);
    let mut decoded = Vec::new();
    decoder
        .read_to_end(&mut decoded)
        .expect("inflate image stream");
    assert_eq!(decoded.len(), length_expected_decompressed(image_body));
    (content, decoded)
}

fn length_expected_decompressed(image_body: &[u8]) -> usize {
    let dict = String::from_utf8_lossy(image_body);
    let width: usize = dict
        .split("/Width ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let height: usize = dict
        .split("/Height ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    width * height * 3
}

/// Independent `flatten_over_white`: composite source-over on opaque white.
fn reference_flatten_over_white(surface: &Surface) -> Vec<u8> {
    let mut out = Vec::with_capacity(surface.pixels().len() * 3);
    for pixel in surface.pixels() {
        let flattened = blend_over(Rgba8::WHITE, *pixel, BlendMode::Normal, 1.0);
        out.push(flattened.r);
        out.push(flattened.g);
        out.push(flattened.b);
    }
    out
}

fn media_box(bytes: &[u8], xref: &[(usize, usize)]) -> (f32, f32) {
    let page = String::from_utf8_lossy(object_body(bytes, 3, xref)).to_string();
    let inside = page.split("/MediaBox [").nth(1).unwrap();
    let inside = inside.split(']').next().unwrap();
    let mut numbers = inside.split_whitespace();
    let x0: f32 = numbers.next().unwrap().parse().unwrap();
    let y0: f32 = numbers.next().unwrap().parse().unwrap();
    assert_eq!((x0, y0), (0.0, 0.0), "media box origin");
    let width: f32 = numbers.next().unwrap().parse().unwrap();
    let height: f32 = numbers.next().unwrap().parse().unwrap();
    (width, height)
}

/// Independent layout formula for A4/Letter: fit + center inside page-margin.
fn expected_layout(
    page_width: f32,
    page_height: f32,
    image_width: u32,
    image_height: u32,
    margin: f32,
) -> (f32, f32, f32, f32) {
    let available_width = page_width - 2.0 * margin;
    let available_height = page_height - 2.0 * margin;
    let scale = (available_width / image_width as f32).min(available_height / image_height as f32);
    let width = image_width as f32 * scale;
    let height = image_height as f32 * scale;
    (
        width,
        height,
        (page_width - width) / 2.0,
        (page_height - height) / 2.0,
    )
}

fn expected_content(width: f32, height: f32, x: f32, y: f32) -> String {
    format!(
        "q\n{} 0 0 {} {} {} cm\n/Im0 Do\nQ\n",
        format_pt(width),
        format_pt(height),
        format_pt(x),
        format_pt(y)
    )
}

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

fn downcast_io_error(error: anyhow::Error) -> IoError {
    error
        .downcast::<IoError>()
        .unwrap_or_else(|other| panic!("expected IoError, got: {other:?}"))
}

// ---------------------------------------------------------------------------
// Container structure
// ---------------------------------------------------------------------------

#[test]
fn pdf_structure_header_objects_xref_and_trailer_are_valid() {
    let dir = TempDir::new("pdf-structure");
    let path = dir.file("structure.pdf");
    save_pdf(
        &Document::from_surface(pattern_surface(5, 4, 3), "structure"),
        &path,
        PdfOptions::default(),
    )
    .expect("save pdf");
    let bytes = fs::read(&path).expect("read pdf");
    let (xref, xref_offset) = assert_pdf_skeleton(&bytes);

    // xref offset and startxref agree; the table is the last object before the
    // trailer.
    let startxref = find(&bytes, b"startxref\n") + "startxref\n".len();
    let declared = read_u32_ascii(&bytes[startxref..find(&bytes[startxref..], b"\n") + startxref]);
    assert_eq!(declared, xref_offset);
    assert_eq!(&bytes[xref_offset..xref_offset + 4], b"xref");

    // Five objects with the documented roles; offsets are strictly increasing.
    let mut previous = 0usize;
    for number in 1..=5 {
        let offset = object_offset_for(&bytes, number, &xref);
        assert!(offset > previous, "objects in increasing byte order");
        assert!(offset < xref_offset, "object {number} before xref");
        previous = offset;
    }
    assert!(String::from_utf8_lossy(object_body(&bytes, 1, &xref)).contains("/Type /Catalog"));
    assert!(String::from_utf8_lossy(object_body(&bytes, 2, &xref)).contains("/Type /Pages"));
    assert!(String::from_utf8_lossy(object_body(&bytes, 3, &xref)).contains("/Type /Page"));
    assert!(String::from_utf8_lossy(object_body(&bytes, 5, &xref)).contains("/Subtype /Image"));
}

#[test]
fn pdf_page_sizes_a4_letter_and_image_size() {
    let dir = TempDir::new("pdf-pages");
    for (page, expected) in [
        (PdfPageSize::A4, A4),
        (PdfPageSize::Letter, LETTER),
        (PdfPageSize::ImageSize, (300.0, 200.0)),
    ] {
        let path = dir.file(&format!("page-{page:?}.pdf"));
        let doc = Document::from_surface(pattern_surface(300, 200, 1), "page");
        save_pdf(
            &doc,
            &path,
            PdfOptions {
                page,
                margin_pt: 18.0,
            },
        )
        .expect("save pdf");
        let bytes = fs::read(&path).expect("read pdf");
        let (xref, _) = assert_pdf_skeleton(&bytes);
        let (width, height) = media_box(&bytes, &xref);
        assert!(
            (width - expected.0).abs() < 0.001 && (height - expected.1).abs() < 0.001,
            "{page:?}: media box {width}x{height} != {expected:?}"
        );
        // ImageSize ignores the margin: 1 px = 1 pt at the origin.
        let (content, _) = streams(&bytes, &xref);
        if page == PdfPageSize::ImageSize {
            assert_eq!(content, expected_content(300.0, 200.0, 0.0, 0.0));
        } else {
            let (w, h, x, y) = expected_layout(expected.0, expected.1, 300, 200, 18.0);
            assert_eq!(content, expected_content(w, h, x, y), "{page:?}");
        }
    }
}

#[test]
fn pdf_placement_matches_the_independent_fit_and_center_layout() {
    let dir = TempDir::new("pdf-layout");
    let cases = [
        (PdfPageSize::A4, 4u32, 2u32, 18.0f32),
        (PdfPageSize::A4, 1000, 2000, 18.0),
        (PdfPageSize::A4, 50, 60, 0.0),
        (PdfPageSize::Letter, 400, 100, 36.0),
        (PdfPageSize::A4, 1, 1, 18.0),
    ];
    for (page, image_width, image_height, margin) in cases {
        let path = dir.file(&format!("layout-{page:?}-{image_width}x{image_height}.pdf"));
        let doc = Document::from_surface(pattern_surface(image_width, image_height, 2), "layout");
        let page_size = match page {
            PdfPageSize::A4 => A4,
            PdfPageSize::Letter => LETTER,
            PdfPageSize::ImageSize => (image_width as f32, image_height as f32),
        };
        save_pdf(
            &doc,
            &path,
            PdfOptions {
                page,
                margin_pt: margin,
            },
        )
        .expect("save pdf");
        let bytes = fs::read(&path).expect("read pdf");
        let (xref, _) = assert_pdf_skeleton(&bytes);
        let (content, _) = streams(&bytes, &xref);
        let (w, h, x, y) =
            expected_layout(page_size.0, page_size.1, image_width, image_height, margin);
        assert_eq!(
            content,
            expected_content(w, h, x, y),
            "{page:?} {image_width}x{image_height} margin {margin}"
        );
    }
}

// ---------------------------------------------------------------------------
// Image payload
// ---------------------------------------------------------------------------

#[test]
fn pdf_image_stream_flates_to_the_composite_over_white() {
    let dir = TempDir::new("pdf-image");
    let path = dir.file("image.pdf");
    let mut doc = Document::new(6, 5);
    doc.active_layer_mut().surface = pattern_surface(6, 5, 4);
    let top = doc.add_layer("top");
    // Semi-transparent overlay so the flattening over white is observable.
    doc.layers_mut()[top].surface = Surface::new(6, 5, Rgba8::new(200, 100, 50, 128));
    save_pdf(&doc, &path, PdfOptions::default()).expect("save pdf");

    let bytes = fs::read(&path).expect("read pdf");
    let (xref, _) = assert_pdf_skeleton(&bytes);
    let (_, decoded) = streams(&bytes, &xref);
    let expected = reference_flatten_over_white(&doc.composite());
    assert_eq!(decoded.len(), 6 * 5 * 3);
    assert_eq!(
        decoded, expected,
        "FlateDecode payload must be composite over white"
    );
    // Image dictionary.
    let image_body = String::from_utf8_lossy(object_body(&bytes, 5, &xref)).to_string();
    for expected in [
        "/Type /XObject",
        "/Subtype /Image",
        "/Width 6",
        "/Height 5",
        "/ColorSpace /DeviceRGB",
        "/BitsPerComponent 8",
        "/Filter /FlateDecode",
    ] {
        assert!(
            image_body.contains(expected),
            "image dict missing {expected}"
        );
    }
}

#[test]
fn pdf_transparent_pixels_flatten_to_white() {
    let dir = TempDir::new("pdf-alpha");
    let path = dir.file("alpha.pdf");
    let mut surface = Surface::transparent(3, 2);
    surface.set(Point::new(0, 0), Rgba8::new(200, 100, 50, 0));
    surface.set(Point::new(1, 0), Rgba8::new(0, 0, 0, 255));
    surface.set(Point::new(2, 0), Rgba8::new(255, 0, 0, 128));
    let doc = Document::from_surface(surface, "alpha");
    save_pdf(&doc, &path, PdfOptions::default()).expect("save pdf");
    let bytes = fs::read(&path).expect("read pdf");
    let (xref, _) = assert_pdf_skeleton(&bytes);
    let (_, decoded) = streams(&bytes, &xref);
    assert_eq!(&decoded[0..3], &[255, 255, 255], "alpha 0 -> white");
    assert_eq!(&decoded[3..6], &[0, 0, 0], "opaque black stays black");
    // Red at 50% over white -> about (255, 128, 128).
    let expected = reference_flatten_over_white(&doc.composite());
    assert_eq!(decoded, expected);
}

#[test]
fn pdf_1x1_image_and_image_size_page() {
    let dir = TempDir::new("pdf-1x1");
    let path = dir.file("one.pdf");
    let doc = Document::from_surface(Surface::new(1, 1, Rgba8::new(10, 20, 30, 128)), "one");
    save_pdf(
        &doc,
        &path,
        PdfOptions {
            page: PdfPageSize::ImageSize,
            margin_pt: 50.0,
        },
    )
    .expect("save pdf");
    let bytes = fs::read(&path).expect("read pdf");
    let (xref, _) = assert_pdf_skeleton(&bytes);
    assert_eq!(media_box(&bytes, &xref), (1.0, 1.0));
    let (content, decoded) = streams(&bytes, &xref);
    assert_eq!(content, expected_content(1.0, 1.0, 0.0, 0.0));
    // 10/20/30 at alpha 128 over white.
    let expected = reference_flatten_over_white(&doc.composite());
    assert_eq!(decoded, expected);
}

// ---------------------------------------------------------------------------
// Atomic write / determinism / errors
// ---------------------------------------------------------------------------

#[test]
fn pdf_export_is_atomic_deterministic_and_overwrites() {
    let dir = TempDir::new("pdf-atomic");
    let path = dir.file("overwrite.pdf");
    fs::write(&path, b"old garbage").expect("write garbage");
    let doc = Document::from_surface(pattern_surface(4, 3, 7), "atomic");
    save_pdf(&doc, &path, PdfOptions::default()).expect("first save");
    let first = fs::read(&path).expect("read first");
    assert_pdf_skeleton(&first);
    // Deterministic bytes for identical input/options.
    save_pdf(&doc, &path, PdfOptions::default()).expect("second save");
    let second = fs::read(&path).expect("read second");
    assert_eq!(first, second, "PDF output must be deterministic");
    // Larger document fully replaces the file (no trailing old bytes).
    let bigger = Document::from_surface(pattern_surface(9, 7, 8), "bigger");
    save_pdf(&bigger, &path, PdfOptions::default()).expect("bigger save");
    let bytes = fs::read(&path).expect("read bigger");
    assert!(bytes.starts_with(b"%PDF-1.4\n"));
    assert!(bytes.ends_with(b"%%EOF\n"));
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries.len(), 1, "no temp leftovers: {entries:?}");
}

#[test]
fn pdf_invalid_options_are_structured_errors() {
    let dir = TempDir::new("pdf-options");
    let doc = Document::from_surface(pattern_surface(4, 4, 1), "options");
    let path = dir.file("bad.pdf");
    for margin in [f32::NAN, f32::INFINITY, -1.0] {
        let error = save_pdf(
            &doc,
            &path,
            PdfOptions {
                page: PdfPageSize::A4,
                margin_pt: margin,
            },
        )
        .expect_err("invalid margin");
        assert!(
            matches!(downcast_io_error(error), IoError::InvalidPdfOptions { .. }),
            "margin {margin}"
        );
        assert!(!path.exists());
    }
    // A margin that leaves no content area is invalid too.
    let error = save_pdf(
        &doc,
        &path,
        PdfOptions {
            page: PdfPageSize::A4,
            margin_pt: 400.0,
        },
    )
    .expect_err("margin too large");
    assert!(matches!(
        downcast_io_error(error),
        IoError::InvalidPdfOptions { .. }
    ));
}

#[test]
fn pdf_page_and_dimension_limits_are_enforced() {
    let dir = TempDir::new("pdf-limits");
    let doc = Document::from_surface(pattern_surface(4, 4, 1), "limits");
    assert_eq!(MAX_PDF_PAGE_POINTS, 14_400.0);
    // ImageSize page bigger than the PDF user-space limit (but still a valid
    // raster dimension): 14,500 px > 14,400 pt.
    let wide = Document::from_surface(
        Surface::new(MAX_PDF_PAGE_POINTS as u32 + 100, 1, Rgba8::WHITE),
        "wide",
    );
    assert!(wide.width() <= MAX_IMAGE_DIMENSION);
    let error = save_pdf(
        &wide,
        &dir.file("wide.pdf"),
        PdfOptions {
            page: PdfPageSize::ImageSize,
            margin_pt: 0.0,
        },
    )
    .expect_err("page too large");
    assert!(matches!(
        downcast_io_error(error),
        IoError::PdfPageTooLarge { .. }
    ));

    // Zero-sized documents are rejected by the shared dimension validation.
    let empty = Document::from_surface(Surface::transparent(0, 0), "empty");
    let error = save_pdf(&empty, &dir.file("empty.pdf"), PdfOptions::default())
        .expect_err("zero dimensions");
    assert!(matches!(
        downcast_io_error(error),
        IoError::InvalidDimensions { .. }
    ));
    let _ = doc;
}

#[test]
fn pdf_write_errors_are_structured() {
    let dir = TempDir::new("pdf-write");
    let doc = Document::from_surface(pattern_surface(2, 2, 1), "write");
    let path = dir.path().join("no-such-dir").join("out.pdf");
    let error = save_pdf(&doc, &path, PdfOptions::default()).expect_err("missing parent dir");
    assert!(matches!(
        downcast_io_error(error),
        IoError::WriteFile { .. }
    ));
    assert!(!path.exists());
    // The writer is independent of the file extension.
    let weird = dir.file("export.dat");
    save_pdf(&doc, &weird, PdfOptions::default()).expect("save without .pdf extension");
    assert!(fs::read(&weird).expect("read").starts_with(b"%PDF-1.4\n"));
}

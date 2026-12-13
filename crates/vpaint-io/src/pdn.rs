//! Single-layer **Paint.NET 3 (`.pdn`)** import.
//!
//! A PDN3 container consists of:
//!
//! ```text
//! 4 bytes   magic "PDN3"
//! 3 bytes   XML length, little endian (u24)
//! N bytes   XML header, e.g.
//!           <pdnImage width="800" height="600" layers="1" savedWithVersion="3.36.7.0" />
//! rest      gzip-compressed BGRA8 pixel data, one or more concatenated gzip streams
//! ```
//!
//! PDN stores layer pixels as **BGRA**; this importer concatenates the
//! decompressed bytes until `width * height * 4` are available and converts them
//! to the editor's RGBA8 layout. Paint.NET's `BinaryFormatter` layer metadata is
//! not parsed, so only **single-layer** files are supported: a `layers` attribute
//! greater than 1 is rejected with [`IoError::PdnLayeredUnsupported`] instead of
//! silently dropping layers.
//!
//! Safety: the file size, XML size, dimensions and decoded byte count are all
//! bounded; decompression is capped at the expected pixel buffer size, so a
//! gzip bomb cannot allocate more than `width * height * 4` bytes. Gzip CRC and
//! EOF errors surface as [`IoError::PdnPixels`].

use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use vpaint_core::{Document, Rgba8, Surface};

use crate::error::IoError;
use crate::image_io::document_name;
use crate::limits::{MAX_PROJECT_FILE_BYTES, validate_dimensions};

const PDN_MAGIC: [u8; 4] = *b"PDN3";
/// Gzip stream header bytes (`ID1`, `ID2`, `CM = deflate`).
const GZIP_MAGIC: [u8; 3] = [0x1f, 0x8b, 0x08];
/// Upper bound for the embedded XML header (1 MiB); real headers are tiny.
const MAX_XML_BYTES: u32 = 1024 * 1024;
/// Size of the fixed PDN3 file header: magic + u24 XML length.
const FILE_HEADER_BYTES: usize = 7;

/// Whether `path` is a `.pdn` file (extension match, case-insensitive).
pub(crate) fn is_pdn_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdn"))
}

/// Load a single-layer Paint.NET 3 (`.pdn`) image.
///
/// Multi-layer containers are rejected with [`IoError::PdnLayeredUnsupported`]
/// because their layer metadata is not parsed.
pub fn load_pdn(path: &Path) -> anyhow::Result<Document> {
    let data = read_pdn_file(path)?;
    let header = parse_header(&data)?;
    if header.layers == 0 {
        return Err(pdn_format("layers attribute must be at least 1").into());
    }
    if header.layers > 1 {
        return Err(IoError::PdnLayeredUnsupported {
            layers: header.layers,
        }
        .into());
    }
    validate_dimensions(header.width, header.height)?;

    let expected = expected_pixel_bytes(header.width, header.height)?;
    let pixels = decode_pixels(&data[header.payload_offset..], expected)?;

    // PDN stores straight-alpha BGRA; the editor uses RGBA.
    let rgba = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| Rgba8::new(pixel[2], pixel[1], pixel[0], pixel[3]))
        .collect::<Vec<_>>();
    let surface = Surface::from_pixels(header.width, header.height, rgba).ok_or(
        IoError::InvalidDocument {
            reason: "PDN pixel buffer does not match its dimensions",
        },
    )?;
    Ok(Document::from_surface(surface, document_name(path)))
}

fn read_pdn_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.len() > MAX_PROJECT_FILE_BYTES {
        return Err(IoError::PdnTooLarge {
            path: path.to_path_buf(),
            bytes: metadata.len(),
            max: MAX_PROJECT_FILE_BYTES,
        }
        .into());
    }
    let data = fs::read(path).map_err(|source| IoError::ReadFile {
        path: path.to_path_buf(),
        source,
    })?;
    if data.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(IoError::PdnTooLarge {
            path: path.to_path_buf(),
            bytes: data.len() as u64,
            max: MAX_PROJECT_FILE_BYTES,
        }
        .into());
    }
    Ok(data)
}

#[derive(Clone, Copy, Debug)]
struct PdnHeader {
    width: u32,
    height: u32,
    layers: u32,
    payload_offset: usize,
}

fn parse_header(data: &[u8]) -> Result<PdnHeader, IoError> {
    if data.len() < FILE_HEADER_BYTES {
        return Err(pdn_format(format!(
            "file is only {} bytes, a PDN3 header needs at least {FILE_HEADER_BYTES}",
            data.len()
        )));
    }
    if data[..4] != PDN_MAGIC {
        return Err(pdn_format("missing PDN3 magic bytes"));
    }
    let xml_length = u32::from(data[4]) | (u32::from(data[5]) << 8) | (u32::from(data[6]) << 16);
    if xml_length == 0 {
        return Err(pdn_format("XML header length is zero"));
    }
    if xml_length > MAX_XML_BYTES {
        return Err(pdn_format(format!(
            "XML header length {xml_length} exceeds the {MAX_XML_BYTES} byte limit"
        )));
    }
    let xml_end = FILE_HEADER_BYTES
        .checked_add(xml_length as usize)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| {
            pdn_format(format!(
                "XML header length {xml_length} exceeds the file size {}",
                data.len()
            ))
        })?;
    let xml = std::str::from_utf8(&data[FILE_HEADER_BYTES..xml_end])
        .map_err(|error| pdn_format(format!("XML header is not UTF-8: {error}")))?;

    let width = xml_attribute_u32(xml, "width")?;
    let height = xml_attribute_u32(xml, "height")?;
    let layers = xml_attribute_u32(xml, "layers")?;
    Ok(PdnHeader {
        width,
        height,
        layers,
        payload_offset: xml_end,
    })
}

/// Parse one unsigned integer attribute from the `<pdnImage>` root element.
fn xml_attribute_u32(xml: &str, name: &str) -> Result<u32, IoError> {
    let tag_start = xml
        .find("<pdnImage")
        .ok_or_else(|| pdn_format("missing <pdnImage> root element"))?;
    let after_name = &xml[tag_start + "<pdnImage".len()..];
    // Reject similarly named elements such as `<pdnImageX>`.
    let separator = after_name
        .chars()
        .next()
        .ok_or_else(|| pdn_format("unterminated <pdnImage> element"))?;
    if !(separator.is_ascii_whitespace() || separator == '>' || separator == '/') {
        return Err(pdn_format("missing <pdnImage> root element"));
    }
    let tag_end = after_name
        .find('>')
        .ok_or_else(|| pdn_format("unterminated <pdnImage> element"))?;
    let attributes = &after_name[..tag_end];

    for token in attributes.split_whitespace() {
        let token = token.trim_end_matches('/');
        if let Some(value) = token
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('='))
        {
            let value = value.trim_matches('"').trim_matches('\'').trim();
            if value.is_empty() {
                return Err(pdn_format(format!("attribute `{name}` has no value")));
            }
            return value.parse::<u32>().map_err(|error| {
                pdn_format(format!("attribute `{name}` is not a valid u32: {error}"))
            });
        }
    }
    Err(pdn_format(format!(
        "missing `{name}` attribute on <pdnImage>"
    )))
}

fn expected_pixel_bytes(width: u32, height: u32) -> Result<usize, IoError> {
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| pdn_format("width * height overflows the pixel buffer size"))?;
    usize::try_from(bytes).map_err(|_| {
        pdn_format(format!(
            "pixel buffer of {bytes} bytes does not fit into this platform's memory"
        ))
    })
}

/// Concatenate decompressed gzip chunks until `expected` BGRA bytes are available.
fn decode_pixels(payload: &[u8], expected: usize) -> Result<Vec<u8>, IoError> {
    let mut pixels: Vec<u8> = Vec::with_capacity(expected);
    let mut search_from = 0usize;
    let mut first_error: Option<IoError> = None;

    while pixels.len() < expected && search_from + GZIP_MAGIC.len() <= payload.len() {
        let Some(relative) = find_gzip_magic(&payload[search_from..]) else {
            break;
        };
        let chunk_offset = search_from + relative;
        let remaining = expected - pixels.len();

        let mut decoder = GzDecoder::new(&payload[chunk_offset..]);
        // `remaining + 1` lets us detect over-long chunks while never allocating
        // more than the expected pixel buffer (gzip-bomb safe).
        let mut chunk = Vec::new();
        let read_limit = u64::try_from(remaining)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        match decoder.by_ref().take(read_limit).read_to_end(&mut chunk) {
            Ok(_) => {
                if chunk.len() > remaining {
                    chunk.truncate(remaining);
                }
                pixels.extend_from_slice(&chunk);
                search_from = chunk_offset + GZIP_MAGIC.len();
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(IoError::PdnPixels {
                        detail: format!("gzip chunk at byte {chunk_offset}: {error}"),
                    });
                }
                // The magic bytes may be a false positive inside compressed data;
                // keep scanning for the next candidate.
                search_from = chunk_offset + GZIP_MAGIC.len();
            }
        }
    }

    if pixels.len() < expected {
        return Err(first_error.unwrap_or(IoError::PdnPixels {
            detail: format!(
                "decompressed pixel data is incomplete: got {} of {expected} bytes",
                pixels.len()
            ),
        }));
    }
    Ok(pixels)
}

fn find_gzip_magic(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(GZIP_MAGIC.len())
        .position(|w| w == GZIP_MAGIC)
}

fn pdn_format(detail: impl Into<String>) -> IoError {
    IoError::PdnFormat {
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;
    use crate::MAX_IMAGE_DIMENSION;
    use crate::testutil::{SAMPLE_COLORS, TestDir};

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

    fn pdn_bytes(xml: &str, chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&PDN_MAGIC);
        let length = xml.len() as u32;
        out.extend_from_slice(&length.to_le_bytes()[..3]);
        out.extend_from_slice(xml.as_bytes());
        for chunk in chunks {
            out.extend_from_slice(chunk);
        }
        out
    }

    fn bgra_pixels(colors: &[[u8; 4]]) -> Vec<u8> {
        colors
            .iter()
            .flat_map(|color| [color[2], color[1], color[0], color[3]])
            .collect()
    }

    fn sample_bgra() -> Vec<u8> {
        bgra_pixels(&SAMPLE_COLORS)
    }

    fn write(dir: &TestDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.file(name);
        fs::write(&path, bytes).expect("write pdn");
        path
    }

    fn io_error(error: anyhow::Error) -> IoError {
        match error.downcast::<IoError>() {
            Ok(io) => io,
            Err(other) => panic!("expected IoError, got: {other:?}"),
        }
    }

    fn assert_sample_surface(doc: &Document) {
        assert_eq!((doc.width(), doc.height()), (4, 3));
        let pixels = doc.layers()[0].surface.pixels();
        assert_eq!(pixels.len(), SAMPLE_COLORS.len());
        for (index, (actual, expected)) in pixels.iter().zip(SAMPLE_COLORS).enumerate() {
            assert_eq!(
                actual.to_array(),
                expected,
                "pixel {index} (BGRA must be swapped to RGBA)"
            );
        }
    }

    // ------------------------------------------------------------- success

    #[test]
    fn single_chunk_bgra_is_converted_to_rgba() {
        let dir = TestDir::new("pdn-single");
        let path = write(
            &dir,
            "image.pdn",
            &pdn_bytes(&xml(4, 3, 1), &[gzip(&sample_bgra())]),
        );

        let doc = load_pdn(&path).expect("load one-chunk PDN");
        assert_eq!(doc.name, "image");
        assert_sample_surface(&doc);
    }

    #[test]
    fn multiple_gzip_chunks_are_concatenated() {
        let dir = TestDir::new("pdn-multi");
        let raw = sample_bgra();
        // Split at intentionally odd byte boundaries (not pixel aligned).
        let chunks = vec![
            gzip(&raw[..5]),
            gzip(&raw[5..17]),
            gzip(&raw[17..raw.len() - 3]),
            gzip(&raw[raw.len() - 3..]),
        ];
        let path = write(&dir, "multi.pdn", &pdn_bytes(&xml(4, 3, 1), &chunks));

        let doc = load_pdn(&path).expect("load multi-chunk PDN");
        assert_sample_surface(&doc);
    }

    #[test]
    fn alpha_channel_is_preserved() {
        let dir = TestDir::new("pdn-alpha");
        let colors = [
            [255u8, 0, 0, 0],
            [0, 255, 0, 128],
            [0, 0, 255, 255],
            [12, 34, 56, 78],
        ];
        let path = write(
            &dir,
            "alpha.pdn",
            &pdn_bytes(&xml(2, 2, 1), &[gzip(&bgra_pixels(&colors))]),
        );

        let doc = load_pdn(&path).expect("load PDN");
        let pixels = doc.layers()[0].surface.pixels();
        for (index, expected) in colors.iter().enumerate() {
            assert_eq!(pixels[index].to_array(), *expected, "pixel {index}");
        }
    }

    #[test]
    fn leading_junk_before_the_first_chunk_is_skipped() {
        let dir = TestDir::new("pdn-junk");
        let mut payload = b"PDN-extra-bytes".to_vec();
        payload.extend_from_slice(&gzip(&sample_bgra()));
        let path = write(&dir, "junk.pdn", &pdn_bytes(&xml(4, 3, 1), &[payload]));

        let doc = load_pdn(&path).expect("scanner finds the chunk");
        assert_sample_surface(&doc);
    }

    #[test]
    fn extra_pixel_data_is_truncated_to_the_surface_size() {
        let dir = TestDir::new("pdn-extra");
        let mut raw = sample_bgra();
        raw.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let path = write(&dir, "extra.pdn", &pdn_bytes(&xml(4, 3, 1), &[gzip(&raw)]));

        let doc = load_pdn(&path).expect("extra bytes are ignored");
        assert_sample_surface(&doc);
    }

    #[test]
    fn load_image_routes_pdn_by_extension() {
        let dir = TestDir::new("pdn-routing");
        let path = write(
            &dir,
            "routed.pdn",
            &pdn_bytes(&xml(4, 3, 1), &[gzip(&sample_bgra())]),
        );

        let doc = crate::load_image(&path).expect("load_image routes .pdn");
        assert_eq!(doc.name, "routed");
        assert_sample_surface(&doc);
    }

    #[test]
    fn save_image_rejects_pdn_export() {
        let dir = TestDir::new("pdn-export");
        let path = dir.file("out.pdn");
        let doc = Document::new(2, 2);
        let error =
            io_error(crate::save_image(&doc, &path).expect_err("PDN export is unsupported"));
        assert!(
            matches!(error, IoError::UnsupportedExtension { .. }),
            "unexpected error: {error:?}"
        );
        assert!(!path.exists(), "no file may be created on error");
    }

    // ------------------------------------------------------------- rejection

    #[test]
    fn multi_layer_pdn_is_rejected() {
        let dir = TestDir::new("pdn-layers");
        let path = write(
            &dir,
            "layers.pdn",
            &pdn_bytes(&xml(4, 3, 2), &[gzip(&sample_bgra())]),
        );
        let error = io_error(load_pdn(&path).expect_err("multi-layer must be rejected"));
        match error {
            IoError::PdnLayeredUnsupported { layers } => assert_eq!(layers, 2),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn bad_magic_is_rejected() {
        let dir = TestDir::new("pdn-magic");
        let mut bytes = pdn_bytes(&xml(4, 3, 1), &[gzip(&sample_bgra())]);
        bytes[..4].copy_from_slice(b"PDN2");
        let path = write(&dir, "magic.pdn", &bytes);
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("bad magic")),
            IoError::PdnFormat { .. }
        ));
    }

    #[test]
    fn bad_xml_is_rejected() {
        let dir = TestDir::new("pdn-xml");

        // Invalid UTF-8 inside the XML header.
        let mut bytes = pdn_bytes(&xml(4, 3, 1), &[gzip(&sample_bgra())]);
        let xml_start = FILE_HEADER_BYTES;
        bytes[xml_start] = 0xff;
        let path = write(&dir, "utf8.pdn", &bytes);
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("invalid utf8")),
            IoError::PdnFormat { .. }
        ));

        for (name, header) in [
            (
                "missing-width.pdn",
                "<pdnImage height=\"3\" layers=\"1\" />",
            ),
            (
                "missing-layers.pdn",
                "<pdnImage width=\"4\" height=\"3\" />",
            ),
            (
                "bad-number.pdn",
                "<pdnImage width=\"four\" height=\"3\" layers=\"1\" />",
            ),
            (
                "zero-layers.pdn",
                "<pdnImage width=\"4\" height=\"3\" layers=\"0\" />",
            ),
            (
                "no-root.pdn",
                "<pdnImageX width=\"4\" height=\"3\" layers=\"1\" />",
            ),
        ] {
            let path = write(&dir, name, &pdn_bytes(header, &[gzip(&sample_bgra())]));
            assert!(
                matches!(
                    io_error(load_pdn(&path).expect_err(name)),
                    IoError::PdnFormat { .. }
                ),
                "{name}: expected PdnFormat"
            );
        }
    }

    #[test]
    fn truncated_xml_length_is_rejected() {
        let dir = TestDir::new("pdn-xml-length");
        let mut bytes = b"PDN3".to_vec();
        // Claim a 1 MiB XML header in a ~10 byte file.
        bytes.extend_from_slice(&[0x00, 0x00, 0x10]);
        bytes.extend_from_slice(b"short");
        let path = write(&dir, "length.pdn", &bytes);
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("bad xml length")),
            IoError::PdnFormat { .. }
        ));
    }

    #[test]
    fn corrupt_gzip_is_rejected() {
        let dir = TestDir::new("pdn-gzip");
        let mut chunk = gzip(&sample_bgra());
        // Flip the gzip CRC32: the stream ends cleanly but the checksum is wrong.
        let crc_offset = chunk.len() - 8;
        chunk[crc_offset] ^= 0xff;
        let path = write(&dir, "crc.pdn", &pdn_bytes(&xml(4, 3, 1), &[chunk]));

        match io_error(load_pdn(&path).expect_err("corrupt gzip")) {
            IoError::PdnPixels { detail } => {
                assert!(
                    detail.to_lowercase().contains("crc")
                        || detail.to_lowercase().contains("checksum")
                        || detail.contains("gzip"),
                    "detail: {detail}"
                );
            }
            other => panic!("unexpected error: {other:?}"),
        }

        // Payload without any gzip magic at all.
        let path = write(
            &dir,
            "no-gzip.pdn",
            &pdn_bytes(&xml(4, 3, 1), &[b"plain bytes".to_vec()]),
        );
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("no gzip")),
            IoError::PdnPixels { .. }
        ));
    }

    #[test]
    fn incomplete_pixel_data_is_rejected() {
        let dir = TestDir::new("pdn-incomplete");
        // 4x3 needs 48 bytes, provide only 8.
        let path = write(
            &dir,
            "short.pdn",
            &pdn_bytes(&xml(4, 3, 1), &[gzip(&[0u8; 8])]),
        );
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("incomplete")),
            IoError::PdnPixels { .. }
        ));
    }

    #[test]
    fn dimension_limits_are_enforced_before_decompression() {
        let dir = TestDir::new("pdn-limits");

        // Both dimensions are valid but the RGBA budget is exceeded.
        let path = write(
            &dir,
            "budget.pdn",
            &pdn_bytes(&xml(16_384, 8_193, 1), &[gzip(&[0u8; 64])]),
        );
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("budget")),
            IoError::ByteBudgetExceeded { .. }
        ));

        // Dimension above the hard limit.
        let path = write(
            &dir,
            "wide.pdn",
            &pdn_bytes(&xml(MAX_IMAGE_DIMENSION + 1, 1, 1), &[gzip(&[0u8; 64])]),
        );
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("dimension")),
            IoError::DimensionTooLarge { .. }
        ));
    }

    #[test]
    fn oversized_file_is_rejected_without_reading_it() {
        let dir = TestDir::new("pdn-too-large");
        let path = dir.file("big.pdn");
        let file = fs::File::create(&path).expect("create");
        file.set_len(MAX_PROJECT_FILE_BYTES + 1).expect("set_len");
        drop(file);

        assert!(matches!(
            io_error(load_pdn(&path).expect_err("file too large")),
            IoError::PdnTooLarge { .. }
        ));
    }

    #[test]
    fn missing_and_truncated_files_are_rejected() {
        let dir = TestDir::new("pdn-missing");
        assert!(matches!(
            io_error(load_pdn(&dir.file("nope.pdn")).expect_err("missing")),
            IoError::ReadFile { .. }
        ));

        let path = write(&dir, "tiny.pdn", b"PDN");
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("truncated")),
            IoError::PdnFormat { .. }
        ));
    }
}

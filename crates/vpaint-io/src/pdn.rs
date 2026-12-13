//! **Paint.NET 3 (`.pdn`)** import, single- and multi-layer.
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
//! PDN stores layer pixels as **BGRA**, bottom layer first. This importer
//! decompresses `layers × width × height × 4` bytes, splits them into one surface
//! per layer, converts BGRA to the editor's RGBA8 layout and builds a
//! [`Document`] with [`MAX_PDN_LAYERS`] layers at most. Each layer is named
//! "Ebene 1"…"Ebene N", is visible, fully opaque and uses normal blending.
//!
//! Per-layer metadata (real names, visibility, opacity, blend modes, groups)
//! lives in Paint.NET's `BinaryFormatter` blobs, which are deliberately not
//! parsed for security reasons; the importer is therefore a documented
//! approximation of the original layer stack.
//!
//! Safety: the file size, XML size, layer count, dimensions and decoded byte
//! count are all bounded; decompression is capped at the expected pixel buffer
//! size, so a gzip bomb cannot allocate more than `layers × width × height × 4`
//! bytes and is rejected as a length mismatch. Gzip CRC and EOF errors surface as
//! [`IoError::PdnPixels`].

use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use vpaint_core::{Document, Layer, Rgba8, Surface};

use crate::error::IoError;
use crate::image_io::document_name;
use crate::limits::{MAX_PROJECT_FILE_BYTES, validate_document};

const PDN_MAGIC: [u8; 4] = *b"PDN3";
/// Gzip stream header bytes (`ID1`, `ID2`, `CM = deflate`).
const GZIP_MAGIC: [u8; 3] = [0x1f, 0x8b, 0x08];
/// Upper bound for the embedded XML header (1 MiB); real headers are tiny.
const MAX_XML_BYTES: u32 = 1024 * 1024;
/// Size of the fixed PDN3 file header: magic + u24 XML length.
const FILE_HEADER_BYTES: usize = 7;
/// Maximum number of layers imported from one PDN container.
pub const MAX_PDN_LAYERS: u32 = 64;

/// Whether `path` is a `.pdn` file (extension match, case-insensitive).
pub(crate) fn is_pdn_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdn"))
}

/// Import a Paint.NET 3 (`.pdn`) image with up to [`MAX_PDN_LAYERS`] layers.
///
/// Layer order follows the container (bottom layer first); per-layer metadata is
/// approximated (see the module documentation).
pub fn load_pdn(path: &Path) -> anyhow::Result<Document> {
    let data = read_pdn_file(path)?;
    let header = parse_header(&data)?;
    if header.layers == 0 {
        return Err(pdn_format("layers attribute must be at least 1").into());
    }
    if header.layers > MAX_PDN_LAYERS {
        return Err(IoError::PdnTooManyLayers {
            layers: header.layers,
            max: MAX_PDN_LAYERS,
        }
        .into());
    }
    // Per-surface limits plus the total budget over all layer surfaces.
    validate_document(header.width, header.height, header.layers as usize)?;

    let layer_bytes = expected_pixel_bytes(header.width, header.height)?;
    let expected = (header.layers as usize)
        .checked_mul(layer_bytes)
        .ok_or_else(|| pdn_format("layer pixel buffer size overflows the platform size"))?;
    let pixels = decode_pixels(&data[header.payload_offset..], expected)?;

    let mut layers = Vec::with_capacity(header.layers as usize);
    for index in 0..header.layers as usize {
        let start = index * layer_bytes;
        let layer_pixels = &pixels[start..start + layer_bytes];
        // PDN stores straight-alpha BGRA; the editor uses RGBA.
        let rgba = layer_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| Rgba8::new(pixel[2], pixel[1], pixel[0], pixel[3]))
            .collect::<Vec<_>>();
        let surface = Surface::from_pixels(header.width, header.height, rgba).ok_or(
            IoError::InvalidDocument {
                reason: "PDN layer pixel buffer does not match its dimensions",
            },
        )?;
        layers.push(Layer::new(
            index as u64 + 1,
            format!("Ebene {}", index + 1),
            surface,
        ));
    }

    let document = Document::from_layers(header.width, header.height, document_name(path), layers)
        .ok_or(IoError::InvalidDocument {
            reason: "PDN layers do not match the document size",
        })?;
    Ok(document)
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

/// Concatenate decompressed gzip chunks until exactly `expected` BGRA bytes are
/// available; more or fewer bytes are a length mismatch.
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
        // `remaining + 1` lets us detect over-long data while never allocating
        // more than the expected pixel buffer (gzip-bomb safe).
        let read_limit = u64::try_from(remaining)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        let mut chunk = Vec::new();
        let read_result = {
            let mut limited = decoder.by_ref().take(read_limit);
            limited.read_to_end(&mut chunk)
        };

        match read_result {
            Ok(_) => {
                if chunk.len() > remaining {
                    return Err(IoError::PdnLengthMismatch {
                        expected,
                        actual: pixels.len().saturating_add(chunk.len()),
                    });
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
        return Err(first_error.unwrap_or(IoError::PdnLengthMismatch {
            expected,
            actual: pixels.len(),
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

    /// A 12-color palette that is distinct per layer seed (BGRA input, RGBA
    /// expectation) so layer order can be verified.
    fn palette(seed: u8) -> Vec<[u8; 4]> {
        (0..SAMPLE_COLORS.len())
            .map(|index| {
                let base = SAMPLE_COLORS[index];
                [
                    base[0].wrapping_add(seed.wrapping_mul(17)),
                    base[1].wrapping_add(seed.wrapping_mul(31)),
                    base[2].wrapping_add(seed.wrapping_mul(7)),
                    if index % 4 == 0 { seed } else { base[3] },
                ]
            })
            .collect()
    }

    fn concat_layer_pixels(layers: &[Vec<[u8; 4]>]) -> Vec<u8> {
        let mut out = Vec::new();
        for layer in layers {
            out.extend_from_slice(&bgra_pixels(layer));
        }
        out
    }

    fn assert_layer_matches(doc: &Document, index: usize, expected: &[[u8; 4]]) {
        let layer = &doc.layers()[index];
        assert_eq!(layer.name, format!("Ebene {}", index + 1), "layer name");
        assert!(layer.visible, "layer {index} is visible");
        assert_eq!(layer.opacity, 1.0, "layer {index} opacity");
        assert_eq!(
            layer.blend_mode,
            vpaint_core::BlendMode::Normal,
            "layer {index} blend mode"
        );
        let pixels = layer.surface.pixels();
        assert_eq!(pixels.len(), expected.len(), "layer {index} pixel count");
        for (pixel_index, (actual, expected)) in pixels.iter().zip(expected).enumerate() {
            assert_eq!(
                actual.to_array(),
                *expected,
                "layer {index} pixel {pixel_index}"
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
        // Single-layer behaviour is unchanged apart from the documented naming.
        assert_eq!(doc.layers().len(), 1);
        assert_eq!(doc.layers()[0].name, "Ebene 1");
        assert!(doc.layers()[0].visible);
        assert_eq!(doc.layers()[0].opacity, 1.0);
        assert_eq!(doc.layers()[0].blend_mode, vpaint_core::BlendMode::Normal);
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
    fn extra_pixel_data_is_a_length_mismatch() {
        let dir = TestDir::new("pdn-extra");
        let mut raw = sample_bgra();
        raw.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let path = write(&dir, "extra.pdn", &pdn_bytes(&xml(4, 3, 1), &[gzip(&raw)]));

        match io_error(load_pdn(&path).expect_err("extra bytes")) {
            IoError::PdnLengthMismatch { expected, actual } => {
                assert_eq!(expected, 4 * 3 * 4);
                assert!(actual > expected, "actual {actual} vs expected {expected}");
            }
            other => panic!("unexpected error: {other:?}"),
        }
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

    // --------------------------------------------------------- multi-layer

    #[test]
    fn two_layer_pdn_is_split_in_container_order() {
        let dir = TestDir::new("pdn-two-layers");
        let layer1 = palette(1);
        let layer2 = palette(2);
        let payload = concat_layer_pixels(&[layer1.clone(), layer2.clone()]);
        let path = write(
            &dir,
            "two.pdn",
            &pdn_bytes(&xml(4, 3, 2), &[gzip(&payload)]),
        );

        let doc = load_pdn(&path).expect("load two-layer PDN");
        assert_eq!(doc.layers().len(), 2);
        assert_eq!(doc.total_layer_count(), 2);
        assert_layer_matches(&doc, 0, &layer1);
        assert_layer_matches(&doc, 1, &layer2);
    }

    #[test]
    fn three_layers_with_alpha_across_multiple_chunks() {
        let dir = TestDir::new("pdn-three-layers");
        let layer1 = palette(3);
        let layer2 = palette(4);
        let layer3 = palette(5);
        let raw = concat_layer_pixels(&[layer1.clone(), layer2.clone(), layer3.clone()]);
        // Split at arbitrary byte boundaries, including across layer borders.
        let chunks = vec![
            gzip(&raw[..11]),
            gzip(&raw[11..57]),
            gzip(&raw[57..raw.len() - 9]),
            gzip(&raw[raw.len() - 9..]),
        ];
        let path = write(&dir, "three.pdn", &pdn_bytes(&xml(4, 3, 3), &chunks));

        let doc = load_pdn(&path).expect("load three-layer PDN");
        assert_eq!(doc.layers().len(), 3);
        // Alpha varies per palette entry and must survive the BGRA→RGBA split.
        assert_layer_matches(&doc, 0, &layer1);
        assert_layer_matches(&doc, 1, &layer2);
        assert_layer_matches(&doc, 2, &layer3);
    }

    #[test]
    fn more_than_64_layers_is_rejected() {
        let dir = TestDir::new("pdn-layer-cap");
        for layers in [MAX_PDN_LAYERS + 1, 1_000] {
            let path = write(
                &dir,
                &format!("layers-{layers}.pdn"),
                &pdn_bytes(&xml(2, 2, layers), &[gzip(&[0u8; 16])]),
            );
            match io_error(load_pdn(&path).expect_err("layer cap")) {
                IoError::PdnTooManyLayers { layers: found, max } => {
                    assert_eq!(found, layers);
                    assert_eq!(max, MAX_PDN_LAYERS);
                }
                other => panic!("{layers} layers: unexpected error: {other:?}"),
            }
        }
    }

    #[test]
    fn zero_layers_is_rejected() {
        let dir = TestDir::new("pdn-zero-layers");
        let path = write(
            &dir,
            "zero.pdn",
            &pdn_bytes(&xml(2, 2, 0), &[gzip(&[0u8; 16])]),
        );
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("zero layers")),
            IoError::PdnFormat { .. }
        ));
    }

    #[test]
    fn layer_length_mismatch_is_rejected() {
        let dir = TestDir::new("pdn-length-mismatch");
        let raw = sample_bgra();

        // Two layers declared, only one layer of pixels supplied.
        let path = write(&dir, "short.pdn", &pdn_bytes(&xml(4, 3, 2), &[gzip(&raw)]));
        match io_error(load_pdn(&path).expect_err("short data")) {
            IoError::PdnLengthMismatch { expected, actual } => {
                assert_eq!(expected, 2 * 4 * 3 * 4);
                assert_eq!(actual, 4 * 3 * 4);
            }
            other => panic!("unexpected error: {other:?}"),
        }

        // Too much pixel data for the declared two layers.
        let mut long = raw.clone();
        long.extend_from_slice(&raw);
        long.extend_from_slice(&[0u8; 8]);
        let path = write(&dir, "long.pdn", &pdn_bytes(&xml(4, 3, 2), &[gzip(&long)]));
        match io_error(load_pdn(&path).expect_err("long data")) {
            IoError::PdnLengthMismatch { expected, actual } => {
                assert_eq!(expected, 2 * 4 * 3 * 4);
                assert!(actual > expected);
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn gzip_bomb_is_rejected_without_growing_the_buffer() {
        let dir = TestDir::new("pdn-bomb");
        // 4 MiB of zeroes for a 2x2 layer (16 bytes): must not be accepted.
        let bomb = vec![0xABu8; 4 * 1024 * 1024];
        let path = write(&dir, "bomb.pdn", &pdn_bytes(&xml(2, 2, 1), &[gzip(&bomb)]));
        match io_error(load_pdn(&path).expect_err("bomb")) {
            IoError::PdnLengthMismatch { expected, actual } => {
                assert_eq!(expected, 16);
                assert!(actual > expected);
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    // ------------------------------------------------------------- rejection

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

        // Payload without any gzip magic at all: no pixel bytes available.
        let path = write(
            &dir,
            "no-gzip.pdn",
            &pdn_bytes(&xml(4, 3, 1), &[b"plain bytes".to_vec()]),
        );
        match io_error(load_pdn(&path).expect_err("no gzip")) {
            IoError::PdnLengthMismatch { expected, actual } => {
                assert_eq!(expected, 4 * 3 * 4);
                assert_eq!(actual, 0);
            }
            other => panic!("unexpected error: {other:?}"),
        }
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
            IoError::PdnLengthMismatch { .. }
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

        // Per-layer limits are fine (256 MiB), but three layers exceed the
        // total decoded budget of 512 MiB.
        let path = write(
            &dir,
            "layer-budget.pdn",
            &pdn_bytes(&xml(16_384, 4_096, 3), &[gzip(&[0u8; 64])]),
        );
        assert!(matches!(
            io_error(load_pdn(&path).expect_err("layer budget")),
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

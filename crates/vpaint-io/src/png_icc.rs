//! Minimal PNG `iCCP` chunk reader for best-effort ICC → sRGB conversion.
//!
//! PNG stores an embedded ICC profile in an ancillary `iCCP` chunk that must
//! appear before the first `IDAT`: keyword (1–79 bytes, NUL terminated),
//! compression method 0 (zlib) and the zlib-compressed profile. The `image`
//! crate does not expose those bytes, so the loader scans the chunk list itself
//! and hands the profile to [`vpaint_color`].
//!
//! Everything here is deliberately forgiving: a missing, malformed or oversized
//! profile yields `None` and the caller keeps the decoded pixels unchanged. Hard
//! caps (`MAX_COMPRESSED_ICC_BYTES`/`MAX_ICC_PROFILE_BYTES`) prevent hostile
//! files from exhausting memory.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use flate2::read::ZlibDecoder;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Upper bound for the compressed `iCCP` payload (8 MiB).
pub(crate) const MAX_COMPRESSED_ICC_BYTES: u64 = 8 * 1024 * 1024;
/// Upper bound for the decompressed ICC profile (16 MiB); real profiles are
/// typically well below 4 MiB.
pub(crate) const MAX_ICC_PROFILE_BYTES: u64 = 16 * 1024 * 1024;
/// PNG spec: `iCCP` keyword is 1–79 bytes.
const MAX_KEYWORD_BYTES: usize = 79;
/// Smallest plausible ICC profile: the fixed 128-byte ICC header.
const MIN_PROFILE_BYTES: usize = 128;

/// Embed an ICC profile as a valid PNG `iCCP` chunk immediately after IHDR.
pub(crate) fn embed_icc_profile(png: &[u8], profile: &[u8]) -> Option<Vec<u8>> {
    if png.get(..8) != Some(&PNG_SIGNATURE)
        || profile.len() < MIN_PROFILE_BYTES
        || profile.len() as u64 > MAX_ICC_PROFILE_BYTES
    {
        return None;
    }
    let ihdr_len = u32::from_be_bytes(png.get(8..12)?.try_into().ok()?) as usize;
    let insert = 8usize.checked_add(ihdr_len + 12)?;
    if insert > png.len() {
        return None;
    }
    let mut zlib = Vec::new();
    let mut encoder = flate2::write::ZlibEncoder::new(&mut zlib, flate2::Compression::default());
    encoder.write_all(profile).ok()?;
    encoder.finish().ok()?;
    let mut payload = b"vpaint ICC\0\0".to_vec();
    payload.extend_from_slice(&zlib);
    let length = u32::try_from(payload.len()).ok()?;
    let mut crc = flate2::Crc::new();
    crc.update(b"iCCP");
    crc.update(&payload);
    let mut out = Vec::with_capacity(png.len() + payload.len() + 12);
    out.extend_from_slice(&png[..insert]);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(b"iCCP");
    out.extend_from_slice(&payload);
    out.extend_from_slice(&crc.sum().to_be_bytes());
    out.extend_from_slice(&png[insert..]);
    Some(out)
}

/// Read the ICC profile from a PNG file's `iCCP` chunk.
///
/// Returns `None` when the file is not a PNG, has no (usable) `iCCP` chunk or
/// the profile exceeds the safety caps.
pub(crate) fn read_icc_profile(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut signature = [0u8; 8];
    reader.read_exact(&mut signature).ok()?;
    if signature != PNG_SIGNATURE {
        return None;
    }

    loop {
        let mut header = [0u8; 8];
        reader.read_exact(&mut header).ok()?;
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let kind = &header[4..8];

        if kind == b"iCCP" {
            if length == 0 || u64::from(length) > MAX_COMPRESSED_ICC_BYTES {
                return None;
            }
            let mut data = vec![0u8; length as usize];
            reader.read_exact(&mut data).ok()?;
            return decode_iccp(&data);
        }
        // The profile must precede the image data; IEND ends the file.
        if kind == b"IDAT" || kind == b"IEND" {
            return None;
        }
        // Skip chunk payload plus its 4-byte CRC.
        reader.seek(SeekFrom::Current(i64::from(length) + 4)).ok()?;
    }
}

/// Decode an `iCCP` chunk payload into the raw ICC profile.
fn decode_iccp(data: &[u8]) -> Option<Vec<u8>> {
    let keyword_end = data.iter().position(|byte| *byte == 0)?;
    if keyword_end == 0 || keyword_end > MAX_KEYWORD_BYTES {
        return None;
    }
    let compression = *data.get(keyword_end + 1)?;
    if compression != 0 {
        return None;
    }
    let compressed = data.get(keyword_end + 2..)?;
    if compressed.is_empty() {
        return None;
    }

    let mut decoder = ZlibDecoder::new(compressed);
    let mut profile = Vec::new();
    // Read at most one byte beyond the cap so oversized streams are detected
    // without allocating without bound.
    decoder
        .by_ref()
        .take(MAX_ICC_PROFILE_BYTES + 1)
        .read_to_end(&mut profile)
        .ok()?;
    if profile.len() < MIN_PROFILE_BYTES || profile.len() as u64 > MAX_ICC_PROFILE_BYTES {
        return None;
    }
    Some(profile)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::testutil::{
        LINEAR_RGB_ICC, TestDir, png_bytes, png_with_chunk_after_ihdr, png_with_icc_profile,
        zlib_compress,
    };
    use vpaint_core::{Rgba8, Surface};

    use super::*;

    fn sample_surface() -> Surface {
        Surface::from_pixels(
            2,
            2,
            vec![
                Rgba8::opaque(10, 20, 30),
                Rgba8::TRANSPARENT,
                Rgba8::opaque(200, 100, 50),
                Rgba8::new(1, 2, 3, 4),
            ],
        )
        .expect("surface")
    }

    fn write_bytes(dir: &TestDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.file(name);
        fs::write(&path, bytes).expect("write png");
        path
    }

    #[test]
    fn reads_a_well_formed_iccp_chunk() {
        let dir = TestDir::new("icc-read");
        let path = write_bytes(
            &dir,
            "icc.png",
            &png_with_icc_profile(&sample_surface(), "linear-rgb", LINEAR_RGB_ICC),
        );
        let profile = read_icc_profile(&path).expect("iCCP profile");
        assert_eq!(profile, LINEAR_RGB_ICC);
        assert_eq!(&profile[36..40], b"acsp");
    }

    #[test]
    fn png_without_iccp_returns_none() {
        let dir = TestDir::new("icc-none");
        let path = write_bytes(&dir, "plain.png", &png_bytes(&sample_surface()));
        assert!(read_icc_profile(&path).is_none());
    }

    #[test]
    fn non_png_file_returns_none() {
        let dir = TestDir::new("icc-non-png");
        let path = write_bytes(&dir, "noise.bin", b"definitely not a PNG file");
        assert!(read_icc_profile(&path).is_none());
    }

    #[test]
    fn missing_file_returns_none() {
        let dir = TestDir::new("icc-missing");
        assert!(read_icc_profile(&dir.file("nope.png")).is_none());
    }

    #[test]
    fn iccp_after_idat_is_ignored() {
        let dir = TestDir::new("icc-after-idat");
        let mut data = b"late".to_vec();
        data.push(0);
        data.push(0);
        data.extend_from_slice(&zlib_compress(LINEAR_RGB_ICC));
        let path = write_bytes(
            &dir,
            "late.png",
            &crate::testutil::png_with_chunk_before_iend(&sample_surface(), b"iCCP", &data),
        );
        assert!(read_icc_profile(&path).is_none());
    }

    #[test]
    fn oversized_declared_chunk_length_is_rejected_without_reading() {
        let dir = TestDir::new("icc-huge-length");
        let png = png_bytes(&sample_surface());
        let ihdr_end = 8 + 12 + u32::from_be_bytes([png[8], png[9], png[10], png[11]]) as usize;
        let mut bytes = png[..ihdr_end].to_vec();
        bytes.extend_from_slice(&u32::MAX.to_be_bytes());
        bytes.extend_from_slice(b"iCCP");
        let path = write_bytes(&dir, "huge.png", &bytes);
        assert!(read_icc_profile(&path).is_none());
    }

    #[test]
    fn decode_iccp_validation() {
        let keyword = |name: &str| {
            let mut data = name.as_bytes().to_vec();
            data.push(0);
            data.push(0);
            data.extend_from_slice(&zlib_compress(LINEAR_RGB_ICC));
            data
        };

        assert!(decode_iccp(&keyword("ok")).is_some());
        assert!(decode_iccp(&keyword("")).is_none(), "empty keyword");
        let long = "x".repeat(MAX_KEYWORD_BYTES + 1);
        assert!(decode_iccp(&keyword(&long)).is_none(), "keyword too long");
        assert!(decode_iccp(b"no terminator").is_none());

        let mut bad_compression = keyword("name");
        bad_compression[5] = 1;
        assert!(decode_iccp(&bad_compression).is_none());

        let mut broken_zlib = keyword("name");
        let tail = broken_zlib.len() - 4;
        broken_zlib[tail..].fill(0xff);
        assert!(decode_iccp(&broken_zlib).is_none());

        let mut short = b"tiny".to_vec();
        short.push(0);
        short.push(0);
        short.extend_from_slice(&zlib_compress(b"too short to be an ICC profile"));
        assert!(decode_iccp(&short).is_none());
    }

    #[test]
    fn raw_chunk_insertion_keeps_png_valid_for_other_readers() {
        let surface = sample_surface();
        let png = png_with_chunk_after_ihdr(&surface, b"tEXt", b"comment\0hello");
        let image = image::load_from_memory(&png).expect("image crate decodes the PNG");
        assert_eq!((image.width(), image.height()), (2, 2));
    }

    #[test]
    fn embedded_icc_roundtrips_and_stays_decodable() {
        let png = png_bytes(&sample_surface());
        let embedded = embed_icc_profile(&png, LINEAR_RGB_ICC).expect("embed");
        let dir = TestDir::new("icc-write");
        let path = write_bytes(&dir, "embedded.png", &embedded);
        assert_eq!(read_icc_profile(&path).expect("profile"), LINEAR_RGB_ICC);
        assert!(image::load_from_memory(&embedded).is_ok());
    }
}

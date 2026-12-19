//! Best-effort PSD composite import: 8-bit RGB/RGBA, raw or PackBits RLE.
//! Layered PSD internals are intentionally not claimed as supported.

use crate::limits::{MAX_PROJECT_FILE_BYTES, validate_dimensions};
use std::io::Read;
use std::path::Path;
use vpaint_core::{Document, Rgba8, Surface};

pub fn is_psd_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("psd"))
}

fn u16_be(data: &[u8], offset: usize) -> anyhow::Result<u16> {
    Ok(u16::from_be_bytes(
        data.get(offset..offset + 2)
            .ok_or_else(|| anyhow::anyhow!("PSD: truncated"))?
            .try_into()?,
    ))
}
fn u32_be(data: &[u8], offset: usize) -> anyhow::Result<u32> {
    Ok(u32::from_be_bytes(
        data.get(offset..offset + 4)
            .ok_or_else(|| anyhow::anyhow!("PSD: truncated"))?
            .try_into()?,
    ))
}

fn packbits(data: &[u8], expected: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(expected);
    let mut cursor = 0;
    while cursor < data.len() && out.len() < expected {
        let header = data[cursor] as i8;
        cursor += 1;
        match header {
            0..=127 => {
                let count = header as usize + 1;
                let end = cursor
                    .checked_add(count)
                    .ok_or_else(|| anyhow::anyhow!("PSD RLE overflow"))?;
                out.extend_from_slice(
                    data.get(cursor..end)
                        .ok_or_else(|| anyhow::anyhow!("PSD: truncated RLE literal"))?,
                );
                cursor = end;
            }
            -127..=-1 => {
                let count = (1i16 - header as i16) as usize;
                let value = *data
                    .get(cursor)
                    .ok_or_else(|| anyhow::anyhow!("PSD: truncated RLE repeat"))?;
                cursor += 1;
                out.resize(out.len() + count, value);
            }
            -128 => {}
        }
    }
    if out.len() != expected {
        return Err(anyhow::anyhow!("PSD: RLE size mismatch"));
    }
    Ok(out)
}

fn load_psd_bytes(data: &[u8]) -> anyhow::Result<Document> {
    if !data.starts_with(b"8BPS") || u16_be(data, 4)? != 1 {
        return Err(anyhow::anyhow!("PSD: unsupported signature/version"));
    }
    let channels = u16_be(data, 12)? as usize;
    let height = u32_be(data, 14)?;
    let width = u32_be(data, 18)?;
    validate_dimensions(width, height)?;
    if u16_be(data, 22)? != 8 || u16_be(data, 24)? != 3 {
        return Err(anyhow::anyhow!(
            "PSD: only 8-bit RGB composites are supported"
        ));
    }
    if channels != 3 && channels != 4 {
        return Err(anyhow::anyhow!(
            "PSD: only RGB/RGBA composites are supported"
        ));
    }
    let mut offset = 26;
    for _ in 0..3 {
        let length = u32_be(data, offset)? as usize;
        offset = offset
            .checked_add(4 + length)
            .ok_or_else(|| anyhow::anyhow!("PSD: section overflow"))?;
        if offset > data.len() {
            return Err(anyhow::anyhow!("PSD: truncated section"));
        }
    }
    let compression = u16_be(data, offset)?;
    offset += 2;
    let plane = width as usize * height as usize;
    let total = plane
        .checked_mul(channels)
        .ok_or_else(|| anyhow::anyhow!("PSD: size overflow"))?;
    let planar = match compression {
        0 => data
            .get(offset..offset + total)
            .ok_or_else(|| anyhow::anyhow!("PSD: truncated raw composite"))?
            .to_vec(),
        1 => {
            let counts = channels
                .checked_mul(height as usize)
                .ok_or_else(|| anyhow::anyhow!("PSD: row overflow"))?;
            let table_bytes = counts
                .checked_mul(2)
                .ok_or_else(|| anyhow::anyhow!("PSD: table overflow"))?;
            let table = data
                .get(offset..offset + table_bytes)
                .ok_or_else(|| anyhow::anyhow!("PSD: missing RLE row table"))?;
            offset += table_bytes;
            let mut output = Vec::with_capacity(total);
            for row in 0..counts {
                let length = u16::from_be_bytes([table[row * 2], table[row * 2 + 1]]) as usize;
                let end = offset
                    .checked_add(length)
                    .ok_or_else(|| anyhow::anyhow!("PSD: RLE overflow"))?;
                let encoded = data
                    .get(offset..end)
                    .ok_or_else(|| anyhow::anyhow!("PSD: truncated RLE row"))?;
                output.extend_from_slice(&packbits(encoded, width as usize)?);
                offset = end;
            }
            output
        }
        _ => {
            return Err(anyhow::anyhow!(
                "PSD: unsupported compression {compression}"
            ));
        }
    };
    let mut pixels = Vec::with_capacity(plane);
    for index in 0..plane {
        pixels.push(Rgba8::new(
            planar[index],
            planar[plane + index],
            planar[plane * 2 + index],
            if channels == 4 {
                planar[plane * 3 + index]
            } else {
                255
            },
        ));
    }
    let surface = Surface::from_pixels(width, height, pixels)
        .ok_or_else(|| anyhow::anyhow!("PSD: invalid pixels"))?;
    Ok(Document::from_surface(surface, "PSD composite"))
}

pub fn load_psd(path: &Path) -> anyhow::Result<Document> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_PROJECT_FILE_BYTES {
        return Err(anyhow::anyhow!("PSD file exceeds the on-disk size limit"));
    }
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_PROJECT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PROJECT_FILE_BYTES as usize {
        return Err(anyhow::anyhow!("PSD file exceeds the on-disk size limit"));
    }
    let mut doc = load_psd_bytes(&bytes)?;
    doc.name = crate::image_io::document_name(path);
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_document() -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"8BPS");
        data.extend_from_slice(&1u16.to_be_bytes());
        data.extend_from_slice(&[0; 6]);
        data.extend_from_slice(&3u16.to_be_bytes());
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(&2u32.to_be_bytes());
        data.extend_from_slice(&8u16.to_be_bytes());
        data.extend_from_slice(&3u16.to_be_bytes());
        data.extend_from_slice(&[0; 12]);
        data.extend_from_slice(&0u16.to_be_bytes());
        data.extend_from_slice(&[255, 0, 0, 255, 0, 0]);
        data
    }

    #[test]
    fn psd_reads_raw_rgb_composite() {
        let bytes = raw_document();
        assert!(bytes.starts_with(b"8BPS"), "{:?}", &bytes[..8]);
        assert_eq!(u16_be(&bytes, 4).expect("version"), 1);
        let doc = load_psd_bytes(&bytes).expect("PSD");
        assert_eq!((doc.width(), doc.height()), (2, 1));
        assert_eq!(
            doc.active_layer().surface.get(vpaint_core::Point::ZERO),
            Some(Rgba8::RED)
        );
        assert_eq!(
            doc.active_layer()
                .surface
                .get(vpaint_core::Point::new(1, 0)),
            Some(Rgba8::GREEN)
        );
    }

    #[test]
    fn psd_rejects_unsupported_depth() {
        let mut data = raw_document();
        data[22] = 16;
        assert!(load_psd_bytes(&data).is_err());
    }

    #[test]
    fn psd_rejects_oversized_file_from_metadata_before_reading() {
        let path =
            std::env::temp_dir().join(format!("vpaint-oversized-{}.psd", std::process::id()));
        let file = std::fs::File::create(&path).expect("sparse");
        file.set_len(MAX_PROJECT_FILE_BYTES + 1)
            .expect("sparse length");
        assert!(
            load_psd(&path)
                .expect_err("size")
                .to_string()
                .contains("size limit")
        );
        let _ = std::fs::remove_file(path);
    }
}

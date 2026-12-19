//! OpenRaster (`.ora`) import: ZIP + `stack.xml` + PNG layer stack.
//! Stored and Deflate entries are supported; encrypted/ZIP64 inputs are rejected.

use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;
use image::{ImageFormat, ImageReader, Limits};
use quick_xml::Reader;
use quick_xml::events::Event;
use vpaint_core::{BlendMode, Document, Layer, Surface};

use crate::image_io::surface_from_rgba;
use crate::limits::{
    MAX_DECODED_BYTES, MAX_PROJECT_FILE_BYTES, surface_bytes, validate_dimensions,
};

const MAX_ORA_LAYERS: usize = 4096;

pub fn is_ora_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ora"))
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    compression: u16,
    crc: u32,
    compressed_size: usize,
    uncompressed_size: usize,
    local_offset: usize,
}

fn u16_at(data: &[u8], offset: usize) -> anyhow::Result<u16> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| anyhow::anyhow!("truncated ORA ZIP field"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], offset: usize) -> anyhow::Result<u32> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| anyhow::anyhow!("truncated ORA ZIP field"))?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

fn entries(data: &[u8]) -> anyhow::Result<Vec<Entry>> {
    let search_start = data.len().saturating_sub(65_557);
    let eocd = (search_start..data.len().saturating_sub(21))
        .rev()
        .find(|offset| data.get(*offset..*offset + 4) == Some(b"PK\x05\x06"))
        .ok_or_else(|| anyhow::anyhow!("ORA: ZIP end record not found"))?;
    let count = u16_at(data, eocd + 10)? as usize;
    let mut offset = u32_at(data, eocd + 16)? as usize;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        if data.get(offset..offset + 4) != Some(b"PK\x01\x02") {
            return Err(anyhow::anyhow!("ORA: invalid central ZIP entry"));
        }
        if u16_at(data, offset + 8)? & 1 != 0 {
            return Err(anyhow::anyhow!(
                "ORA: encrypted ZIP entries are unsupported"
            ));
        }
        let compression = u16_at(data, offset + 10)?;
        if compression != 0 && compression != 8 {
            return Err(anyhow::anyhow!(
                "ORA: ZIP compression {compression} is unsupported"
            ));
        }
        let name_len = u16_at(data, offset + 28)? as usize;
        let extra_len = u16_at(data, offset + 30)? as usize;
        let comment_len = u16_at(data, offset + 32)? as usize;
        let name_start = offset + 46;
        let name = std::str::from_utf8(
            data.get(name_start..name_start + name_len)
                .ok_or_else(|| anyhow::anyhow!("ORA: truncated filename"))?,
        )?
        .to_owned();
        let compressed_size = u32_at(data, offset + 20)? as usize;
        let uncompressed_size = u32_at(data, offset + 24)? as usize;
        let local_offset = u32_at(data, offset + 42)? as usize;
        if compressed_size == u32::MAX as usize
            || uncompressed_size == u32::MAX as usize
            || local_offset == u32::MAX as usize
        {
            return Err(anyhow::anyhow!("ORA: ZIP64 is unsupported"));
        }
        if uncompressed_size > MAX_PROJECT_FILE_BYTES as usize {
            return Err(anyhow::anyhow!("ORA entry exceeds the size limit"));
        }
        entries.push(Entry {
            name,
            compression,
            crc: u32_at(data, offset + 16)?,
            compressed_size,
            uncompressed_size,
            local_offset,
        });
        offset = name_start
            .checked_add(name_len + extra_len + comment_len)
            .ok_or_else(|| anyhow::anyhow!("ORA: ZIP entry overflow"))?;
    }
    Ok(entries)
}

fn entry_data(data: &[u8], entry: &Entry) -> anyhow::Result<Vec<u8>> {
    let offset = entry.local_offset;
    if data.get(offset..offset + 4) != Some(b"PK\x03\x04") {
        return Err(anyhow::anyhow!(
            "ORA: invalid local ZIP entry for {}",
            entry.name
        ));
    }
    let name_len = u16_at(data, offset + 26)? as usize;
    let extra_len = u16_at(data, offset + 28)? as usize;
    let start = offset + 30 + name_len + extra_len;
    let end = start
        .checked_add(entry.compressed_size)
        .ok_or_else(|| anyhow::anyhow!("ORA: entry overflow"))?;
    let compressed = data
        .get(start..end)
        .ok_or_else(|| anyhow::anyhow!("ORA: truncated entry {}", entry.name))?;
    let mut output = Vec::with_capacity(entry.uncompressed_size);
    match entry.compression {
        0 => output.extend_from_slice(compressed),
        8 => {
            DeflateDecoder::new(compressed)
                .take(entry.uncompressed_size as u64 + 1)
                .read_to_end(&mut output)?;
        }
        _ => return Err(anyhow::anyhow!("ORA: unsupported compression")),
    }
    if output.len() != entry.uncompressed_size {
        return Err(anyhow::anyhow!("ORA: size mismatch for {}", entry.name));
    }
    let mut crc = flate2::Crc::new();
    crc.update(&output);
    if crc.sum() != entry.crc {
        return Err(anyhow::anyhow!("ORA: CRC mismatch for {}", entry.name));
    }
    Ok(output)
}

fn decode_png(data: &[u8], remaining_budget: u64) -> anyhow::Result<Surface> {
    let reader = ImageReader::new(std::io::Cursor::new(data)).with_guessed_format()?;
    if reader.format() != Some(ImageFormat::Png) {
        return Err(anyhow::anyhow!("ORA: layer is not PNG"));
    }
    let (width, height) = reader.into_dimensions()?;
    validate_dimensions(width, height)?;
    if surface_bytes(width, height) > remaining_budget {
        return Err(anyhow::anyhow!(
            "ORA: cumulative decoded pixel budget exceeded"
        ));
    }
    let mut reader = ImageReader::with_format(std::io::Cursor::new(data), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let rgba = reader.decode()?.into_rgba8().into_raw();
    surface_from_rgba(width, height, rgba).map_err(Into::into)
}

fn blend_mode(value: &str) -> BlendMode {
    match value.strip_prefix("svg:").unwrap_or(value) {
        "multiply" => BlendMode::Multiply,
        "screen" => BlendMode::Screen,
        "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken,
        "lighten" => BlendMode::Lighten,
        "difference" => BlendMode::Difference,
        "addition" | "add" => BlendMode::Add,
        "color-burn" => BlendMode::ColorBurn,
        "color-dodge" => BlendMode::ColorDodge,
        "soft-light" => BlendMode::SoftLight,
        "hard-light" => BlendMode::HardLight,
        "exclusion" => BlendMode::Exclusion,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

pub fn load_ora(path: &Path) -> anyhow::Result<Document> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_PROJECT_FILE_BYTES {
        return Err(anyhow::anyhow!("ORA file exceeds the on-disk size limit"));
    }
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_PROJECT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PROJECT_FILE_BYTES as usize {
        return Err(anyhow::anyhow!("ORA file exceeds the on-disk size limit"));
    }
    let mut doc = load_ora_bytes(&bytes)?;
    doc.name = crate::image_io::document_name(path);
    Ok(doc)
}

#[allow(deprecated)] // quick-xml 0.41: normalized_value additionally needs an XmlVersion
fn load_ora_bytes(bytes: &[u8]) -> anyhow::Result<Document> {
    if bytes.len() > MAX_PROJECT_FILE_BYTES as usize {
        return Err(anyhow::anyhow!("ORA file exceeds the size limit"));
    }
    let entries = entries(bytes)?;
    let stack = entries
        .iter()
        .find(|entry| entry.name == "stack.xml")
        .ok_or_else(|| anyhow::anyhow!("ORA: stack.xml missing"))?;
    let stack = entry_data(bytes, stack)?;
    let mut reader = Reader::from_reader(stack.as_slice());
    reader.config_mut().trim_text(true);
    let mut width = 0;
    let mut height = 0;
    let mut name = "OpenRaster".to_owned();
    let mut layers = Vec::new();
    let mut decoded_bytes = 0u64;
    loop {
        match reader.read_event()? {
            Event::Empty(tag) | Event::Start(tag) if tag.name().as_ref() == b"image" => {
                for attribute in tag.attributes().with_checks(false) {
                    let attribute = attribute?;
                    match attribute.key.as_ref() {
                        b"w" => width = attribute.unescape_value()?.parse()?,
                        b"h" => height = attribute.unescape_value()?.parse()?,
                        b"name" => name = attribute.unescape_value()?.into_owned(),
                        _ => {}
                    }
                }
            }
            Event::Empty(tag) | Event::Start(tag) if tag.name().as_ref() == b"layer" => {
                let mut source = None;
                let mut layer_name = "Layer".to_owned();
                let mut visible = true;
                let mut opacity = 1.0_f32;
                let mut blend = BlendMode::Normal;
                for attribute in tag.attributes().with_checks(false) {
                    let attribute = attribute?;
                    let value = attribute.unescape_value()?;
                    match attribute.key.as_ref() {
                        b"src" => source = Some(value.into_owned()),
                        b"name" => layer_name = value.into_owned(),
                        b"visibility" => visible = value != "hidden",
                        b"opacity" => opacity = value.parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
                        b"composite-op" => blend = blend_mode(&value),
                        _ => {}
                    }
                }
                let source = source.ok_or_else(|| anyhow::anyhow!("ORA: layer without src"))?;
                let entry = entries
                    .iter()
                    .find(|entry| entry.name == source)
                    .ok_or_else(|| anyhow::anyhow!("ORA: missing {source}"))?;
                if layers.len() >= MAX_ORA_LAYERS {
                    return Err(anyhow::anyhow!("ORA: too many layers"));
                }
                let surface = decode_png(
                    &entry_data(bytes, entry)?,
                    MAX_DECODED_BYTES.saturating_sub(decoded_bytes),
                )?;
                decoded_bytes = decoded_bytes
                    .checked_add(surface_bytes(surface.width(), surface.height()))
                    .ok_or_else(|| anyhow::anyhow!("ORA: decoded byte count overflow"))?;
                let mut layer = Layer::new(0, layer_name, surface);
                layer.visible = visible;
                layer.opacity = opacity;
                layer.blend_mode = blend;
                layers.push(layer);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    validate_dimensions(width, height)?;
    if layers.is_empty() {
        return Err(anyhow::anyhow!("ORA: no layers in stack.xml"));
    }
    let final_layer_bytes = surface_bytes(width, height);
    let final_total = final_layer_bytes
        .checked_mul(layers.len() as u64)
        .ok_or_else(|| anyhow::anyhow!("ORA: final document size overflow"))?;
    if final_total > MAX_DECODED_BYTES {
        return Err(anyhow::anyhow!(
            "ORA: final document exceeds decoded pixel budget"
        ));
    }
    for (index, layer) in layers.iter_mut().enumerate() {
        if layer.surface.width() != width || layer.surface.height() != height {
            let mut resized = Surface::transparent(width, height);
            resized.copy_from(&layer.surface, vpaint_core::Point::ZERO);
            layer.surface = resized;
        }
        layer.id = index as u64 + 1;
    }
    Document::from_layers(width, height, name, layers)
        .ok_or_else(|| anyhow::anyhow!("ORA: invalid layer stack"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::Rgba8;

    fn push_entry(
        out: &mut Vec<u8>,
        central: &mut Vec<u8>,
        name: &str,
        data: &[u8],
        offset: &mut u32,
        index: &mut u32,
    ) {
        let crc = flate2::Crc::new();
        let mut crc = crc;
        crc.update(data);
        let crc = crc.sum();
        let name_bytes = name.as_bytes();
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&[0; 6]);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&[0; 8]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
        *offset = out.len() as u32;
        *index += 1;
    }

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        let mut offset = 0;
        let mut count = 0;
        for (name, data) in entries {
            push_entry(&mut out, &mut central, name, data, &mut offset, &mut count);
        }
        let central_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(count as u16).to_le_bytes());
        out.extend_from_slice(&(count as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&central_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn ora_reads_stack_layers_and_metadata() {
        let red = crate::image_io::encode_png(&Surface::new(2, 1, Rgba8::RED)).expect("red png");
        let blue = crate::image_io::encode_png(&Surface::new(2, 1, Rgba8::BLUE)).expect("blue png");
        let stack = br#"<image w="2" h="1" name="Test"><stack><layer name="Base" src="data/base.png"/><layer name="Top" src="data/top.png" opacity="0.5" visibility="hidden" composite-op="svg:soft-light"/></stack></image>"#;
        let bytes = archive(&[
            ("stack.xml", stack),
            ("data/base.png", &red),
            ("data/top.png", &blue),
        ]);
        let doc = load_ora_bytes(&bytes).expect("ORA");
        assert_eq!((doc.width(), doc.height()), (2, 1));
        assert_eq!(doc.layers().len(), 2);
        assert_eq!(doc.layers()[0].name, "Base");
        assert_eq!(doc.layers()[1].name, "Top");
        assert_eq!(doc.layers()[1].opacity, 0.5);
        assert!(!doc.layers()[1].visible);
        assert_eq!(doc.layers()[1].blend_mode, BlendMode::SoftLight);
        assert_eq!(
            doc.layers()[1].surface.get(vpaint_core::Point::ZERO),
            Some(Rgba8::BLUE)
        );
    }

    #[test]
    fn ora_rejects_missing_stack() {
        assert!(load_ora_bytes(&archive(&[])).is_err());
    }

    #[test]
    fn ora_enforces_decode_budget_and_on_disk_limit_before_reading() {
        let red = crate::image_io::encode_png(&Surface::new(2, 1, Rgba8::RED)).expect("png");
        assert!(
            decode_png(&red, 7)
                .expect_err("budget")
                .to_string()
                .contains("budget")
        );
        let path =
            std::env::temp_dir().join(format!("vpaint-oversized-{}.ora", std::process::id()));
        let file = std::fs::File::create(&path).expect("sparse");
        file.set_len(MAX_PROJECT_FILE_BYTES + 1)
            .expect("sparse length");
        assert!(
            load_ora(&path)
                .expect_err("size")
                .to_string()
                .contains("size limit")
        );
        let _ = std::fs::remove_file(path);
    }
}

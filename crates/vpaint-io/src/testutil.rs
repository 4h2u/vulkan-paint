//! Shared helpers for the crate's unit tests.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use vpaint_core::{BlendMode, Document, Layer, Rgba8, Surface};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temporary directory that is removed on drop.
pub(crate) struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub(crate) fn new(label: &str) -> Self {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("vpaint-io-{}-{unique}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test directory");
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Twelve distinct RGBA colors (including transparent and translucent ones).
pub(crate) const SAMPLE_COLORS: [[u8; 4]; 12] = [
    [255, 0, 0, 255],
    [0, 255, 0, 255],
    [0, 0, 255, 255],
    [255, 255, 0, 255],
    [0, 255, 255, 255],
    [255, 0, 255, 255],
    [12, 34, 56, 78],
    [90, 80, 70, 60],
    [1, 2, 3, 4],
    [250, 249, 248, 247],
    [0, 0, 0, 0],
    [255, 255, 255, 255],
];

fn surface_from_colors(width: u32, height: u32, colors: &[[u8; 4]]) -> Surface {
    assert_eq!(colors.len(), (width * height) as usize);
    Surface::from_pixels(
        width,
        height,
        colors.iter().map(|c| Rgba8::from_array(*c)).collect(),
    )
    .expect("surface matches dimensions")
}

/// A 4x3 document whose pixels exercise alpha and every channel.
pub(crate) fn pixel_document(name: &str) -> Document {
    Document::from_surface(surface_from_colors(4, 3, &SAMPLE_COLORS), name)
}

/// A 3x2, three-layer document with distinct metadata on every layer.
pub(crate) fn layered_document() -> Document {
    let base_colors = [
        [10, 20, 30, 255],
        [40, 50, 60, 255],
        [70, 80, 90, 128],
        [100, 110, 120, 255],
        [0, 0, 0, 0],
        [255, 255, 255, 255],
    ];
    let sketch_colors = [
        [200, 10, 10, 255],
        [10, 200, 10, 255],
        [10, 10, 200, 255],
        [0, 0, 0, 0],
        [128, 128, 128, 128],
        [255, 255, 255, 255],
    ];
    let light_colors = [
        [1, 1, 1, 255],
        [2, 2, 2, 255],
        [3, 3, 3, 255],
        [4, 4, 4, 255],
        [5, 5, 5, 255],
        [6, 6, 6, 255],
    ];

    let base = Layer::new(7, "Base", surface_from_colors(3, 2, &base_colors));
    let mut sketch = Layer::new(9, "Schraffur", surface_from_colors(3, 2, &sketch_colors));
    sketch.visible = false;
    sketch.opacity = 0.37;
    sketch.blend_mode = BlendMode::Multiply;
    let mut light = Layer::new(21, "Licht", surface_from_colors(3, 2, &light_colors));
    light.opacity = 0.5;
    light.blend_mode = BlendMode::Add;

    Document::from_layers(3, 2, "Project file", vec![base, sketch, light])
        .expect("layers match document size")
}

/// A 3x2 document with one group ("Effects") between two bitmap layers.
///
/// The group and each child carry distinct metadata so round-trip tests can
/// verify that nothing is shuffled or lost.
pub(crate) fn grouped_document() -> Document {
    let base = Layer::new(1, "Base", surface_from_colors(3, 2, &SAMPLE_COLORS[0..6]));
    let glow = Layer::new(10, "Glow", surface_from_colors(3, 2, &SAMPLE_COLORS[6..12]));
    let mut shadow = Layer::new(
        11,
        "Schatten",
        surface_from_colors(
            3,
            2,
            &[
                [9, 9, 9, 255],
                [0, 0, 0, 0],
                [50, 60, 70, 128],
                [1, 2, 3, 4],
                [5, 6, 7, 8],
                [200, 210, 220, 230],
            ],
        ),
    );
    shadow.visible = false;
    shadow.opacity = 0.4;
    shadow.blend_mode = BlendMode::Multiply;

    let mut effect = Layer::group(5, "Effects", 3, 2, vec![glow, shadow]);
    effect.opacity = 0.8;
    effect.blend_mode = BlendMode::Screen;

    let mut overlay = Layer::new(
        20,
        "Overlay",
        surface_from_colors(
            3,
            2,
            &[
                [255, 255, 255, 80],
                [0, 0, 0, 0],
                [128, 128, 128, 128],
                [1, 1, 1, 1],
                [2, 2, 2, 2],
                [3, 3, 3, 3],
            ],
        ),
    );
    overlay.opacity = 0.9;
    overlay.blend_mode = BlendMode::Add;

    Document::from_layers(3, 2, "Gruppiert", vec![base, effect, overlay])
        .expect("layers match document size")
}

/// A 3x2 document with a bitmap and an empty (child-less) group.
pub(crate) fn empty_group_document() -> Document {
    let base = Layer::new(1, "Base", surface_from_colors(3, 2, &SAMPLE_COLORS[0..6]));
    let mut group = Layer::group(2, "Empty", 3, 2, Vec::new());
    group.opacity = 0.25;
    group.blend_mode = BlendMode::Screen;

    Document::from_layers(3, 2, "Empty", vec![base, group]).expect("layers match document size")
}

/// 4x4 solid red DXT1 DDS fixture (generated with ImageMagick).
///
/// DDS is import-only; there is no encoder in `image`.
pub(crate) const DDS_FIXTURE: &[u8] = include_bytes!("testdata/tiny.dds");

/// 2x2 lossless AVIF fixture of a solid `rgb(200, 60, 30)` image, generated
/// with `avifenc --lossless`.
pub(crate) const AVIF_FIXTURE: &[u8] = include_bytes!("testdata/tiny.avif");

/// An 18-byte TGA header for an uncompressed true-color image without payload.
pub(crate) fn tga_header(width: u16, height: u16) -> Vec<u8> {
    let mut header = vec![0u8; 18];
    header[2] = 2; // uncompressed true-color image
    header[12..14].copy_from_slice(&width.to_le_bytes());
    header[14..16].copy_from_slice(&height.to_le_bytes());
    header[16] = 32; // bits per pixel
    header[17] = 0x08; // 8 alpha bits in the descriptor
    header
}

/// A 14-byte QOI header (magic, dimensions, channels, colorspace) without data.
pub(crate) fn qoi_header(width: u32, height: u32) -> Vec<u8> {
    let mut header = b"qoif".to_vec();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.push(4); // channels: RGBA
    header.push(0); // colorspace: sRGB
    header
}

/// Write an executable shell script used as a fake converter tool.
///
/// The write handle is fsynced and dropped before chmod/exec so the kernel has
/// released the write-open; a still-open write handle makes `execve` fail with
/// `ETXTBSY`.
#[cfg(unix)]
pub(crate) fn tool_script(dir: &TestDir, name: &str, body: &str) -> String {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt;

    let path = dir.file(name);
    {
        let mut file = fs::File::create(&path).expect("create tool script");
        file.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
            .expect("write tool script");
        file.sync_all().expect("sync tool script");
    }
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("chmod");
    // Best effort: touch the file once more so the kernel has fully released the
    // write-open before the first exec attempt.
    drop(fs::File::open(&path).expect("reopen tool script"));
    path.display().to_string()
}

/// Whether a converter error is the transient `ETXTBSY`/`ExecutableFileBusy`
/// spawn failure that can occur right after writing a fake tool script.
#[cfg(unix)]
pub(crate) fn is_etxtbsy_error(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<crate::error::IoError>(),
        Some(crate::error::IoError::ExternalToolFailed { status, stderr, .. })
            if status == "could not be started"
                && (stderr.contains("Text file busy") || stderr.contains("os error 26"))
    )
}

/// Retry a test operation while a freshly written fake tool is still briefly
/// reported as busy (`ETXTBSY`). Only tests retry; the production spawn stays a
/// single `Command`.
#[cfg(unix)]
pub(crate) fn retry_executable_busy<T>(
    mut operation: impl FnMut() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    const MAX_ATTEMPTS: u32 = 10;
    let mut attempt = 0;
    loop {
        attempt += 1;
        match operation() {
            Ok(value) => return Ok(value),
            Err(error) if is_etxtbsy_error(&error) && attempt < MAX_ATTEMPTS => {
                std::thread::sleep(std::time::Duration::from_millis(5 * u64::from(attempt)));
            }
            Err(error) => return Err(error),
        }
    }
}

/// Encode a surface as PNG using the crate's own encoder.
pub(crate) fn png_bytes(surface: &Surface) -> Vec<u8> {
    crate::image_io::encode_png(surface).expect("encode png")
}

/// Linear-RGB ICC profile (gamma 1.0, sRGB primaries) generated with liblcms2.
///
/// Used to prove that PNG `iCCP` profiles are actually converted to sRGB: values
/// stored as linear light become visibly brighter when encoded to sRGB.
pub(crate) const LINEAR_RGB_ICC: &[u8] = include_bytes!("testdata/linear-rgb.icc");

/// zlib-compress `data` (the compression used inside PNG `iCCP` chunks).
pub(crate) fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("zlib write");
    encoder.finish().expect("zlib finish")
}

/// Encode `surface` as PNG and insert a raw chunk (with correct CRC) right after
/// the IHDR chunk.
pub(crate) fn png_with_chunk_after_ihdr(surface: &Surface, kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let png = png_bytes(surface);
    let ihdr_length = u32::from_be_bytes([png[8], png[9], png[10], png[11]]) as usize;
    let insert_at = 8 + 12 + ihdr_length;
    let mut out = Vec::with_capacity(png.len() + data.len() + 12);
    out.extend_from_slice(&png[..insert_at]);
    out.extend_from_slice(&png_chunk(kind, data));
    out.extend_from_slice(&png[insert_at..]);
    out
}

/// Encode `surface` as PNG with a well-formed `iCCP` chunk (`name` + zlib
/// compressed `profile`).
pub(crate) fn png_with_icc_profile(surface: &Surface, name: &str, profile: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(name.len() + 2 + profile.len());
    data.extend_from_slice(name.as_bytes());
    data.push(0); // keyword terminator
    data.push(0); // compression method 0 = zlib
    data.extend_from_slice(&zlib_compress(profile));
    png_with_chunk_after_ihdr(surface, b"iCCP", &data)
}

/// Encode `surface` as PNG and insert a raw chunk immediately before IEND.
pub(crate) fn png_with_chunk_before_iend(
    surface: &Surface,
    kind: &[u8; 4],
    data: &[u8],
) -> Vec<u8> {
    let png = png_bytes(surface);
    let iend_start = png.len() - 12;
    let mut out = Vec::with_capacity(png.len() + data.len() + 12);
    out.extend_from_slice(&png[..iend_start]);
    out.extend_from_slice(&png_chunk(kind, data));
    out.extend_from_slice(&png[iend_start..]);
    out
}

/// A structurally valid PNG header plus an empty IDAT and IEND chunk.
///
/// Header parsing (and therefore our pre-decode limits) only needs those
/// chunks, which lets tests exercise the limits with tiny files.
pub(crate) fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bit/channel, RGBA, no interlace

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(png_chunk(b"IHDR", &ihdr));
    // The png decoder needs the first IDAT chunk to report dimensions; its
    // payload is not decompressed while reading the header.
    png.extend(png_chunk(b"IDAT", &[0x78, 0x9c, 0x03, 0x00]));
    png.extend(png_chunk(b"IEND", &[]));
    png
}

pub(crate) fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(12 + data.len());
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(data);

    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    chunk.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    chunk
}

/// CRC-32/ISO-HDLC as required by the PNG specification.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crafted_png_header_has_valid_crcs() {
        let png = png_header(3, 2);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        // signature + IHDR chunk + 4 byte IDAT chunk + IEND chunk
        assert_eq!(png.len(), 8 + 25 + 16 + 12);
        let ihdr_crc = u32::from_be_bytes([png[29], png[30], png[31], png[32]]);
        assert_eq!(ihdr_crc, crc32(&png[12..29]));
    }
}

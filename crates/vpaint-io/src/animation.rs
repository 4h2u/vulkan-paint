//! Animated GIF export and optional animated WebP via `img2webp`.

use image::{
    Delay, Frame, RgbaImage,
    codecs::gif::{GifEncoder, Repeat},
};
use std::{fs::File, path::Path, time::Duration};
use vpaint_core::Surface;

pub fn save_gif_animation(
    frames: &[Surface],
    delays_ms: &[u32],
    path: &Path,
    looped: bool,
) -> anyhow::Result<()> {
    if frames.is_empty() || frames.len() != delays_ms.len() {
        return Err(anyhow::anyhow!(
            "Animation: frames and delays must have equal nonzero lengths"
        ));
    }
    let file = File::create(path)?;
    let mut encoder = GifEncoder::new(file);
    encoder.set_repeat(if looped {
        Repeat::Infinite
    } else {
        Repeat::Finite(0)
    })?;
    for (surface, delay) in frames.iter().zip(delays_ms) {
        let image = RgbaImage::from_raw(
            surface.width(),
            surface.height(),
            surface.as_bytes().to_vec(),
        )
        .ok_or_else(|| anyhow::anyhow!("Animation: invalid RGBA frame"))?;
        let frame = Frame::from_parts(
            image,
            0,
            0,
            Delay::from_saturating_duration(Duration::from_millis((*delay).max(10) as u64)),
        );
        encoder.encode_frame(frame)?;
    }
    Ok(())
}

pub fn save_webp_animation(
    frames: &[Surface],
    delays_ms: &[u32],
    path: &Path,
    looped: bool,
) -> anyhow::Result<()> {
    if frames.is_empty() || frames.len() != delays_ms.len() {
        return Err(anyhow::anyhow!(
            "Animation: frames and delays must have equal nonzero lengths"
        ));
    }
    let dir = std::env::temp_dir().join(format!(
        "vpaint-webp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir)?;
    let result = (|| -> anyhow::Result<()> {
        let mut command = std::process::Command::new("img2webp");
        command.arg("-loop").arg(if looped { "0" } else { "1" });
        for (index, (surface, delay)) in frames.iter().zip(delays_ms).enumerate() {
            let png = dir.join(format!("frame-{index:04}.png"));
            let doc = vpaint_core::Document::from_surface(surface.clone(), "frame");
            crate::save_image(&doc, &png)?;
            command.arg("-d").arg((*delay).max(10).to_string()).arg(png);
        }
        let status = command.arg("-o").arg(path).status()?;
        if !status.success() {
            return Err(anyhow::anyhow!("img2webp exited with {status}"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_export_writes_animation_signature() {
        let path =
            std::env::temp_dir().join(format!("vpaint-animation-{}.gif", std::process::id()));
        save_gif_animation(
            &[
                Surface::new(1, 1, vpaint_core::Rgba8::RED),
                Surface::new(1, 1, vpaint_core::Rgba8::BLUE),
            ],
            &[100, 100],
            &path,
            true,
        )
        .expect("GIF");
        let bytes = std::fs::read(&path).expect("read");
        assert!(bytes.starts_with(b"GIF89a"));
        let _ = std::fs::remove_file(path);
    }
}

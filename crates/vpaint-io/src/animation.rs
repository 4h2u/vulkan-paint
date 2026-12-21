//! Animated GIF export and optional animated WebP via `img2webp`.

use image::{
    Delay, Frame, RgbaImage,
    codecs::gif::{GifEncoder, Repeat},
};
use std::{path::Path, time::Duration};
use vpaint_core::Surface;

fn validate_frames(frames: &[Surface], delays_ms: &[u32]) -> anyhow::Result<(u32, u32)> {
    if frames.is_empty() || frames.len() != delays_ms.len() {
        return Err(anyhow::anyhow!(
            "Animation: frames and delays must have equal nonzero lengths"
        ));
    }
    let dimensions = (frames[0].width(), frames[0].height());
    if dimensions.0 == 0 || dimensions.1 == 0 {
        return Err(anyhow::anyhow!(
            "Animation: frames must have nonzero dimensions"
        ));
    }
    if frames
        .iter()
        .any(|frame| (frame.width(), frame.height()) != dimensions)
    {
        return Err(anyhow::anyhow!(
            "Animation: all frames must have identical dimensions"
        ));
    }
    Ok(dimensions)
}

pub fn save_gif_animation(
    frames: &[Surface],
    delays_ms: &[u32],
    path: &Path,
    looped: bool,
) -> anyhow::Result<()> {
    validate_frames(frames, delays_ms)?;
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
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
    }
    crate::atomic::write_atomic(path, &bytes)?;
    Ok(())
}

pub fn save_webp_animation(
    frames: &[Surface],
    delays_ms: &[u32],
    path: &Path,
    looped: bool,
) -> anyhow::Result<()> {
    validate_frames(frames, delays_ms)?;
    let dir = std::env::temp_dir().join(format!(
        "vpaint-webp-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    let output_temp = crate::external::TempPath::reserve(
        crate::external::target_directory(path),
        "animation",
        "webp",
    )?;
    let result = (|| -> anyhow::Result<()> {
        let mut command = std::process::Command::new("img2webp");
        command.arg("-loop").arg(if looped { "0" } else { "1" });
        for (index, (surface, delay)) in frames.iter().zip(delays_ms).enumerate() {
            let png = dir.join(format!("frame-{index:04}.png"));
            let doc = vpaint_core::Document::from_surface(surface.clone(), "frame");
            crate::save_image(&doc, &png)?;
            command.arg("-d").arg((*delay).max(10).to_string()).arg(png);
        }
        let status = command.arg("-o").arg(output_temp.path()).status()?;
        if !status.success() {
            return Err(anyhow::anyhow!("img2webp exited with {status}"));
        }
        crate::external::require_tool_output("img2webp", output_temp.path())?;
        let bytes = std::fs::read(output_temp.path())?;
        crate::atomic::write_atomic(path, &bytes)?;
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

    #[test]
    fn invalid_frames_do_not_replace_existing_animation() {
        let path = std::env::temp_dir().join(format!(
            "vpaint-invalid-animation-{}.gif",
            std::process::id()
        ));
        std::fs::write(&path, b"previous-animation").expect("existing");
        let zero = save_gif_animation(&[Surface::transparent(0, 0)], &[10], &path, false);
        assert!(zero.is_err());
        assert_eq!(
            std::fs::read(&path).expect("untouched"),
            b"previous-animation"
        );
        let mismatched = save_gif_animation(
            &[
                Surface::new(1, 1, vpaint_core::Rgba8::RED),
                Surface::new(2, 1, vpaint_core::Rgba8::BLUE),
            ],
            &[10, 10],
            &path,
            false,
        );
        assert!(mismatched.is_err());
        assert_eq!(
            std::fs::read(&path).expect("untouched"),
            b"previous-animation"
        );
        let _ = std::fs::remove_file(path);
    }
}

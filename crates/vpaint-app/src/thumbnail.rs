//! Thumbnailer-CLI: rendert eine Vorschau (Bilinear, max. Kantenlänge) eines
//! Bildes/Projekts/PDN in eine PNG-Datei. Wird ohne GUI und ohne
//! Single-Instance-Socket ausgeführt (siehe `main.rs`).

use std::path::Path;

use vpaint_core::surface::ResampleFilter;

/// Erlaubte Thumbnail-Größen (maximale Kantenlänge in Pixeln).
pub(crate) const MIN_THUMBNAIL_SIZE: u32 = 16;
pub(crate) const MAX_THUMBNAIL_SIZE: u32 = 1024;

/// Klemmt die gewünschte Maximalgröße auf 16..=1024.
pub(crate) fn sanitize_thumbnail_size(size: u32) -> u32 {
    size.clamp(MIN_THUMBNAIL_SIZE, MAX_THUMBNAIL_SIZE)
}

/// Zielmaße für eine Vorschau: Seitenverhältnis bleibt erhalten, die längere
/// Kante wird `max_side` (16..=1024) Pixel.
pub(crate) fn thumbnail_dimensions(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let max_side = sanitize_thumbnail_size(max_side);
    if width == 0 || height == 0 {
        return (1, 1);
    }
    let longest = width.max(height) as f32;
    let scale = max_side as f32 / longest;
    let scaled_width = (width as f32 * scale).round().max(1.0) as u32;
    let scaled_height = (height as f32 * scale).round().max(1.0) as u32;
    (
        scaled_width.min(max_side).max(1),
        scaled_height.min(max_side).max(1),
    )
}

/// `true`, wenn der Ausgabepfad auf `.png` endet (Thumbnailer-Vertrag).
pub(crate) fn is_png_output(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
}

/// Rendert ein Thumbnail nach `output` (atomar über `vpaint_io::save_image`).
pub(crate) fn render_thumbnail(input: &Path, output: &Path, max_side: u32) -> Result<(), String> {
    if !is_png_output(output) {
        return Err(format!(
            "Thumbnail-Ausgabe muss eine .png-Datei sein: {}",
            output.display()
        ));
    }
    let doc = crate::actions::load_document(input).map_err(|err| {
        format!(
            "Thumbnail: „{}“ konnte nicht geladen werden: {err:#}",
            input.display()
        )
    })?;
    let composite = doc.composite();
    let (width, height) = thumbnail_dimensions(composite.width(), composite.height(), max_side);
    let resized = composite.resampled(width, height, ResampleFilter::Bilinear);
    let mut thumbnail = vpaint_core::Document::new(width, height);
    thumbnail.active_layer_mut().surface = resized;
    thumbnail.name = output
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Thumbnail".to_owned());
    vpaint_io::save_image(&thumbnail, output).map_err(|err| {
        format!(
            "Thumbnail: „{}“ konnte nicht geschrieben werden: {err:#}",
            output.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::{Document, Rgba8, Surface, geom::Point};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vpaint-thumb-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn sample_document() -> Document {
        let mut doc = Document::new(40, 20);
        let mut surface = Surface::transparent(40, 20);
        for y in 0..20 {
            for x in 0..40 {
                let alpha = if x < 20 { 255 } else { 0 };
                surface.set(Point::new(x, y), Rgba8::new(10, 20, 30, alpha));
            }
        }
        doc.active_layer_mut().surface = surface;
        doc
    }

    #[test]
    fn dimensions_preserve_aspect_and_clamp() {
        assert_eq!(thumbnail_dimensions(200, 100, 64), (64, 32));
        assert_eq!(thumbnail_dimensions(100, 200, 64), (32, 64));
        assert_eq!(thumbnail_dimensions(10, 10, 64), (64, 64));
        assert_eq!(thumbnail_dimensions(0, 10, 64), (1, 1));
        assert_eq!(thumbnail_dimensions(2000, 1000, 9999), (1024, 512));
        assert_eq!(thumbnail_dimensions(2000, 1000, 1), (16, 8));
        assert_eq!(sanitize_thumbnail_size(0), MIN_THUMBNAIL_SIZE);
        assert_eq!(sanitize_thumbnail_size(5_000), MAX_THUMBNAIL_SIZE);
    }

    #[test]
    fn renders_png_thumbnail_with_alpha() {
        let dir = temp_dir("png");
        let input = dir.join("in.png");
        let output = dir.join("out.png");
        vpaint_io::save_image(&sample_document(), &input).expect("save input");
        render_thumbnail(&input, &output, 32).expect("thumbnail");
        let loaded = vpaint_io::load_image(&output).expect("load thumbnail");
        assert_eq!((loaded.width(), loaded.height()), (32, 16));
        let surface = loaded.composite();
        assert_eq!(surface.get(Point::new(2, 2)).map(|p| p.a), Some(255));
        assert_eq!(surface.get(Point::new(28, 2)).map(|p| p.a), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_project_and_pdn_thumbnails() {
        let dir = temp_dir("project");
        let project = dir.join("projekt.vpaint");
        vpaint_io::save_project(&sample_document(), &project).expect("save project");
        let project_png = dir.join("projekt.png");
        render_thumbnail(&project, &project_png, 48).expect("project thumbnail");
        assert!(vpaint_io::load_image(&project_png).is_ok());

        let pdn = dir.join("bild.pdn");
        vpaint_io::save_pdn(&sample_document(), &pdn).expect("save pdn");
        let pdn_png = dir.join("bild.png");
        render_thumbnail(&pdn, &pdn_png, 48).expect("pdn thumbnail");
        assert!(vpaint_io::load_image(&pdn_png).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errors_are_reported_without_panicking() {
        let dir = temp_dir("errors");
        let output = dir.join("out.png");
        assert!(render_thumbnail(&dir.join("fehlt.png"), &output, 32).is_err());
        let input = dir.join("in.png");
        vpaint_io::save_image(&sample_document(), &input).expect("save input");
        assert!(render_thumbnail(&input, &dir.join("out.jpg"), 32).is_err());
        assert!(!is_png_output(&dir.join("out.jpg")));
        assert!(is_png_output(&dir.join("out.PNG")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

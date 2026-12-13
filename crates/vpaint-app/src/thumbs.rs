//! Layer-Thumbnails für das Ebenen-Panel.
//!
//! Der Cache hält pro `LayerId` eine egui-Textur. Aufgefrischt wird nur, wenn
//! sich das Dokument geändert hat (GPU dirty / Load / New), nie pro Frame.

use std::collections::{HashMap, HashSet};

use eframe::egui;
use vpaint_core::{Document, Layer, LayerId, Surface, surface::ResampleFilter};

/// Maximale Kantenlänge eines Thumbnails in Pixeln.
pub(crate) const MAX_THUMBNAIL_SIZE: u32 = 48;

/// Cache: Layer-ID → Thumbnail-Textur.
#[derive(Default)]
pub(crate) struct ThumbnailCache {
    textures: HashMap<LayerId, egui::TextureHandle>,
}

impl ThumbnailCache {
    pub(crate) fn get(&self, id: LayerId) -> Option<&egui::TextureHandle> {
        self.textures.get(&id)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.textures.len()
    }

    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        self.textures.clear();
    }
}

/// Aspect-treue Thumbnail-Maße (längere Kante ≤ 48, beide ≥ 1).
/// Eine leere Surface (0-Größe) liefert `(0, 0)`.
pub(crate) fn thumbnail_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let longest = width.max(height);
    if longest <= MAX_THUMBNAIL_SIZE {
        return (width, height);
    }
    let scale = f64::from(MAX_THUMBNAIL_SIZE) / f64::from(longest);
    let scaled_width = (f64::from(width) * scale).round().max(1.0) as u32;
    let scaled_height = (f64::from(height) * scale).round().max(1.0) as u32;
    (scaled_width.max(1), scaled_height.max(1))
}

/// Baut das Thumbnail als unmultipliziertes RGBA-Bild (bilinear verkleinert).
pub(crate) fn thumbnail_image(surface: &Surface) -> Option<egui::ColorImage> {
    let (width, height) = thumbnail_dimensions(surface.width(), surface.height());
    if width == 0 || height == 0 {
        return None;
    }
    let thumb = if (width, height) == (surface.width(), surface.height()) {
        surface.clone()
    } else {
        surface.resampled(width, height, ResampleFilter::Bilinear)
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        thumb.as_bytes(),
    ))
}

/// Sammelt (Layer-ID, Surface) für alle sichtbaren Baumzeilen: Top-Level,
/// Gruppen-Composite aus `render_layers()` und Gruppen-Kinder.
fn thumbnail_sources<'a>(doc: &'a Document, rendered: &'a [Layer]) -> Vec<(LayerId, &'a Surface)> {
    let mut sources = Vec::with_capacity(doc.layers().len());
    for (top, layer) in doc.layers().iter().enumerate() {
        if layer.is_group() {
            // Gruppen-Thumbnail = composite der Kinder (aus render_layers()).
            if let Some(synthetic) = rendered.get(top) {
                sources.push((layer.id, &synthetic.surface));
            }
            for child in layer.children() {
                sources.push((child.id, &child.surface));
            }
        } else {
            sources.push((layer.id, &layer.surface));
        }
    }
    sources
}

/// Aktualisiert den Cache aus dem Dokument und entfernt veraltete IDs.
///
/// Nur aufrufen, wenn sich das Dokument geändert hat (GPU dirty, Load, New).
pub(crate) fn refresh_thumbnail_cache(
    ctx: &egui::Context,
    doc: &Document,
    cache: &mut ThumbnailCache,
) {
    let rendered = doc.render_layers();
    let sources = thumbnail_sources(doc, &rendered);
    let mut keep: HashSet<LayerId> = HashSet::with_capacity(sources.len());
    for (id, surface) in sources {
        let Some(image) = thumbnail_image(surface) else {
            continue;
        };
        keep.insert(id);
        let size = [image.size[0], image.size[1]];
        match cache.textures.get_mut(&id) {
            Some(texture) if texture.size() == size => {
                texture.set(image, egui::TextureOptions::LINEAR);
            }
            Some(texture) => {
                *texture = ctx.load_texture(
                    format!("vpaint-layer-thumb-{id}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
            }
            None => {
                cache.textures.insert(
                    id,
                    ctx.load_texture(
                        format!("vpaint-layer-thumb-{id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    ),
                );
            }
        }
    }
    cache.textures.retain(|id, _| keep.contains(id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::{Rgba8, geom::Point};

    #[test]
    fn thumbnail_dimensions_keep_aspect_and_clamp() {
        assert_eq!(thumbnail_dimensions(100, 50), (48, 24));
        assert_eq!(thumbnail_dimensions(50, 100), (24, 48));
        assert_eq!(thumbnail_dimensions(48, 48), (48, 48));
        assert_eq!(thumbnail_dimensions(40, 20), (40, 20));
        assert_eq!(thumbnail_dimensions(1, 1), (1, 1));
        assert_eq!(thumbnail_dimensions(1000, 1), (48, 1));
        assert_eq!(thumbnail_dimensions(16384, 8192), (48, 24));
        // 0-Größe wird abgelehnt (Platzhalter im UI).
        assert_eq!(thumbnail_dimensions(0, 10), (0, 0));
        assert_eq!(thumbnail_dimensions(10, 0), (0, 0));
        assert_eq!(thumbnail_dimensions(0, 0), (0, 0));
    }

    #[test]
    fn thumbnail_image_downscales_bilinearly() {
        let mut surface = Surface::transparent(100, 50);
        surface.fill(Rgba8::opaque(10, 20, 30));
        let image = thumbnail_image(&surface).expect("thumbnail");
        assert_eq!(image.size, [48, 24]);
        assert_eq!(image.pixels.len(), 48 * 24);
        assert_eq!(
            image.pixels[0],
            egui::Color32::from_rgba_unmultiplied(10, 20, 30, 255)
        );

        // Kleine Bilder werden nicht hochskaliert.
        let small = Surface::new(40, 20, Rgba8::opaque(1, 2, 3));
        let image = thumbnail_image(&small).expect("thumbnail");
        assert_eq!(image.size, [40, 20]);

        // 0-Größe -> None (kein Panic).
        let empty = Surface::new(0, 0, Rgba8::BLACK);
        assert!(thumbnail_image(&empty).is_none());
    }

    #[test]
    fn cache_refreshes_and_removes_stale_ids() {
        let ctx = egui::Context::default();
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        let extra = doc.add_layer("Extra");
        doc.layers_mut()[extra]
            .surface
            .fill(Rgba8::opaque(200, 100, 50));
        let mut cache = ThumbnailCache::default();

        refresh_thumbnail_cache(&ctx, &doc, &mut cache);
        assert_eq!(cache.len(), doc.layers().len());
        let id = doc.layers()[0].id;
        let texture = cache.get(id).expect("thumbnail for first layer");
        assert_eq!(texture.size(), [8, 8]);
        // Gruppen-/Kind-Surfaces können größer sein: Thumbnail bleibt ≤ 48.
        assert!(cache.get(doc.layers()[1].id).is_some());

        // Weniger Layer -> veraltete ID wird entfernt.
        let mut reduced = Document::new(8, 8);
        reduced.active_layer_mut().surface.fill(Rgba8::BLACK);
        refresh_thumbnail_cache(&ctx, &reduced, &mut cache);
        assert_eq!(cache.len(), 1);
        assert!(cache.get(doc.layers()[1].id).is_none());
        assert!(cache.get(reduced.layers()[0].id).is_some());

        // Clear leert den Cache.
        cache.clear();
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn cache_includes_group_composite_and_children() {
        let ctx = egui::Context::default();
        let mut doc = Document::new(6, 6);
        let group = doc.add_group("Gruppe");
        let child = doc.add_layer_to_group(group, "Kind").expect("child");
        doc.layers_mut()[group].children_mut()[child]
            .surface
            .fill(Rgba8::opaque(1, 2, 3));
        let mut cache = ThumbnailCache::default();
        refresh_thumbnail_cache(&ctx, &doc, &mut cache);
        assert!(cache.get(doc.layers()[group].id).is_some());
        assert!(cache.get(doc.layers()[group].children()[0].id).is_some());
    }

    #[test]
    fn thumbnail_texture_updates_in_place_for_same_size() {
        let ctx = egui::Context::default();
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut().surface.fill(Rgba8::opaque(1, 2, 3));
        let mut cache = ThumbnailCache::default();
        refresh_thumbnail_cache(&ctx, &doc, &mut cache);
        let id = doc.layers()[0].id;
        let first = cache.get(id).map(|t| t.id());

        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::opaque(9, 9, 9));
        refresh_thumbnail_cache(&ctx, &doc, &mut cache);
        let second = cache.get(id).map(|t| t.id());
        assert_eq!(first, second, "gleiche ID/Textur wird wiederverwendet");
    }
}

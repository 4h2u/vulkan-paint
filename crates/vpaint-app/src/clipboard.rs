//! Zwischenablage: Konvertierung zwischen Layer-Surfaces und RGBA-Bilddaten
//! sowie Copy/Paste-Helfer.
//!
//! Die eigentliche System-Zwischenablage läuft über `arboard`; die Konvertierung
//! und das Maskieren/Clippen sind hier als testbare, UI-freie Helfer umgesetzt.

use std::borrow::Cow;

use vpaint_core::{Document, Rgba8, Selection, Surface, geom::Point};

/// RGBA8-Bild für die Zwischenablage (testbar, ohne System-Zugriff).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Straight-alpha RGBA8, row-major, exakt `width * height * 4` Bytes.
    pub(crate) bytes: Vec<u8>,
}

impl ClipboardImage {
    pub(crate) fn new(width: usize, height: usize, bytes: Vec<u8>) -> Option<Self> {
        let image = Self {
            width,
            height,
            bytes,
        };
        image.validate().then_some(image)
    }

    pub(crate) fn validate(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self
                .width
                .checked_mul(self.height)
                .is_some_and(|pixels| pixels.checked_mul(4) == Some(self.bytes.len()))
    }

    /// Konvertiert in `arboard::ImageData` (Kopie der Bytes, owned).
    pub(crate) fn to_arboard(&self) -> Option<arboard::ImageData<'static>> {
        if !self.validate() {
            return None;
        }
        Some(arboard::ImageData {
            width: self.width,
            height: self.height,
            bytes: Cow::Owned(self.bytes.clone()),
        })
    }

    /// Konvertiert aus `arboard::ImageData`, validiert die Länge.
    pub(crate) fn from_arboard(image: &arboard::ImageData<'_>) -> Option<Self> {
        Self::new(image.width, image.height, image.bytes.to_vec())
    }
}

/// Kopiert eine Surface (optional auf Selection-Bounds beschränkt und mit der
/// Coverage multipliziert) in ein [`ClipboardImage`].
///
/// * Ohne Selection: die ganze Surface.
/// * Mit Selection: Bounding-Box; Alpha jedes Pixels wird mit der Coverage
///   multipliziert (weiche Kanten bleiben erhalten).
/// * Leere Selection oder leere Surface: `None` (nichts zu kopieren).
pub(crate) fn copy_surface(
    surface: &Surface,
    selection: Option<&Selection>,
) -> Option<ClipboardImage> {
    let bounds = match selection {
        Some(selection) => selection.bounds()?,
        None => surface.bounds(),
    };
    if bounds.is_empty() {
        return None;
    }
    let width = bounds.width as usize;
    let height = bounds.height as usize;
    let mut bytes = Vec::with_capacity(width * height * 4);
    for y in 0..bounds.height as i32 {
        for x in 0..bounds.width as i32 {
            let point = Point::new(bounds.x + x, bounds.y + y);
            let pixel = surface.get(point).unwrap_or(Rgba8::TRANSPARENT);
            let coverage = selection.map_or(255u8, |mask| mask.coverage(point));
            let alpha = (u16::from(pixel.a) * u16::from(coverage) / 255) as u8;
            bytes.extend_from_slice(&[pixel.r, pixel.g, pixel.b, alpha]);
        }
    }
    ClipboardImage::new(width, height, bytes)
}

/// Baut aus einem Clipboard-Bild eine neue, transparente Dokument-Surface und
/// kopiert das Bild oben links hinein (größere Bilder werden geclippt).
pub(crate) fn paste_surface(
    image: &ClipboardImage,
    doc_width: u32,
    doc_height: u32,
) -> Option<Surface> {
    if !image.validate() || doc_width == 0 || doc_height == 0 {
        return None;
    }
    let mut surface = Surface::transparent(doc_width, doc_height);
    let copy_width = image.width.min(doc_width as usize);
    let copy_height = image.height.min(doc_height as usize);
    for y in 0..copy_height {
        for x in 0..copy_width {
            let index = (y * image.width + x) * 4;
            let color = Rgba8::new(
                image.bytes[index],
                image.bytes[index + 1],
                image.bytes[index + 2],
                image.bytes[index + 3],
            );
            surface.set(Point::new(x as i32, y as i32), color);
        }
    }
    Some(surface)
}

/// Zentriert das Clipboard-Bild in eine transparente Dokument-Surface; größere
/// Bilder werden an den Rändern geclippt (negative Offsets).
pub(crate) fn paste_surface_centered(
    image: &ClipboardImage,
    doc_width: u32,
    doc_height: u32,
) -> Option<Surface> {
    if !image.validate() || doc_width == 0 || doc_height == 0 {
        return None;
    }
    let mut surface = Surface::transparent(doc_width, doc_height);
    let offset_x = (i64::from(doc_width) - image.width as i64) / 2;
    let offset_y = (i64::from(doc_height) - image.height as i64) / 2;
    let start_x = offset_x.max(0);
    let start_y = offset_y.max(0);
    let end_x = (offset_x + image.width as i64).min(i64::from(doc_width));
    let end_y = (offset_y + image.height as i64).min(i64::from(doc_height));
    for y in start_y..end_y {
        for x in start_x..end_x {
            let src_x = (x - offset_x) as usize;
            let src_y = (y - offset_y) as usize;
            let index = (src_y * image.width + src_x) * 4;
            let color = Rgba8::new(
                image.bytes[index],
                image.bytes[index + 1],
                image.bytes[index + 2],
                image.bytes[index + 3],
            );
            surface.set(Point::new(x as i32, y as i32), color);
        }
    }
    Some(surface)
}

/// Erzeugt ein neues Dokument aus einem Clipboard-Bild (1:1, neue Ebene).
pub(crate) fn document_from_image(image: &ClipboardImage) -> Option<Document> {
    if !image.validate() {
        return None;
    }
    let width = image.width as u32;
    let height = image.height as u32;
    let surface = paste_surface(image, width, height)?;
    let mut document = Document::new(width, height);
    document.name = "Eingefügt".to_owned();
    document.active_layer_mut().surface = surface;
    document.active_layer_mut().name = "Eingefügt".to_owned();
    Some(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::geom::Rect;

    #[test]
    fn clipboard_image_validates_dimensions() {
        assert!(ClipboardImage::new(2, 2, vec![0; 16]).is_some());
        assert!(ClipboardImage::new(0, 2, Vec::new()).is_none());
        assert!(ClipboardImage::new(2, 0, Vec::new()).is_none());
        assert!(ClipboardImage::new(2, 2, vec![0; 15]).is_none());
        assert!(ClipboardImage::new(2, 2, vec![0; 17]).is_none());
        // Overflow-sicher.
        assert!(ClipboardImage::new(usize::MAX, 2, vec![0; 8]).is_none());
    }

    #[test]
    fn arboard_roundtrip_preserves_pixels() {
        let image = ClipboardImage::new(
            2,
            1,
            vec![
                255, 0, 0, 255, // rot
                0, 255, 0, 128, // halbtransparent grün
            ],
        )
        .expect("valid");
        let arboard = image.to_arboard().expect("convert");
        assert_eq!(arboard.width, 2);
        assert_eq!(arboard.height, 1);
        let back = ClipboardImage::from_arboard(&arboard).expect("back");
        assert_eq!(back, image);
        // Ungültige Länge wird abgelehnt.
        let broken = arboard::ImageData {
            width: 4,
            height: 4,
            bytes: Cow::Owned(vec![0; 8]),
        };
        assert!(ClipboardImage::from_arboard(&broken).is_none());
    }

    #[test]
    fn copy_without_selection_copies_whole_surface() {
        let mut surface = Surface::new(3, 2, Rgba8::new(10, 20, 30, 40));
        surface.set(Point::new(0, 0), Rgba8::opaque(1, 2, 3));
        let image = copy_surface(&surface, None).expect("copy");
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!(image.bytes.len(), 3 * 2 * 4);
        assert_eq!(&image.bytes[0..4], &[1, 2, 3, 255]);
        // Zweites Pixel behält Straight-Alpha.
        assert_eq!(&image.bytes[4..8], &[10, 20, 30, 40]);
    }

    #[test]
    fn copy_with_selection_uses_bounds_and_coverage() {
        let mut surface = Surface::new(6, 6, Rgba8::BLACK);
        surface.set(Point::new(2, 2), Rgba8::WHITE);
        let selection = Selection::rectangle(6, 6, Rect::new(2, 2, 2, 2));
        let image = copy_surface(&surface, Some(&selection)).expect("copy");
        assert_eq!((image.width, image.height), (2, 2));
        // Erstes Pixel ist das weiße Surface-Pixel.
        assert_eq!(&image.bytes[0..4], &[255, 255, 255, 255]);

        // Ellipse liefert weiche Coverage -> Alpha zwischen 0 und 255 an Kanten.
        let ellipse = Selection::ellipse(6, 6, Rect::new(1, 1, 4, 4));
        let soft = copy_surface(&surface, Some(&ellipse)).expect("copy ellipse");
        let has_partial_alpha = soft
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] > 0 && pixel[3] < 255);
        assert!(has_partial_alpha, "erwartete weiche Alpha-Kante");
    }

    #[test]
    fn copy_with_empty_selection_is_none() {
        let surface = Surface::new(4, 4, Rgba8::BLACK);
        let empty = Selection::empty(4, 4);
        assert!(copy_surface(&surface, Some(&empty)).is_none());
    }

    #[test]
    fn paste_places_top_left_and_keeps_document_size() {
        let image = ClipboardImage::new(
            2,
            2,
            vec![
                255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
            ],
        )
        .expect("valid");
        let surface = paste_surface(&image, 5, 4).expect("paste");
        assert_eq!((surface.width(), surface.height()), (5, 4));
        assert_eq!(
            surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(255, 0, 0))
        );
        assert_eq!(
            surface.get(Point::new(1, 1)),
            Some(Rgba8::opaque(255, 0, 0))
        );
        assert_eq!(surface.get(Point::new(2, 0)), Some(Rgba8::TRANSPARENT));
        assert_eq!(surface.get(Point::new(4, 3)), Some(Rgba8::TRANSPARENT));
    }

    #[test]
    fn paste_clips_oversized_images() {
        // 4x4-Bild, davon nur ein Pixel rot, Rest blau; Canvas 2x3.
        let mut bytes = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                if x == 1 && y == 1 {
                    bytes.extend_from_slice(&[255, 0, 0, 255]);
                } else {
                    bytes.extend_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        let image = ClipboardImage::new(4, 4, bytes).expect("valid");
        let surface = paste_surface(&image, 2, 3).expect("paste");
        assert_eq!((surface.width(), surface.height()), (2, 3));
        assert_eq!(
            surface.get(Point::new(1, 1)),
            Some(Rgba8::opaque(255, 0, 0))
        );
        assert_eq!(
            surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(0, 0, 255))
        );
    }

    #[test]
    fn copy_paste_roundtrip_is_identity() {
        let mut surface = Surface::transparent(4, 3);
        surface.set(Point::new(1, 2), Rgba8::opaque(9, 8, 7).with_alpha(128));
        let image = copy_surface(&surface, None).expect("copy");
        let pasted = paste_surface(&image, 4, 3).expect("paste");
        assert_eq!(pasted, surface);
    }

    #[test]
    fn paste_rejects_invalid_images_and_zero_canvas() {
        let image = ClipboardImage::new(2, 2, vec![0; 16]).expect("valid");
        assert!(paste_surface(&image, 0, 4).is_none());
        assert!(paste_surface(&image, 4, 0).is_none());
        let broken = ClipboardImage {
            width: 2,
            height: 2,
            bytes: vec![0; 3],
        };
        assert!(paste_surface(&broken, 4, 4).is_none());
    }
    fn sample_image(width: usize, height: usize) -> ClipboardImage {
        let mut bytes = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                bytes.extend_from_slice(&[x as u8, y as u8, 77, 255]);
            }
        }
        ClipboardImage::new(width, height, bytes).expect("image")
    }

    #[test]
    fn centered_paste_places_and_clips_correctly() {
        // Kleineres Bild: zentriert auf (3,2) in 10×6.
        let image = sample_image(4, 2);
        let surface = paste_surface_centered(&image, 10, 6).expect("paste");
        assert_eq!(
            surface.get(Point::new(3, 2)).map(|p| (p.r, p.g)),
            Some((0, 0))
        );
        assert_eq!(
            surface.get(Point::new(6, 3)).map(|p| (p.r, p.g)),
            Some((3, 1))
        );
        assert_eq!(
            surface.get(Point::new(2, 2)).map(|p| p.a),
            Some(0),
            "links neben dem Bild transparent"
        );
        assert_eq!(
            surface.get(Point::new(7, 4)).map(|p| p.a),
            Some(0),
            "rechts/unten transparent"
        );

        // Größeres Bild: negative Offsets, Ränder werden geclippt.
        let big = sample_image(6, 4);
        let clipped = paste_surface_centered(&big, 3, 2).expect("paste");
        // offset = ((3-6)/2, (2-4)/2) = (-1,-1) [trunc] -> Quelle (1,1) oben links.
        assert_eq!(
            clipped.get(Point::new(0, 0)).map(|p| (p.r, p.g)),
            Some((1, 1))
        );
        assert_eq!(
            clipped.get(Point::new(0, 1)).map(|p| (p.r, p.g)),
            Some((1, 2))
        );
        assert!(paste_surface_centered(&image, 0, 4).is_none());
    }

    #[test]
    fn document_from_image_has_name_and_pixels() {
        let image = sample_image(3, 2);
        let doc = document_from_image(&image).expect("document");
        assert_eq!((doc.width(), doc.height()), (3, 2));
        assert_eq!(doc.name, "Eingefügt");
        assert_eq!(doc.active_layer().name, "Eingefügt");
        assert_eq!(
            doc.active_layer()
                .surface
                .get(Point::new(2, 1))
                .map(|p| (p.r, p.g)),
            Some((2, 1))
        );
        let invalid = ClipboardImage {
            width: 2,
            height: 2,
            bytes: vec![0; 3],
        };
        assert!(document_from_image(&invalid).is_none());
    }
}

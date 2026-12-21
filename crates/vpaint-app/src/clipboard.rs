//! Zwischenablage: Konvertierung zwischen Layer-Surfaces und RGBA-Bilddaten
//! sowie Copy/Paste-Helfer.
//!
//! Die eigentliche System-Zwischenablage läuft über `arboard`; die Konvertierung
//! und das Maskieren/Clippen sind hier als testbare, UI-freie Helfer umgesetzt.

use std::borrow::Cow;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use vpaint_core::{
    Document, Rgba8, Selection, Surface,
    geom::{Point, Rect},
};

/// RGBA8-Bild für die Zwischenablage (testbar, ohne System-Zugriff).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Straight-alpha RGBA8, row-major, exakt `width * height * 4` Bytes.
    pub(crate) bytes: Vec<u8>,
}

/// vkpaint-interne Entsprechung von Paint.NETs `MaskedBitmap`: Das externe
/// RGBA-Bild bleibt interoperabel, während die ursprüngliche Coverage-Geometrie
/// für ein erneutes Einfügen in derselben Anwendung erhalten bleibt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardCopy {
    pub(crate) image: ClipboardImage,
    /// `None` entspricht Copy ohne Auswahl: volle Layer bei Dokumentursprung.
    pub(crate) selection: Option<Selection>,
}

impl ClipboardCopy {
    pub(crate) fn new(image: ClipboardImage, selection: Option<Selection>) -> Option<Self> {
        if selection
            .as_ref()
            .is_some_and(|selection| selection.bounds().is_none())
        {
            return None;
        }
        Some(Self { image, selection })
    }

    pub(crate) fn source_bounds(&self) -> Rect {
        self.selection
            .as_ref()
            .and_then(|selection| selection.bounds())
            .unwrap_or(Rect::new(
                0,
                0,
                self.image.width.min(u32::MAX as usize) as u32,
                self.image.height.min(u32::MAX as usize) as u32,
            ))
    }
}

fn contains_rect(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

/// Paint.NETs Paste-Offset aus `PasteImageAction.PerformActionImpl`:
/// sichtbare Masken bleiben am Ort; unsichtbare werden minimal in Viewport und
/// Dokument geholt. Es gibt weder aktive-Auswahl-Positionierung noch Centering.
pub(crate) fn paste_offset(source: Rect, document: Rect, visible: Rect) -> Point {
    if contains_rect(visible, source) {
        return Point::ZERO;
    }

    let mut dx = if source.x < visible.x {
        visible.x.saturating_sub(source.x)
    } else if source.right() > visible.right() {
        visible.right().saturating_sub(source.right())
    } else {
        0
    };
    let mut dy = if source.y < visible.y {
        visible.y.saturating_sub(source.y)
    } else if source.bottom() > visible.bottom() {
        visible.bottom().saturating_sub(source.bottom())
    } else {
        0
    };

    let mut candidate = source.translate(dx, dy);
    if candidate.x < 0 {
        dx = dx.saturating_sub(candidate.x);
    }
    if candidate.y < 0 {
        dy = dy.saturating_sub(candidate.y);
    }
    candidate = source.translate(dx, dy);
    if contains_rect(document, candidate) {
        return Point::new(dx, dy);
    }
    if candidate.right() > document.right() {
        dx = dx.saturating_sub((candidate.right() - document.right()).min(candidate.x));
    }
    if candidate.bottom() > document.bottom() {
        dy = dy.saturating_sub((candidate.bottom() - document.bottom()).min(candidate.y));
    }
    Point::new(dx, dy)
}

/// Rekonstruiert die Paste-Selection in Ziel-Dokumentgröße. Interne Masken
/// werden mit demselben Offset wie die Pixel verschoben; externe Bilder sind
/// ein Rechteck über ihren vollständigen Bounds.
pub(crate) fn pasted_selection(
    copied: Option<&ClipboardCopy>,
    image: &ClipboardImage,
    at: Point,
    width: u32,
    height: u32,
) -> Selection {
    let mut selection = Selection::empty(width, height);
    if let Some(source) = copied.and_then(|copied| copied.selection.as_ref()) {
        let Some(bounds) = source.bounds() else {
            return selection;
        };
        let dx = at.x.saturating_sub(bounds.x);
        let dy = at.y.saturating_sub(bounds.y);
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                let coverage = source.coverage(Point::new(x, y));
                if coverage != 0 {
                    selection.set_coverage(
                        Point::new(x.saturating_add(dx), y.saturating_add(dy)),
                        coverage,
                    );
                }
            }
        }
    } else {
        selection.add_rect(Rect::new(
            at.x,
            at.y,
            image.width.min(u32::MAX as usize) as u32,
            image.height.min(u32::MAX as usize) as u32,
        ));
    }
    selection
}

/// Kopiert eine Selection ohne Versatz in die Ziel-Dokumentgröße. Dies ist der
/// Selection-only-Pfad; Pixel werden nicht gespeichert oder verändert.
pub(crate) fn selection_in_document(source: &Selection, width: u32, height: u32) -> Selection {
    if source.width() == width && source.height() == height {
        return source.clone();
    }
    let mut out = Selection::empty(width, height);
    for y in 0..source.height() as i32 {
        for x in 0..source.width() as i32 {
            let coverage = source.coverage(Point::new(x, y));
            if coverage != 0 {
                out.set_coverage(Point::new(x, y), coverage);
            }
        }
    }
    out
}

impl ClipboardImage {
    fn dimensions_within_budget(width: usize, height: usize) -> bool {
        width > 0
            && height > 0
            && width <= vpaint_io::MAX_IMAGE_DIMENSION as usize
            && height <= vpaint_io::MAX_IMAGE_DIMENSION as usize
            && width
                .checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(4))
                .is_some_and(|bytes| bytes as u64 <= vpaint_io::MAX_DECODED_BYTES)
    }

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
            && Self::dimensions_within_budget(self.width, self.height)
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
        if !Self::dimensions_within_budget(image.width, image.height)
            || image
                .width
                .checked_mul(image.height)
                .and_then(|pixels| pixels.checked_mul(4))
                != Some(image.bytes.len())
        {
            return None;
        }
        Self::new(image.width, image.height, image.bytes.to_vec())
    }

    pub(crate) fn from_dynamic(image: image::DynamicImage) -> Option<Self> {
        if !Self::dimensions_within_budget(image.width() as usize, image.height() as usize) {
            return None;
        }
        let rgba = image.to_rgba8();
        Self::new(
            rgba.width() as usize,
            rgba.height() as usize,
            rgba.into_raw(),
        )
    }

    pub(crate) fn from_encoded(bytes: &[u8]) -> Option<Self> {
        let reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let format = reader.format()?;
        let (width, height) = reader.into_dimensions().ok()?;
        if !Self::dimensions_within_budget(width as usize, height as usize) {
            return None;
        }
        let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(width);
        limits.max_image_height = Some(height);
        limits.max_alloc = Some(vpaint_io::MAX_DECODED_BYTES);
        reader.limits(limits);
        let decoded = reader.decode().ok()?;
        if decoded.width() != width || decoded.height() != height {
            return None;
        }
        Self::from_dynamic(decoded)
    }

    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        let reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let format = reader.format()?;
        let (width, height) = reader.into_dimensions().ok()?;
        if !Self::dimensions_within_budget(width as usize, height as usize) {
            return None;
        }
        let mut reader = image::ImageReader::with_format(
            std::io::BufReader::new(std::fs::File::open(path).ok()?),
            format,
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(width);
        limits.max_image_height = Some(height);
        limits.max_alloc = Some(vpaint_io::MAX_DECODED_BYTES);
        reader.limits(limits);
        let decoded = reader.decode().ok()?;
        if decoded.width() != width || decoded.height() != height {
            return None;
        }
        Self::from_dynamic(decoded)
    }
}

/// Akzeptiert einen lokalen Pfad oder eine file://-URI aus Text/Drop-Metadaten.
/// HTTP(S)-URLs werden bewusst nicht stillschweigend aus dem Netz geladen.
pub(crate) fn local_path_from_text(text: &str) -> Option<PathBuf> {
    let text = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let encoded = if let Some(uri) = text.strip_prefix("file://") {
        uri.strip_prefix("localhost").unwrap_or(uri)
    } else if text.contains("://") {
        return None;
    } else {
        text
    };
    if encoded.is_empty() || !encoded.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(encoded.len());
    let raw = encoded.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' {
            if index + 2 >= raw.len() {
                return None;
            }
            let hex = std::str::from_utf8(&raw[index + 1..index + 3]).ok()?;
            let byte = u8::from_str_radix(hex, 16).ok()?;
            if byte == 0 {
                return None;
            }
            bytes.push(byte);
            index += 3;
        } else {
            bytes.push(raw[index]);
            index += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(bytes).ok()?))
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

/// Wandelt ein Clipboard-Bild in eine kompakte Surface um (1 px Bild = 1 px
/// Surface, kein Dokument-Rahmen). Basis für Paste und New-Image.
pub(crate) fn image_to_surface(image: &ClipboardImage) -> Option<Surface> {
    if !image.validate() {
        return None;
    }
    let mut surface = Surface::transparent(image.width as u32, image.height as u32);
    for y in 0..image.height {
        for x in 0..image.width {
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

/// Erzeugt ein neues Dokument aus einem Clipboard-Bild (1:1, neue Ebene).
pub(crate) fn document_from_image(image: &ClipboardImage) -> Option<Document> {
    if !image.validate() {
        return None;
    }
    let width = image.width as u32;
    let height = image.height as u32;
    let surface = paste_surface(image, width, height)?;
    let mut document = Document::new(width, height);
    document.name = "Pasted".to_owned();
    document.active_layer_mut().surface = surface;
    document.active_layer_mut().name = "Pasted".to_owned();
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
    fn internal_copy_tracks_source_bounds_and_pastes_the_soft_mask() {
        let image = ClipboardImage::new(2, 2, vec![255; 16]).expect("image");
        let mut source = Selection::empty(8, 8);
        source.set_coverage(Point::new(4, 5), 127);
        source.set_coverage(Point::new(5, 6), 255);
        let copied = ClipboardCopy::new(image.clone(), Some(source)).expect("copy");
        assert_eq!(copied.source_bounds(), Rect::new(4, 5, 2, 2));

        let pasted = pasted_selection(Some(&copied), &image, Point::new(1, 1), 8, 8);
        assert_eq!(pasted.bounds(), Some(Rect::new(1, 1, 2, 2)));
        assert_eq!(pasted.coverage(Point::new(1, 1)), 127);
        assert_eq!(pasted.coverage(Point::new(2, 2)), 255);
        assert_eq!(pasted.pixel_count(), 2);

        let external = pasted_selection(None, &image, Point::new(3, 2), 8, 8);
        assert_eq!(external.bounds(), Some(Rect::new(3, 2, 2, 2)));
        assert_eq!(external.pixel_count(), 4);
    }

    #[test]
    fn paste_offset_preserves_visible_origin_and_recovers_offscreen_content() {
        let document = Rect::new(0, 0, 20, 20);
        let visible = Rect::new(2, 3, 10, 10);
        let source = Rect::new(4, 5, 2, 2);
        assert_eq!(paste_offset(source, document, visible), Point::ZERO);
        assert_eq!(
            paste_offset(Rect::new(14, 8, 2, 2), document, visible),
            Point::new(-4, 0),
            "right edge moves to the visible right edge"
        );
        assert_eq!(
            paste_offset(Rect::new(-4, 0, 2, 2), document, visible),
            Point::new(6, 3),
            "left/top moves into view, never to a negative coordinate"
        );
        assert_eq!(
            paste_offset(Rect::new(18, 18, 4, 4), document, visible),
            Point::new(-10, -9),
            "visible right/bottom is followed by the canvas clamp"
        );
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
    fn document_from_image_has_name_and_pixels() {
        let image = sample_image(3, 2);
        let doc = document_from_image(&image).expect("document");
        assert_eq!((doc.width(), doc.height()), (3, 2));
        assert_eq!(doc.name, "Pasted");
        assert_eq!(doc.active_layer().name, "Pasted");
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

    #[test]
    fn local_paths_and_file_uris_are_decoded() {
        assert_eq!(
            local_path_from_text("/tmp/a picture.png"),
            Some(PathBuf::from("/tmp/a picture.png"))
        );
        assert_eq!(
            local_path_from_text("file:///tmp/a%20picture.png\n"),
            Some(PathBuf::from("/tmp/a picture.png"))
        );
        assert_eq!(
            local_path_from_text("file://localhost/tmp/%E2%9C%93.png"),
            Some(PathBuf::from("/tmp/✓.png"))
        );
        assert_eq!(local_path_from_text("https://example.com/a.png"), None);
        assert_eq!(local_path_from_text("relative/a.png"), None);
        assert_eq!(local_path_from_text("file:///tmp/%00.png"), None);
    }

    #[test]
    fn encoded_drop_bytes_decode_as_rgba() {
        let rgba = image::RgbaImage::from_raw(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 128])
            .expect("source pixels");
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut encoded, image::ImageFormat::Png)
            .expect("encode PNG");
        let decoded = ClipboardImage::from_encoded(encoded.get_ref()).expect("decode PNG");
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.bytes, vec![1, 2, 3, 255, 4, 5, 6, 128]);
    }

    #[test]
    fn oversized_clipboard_sources_are_rejected_before_decode_or_copy() {
        assert!(
            ClipboardImage::new(vpaint_io::MAX_IMAGE_DIMENSION as usize + 1, 1, Vec::new())
                .is_none()
        );
        assert!(
            ClipboardImage::new(
                vpaint_io::MAX_IMAGE_DIMENSION as usize,
                vpaint_io::MAX_IMAGE_DIMENSION as usize,
                Vec::new(),
            )
            .is_none()
        );
        let raw = arboard::ImageData {
            width: vpaint_io::MAX_IMAGE_DIMENSION as usize + 1,
            height: 1,
            bytes: Cow::Borrowed(&[]),
        };
        assert!(ClipboardImage::from_arboard(&raw).is_none());

        let mut qoi = Vec::new();
        qoi.extend_from_slice(b"qoif");
        qoi.extend_from_slice(&(vpaint_io::MAX_IMAGE_DIMENSION + 1).to_be_bytes());
        qoi.extend_from_slice(&1u32.to_be_bytes());
        qoi.extend_from_slice(&[4, 0]);
        assert!(ClipboardImage::from_encoded(&qoi).is_none());
    }
}

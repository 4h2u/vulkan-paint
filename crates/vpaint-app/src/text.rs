//! Text-Rasterisierung für das Text-Werkzeug.
//!
//! Nutzt `fontdue` mit der eingebetteten DejaVu Sans
//! (`assets/DejaVuSans.ttf`, siehe `assets/LICENSES.txt`). Das Layout ist
//! bewusst UI-frei und headless testbar: [`layout_text`] berechnet Zeilen und
//! Glyphenpositionen, [`render_text`] stempelt sie mit Straight-Alpha über
//! `blend_over` in eine Surface (Selection-Coverage und Clipping inklusive).

use std::sync::OnceLock;

use vpaint_core::{
    Rgba8, Selection, Surface,
    blend::{BlendMode, blend_over},
    geom::Point,
};

/// Eingebettete Schrift (DejaVu Sans, 759 KiB).
const FONT_BYTES: &[u8] = include_bytes!("../../../assets/DejaVuSans.ttf");

/// Kleinste/große unterstützte Schriftgröße in Pixeln.
pub(crate) const MIN_TEXT_SIZE: f32 = 4.0;
pub(crate) const MAX_TEXT_SIZE: f32 = 512.0;

/// Lädt die eingebettete Schrift einmalig.
fn font() -> Option<&'static fontdue::Font> {
    static FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    FONT.get_or_init(|| {
        fontdue::Font::from_bytes(FONT_BYTES, fontdue::FontSettings::default()).ok()
    })
    .as_ref()
}

/// `true`, wenn die eingebettete Schrift geladen werden konnte.
pub(crate) fn font_loaded() -> bool {
    font().is_some()
}

/// Ein Zeichen mit Position relativ zum Zeilenanfang (in Pixeln).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlacedGlyph {
    pub(crate) character: char,
    /// X-Position (Pen-Position) innerhalb der Zeile.
    pub(crate) x: f32,
    /// Vorschub in Pixeln (für Tests/Diagnose).
    pub(crate) advance: f32,
}

/// Eine Zeile des Textlayouts.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TextLine {
    pub(crate) glyphs: Vec<PlacedGlyph>,
    pub(crate) width: f32,
}

impl TextLine {
    pub(crate) fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }
}

fn clamp_size(size: f32) -> f32 {
    if size.is_nan() {
        MIN_TEXT_SIZE
    } else {
        size.clamp(MIN_TEXT_SIZE, MAX_TEXT_SIZE)
    }
}

fn advance_of(font: &fontdue::Font, character: char, size: f32) -> f32 {
    font.metrics(character, size).advance_width
}

/// Baut aus einem Wort eine Glyphenliste (ohne Zeilenumbruch).
fn word_glyphs(font: &fontdue::Font, word: &str, size: f32, start_x: f32) -> Vec<PlacedGlyph> {
    let mut glyphs = Vec::with_capacity(word.chars().count());
    let mut x = start_x;
    for character in word.chars() {
        let advance = advance_of(font, character, size);
        glyphs.push(PlacedGlyph {
            character,
            x,
            advance,
        });
        x += advance;
    }
    glyphs
}

fn glyph_run_width(glyphs: &[PlacedGlyph]) -> f32 {
    glyphs.last().map_or(0.0, |glyph| glyph.x + glyph.advance)
}

/// Layout mit Wortumbruch an `max_width` (harte Umbrüche via `\n`).
///
/// Leerer Text ergibt keine Zeilen; leere Absätze (`\n\n`) ergeben leere
/// Zeilen, damit die Zeilenhöhe erhalten bleibt. Ein einzelnes Wort, das
/// breiter als `max_width` ist, wird zeichenweise umbrochen.
pub(crate) fn layout_text(text: &str, size: f32, max_width: f32) -> Vec<TextLine> {
    let Some(font) = font() else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    let size = clamp_size(size);
    let max_width = if max_width.is_nan() {
        f32::INFINITY
    } else {
        max_width.max(1.0)
    };
    let space_width = advance_of(font, ' ', size);

    let mut lines: Vec<TextLine> = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = TextLine::default();
        if paragraph.is_empty() {
            lines.push(current);
            continue;
        }
        for word in paragraph.split(' ') {
            let word_width: f32 = word.chars().map(|c| advance_of(font, c, size)).sum();
            let needed = if current.is_empty() {
                word_width
            } else {
                space_width + word_width
            };
            if !current.is_empty() && current.width + needed > max_width {
                lines.push(current);
                current = TextLine::default();
            }
            if word.is_empty() {
                // Mehrfache Leerzeichen: eines übernehmen, sofern die Zeile
                // bereits Inhalt hat.
                if !current.is_empty() {
                    current.glyphs.push(PlacedGlyph {
                        character: ' ',
                        x: current.width,
                        advance: space_width,
                    });
                    current.width += space_width;
                }
                continue;
            }
            if current.is_empty() && word_width > max_width {
                // Einzelnes überlanges Wort zeichenweise umbrechen.
                for character in word.chars() {
                    let advance = advance_of(font, character, size);
                    if !current.is_empty() && current.width + advance > max_width {
                        lines.push(current);
                        current = TextLine::default();
                    }
                    current.glyphs.push(PlacedGlyph {
                        character,
                        x: current.width,
                        advance,
                    });
                    current.width += advance;
                }
                continue;
            }
            if !current.is_empty() {
                current.glyphs.push(PlacedGlyph {
                    character: ' ',
                    x: current.width,
                    advance: space_width,
                });
                current.width += space_width;
            }
            let start_x = current.width;
            let mut glyphs = word_glyphs(font, word, size, start_x);
            current.width = glyph_run_width(&glyphs);
            current.glyphs.append(&mut glyphs);
        }
        lines.push(current);
    }
    lines
}

fn line_height(font: &fontdue::Font, size: f32) -> (f32, f32) {
    match font.horizontal_line_metrics(size) {
        Some(metrics) => (metrics.new_line_size.max(1.0), metrics.ascent),
        None => (size * 1.2, size * 0.8),
    }
}

/// Rasterisiert `text` an `position` (linke obere Ecke) in die Surface.
///
/// Gibt `true` zurück, wenn mindestens ein Pixel geschrieben wurde. Alpha wird
/// mit der Auswahl-Coverage und der Textfarbe multipliziert und per
/// `blend_over` (Normal, straight alpha) komponiert; Alpha der Zielebene wird
/// dadurch nur dort erhöht, wo Text liegt.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_text(
    surface: &mut Surface,
    selection: Option<&Selection>,
    text: &str,
    position: Point,
    size: f32,
    color: Rgba8,
) -> bool {
    let Some(font) = font() else {
        return false;
    };
    if text.is_empty() || color.a == 0 || surface.width() == 0 || surface.height() == 0 {
        return false;
    }
    let size = clamp_size(size);
    let available_width = (surface.width() as i32 - position.x).max(1) as f32;
    let lines = layout_text(text, size, available_width);
    let (new_line_size, ascent) = line_height(font, size);
    let mut painted = 0usize;
    let mut baseline = position.y as f32 + ascent;

    for line in lines {
        for glyph in &line.glyphs {
            let (metrics, bitmap) = font.rasterize(glyph.character, size);
            if metrics.width == 0 || metrics.height == 0 {
                continue;
            }
            let glyph_left = position.x as f32 + glyph.x + metrics.xmin as f32;
            let glyph_top = baseline - (metrics.height as f32 + metrics.ymin as f32);
            for (index, coverage) in bitmap.iter().enumerate() {
                if *coverage == 0 {
                    continue;
                }
                let px = glyph_left as i32 + (index % metrics.width) as i32;
                let py = glyph_top as i32 + (index / metrics.width) as i32;
                let point = Point::new(px, py);
                let selection_coverage = selection.map_or(255u8, |mask| mask.coverage(point));
                if selection_coverage == 0 {
                    continue;
                }
                let alpha =
                    (u32::from(*coverage) * u32::from(selection_coverage) * u32::from(color.a)
                        / (255 * 255)) as u8;
                if alpha == 0 {
                    continue;
                }
                let Some(destination) = surface.get(point) else {
                    continue;
                };
                let blended =
                    blend_over(destination, color.with_alpha(alpha), BlendMode::Normal, 1.0);
                if surface.set(point, blended) {
                    painted += 1;
                }
            }
        }
        baseline += new_line_size;
    }
    painted > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::geom::Rect;

    #[test]
    fn embedded_font_loads() {
        assert!(font_loaded(), "DejaVuSans.ttf must be embedded and valid");
    }

    #[test]
    fn layout_hard_newlines_and_widths() {
        let lines = layout_text("Hallo\nWelt", 16.0, 1000.0);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].width > 0.0);
        assert!(lines[1].width > 0.0);
        assert!(lines[0].glyphs.len() >= 4);
        // Pen-Positionen steigen monoton.
        for pair in lines[0].glyphs.windows(2) {
            assert!(pair[1].x > pair[0].x);
        }
    }

    #[test]
    fn layout_empty_text_has_no_lines() {
        assert!(layout_text("", 16.0, 100.0).is_empty());
    }

    #[test]
    fn layout_wraps_words_at_max_width() {
        let text = "Wort Wort Wort Wort Wort";
        let lines = layout_text(text, 16.0, 40.0);
        assert!(lines.len() > 1, "expected wrapping, got {lines:?}");
        for line in &lines {
            assert!(
                line.width <= 40.5 || line.glyphs.len() == 1,
                "line wider than max_width: {line:?}"
            );
        }
    }

    #[test]
    fn layout_breaks_overlong_word_characterwise() {
        let lines = layout_text("AAAAAAAAAAAA", 16.0, 12.0);
        assert!(lines.len() > 1, "expected character wrapping");
        assert!(lines.iter().all(|line| line.width > 0.0));
    }

    #[test]
    fn render_text_paints_and_respects_selection() {
        let mut surface = Surface::new(64, 40, Rgba8::BLACK);
        let original = surface.clone();
        let selection = Selection::rectangle(64, 40, Rect::new(0, 0, 32, 40));
        let painted = render_text(
            &mut surface,
            Some(&selection),
            "A",
            Point::new(0, 0),
            24.0,
            Rgba8::WHITE,
        );
        assert!(painted, "text must paint at least one pixel");
        assert_ne!(surface, original);
        // Rechte Hälfte liegt außerhalb der Auswahl -> unverändert.
        for y in 0..40 {
            for x in 32..64 {
                assert_eq!(
                    surface.get(Point::new(x, y)),
                    original.get(Point::new(x, y)),
                    "pixel ({x},{y}) outside selection changed"
                );
            }
        }
        // Alpha der Zielebene bleibt voll (schwarzer Hintergrund).
        let changed = (0..64)
            .flat_map(|x| (0..40).map(move |y| Point::new(x, y)))
            .find(|p| surface.get(*p) != original.get(*p))
            .expect("a changed pixel");
        assert_eq!(surface.get(changed).expect("pixel").a, 255);
    }

    #[test]
    fn render_empty_or_outside_text_is_noop() {
        let mut surface = Surface::new(16, 16, Rgba8::BLACK);
        let original = surface.clone();
        assert!(!render_text(
            &mut surface,
            None,
            "",
            Point::new(0, 0),
            16.0,
            Rgba8::WHITE
        ));
        assert!(!render_text(
            &mut surface,
            None,
            "A",
            Point::new(1000, 1000),
            16.0,
            Rgba8::WHITE
        ));
        assert_eq!(surface, original);
    }

    #[test]
    fn render_clips_at_surface_bounds() {
        let mut surface = Surface::new(8, 8, Rgba8::BLACK);
        // Text ragt über den Rand hinaus; darf nicht panicken.
        assert!(!render_text(
            &mut surface,
            None,
            "XXXX",
            Point::new(6, -4),
            32.0,
            Rgba8::WHITE
        ));
    }

    #[test]
    fn render_alpha_zero_is_noop() {
        let mut surface = Surface::new(32, 32, Rgba8::BLACK);
        let original = surface.clone();
        assert!(!render_text(
            &mut surface,
            None,
            "A",
            Point::new(0, 0),
            24.0,
            Rgba8::WHITE.with_alpha(0)
        ));
        assert_eq!(surface, original);
    }
}

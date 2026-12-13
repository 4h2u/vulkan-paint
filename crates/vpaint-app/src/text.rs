//! Text-Rasterisierung für das Text-Werkzeug.
//!
//! Nutzt `fontdue` mit der eingebetteten DejaVu Sans
//! (`assets/DejaVuSans.ttf`, siehe `assets/LICENSES.txt`). Das Layout ist
//! bewusst UI-frei und headless testbar: [`layout_text`] berechnet Zeilen und
//! Glyphenpositionen, [`render_text`] stempelt sie mit Straight-Alpha über
//! `blend_over` in eine Surface (Selection-Coverage und Clipping inklusive).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

use vpaint_core::{
    Rgba8, Selection, Surface,
    blend::{BlendMode, blend_over},
    geom::Point,
};

/// Eingebettete Schriften (DejaVu Sans, Regular/Bold/Oblique/BoldOblique).
const FONT_REGULAR: &[u8] = include_bytes!("../../../assets/DejaVuSans.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../../assets/DejaVuSans-Bold.ttf");
const FONT_OBLIQUE: &[u8] = include_bytes!("../../../assets/DejaVuSans-Oblique.ttf");
const FONT_BOLD_OBLIQUE: &[u8] = include_bytes!("../../../assets/DejaVuSans-BoldOblique.ttf");
const FONT_BYTES: [&[u8]; 4] = [FONT_REGULAR, FONT_BOLD, FONT_OBLIQUE, FONT_BOLD_OBLIQUE];

/// Standard-Schriftfamilie (eingebettetes DejaVu Sans).
pub(crate) fn default_family() -> &'static str {
    "DejaVu Sans"
}

/// Systemschriften-Datenbank (einmalig geladen).
fn system_database() -> &'static Mutex<fontdb::Database> {
    static DB: OnceLock<Mutex<fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        Mutex::new(database)
    })
}

/// Alle verfügbaren Schriftfamilien (dedupliziert, sortiert, inkl. DejaVu Sans).
pub(crate) fn system_families() -> Vec<String> {
    let mut families = BTreeSet::new();
    families.insert(default_family().to_owned());
    if let Ok(database) = system_database().lock() {
        for face in database.faces() {
            for (name, _language) in &face.families {
                let name = name.trim();
                if !name.is_empty() {
                    families.insert(name.to_owned());
                }
            }
        }
    }
    families.into_iter().collect()
}

type FamilyKey = (String, bool, bool);
type FamilyFont = &'static fontdue::Font;
type FamilyCache = Mutex<HashMap<FamilyKey, FamilyFont>>;

/// Cache für geladene Systemschriften (pro Familie/Bold/Kursiv).
fn family_cache() -> &'static FamilyCache {
    static CACHE: OnceLock<FamilyCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn fontdb_style(style: TextStyle) -> fontdb::Style {
    match style {
        TextStyle { italic: true, .. } => fontdb::Style::Italic,
        _ => fontdb::Style::Normal,
    }
}

fn fontdb_weight(style: TextStyle) -> fontdb::Weight {
    if style.bold {
        fontdb::Weight::BOLD
    } else {
        fontdb::Weight::NORMAL
    }
}

fn query_system_font(family: &str, style: TextStyle) -> Option<fontdue::Font> {
    let database = system_database().lock().ok()?;
    let families = [fontdb::Family::Name(family)];
    let query = fontdb::Query {
        families: &families,
        weight: fontdb_weight(style),
        stretch: fontdb::Stretch::Normal,
        style: fontdb_style(style),
    };
    let id = database.query(&query)?;
    database
        .with_face_data(id, |data, index| {
            fontdue::Font::from_bytes(
                data,
                fontdue::FontSettings {
                    collection_index: index,
                    ..fontdue::FontSettings::default()
                },
            )
            .ok()
        })
        .flatten()
}

/// Schrift für eine Familie/Stil; unbekannte Familie fällt auf DejaVu Sans
/// (eingebettet) zurück. Geladene Systemschriften werden gecacht.
pub(crate) fn font_for_family(family: &str, style: TextStyle) -> Option<&'static fontdue::Font> {
    let family = family.trim();
    if family.is_empty() || family.eq_ignore_ascii_case(default_family()) {
        return font_for_style(style);
    }
    let key = (family.to_owned(), style.bold, style.italic);
    if let Ok(cache) = family_cache().lock()
        && let Some(font) = cache.get(&key)
    {
        return Some(*font);
    }
    let loaded = query_system_font(family, style)
        .or_else(|| query_system_font(family, TextStyle::default()))
        .map(|font| &*Box::leak(Box::new(font)));
    let font = loaded.or_else(|| font_for_style(style))?;
    if let Ok(mut cache) = family_cache().lock() {
        cache.insert(key, font);
    }
    Some(font)
}

/// Schriftstil des Text-Werkzeugs (Regular/Bold/Oblique/BoldOblique).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextStyle {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
}

impl TextStyle {
    pub(crate) fn label(self) -> &'static str {
        match (self.bold, self.italic) {
            (false, false) => "Regular",
            (true, false) => "Fett",
            (false, true) => "Kursiv",
            (true, true) => "Fett+Kursiv",
        }
    }
}

/// Horizontale Ausrichtung mehrzeiligen Texts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl TextAlign {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Left => "Links",
            Self::Center => "Zentriert",
            Self::Right => "Rechts",
        }
    }
}

fn style_slot(style: TextStyle) -> usize {
    match (style.bold, style.italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

/// Fallback: gewünschte Schrift, sonst Regular, sonst keine.
fn select_slot(style: TextStyle, available: [bool; 4]) -> Option<usize> {
    let slot = style_slot(style);
    if available[slot] {
        Some(slot)
    } else if available[0] {
        Some(0)
    } else {
        None
    }
}

fn static_font(slot: usize) -> Option<&'static fontdue::Font> {
    static FONTS: OnceLock<[Option<fontdue::Font>; 4]> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        FONT_BYTES
            .map(|bytes| fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).ok())
    });
    fonts.get(slot).and_then(|font| font.as_ref())
}

fn font_for_style(style: TextStyle) -> Option<&'static fontdue::Font> {
    let available = std::array::from_fn(|slot| static_font(slot).is_some());
    select_slot(style, available).and_then(static_font)
}

/// Kleinste/große unterstützte Schriftgröße in Pixeln.
pub(crate) const MIN_TEXT_SIZE: f32 = 4.0;
pub(crate) const MAX_TEXT_SIZE: f32 = 512.0;

/// `true`, wenn die eingebettete Regular-Schrift geladen werden konnte.
pub(crate) fn font_loaded() -> bool {
    font_for_style(TextStyle::default()).is_some()
}

/// `true`, wenn alle vier eingebetteten Varianten geladen werden konnten.
pub(crate) fn fonts_loaded() -> bool {
    (0..4).all(|slot| static_font(slot).is_some())
}

/// Horizontale Verschiebung einer Zeile innerhalb der Layout-Box.
///
/// Negative Werte (Zeile breiter als die Box) werden auf 0 geklemmt.
pub(crate) fn line_align_offset(align: TextAlign, box_width: f32, line_width: f32) -> f32 {
    if !box_width.is_finite() || box_width <= 0.0 || !line_width.is_finite() {
        return 0.0;
    }
    let offset = match align {
        TextAlign::Left => 0.0,
        TextAlign::Center => (box_width - line_width) * 0.5,
        TextAlign::Right => box_width - line_width,
    };
    offset.max(0.0)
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
#[allow(dead_code)] // Default-API bleibt für bestehende Aufrufer/Tests erhalten.
pub(crate) fn layout_text(
    text: &str,
    size: f32,
    max_width: f32,
    style: TextStyle,
) -> Vec<TextLine> {
    font_for_style(style).map_or_else(Vec::new, |font| {
        layout_text_impl(font, text, size, max_width)
    })
}

/// Layout mit einer Systemschrift-Familie (Fallback: DejaVu Sans).
#[allow(dead_code)]
pub(crate) fn layout_text_with_family(
    text: &str,
    size: f32,
    max_width: f32,
    style: TextStyle,
    family: &str,
) -> Vec<TextLine> {
    font_for_family(family, style).map_or_else(Vec::new, |font| {
        layout_text_impl(font, text, size, max_width)
    })
}

fn layout_text_impl(font: &fontdue::Font, text: &str, size: f32, max_width: f32) -> Vec<TextLine> {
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
#[allow(dead_code)] // Default-API bleibt für bestehende Aufrufer/Tests erhalten.
pub(crate) fn render_text(
    surface: &mut Surface,
    selection: Option<&Selection>,
    text: &str,
    position: Point,
    size: f32,
    color: Rgba8,
    style: TextStyle,
    align: TextAlign,
) -> bool {
    font_for_style(style).is_some_and(|font| {
        render_text_impl(font, surface, selection, text, position, size, color, align)
    })
}

/// Wie [`render_text`], aber mit einer Systemschrift-Familie (Fallback DejaVu).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_text_with_family(
    surface: &mut Surface,
    selection: Option<&Selection>,
    text: &str,
    position: Point,
    size: f32,
    color: Rgba8,
    style: TextStyle,
    align: TextAlign,
    family: &str,
) -> bool {
    font_for_family(family, style).is_some_and(|font| {
        render_text_impl(font, surface, selection, text, position, size, color, align)
    })
}

#[allow(clippy::too_many_arguments)]
fn render_text_impl(
    font: &fontdue::Font,
    surface: &mut Surface,
    selection: Option<&Selection>,
    text: &str,
    position: Point,
    size: f32,
    color: Rgba8,
    align: TextAlign,
) -> bool {
    if text.is_empty() || color.a == 0 || surface.width() == 0 || surface.height() == 0 {
        return false;
    }
    let size = clamp_size(size);
    let available_width = (surface.width() as i32 - position.x).max(1) as f32;
    let lines = layout_text_impl(font, text, size, available_width);
    let (new_line_size, ascent) = line_height(font, size);
    let mut painted = 0usize;
    let mut baseline = position.y as f32 + ascent;

    for line in lines {
        let align_offset = line_align_offset(align, available_width, line.width);
        for glyph in &line.glyphs {
            let (metrics, bitmap) = font.rasterize(glyph.character, size);
            if metrics.width == 0 || metrics.height == 0 {
                continue;
            }
            let glyph_left = position.x as f32 + align_offset + glyph.x + metrics.xmin as f32;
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
        let lines = layout_text("Hallo\nWelt", 16.0, 1000.0, TextStyle::default());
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
        assert!(layout_text("", 16.0, 100.0, TextStyle::default()).is_empty());
    }

    #[test]
    fn layout_wraps_words_at_max_width() {
        let text = "Wort Wort Wort Wort Wort";
        let lines = layout_text(text, 16.0, 40.0, TextStyle::default());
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
        let lines = layout_text("AAAAAAAAAAAA", 16.0, 12.0, TextStyle::default());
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
            TextStyle::default(),
            TextAlign::Left,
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
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Left
        ));
        assert!(!render_text(
            &mut surface,
            None,
            "A",
            Point::new(1000, 1000),
            16.0,
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Left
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
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Left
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
            Rgba8::WHITE.with_alpha(0),
            TextStyle::default(),
            TextAlign::Left
        ));
        assert_eq!(surface, original);
    }
    #[test]
    fn all_font_variants_load_and_fallback_to_regular() {
        assert!(fonts_loaded(), "alle vier DejaVu-Varianten müssen laden");
        let styles = [
            TextStyle::default(),
            TextStyle {
                bold: true,
                italic: false,
            },
            TextStyle {
                bold: false,
                italic: true,
            },
            TextStyle {
                bold: true,
                italic: true,
            },
        ];
        let mut slots = Vec::new();
        for style in styles {
            assert!(font_for_style(style).is_some(), "font for {style:?}");
            slots.push(style_slot(style));
        }
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), 4, "vier unterschiedliche Font-Slots");

        // Fallback auf Regular, wenn die gewünschte Variante nicht lädt.
        assert_eq!(
            select_slot(
                TextStyle {
                    bold: true,
                    italic: true
                },
                [true, true, true, true]
            ),
            Some(3)
        );
        assert_eq!(
            select_slot(
                TextStyle {
                    bold: true,
                    italic: true
                },
                [true, false, false, false]
            ),
            Some(0)
        );
        assert_eq!(
            select_slot(
                TextStyle {
                    bold: true,
                    italic: true
                },
                [false, false, false, false]
            ),
            None
        );
        assert_eq!(
            TextStyle {
                bold: true,
                italic: true
            }
            .label(),
            "Fett+Kursiv"
        );
    }

    #[test]
    fn alignment_offsets_per_line() {
        assert_eq!(line_align_offset(TextAlign::Left, 100.0, 40.0), 0.0);
        assert!((line_align_offset(TextAlign::Center, 100.0, 40.0) - 30.0).abs() < 1e-6);
        assert!((line_align_offset(TextAlign::Right, 100.0, 40.0) - 60.0).abs() < 1e-6);
        // Zeile breiter als Box und unendliche/0-Box -> kein negativer Offset.
        assert_eq!(line_align_offset(TextAlign::Center, 10.0, 40.0), 0.0);
        assert_eq!(
            line_align_offset(TextAlign::Right, f32::INFINITY, 40.0),
            0.0
        );
        assert_eq!(line_align_offset(TextAlign::Right, 0.0, 40.0), 0.0);
        assert_eq!(TextAlign::Center.label(), "Zentriert");
    }

    #[test]
    fn bold_layout_is_wider_and_all_styles_render() {
        let regular = layout_text("MMMM", 32.0, 1000.0, TextStyle::default());
        let bold = layout_text(
            "MMMM",
            32.0,
            1000.0,
            TextStyle {
                bold: true,
                italic: false,
            },
        );
        assert!(
            bold[0].width > regular[0].width,
            "fette Schrift muss breiter sein"
        );

        for style in [
            TextStyle::default(),
            TextStyle {
                bold: true,
                italic: false,
            },
            TextStyle {
                bold: false,
                italic: true,
            },
            TextStyle {
                bold: true,
                italic: true,
            },
        ] {
            let mut surface = Surface::new(64, 64, Rgba8::BLACK);
            assert!(
                render_text(
                    &mut surface,
                    None,
                    "Aa",
                    Point::new(2, 2),
                    24.0,
                    Rgba8::WHITE,
                    style,
                    TextAlign::Left
                ),
                "Stil {style:?} muss malen"
            );
        }
    }

    #[test]
    fn alignment_moves_rendered_text() {
        fn first_ink_x(surface: &Surface) -> i32 {
            for x in 0..surface.width() as i32 {
                for y in 0..surface.height() as i32 {
                    if surface.get(Point::new(x, y)) != Some(Rgba8::BLACK) {
                        return x;
                    }
                }
            }
            surface.width() as i32
        }

        let mut left = Surface::new(120, 40, Rgba8::BLACK);
        let mut right = Surface::new(120, 40, Rgba8::BLACK);
        assert!(render_text(
            &mut left,
            None,
            "AA",
            Point::new(0, 0),
            24.0,
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Left
        ));
        assert!(render_text(
            &mut right,
            None,
            "AA",
            Point::new(0, 0),
            24.0,
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Right
        ));
        assert!(
            first_ink_x(&right) > first_ink_x(&left),
            "rechts ausgerichteter Text muss weiter rechts beginnen"
        );
    }
    #[test]
    fn render_on_zero_sized_surface_is_noop() {
        let mut surface = Surface::new(0, 0, Rgba8::BLACK);
        assert!(!render_text(
            &mut surface,
            None,
            "A",
            Point::new(0, 0),
            16.0,
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Center
        ));
        assert!(layout_text("", 16.0, 100.0, TextStyle::default()).is_empty());
    }
    #[test]
    fn system_families_are_sorted_unique_and_include_default() {
        let families = system_families();
        assert!(families.iter().any(|family| family == default_family()));
        assert!(families.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(families.iter().all(|family| !family.trim().is_empty()));
        // Zweiter Aufruf liefert dieselbe Liste (Datenbank/Cache).
        assert_eq!(families, system_families());
    }

    #[test]
    fn family_lookup_falls_back_to_embedded_dejavu() {
        for style in [
            TextStyle::default(),
            TextStyle {
                bold: true,
                italic: false,
            },
            TextStyle {
                bold: false,
                italic: true,
            },
            TextStyle {
                bold: true,
                italic: true,
            },
        ] {
            let default = font_for_family(default_family(), style).expect("DejaVu");
            let fallback = font_for_family("Diese-Schrift-Gibt-Es-Nicht", style).expect("Fallback");
            assert!(
                std::ptr::eq(default, fallback),
                "unbekannte Familie muss auf DejaVu zurückfallen"
            );
            // Wiederholter Lookup nutzt den Cache (gleicher Font-Zeiger).
            let again = font_for_family("Diese-Schrift-Gibt-Es-Nicht", style).expect("cache");
            assert!(std::ptr::eq(fallback, again));
        }
    }

    #[test]
    fn layout_and_render_with_family_match_default_for_dejavu() {
        let text = "Hallo Welt mit Umbruch";
        let default_lines = layout_text(text, 24.0, 120.0, TextStyle::default());
        let family_lines =
            layout_text_with_family(text, 24.0, 120.0, TextStyle::default(), default_family());
        assert_eq!(default_lines, family_lines);

        // Unbekannte Familie nutzt DejaVu-Fallback: identisches Layout.
        let unknown_lines = layout_text_with_family(
            text,
            24.0,
            120.0,
            TextStyle::default(),
            "Unbekannte Familie",
        );
        assert_eq!(unknown_lines, default_lines);

        let mut surface = Surface::transparent(160, 64);
        let painted = render_text_with_family(
            &mut surface,
            None,
            "Test",
            Point::new(2, 2),
            24.0,
            Rgba8::WHITE,
            TextStyle::default(),
            TextAlign::Left,
            default_family(),
        );
        assert!(painted);
        assert!(
            !surface.bounds().is_empty(),
            "Text muss Pixel geschrieben haben"
        );
    }
}

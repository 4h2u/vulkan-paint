//! Text rasterization for the text tool.
//!
//! Uses `fontdue` with the embedded DejaVu Sans
//! (`assets/DejaVuSans.ttf`, see `assets/LICENSES.txt`). Layout is
//! deliberately UI-free and headless-testable: [`layout_text`] computes lines and
//! glyph positions, [`render_text`] stamps them with straight alpha via
//! `blend_over` into a surface (including selection coverage and clipping).

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

use vpaint_core::{
    Rgba8, Selection, Surface,
    blend::{BlendMode, blend_over},
    geom::Point,
};

/// Embedded fonts (DejaVu Sans, Regular/Bold/Oblique/BoldOblique).
const FONT_REGULAR: &[u8] = include_bytes!("../../../assets/DejaVuSans.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../../assets/DejaVuSans-Bold.ttf");
const FONT_OBLIQUE: &[u8] = include_bytes!("../../../assets/DejaVuSans-Oblique.ttf");
const FONT_BOLD_OBLIQUE: &[u8] = include_bytes!("../../../assets/DejaVuSans-BoldOblique.ttf");
const FONT_BYTES: [&[u8]; 4] = [FONT_REGULAR, FONT_BOLD, FONT_OBLIQUE, FONT_BOLD_OBLIQUE];
const LATO_THIN: &[u8] = include_bytes!("../../../assets/Lato-Thin.ttf");
const LATO_LIGHT: &[u8] = include_bytes!("../../../assets/Lato-Light.ttf");
const LATO_REGULAR: &[u8] = include_bytes!("../../../assets/Lato-Regular.ttf");
const SHIPPORI_REGULAR: &[u8] = include_bytes!("../../../assets/ShipporiMincho-Regular.ttf");

/// Default font family (embedded DejaVu Sans).
pub(crate) fn default_family() -> &'static str {
    "DejaVu Sans"
}

/// System font database (loaded once).
fn system_database() -> &'static Mutex<fontdb::Database> {
    static DB: OnceLock<Mutex<fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        Mutex::new(database)
    })
}

/// Bundled families that are always available in the text tool, independent of
/// the system font database. DejaVu Sans is the default and is handled by
/// [`font_for_style`]; the others are mapped in [`bundled_font`].
const BUNDLED_FAMILIES: [&str; 4] = ["Lato", "Lato Light", "Lato Thin", "Shippori Mincho"];

fn load_bundled_font(
    cell: &'static OnceLock<Option<fontdue::Font>>,
    bytes: &'static [u8],
) -> Option<&'static fontdue::Font> {
    cell.get_or_init(|| fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).ok())
        .as_ref()
}

fn bundled_font(family: &str) -> Option<&'static fontdue::Font> {
    static LATO_FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static LATO_LIGHT_FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static LATO_THIN_FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    static SHIPPORI: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    match family.to_ascii_lowercase().as_str() {
        "lato" => load_bundled_font(&LATO_FONT, LATO_REGULAR),
        "lato light" => load_bundled_font(&LATO_LIGHT_FONT, LATO_LIGHT),
        "lato thin" => load_bundled_font(&LATO_THIN_FONT, LATO_THIN),
        "shippori mincho" => load_bundled_font(&SHIPPORI, SHIPPORI_REGULAR),
        _ => None,
    }
}

/// Why a resolved face is not the exact family+style the caller asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FamilyFallback {
    /// The loaded face is the requested family and style.
    None,
    /// Bold/italic has no distinct loadable face. Regular of the same family
    /// is used — never a different family.
    StyleUnavailable,
    /// The family is missing or fontdue cannot rasterize it. Embedded DejaVu
    /// is used, and the text dialog says so.
    EmbeddedDejaVu,
}

/// All available font families (deduplicated, sorted, including DejaVu Sans
/// and the bundled Lato/Shippori families).
///
/// Noto collections are skipped: their variable/collection faces do not load
/// through fontdue reliably. Every other name is included only when fontdue
/// can rasterize a basic Latin glyph, so a selected family cannot silently
/// paint nothing or fall back to DejaVu while still appearing chosen.
pub(crate) fn system_families() -> Vec<String> {
    validated_families().clone()
}

fn validated_families() -> &'static Vec<String> {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut families = BTreeSet::new();
        families.insert(default_family().to_owned());
        for family in BUNDLED_FAMILIES {
            if bundled_font(family).is_some_and(font_renders_latin) {
                families.insert((*family).to_owned());
            }
        }
        let names = {
            let Ok(database) = system_database().lock() else {
                return families.into_iter().collect();
            };
            let mut names = BTreeSet::new();
            for face in database.faces() {
                for (name, _language) in &face.families {
                    let name = name.trim();
                    if rejected_family_name(name) {
                        continue;
                    }
                    names.insert(name.to_owned());
                }
            }
            names
        };
        for name in names {
            if families.contains(&name) {
                continue;
            }
            if load_system_face(&name, TextStyle::default()).is_some_and(font_renders_latin) {
                families.insert(name);
            }
        }
        families.into_iter().collect()
    })
}

fn rejected_family_name(name: &str) -> bool {
    let name = name.trim();
    name.is_empty() || name.to_ascii_lowercase().starts_with("noto")
}

/// True when the face can paint a basic Latin glyph. Variable fonts that
/// parse but rasterize empty bitmaps (Cantarell VF on this machine) are not
/// usable in the text tool.
fn font_renders_latin(font: &fontdue::Font) -> bool {
    ['A', 'a', 'H', '0'].into_iter().any(|character| {
        let (metrics, bitmap) = font.rasterize(character, 24.0);
        metrics.width > 0 && metrics.height > 0 && bitmap.iter().any(|coverage| *coverage > 8)
    })
}

type FamilyKey = (String, bool, bool);
type CachedFace = (&'static fontdue::Font, FamilyFallback);
type FamilyCache = Mutex<HashMap<FamilyKey, CachedFace>>;

/// Cache of loaded system fonts (per family/bold/italic).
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

fn query_face_id(
    database: &fontdb::Database,
    family: &str,
    style: TextStyle,
) -> Option<fontdb::ID> {
    let families = [fontdb::Family::Name(family)];
    database.query(&fontdb::Query {
        families: &families,
        weight: fontdb_weight(style),
        stretch: fontdb::Stretch::Normal,
        style: fontdb_style(style),
    })
}

fn load_face_id(id: fontdb::ID) -> Option<&'static fontdue::Font> {
    let database = system_database().lock().ok()?;
    let font = database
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
        .flatten()?;
    Some(Box::leak(Box::new(font)))
}

fn load_system_face(family: &str, style: TextStyle) -> Option<&'static fontdue::Font> {
    let database = system_database().lock().ok()?;
    let id = query_face_id(&database, family, style)?;
    drop(database);
    load_face_id(id)
}

fn dejavu_resolved(style: TextStyle) -> Option<(&'static fontdue::Font, FamilyFallback)> {
    font_for_style(style).map(|font| (font, FamilyFallback::EmbeddedDejaVu))
}

fn resolve_uncached(
    family: &str,
    style: TextStyle,
) -> Option<(&'static fontdue::Font, FamilyFallback)> {
    let bundled = bundled_font(family).filter(|font| font_renders_latin(font));
    let wants_style = style.bold || style.italic;
    if !wants_style {
        if let Some(font) = bundled {
            return Some((font, FamilyFallback::None));
        }
        if let Some(font) = load_system_face(family, style).filter(|font| font_renders_latin(font))
        {
            return Some((font, FamilyFallback::None));
        }
        return dejavu_resolved(style);
    }

    // A bold/italic checkbox must use a distinct face of the same family.
    // fontdb's best-match returns the regular face when no styled face exists;
    // that is a visible style miss, not a license to swap in DejaVu.
    let (regular_id, style_id) = {
        let Ok(database) = system_database().lock() else {
            return bundled
                .map(|font| (font, FamilyFallback::StyleUnavailable))
                .or_else(|| dejavu_resolved(style));
        };
        (
            query_face_id(&database, family, TextStyle::default()),
            query_face_id(&database, family, style),
        )
    };
    if let Some(id) = style_id.filter(|id| Some(*id) != regular_id)
        && let Some(font) = load_face_id(id).filter(|font| font_renders_latin(font))
    {
        return Some((font, FamilyFallback::None));
    }
    if let Some(font) = bundled {
        return Some((font, FamilyFallback::StyleUnavailable));
    }
    if let Some(id) = regular_id
        && let Some(font) = load_face_id(id).filter(|font| font_renders_latin(font))
    {
        return Some((font, FamilyFallback::StyleUnavailable));
    }
    if let Some(id) = style_id
        && let Some(font) = load_face_id(id).filter(|font| font_renders_latin(font))
    {
        return Some((font, FamilyFallback::None));
    }
    dejavu_resolved(style)
}

fn resolve_family(
    family: &str,
    style: TextStyle,
) -> Option<(&'static fontdue::Font, FamilyFallback)> {
    let family = family.trim();
    if family.is_empty() || family.eq_ignore_ascii_case(default_family()) {
        return font_for_style(style).map(|font| (font, FamilyFallback::None));
    }
    let key = (family.to_owned(), style.bold, style.italic);
    if let Ok(cache) = family_cache().lock()
        && let Some(hit) = cache.get(&key)
    {
        return Some(*hit);
    }
    let resolved = resolve_uncached(family, style)?;
    if let Ok(mut cache) = family_cache().lock() {
        cache.insert(key, resolved);
    }
    Some(resolved)
}

/// Font for a family/style. An unknown or unloadable family falls back to
/// embedded DejaVu Sans. A known family never falls back to a different
/// family: missing bold/italic keeps that family's regular face.
/// Loaded faces are cached.
pub(crate) fn font_for_family(family: &str, style: TextStyle) -> Option<&'static fontdue::Font> {
    resolve_family(family, style).map(|(font, _fallback)| font)
}

/// User-visible note when the requested family/style cannot be rendered exactly.
pub(crate) fn family_style_status(family: &str, style: TextStyle) -> Option<&'static str> {
    let (_font, fallback) = resolve_family(family, style)?;
    match fallback {
        FamilyFallback::None => None,
        FamilyFallback::StyleUnavailable => Some(match (style.bold, style.italic) {
            (true, true) => {
                "Bold+Italic is not a separate face for this family; using Regular (not DejaVu)."
            }
            (true, false) => {
                "Bold is not a separate face for this family; using Regular (not DejaVu)."
            }
            (false, true) => {
                "Italic is not a separate face for this family; using Regular (not DejaVu)."
            }
            (false, false) => "Using this family's Regular face.",
        }),
        FamilyFallback::EmbeddedDejaVu => {
            let family = family.trim();
            if family.is_empty() || family.eq_ignore_ascii_case(default_family()) {
                None
            } else {
                Some("This font could not be loaded; using DejaVu Sans.")
            }
        }
    }
}

/// Font style of the text tool (Regular/Bold/Oblique/BoldOblique).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextStyle {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
}

impl TextStyle {
    pub(crate) fn label(self) -> &'static str {
        match (self.bold, self.italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "Bold+Italic",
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
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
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

/// Fallback: the requested font, otherwise Regular, otherwise none.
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

/// Smallest/largest supported font size in pixels.
pub(crate) const MIN_TEXT_SIZE: f32 = 4.0;
pub(crate) const MAX_TEXT_SIZE: f32 = 512.0;

/// `true` when the embedded Regular font could be loaded.
pub(crate) fn font_loaded() -> bool {
    font_for_style(TextStyle::default()).is_some()
}

/// `true` when all four embedded variants could be loaded.
pub(crate) fn fonts_loaded() -> bool {
    (0..4).all(|slot| static_font(slot).is_some())
}

/// Horizontal shift of a line inside the layout box.
///
/// Negative values (line wider than the box) are clamped to 0.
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

/// One glyph with a position relative to the line start (in pixels).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlacedGlyph {
    pub(crate) character: char,
    /// X position (pen position) within the line.
    pub(crate) x: f32,
    /// Advance in pixels (for tests/diagnostics).
    pub(crate) advance: f32,
}

/// One line of the text layout.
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

/// Builds a glyph list from a word (no line break).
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

/// Layout with word wrap at `max_width` (hard breaks via `\n`).
///
/// Empty text yields no lines; empty paragraphs (`\n\n`) yield empty
/// lines so the line height is preserved. A single word wider than
/// `max_width` is broken character by character.
#[allow(dead_code)] // Default API stays for existing callers/tests.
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

/// Layout with a system font family (fallback: DejaVu Sans).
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
                // Repeated spaces: keep one, if the line
                // already has content.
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
                // Break a single over-long word character by character.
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

fn segment_length(from: Point, to: Point) -> f32 {
    ((to.x - from.x) as f32).hypot((to.y - from.y) as f32)
}

/// Anchor for each character along a polyline.
///
/// Characters are spaced evenly from the first point to the last. `offset`
/// shifts the anchor upward (positive = above the path). The anchor is the
/// bottom of the em box: the canvas preview draws `LEFT_BOTTOM` there, and
/// commit passes [`em_box_top`] to `render_text`.
pub(crate) fn polyline_char_anchors(
    points: &[Point],
    text: &str,
    offset: f32,
) -> Vec<(char, Point)> {
    if points.len() < 2 || text.is_empty() {
        return Vec::new();
    }
    let mut lengths = Vec::with_capacity(points.len());
    let mut total = 0.0f32;
    lengths.push(0.0);
    for segment in points.windows(2) {
        total += segment_length(segment[0], segment[1]);
        lengths.push(total);
    }
    let count = text.chars().count().max(1);
    let mut anchors = Vec::with_capacity(count);
    for (index, character) in text.chars().enumerate() {
        let distance = if count == 1 {
            0.0
        } else {
            total * index as f32 / (count - 1) as f32
        };
        let mut anchor = points[0];
        for (segment_index, segment) in points.windows(2).enumerate() {
            let start = lengths[segment_index];
            let length = segment_length(segment[0], segment[1]);
            let end = start + length;
            if distance <= end || segment_index + 2 == points.len() {
                let t = ((distance - start) / length.max(1e-6)).clamp(0.0, 1.0);
                anchor = Point::new(
                    (segment[0].x as f32 + (segment[1].x - segment[0].x) as f32 * t).round() as i32,
                    (segment[0].y as f32 + (segment[1].y - segment[0].y) as f32 * t - offset)
                        .round() as i32,
                );
                break;
            }
        }
        anchors.push((character, anchor));
    }
    anchors
}

/// Top-left Y that puts the em-box bottom on `anchor_y` for [`render_text`].
pub(crate) fn em_box_top(anchor_y: i32, size: f32, style: TextStyle) -> i32 {
    let size = clamp_size(size);
    let line = font_for_style(style)
        .map(|font| line_height(font, size).0)
        .unwrap_or(size * 1.2);
    anchor_y - line.round() as i32
}

/// Rasterizes `text` at `position` (top-left corner) into the surface.
///
/// Returns `true` when at least one pixel was written. Alpha is
/// multiplied by the selection coverage and the text color and composited
/// with `blend_over` (normal, straight alpha); the destination layer's alpha
/// increases only where text lies.
#[allow(clippy::too_many_arguments)]
#[allow(dead_code)] // Default API stays for existing callers/tests.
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

/// Like [`render_text`], but with a system font family (DejaVu fallback).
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

/// Renders `text` into a new transparent surface sized to the text bounds.
///
/// Returns `(surface, origin)` where `origin` is the top-left position of the
/// text within the surface (may be negative due to glyph bearings). The
/// surface is sized to fit all rendered pixels. Returns `None` for empty text
/// or when no pixels were painted.
///
/// This is used to create a floating text layer that can be transformed
/// (moved/scaled/rotated) before being committed to the document.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_text_to_surface(
    text: &str,
    position: Point,
    size: f32,
    color: Rgba8,
    style: TextStyle,
    align: TextAlign,
    family: &str,
    canvas_width: u32,
    canvas_height: u32,
) -> Option<(Surface, Point)> {
    let font = font_for_family(family, style)?;
    if text.is_empty() || color.a == 0 || canvas_width == 0 || canvas_height == 0 {
        return None;
    }
    let size = clamp_size(size);
    let available_width = (canvas_width as i32 - position.x).max(1) as f32;
    let lines = layout_text_impl(font, text, size, available_width);
    if lines.is_empty() {
        return None;
    }
    let (new_line_size, ascent) = line_height(font, size);

    // First pass: compute bounds of all glyphs.
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut baseline = position.y as f32 + ascent;

    for line in &lines {
        let align_offset = line_align_offset(align, available_width, line.width);
        for glyph in &line.glyphs {
            let (metrics, _) = font.rasterize(glyph.character, size);
            if metrics.width == 0 || metrics.height == 0 {
                continue;
            }
            let glyph_left = position.x as f32 + align_offset + glyph.x + metrics.xmin as f32;
            let glyph_top = baseline - (metrics.height as f32 + metrics.ymin as f32);
            let left = glyph_left as i32;
            let top = glyph_top as i32;
            let right = left + metrics.width as i32;
            let bottom = top + metrics.height as i32;
            min_x = min_x.min(left);
            min_y = min_y.min(top);
            max_x = max_x.max(right);
            max_y = max_y.max(bottom);
        }
        baseline += new_line_size;
    }

    if min_x > max_x || min_y > max_y {
        return None;
    }

    let width = (max_x - min_x) as u32;
    let height = (max_y - min_y) as u32;
    if width == 0 || height == 0 {
        return None;
    }

    let origin = Point::new(min_x, min_y);
    let mut surface = Surface::transparent(width, height);
    let mut painted = 0usize;
    baseline = position.y as f32 + ascent;

    for line in &lines {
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
                let px = glyph_left as i32 + (index % metrics.width) as i32 - min_x;
                let py = glyph_top as i32 + (index / metrics.width) as i32 - min_y;
                let point = Point::new(px, py);
                let alpha = (u32::from(*coverage) * u32::from(color.a) / 255) as u8;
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

    if painted > 0 {
        Some((surface, origin))
    } else {
        None
    }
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
        // The right half is outside the selection -> unchanged.
        for y in 0..40 {
            for x in 32..64 {
                assert_eq!(
                    surface.get(Point::new(x, y)),
                    original.get(Point::new(x, y)),
                    "pixel ({x},{y}) outside selection changed"
                );
            }
        }
        // The destination layer's alpha stays fully opaque (black background).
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
        // Text extends past the edge; must not panic.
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
        assert!(fonts_loaded(), "all four DejaVu variants must load");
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

        // Fall back to Regular when the requested variant does not load.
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
            "Bold+Italic"
        );
    }

    #[test]
    fn alignment_offsets_per_line() {
        assert_eq!(line_align_offset(TextAlign::Left, 100.0, 40.0), 0.0);
        assert!((line_align_offset(TextAlign::Center, 100.0, 40.0) - 30.0).abs() < 1e-6);
        assert!((line_align_offset(TextAlign::Right, 100.0, 40.0) - 60.0).abs() < 1e-6);
        // Line wider than the box, and an infinite/0 box -> no negative offset.
        assert_eq!(line_align_offset(TextAlign::Center, 10.0, 40.0), 0.0);
        assert_eq!(
            line_align_offset(TextAlign::Right, f32::INFINITY, 40.0),
            0.0
        );
        assert_eq!(line_align_offset(TextAlign::Right, 0.0, 40.0), 0.0);
        assert_eq!(TextAlign::Center.label(), "Center");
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
        assert!(bold[0].width > regular[0].width, "bold font must be wider");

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
                "style {style:?} must paint"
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
            "right-aligned text must start further right"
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
        // A second call returns the same list (database/cache).
        assert_eq!(families, system_families());
    }

    #[test]
    fn bundled_fonts_are_listed_and_render_distinctly() {
        let families = system_families();
        for expected in [
            "DejaVu Sans",
            "Lato",
            "Lato Light",
            "Lato Thin",
            "Shippori Mincho",
        ] {
            assert!(families.iter().any(|f| f == expected), "missing {expected}");
        }
        assert!(
            families
                .iter()
                .all(|f| !f.to_ascii_lowercase().starts_with("noto")),
            "broken Noto families must not appear"
        );
        let mut surface = Surface::new(160, 48, Rgba8::WHITE);
        assert!(render_text_with_family(
            &mut surface,
            None,
            "Hamburgefonstiv",
            Point::new(2, 2),
            24.0,
            Rgba8::BLACK,
            TextStyle::default(),
            TextAlign::Left,
            "DejaVu Sans",
        ));
        let dejavu = surface.clone();
        let mut lato = Surface::new(160, 48, Rgba8::WHITE);
        assert!(render_text_with_family(
            &mut lato,
            None,
            "Hamburgefonstiv",
            Point::new(2, 2),
            24.0,
            Rgba8::BLACK,
            TextStyle::default(),
            TextAlign::Left,
            "Lato",
        ));
        assert_ne!(dejavu, lato, "bundled Lato must render different pixels");
        assert!(font_for_family("Shippori Mincho", TextStyle::default()).is_some());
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
            let fallback = font_for_family("This-Font-Does-Not-Exist", style).expect("Fallback");
            assert!(
                std::ptr::eq(default, fallback),
                "unknown family must fall back to DejaVu"
            );
            // A repeated lookup uses the cache (same font pointer).
            let again = font_for_family("This-Font-Does-Not-Exist", style).expect("cache");
            assert!(std::ptr::eq(fallback, again));
        }
    }

    #[test]
    fn layout_and_render_with_family_match_default_for_dejavu() {
        let text = "Hello world with wrap";
        let default_lines = layout_text(text, 24.0, 120.0, TextStyle::default());
        let family_lines =
            layout_text_with_family(text, 24.0, 120.0, TextStyle::default(), default_family());
        assert_eq!(default_lines, family_lines);

        // Unknown family uses the DejaVu fallback: identical layout.
        let unknown_lines =
            layout_text_with_family(text, 24.0, 120.0, TextStyle::default(), "Unknown family");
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
            "text must have written pixels"
        );
    }

    fn ink_surface(family: &str, style: TextStyle) -> Surface {
        let mut surface = Surface::new(180, 48, Rgba8::WHITE);
        assert!(
            render_text_with_family(
                &mut surface,
                None,
                "Hamburgefonstiv",
                Point::new(2, 2),
                28.0,
                Rgba8::BLACK,
                style,
                TextAlign::Left,
                family,
            ),
            "{family} {:?} must paint",
            style
        );
        surface
    }

    #[test]
    fn listed_families_render_and_broken_faces_are_excluded() {
        let families = system_families();
        assert!(families.iter().any(|family| family == default_family()));
        for expected in ["Lato", "Lato Light", "Lato Thin", "Shippori Mincho"] {
            assert!(
                families.iter().any(|family| family == expected),
                "missing {expected}"
            );
        }
        assert!(
            families
                .iter()
                .all(|family| !family.to_ascii_lowercase().starts_with("noto")),
            "Noto families must not appear"
        );
        // Faces that parse but rasterize empty (Cantarell VF under release
        // fontdue) are omitted by `validated_families`. Listed names must paint
        // and must not be a silent DejaVu swap.
        for family in &families {
            let mut surface = Surface::new(64, 32, Rgba8::WHITE);
            assert!(
                render_text_with_family(
                    &mut surface,
                    None,
                    "A",
                    Point::new(1, 1),
                    24.0,
                    Rgba8::BLACK,
                    TextStyle::default(),
                    TextAlign::Left,
                    family,
                ),
                "{family} is listed but paints nothing"
            );
            if !family.eq_ignore_ascii_case(default_family()) {
                let loaded = font_for_family(family, TextStyle::default()).expect(family);
                let dejavu =
                    font_for_family(default_family(), TextStyle::default()).expect("dejavu");
                assert!(
                    !std::ptr::eq(loaded, dejavu),
                    "{family} silently fell back to DejaVu"
                );
                assert_eq!(
                    family_style_status(family, TextStyle::default()),
                    None,
                    "{family} regular should not warn"
                );
            }
        }
    }

    #[test]
    fn bold_and_italic_use_the_selected_family_face() {
        let bold = TextStyle {
            bold: true,
            italic: false,
        };
        let italic = TextStyle {
            bold: false,
            italic: true,
        };
        // Bundled Lato has no bold/italic file. Keep Lato Regular and say so
        // instead of swapping in DejaVu Bold.
        let lato = font_for_family("Lato", TextStyle::default()).expect("lato");
        let lato_bold = font_for_family("Lato", bold).expect("lato bold");
        let dejavu_bold = font_for_family(default_family(), bold).expect("dejavu bold");
        assert!(std::ptr::eq(lato, lato_bold));
        assert!(!std::ptr::eq(lato_bold, dejavu_bold));
        assert!(
            family_style_status("Lato", bold)
                .is_some_and(|note| note.contains("Bold") && note.contains("not DejaVu"))
        );
        assert!(
            family_style_status("Missing Family", bold)
                .is_some_and(|note| note.contains("DejaVu Sans"))
        );

        for family in ["Liberation Sans", "Liberation Serif", "Hack", "Open Sans"] {
            if !system_families().iter().any(|listed| listed == family) {
                continue;
            }
            let regular = ink_surface(family, TextStyle::default());
            let bold_surface = ink_surface(family, bold);
            let italic_surface = ink_surface(family, italic);
            let dejavu_bold_surface = ink_surface(default_family(), bold);
            assert_ne!(
                regular, bold_surface,
                "{family} bold must differ from regular"
            );
            assert_ne!(
                bold_surface, dejavu_bold_surface,
                "{family} bold must not be DejaVu Bold"
            );
            assert_ne!(
                regular, italic_surface,
                "{family} italic must differ from regular"
            );
            assert_eq!(family_style_status(family, bold), None, "{family} bold");
            assert_eq!(family_style_status(family, italic), None, "{family} italic");
            let bold_font = font_for_family(family, bold).expect(family);
            assert!(!std::ptr::eq(bold_font, dejavu_bold), "{family}");
        }
    }

    #[test]
    fn polyline_anchors_follow_offset_and_revisited_points() {
        let straight = [Point::new(0, 40), Point::new(90, 40)];
        let anchors = polyline_char_anchors(&straight, "AB", 0.0);
        assert_eq!(
            anchors,
            vec![('A', Point::new(0, 40)), ('B', Point::new(90, 40))]
        );
        let raised = polyline_char_anchors(&straight, "A", 12.0);
        assert_eq!(raised, vec![('A', Point::new(0, 28))]);
        assert!(polyline_char_anchors(&[Point::new(1, 1)], "A", 0.0).is_empty());
        assert!(polyline_char_anchors(&straight, "", 0.0).is_empty());

        // The last segment starts at a point that also occurred earlier.
        // Indexing by the first match would jump the midpoint to the end.
        let revisited = [
            Point::new(8, 40),
            Point::new(80, 40),
            Point::new(8, 40),
            Point::new(8, 70),
        ];
        let anchors = polyline_char_anchors(&revisited, "ABCDEFGHIJKL", 0.0);
        let (_character, midpoint) = anchors[10];
        assert!(
            (40..70).contains(&midpoint.y),
            "character on the return segment must stay on it, got {midpoint:?}"
        );
        assert_ne!(midpoint, Point::new(8, 70));
        assert_eq!(
            anchors.last().map(|(_, point)| *point),
            Some(Point::new(8, 70))
        );
    }
}

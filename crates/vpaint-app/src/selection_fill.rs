//! Flächenfüllung der aktiven Auswahl.
//!
//! Die Kontur (`selection_outline_screen`) markiert nur den Rand. Diese
//! Hilfen tönen die komplette Fläche, deren Coverage den Kontur-Schwellwert
//! erreicht, mit der Akzentfarbe. Gezeichnet wird ein einziges egui-Mesh aus
//! horizontalen Runs (vertikal zu Rechtecken zusammengefasst), nie ein Shape
//! pro Pixel.
//!
//! Die Run-Liste wird gecacht und nur neu aufgebaut, wenn sich die Maske
//! ändert. Die Prüfung ist ein Checksumme über alle Maskenbytes, damit eine
//! wiederverwendete Allokation (gleiche Zeigeradresse, neuer Inhalt) nicht
//! eine veraltete Fläche zeigt.

use eframe::egui;
use vpaint_core::Selection;

/// Deckkraft der Auswahlfläche. Liegt im geforderten Bereich 48..=64 und ist
/// etwas kräftiger als die Zieh-Vorschau (Alpha 48), damit eine bestätigte
/// Auswahl klarer lesbar bleibt, das Bild aber durchscheint.
pub(crate) const SELECTION_FILL_ALPHA: u8 = 64;

/// Convert a user-facing transparency percentage (0 = opaque, 100 = invisible)
/// into the alpha byte used by the selection fill overlay.
pub(crate) fn selection_fill_alpha(transparency: u8) -> u8 {
    let transparency = u16::from(transparency.min(100));
    (255 - ((transparency * 255 + 50) / 100)) as u8
}

/// Gleicher Schwellwert wie [`crate::app::SELECTION_OUTLINE_THRESHOLD`].
/// Ein Test koppelt die beiden Konstanten.
const FILL_THRESHOLD: u8 = 128;

/// Ab dieser Run-Zahl wird die Fläche blockweise vorberechnet, statt
/// Millionen fragmentierter Runs zu speichern. Jedes ausgewählte Pixel bleibt
/// bedeckt (konservativ, kann in diesem Extremfall Nachbarpixel mitfärben).
const MAX_EXACT_RUNS: usize = 400_000;

/// Obergrenze der Mesh-Quads pro Frame. Darüber wird die *sichtbare* Fläche
/// blockweise zusammengefasst.
const QUAD_BUDGET: usize = 16_384;

/// Horizontaler Lauf ausgewählter Pixel. `x1` ist exklusiv.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionFillRun {
    pub(crate) y: u32,
    pub(crate) x0: u32,
    pub(crate) x1: u32,
}

/// Dokumentpixel-Rechteck, exklusive Enden: `x in [x0, x1)`, `y in [y0, y1)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionFillRect {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

impl SelectionFillRect {
    pub(crate) fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    #[cfg(test)]
    fn contains(self, x: u32, y: u32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    fn intersection(self, other: Self) -> Option<Self> {
        let rect = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (!rect.is_empty()).then_some(rect)
    }
}

/// Gecachte Dokument-Rechtecke einer Auswahlmaske.
#[derive(Clone, Debug, Default)]
pub(crate) struct SelectionFillCache {
    ready: bool,
    width: u32,
    height: u32,
    threshold: u8,
    mask_len: usize,
    checksum: u64,
    rects: Vec<SelectionFillRect>,
}

impl SelectionFillCache {
    pub(crate) fn is_ready(&self) -> bool {
        self.ready
    }

    /// `true`, wenn die gecachten Rechtecke zu dieser Maske gehören.
    ///
    /// Die Checksumme liest jedes Maskenbyte. Das ist absichtlich: die
    /// Auswahl wird als Ganzes ersetzt, der Allocator kann die alte
    /// Pufferadresse aber sofort wiederverwenden.
    pub(crate) fn matches_selection(&self, selection: &Selection) -> bool {
        let mask = selection.mask();
        self.ready
            && self.width == selection.width()
            && self.height == selection.height()
            && self.threshold == FILL_THRESHOLD
            && self.mask_len == mask.len()
            && self.checksum == selection_mask_checksum(mask)
    }

    pub(crate) fn from_selection(selection: &Selection) -> Self {
        let mut cache = Self::default();
        cache.update(
            selection.mask(),
            selection.width(),
            selection.height(),
            FILL_THRESHOLD,
        );
        cache
    }

    /// Aktualisiert den Cache und gibt die Rechtecke zurück.
    pub(crate) fn update(
        &mut self,
        mask: &[u8],
        width: u32,
        height: u32,
        threshold: u8,
    ) -> &[SelectionFillRect] {
        let checksum = selection_mask_checksum(mask);
        if self.ready
            && self.width == width
            && self.height == height
            && self.threshold == threshold
            && self.mask_len == mask.len()
            && self.checksum == checksum
        {
            return &self.rects;
        }
        self.ready = true;
        self.width = width;
        self.height = height;
        self.threshold = threshold;
        self.mask_len = mask.len();
        self.checksum = checksum;
        self.rects = selection_fill_rects(mask, width, height, threshold);
        &self.rects
    }
}

/// Pixel zählt als ausgewählt, genau wie [`Selection::boundary_segments`]:
/// Coverage ungleich 0 und `>= threshold`.
#[inline]
pub(crate) fn selection_pixel_selected(coverage: u8, threshold: u8) -> bool {
    coverage > 0 && coverage >= threshold
}

/// FNV-1a über alle Bytes (8-Byte-Wörter). Kollisionen sind für die
/// Cache-Invalidierung praktisch irrelevant; jeder Byte wird gelesen.
pub(crate) fn selection_mask_checksum(mask: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let (chunks, remainder) = mask.as_chunks::<8>();
    for chunk in chunks {
        hash ^= u64::from_le_bytes(*chunk);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for &byte in remainder {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^ (mask.len() as u64).wrapping_mul(0x9E37_79B1_85EB_CA87)
}

/// Horizontale Runs der ausgewählten Pixel, zeilenweise, nicht überlappend.
///
/// Eine Maske, die kürzer ist als `width * height`, liefert nur vollständige
/// Zeilen (kein Panic). Eine längere Maske ignoriert die überzähligen Bytes.
/// `width == 0` oder `height == 0` ergibt eine leere Liste.
#[cfg(test)]
pub(crate) fn selection_fill_runs(
    mask: &[u8],
    width: u32,
    height: u32,
    threshold: u8,
) -> Vec<SelectionFillRun> {
    selection_fill_runs_capped(mask, width, height, threshold, usize::MAX).unwrap_or_default()
}

/// Wie [`selection_fill_runs`], bricht aber mit `None` ab, sobald `max_runs`
/// überschritten würde. Der Aufrufer fällt dann auf eine Blockrasterung zurück.
fn selection_fill_runs_capped(
    mask: &[u8],
    width: u32,
    height: u32,
    threshold: u8,
    max_runs: usize,
) -> Option<Vec<SelectionFillRun>> {
    if width == 0 || height == 0 || mask.is_empty() || max_runs == 0 {
        return Some(Vec::new());
    }
    let width_usize = width as usize;
    let rows = (height as usize).min(mask.len() / width_usize);
    let mut runs = Vec::new();
    for y in 0..rows {
        let row = &mask[y * width_usize..(y + 1) * width_usize];
        let mut x = 0usize;
        while x < width_usize {
            if !selection_pixel_selected(row[x], threshold) {
                x += 1;
                continue;
            }
            let x0 = x;
            x += 1;
            while x < width_usize && selection_pixel_selected(row[x], threshold) {
                x += 1;
            }
            if runs.len() >= max_runs {
                return None;
            }
            runs.push(SelectionFillRun {
                y: y as u32,
                x0: x0 as u32,
                x1: x as u32,
            });
        }
    }
    Some(runs)
}

/// Vereinigt überlappende und aneinanderstoßende Runs derselben Zeile.
///
/// Eingabe-Runs dürfen sich überlappen oder ungeordnet sein. Runs mit
/// `x0 >= x1` werden verworfen. Unterschiedliche Zeilen bleiben getrennt.
pub(crate) fn coalesce_selection_fill_runs(runs: &mut Vec<SelectionFillRun>) {
    runs.retain(|run| run.x0 < run.x1);
    if runs.len() < 2 {
        return;
    }
    runs.sort_by(|a, b| a.y.cmp(&b.y).then(a.x0.cmp(&b.x0)).then(a.x1.cmp(&b.x1)));
    let mut write = 0usize;
    for read in 1..runs.len() {
        let run = runs[read];
        let prev = runs[write];
        if run.y == prev.y && run.x0 <= prev.x1 {
            runs[write].x1 = prev.x1.max(run.x1);
        } else {
            write += 1;
            runs[write] = run;
        }
    }
    runs.truncate(write + 1);
}

/// Stapelt identische, aufeinanderfolgende Runs zu Rechtecken.
///
/// Die Runs müssen je Zeile nicht überlappen und nach `(y, x0)` sortiert sein
/// (das Ergebnis von [`coalesce_selection_fill_runs`] bzw. [`selection_fill_runs`]).
/// Eine Lücke in `y` oder ein anderer x-Bereich schließt das Rechteck.
pub(crate) fn merge_selection_fill_runs(runs: &[SelectionFillRun]) -> Vec<SelectionFillRect> {
    let mut rects = Vec::new();
    let mut open: Vec<SelectionFillRect> = Vec::new();
    let mut index = 0usize;
    while index < runs.len() {
        let y = runs[index].y;
        let row_end = runs[index..]
            .iter()
            .position(|run| run.y != y)
            .map_or(runs.len(), |offset| index + offset);
        if open.iter().any(|rect| rect.y1 != y) {
            let mut still_open = Vec::new();
            for rect in open.drain(..) {
                if rect.y1 == y {
                    still_open.push(rect);
                } else {
                    rects.push(rect);
                }
            }
            open = still_open;
        }
        let mut next_open = Vec::new();
        let mut open_index = 0usize;
        for run in &runs[index..row_end] {
            if run.x0 >= run.x1 {
                continue;
            }
            while open_index < open.len() && open[open_index].x1 <= run.x0 {
                rects.push(open[open_index]);
                open_index += 1;
            }
            if open_index < open.len()
                && open[open_index].x0 == run.x0
                && open[open_index].x1 == run.x1
                && open[open_index].y1 == y
            {
                let mut extended = open[open_index];
                extended.y1 = y.saturating_add(1);
                next_open.push(extended);
                open_index += 1;
            } else {
                while open_index < open.len() && open[open_index].x0 < run.x1 {
                    rects.push(open[open_index]);
                    open_index += 1;
                }
                next_open.push(SelectionFillRect {
                    x0: run.x0,
                    y0: y,
                    x1: run.x1,
                    y1: y.saturating_add(1),
                });
            }
        }
        rects.extend(open.iter().skip(open_index).copied());
        open = next_open;
        index = row_end;
    }
    rects.extend(open);
    rects
}

/// Runs der Maske, vertikal zu Rechtecken zusammengefasst.
///
/// Fragmentierte Masken über [`MAX_EXACT_RUNS`] werden blockweise gerastert.
/// Die Blockfläche überdeckt jedes Pixel mit Coverage `>= threshold` und kann
/// in diesem Extremfall unausgewählte Nachbarpixel mitfärben.
pub(crate) fn selection_fill_rects(
    mask: &[u8],
    width: u32,
    height: u32,
    threshold: u8,
) -> Vec<SelectionFillRect> {
    match selection_fill_runs_capped(mask, width, height, threshold, MAX_EXACT_RUNS) {
        Some(runs) => merge_selection_fill_runs(&runs),
        None => coarsen_mask_to_rects(mask, width, height, threshold, MAX_EXACT_RUNS),
    }
}

/// Schneidet Rechtecke auf `clip`. Liegt ein Rechteck komplett außerhalb oder
/// ist `clip` leer, entfällt es. Teilüberlappungen werden beschnitten.
pub(crate) fn clip_selection_fill_rects(
    rects: &[SelectionFillRect],
    clip: SelectionFillRect,
) -> Vec<SelectionFillRect> {
    if clip.is_empty() {
        return Vec::new();
    }
    rects
        .iter()
        .filter_map(|rect| rect.intersection(clip))
        .collect()
}

/// Sichtbare Dokumentpixel der Maske unter einem Bildschirm-Clip.
///
/// `image_origin` ist die Bildschirmposition der Dokumentecke (0, 0) — dieselbe
/// Abbildung wie `doc_to_screen`. Die Spanne wird auf die Maskengröße geklemmt,
/// damit eine Maske, die vom Dokument abweicht, weder überliest noch außerhalb
/// ihrer eigenen Pixel zeichnet. Nicht-endliches oder nicht-positives `zoom`
/// und leere Clips liefern `None`.
pub(crate) fn visible_selection_pixels(
    clip: egui::Rect,
    image_origin: egui::Pos2,
    zoom: f32,
    mask_width: u32,
    mask_height: u32,
) -> Option<SelectionFillRect> {
    if mask_width == 0 || mask_height == 0 || !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    if !clip.is_finite() || clip.width() <= 0.0 || clip.height() <= 0.0 {
        return None;
    }
    if !image_origin.x.is_finite() || !image_origin.y.is_finite() {
        return None;
    }
    let x = axis_span(clip.left(), clip.right(), image_origin.x, zoom, mask_width)?;
    let y = axis_span(clip.top(), clip.bottom(), image_origin.y, zoom, mask_height)?;
    let rect = SelectionFillRect {
        x0: x.0,
        y0: y.0,
        x1: x.1,
        y1: y.1,
    };
    (!rect.is_empty()).then_some(rect)
}

fn axis_span(
    screen_min: f32,
    screen_max: f32,
    origin: f32,
    zoom: f32,
    limit: u32,
) -> Option<(u32, u32)> {
    let zoom = f64::from(zoom);
    let start = ((f64::from(screen_min) - f64::from(origin)) / zoom).floor();
    let end = ((f64::from(screen_max) - f64::from(origin)) / zoom).ceil();
    if !start.is_finite() || !end.is_finite() {
        return None;
    }
    Some((
        f64_to_u32_clamped(start, limit),
        f64_to_u32_clamped(end, limit),
    ))
}

fn f64_to_u32_clamped(value: f64, limit: u32) -> u32 {
    if !value.is_finite() || value <= 0.0 {
        0
    } else if value >= f64::from(limit) {
        limit
    } else {
        value as u32
    }
}

/// Bildschirmrechteck einer Dokumentfläche. `zoom` muss positiv sein.
pub(crate) fn selection_fill_screen_rect(
    rect: SelectionFillRect,
    image_origin: egui::Pos2,
    zoom: f32,
) -> egui::Rect {
    let map = |doc: u32, origin: f32| -> f32 {
        (f64::from(origin) + f64::from(doc) * f64::from(zoom)) as f32
    };
    egui::Rect::from_min_max(
        egui::pos2(map(rect.x0, image_origin.x), map(rect.y0, image_origin.y)),
        egui::pos2(map(rect.x1, image_origin.x), map(rect.y1, image_origin.y)),
    )
}

/// Blockgröße, sodass `(width/block) * (height/block)` höchstens `max_cells` ist.
pub(crate) fn selection_fill_block_size(width: u32, height: u32, max_cells: usize) -> u32 {
    let max_cells = u64::try_from(max_cells.max(1)).unwrap_or(u64::MAX);
    let width = width.max(1);
    let height = height.max(1);
    let mut block = 1u32;
    while u64::from(width.div_ceil(block)) * u64::from(height.div_ceil(block)) > max_cells {
        let next = block.saturating_mul(2);
        if next == block || next >= width.max(height) {
            block = next.max(block);
            break;
        }
        block = next;
    }
    block.max(1)
}

/// Dehnt Rechtecke auf ein Blockraster aus und vereinigt sie.
///
/// Konservativ: jedes Quellpixel bleibt bedeckt. Unausgewählte Pixel im
/// selben Block können mitgefärbt werden. `block <= 1` kopiert die Eingabe.
pub(crate) fn coarsen_selection_fill_rects(
    rects: &[SelectionFillRect],
    block: u32,
) -> Vec<SelectionFillRect> {
    let block = block.max(1);
    if block == 1 {
        return rects
            .iter()
            .copied()
            .filter(|rect| !rect.is_empty())
            .collect();
    }
    let mut runs = Vec::new();
    for rect in rects {
        if rect.is_empty() {
            continue;
        }
        let x0 = rect.x0 / block;
        let y0 = rect.y0 / block;
        let x1 = rect.x1.saturating_add(block - 1) / block;
        let y1 = rect.y1.saturating_add(block - 1) / block;
        for y in y0..y1 {
            if x0 < x1 {
                runs.push(SelectionFillRun { y, x0, x1 });
            }
        }
    }
    coalesce_selection_fill_runs(&mut runs);
    merge_selection_fill_runs(&runs)
        .into_iter()
        .map(|rect| SelectionFillRect {
            x0: rect.x0.saturating_mul(block),
            y0: rect.y0.saturating_mul(block),
            x1: rect.x1.saturating_mul(block),
            y1: rect.y1.saturating_mul(block),
        })
        .filter(|rect| !rect.is_empty())
        .collect()
}

/// Verkleinert die Rechteckzahl auf `budget`, ohne ein Quellpixel zu verlieren.
pub(crate) fn selection_fill_rects_within_budget(
    rects: &[SelectionFillRect],
    budget: usize,
) -> Vec<SelectionFillRect> {
    if budget == 0 || rects.len() <= budget {
        return rects.to_vec();
    }
    let mut block = 2u32;
    let mut current = coarsen_selection_fill_rects(rects, block);
    while current.len() > budget && block < 4096 {
        let next = block.saturating_mul(2);
        if next == block {
            break;
        }
        block = next;
        current = coarsen_selection_fill_rects(rects, block);
    }
    if current.len() <= budget {
        return current;
    }
    let bounds = rects.iter().copied().fold(None, |acc, rect| match acc {
        None => (!rect.is_empty()).then_some(rect),
        Some(bounds) => Some(SelectionFillRect {
            x0: bounds.x0.min(rect.x0),
            y0: bounds.y0.min(rect.y0),
            x1: bounds.x1.max(rect.x1),
            y1: bounds.y1.max(rect.y1),
        }),
    });
    let Some(bounds) = bounds else {
        return Vec::new();
    };
    let span_x = bounds.x1.saturating_sub(bounds.x0).max(1);
    let span_y = bounds.y1.saturating_sub(bounds.y0).max(1);
    let forced = selection_fill_block_size(span_x, span_y, budget);
    coarsen_selection_fill_rects(rects, forced.max(block))
}

fn zoom_coarsen_block(zoom: f32) -> u32 {
    if !zoom.is_finite() || zoom >= 1.0 || zoom <= 0.0 {
        return 1;
    }
    let block = (1.0 / zoom).ceil();
    if !block.is_finite() || block < 1.0 {
        1
    } else if block > 4096.0 {
        4096
    } else {
        block as u32
    }
}

/// Sichtbare, nicht überlappende Rechtecke für das Mesh.
///
/// Bei `zoom < 1` wird auf etwa eine Bildschirmzeile pro Block vergröbert,
/// damit Teilpixel-Runs nicht vom Rasterizer verschluckt werden und die
/// Quad-Zahl mit der sichtbaren Fläche statt mit der Dokumentauflösung wächst.
pub(crate) fn prepare_visible_fill_rects(
    rects: &[SelectionFillRect],
    visible: SelectionFillRect,
    zoom: f32,
    budget: usize,
) -> Vec<SelectionFillRect> {
    let mut visible_rects = clip_selection_fill_rects(rects, visible);
    let zoom_block = zoom_coarsen_block(zoom);
    if zoom_block > 1 {
        visible_rects = clip_selection_fill_rects(
            &coarsen_selection_fill_rects(&visible_rects, zoom_block),
            visible,
        );
    }
    if visible_rects.len() > budget {
        visible_rects = clip_selection_fill_rects(
            &selection_fill_rects_within_budget(&visible_rects, budget),
            visible,
        );
    }
    visible_rects
}

/// Ein Mesh, ein Quad pro Rechteck, einheitliche Farbe. Leere Eingabe → leeres Mesh.
pub(crate) fn selection_fill_mesh(
    rects: &[SelectionFillRect],
    image_origin: egui::Pos2,
    zoom: f32,
    tint: egui::Color32,
) -> egui::Mesh {
    let mut mesh = egui::Mesh::default();
    if !zoom.is_finite() || zoom <= 0.0 {
        return mesh;
    }
    for rect in rects {
        if rect.is_empty() {
            continue;
        }
        let screen = selection_fill_screen_rect(*rect, image_origin, zoom);
        push_quad(&mut mesh, screen, tint);
    }
    mesh
}

fn push_quad(mesh: &mut egui::Mesh, rect: egui::Rect, color: egui::Color32) {
    if !rect.is_finite() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let Ok(base) = u32::try_from(mesh.vertices.len()) else {
        return;
    };
    if base > u32::MAX - 4 {
        return;
    }
    mesh.colored_vertex(rect.left_top(), color);
    mesh.colored_vertex(rect.right_top(), color);
    mesh.colored_vertex(rect.left_bottom(), color);
    mesh.colored_vertex(rect.right_bottom(), color);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base + 2, base + 1, base + 3);
}

/// Mesh der gecachten Fläche, auf den sichtbaren Bild-/Canvas-Schnitt geklemmt.
pub(crate) fn mesh_for_view(
    cache: &SelectionFillCache,
    clip: egui::Rect,
    image_origin: egui::Pos2,
    zoom: f32,
    tint: egui::Color32,
) -> Option<egui::Mesh> {
    if !cache.ready || cache.rects.is_empty() {
        return None;
    }
    let visible = visible_selection_pixels(clip, image_origin, zoom, cache.width, cache.height)?;
    let rects = prepare_visible_fill_rects(&cache.rects, visible, zoom, QUAD_BUDGET);
    let mesh = selection_fill_mesh(&rects, image_origin, zoom, tint);
    (!mesh.vertices.is_empty()).then_some(mesh)
}

fn coarsen_mask_to_rects(
    mask: &[u8],
    width: u32,
    height: u32,
    threshold: u8,
    max_cells: usize,
) -> Vec<SelectionFillRect> {
    let block = selection_fill_block_size(width, height, max_cells).max(2);
    if width == 0 || height == 0 || mask.is_empty() {
        return Vec::new();
    }
    let cells_x = width.div_ceil(block);
    let cells_y = height.div_ceil(block);
    let mut runs = Vec::new();
    for cell_y in 0..cells_y {
        let mut cell_x = 0u32;
        while cell_x < cells_x {
            if !block_selected(mask, width, height, cell_x, cell_y, block, threshold) {
                cell_x += 1;
                continue;
            }
            let x0 = cell_x;
            cell_x += 1;
            while cell_x < cells_x
                && block_selected(mask, width, height, cell_x, cell_y, block, threshold)
            {
                cell_x += 1;
            }
            runs.push(SelectionFillRun {
                y: cell_y,
                x0,
                x1: cell_x,
            });
        }
    }
    merge_selection_fill_runs(&runs)
        .into_iter()
        .filter_map(|rect| {
            let scaled = SelectionFillRect {
                x0: rect.x0.saturating_mul(block).min(width),
                y0: rect.y0.saturating_mul(block).min(height),
                x1: rect.x1.saturating_mul(block).min(width),
                y1: rect.y1.saturating_mul(block).min(height),
            };
            (!scaled.is_empty()).then_some(scaled)
        })
        .collect()
}

fn block_selected(
    mask: &[u8],
    width: u32,
    height: u32,
    cell_x: u32,
    cell_y: u32,
    block: u32,
    threshold: u8,
) -> bool {
    let x0 = cell_x.saturating_mul(block);
    let y0 = cell_y.saturating_mul(block);
    if x0 >= width || y0 >= height || width == 0 {
        return false;
    }
    let x1 = (x0 + block).min(width);
    let y1 = (y0 + block).min(height);
    let width_usize = width as usize;
    let max_row = mask.len() / width_usize;
    for y in y0..y1 {
        if y as usize >= max_row {
            break;
        }
        let row = y as usize * width_usize;
        for x in x0..x1 {
            if selection_pixel_selected(mask[row + x as usize], threshold) {
                return true;
            }
        }
    }
    false
}

/// `true`, wenn irgendein Rechteck das Pixel enthält.
#[cfg(test)]
fn selection_fill_covers(rects: &[SelectionFillRect], x: u32, y: u32) -> bool {
    rects.iter().any(|rect| rect.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::{Point, Rect, Rgba8, Surface};

    fn cover_count(rects: &[SelectionFillRect], width: u32, height: u32) -> usize {
        let mut count = 0usize;
        for y in 0..height {
            for x in 0..width {
                if selection_fill_covers(rects, x, y) {
                    count += 1;
                }
            }
        }
        count
    }

    fn assert_fill_matches_threshold(selection: &Selection, threshold: u8) {
        let rects = selection_fill_rects(
            selection.mask(),
            selection.width(),
            selection.height(),
            threshold,
        );
        let outline = selection.boundary_segments(threshold);
        let outline_again = selection.boundary_segments(threshold);
        assert_eq!(
            outline, outline_again,
            "fill generation must not mutate the mask"
        );
        for y in 0..selection.height() {
            for x in 0..selection.width() {
                let coverage = selection.coverage(Point::new(x as i32, y as i32));
                let selected = selection_pixel_selected(coverage, threshold);
                assert_eq!(
                    selection_fill_covers(&rects, x, y),
                    selected,
                    "pixel ({x},{y}) coverage {coverage}"
                );
            }
        }
        for [start, end] in &outline {
            let (left, right) = edge_sides(*start, *end);
            let left_on = pixel_on(selection, &rects, left);
            let right_on = pixel_on(selection, &rects, right);
            assert!(
                left_on ^ right_on,
                "outline edge {start:?}..{end:?} is not a fill boundary"
            );
        }
    }

    fn pixel_on(selection: &Selection, rects: &[SelectionFillRect], point: (i32, i32)) -> bool {
        if point.0 < 0
            || point.1 < 0
            || point.0 >= selection.width() as i32
            || point.1 >= selection.height() as i32
        {
            return false;
        }
        selection_fill_covers(rects, point.0 as u32, point.1 as u32)
    }

    fn edge_sides(start: Point, end: Point) -> ((i32, i32), (i32, i32)) {
        if start.y == end.y {
            let x = start.x.min(end.x);
            let y = start.y;
            ((x, y - 1), (x, y))
        } else {
            let y = start.y.min(end.y);
            let x = start.x;
            ((x - 1, y), (x, y))
        }
    }

    #[test]
    fn fill_alpha_stays_in_the_requested_range() {
        assert!((48..=64).contains(&SELECTION_FILL_ALPHA));
        assert_eq!(FILL_THRESHOLD, crate::app::SELECTION_OUTLINE_THRESHOLD);
        assert_eq!(SELECTION_FILL_ALPHA, 64);
        assert_eq!(
            selection_fill_alpha(crate::settings::DEFAULT_SELECTION_FILL_TRANSPARENCY),
            SELECTION_FILL_ALPHA
        );
        assert_eq!(selection_fill_alpha(0), 255);
        assert_eq!(selection_fill_alpha(100), 0);
        assert_eq!(selection_fill_alpha(250), 0);
    }

    #[test]
    fn runs_keep_disjoint_spans_and_coalesce_overlaps() {
        let mut mask = vec![0u8; 8 * 3];
        // Zeile 0: Pixel 0..2 und 5..7, Lücke dazwischen.
        mask[0] = 255;
        mask[1] = 255;
        mask[5] = 200;
        mask[6] = 255;
        // Zeile 1: durchgehend 1..4, wird ein Run.
        mask[8 + 1] = 255;
        mask[8 + 2] = 255;
        mask[8 + 3] = 255;
        let runs = selection_fill_runs(&mask, 8, 3, 128);
        assert_eq!(
            runs,
            vec![
                SelectionFillRun { y: 0, x0: 0, x1: 2 },
                SelectionFillRun { y: 0, x0: 5, x1: 7 },
                SelectionFillRun { y: 1, x0: 1, x1: 4 },
            ]
        );

        let mut overlapping = vec![
            SelectionFillRun { y: 0, x0: 0, x1: 4 },
            SelectionFillRun { y: 0, x0: 2, x1: 6 },
            SelectionFillRun { y: 0, x0: 8, x1: 9 },
            SelectionFillRun { y: 1, x0: 1, x1: 2 },
            SelectionFillRun { y: 0, x0: 6, x1: 7 },
            SelectionFillRun { y: 2, x0: 3, x1: 3 },
        ];
        coalesce_selection_fill_runs(&mut overlapping);
        assert_eq!(
            overlapping,
            vec![
                SelectionFillRun { y: 0, x0: 0, x1: 7 },
                SelectionFillRun { y: 0, x0: 8, x1: 9 },
                SelectionFillRun { y: 1, x0: 1, x1: 2 },
            ]
        );
    }

    #[test]
    fn vertical_merge_stacks_equal_runs_and_keeps_gaps() {
        let runs = vec![
            SelectionFillRun { y: 0, x0: 1, x1: 4 },
            SelectionFillRun { y: 1, x0: 1, x1: 4 },
            SelectionFillRun { y: 2, x0: 1, x1: 4 },
            SelectionFillRun { y: 2, x0: 6, x1: 7 },
            SelectionFillRun { y: 4, x0: 1, x1: 4 },
        ];
        assert_eq!(
            merge_selection_fill_runs(&runs),
            vec![
                SelectionFillRect {
                    x0: 1,
                    y0: 0,
                    x1: 4,
                    y1: 3
                },
                SelectionFillRect {
                    x0: 6,
                    y0: 2,
                    x1: 7,
                    y1: 3
                },
                SelectionFillRect {
                    x0: 1,
                    y0: 4,
                    x1: 4,
                    y1: 5
                },
            ]
        );
    }

    #[test]
    fn partial_coverage_follows_the_outline_threshold() {
        let mask = vec![0u8, 1, 127, 128, 200, 255, 0];
        assert_eq!(
            selection_fill_runs(&mask, 7, 1, 128),
            vec![SelectionFillRun { y: 0, x0: 3, x1: 6 }]
        );
        // threshold 0 schließt Coverage 0 trotzdem aus (wie boundary_segments).
        assert_eq!(
            selection_fill_runs(&mask, 7, 1, 0),
            vec![SelectionFillRun { y: 0, x0: 1, x1: 6 }]
        );
        assert_eq!(
            selection_fill_runs(&mask, 7, 1, 255),
            vec![SelectionFillRun { y: 0, x0: 5, x1: 6 }]
        );
        assert!(
            selection_fill_runs(&mask, 7, 1, 129)
                .iter()
                .all(|run| run.x0 >= 4)
        );
    }

    #[test]
    fn empty_and_zero_size_selections_have_no_fill() {
        assert!(selection_fill_runs(&[], 0, 0, 128).is_empty());
        assert!(selection_fill_runs(&[], 4, 0, 128).is_empty());
        assert!(selection_fill_runs(&[], 0, 4, 128).is_empty());
        assert!(selection_fill_rects(&[0, 0, 0, 0], 2, 2, 128).is_empty());
        assert!(Selection::empty(5, 4).is_empty());
        assert!(selection_fill_rects(Selection::empty(5, 4).mask(), 5, 4, 128).is_empty());
        assert!(selection_fill_rects(Selection::empty(0, 0).mask(), 0, 0, 128).is_empty());
        // Kürzere Maske: nur vollständige Zeilen, kein Panic. Längere: Extra-Bytes ignorieren.
        assert_eq!(
            selection_fill_runs(&[255, 255, 255, 255, 255], 4, 3, 128),
            vec![SelectionFillRun { y: 0, x0: 0, x1: 4 }]
        );
        let mut long = vec![0u8; 6];
        long[0] = 255;
        long[5] = 255;
        assert_eq!(
            selection_fill_runs(&long, 2, 2, 128),
            vec![SelectionFillRun { y: 0, x0: 0, x1: 1 }]
        );
    }

    #[test]
    fn clip_drops_outside_rects_and_trims_partial_overlaps() {
        let rects = vec![
            SelectionFillRect {
                x0: 0,
                y0: 0,
                x1: 10,
                y1: 10,
            },
            SelectionFillRect {
                x0: 20,
                y0: 20,
                x1: 30,
                y1: 25,
            },
            SelectionFillRect {
                x0: 40,
                y0: 1,
                x1: 42,
                y1: 2,
            },
        ];
        let clip = SelectionFillRect {
            x0: 8,
            y0: 2,
            x1: 22,
            y1: 22,
        };
        assert_eq!(
            clip_selection_fill_rects(&rects, clip),
            vec![
                SelectionFillRect {
                    x0: 8,
                    y0: 2,
                    x1: 10,
                    y1: 10
                },
                SelectionFillRect {
                    x0: 20,
                    y0: 20,
                    x1: 22,
                    y1: 22
                },
            ]
        );
        assert!(
            clip_selection_fill_rects(
                &rects,
                SelectionFillRect {
                    x0: 100,
                    y0: 100,
                    x1: 110,
                    y1: 110
                }
            )
            .is_empty()
        );
        assert!(
            clip_selection_fill_rects(
                &rects,
                SelectionFillRect {
                    x0: 1,
                    y0: 1,
                    x1: 1,
                    y1: 4
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn visible_pixels_handle_zoom_pan_and_mask_bounds() {
        let origin = egui::pos2(10.0, 20.0);
        let clip = egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(30.0, 40.0));
        assert_eq!(
            visible_selection_pixels(clip, origin, 2.0, 100, 80),
            Some(SelectionFillRect {
                x0: 0,
                y0: 0,
                x1: 10,
                y1: 10
            })
        );
        // Komplett außerhalb der Maske.
        let off = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(110.0, 110.0));
        assert_eq!(
            visible_selection_pixels(off, egui::Pos2::ZERO, 1.0, 10, 10),
            None
        );
        // Hoher Zoom: Clip deckt genau ein Dokumentpixel.
        let pixel = egui::Rect::from_min_max(egui::pos2(32.0, 48.0), egui::pos2(48.0, 64.0));
        assert_eq!(
            visible_selection_pixels(pixel, egui::Pos2::ZERO, 16.0, 64, 64),
            Some(SelectionFillRect {
                x0: 2,
                y0: 3,
                x1: 3,
                y1: 4
            })
        );
        // Maske kleiner als der sichtbare Dokumentausschnitt: auf die Maske klemmen.
        let wide = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 80.0));
        assert_eq!(
            visible_selection_pixels(wide, egui::Pos2::ZERO, 1.0, 4, 3),
            Some(SelectionFillRect {
                x0: 0,
                y0: 0,
                x1: 4,
                y1: 3
            })
        );
        // Negativer Bild-Ursprung (Bild nach links/oben geschoben).
        let view = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(10.0, 10.0));
        assert_eq!(
            visible_selection_pixels(view, egui::pos2(-5.0, -3.0), 1.0, 20, 20),
            Some(SelectionFillRect {
                x0: 5,
                y0: 3,
                x1: 15,
                y1: 13
            })
        );
        assert_eq!(
            visible_selection_pixels(view, egui::Pos2::ZERO, 0.0, 8, 8),
            None
        );
        assert_eq!(
            visible_selection_pixels(view, egui::Pos2::ZERO, f32::NAN, 8, 8),
            None
        );
        assert_eq!(
            visible_selection_pixels(egui::Rect::NOTHING, egui::Pos2::ZERO, 1.0, 8, 8),
            None
        );
    }

    #[test]
    fn screen_mapping_matches_document_corners_at_high_zoom() {
        let rect = SelectionFillRect {
            x0: 2,
            y0: 3,
            x1: 3,
            y1: 4,
        };
        let screen = selection_fill_screen_rect(rect, egui::pos2(10.0, 20.0), 16.0);
        assert_eq!(screen.min, egui::pos2(42.0, 68.0));
        assert_eq!(screen.max, egui::pos2(58.0, 84.0));
        assert_eq!(screen.width(), 16.0);
        assert_eq!(screen.height(), 16.0);
    }

    #[test]
    fn fill_matches_outline_for_rect_ellipse_lasso_and_magic_wand() {
        let rectangle = Selection::rectangle(8, 6, Rect::new(1, 1, 4, 3));
        let rects = selection_fill_rects(rectangle.mask(), 8, 6, FILL_THRESHOLD);
        assert_eq!(
            rects,
            vec![SelectionFillRect {
                x0: 1,
                y0: 1,
                x1: 5,
                y1: 4
            }]
        );
        assert_fill_matches_threshold(&rectangle, FILL_THRESHOLD);
        assert_eq!(
            crate::app::selection_outline_screen(&rectangle, |point| {
                egui::pos2(point.x as f32, point.y as f32)
            })
            .len(),
            rectangle.boundary_segments(FILL_THRESHOLD).len()
        );

        let ellipse = Selection::ellipse(14, 12, Rect::new(1, 1, 11, 9));
        assert_fill_matches_threshold(&ellipse, FILL_THRESHOLD);
        // Weiche Kante: Coverage unter dem Schwellwert ist nicht gefüllt.
        let mut saw_partial = false;
        for y in 0..ellipse.height() {
            for x in 0..ellipse.width() {
                let coverage = ellipse.coverage(Point::new(x as i32, y as i32));
                if coverage > 0 && coverage < FILL_THRESHOLD {
                    saw_partial = true;
                    assert!(!selection_fill_covers(
                        &selection_fill_rects(
                            ellipse.mask(),
                            ellipse.width(),
                            ellipse.height(),
                            FILL_THRESHOLD
                        ),
                        x,
                        y
                    ));
                }
            }
        }
        assert!(saw_partial, "ellipse should have an anti-aliased edge");

        let lasso = Selection::from_polygon(
            10,
            8,
            &[Point::new(1, 1), Point::new(8, 1), Point::new(4, 6)],
        );
        assert_fill_matches_threshold(&lasso, FILL_THRESHOLD);
        assert!(!selection_fill_rects(lasso.mask(), 10, 8, FILL_THRESHOLD).is_empty());

        let mut surface = Surface::new(6, 5, Rgba8::WHITE);
        surface.set(Point::new(2, 1), Rgba8::RED);
        surface.set(Point::new(3, 1), Rgba8::RED);
        surface.set(Point::new(3, 2), Rgba8::RED);
        let wand = vpaint_core::selection::magic_wand(
            &surface,
            Point::new(2, 1),
            0,
            vpaint_core::selection::MagicWandOptions::Contiguous,
        );
        assert_fill_matches_threshold(&wand, FILL_THRESHOLD);
        let wand_rects =
            selection_fill_rects(wand.mask(), wand.width(), wand.height(), FILL_THRESHOLD);
        assert!(selection_fill_covers(&wand_rects, 2, 1));
        assert!(selection_fill_covers(&wand_rects, 3, 1));
        assert!(selection_fill_covers(&wand_rects, 3, 2));
        assert!(!selection_fill_covers(&wand_rects, 0, 0));
        assert!(!selection_fill_covers(&wand_rects, 2, 2));
        let outline = crate::app::selection_outline_screen(&wand, |point| {
            egui::pos2(point.x as f32, point.y as f32)
        });
        assert!(!outline.is_empty());
        assert_eq!(outline.len(), wand.boundary_segments(FILL_THRESHOLD).len());
    }

    #[test]
    fn disjoint_rectangles_do_not_merge_across_a_gap() {
        let mut selection = Selection::empty(12, 6);
        selection.add_rect(Rect::new(1, 1, 3, 2));
        selection.add_rect(Rect::new(7, 1, 3, 2));
        let rects = selection_fill_rects(selection.mask(), 12, 6, FILL_THRESHOLD);
        assert_eq!(rects.len(), 2);
        assert!(selection_fill_covers(&rects, 1, 1));
        assert!(selection_fill_covers(&rects, 7, 1));
        assert!(!selection_fill_covers(&rects, 5, 1));
        assert_fill_matches_threshold(&selection, FILL_THRESHOLD);
    }

    #[test]
    fn coarsen_covers_every_source_pixel_and_mesh_stays_within_budget() {
        let rects = vec![
            SelectionFillRect {
                x0: 1,
                y0: 1,
                x1: 2,
                y1: 2,
            },
            SelectionFillRect {
                x0: 5,
                y0: 5,
                x1: 6,
                y1: 6,
            },
        ];
        let coarse = coarsen_selection_fill_rects(&rects, 4);
        assert!(selection_fill_covers(&coarse, 1, 1));
        assert!(selection_fill_covers(&coarse, 5, 5));
        assert!(coarse.len() <= rects.len());

        let mut many = Vec::new();
        for index in 0..100u32 {
            many.push(SelectionFillRect {
                x0: index * 3,
                y0: index,
                x1: index * 3 + 1,
                y1: index + 1,
            });
        }
        let budgeted = selection_fill_rects_within_budget(&many, 8);
        assert!(budgeted.len() <= 8, "got {} rects", budgeted.len());
        for source in &many {
            assert!(
                selection_fill_covers(&budgeted, source.x0, source.y0),
                "lost pixel {},{}",
                source.x0,
                source.y0
            );
        }

        let tint = egui::Color32::from_rgba_unmultiplied(10, 20, 30, SELECTION_FILL_ALPHA);
        let mesh = selection_fill_mesh(&rects, egui::pos2(0.0, 0.0), 2.0, tint);
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
        assert!(mesh.vertices.iter().all(|vertex| vertex.color == tint));
        assert!(
            selection_fill_mesh(&[], egui::Pos2::ZERO, 1.0, tint)
                .vertices
                .is_empty()
        );
    }

    #[test]
    fn low_zoom_coarsens_without_dropping_selected_pixels() {
        let rects = vec![SelectionFillRect {
            x0: 3,
            y0: 4,
            x1: 4,
            y1: 5,
        }];
        let visible = SelectionFillRect {
            x0: 0,
            y0: 0,
            x1: 32,
            y1: 32,
        };
        let prepared = prepare_visible_fill_rects(&rects, visible, 0.25, QUAD_BUDGET);
        assert!(selection_fill_covers(&prepared, 3, 4));
        assert!(!prepared.is_empty());
        // zoom 0.25 → Block 4, das Pixel liegt in Zelle (0,4)-(4,8), beschnitten auf visible.
        assert!(prepared.iter().all(|rect| rect.x1 - rect.x0 >= 1));
    }

    #[test]
    fn offscreen_and_empty_views_emit_no_mesh() {
        let mut cache = SelectionFillCache::default();
        let selection = Selection::rectangle(8, 8, Rect::new(1, 1, 3, 3));
        cache.update(selection.mask(), 8, 8, FILL_THRESHOLD);
        let off = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(120.0, 120.0));
        assert!(mesh_for_view(&cache, off, egui::Pos2::ZERO, 1.0, egui::Color32::WHITE).is_none());
        assert!(
            mesh_for_view(
                &cache,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(8.0, 8.0)),
                egui::Pos2::ZERO,
                0.0,
                egui::Color32::WHITE
            )
            .is_none()
        );
        let on = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(8.0, 8.0));
        let mesh =
            mesh_for_view(&cache, on, egui::Pos2::ZERO, 1.0, egui::Color32::WHITE).expect("mesh");
        assert_eq!(mesh.vertices.len(), 4);
    }

    #[test]
    fn cache_invalidates_when_mask_bytes_change() {
        let mut cache = SelectionFillCache::default();
        let mut mask = vec![0u8; 6];
        mask[0] = 255;
        mask[1] = 255;
        let first = cache.update(&mask, 3, 2, 128).to_vec();
        assert_eq!(
            first,
            vec![SelectionFillRect {
                x0: 0,
                y0: 0,
                x1: 2,
                y1: 1
            }]
        );
        let again = cache.update(&mask, 3, 2, 128).to_vec();
        assert_eq!(again, first);
        // Dieselbe Allokation, anderer Inhalt: Checksumme muss den Cache verwerfen.
        mask[0] = 0;
        mask[1] = 0;
        mask[4] = 255;
        let third = cache.update(&mask, 3, 2, 128).to_vec();
        assert!(selection_fill_covers(&third, 1, 1));
        assert!(!selection_fill_covers(&third, 0, 0));
        assert_ne!(third, first);
    }

    #[test]
    fn coarse_mask_fallback_still_covers_every_selected_pixel() {
        let mut mask = vec![0u8; 8 * 8];
        for y in 0..8 {
            for x in 0..8 {
                if (x + y) % 2 == 0 {
                    mask[y * 8 + x] = 255;
                }
            }
        }
        let rects = coarsen_mask_to_rects(&mask, 8, 8, 128, 4);
        for y in 0..8u32 {
            for x in 0..8u32 {
                if (x + y) % 2 == 0 {
                    assert!(selection_fill_covers(&rects, x, y), "lost {x},{y}");
                }
            }
        }
        assert!(
            rects.len() < 32,
            "expected coalesced blocks, got {}",
            rects.len()
        );
    }

    #[test]
    fn full_rectangle_collapses_to_one_rect() {
        let selection = Selection::full(40, 25);
        let rects = selection_fill_rects(selection.mask(), 40, 25, FILL_THRESHOLD);
        assert_eq!(rects.len(), 1);
        assert_eq!(cover_count(&rects, 40, 25), 40 * 25);
        assert_eq!(
            crate::app::selection_outline_screen(&selection, |point| {
                egui::pos2(point.x as f32, point.y as f32)
            })
            .len(),
            selection.boundary_segments(FILL_THRESHOLD).len()
        );
    }
}

//! Pure CPU operations the UI needs in addition to the core.
//!
//! Deliberately free of egui/wgpu types so they can be tested without a window
//! and without a GPU. The core crate stays the source of truth for the
//! document; only edits the UI offers as tools live here.

use vpaint_core::{
    BlendMode, Rgba8,
    blend::blend_over,
    brush::BrushSettings,
    geom::{Point, Rect},
    selection::Selection,
    surface::Surface,
};

/// Copies `src` shifted by `(dx, dy)` into a new transparent surface.
///
/// Used by the move tool: always translate from the original state,
/// so repeated back-and-forth moves do not lose pixels.
pub(crate) fn translated_surface(src: &Surface, dx: i32, dy: i32) -> Surface {
    let mut out = Surface::transparent(src.width(), src.height());
    translated_surface_into(src, dx, dy, &mut out);
    out
}

pub(crate) fn alpha_bounds(surface: &Surface) -> Option<Rect> {
    let mut min_x = surface.width();
    let mut min_y = surface.height();
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;
    for (index, pixel) in surface.pixels().iter().enumerate() {
        if pixel.a == 0 {
            continue;
        }
        let x = index as u32 % surface.width();
        let y = index as u32 / surface.width();
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        found = true;
    }
    found.then(|| {
        Rect::new(
            min_x as i32,
            min_y as i32,
            max_x - min_x + 1,
            max_y - min_y + 1,
        )
    })
}

/// Same translation, reusing an existing surface allocation across drag events.
pub(crate) fn translated_surface_into(src: &Surface, dx: i32, dy: i32, out: &mut Surface) {
    if out.width() != src.width() || out.height() != src.height() {
        *out = Surface::transparent(src.width(), src.height());
    }
    let w = src.width() as i32;
    let h = src.height() as i32;
    if w == 0 || h == 0 {
        out.clear();
        return;
    }

    let ty_start = dy.max(0);
    let ty_end = (h + dy).min(h);
    let tx_start = dx.max(0);
    let tx_end = (w + dx).min(w);
    if ty_end <= ty_start || tx_end <= tx_start {
        out.clear();
        return;
    }

    let src_pixels = src.pixels();
    let dst_pixels = out.pixels_mut();
    let len = (tx_end - tx_start) as usize;
    let sx = (tx_start - dx) as usize;
    for ty in 0..h {
        let row_start = ty as usize * src.width() as usize;
        let dst_row = &mut dst_pixels[row_start..row_start + src.width() as usize];
        if ty < ty_start || ty >= ty_end {
            dst_row.fill(Rgba8::TRANSPARENT);
            continue;
        }
        dst_row[..tx_start as usize].fill(Rgba8::TRANSPARENT);
        let sy = (ty - dy) as usize;
        let src_row = &src_pixels[sy * src.width() as usize + sx..][..len];
        dst_row[tx_start as usize..tx_end as usize].copy_from_slice(src_row);
        dst_row[tx_end as usize..].fill(Rgba8::TRANSPARENT);
    }
}

/// Checks whether a pixel still belongs to the fill region (same color as the
/// start point and allowed by the selection).
fn fill_candidate(
    surface: &Surface,
    selection: Option<&Selection>,
    seed: Rgba8,
    tolerance: u8,
    visited: &[bool],
    p: Point,
) -> bool {
    match surface.get(p) {
        Some(px) => {
            let index = surface.index(p).unwrap_or(usize::MAX);
            !visited[index]
                && vpaint_core::recolor_matches(px, seed, tolerance)
                && selection.is_none_or(|s| s.coverage(p) > 0)
        }
        None => false,
    }
}

/// Simple scanline flood fill (4-neighborhood) on a surface.
///
/// Honors the selection mask. Returns `false` when there was nothing to fill
/// (start point outside, not selected/covered, color already identical).
pub(crate) fn flood_fill(
    surface: &mut Surface,
    selection: Option<&Selection>,
    start: Point,
    color: Rgba8,
    tolerance: u8,
) -> bool {
    let w = surface.width() as i32;
    let h = surface.height() as i32;
    if start.x < 0 || start.y < 0 || start.x >= w || start.y >= h {
        return false;
    }
    let Some(seed) = surface.get(start) else {
        return false;
    };
    if seed == color {
        return false;
    }
    if selection.is_some_and(|s| s.coverage(start) == 0) {
        return false;
    }

    let mut filled = false;
    let mut visited = vec![false; surface.pixels().len()];
    let mut stack: Vec<Point> = vec![start];
    while let Some(p) = stack.pop() {
        if !fill_candidate(surface, selection, seed, tolerance, &visited, p) {
            continue;
        }
        let mut xl = p.x;
        while xl > 0
            && fill_candidate(
                surface,
                selection,
                seed,
                tolerance,
                &visited,
                Point::new(xl - 1, p.y),
            )
        {
            xl -= 1;
        }
        let mut xr = p.x;
        while xr + 1 < w
            && fill_candidate(
                surface,
                selection,
                seed,
                tolerance,
                &visited,
                Point::new(xr + 1, p.y),
            )
        {
            xr += 1;
        }
        for x in xl..=xr {
            let pt = Point::new(x, p.y);
            let cov = selection.map_or(255u8, |s| s.coverage(pt));
            let out = if cov == 255 {
                color
            } else {
                let base = surface.get(pt).unwrap_or(Rgba8::TRANSPARENT);
                blend_over(base, color, BlendMode::Normal, cov as f32 / 255.0)
            };
            if surface.set(pt, out) {
                filled = true;
            }
            visited[surface.index(pt).unwrap_or(usize::MAX)] = true;
        }
        for ny in [p.y - 1, p.y + 1] {
            if ny < 0 || ny >= h {
                continue;
            }
            let mut x = xl;
            while x <= xr {
                if fill_candidate(
                    surface,
                    selection,
                    seed,
                    tolerance,
                    &visited,
                    Point::new(x, ny),
                ) {
                    stack.push(Point::new(x, ny));
                    while x <= xr
                        && fill_candidate(
                            surface,
                            selection,
                            seed,
                            tolerance,
                            &visited,
                            Point::new(x, ny),
                        )
                    {
                        x += 1;
                    }
                } else {
                    x += 1;
                }
            }
        }
    }
    filled
}

/// Forces every pixel in the fill region to `color`.
///
/// Unlike [`flood_fill`], color distance, tolerance and coverage blending are
/// ignored. The region is the selection (every pixel with coverage > 0) when
/// one exists, otherwise the whole surface. The click must still land inside
/// that region. Returns `false` when the start is outside or every target
/// pixel is already `color`.
pub(crate) fn aggressive_fill(
    surface: &mut Surface,
    selection: Option<&Selection>,
    start: Point,
    color: Rgba8,
) -> bool {
    let width = surface.width() as i32;
    let height = surface.height() as i32;
    if start.x < 0 || start.y < 0 || start.x >= width || start.y >= height {
        return false;
    }
    if selection.is_some_and(|mask| mask.coverage(start) == 0) {
        return false;
    }
    let mut changed = false;
    for y in 0..height {
        for x in 0..width {
            let point = Point::new(x, y);
            if selection.is_some_and(|mask| mask.coverage(point) == 0) {
                continue;
            }
            if surface.get(point) == Some(color) {
                continue;
            }
            if surface.set(point, color) {
                changed = true;
            }
        }
    }
    changed
}

/// Clears surface pixels (alpha to 0), optionally only inside the selection.
///
/// Returns `false` when nothing changed (for example already empty).
pub(crate) fn clear_surface(surface: &mut Surface, selection: Option<&Selection>) -> bool {
    match selection {
        None => {
            let changed = surface.pixels().iter().any(|p| *p != Rgba8::TRANSPARENT);
            if changed {
                surface.fill(Rgba8::TRANSPARENT);
            }
            changed
        }
        Some(sel) if sel.is_empty() => false,
        Some(sel) => {
            let w = surface.width() as i32;
            let h = surface.height() as i32;
            let mut changed = false;
            for y in 0..h {
                for x in 0..w {
                    let pt = Point::new(x, y);
                    let cov = sel.coverage(pt);
                    if cov == 0 {
                        continue;
                    }
                    let Some(i) = surface.index(pt) else {
                        continue;
                    };
                    let px = &mut surface.pixels_mut()[i];
                    let new_a = (px.a as f32 * (1.0 - cov as f32 / 255.0)).round() as u8;
                    if new_a != px.a {
                        px.a = new_a;
                        changed = true;
                    }
                }
            }
            changed
        }
    }
}

// ---------------------------------------------------------------- Zoom-Mathe

/// Zooms around an anchor point (screen coordinates) and returns the new zoom
/// and offset. `offset` is the screen position of the document origin relative
/// to the top-left corner of the canvas.
pub(crate) fn zoom_at_math(
    zoom: f32,
    offset: (f32, f32),
    pointer: (f32, f32),
    rect_min: (f32, f32),
    factor: f32,
    min_zoom: f32,
    max_zoom: f32,
) -> (f32, (f32, f32)) {
    if !factor.is_finite() || factor <= 0.0 || zoom <= 0.0 {
        return (zoom, offset);
    }
    let new_zoom = (zoom * factor).clamp(min_zoom, max_zoom);
    if (new_zoom - zoom).abs() < f32::EPSILON {
        return (new_zoom, offset);
    }
    let origin = (rect_min.0 + offset.0, rect_min.1 + offset.1);
    let doc_x = (pointer.0 - origin.0) / zoom;
    let doc_y = (pointer.1 - origin.1) / zoom;
    let new_offset = (
        pointer.0 - rect_min.0 - doc_x * new_zoom,
        pointer.1 - rect_min.1 - doc_y * new_zoom,
    );
    (new_zoom, new_offset)
}

/// How long a single mouse-wheel tick waits before panning.
/// A second event in this window is a trackpad stream and zooms.
pub(crate) const TRACKPAD_HOLD_SECS: f64 = 0.05;
const POINT_ZOOM_SPEED: f32 = 1.0 / 200.0;
const LINE_NOTCH_ZOOM_SPEED: f32 = 8.0 / 200.0;
const LINE_PAN_SPEED: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollStep {
    pub zoom: Option<f32>,
    pub pan: Option<(f32, f32)>,
    pub hold: Option<(f64, (f32, f32))>,
}

fn finite_factor(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

fn is_mouse_notch(line: (f32, f32)) -> bool {
    let one = |v: f32| (v.abs() - 1.0).abs() < 0.05;
    (line.0.abs() < 0.05 && one(line.1)) || (line.1.abs() < 0.05 && one(line.0))
}

fn add_pan(pan: &mut Option<(f32, f32)>, x: f32, y: f32) {
    if x == 0.0 && y == 0.0 {
        return;
    }
    let (px, py) = pan.unwrap_or((0.0, 0.0));
    *pan = Some((px + x, py + y));
}

fn zoom_from_vertical(
    point_y: f32,
    notch_y: f32,
    pixel_line_y: f32,
    pinch: Option<f32>,
) -> Option<f32> {
    let mut factor = pinch.unwrap_or(1.0);
    if point_y != 0.0 || pixel_line_y != 0.0 {
        factor *= (POINT_ZOOM_SPEED * (point_y + pixel_line_y * LINE_PAN_SPEED)).exp();
    }
    if notch_y != 0.0 {
        factor *= (LINE_NOTCH_ZOOM_SPEED * notch_y).exp();
    }
    if (factor - 1.0).abs() > 0.001 {
        Some(finite_factor(factor))
    } else {
        None
    }
}

/// Vertical two-finger scroll zooms; horizontal scroll pans the surface.
/// A single mouse-wheel tick waits and pans if no stream follows.
pub(crate) fn step_scroll(
    now: f64,
    hold: Option<(f64, (f32, f32))>,
    zoom_delta: f32,
    point: (f32, f32),
    line: (f32, f32),
) -> ScrollStep {
    let mut pan = None;
    let mut hold = hold;
    if let Some((since, pending)) = hold {
        if now - since >= TRACKPAD_HOLD_SECS {
            add_pan(
                &mut pan,
                pending.0 * LINE_PAN_SPEED,
                pending.1 * LINE_PAN_SPEED,
            );
            hold = None;
        }
    }

    let pinch = zoom_delta.is_finite() && (zoom_delta - 1.0).abs() > 0.001;
    let (px, py) = if point.0.is_finite() && point.1.is_finite() {
        (point.0, point.1)
    } else {
        (0.0, 0.0)
    };
    let line = if line.0.is_finite() && line.1.is_finite() {
        line
    } else {
        (0.0, 0.0)
    };
    let line_ok = line.0 != 0.0 || line.1 != 0.0;
    add_pan(&mut pan, px, 0.0);

    if line_ok && is_mouse_notch(line) && py == 0.0 && !pinch {
        if let Some((_, pending)) = hold {
            let combined = (pending.0 + line.0, pending.1 + line.1);
            add_pan(&mut pan, combined.0 * LINE_PAN_SPEED, 0.0);
            let zoom = if combined.1.abs() >= combined.0.abs() && combined.1 != 0.0 {
                zoom_from_vertical(0.0, combined.1, 0.0, None)
            } else {
                None
            };
            return ScrollStep {
                zoom,
                pan,
                hold: None,
            };
        }
        return ScrollStep {
            zoom: None,
            pan,
            hold: Some((now, line)),
        };
    }

    let (mut notch_y, pixel_line_y) = if line_ok {
        add_pan(&mut pan, line.0 * LINE_PAN_SPEED, 0.0);
        if line.1 == 0.0 {
            (0.0, 0.0)
        } else if line.1.abs() >= 0.95 {
            (line.1, 0.0)
        } else {
            (0.0, line.1)
        }
    } else {
        (0.0, 0.0)
    };
    if let Some((_, pending)) = hold {
        if pending.0.abs() > pending.1.abs() {
            add_pan(&mut pan, pending.0 * LINE_PAN_SPEED, 0.0);
        } else {
            notch_y += pending.1;
        }
    }
    ScrollStep {
        zoom: zoom_from_vertical(py, notch_y, pixel_line_y, pinch.then_some(zoom_delta)),
        pan,
        hold: None,
    }
}

/// Screen position -> document pixel (rounded down).
pub(crate) fn screen_to_doc_math(
    pos: (f32, f32),
    rect_min: (f32, f32),
    offset: (f32, f32),
    zoom: f32,
) -> (i32, i32) {
    let zoom = zoom.max(f32::EPSILON);
    (
        ((pos.0 - rect_min.0 - offset.0) / zoom).floor() as i32,
        ((pos.1 - rect_min.1 - offset.1) / zoom).floor() as i32,
    )
}

/// Document pixel -> screen position.
pub(crate) fn doc_to_screen_math(
    p: (f32, f32),
    rect_min: (f32, f32),
    offset: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    (
        rect_min.0 + offset.0 + p.0 * zoom,
        rect_min.1 + offset.1 + p.1 * zoom,
    )
}

// ------------------------------------------------- Moving selected pixels

/// Result of a selection lift for moving selected pixels.
#[derive(Clone, Debug)]
pub(crate) struct LiftedSelection {
    /// Only the selected pixels (color, alpha × coverage), bounds-sized.
    pub(crate) floating: Surface,
    /// Base in which the selected pixels are reduced by their coverage.
    pub(crate) cleared: Surface,
    /// Bounding box of the selection at the time of the lift.
    pub(crate) bounds: Rect,
    /// Original selection (moved along during the drag).
    pub(crate) selection: Selection,
}

/// Lifts the selected pixels of the active layer into a floating surface and
/// reduces them in the base by the selection coverage.
///
/// Returns `None` for an empty selection or when the selection does not
/// intersect the surface (normal layer moving stays active then).
pub(crate) fn lift_selection(base: &Surface, selection: &Selection) -> Option<LiftedSelection> {
    let bounds = selection.bounds()?.intersect(base.bounds())?;
    if bounds.is_empty() {
        return None;
    }
    let mut floating = Surface::transparent(bounds.width, bounds.height);
    let mut cleared = base.clone();
    for y in 0..bounds.height {
        for x in 0..bounds.width {
            let point = Point::new(bounds.x + x as i32, bounds.y + y as i32);
            let Some(pixel) = base.get(point) else {
                continue;
            };
            let coverage = u32::from(selection.coverage(point));
            if coverage == 0 {
                continue;
            }
            let lifted_alpha = (u32::from(pixel.a) * coverage / 255) as u8;
            if lifted_alpha > 0 {
                floating.set(
                    Point::new(x as i32, y as i32),
                    pixel.with_alpha(lifted_alpha),
                );
            }
            let rest_alpha = (u32::from(pixel.a) * (255 - coverage) / 255) as u8;
            cleared.set(point, pixel.with_alpha(rest_alpha));
        }
    }
    Some(LiftedSelection {
        floating,
        cleared,
        bounds,
        selection: selection.clone(),
    })
}

/// Composites the cleared base with the floating surface at the drag offset.
#[cfg(test)]
pub(crate) fn compose_lifted(
    cleared: &Surface,
    floating: &Surface,
    bounds: Rect,
    dx: i32,
    dy: i32,
) -> Surface {
    let mut out = cleared.clone();
    let at = Point::new(bounds.x.saturating_add(dx), bounds.y.saturating_add(dy));
    let _ = out.blit(floating, at, BlendMode::Normal, 1.0);
    out
}

/// Surface for the current drag offset; at `(0, 0)` exactly the original.
#[cfg(test)]
pub(crate) fn moved_selection_surface(
    original: &Surface,
    lifted: &LiftedSelection,
    dx: i32,
    dy: i32,
) -> Surface {
    if dx == 0 && dy == 0 {
        original.clone()
    } else {
        compose_lifted(&lifted.cleared, &lifted.floating, lifted.bounds, dx, dy)
    }
}

pub(crate) fn moved_selection_surface_into(
    original: &Surface,
    lifted: &LiftedSelection,
    dx: i32,
    dy: i32,
    out: &mut Surface,
) {
    out.pixels_mut().copy_from_slice(original.pixels());
    if dx != 0 || dy != 0 {
        out.pixels_mut().copy_from_slice(lifted.cleared.pixels());
        let at = Point::new(
            lifted.bounds.x.saturating_add(dx),
            lifted.bounds.y.saturating_add(dy),
        );
        let _ = out.blit(&lifted.floating, at, BlendMode::Normal, 1.0);
    }
}

/// Shifts a selection mask by `(dx, dy)`; outside the canvas it is
/// abgeschnitten (Coverage 0).
pub(crate) fn translated_selection(selection: &Selection, dx: i32, dy: i32) -> Selection {
    let width = selection.width();
    let height = selection.height();
    if width == 0 || height == 0 {
        return Selection::empty(width, height);
    }
    let mut mask = vec![0u8; width as usize * height as usize];
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let source = Point::new(x - dx, y - dy);
            if source.x < 0 || source.y < 0 || source.x >= width as i32 || source.y >= height as i32
            {
                continue;
            }
            mask[(y as u32 * width + x as u32) as usize] = selection.coverage(source);
        }
    }
    Selection::from_mask(width, height, mask).unwrap_or_else(|| Selection::empty(width, height))
}

pub(crate) fn document_contains_point(point: Point, width: u32, height: u32) -> bool {
    point.x >= 0 && point.y >= 0 && (point.x as u32) < width && (point.y as u32) < height
}

pub(crate) fn clamp_point_to_document(point: Point, width: u32, height: u32) -> Point {
    if width == 0 || height == 0 {
        return Point::ZERO;
    }
    Point::new(
        point.x.clamp(0, width as i32 - 1),
        point.y.clamp(0, height as i32 - 1),
    )
}

/// Distance in the chosen unit and angle clockwise from +X.
pub(crate) fn measure_line(
    start: Point,
    end: Point,
    dpi_x: f32,
    unit: crate::settings::MeasureUnit,
) -> (f32, f32) {
    let dx = (end.x - start.x) as f32;
    let dy = (end.y - start.y) as f32;
    let pixels = dx.hypot(dy);
    let distance = match unit {
        crate::settings::MeasureUnit::Pixels => pixels,
        crate::settings::MeasureUnit::Centimeters => pixels / dpi_x.max(1.0) * 2.54,
    };
    (distance, dy.atan2(dx).to_degrees())
}

pub(crate) fn snap_measurement_angle(start: Point, end: Point, degrees: f32) -> Point {
    if degrees <= 0.0 || !degrees.is_finite() {
        return end;
    }
    let dx = (end.x - start.x) as f32;
    let dy = (end.y - start.y) as f32;
    let distance = dx.hypot(dy);
    let angle = dy.atan2(dx);
    let step = degrees.to_radians();
    let snapped = (angle / step).round() * step;
    Point::new(
        (start.x as f32 + snapped.cos() * distance).round() as i32,
        (start.y as f32 + snapped.sin() * distance).round() as i32,
    )
}

pub(crate) fn snap_point_to_guides(point: Point, guides: &[crate::app::Guide], zoom: f32) -> Point {
    if !zoom.is_finite() || zoom <= 0.0 {
        return point;
    }
    let threshold = (6.0 / zoom).max(0.5);
    let mut result = point;
    let mut best = threshold;
    for guide in guides {
        let distance = if guide.vertical {
            (point.x as f32 - guide.position).abs()
        } else {
            (point.y as f32 - guide.position).abs()
        };
        if distance <= best {
            best = distance;
            if guide.vertical {
                result.x = guide.position.round() as i32;
            } else {
                result.y = guide.position.round() as i32;
            }
        }
    }
    result
}

pub(crate) fn dynamic_brush_settings(
    settings: &BrushSettings,
    from: Point,
    to: Point,
) -> BrushSettings {
    let mut result = settings.sanitized();
    if result.airbrush {
        result.spacing = result.spacing.min(0.05);
    }
    let distance = ((to.x - from.x) as f32).hypot((to.y - from.y) as f32);
    let speed = (distance / result.radius.max(1.0)).clamp(0.0, 1.0);
    if result.dynamics_size {
        result.radius *= 1.0 - 0.5 * speed;
    }
    if result.dynamics_opacity {
        result.opacity *= 1.0 - 0.75 * speed;
    }
    result
}

pub(crate) fn split_external_command(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escape = false;
    for ch in input.chars() {
        if escape {
            current.push(ch);
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                result.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if escape {
        current.push('\\');
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::geom::Rect;

    #[test]
    fn guides_measure_distance_angle_units_and_snap() {
        let (distance, angle) = crate::ops::measure_line(
            Point::ZERO,
            Point::new(3, 4),
            127.0,
            crate::settings::MeasureUnit::Pixels,
        );
        assert_eq!(distance, 5.0);
        assert!((angle - 53.13).abs() < 0.01);
        let (centimeters, _) = crate::ops::measure_line(
            Point::ZERO,
            Point::new(127, 0),
            127.0,
            crate::settings::MeasureUnit::Centimeters,
        );
        assert!((centimeters - 2.54).abs() < 1e-5);
        let snapped = snap_measurement_angle(Point::ZERO, Point::new(10, 1), 45.0);
        assert_eq!(snapped, Point::new(10, 0));
        let guides = [crate::app::Guide {
            vertical: true,
            position: 10.0,
        }];
        assert_eq!(
            snap_point_to_guides(Point::new(8, 3), &guides, 1.0),
            Point::new(10, 3)
        );
        assert_eq!(
            snap_point_to_guides(Point::new(2, 3), &guides, 1.0),
            Point::new(2, 3)
        );
    }

    #[test]
    fn document_point_acceptance_and_clamping_cover_all_edges() {
        assert!(document_contains_point(Point::ZERO, 4, 3));
        assert!(document_contains_point(Point::new(3, 2), 4, 3));
        for point in [
            Point::new(-1, 0),
            Point::new(0, -1),
            Point::new(4, 0),
            Point::new(0, 3),
        ] {
            assert!(!document_contains_point(point, 4, 3));
        }
        assert_eq!(
            clamp_point_to_document(Point::new(-5, 9), 4, 3),
            Point::new(0, 2)
        );
        assert_eq!(
            clamp_point_to_document(Point::new(9, -5), 4, 3),
            Point::new(3, 0)
        );
        assert_eq!(clamp_point_to_document(Point::new(9, 9), 0, 0), Point::ZERO);
    }

    #[test]
    fn brush_airbrush_and_velocity_dynamics_change_real_settings() {
        let mut brush = BrushSettings::default();
        brush.airbrush = true;
        brush.dynamics_size = true;
        brush.dynamics_opacity = true;
        let slow = dynamic_brush_settings(&brush, Point::ZERO, Point::ZERO);
        let fast = dynamic_brush_settings(&brush, Point::ZERO, Point::new(100, 0));
        assert!(slow.spacing <= 0.05);
        assert!(fast.radius < slow.radius);
        assert!(fast.opacity < slow.opacity);
        assert_eq!(split_external_command("blur 2"), vec!["blur", "2"]);
        assert_eq!(
            split_external_command("cmd \"two words\""),
            vec!["cmd", "two words"]
        );
    }

    #[test]
    fn translate_moves_pixels_without_changing_them() {
        let mut src = Surface::transparent(5, 4);
        src.set(Point::new(0, 0), Rgba8::opaque(1, 2, 3));
        src.set(Point::new(3, 2), Rgba8::opaque(4, 5, 6));

        let moved = translated_surface(&src, 1, 1);
        assert_eq!(moved.get(Point::new(1, 1)), Some(Rgba8::opaque(1, 2, 3)));
        assert_eq!(moved.get(Point::new(4, 3)), Some(Rgba8::opaque(4, 5, 6)));
        assert_eq!(moved.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));

        let back = translated_surface(&moved, -1, -1);
        assert_eq!(back.get(Point::new(0, 0)), Some(Rgba8::opaque(1, 2, 3)));
        assert_eq!(back.get(Point::new(3, 2)), Some(Rgba8::opaque(4, 5, 6)));

        // Out-of-bounds pixels are clipped away.
        let clipped = translated_surface(&src, 2, 0);
        assert_eq!(clipped.get(Point::new(2, 0)), Some(Rgba8::opaque(1, 2, 3)));
        assert_eq!(clipped.get(Point::new(4, 2)), Some(Rgba8::TRANSPARENT));
    }

    #[test]
    fn flood_fill_fills_connected_region_only() {
        let mut s = Surface::new(5, 5, Rgba8::WHITE);
        // Vertical barrier splits the surface.
        for y in 0..5 {
            s.set(Point::new(2, y), Rgba8::BLACK);
        }
        assert!(flood_fill(
            &mut s,
            None,
            Point::new(0, 0),
            Rgba8::opaque(255, 0, 0),
            0
        ));
        assert_eq!(s.get(Point::new(0, 0)), Some(Rgba8::opaque(255, 0, 0)));
        assert_eq!(s.get(Point::new(1, 4)), Some(Rgba8::opaque(255, 0, 0)));
        assert_eq!(s.get(Point::new(2, 0)), Some(Rgba8::BLACK));
        assert_eq!(s.get(Point::new(3, 0)), Some(Rgba8::WHITE));

        // Clicking the already filled area again is a no-op.
        assert!(!flood_fill(
            &mut s,
            None,
            Point::new(0, 0),
            Rgba8::opaque(255, 0, 0),
            0
        ));
        // Clicking the barrier fills only the barrier.
        assert!(flood_fill(
            &mut s,
            None,
            Point::new(2, 0),
            Rgba8::opaque(0, 255, 0),
            0
        ));
        assert_eq!(s.get(Point::new(2, 4)), Some(Rgba8::opaque(0, 255, 0)));
        assert_eq!(s.get(Point::new(3, 0)), Some(Rgba8::WHITE));
    }

    #[test]
    fn flood_fill_respects_selection_mask() {
        let mut s = Surface::new(4, 4, Rgba8::WHITE);
        let sel = Selection::rectangle(4, 4, Rect::new(0, 0, 2, 4));
        assert!(flood_fill(
            &mut s,
            Some(&sel),
            Point::new(0, 0),
            Rgba8::BLACK,
            0
        ));
        assert_eq!(s.get(Point::new(1, 3)), Some(Rgba8::BLACK));
        assert_eq!(s.get(Point::new(2, 0)), Some(Rgba8::WHITE));

        // Start outside the selection does nothing.
        assert!(!flood_fill(
            &mut s,
            Some(&sel),
            Point::new(3, 0),
            Rgba8::BLACK,
            0
        ));
    }

    #[test]
    fn aggressive_fill_forces_the_region_and_ignores_tolerance_and_blending() {
        let mut varied = Surface::from_pixels(
            3,
            2,
            vec![
                Rgba8::new(10, 20, 30, 255),
                Rgba8::new(200, 10, 10, 128),
                Rgba8::new(1, 2, 3, 40),
                Rgba8::WHITE,
                Rgba8::new(9, 9, 9, 9),
                Rgba8::BLACK,
            ],
        )
        .unwrap();
        let color = Rgba8::new(4, 5, 6, 7);
        assert!(aggressive_fill(&mut varied, None, Point::new(1, 1), color));
        assert!(varied.pixels().iter().all(|pixel| *pixel == color));
        assert!(!aggressive_fill(&mut varied, None, Point::ZERO, color));

        let mut masked = Surface::new(3, 2, Rgba8::new(11, 22, 33, 255));
        let mut selection = Selection::empty(3, 2);
        selection.set_coverage(Point::new(0, 0), 255);
        selection.set_coverage(Point::new(1, 0), 12);
        selection.set_coverage(Point::new(2, 1), 200);
        assert!(!aggressive_fill(
            &mut masked,
            Some(&selection),
            Point::new(2, 0),
            color
        ));
        assert!(aggressive_fill(
            &mut masked,
            Some(&selection),
            Point::new(1, 0),
            color
        ));
        assert_eq!(masked.get(Point::new(0, 0)), Some(color));
        assert_eq!(masked.get(Point::new(1, 0)), Some(color));
        assert_eq!(masked.get(Point::new(2, 1)), Some(color));
        assert_eq!(
            masked.get(Point::new(2, 0)),
            Some(Rgba8::new(11, 22, 33, 255))
        );
        assert_eq!(
            masked.get(Point::new(0, 1)),
            Some(Rgba8::new(11, 22, 33, 255))
        );
    }

    #[test]
    fn clear_surface_respects_selection() {
        let mut s = Surface::new(4, 2, Rgba8::WHITE);
        let sel = Selection::rectangle(4, 2, Rect::new(1, 0, 2, 2));
        assert!(clear_surface(&mut s, Some(&sel)));
        assert_eq!(s.get(Point::new(0, 0)).unwrap().a, 255);
        assert_eq!(s.get(Point::new(1, 0)).unwrap().a, 0);
        assert_eq!(s.get(Point::new(2, 1)).unwrap().a, 0);
        assert_eq!(s.get(Point::new(3, 1)).unwrap().a, 255);

        let mut empty = Surface::transparent(2, 2);
        assert!(!clear_surface(&mut empty, None));
        assert!(clear_surface(&mut s, None));
        assert_eq!(s.get(Point::new(0, 0)).unwrap().a, 0);
    }

    #[test]
    fn flood_fill_tolerance_rgba_boundaries_and_visited_are_exact() {
        let seed = Rgba8::new(100, 100, 100, 100);
        let target = Rgba8::new(105, 105, 105, 105);
        let mut s = Surface::from_pixels(
            4,
            1,
            vec![
                seed,
                Rgba8::new(109, 109, 109, 110),
                Rgba8::new(111, 100, 100, 100),
                seed,
            ],
        )
        .unwrap();
        assert!(flood_fill(&mut s, None, Point::new(0, 0), target, 10));
        assert_eq!(s.pixels()[0], target);
        assert_eq!(s.pixels()[1], target);
        assert_eq!(s.pixels()[2], Rgba8::new(111, 100, 100, 100));
        assert_eq!(s.pixels()[3], seed);
        assert!(!flood_fill(&mut s, None, Point::new(0, 0), target, 10));

        let mut exact =
            Surface::from_pixels(2, 1, vec![seed, Rgba8::new(101, 100, 100, 100)]).unwrap();
        assert!(flood_fill(
            &mut exact,
            None,
            Point::new(0, 0),
            Rgba8::RED,
            0
        ));
        assert_eq!(exact.pixels()[0], Rgba8::RED);
        assert_eq!(exact.pixels()[1], Rgba8::new(101, 100, 100, 100));

        let mut selected = Surface::new(3, 1, seed);
        let selection = Selection::rectangle(3, 1, Rect::new(0, 0, 2, 1));
        assert!(flood_fill(
            &mut selected,
            Some(&selection),
            Point::new(0, 0),
            target,
            20
        ));
        assert_eq!(selected.pixels()[0], target);
        assert_eq!(selected.pixels()[1], target);
        assert_eq!(selected.pixels()[2], seed);
    }

    #[test]
    fn zoom_keeps_pointer_anchor() {
        let rect_min = (10.0, 20.0);
        let offset = (100.0, 50.0);
        let pointer = (400.0, 300.0);
        let (z0, _) = (1.0_f32, offset);
        let before = screen_to_doc_math(pointer, rect_min, offset, z0);
        let (z1, offset1) = zoom_at_math(z0, offset, pointer, rect_min, 2.0, 0.05, 32.0);
        assert!((z1 - 2.0).abs() < 1e-6);
        let after = screen_to_doc_math(pointer, rect_min, offset1, z1);
        assert_eq!(before, after);
    }

    #[test]
    fn trackpad_point_scroll_zooms_immediately() {
        let step = step_scroll(1.0, None, 1.0, (0.0, 40.0), (0.0, 0.0));
        let zoom = step.zoom.expect("point scroll zooms");
        assert!(zoom > 1.0);
        assert!(step.pan.is_none());
        assert!(step.hold.is_none());
    }

    #[test]
    fn trackpad_second_notch_zooms_instead_of_panning() {
        let first = step_scroll(1.0, None, 1.0, (0.0, 0.0), (0.0, -1.0));
        assert!(first.zoom.is_none());
        assert!(first.hold.is_some());
        let second = step_scroll(1.02, first.hold, 1.0, (0.0, 0.0), (0.0, -1.0));
        assert!(second.zoom.is_some());
        assert!(second.pan.is_none());
        assert!(second.hold.is_none());
    }

    #[test]
    fn lone_mouse_notch_pans_after_the_hold() {
        let first = step_scroll(1.0, None, 1.0, (0.0, 0.0), (0.0, -1.0));
        let later = step_scroll(
            1.0 + TRACKPAD_HOLD_SECS,
            first.hold,
            1.0,
            (0.0, 0.0),
            (0.0, 0.0),
        );
        assert!(later.zoom.is_none());
        assert_eq!(later.pan, Some((0.0, -40.0)));
        assert!(later.hold.is_none());
    }

    #[test]
    fn fractional_line_scroll_is_a_trackpad_zoom() {
        let step = step_scroll(1.0, None, 1.0, (0.0, 0.0), (0.0, -0.4));
        assert!(step.zoom.is_some());
        assert!(step.pan.is_none());
        assert!(step.hold.is_none());
    }

    #[test]
    fn batched_trackpad_notches_zoom_without_waiting() {
        let step = step_scroll(1.0, None, 1.0, (0.0, 0.0), (0.0, -3.0));
        assert!(step.zoom.is_some());
        assert!(step.hold.is_none());
        assert!(step.pan.is_none());
    }

    #[test]
    fn horizontal_point_scroll_pans_without_zooming() {
        let step = step_scroll(1.0, None, 1.0, (30.0, 0.0), (0.0, 0.0));
        assert!(step.zoom.is_none());
        assert_eq!(step.pan, Some((30.0, 0.0)));
        assert!(step.hold.is_none());
    }

    #[test]
    fn horizontal_line_scroll_pans_without_zooming() {
        let step = step_scroll(1.0, None, 1.0, (0.0, 0.0), (0.5, 0.0));
        assert!(step.zoom.is_none());
        assert_eq!(step.pan, Some((20.0, 0.0)));
        assert!(step.hold.is_none());
    }

    #[test]
    fn second_horizontal_notch_pans() {
        let first = step_scroll(1.0, None, 1.0, (0.0, 0.0), (-1.0, 0.0));
        assert!(first.hold.is_some());
        let second = step_scroll(1.02, first.hold, 1.0, (0.0, 0.0), (-1.0, 0.0));
        assert!(second.zoom.is_none());
        assert_eq!(second.pan, Some((-80.0, 0.0)));
        assert!(second.hold.is_none());
    }

    #[test]
    fn pinch_factor_is_kept() {
        let step = step_scroll(1.0, None, 1.25, (0.0, 0.0), (0.0, 0.0));
        let zoom = step.zoom.expect("pinch zooms");
        assert!((zoom - 1.25).abs() < 1e-4);
    }

    #[test]
    fn zoom_is_clamped_and_rejects_bad_factors() {
        let (z, _) = zoom_at_math(1.0, (0.0, 0.0), (5.0, 5.0), (0.0, 0.0), 1e9, 0.05, 32.0);
        assert!((z - 32.0).abs() < 1e-6);
        let (z, _) = zoom_at_math(1.0, (0.0, 0.0), (5.0, 5.0), (0.0, 0.0), 0.0, 0.05, 32.0);
        assert!((z - 1.0).abs() < 1e-6);
    }

    #[test]
    fn screen_roundtrip_maps_doc_pixels() {
        let rect_min = (10.0, 20.0);
        let offset = (30.0, 40.0);
        let zoom = 2.5;
        for p in [(7.0, 9.0), (0.0, 0.0), (-3.0, -2.0), (123.0, 456.0)] {
            let screen = doc_to_screen_math(p, rect_min, offset, zoom);
            let back = screen_to_doc_math(screen, rect_min, offset, zoom);
            assert_eq!(
                (back.0 as f32, back.1 as f32),
                p,
                "roundtrip failed for {p:?}"
            );
        }
    }
    #[test]
    fn lift_full_coverage_moves_pixels_and_clears_source() {
        let mut base = Surface::new(8, 8, Rgba8::BLACK);
        base.set(Point::new(2, 2), Rgba8::opaque(10, 20, 30));
        let selection = Selection::rectangle(8, 8, Rect::new(1, 1, 3, 3));
        let lifted = lift_selection(&base, &selection).expect("lift");
        assert_eq!(lifted.bounds, Rect::new(1, 1, 3, 3));
        // The floating surface has the bounds size; pixel (2,2) lies at (1,1) in it.
        assert_eq!((lifted.floating.width(), lifted.floating.height()), (3, 3));
        assert_eq!(
            lifted.floating.get(Point::new(1, 1)),
            Some(Rgba8::opaque(10, 20, 30))
        );
        // The source is transparent there (the color is kept),
        // and unchanged outside.
        let cleared_pixel = lifted.cleared.get(Point::new(2, 2)).expect("cleared");
        assert_eq!(cleared_pixel.a, 0);
        assert_eq!(
            (cleared_pixel.r, cleared_pixel.g, cleared_pixel.b),
            (10, 20, 30)
        );
        assert_eq!(lifted.cleared.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    }

    #[test]
    fn lift_partial_coverage_splits_alpha() {
        let mut base = Surface::new(2, 2, Rgba8::opaque(200, 100, 50));
        base.set(Point::new(1, 1), Rgba8::opaque(200, 100, 50));
        let selection = Selection::from_mask(2, 2, vec![0, 0, 0, 128]).expect("mask");
        let lifted = lift_selection(&base, &selection).expect("lift");
        let floating = lifted.floating.get(Point::new(0, 0)).expect("floating");
        let cleared = lifted.cleared.get(Point::new(1, 1)).expect("cleared");
        assert_eq!(floating.a, (255 * 128 / 255) as u8);
        assert_eq!(cleared.a, (255 * (255 - 128) / 255) as u8);
        // The color is kept in both parts.
        assert_eq!((floating.r, floating.g, floating.b), (200, 100, 50));
        assert_eq!((cleared.r, cleared.g, cleared.b), (200, 100, 50));
    }

    #[test]
    fn compose_lifted_offsets_and_zero_offset_keeps_original() {
        let mut base = Surface::new(8, 8, Rgba8::BLACK);
        base.set(Point::new(2, 2), Rgba8::opaque(10, 20, 30));
        let selection = Selection::rectangle(8, 8, Rect::new(2, 2, 1, 1));
        let lifted = lift_selection(&base, &selection).expect("lift");

        // With no movement, exactly the original.
        assert_eq!(moved_selection_surface(&base, &lifted, 0, 0), base);

        let moved = moved_selection_surface(&base, &lifted, 2, 1);
        assert_eq!(
            moved.get(Point::new(4, 3)),
            Some(Rgba8::opaque(10, 20, 30)),
            "pixel must lie at the offset"
        );
        let source = moved.get(Point::new(2, 2)).expect("source pixel");
        assert_eq!(source.a, 0, "source must be transparent");
        assert_eq!(moved.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    }

    #[test]
    fn translated_selection_moves_and_clips_mask() {
        let selection = Selection::rectangle(8, 8, Rect::new(2, 3, 1, 1));
        let moved = translated_selection(&selection, 2, -1);
        assert_eq!(moved.coverage(Point::new(4, 2)), 255);
        assert_eq!(moved.coverage(Point::new(2, 3)), 0);
        // A large shift: the mask leaves the canvas -> empty.
        let outside = translated_selection(&selection, 100, 100);
        assert!(outside.is_empty());
        assert!(outside.bounds().is_none());
    }

    #[test]
    fn lift_empty_or_zero_sized_is_rejected() {
        let base = Surface::new(8, 8, Rgba8::BLACK);
        let empty = Selection::empty(8, 8);
        assert!(lift_selection(&base, &empty).is_none());
        let zero = Surface::new(0, 0, Rgba8::BLACK);
        let selection = Selection::rectangle(0, 0, Rect::new(0, 0, 1, 1));
        assert!(lift_selection(&zero, &selection).is_none());
    }

    #[test]
    fn move_selection_commit_and_undo_restore_state() {
        let mut doc = vpaint_core::Document::new(8, 8);
        doc.active_layer_mut()
            .surface
            .set(Point::new(2, 2), Rgba8::opaque(9, 9, 9));
        let selection = Selection::rectangle(8, 8, Rect::new(2, 2, 1, 1));
        doc.set_selection(Some(selection.clone()));

        let before = doc.snapshot();
        let original = doc.active_layer().surface.clone();
        let lifted = lift_selection(&original, &selection).expect("lift");
        let moved = moved_selection_surface(&original, &lifted, 2, 1);
        doc.active_layer_mut().surface = moved;
        doc.set_selection(Some(translated_selection(&selection, 2, 1)));

        let mut history = vpaint_core::History::new(4);
        history.record_labeled(before, "Move selection");
        assert_eq!(history.undo_len(), 1);

        let snapshot = history.undo(&doc).expect("undo");
        doc.restore(snapshot);
        assert_eq!(
            doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(9, 9, 9)),
            "undo must restore the original"
        );
        assert_eq!(
            doc.selection()
                .expect("selection")
                .coverage(Point::new(2, 2)),
            255
        );
    }
}

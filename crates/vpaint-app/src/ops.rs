//! Reine CPU-Operationen, die die UI zusätzlich zum Core braucht.
//!
//! Bewusst frei von egui-/wgpu-Typen, damit sie ohne Fenster und ohne GPU
//! getestet werden können. Die Core-Crate bleibt Source of Truth für das
//! Dokument; hier liegen nur Bearbeitungen, die die UI als Werkzeug anbietet.

use vpaint_core::{
    BlendMode, Rgba8, blend::blend_over, geom::Point, selection::Selection, surface::Surface,
};

/// Kopiert `src` um `(dx, dy)` versetzt in eine neue transparente Surface.
///
/// Wird vom Move-Tool benutzt: immer aus dem Originalzustand translatieren,
/// damit wiederholtes Hin- und Herschieben keine Pixel verliert.
pub(crate) fn translated_surface(src: &Surface, dx: i32, dy: i32) -> Surface {
    let w = src.width() as i32;
    let h = src.height() as i32;
    let mut out = Surface::transparent(src.width(), src.height());
    if w == 0 || h == 0 {
        return out;
    }

    let ty_start = dy.max(0);
    let ty_end = (h + dy).min(h);
    let tx_start = dx.max(0);
    let tx_end = (w + dx).min(w);
    if ty_end <= ty_start || tx_end <= tx_start {
        return out;
    }

    let src_pixels = src.pixels();
    let dst_pixels = out.pixels_mut();
    let len = (tx_end - tx_start) as usize;
    let sx = (tx_start - dx) as usize;
    for ty in ty_start..ty_end {
        let sy = (ty - dy) as usize;
        let src_row = &src_pixels[sy * src.width() as usize + sx..][..len];
        let dst_row =
            &mut dst_pixels[ty as usize * src.width() as usize + tx_start as usize..][..len];
        dst_row.copy_from_slice(src_row);
    }
    out
}

/// Prüft, ob ein Pixel noch zum Füllbereich gehört (gleiche Farbe wie der
/// Startpunkt und von der Auswahl erlaubt).
fn fill_candidate(surface: &Surface, selection: Option<&Selection>, seed: Rgba8, p: Point) -> bool {
    match surface.get(p) {
        Some(px) => px == seed && selection.is_none_or(|s| s.coverage(p) > 0),
        None => false,
    }
}

/// Einfacher Scanline-Floodfill (4er-Nachbarschaft) auf einer Surface.
///
/// Respektiert die Auswahlmaske. Gibt `false` zurück, wenn nichts zu füllen
/// war (Startpunkt außerhalb, ausgewählt/abgedeckt, Farbe bereits identisch).
pub(crate) fn flood_fill(
    surface: &mut Surface,
    selection: Option<&Selection>,
    start: Point,
    color: Rgba8,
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
    let mut stack: Vec<Point> = vec![start];
    while let Some(p) = stack.pop() {
        if !fill_candidate(surface, selection, seed, p) {
            continue;
        }
        let mut xl = p.x;
        while xl > 0 && fill_candidate(surface, selection, seed, Point::new(xl - 1, p.y)) {
            xl -= 1;
        }
        let mut xr = p.x;
        while xr + 1 < w && fill_candidate(surface, selection, seed, Point::new(xr + 1, p.y)) {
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
        }
        for ny in [p.y - 1, p.y + 1] {
            if ny < 0 || ny >= h {
                continue;
            }
            let mut x = xl;
            while x <= xr {
                if fill_candidate(surface, selection, seed, Point::new(x, ny)) {
                    stack.push(Point::new(x, ny));
                    while x <= xr && fill_candidate(surface, selection, seed, Point::new(x, ny)) {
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

/// Löscht Pixel der Surface (Alpha auf 0), optional nur innerhalb der Auswahl.
///
/// Gibt `false` zurück, wenn nichts geändert wurde (z.B. bereits leer).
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

/// Zoomt um einen Ankerpunkt (Bildschirmkoordinaten) und liefert neuen Zoom
/// und Offset. `offset` ist die Bildschirmposition der Dokument-Origin relativ
/// zur linken oberen Ecke des Canvas.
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

/// Bildschirmposition -> Dokumentpixel (abgerundet).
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

/// Dokumentpixel -> Bildschirmposition.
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

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::geom::Rect;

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
            Rgba8::opaque(255, 0, 0)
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
            Rgba8::opaque(255, 0, 0)
        ));
        // Clicking the barrier fills only the barrier.
        assert!(flood_fill(
            &mut s,
            None,
            Point::new(2, 0),
            Rgba8::opaque(0, 255, 0)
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
            Rgba8::BLACK
        ));
        assert_eq!(s.get(Point::new(1, 3)), Some(Rgba8::BLACK));
        assert_eq!(s.get(Point::new(2, 0)), Some(Rgba8::WHITE));

        // Start outside the selection does nothing.
        assert!(!flood_fill(
            &mut s,
            Some(&sel),
            Point::new(3, 0),
            Rgba8::BLACK
        ));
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
}

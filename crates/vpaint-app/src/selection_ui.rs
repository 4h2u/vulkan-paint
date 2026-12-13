//! Auswahl-Kombinationsmodi (Replace/Add/Subtract/Intersect/Xor).
//!
//! Kapselt das Mapping von UI-Modus + Modifier-Tasten auf den effektiven
//! Modus und die Kombination mit der bestehenden Auswahl. Die eigentliche
//! Masken-Arithmetik liefert `vpaint_core::Selection::combine`.

use eframe::egui;
use vpaint_core::{
    Selection, SelectionCombineMode,
    geom::Point,
    selection::{MagicWandOptions, magic_wand},
    surface::Surface,
};

pub(crate) fn combine_label(mode: SelectionCombineMode) -> &'static str {
    match mode {
        SelectionCombineMode::Replace => "Ersetzen",
        SelectionCombineMode::Add => "Hinzufügen",
        SelectionCombineMode::Subtract => "Subtrahieren",
        SelectionCombineMode::Intersect => "Schnittmenge",
        SelectionCombineMode::Xor => "Ausschluss (XOR)",
    }
}

/// Effektiver Modus für diese Geste (wie in Paint.NET):
///
/// * `Shift` = Hinzufügen
/// * `Alt` = Subtrahieren
/// * `Shift+Alt` = Schnittmenge
/// * `Strg`/`Cmd` = Ausschluss (XOR)
/// * ohne Modifier gilt der in der UI gewählte Modus.
///
/// Hinweis: `Alt+Ziehen` ist auf manchen Linux-Desktops vom Fenstermanager
/// belegt (Fenster verschieben); dann funktioniert `Alt` nur eingeschränkt.
pub(crate) fn mode_with_modifiers(
    base: SelectionCombineMode,
    modifiers: &egui::Modifiers,
) -> SelectionCombineMode {
    match (modifiers.shift, modifiers.alt, modifiers.command) {
        (true, true, _) => SelectionCombineMode::Intersect,
        (true, false, _) => SelectionCombineMode::Add,
        (false, true, _) => SelectionCombineMode::Subtract,
        (false, false, true) => SelectionCombineMode::Xor,
        (false, false, false) => base,
    }
}

/// Kombiniert `candidate` mit `current`.
///
/// `None` bedeutet „keine Auswahl" (leeres Ergebnis). Beide Selections müssen
/// dieselben Dimensionen haben; bei Abweichung wird `None` zurückgegeben, ohne
/// zu kombinieren.
pub(crate) fn combine_selection(
    current: Option<&Selection>,
    candidate: &Selection,
    mode: SelectionCombineMode,
) -> Option<Selection> {
    let base = match current {
        Some(selection) => selection.clone(),
        None => Selection::empty(candidate.width(), candidate.height()),
    };
    // Dimensions-Mismatch: bestehende Auswahl unverändert lassen (der Aufrufer
    // meldet dann „unverändert"), statt sie versehentlich aufzuheben.
    if base.width() != candidate.width() || base.height() != candidate.height() {
        return Some(base);
    }
    let combined = base.combined(candidate, mode)?;
    if combined.is_empty() {
        None
    } else {
        Some(combined)
    }
}

// ------------------------------------------------------------------ Feather

/// Maximaler Feather-Radius (der Core clampt ebenfalls auf 0..=64).
pub(crate) const MAX_FEATHER_RADIUS: f32 = 64.0;
/// Standard-Radius beim Öffnen des Feather-Dialogs.
pub(crate) const DEFAULT_FEATHER_RADIUS: f32 = 2.0;

/// Radius auf `0..=MAX_FEATHER_RADIUS` klemmen, NaN -> 0.
pub(crate) fn feather_radius_sanitized(radius: f32) -> f32 {
    if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, MAX_FEATHER_RADIUS)
    }
}

/// Weichgezeichnete Kopie der Auswahl; Radius 0 = unverändert.
pub(crate) fn feathered_selection(selection: &Selection, radius: f32) -> Selection {
    selection.feather(feather_radius_sanitized(radius))
}

// --------------------------------------------------------------- Zauberstab

/// Zauberstab-Auswahl auf einer Surface.
///
/// `None`, wenn der Startpunkt außerhalb der Surface liegt oder das Ergebnis
/// leer wäre — dann darf die UI keinen History-Eintrag anlegen.
pub(crate) fn magic_wand_candidate(
    surface: &Surface,
    seed: Point,
    tolerance: u8,
    contiguous: bool,
) -> Option<Selection> {
    if seed.x < 0
        || seed.y < 0
        || seed.x >= surface.width() as i32
        || seed.y >= surface.height() as i32
    {
        return None;
    }
    let options = if contiguous {
        MagicWandOptions::Contiguous
    } else {
        MagicWandOptions::Global
    };
    let selection = magic_wand(surface, seed, tolerance, options);
    (!selection.is_empty()).then_some(selection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vpaint_core::geom::{Point, Rect};

    fn rect_selection(width: u32, height: u32, x: i32, y: i32, w: u32, h: u32) -> Selection {
        Selection::rectangle(width, height, Rect::new(x, y, w, h))
    }

    #[test]
    fn modifiers_override_the_selected_mode() {
        let base = SelectionCombineMode::Replace;
        let none = egui::Modifiers::default();
        assert_eq!(mode_with_modifiers(base, &none), base);

        let shift = egui::Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(mode_with_modifiers(base, &shift), SelectionCombineMode::Add);

        let alt = egui::Modifiers {
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            mode_with_modifiers(base, &alt),
            SelectionCombineMode::Subtract
        );

        let shift_alt = egui::Modifiers {
            shift: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            mode_with_modifiers(base, &shift_alt),
            SelectionCombineMode::Intersect
        );

        let command = egui::Modifiers {
            command: true,
            ..Default::default()
        };
        assert_eq!(
            mode_with_modifiers(base, &command),
            SelectionCombineMode::Xor
        );

        // Shift+Alt gewinnt gegen Strg.
        let all = egui::Modifiers {
            shift: true,
            alt: true,
            command: true,
            ..Default::default()
        };
        assert_eq!(
            mode_with_modifiers(base, &all),
            SelectionCombineMode::Intersect
        );
    }

    #[test]
    fn labels_are_unique() {
        let mut labels: Vec<&str> = SelectionCombineMode::ALL
            .iter()
            .map(|m| combine_label(*m))
            .collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), SelectionCombineMode::COUNT);
    }

    #[test]
    fn combine_modes_apply_expected_mask_math() {
        let (w, h) = (10u32, 10u32);
        let base = rect_selection(w, h, 0, 0, 6, 6); // A: x/y 0..6
        let candidate = rect_selection(w, h, 4, 4, 6, 6); // B: x/y 4..10
        let inside_a_only = Point::new(0, 0);
        let overlap = Point::new(5, 5);
        let inside_b_only = Point::new(9, 9);
        let outside = Point::new(9, 0);

        let replace = combine_selection(Some(&base), &candidate, SelectionCombineMode::Replace)
            .expect("replace yields a selection");
        assert_eq!(replace.coverage(inside_a_only), 0);
        assert_eq!(replace.coverage(overlap), 255);
        assert_eq!(replace.coverage(inside_b_only), 255);

        let add = combine_selection(Some(&base), &candidate, SelectionCombineMode::Add)
            .expect("add yields a selection");
        assert_eq!(add.coverage(inside_a_only), 255);
        assert_eq!(add.coverage(overlap), 255);
        assert_eq!(add.coverage(inside_b_only), 255);
        assert_eq!(add.coverage(outside), 0);

        let subtract = combine_selection(Some(&base), &candidate, SelectionCombineMode::Subtract)
            .expect("subtract yields a selection");
        assert_eq!(subtract.coverage(inside_a_only), 255);
        assert_eq!(subtract.coverage(overlap), 0);
        assert_eq!(subtract.coverage(inside_b_only), 0);

        let intersect = combine_selection(Some(&base), &candidate, SelectionCombineMode::Intersect)
            .expect("intersect yields a selection");
        assert_eq!(intersect.coverage(inside_a_only), 0);
        assert_eq!(intersect.coverage(overlap), 255);
        assert_eq!(intersect.coverage(inside_b_only), 0);

        let xor = combine_selection(Some(&base), &candidate, SelectionCombineMode::Xor)
            .expect("xor yields a selection");
        assert_eq!(xor.coverage(inside_a_only), 255);
        assert_eq!(xor.coverage(overlap), 0);
        assert_eq!(xor.coverage(inside_b_only), 255);
    }

    #[test]
    fn combine_without_existing_selection() {
        let (w, h) = (8u32, 8u32);
        let candidate = rect_selection(w, h, 2, 2, 3, 3);
        for mode in [
            SelectionCombineMode::Replace,
            SelectionCombineMode::Add,
            SelectionCombineMode::Xor,
        ] {
            let combined = combine_selection(None, &candidate, mode)
                .unwrap_or_else(|| panic!("{mode:?} without base must yield the candidate"));
            assert_eq!(combined.coverage(Point::new(2, 2)), 255);
        }
        for mode in [
            SelectionCombineMode::Subtract,
            SelectionCombineMode::Intersect,
        ] {
            assert!(
                combine_selection(None, &candidate, mode).is_none(),
                "{mode:?} without base must yield no selection"
            );
        }
    }

    #[test]
    fn subtract_everything_yields_no_selection() {
        let (w, h) = (6u32, 6u32);
        let base = rect_selection(w, h, 0, 0, 6, 6);
        let candidate = rect_selection(w, h, 0, 0, 6, 6);
        assert!(
            combine_selection(Some(&base), &candidate, SelectionCombineMode::Subtract).is_none()
        );
    }

    #[test]
    fn dimension_mismatch_keeps_existing_selection() {
        let (w, h) = (8u32, 8u32);
        let base = rect_selection(w, h, 0, 0, 4, 4);
        let other = rect_selection(4, 4, 0, 0, 2, 2);
        let result = combine_selection(Some(&base), &other, SelectionCombineMode::Add)
            .expect("mismatch keeps the existing selection");
        assert_eq!(result, base);
    }

    #[test]
    fn feather_zero_and_nan_are_identity() {
        let base = rect_selection(12, 12, 3, 3, 6, 6);
        assert_eq!(feathered_selection(&base, 0.0), base);
        assert_eq!(feathered_selection(&base, f32::NAN), base);
        assert_eq!(feathered_selection(&base, -4.0), base);
    }

    #[test]
    fn feather_creates_soft_edge_and_clamps_radius() {
        let base = rect_selection(16, 16, 4, 4, 8, 8);
        let soft = feathered_selection(&base, 2.0);
        assert_ne!(soft, base, "feather must change the mask edge");
        // Far outside stays unselected, far inside stays fully selected.
        assert_eq!(soft.coverage(Point::new(0, 0)), 0);
        assert_eq!(soft.coverage(Point::new(8, 8)), 255);
        // Some edge pixel gained partial coverage.
        let has_partial = (0..16).any(|y| {
            (0..16).any(|x| {
                let coverage = soft.coverage(Point::new(x, y));
                coverage > 0 && coverage < 255
            })
        });
        assert!(has_partial, "feather must produce anti-aliased coverage");
        // Radius values above the limit behave like the limit.
        assert_eq!(
            feathered_selection(&base, 1_000.0),
            feathered_selection(&base, MAX_FEATHER_RADIUS)
        );
    }

    #[test]
    fn magic_wand_contiguous_respects_islands() {
        // 5x1: rot, rot, grün, rot, rot — Inseln dürfen nur contiguous trennen.
        let mut surface = Surface::new(5, 1, vpaint_core::Rgba8::opaque(200, 0, 0));
        surface.set(Point::new(2, 0), vpaint_core::Rgba8::opaque(0, 200, 0));
        let seed = Point::new(0, 0);

        let contiguous =
            magic_wand_candidate(&surface, seed, 0, true).expect("contiguous selection");
        assert_eq!(contiguous.coverage(Point::new(0, 0)), 255);
        assert_eq!(contiguous.coverage(Point::new(1, 0)), 255);
        assert_eq!(contiguous.coverage(Point::new(2, 0)), 0);
        assert_eq!(contiguous.coverage(Point::new(3, 0)), 0);
        assert_eq!(contiguous.coverage(Point::new(4, 0)), 0);

        let global = magic_wand_candidate(&surface, seed, 0, false).expect("global selection");
        assert_eq!(global.coverage(Point::new(3, 0)), 255);
        assert_eq!(global.coverage(Point::new(4, 0)), 255);
        assert_eq!(global.coverage(Point::new(2, 0)), 0);
    }

    #[test]
    fn magic_wand_tolerance_and_bounds() {
        let mut surface = Surface::new(4, 1, vpaint_core::Rgba8::opaque(100, 100, 100));
        surface.set(Point::new(1, 0), vpaint_core::Rgba8::opaque(140, 100, 100));
        surface.set(Point::new(2, 0), vpaint_core::Rgba8::opaque(200, 100, 100));
        // Distance 40 to pixel 1; tolerance 40 includes it, pixel 2 (distance 100) not.
        let selection =
            magic_wand_candidate(&surface, Point::new(0, 0), 40, true).expect("selection");
        assert_eq!(selection.coverage(Point::new(1, 0)), 255);
        assert_eq!(selection.coverage(Point::new(2, 0)), 0);

        // Seed outside the surface -> no selection (and no history entry).
        assert!(magic_wand_candidate(&surface, Point::new(-1, 0), 0, true).is_none());
        assert!(magic_wand_candidate(&surface, Point::new(4, 0), 0, true).is_none());
        assert!(magic_wand_candidate(&surface, Point::new(0, 1), 0, true).is_none());
    }
}

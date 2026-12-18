//! Cross-crate tests: selection feathering and the magic wand tool.
//!
//! `Selection::feather` is verified against an independent separable-Gaussian
//! reference on the coverage mask plus symmetry/edge properties; `magic_wand`
//! is verified for tolerance semantics (maximum per-channel distance including
//! alpha), Contiguous vs. Global traversal, borders and combination with the
//! existing selection modes used by the editor.

mod common;

use common::TempDir;
use vpaint_core::{
    Document, History, MAX_GAUSSIAN_RADIUS, MagicWandOptions, Point, Rect, Rgba8, Selection,
    SelectionCombineMode, Surface, gaussian_kernel, gaussian_radius, gaussian_sigma, magic_wand,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

// ---------------------------------------------------------------------------
// Feather
// ---------------------------------------------------------------------------

/// Independent re-implementation of the documented mask feathering: separable
/// Gaussian on the 8-bit coverage values, f32 intermediate passes, edge-repeat.
fn reference_feather(selection: &Selection, radius: f32) -> Selection {
    let sanitized = if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, MAX_GAUSSIAN_RADIUS)
    };
    let kernel_radius = sanitized.round() as usize;
    let width = selection.width() as usize;
    let height = selection.height() as usize;
    if kernel_radius == 0 || width == 0 || height == 0 {
        return selection.clone();
    }
    let sigma = (sanitized / 2.0).max(0.5);
    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut weights: Vec<f32> = (0..=kernel_radius)
        .map(|k| {
            let k = k as f32;
            (-(k * k) / two_sigma_sq).exp()
        })
        .collect();
    let normalization = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    for weight in &mut weights {
        *weight /= normalization;
    }
    let clamp = |index: i64, len: usize| index.clamp(0, len as i64 - 1) as usize;
    let mask = selection.mask();

    let mut horizontal = vec![0.0f32; width * height];
    for y in 0..height {
        for x in 0..width {
            let mut accumulator = 0.0f32;
            for (k, &weight) in weights.iter().enumerate() {
                let left = y * width + clamp(x as i64 - k as i64, width);
                accumulator += f32::from(mask[left]) / 255.0 * weight;
                if k > 0 {
                    let right = y * width + clamp(x as i64 + k as i64, width);
                    accumulator += f32::from(mask[right]) / 255.0 * weight;
                }
            }
            horizontal[y * width + x] = accumulator;
        }
    }

    let mut result = vec![0u8; width * height];
    for y in 0..height {
        for x in 0..width {
            let mut accumulator = 0.0f32;
            for (k, &weight) in weights.iter().enumerate() {
                let top = clamp(y as i64 - k as i64, height) * width + x;
                accumulator += horizontal[top] * weight;
                if k > 0 {
                    let bottom = clamp(y as i64 + k as i64, height) * width + x;
                    accumulator += horizontal[bottom] * weight;
                }
            }
            result[y * width + x] = (accumulator.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    Selection::from_mask(selection.width(), selection.height(), result).expect("mask length")
}

#[test]
fn feather_radius_zero_and_sanitized_zero_are_exact_clones() {
    let selection = Selection::rectangle(12, 9, Rect::new(2, 2, 5, 4));
    for radius in [0.0f32, -3.0, -0.4, f32::NAN] {
        let feathered = selection.feather(radius);
        assert_eq!(
            feathered, selection,
            "radius {radius} must be a byte-exact clone"
        );
        assert_eq!(
            selection.feather(radius).coverage(Point::new(3, 3)),
            selection.coverage(Point::new(3, 3))
        );
    }
}

#[test]
fn feather_matches_the_independent_gaussian_reference() {
    let selections = [
        Selection::rectangle(12, 9, Rect::new(2, 2, 5, 4)),
        Selection::ellipse(12, 9, Rect::new(1, 1, 10, 7)),
        Selection::full(7, 7),
    ];
    for selection in &selections {
        for radius in [0.5f32, 1.0, 2.0, 2.5, 3.0, 5.0, 12.0] {
            let actual = selection.feather(radius);
            let expected = reference_feather(selection, radius);
            assert_eq!(
                actual, expected,
                "feather radius {radius} differs from the independent reference"
            );
        }
    }
}

#[test]
fn feather_is_symmetric_and_softens_the_rect_edge() {
    let selection = Selection::rectangle(15, 15, Rect::new(5, 5, 5, 5));
    let feathered = selection.feather(2.0);

    // Interior stays fully selected, far outside stays unselected.
    assert_eq!(feathered.coverage(Point::new(7, 7)), 255);
    assert_eq!(feathered.coverage(Point::new(0, 0)), 0);
    // The hard edge becomes a soft ramp: a pixel just outside now has coverage.
    let just_outside = feathered.coverage(Point::new(4, 7));
    assert!(
        just_outside > 0 && just_outside < 255,
        "edge must be softended, got coverage {just_outside}"
    );
    // Symmetry around the selection centre (7, 7): x/y 4 <-> 10.
    assert_eq!(
        just_outside,
        feathered.coverage(Point::new(10, 7)),
        "feathering must be symmetric horizontally"
    );
    assert_eq!(
        feathered.coverage(Point::new(7, 4)),
        feathered.coverage(Point::new(7, 10)),
        "feathering must be symmetric vertically"
    );
}

#[test]
fn feather_uniform_masks_stay_uniform() {
    // Edge-repeat clamping means empty/full masks stay empty/full.
    let full = Selection::full(10, 8);
    let empty = Selection::empty(10, 8);
    for radius in [1.0f32, 3.0, 8.0] {
        let feathered_full = full.feather(radius);
        for y in 0..8 {
            for x in 0..10 {
                let coverage = feathered_full.coverage(Point::new(x, y));
                assert!(
                    coverage >= 254,
                    "radius {radius}: full mask softened at ({x},{y}) to {coverage}"
                );
            }
        }
        assert!(
            empty.feather(radius).is_empty(),
            "empty mask must stay empty"
        );
    }
}

#[test]
fn feather_is_non_mutating_and_clamps_large_radii() {
    let selection = Selection::rectangle(20, 20, Rect::new(8, 8, 4, 4));
    let before = selection.clone();
    let feathered = selection.feather(1000.0); // clamped to 64
    assert_eq!(selection, before, "feather must not mutate the receiver");
    assert!(!feathered.is_empty());
    // Equal to explicitly clamping the radius.
    assert_eq!(feathered, selection.feather(MAX_GAUSSIAN_RADIUS));
    // The kernel metadata used for feathering stays consistent.
    assert_eq!(gaussian_radius(1000.0), MAX_GAUSSIAN_RADIUS as usize);
    assert!(gaussian_sigma(1000.0) > 0.0);
    assert!(gaussian_kernel(1.0).len() == 2);
}

#[test]
fn feather_on_document_selection_is_undoable() {
    let mut doc = Document::new(16, 16);
    doc.set_selection(Some(Selection::rectangle(16, 16, Rect::new(4, 4, 8, 8))));
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    let current = doc.selection().cloned().expect("selection");
    let feathered = current.feather(3.0);
    doc.set_selection(Some(feathered));
    assert!(
        doc.selection()
            .expect("feathered")
            .coverage(Point::new(3, 8))
            > 0
    );

    let previous = history.undo(&doc).expect("undo feather");
    doc.restore(previous);
    assert_eq!(doc.selection(), before.selection.as_ref());
    assert_eq!(
        doc.selection()
            .expect("restored")
            .coverage(Point::new(3, 8)),
        0
    );
}

#[test]
fn feathered_selection_masks_an_effect_softly() {
    // Editor path: feather the selection, then apply a masked effect.
    use vpaint_core::apply_masked;

    let mut doc = Document::new(12, 12);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    let selection = Selection::rectangle(12, 12, Rect::new(4, 4, 4, 4)).feather(1.0);
    let base = doc.active_layer().surface.clone();
    let inverted = {
        let mut surface = base.clone();
        for slot in surface.pixels_mut() {
            *slot = Rgba8::new(255, 255, 255, slot.a);
        }
        surface
    };
    let masked = apply_masked(&base, &inverted, Some(&selection));

    // Centre fully white, far corner black, edge a partial mix.
    assert_eq!(masked.get(Point::new(5, 5)), Some(Rgba8::WHITE));
    assert_eq!(masked.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    assert!(
        masked
            .pixels()
            .iter()
            .any(|color| color.r > 0 && color.r < 255),
        "feathered mask must produce partial coverage blending"
    );
}

#[test]
fn feather_project_roundtrip_is_not_needed_but_selection_is_ephemeral() {
    // Sanity: selections (including feathered masks) are not part of the
    // .vpaint schema — they are document state only. A project round trip keeps
    // the layer pixels, not the selection.
    use vpaint_io::{load_project, save_project};

    let dir = TempDir::new("feather-project");
    let path = dir.file("feathered.vpaint");
    let mut doc = Document::new(6, 6);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.set_selection(Some(
        Selection::rectangle(6, 6, Rect::new(1, 1, 4, 4)).feather(1.0),
    ));
    save_project(&doc, &path).expect("save");
    let loaded = load_project(&path).expect("load");
    assert!(loaded.selection().is_none(), "selections are ephemeral");
    assert_eq!(loaded.composite(), doc.composite());
}

// ---------------------------------------------------------------------------
// Magic wand
// ---------------------------------------------------------------------------

/// 2-colour surface with a disconnected island of the seed colour.
fn wand_surface() -> Surface {
    // 6x4 red background with a blue vertical bar at x=3 and a single red
    // island at (5, 0) behind the bar (disconnected from the left red region).
    let mut surface = Surface::new(6, 4, pixel(200, 20, 20, 255));
    for y in 0..4 {
        surface.set(Point::new(3, y), pixel(20, 20, 200, 255));
    }
    surface
}

#[test]
fn magic_wand_options_metadata_is_stable() {
    assert_eq!(MagicWandOptions::COUNT, 2);
    assert_eq!(MagicWandOptions::ALL.len(), MagicWandOptions::COUNT);
    assert_eq!(MagicWandOptions::default(), MagicWandOptions::Contiguous);
    assert_eq!(MagicWandOptions::Contiguous.label(), "Contiguous");
    assert_eq!(MagicWandOptions::Global.label(), "Global");
    for (options, name) in MagicWandOptions::ALL
        .into_iter()
        .zip(["contiguous", "global"])
    {
        assert_eq!(
            serde_json::to_string(&options).unwrap(),
            format!("\"{name}\"")
        );
        assert_eq!(format!("{options}"), options.label());
    }
}

#[test]
fn magic_wand_exact_match_contiguous_respects_connectivity() {
    let surface = wand_surface();
    let contiguous = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Contiguous);
    // Left red region selected, blue bar and the right island not.
    assert_eq!(contiguous.coverage(Point::new(0, 0)), 255);
    assert_eq!(contiguous.coverage(Point::new(2, 3)), 255);
    assert_eq!(contiguous.coverage(Point::new(3, 0)), 0, "blue bar");
    assert_eq!(
        contiguous.coverage(Point::new(4, 0)),
        0,
        "disconnected island"
    );
    assert_eq!(
        contiguous.coverage(Point::new(5, 3)),
        0,
        "right red area is unreachable behind the full-height bar"
    );

    let global = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Global);
    assert_eq!(global.coverage(Point::new(4, 0)), 255, "island is global");
    assert_eq!(
        global.coverage(Point::new(3, 0)),
        0,
        "blue bar still excluded"
    );
    assert!(global.bounds().is_some());
}

#[test]
fn magic_wand_tolerance_is_the_maximum_per_channel_distance_including_alpha() {
    let mut surface = Surface::new(3, 1, pixel(100, 100, 100, 255));
    surface.set(Point::new(1, 0), pixel(110, 100, 100, 255)); // +10 red
    surface.set(Point::new(2, 0), pixel(100, 100, 100, 245)); // -10 alpha

    for tolerance in [0u8, 9] {
        let selection = magic_wand(
            &surface,
            Point::new(0, 0),
            tolerance,
            MagicWandOptions::Global,
        );
        assert_eq!(selection.coverage(Point::new(0, 0)), 255);
        assert_eq!(selection.coverage(Point::new(1, 0)), 0, "tol {tolerance}");
        assert_eq!(
            selection.coverage(Point::new(2, 0)),
            0,
            "tol {tolerance} alpha"
        );
    }
    let selection = magic_wand(&surface, Point::new(0, 0), 10, MagicWandOptions::Global);
    assert_eq!(
        selection.coverage(Point::new(1, 0)),
        255,
        "distance exactly 10"
    );
    assert_eq!(
        selection.coverage(Point::new(2, 0)),
        255,
        "alpha distance 10"
    );

    // The maximum (not the sum) of channel distances is used: red 10, green 9
    // => distance 10, so tolerance 9 excludes and 10 includes.
    let mut mixed = Surface::new(2, 1, pixel(100, 100, 100, 255));
    mixed.set(Point::new(1, 0), pixel(110, 109, 100, 255));
    let tolerance_nine = magic_wand(&mixed, Point::new(0, 0), 9, MagicWandOptions::Global);
    assert_eq!(tolerance_nine.coverage(Point::new(1, 0)), 0);
    let tolerance_ten = magic_wand(&mixed, Point::new(0, 0), 10, MagicWandOptions::Global);
    assert_eq!(tolerance_ten.coverage(Point::new(1, 0)), 255);
}

#[test]
fn magic_wand_handles_borders_and_empty_surfaces() {
    let surface = wand_surface();
    // Out-of-bounds seeds yield an empty selection.
    for seed in [
        Point::new(-1, 0),
        Point::new(0, -1),
        Point::new(6, 0),
        Point::new(0, 4),
    ] {
        let selection = magic_wand(&surface, seed, 255, MagicWandOptions::Contiguous);
        assert!(selection.is_empty(), "seed {seed:?} must yield nothing");
        assert_eq!(selection.width(), surface.width());
    }

    let empty = Surface::transparent(0, 0);
    let selection = magic_wand(&empty, Point::new(0, 0), 10, MagicWandOptions::Global);
    assert!(selection.is_empty());

    // Tolerance 255 selects matching everything reachable (the whole image is
    // connected), and every pixel globally.
    let all_contiguous = magic_wand(
        &surface,
        Point::new(0, 0),
        255,
        MagicWandOptions::Contiguous,
    );
    assert_eq!(
        all_contiguous.mask().iter().filter(|&&m| m == 255).count(),
        24
    );
    let all_global = magic_wand(&surface, Point::new(0, 0), 255, MagicWandOptions::Global);
    assert_eq!(all_global.mask().iter().filter(|&&m| m == 255).count(), 24);
}

#[test]
fn magic_wand_mask_is_binary_and_matches_the_seed_colour() {
    let mut surface = Surface::transparent(4, 3);
    surface.set(Point::new(1, 1), pixel(1, 2, 3, 255));
    surface.set(Point::new(2, 1), pixel(1, 2, 3, 255));
    let selection = magic_wand(&surface, Point::new(1, 1), 0, MagicWandOptions::Global);
    // Exact matches only -> two pixels.
    assert_eq!(selection.mask().iter().filter(|&&m| m == 255).count(), 2);
    for &coverage in selection.mask() {
        assert!(coverage == 0 || coverage == 255, "wand mask is binary");
    }
    assert_eq!(selection.bounds(), Some(Rect::new(1, 1, 2, 1)));
}

#[test]
fn magic_wand_combines_with_the_current_selection_like_the_editor() {
    // Wand covers the left red region (x = 0..2, all rows); the previous
    // selection overlaps it at x = 2 and extends into the right region (x = 3..4).
    let surface = wand_surface();
    let wand = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Contiguous);
    let old = Selection::rectangle(6, 4, Rect::new(2, 2, 3, 2)); // x 2..4, y 2..3

    let intersect = old
        .combined(&wand, SelectionCombineMode::Intersect)
        .expect("same size");
    assert_eq!(intersect.coverage(Point::new(2, 2)), 255, "overlap kept");
    assert_eq!(
        intersect.coverage(Point::new(0, 0)),
        0,
        "wand outside old dropped"
    );
    assert_eq!(
        intersect.coverage(Point::new(4, 2)),
        0,
        "old outside wand dropped"
    );

    let added = old.combined(&wand, SelectionCombineMode::Add).expect("add");
    assert_eq!(added.coverage(Point::new(0, 0)), 255, "wand area added");
    assert_eq!(added.coverage(Point::new(4, 2)), 255, "old area kept");

    let subtracted = old
        .combined(&wand, SelectionCombineMode::Subtract)
        .expect("subtract");
    assert_eq!(
        subtracted.coverage(Point::new(2, 2)),
        0,
        "wand overlap removed"
    );
    assert_eq!(
        subtracted.coverage(Point::new(4, 2)),
        255,
        "rest of old kept"
    );
    assert_eq!(subtracted.coverage(Point::new(0, 0)), 0);

    let xor = old.combined(&wand, SelectionCombineMode::Xor).expect("xor");
    assert_eq!(xor.coverage(Point::new(0, 0)), 255, "wand only");
    assert_eq!(xor.coverage(Point::new(2, 2)), 0, "overlap cancels");
    assert_eq!(xor.coverage(Point::new(4, 2)), 255, "old only");
}

#[test]
fn magic_wand_on_a_layer_selects_by_colour_for_brush_masking() {
    // Integration: wand selection masks a brush stroke on the active layer.
    use vpaint_core::brush::{BrushKind, paint_line};

    let mut doc = Document::new(8, 4);
    doc.active_layer_mut().surface.fill(pixel(10, 10, 10, 255));
    doc.active_layer_mut()
        .surface
        .fill_rect(Rect::new(0, 0, 2, 4), pixel(200, 50, 50, 255));
    let selection = magic_wand(
        &doc.active_layer().surface,
        Point::new(1, 2),
        0,
        MagicWandOptions::Contiguous,
    );
    doc.set_selection(Some(selection));

    let selection = doc.selection().cloned();
    paint_line(
        &mut doc.active_layer_mut().surface,
        selection.as_ref(),
        Rgba8::WHITE,
        &vpaint_core::BrushSettings {
            radius: 1.0,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
            ..vpaint_core::BrushSettings::default()
        },
        BrushKind::Paint,
        Point::new(0, 2),
        Point::new(7, 2),
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 2)),
        Some(Rgba8::WHITE),
        "wand-selected pixels allow painting"
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(4, 2)),
        Some(pixel(10, 10, 10, 255)),
        "non-selected pixels are not painted"
    );
}

//! Cross-crate/headless contract tests for the extended settings persistence
//! and the canvas checkerboard.
//!
//! The settings file (`vpaint-app/src/settings.rs`: `PersistedSettings`,
//! defaults, sanitizing, atomic save, corrupt-file fallback) and the checkerboard
//! helpers (`checker_screen_cell_size`, the 2x2 texture, the settings dialog) live
//! in the bin crate and are covered by `cargo test -p vpaint-app settings` and
//! `cargo test -p vpaint-app checker`. This file pins the headless parts: the
//! documented defaults/ranges, the undo-limit application on `History` and the
//! screen-cell/parity formula of the checkerboard.

use vpaint_core::History;

// Documented settings constants (mirrored because the struct is app-private).
const DEFAULT_UNDO_LIMIT: usize = 64;
const MIN_UNDO_LIMIT: usize = 1;
const MAX_UNDO_LIMIT: usize = 256;
const DEFAULT_CHECKERBOARD: bool = true;
const DEFAULT_CHECKER_SIZE: u32 = 8;
const MIN_CHECKER_SIZE: u32 = 4;
const MAX_CHECKER_SIZE: u32 = 64;

/// Mirror of `app::checker_screen_cell_size`: the stored cell size is clamped to
/// 1..=128 and multiplied by the zoom (0.01..=64), never below 0.5 px so the UV
/// math stays defined.
fn checker_screen_cell_size(checker_size: u32, zoom: f32) -> f32 {
    (checker_size.clamp(1, 128) as f32 * zoom.clamp(0.01, 64.0)).max(0.5)
}

/// Mirror of the 2x2 repeat texture: cell parity `(cell_x + cell_y) % 2` decides
/// light/dark; diagonal neighbours have the same parity.
fn checker_is_light(x: i32, y: i32, cell: f32) -> bool {
    let cell_x = (x as f32 / cell).floor() as i32;
    let cell_y = (y as f32 / cell).floor() as i32;
    (cell_x + cell_y) % 2 == 0
}

// ---------------------------------------------------------------------------
// Undo limit defaults / application
// ---------------------------------------------------------------------------

#[test]
fn undo_limit_defaults_and_ranges_match_the_settings_contract() {
    assert_eq!(DEFAULT_UNDO_LIMIT, 64);
    assert_eq!(MIN_UNDO_LIMIT, 1);
    assert_eq!(MAX_UNDO_LIMIT, 256);
    assert_eq!(MIN_CHECKER_SIZE, 4);
    assert_eq!(MAX_CHECKER_SIZE, 64);
    assert_eq!(u8::from(DEFAULT_CHECKERBOARD), 1);
    assert_eq!(DEFAULT_CHECKER_SIZE, 8);
}

#[test]
fn undo_limit_is_applied_to_the_history() {
    // The editor initializes `History::new(settings.undo_limit.max(1))`.
    let history = History::new(DEFAULT_UNDO_LIMIT);
    assert_eq!(history.limit(), 64);

    // Changing the limit in the settings dialog calls `set_limit` immediately:
    // the newest entries are retained, older ones are trimmed.
    let mut doc = vpaint_core::Document::new(2, 2);
    let mut history = History::new(DEFAULT_UNDO_LIMIT);
    for label in 0..10 {
        history.record_labeled(doc.snapshot(), format!("Schritt {label}"));
        doc.active_layer_mut()
            .surface
            .fill(vpaint_core::Rgba8::BLACK);
    }
    assert_eq!(history.undo_len(), 10);
    history.set_limit(4);
    assert_eq!(history.limit(), 4);
    assert_eq!(history.undo_len(), 4);
    assert_eq!(history.undo_label(), Some("Schritt 9"));
    assert_eq!(
        history.undo_labels().collect::<Vec<_>>(),
        vec!["Schritt 9", "Schritt 8", "Schritt 7", "Schritt 6"]
    );

    // Raising the limit does not resurrect trimmed entries.
    history.set_limit(64);
    assert_eq!(history.limit(), 64);
    assert_eq!(history.undo_len(), 4);

    // UI slider values 1..=256 are all valid History limits.
    for limit in [1usize, 2, 64, 128, 256] {
        let mut history = History::new(limit);
        for step in 0..(limit + 3) {
            history.record_labeled(doc.snapshot(), format!("s{step}"));
        }
        assert_eq!(history.limit(), limit);
        assert_eq!(
            history.undo_len(),
            limit,
            "limit {limit} retains exactly {limit}"
        );
    }
    // The clamp used by the settings dialog.
    for (requested, expected) in [(0usize, 1usize), (1, 1), (256, 256), (999, 256)] {
        assert_eq!(requested.clamp(MIN_UNDO_LIMIT, MAX_UNDO_LIMIT), expected);
    }
}

#[test]
fn reset_settings_values_are_the_documented_defaults() {
    // Reset button restores (DEFAULT_UNDO_LIMIT, DEFAULT_CHECKERBOARD,
    // DEFAULT_CHECKER_SIZE) and applies the limit to the history.
    let (limit, checkerboard, checker_size) = (
        DEFAULT_UNDO_LIMIT,
        DEFAULT_CHECKERBOARD,
        DEFAULT_CHECKER_SIZE,
    );
    assert_eq!(limit, 64);
    assert_eq!(u8::from(checkerboard), 1);
    assert_eq!(checker_size, 8);
    let mut history = History::new(256);
    history.set_limit(limit);
    assert_eq!(history.limit(), 64);
}

// ---------------------------------------------------------------------------
// Checkerboard helpers (headless)
// ---------------------------------------------------------------------------

#[test]
fn checker_screen_cell_size_scales_with_zoom_and_stays_defined() {
    // Default values.
    assert!((checker_screen_cell_size(DEFAULT_CHECKER_SIZE, 1.0) - 8.0).abs() < 1e-6);
    // Scales linearly with zoom.
    for zoom in [0.25f32, 0.5, 1.0, 2.0, 4.0, 8.0] {
        assert!(
            (checker_screen_cell_size(8, zoom) - 8.0 * zoom).abs() < 1e-6,
            "zoom {zoom}"
        );
    }
    // Clamps: size 1..=128, zoom 0.01..=64, minimum 0.5 px.
    assert_eq!(checker_screen_cell_size(0, 1.0), 1.0);
    assert_eq!(checker_screen_cell_size(999, 1.0), 128.0);
    assert!((checker_screen_cell_size(8, 0.01) - 0.5).abs() < 1e-6);
    assert!((checker_screen_cell_size(4, 0.01) - 0.5).abs() < 1e-6);
    assert_eq!(checker_screen_cell_size(1, 0.01), 0.5);
    assert!((checker_screen_cell_size(64, 64.0) - 4096.0).abs() < 1e-3);
    // Monotonic in both parameters.
    let mut previous = 0.0f32;
    for zoom in [0.01f32, 0.1, 0.5, 1.0, 2.0, 64.0] {
        let cell = checker_screen_cell_size(8, zoom);
        assert!(cell >= previous, "cell size must grow with zoom");
        previous = cell;
    }
    let mut previous = 0.0f32;
    for size in [4u32, 8, 16, 32, 64] {
        let cell = checker_screen_cell_size(size, 1.0);
        assert!(cell >= previous, "cell size must be monotonic in size");
        previous = cell;
    }
}

#[test]
fn checkerboard_cells_alternate_diagonally_like_the_2x2_texture() {
    // The canvas repeats a 2x2 light/dark texture; a cell is light when
    // (cell_x + cell_y) is even. Adjacent cells differ, diagonal cells match.
    let cell = 8.0f32;
    for (x, y) in [(0, 0), (8, 0), (0, 8), (8, 8), (16, 8), (24, 24)] {
        let light = checker_is_light(x, y, cell);
        // Horizontal/vertical neighbours flip.
        assert_ne!(light, checker_is_light(x + 8, y, cell));
        assert_ne!(light, checker_is_light(x, y + 8, cell));
        // Diagonal neighbours match.
        assert_eq!(light, checker_is_light(x + 8, y + 8, cell));
    }
    // At the top-left origin the first cell is light (texture starts with light).
    assert!(checker_is_light(0, 0, cell));
    assert!(checker_is_light(7, 7, cell), "pixels within the first cell");
    assert!(!checker_is_light(8, 0, cell), "second cell is dark");
    // The pattern is independent of the cell size for aligned coordinates.
    for cell_size in [4.0f32, 8.0, 16.0, 32.0] {
        assert!(checker_is_light(0, 0, cell_size));
        assert!(!checker_is_light(cell_size as i32, 0, cell_size));
        assert!(checker_is_light(
            cell_size as i32,
            cell_size as i32,
            cell_size
        ));
    }
}

#[test]
fn checkerboard_settings_clamp_is_a_subset_of_the_helper_clamp() {
    // The stored/dialog cell size is 4..=64, while the rendering helper accepts
    // 1..=128 (defensive clamp). Verify the subset relation and that all stored
    // values produce a defined screen cell size.
    for size in MIN_CHECKER_SIZE..=MAX_CHECKER_SIZE {
        assert!((1..=128).contains(&size));
        for zoom in [0.01f32, 0.5, 1.0, 4.0, 64.0] {
            let cell = checker_screen_cell_size(size, zoom);
            assert!(
                cell.is_finite() && cell >= 0.5,
                "size {size} zoom {zoom}: {cell}"
            );
        }
    }
}

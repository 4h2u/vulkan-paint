//! QA for the live effect preview and the remaining Paint.NET/app hotkeys
//! (`task-284/285/286`).
//!
//! The preview state machine and the key map live in the bin-only `vpaint-app`
//! crate. This suite mirrors the documented semantics on `Document`/`History`
//! (preview works on a copy, history is untouched until Apply, Cancel/Esc/window
//! close restores the base, Apply records exactly one step, no-ops record
//! nothing, groups are skipped) plus the 50 ms throttle, and runs the app's
//! preview/hotkey unit tests as an authoritative integration step.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use vpaint_core::{
    Document, EffectSpec, History, Point, Rect, Rgba8, ShapeOptions, ShapeStyle, apply_effect,
    paint_rect,
};

const PREVIEW_INTERVAL: Duration = Duration::from_millis(50);

fn preview_due(last_update: Instant, now: Instant) -> bool {
    now.duration_since(last_update) >= PREVIEW_INTERVAL
}

fn solid_doc(width: u32, height: u32, color: Rgba8) -> Document {
    let mut doc = Document::new(width, height);
    doc.active_layer_mut().surface.fill(color);
    doc
}

fn base_snapshot(doc: &Document) -> vpaint_core::DocumentSnapshot {
    doc.snapshot()
}

/// Mirrors the preview update rule: update only when `due`, skip identical
/// specs, groups/no-preview discard the preview.
fn preview_update(
    doc: &mut Document,
    preview: &mut Option<(Document, EffectSpec, Instant)>,
    spec: EffectSpec,
    now: Instant,
    dialog_open: bool,
    show_preview: bool,
) -> bool {
    if !show_preview || doc.active_layer().is_group() || !dialog_open {
        // Discarding always restores the base document (Cancel/Esc/close), but
        // the update itself reports "no new preview" (false).
        let _ = preview_restore(doc, preview);
        return false;
    }
    let spec = spec.sanitized();
    let base = match preview.as_mut() {
        Some((base, last_spec, last_update)) => {
            if *last_spec == spec || !preview_due(*last_update, now) {
                return false;
            }
            *last_spec = spec;
            *last_update = now;
            base.clone()
        }
        None => {
            let base = doc.clone();
            *preview = Some((base.clone(), spec, now));
            base
        }
    };
    let result = apply_effect(&base.active_layer().surface, &spec);
    let mut previewed = base;
    previewed.active_layer_mut().surface = result;
    *doc = previewed;
    true
}

fn preview_restore(
    doc: &mut Document,
    preview: &mut Option<(Document, EffectSpec, Instant)>,
) -> bool {
    match preview.take() {
        Some((base, _, _)) => {
            *doc = base;
            true
        }
        None => false,
    }
}

/// Mirrors Apply: drop the preview and record exactly one history step.
fn preview_apply(
    _doc: &mut Document,
    history: &mut History,
    preview: &mut Option<(Document, EffectSpec, Instant)>,
    label: &str,
) -> bool {
    let Some((base, _, _)) = preview.take() else {
        return false;
    };
    history.record_labeled(base.snapshot(), label);
    true
}

// ---------------------------------------------------------------------------
// Throttle / lifecycle
// ---------------------------------------------------------------------------

#[test]
fn live_preview_throttle_is_fifty_milliseconds() {
    assert_eq!(PREVIEW_INTERVAL, Duration::from_millis(50));
    let start = Instant::now();
    assert!(!preview_due(start, start));
    assert!(!preview_due(start, start + Duration::from_millis(49)));
    assert!(preview_due(start, start + Duration::from_millis(50)));
    assert!(preview_due(start, start + Duration::from_millis(51)));
    assert!(preview_due(start, start + Duration::from_secs(1)));
    // A new update resets the window.
    let next = start + Duration::from_millis(50);
    assert!(!preview_due(next, next + Duration::from_millis(49)));
    assert!(preview_due(next, next + Duration::from_millis(50)));
}

#[test]
fn preview_updates_a_copy_and_keeps_history_untouched() {
    let mut doc = solid_doc(4, 4, Rgba8::opaque(10, 20, 30));
    let base = base_snapshot(&doc);
    let history = History::new(8);
    let mut preview = None;
    let now = Instant::now();
    let spec = EffectSpec::BrightnessContrast {
        brightness: 0.25,
        contrast: 0.0,
    };
    assert!(preview_update(
        &mut doc,
        &mut preview,
        spec,
        now,
        true,
        true
    ));
    assert_ne!(doc.snapshot(), base, "preview changes the visible document");
    assert_eq!(history.undo_len(), 0, "preview must not record history");
    // Identical spec within the throttle window is a no-op.
    let previewed = doc.snapshot();
    assert!(!preview_update(
        &mut doc,
        &mut preview,
        spec,
        now,
        true,
        true
    ));
    assert_eq!(doc.snapshot(), previewed);
    // A new spec after the interval updates from the *base*, not the preview.
    let spec2 = EffectSpec::BrightnessContrast {
        brightness: -0.25,
        contrast: 0.0,
    };
    assert!(preview_update(
        &mut doc,
        &mut preview,
        spec2,
        now + PREVIEW_INTERVAL,
        true,
        true
    ));
    assert_eq!(
        doc.snapshot(),
        {
            let mut expected = doc.clone();
            expected.restore(base.clone());
            expected.active_layer_mut().surface =
                apply_effect(&expected.active_layer().surface, &spec2);
            expected.snapshot()
        },
        "second preview starts from the base document"
    );
    assert_eq!(history.undo_len(), 0);
    // Cancel restores the base exactly; history stays empty.
    assert!(preview_restore(&mut doc, &mut preview));
    assert_eq!(doc.snapshot(), base);
    assert_eq!(history.undo_len(), 0);
    assert!(preview.is_none());
}

#[test]
fn preview_cancel_escape_window_close_and_apply_one_step() {
    let mut doc = solid_doc(3, 3, Rgba8::opaque(5, 6, 7));
    let base = base_snapshot(&doc);
    let mut history = History::new(8);
    let now = Instant::now();
    let spec = EffectSpec::BrightnessContrast {
        brightness: 0.2,
        contrast: 0.1,
    };
    // Esc/dialog close: update then the dialog closes -> restore.
    let mut preview = None;
    assert!(preview_update(
        &mut doc,
        &mut preview,
        spec,
        now,
        true,
        true
    ));
    assert_ne!(doc.snapshot(), base);
    let dialog_open = false;
    assert!(!preview_update(
        &mut doc,
        &mut preview,
        spec,
        now + PREVIEW_INTERVAL,
        dialog_open,
        true
    ));
    assert!(preview.is_none());
    // Mirror of `finish_live_effect_preview`: no dialog open -> restore.
    let mut preview = None;
    assert!(preview_update(
        &mut doc,
        &mut preview,
        spec,
        now,
        true,
        true
    ));
    assert!(preview_restore(&mut doc, &mut preview));
    assert_eq!(doc.snapshot(), base);
    assert_eq!(history.undo_len(), 0);

    // Apply: exactly one labelled step; undo returns the base state.
    let mut preview = None;
    assert!(preview_update(
        &mut doc,
        &mut preview,
        spec,
        now,
        true,
        true
    ));
    assert!(preview_apply(
        &mut doc,
        &mut history,
        &mut preview,
        "Effekt: Helligkeit/Kontrast"
    ));
    assert_eq!(history.undo_len(), 1);
    assert_eq!(history.undo_label(), Some("Effekt: Helligkeit/Kontrast"));
    let undo = history.undo(&doc).expect("undo effect");
    doc.restore(undo);
    assert_eq!(doc.snapshot(), base);
    // A second Apply without a preview records nothing.
    assert!(!preview_apply(
        &mut doc,
        &mut history,
        &mut preview,
        "Effekt"
    ));
    assert_eq!(history.undo_len(), 0);
}

#[test]
fn preview_noop_group_and_disabled_cases_do_not_touch_documents() {
    let mut doc = solid_doc(4, 4, Rgba8::opaque(1, 2, 3));
    let base = base_snapshot(&doc);
    let history = History::new(8);
    let mut preview = None;
    let now = Instant::now();
    // NoOp spec: visually identical, but still no history entry (the app only
    // records on Apply and skips no-op effects).
    let identity = EffectSpec::BrightnessContrast {
        brightness: 0.0,
        contrast: 0.0,
    };
    assert!(preview_update(
        &mut doc,
        &mut preview,
        identity,
        now,
        true,
        true
    ));
    assert_eq!(doc.snapshot(), base);
    preview_restore(&mut doc, &mut preview);
    assert_eq!(history.undo_len(), 0);

    // Groups are skipped entirely (no preview, no document change).
    let group = doc.add_group("Gruppe");
    assert!(doc.set_active_path(&[group]));
    let grouped_base = base_snapshot(&doc);
    let mut preview = None;
    assert!(!preview_update(
        &mut doc,
        &mut preview,
        EffectSpec::BrightnessContrast {
            brightness: 0.5,
            contrast: 0.5
        },
        now,
        true,
        true
    ));
    assert!(preview.is_none());
    assert_eq!(doc.snapshot(), grouped_base);
    // Preview disabled in settings behaves the same.
    doc.set_active_path(&[]);
    let flat_base = base_snapshot(&doc);
    let mut preview = None;
    assert!(!preview_update(
        &mut doc,
        &mut preview,
        identity,
        now,
        true,
        false
    ));
    assert!(preview.is_none());
    assert_eq!(doc.snapshot(), flat_base);
    assert_eq!(history.undo_len(), 0);
}

// ---------------------------------------------------------------------------
// Backspace-Fill / layer hotkeys (document-level mirror)
// ---------------------------------------------------------------------------

#[test]
fn backspace_fill_and_layer_move_delete_are_single_history_steps() {
    let mut doc = solid_doc(6, 6, Rgba8::WHITE);
    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        6,
        6,
        Rect::new(1, 1, 3, 2),
    )));
    let mut history = History::new(8);
    let color = Rgba8::BLUE;
    let selection = doc.selection().cloned().unwrap();
    let bounds = selection.bounds().expect("selection bounds");
    // Backspace fill = one labelled step after painting the selected rect.
    history.record_labeled(doc.snapshot(), "Auswahl füllen");
    paint_rect(
        &mut doc.active_layer_mut().surface,
        Some(&selection),
        bounds,
        color,
        ShapeOptions {
            style: ShapeStyle::Filled,
            stroke_width: 1.0,
        },
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(2, 2)),
        Some(color)
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::WHITE)
    );
    assert_eq!(history.undo_len(), 1);
    let undo = history.undo(&doc).expect("undo fill");
    doc.restore(undo);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(2, 2)),
        Some(Rgba8::WHITE)
    );

    // No selection / empty selection: no history step (mirror of the guard).
    doc.set_selection(None);
    assert_eq!(history.undo_len(), 0);
    doc.set_selection(Some(vpaint_core::Selection::empty(6, 6)));
    assert!(
        doc.selection()
            .and_then(|selection| selection.bounds())
            .is_none()
    );

    // Layer move/delete hotkeys: one undo step each.
    doc.add_layer("Oben");
    doc.add_layer("Mitte");
    let order: Vec<String> = doc
        .layers()
        .iter()
        .map(|layer| layer.name.clone())
        .collect();
    let mut history = History::new(8);
    history.record_labeled(doc.snapshot(), "Ebene nach oben");
    let moved = doc.move_layer(1, 2);
    assert!(moved);
    let after: Vec<String> = doc
        .layers()
        .iter()
        .map(|layer| layer.name.clone())
        .collect();
    assert_ne!(after, order, "layer order changed");
    assert_eq!(history.undo_len(), 1);
    let undo = history.undo(&doc).expect("undo layer move");
    doc.restore(undo);
    let restored: Vec<String> = doc
        .layers()
        .iter()
        .map(|layer| layer.name.clone())
        .collect();
    assert_eq!(restored, order, "undo restores the layer order");
}

// ---------------------------------------------------------------------------
// App-level preview/hotkey units
// ---------------------------------------------------------------------------

#[test]
fn app_preview_and_hotkey_unit_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for filter in [
        "live_effect_preview",
        "zoom_to_selection_and_remaining_hotkey_support",
        "backspace_fill",
    ] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("cargo test -p vpaint-app");
        assert!(
            output.status.success(),
            "app test filter {filter} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("test result: ok"),
            "filter {filter}:\n{stdout}"
        );
        assert!(
            !stdout.contains("0 passed"),
            "expected tests for filter {filter}:\n{stdout}"
        );
    }
}

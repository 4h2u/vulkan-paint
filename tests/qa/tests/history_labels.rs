//! Cross-crate tests: labelled undo/redo history and the history panel logic.
//!
//! `History::record_labeled` stores a human-readable label with each
//! pre-mutation snapshot; labels move with their snapshots through undo/redo,
//! `undo_labels`/`redo_labels` are newest-first, the limit trims the oldest undo
//! entries (default 64), `clear` empties both stacks and the default label is
//! "Änderung". The panel jumps are headless mirrors of
//! `undo_steps_for_entry`/`redo_steps_for_entry` (entry `i` = `i + 1` steps).

use vpaint_core::{DEFAULT_HISTORY_LABEL, Document, History, Rgba8};

fn doc_with_color(color: Rgba8) -> Document {
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(color);
    doc
}

fn labels<'a>(iterator: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    iterator.collect()
}

/// Headless mirror of the panel helpers: the entry at `index` (newest first)
/// needs `index + 1` steps.
fn undo_steps_for_entry(index: usize) -> usize {
    index + 1
}

fn redo_steps_for_entry(index: usize) -> usize {
    index + 1
}

/// Perform `steps` undos, restoring each snapshot into the document.
fn jump_undo(doc: &mut Document, history: &mut History, steps: usize) -> usize {
    let mut done = 0;
    for _ in 0..steps {
        match history.undo(doc) {
            Some(snapshot) => {
                doc.restore(snapshot);
                done += 1;
            }
            None => break,
        }
    }
    done
}

fn jump_redo(doc: &mut Document, history: &mut History, steps: usize) -> usize {
    let mut done = 0;
    for _ in 0..steps {
        match history.redo(doc) {
            Some(snapshot) => {
                doc.restore(snapshot);
                done += 1;
            }
            None => break,
        }
    }
    done
}

// ---------------------------------------------------------------------------
// Labels / ordering
// ---------------------------------------------------------------------------

#[test]
fn record_stores_default_and_custom_labels() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(16);
    history.record(doc.snapshot());
    assert_eq!(history.undo_label(), Some(DEFAULT_HISTORY_LABEL));
    assert_eq!(DEFAULT_HISTORY_LABEL, "Änderung");

    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    history.record_labeled(doc.snapshot(), "Pinselstrich");
    assert_eq!(history.undo_label(), Some("Pinselstrich"));
    assert_eq!(
        labels(history.undo_labels()),
        vec!["Pinselstrich", DEFAULT_HISTORY_LABEL],
        "undo labels are newest first"
    );
    assert!(labels(history.redo_labels()).is_empty());
}

#[test]
fn labels_move_between_the_stacks_with_their_snapshots() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(16);
    for (color, label) in [
        (Rgba8::BLACK, "Schritt A"),
        (Rgba8::opaque(10, 20, 30), "Schritt B"),
        (Rgba8::opaque(200, 100, 50), "Schritt C"),
    ] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(color);
    }
    assert_eq!(
        labels(history.undo_labels()),
        vec!["Schritt C", "Schritt B", "Schritt A"]
    );
    assert_eq!(history.undo_label(), Some("Schritt C"));

    // Undo C: the label moves with the snapshot onto the redo stack.
    let snapshot = history.undo(&doc).expect("undo C");
    doc.restore(snapshot);
    assert_eq!(history.undo_label(), Some("Schritt B"));
    assert_eq!(history.redo_label(), Some("Schritt C"));
    assert_eq!(
        labels(history.undo_labels()),
        vec!["Schritt B", "Schritt A"]
    );
    assert_eq!(labels(history.redo_labels()), vec!["Schritt C"]);

    // Undo all: redo labels are newest-first as well.
    let snapshot = history.undo(&doc).expect("undo B");
    doc.restore(snapshot);
    let snapshot = history.undo(&doc).expect("undo A");
    doc.restore(snapshot);
    assert!(labels(history.undo_labels()).is_empty());
    assert_eq!(
        labels(history.redo_labels()),
        vec!["Schritt A", "Schritt B", "Schritt C"]
    );
    assert_eq!(history.redo_label(), Some("Schritt A"));

    // Redo A: label returns to the undo stack.
    let snapshot = history.redo(&doc).expect("redo A");
    doc.restore(snapshot);
    assert_eq!(history.undo_label(), Some("Schritt A"));
    assert_eq!(
        labels(history.redo_labels()),
        vec!["Schritt B", "Schritt C"]
    );
}

#[test]
fn labels_stay_correct_across_a_mixed_undo_redo_sequence() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(16);
    for (color, label) in [
        (Rgba8::BLACK, "eins"),
        (Rgba8::RED, "zwei"),
        (Rgba8::BLUE, "drei"),
        (Rgba8::opaque(7, 8, 9), "vier"),
    ] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(color);
    }
    let mut snapshot = history.undo(&doc).expect("undo vier");
    doc.restore(snapshot);
    snapshot = history.undo(&doc).expect("undo drei");
    doc.restore(snapshot);
    snapshot = history.redo(&doc).expect("redo drei");
    doc.restore(snapshot);
    assert_eq!(labels(history.undo_labels()), vec!["drei", "zwei", "eins"]);
    assert_eq!(labels(history.redo_labels()), vec!["vier"]);
    // Recorded snapshots are pre-mutation states: redoing 'drei' restores the
    // state right after 'drei' was applied (blue).
    assert_eq!(
        doc.active_layer()
            .surface
            .get(vpaint_core::Point::new(0, 0)),
        Some(Rgba8::BLUE),
        "redo of 'drei' restores the state after 'drei'"
    );
}

// ---------------------------------------------------------------------------
// Limit / trim / clear / default
// ---------------------------------------------------------------------------

#[test]
fn limit_trims_the_oldest_undo_labels() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(3);
    for label in ["eins", "zwei", "drei", "vier", "fünf"] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    }
    assert_eq!(history.limit(), 3);
    assert_eq!(history.undo_len(), 3);
    assert_eq!(labels(history.undo_labels()), vec!["fünf", "vier", "drei"]);
    // The trimmed entries cannot be undone.
    assert_eq!(jump_undo(&mut doc, &mut history, 10), 3);
    assert!(!history.can_undo());
    assert_eq!(labels(history.redo_labels()), vec!["drei", "vier", "fünf"]);
}

#[test]
fn limit_is_at_least_one_and_default_is_64() {
    let mut history = History::new(0);
    assert_eq!(history.limit(), 1);
    assert_eq!(History::default().limit(), 64);

    let mut doc = doc_with_color(Rgba8::WHITE);
    for label in ["a", "b", "c"] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    }
    assert_eq!(labels(history.undo_labels()), vec!["c"]);
}

#[test]
fn set_limit_trims_immediately_and_keeps_at_least_one() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(10);
    for label in ["a", "b", "c", "d", "e"] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    }
    history.set_limit(2);
    assert_eq!(history.limit(), 2);
    assert_eq!(labels(history.undo_labels()), vec!["e", "d"]);
    history.set_limit(0);
    assert_eq!(history.limit(), 1);
    assert_eq!(labels(history.undo_labels()), vec!["e"]);
}

#[test]
fn clear_empties_both_stacks_but_keeps_the_limit() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(7);
    history.record_labeled(doc.snapshot(), "eins");
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    history.record_labeled(doc.snapshot(), "zwei");
    let snapshot = history.undo(&doc).expect("undo");
    doc.restore(snapshot);
    assert!(history.can_undo() && history.can_redo());

    history.clear();
    assert!(!history.can_undo());
    assert!(!history.can_redo());
    assert_eq!(history.limit(), 7, "clear keeps the configured limit");
    assert_eq!(history.undo_label(), None);
    assert_eq!(history.redo_label(), None);
    assert!(labels(history.undo_labels()).is_empty());
    assert!(labels(history.redo_labels()).is_empty());
    assert_eq!(history.undo_len(), 0);
    assert_eq!(history.redo_len(), 0);
}

#[test]
fn new_record_after_undo_clears_the_redo_labels() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(8);
    history.record_labeled(doc.snapshot(), "eins");
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    history.record_labeled(doc.snapshot(), "zwei");
    let snapshot = history.undo(&doc).expect("undo zwei");
    doc.restore(snapshot);
    assert_eq!(labels(history.redo_labels()), vec!["zwei"]);

    // A new edit invalidates the redo branch (and its labels).
    history.record_labeled(doc.snapshot(), "drei");
    assert!(labels(history.redo_labels()).is_empty());
    assert_eq!(labels(history.undo_labels()), vec!["drei", "eins"]);
}

// ---------------------------------------------------------------------------
// Headless panel jump logic
// ---------------------------------------------------------------------------

#[test]
fn panel_jump_steps_match_the_entry_index() {
    for index in 0..8 {
        assert_eq!(undo_steps_for_entry(index), index + 1);
        assert_eq!(redo_steps_for_entry(index), index + 1);
    }
}

#[test]
fn jump_undo_and_redo_apply_the_documented_number_of_steps() {
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(16);
    for (color, label) in [
        (Rgba8::BLACK, "A"),
        (Rgba8::RED, "B"),
        (Rgba8::BLUE, "C"),
        (Rgba8::opaque(3, 4, 5), "D"),
    ] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(color);
    }
    // Clicking the second-newest undo entry needs 2 steps.
    let steps = undo_steps_for_entry(1);
    assert_eq!(steps, 2);
    assert_eq!(jump_undo(&mut doc, &mut history, steps), 2);
    assert_eq!(labels(history.undo_labels()), vec!["B", "A"]);
    assert_eq!(labels(history.redo_labels()), vec!["C", "D"]);
    // Clicking the newest redo entry (index 0) needs exactly 1 step.
    assert_eq!(
        jump_redo(&mut doc, &mut history, redo_steps_for_entry(0)),
        1
    );
    assert_eq!(labels(history.redo_labels()), vec!["D"]);
    assert_eq!(labels(history.undo_labels()), vec!["C", "B", "A"]);
    // Jumping beyond the available steps stops at the end without panicking.
    assert_eq!(jump_undo(&mut doc, &mut history, 99), 3);
    assert!(!history.can_undo());
    assert_eq!(labels(history.redo_labels()), vec!["A", "B", "C", "D"]);
}

#[test]
fn empty_history_has_no_labels_and_no_jumps() {
    let doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(8);
    assert_eq!(history.undo_label(), None);
    assert_eq!(history.redo_label(), None);
    assert!(labels(history.undo_labels()).is_empty());
    assert!(labels(history.redo_labels()).is_empty());
    let mut doc = doc;
    assert_eq!(jump_undo(&mut doc, &mut history, 1), 0);
    assert_eq!(jump_redo(&mut doc, &mut history, 1), 0);
    assert_eq!(
        doc.active_layer()
            .surface
            .get(vpaint_core::Point::new(0, 0)),
        Some(Rgba8::WHITE)
    );
}

#[test]
fn undo_and_redo_labels_are_utf8_safe_and_verbatim() {
    // Labels are stored verbatim (no trimming/escaping) and support non-ASCII.
    let mut doc = doc_with_color(Rgba8::WHITE);
    let mut history = History::new(4);
    for label in ["Effekt: Ölfarbe", " Ebene: Sichtbarkeit ", "äöü🧪"] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    }
    assert_eq!(
        labels(history.undo_labels()),
        vec!["äöü🧪", " Ebene: Sichtbarkeit ", "Effekt: Ölfarbe"]
    );
}

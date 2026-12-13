//! QA for multi-step history navigation (history-panel clicks), `task-267/268`.
//!
//! The click handler/status text lives in the bin-only `vpaint-app` crate, so
//! this suite mirrors the documented behaviour headlessly on the core `History`
//! and additionally runs the app's `jump_history` unit tests as an integration
//! step:
//!
//! * clicking entry `index` (newest first) performs `index + 1` undo/redo steps;
//! * every step restores its snapshot into the document (labels move along);
//! * a jump never creates a new history entry (undo + redo counts are conserved)
//!   and a new `record` afterwards clears the redo stack;
//! * `steps == 0` / an empty stack is a no-op;
//! * jumping works transparently over compressed entries.

use std::process::Command;

use vpaint_core::{Document, History, Point, Rgba8};

fn labels<'a>(iterator: impl Iterator<Item = &'a str>) -> Vec<String> {
    iterator.map(str::to_owned).collect()
}

/// Headless mirror of `undo_steps_for_entry`: newest entry first (`i + 1` steps).
fn undo_steps_for_entry(index: usize) -> usize {
    index + 1
}

/// Headless mirror of `redo_steps_for_entry`.
fn redo_steps_for_entry(index: usize) -> usize {
    index + 1
}

/// Perform up to `steps` undos, restoring each returned snapshot.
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

fn pixel(doc: &Document) -> Rgba8 {
    doc.active_layer()
        .surface
        .get(Point::new(0, 0))
        .expect("document has pixels")
}

/// Five states with labelled records: records store the state *before* each
/// mutation, so after the loop the undo stack is [C, B, A] (newest first) and
/// the document shows `states[4]`.
fn setup_document() -> (Document, History, Vec<Rgba8>) {
    let states = vec![
        Rgba8::opaque(10, 0, 0),
        Rgba8::opaque(20, 0, 0),
        Rgba8::opaque(30, 0, 0),
        Rgba8::opaque(40, 0, 0),
        Rgba8::opaque(50, 0, 0),
    ];
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(states[0]);
    let mut history = History::new(16);
    for (color, label) in [
        (states[1], "eins"),
        (states[2], "zwei"),
        (states[3], "drei"),
        (states[4], "vier"),
    ] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(color);
    }
    (doc, history, states)
}

#[test]
fn click_mapping_and_multi_step_undo_jumps_to_the_recorded_state() {
    let (mut doc, mut history, states) = setup_document();
    assert_eq!(pixel(&doc), states[4]);
    assert_eq!(
        labels(history.undo_labels()),
        ["vier", "drei", "zwei", "eins"]
    );
    // Clicking the second-newest undo entry performs i+1 = 2 steps.
    let steps = undo_steps_for_entry(1);
    assert_eq!(steps, 2);
    assert_eq!(jump_undo(&mut doc, &mut history, steps), 2);
    // Restore: two undos lead back to the state before "zwei" (states[2]).
    assert_eq!(pixel(&doc), states[2]);
    assert_eq!(labels(history.undo_labels()), ["zwei", "eins"]);
    assert_eq!(labels(history.redo_labels()), ["drei", "vier"]);
    assert_eq!(history.undo_label(), Some("zwei"));
    assert_eq!(history.redo_label(), Some("drei"));
    // No new entry was created by the jump: the stack sizes are conserved.
    assert_eq!(history.undo_len() + history.redo_len(), 4);
    // Clicking the newest undo entry (index 0) performs one more step.
    assert_eq!(
        jump_undo(&mut doc, &mut history, undo_steps_for_entry(0)),
        1
    );
    assert_eq!(pixel(&doc), states[1]);
    assert_eq!(labels(history.undo_labels()), ["eins"]);
    assert_eq!(labels(history.redo_labels()), ["zwei", "drei", "vier"]);
}

#[test]
fn multi_step_redo_returns_to_the_clicked_state_and_new_record_clears_redo() {
    let (mut doc, mut history, states) = setup_document();
    // Undo all the way back to state 0.
    assert_eq!(jump_undo(&mut doc, &mut history, 4), 4);
    assert_eq!(pixel(&doc), states[0]);
    assert!(!history.can_undo());
    assert_eq!(history.redo_len(), 4);
    // Clicking the second-newest redo entry (index 1) performs 2 redo steps.
    assert_eq!(
        jump_redo(&mut doc, &mut history, redo_steps_for_entry(1)),
        2
    );
    assert_eq!(pixel(&doc), states[2]);
    assert_eq!(labels(history.redo_labels()), ["drei", "vier"]);
    assert_eq!(labels(history.undo_labels()), ["zwei", "eins"]);
    assert_eq!(history.redo_label(), Some("drei"));
    // Redo to the newest recorded state.
    assert_eq!(
        jump_redo(&mut doc, &mut history, redo_steps_for_entry(0)),
        1
    );
    assert_eq!(pixel(&doc), states[3]);
    assert_eq!(labels(history.redo_labels()), ["vier"]);
    // A jump never adds an entry; a real mutation/record clears the redo stack.
    assert_eq!(history.undo_len() + history.redo_len(), 4);
    history.record_labeled(doc.snapshot(), "fünf");
    doc.active_layer_mut().surface.fill(states[4]);
    assert_eq!(history.redo_len(), 0);
    assert_eq!(
        labels(history.undo_labels()),
        ["fünf", "drei", "zwei", "eins"]
    );
}

#[test]
fn zero_steps_empty_history_and_overshoot_are_noops() {
    let (mut doc, mut history, states) = setup_document();
    let before_doc = doc.snapshot();
    let before_undo = labels(history.undo_labels());
    let before_redo = labels(history.redo_labels());
    // steps == 0: no-op (mirrors the app's early return).
    assert_eq!(jump_undo(&mut doc, &mut history, 0), 0);
    assert_eq!(jump_redo(&mut doc, &mut history, 0), 0);
    assert_eq!(&doc.snapshot(), &before_doc);
    assert_eq!(labels(history.undo_labels()), before_undo);
    assert_eq!(labels(history.redo_labels()), before_redo);
    // Overshoot: performed stops at the available entries (no panic).
    assert_eq!(jump_undo(&mut doc, &mut history, 99), 4);
    assert_eq!(pixel(&doc), states[0]);
    assert_eq!(jump_undo(&mut doc, &mut history, 5), 0);
    assert_eq!(jump_redo(&mut doc, &mut history, 99), 4);
    assert_eq!(pixel(&doc), states[4]);
    // Empty history is a no-op too.
    let mut empty_doc = Document::new(1, 1);
    let mut empty = History::new(4);
    assert_eq!(jump_undo(&mut empty_doc, &mut empty, 3), 0);
    assert_eq!(jump_redo(&mut empty_doc, &mut empty, 3), 0);
    assert_eq!(empty.undo_len(), 0);
    assert_eq!(empty.redo_len(), 0);
}

#[test]
fn jumps_work_transparently_over_compressed_entries() {
    let (doc, mut history, states) = setup_document();
    assert_eq!(history.compressed_count(), 0);
    // A limit with plenty of room compresses the entries without evicting.
    history.set_memory_limit(500);
    assert!(history.compressed_count() >= 1);
    let compressed = history.compressed_count();
    let mut doc = doc;
    // Clicking the oldest undo entry jumps over every compressed entry.
    let steps = undo_steps_for_entry(labels(history.undo_labels()).len() - 1);
    let performed = jump_undo(&mut doc, &mut history, steps);
    assert_eq!(performed, steps);
    assert_eq!(pixel(&doc), states[0]);
    assert!(history.compressed_count() <= compressed);
    assert_eq!(history.undo_len() + history.redo_len(), 4);
    // The redo way back is transparent as well.
    assert_eq!(jump_redo(&mut doc, &mut history, steps), steps);
    assert_eq!(pixel(&doc), states[4]);
    assert_eq!(history.undo_len() + history.redo_len(), 4);
    // Labels survived the compressed round-trip.
    assert_eq!(
        labels(history.undo_labels()),
        ["vier", "drei", "zwei", "eins"]
    );
}

#[test]
fn app_jump_history_ui_tests_pass() {
    let output = Command::new("cargo")
        .args([
            "test",
            "-p",
            "vpaint-app",
            "--target-dir",
            "target",
            "jump_history",
        ])
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(".."),
        )
        .output()
        .expect("cargo test -p vpaint-app jump_history");
    assert!(
        output.status.success(),
        "app jump_history tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("test result: ok"),
        "expected green tests:\n{stdout}"
    );
    assert!(
        !stdout.contains("0 passed"),
        "expected the app jump tests to run:\n{stdout}"
    );
}

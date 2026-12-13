//! Cross-crate tests: undo/redo history around the document snapshot model.

mod common;

use vpaint_core::{Document, History, Point, Rect, Rgba8, Selection};

fn fill(doc: &mut Document, color: Rgba8) {
    doc.active_layer_mut().surface.fill(color);
}

#[test]
fn undo_redo_walks_the_edit_chain_both_ways() {
    let mut doc = Document::new(2, 2);
    let mut history = History::new(8);

    // Edit 1: white -> black.
    history.record(doc.snapshot());
    fill(&mut doc, Rgba8::BLACK);
    // Edit 2: black -> red.
    history.record(doc.snapshot());
    fill(&mut doc, Rgba8::opaque(255, 0, 0));

    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::opaque(255, 0, 0))
    );

    let snapshot = history.undo(&doc).expect("undo edit 2");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::BLACK)
    );

    let snapshot = history.undo(&doc).expect("undo edit 1");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::WHITE)
    );
    assert!(!history.can_undo());
    assert!(history.can_redo());
    assert!(history.undo(&doc).is_none());

    let snapshot = history.redo(&doc).expect("redo edit 1");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::BLACK)
    );

    let snapshot = history.redo(&doc).expect("redo edit 2");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::opaque(255, 0, 0))
    );
    assert!(!history.can_redo());
    assert!(history.redo(&doc).is_none());
}

#[test]
fn recording_a_new_edit_drops_the_redo_stack() {
    let mut doc = Document::new(2, 2);
    let mut history = History::new(8);

    history.record(doc.snapshot());
    fill(&mut doc, Rgba8::BLACK);
    let snapshot = history.undo(&doc).expect("undo");
    doc.restore(snapshot);
    assert!(history.can_redo());

    // A new edit after undo invalidates the redo branch.
    history.record(doc.snapshot());
    fill(&mut doc, Rgba8::opaque(0, 255, 0));
    assert!(!history.can_redo());

    let snapshot = history.undo(&doc).expect("undo after new edit");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::WHITE),
        "the recorded state must be the state before the new edit"
    );
}

#[test]
fn history_limit_evicts_the_oldest_entries() {
    let doc = Document::new(1, 1);
    let mut history = History::new(2);
    for _ in 0..3 {
        history.record(doc.snapshot());
    }
    assert_eq!(history.undo_len(), 2, "limit must cap the undo stack");

    assert!(history.undo(&doc).is_some());
    assert!(history.undo(&doc).is_some());
    assert!(history.undo(&doc).is_none());
    assert!(!history.can_undo());
}

#[test]
fn history_limit_is_never_zero() {
    let doc = Document::new(1, 1);
    let mut history = History::new(0);
    history.record(doc.snapshot());
    history.record(doc.snapshot());
    assert_eq!(history.undo_len(), 1);
    assert!(history.undo(&doc).is_some());
    assert!(history.undo(&doc).is_none());
}

#[test]
fn default_history_keeps_sixty_four_snapshots() {
    let doc = Document::new(1, 1);
    let mut history = History::default();
    for _ in 0..100 {
        history.record(doc.snapshot());
    }
    assert_eq!(history.undo_len(), 64);
}

#[test]
fn undo_restores_canvas_size() {
    let mut doc = Document::new(4, 4);
    let mut history = History::new(8);
    history.record(doc.snapshot());
    doc.resize_canvas(7, 5, Point::ZERO);
    assert_eq!((doc.width(), doc.height()), (7, 5));

    let snapshot = history.undo(&doc).expect("undo resize");
    doc.restore(snapshot);
    assert_eq!((doc.width(), doc.height()), (4, 4));

    let snapshot = history.redo(&doc).expect("redo resize");
    doc.restore(snapshot);
    assert_eq!((doc.width(), doc.height()), (7, 5));
}

#[test]
fn undo_restores_selection_state() {
    let mut doc = Document::new(6, 6);
    let mut history = History::new(8);
    history.record(doc.snapshot());

    let selection = Selection::rectangle(6, 6, Rect::new(1, 1, 2, 3));
    doc.set_selection(Some(selection.clone()));
    let snapshot = history.undo(&doc).expect("undo selection");
    doc.restore(snapshot);
    assert!(
        doc.selection().is_none(),
        "undo must restore the empty selection from before the edit"
    );

    let snapshot = history.redo(&doc).expect("redo selection");
    doc.restore(snapshot);
    assert_eq!(doc.selection(), Some(&selection));
}

#[test]
fn clear_forgets_both_stacks() {
    let mut doc = Document::new(1, 1);
    let mut history = History::new(8);
    history.record(doc.snapshot());
    fill(&mut doc, Rgba8::BLACK);
    let snapshot = history.undo(&doc).unwrap();
    doc.restore(snapshot);
    assert!(history.can_undo() || history.can_redo());

    history.clear();
    assert!(!history.can_undo());
    assert!(!history.can_redo());
    assert_eq!(history.undo_len(), 0);
}

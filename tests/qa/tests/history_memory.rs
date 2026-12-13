//! Cross-crate QA for the history memory limit (`task-205`).
//!
//! `snapshot_bytes` is a deterministic estimate:
//! `128 + name.len() + 8*active_path.len() + Σ layer(128 + name.len() +
//! surface.as_bytes().len() + children recursively) + selection(64 + w*h)`.
//! A `History` byte limit (`set_memory_limit`, `0` = unlimited) evicts the
//! oldest **undo** entries until both the count limit and the byte limit hold,
//! always keeping at least one entry; redo entries count in `memory_usage` but
//! are only dropped by a new `record` (which clears redo as usual). Labels,
//! undo and redo semantics stay unchanged.

mod common;

use vpaint_core::{
    Document, DocumentSnapshot, History, LAYER_OVERHEAD_BYTES, Layer, Point, Rect, Rgba8,
    SELECTION_OVERHEAD_BYTES, SNAPSHOT_OVERHEAD_BYTES, Selection, snapshot_bytes,
};

/// Independent implementation of the documented snapshot-size formula.
fn reference_layer_bytes(layer: &Layer) -> u64 {
    LAYER_OVERHEAD_BYTES
        + layer.name.len() as u64
        + layer.surface.as_bytes().len() as u64
        + layer
            .children()
            .iter()
            .map(reference_layer_bytes)
            .sum::<u64>()
}

fn reference_snapshot_bytes(snapshot: &DocumentSnapshot) -> u64 {
    let layers: u64 = snapshot.layers.iter().map(reference_layer_bytes).sum();
    let selection = snapshot.selection.as_ref().map_or(0, |mask| {
        SELECTION_OVERHEAD_BYTES + u64::from(mask.width()) * u64::from(mask.height())
    });
    SNAPSHOT_OVERHEAD_BYTES
        + snapshot.name.len() as u64
        + 8 * snapshot.active_path.len() as u64
        + layers
        + selection
}

fn labels(history: &History) -> Vec<String> {
    history.undo_labels().map(str::to_owned).collect()
}

fn redo_labels(history: &History) -> Vec<String> {
    history.redo_labels().map(str::to_owned).collect()
}

fn pixel_document(width: u32, height: u32) -> Document {
    let mut doc = Document::new(width, height);
    doc.active_layer_mut().surface.fill(Rgba8::opaque(1, 2, 3));
    doc
}

// ---------------------------------------------------------------------------
// Snapshot size formula
// ---------------------------------------------------------------------------

#[test]
fn snapshot_bytes_matches_the_documented_reference_values() {
    assert_eq!(SNAPSHOT_OVERHEAD_BYTES, 128);
    assert_eq!(LAYER_OVERHEAD_BYTES, 128);
    assert_eq!(SELECTION_OVERHEAD_BYTES, 64);
    // `Document::new(1,1)`: 128 + 8 ("Untitled") + 8 (path [0]) +
    // 128 + 10 ("Background") + 4 bytes pixel = 286.
    assert_eq!(snapshot_bytes(&Document::new(1, 1).snapshot()), 286);
    // 4x4 pixel surface: +48 bytes over the 1x1 document.
    assert_eq!(snapshot_bytes(&Document::new(4, 4).snapshot()), 346);
    // The QA reference formula agrees for both documents.
    for doc in [Document::new(1, 1), Document::new(4, 4)] {
        assert_eq!(
            snapshot_bytes(&doc.snapshot()),
            reference_snapshot_bytes(&doc.snapshot())
        );
    }
}

#[test]
fn snapshot_bytes_counts_layers_names_selection_and_active_path() {
    let mut doc = pixel_document(4, 4);
    assert_eq!(snapshot_bytes(&doc.snapshot()), 346);

    // Renaming the document by 5 bytes grows the estimate by exactly 5.
    let before = snapshot_bytes(&doc.snapshot());
    doc.name = "ABCDEFGHIJKL".to_owned(); // 12 bytes vs. "Untitled" (8)
    assert_eq!(snapshot_bytes(&doc.snapshot()), before + 4);

    // Adding a named layer: 128 + name length + surface bytes.
    let mut doc = pixel_document(4, 4);
    let added = doc.add_layer("Ebene X");
    doc.layers_mut()[added].surface.fill(Rgba8::opaque(9, 9, 9));
    let expected = 346 + LAYER_OVERHEAD_BYTES + "Ebene X".len() as u64 + 4 * 4 * 4;
    assert_eq!(snapshot_bytes(&doc.snapshot()), expected);

    // A selection adds 64 + width*height (full-canvas mask bytes).
    let before = snapshot_bytes(&doc.snapshot());
    doc.set_selection(Some(Selection::rectangle(4, 4, Rect::new(1, 1, 2, 2))));
    assert_eq!(
        snapshot_bytes(&doc.snapshot()),
        before + SELECTION_OVERHEAD_BYTES + 4 * 4
    );

    // Groups count recursively: a child layer adds its layer bytes.
    let mut grouped = pixel_document(3, 2);
    let group = grouped.add_group("Gruppe");
    assert!(grouped.add_layer_to_group(group, "Kind").is_some());
    grouped.layers_mut()[group].children_mut()[0]
        .surface
        .fill(Rgba8::BLACK);
    let expected = reference_snapshot_bytes(&grouped.snapshot());
    assert_eq!(snapshot_bytes(&grouped.snapshot()), expected);
    // The active path contributes 8 bytes per entry: [group, child] != [group].
    assert!(grouped.set_active_path(&[group]));
    let with_child = grouped.snapshot();
    assert!(grouped.set_active_path(&[group, 0]));
    let child_path = grouped.snapshot();
    assert_eq!(with_child.active_path.len(), 1);
    assert_eq!(child_path.active_path.len(), 2);
    assert_eq!(snapshot_bytes(&child_path), snapshot_bytes(&with_child) + 8);
    // Everything still matches the independent formula.
    assert_eq!(
        snapshot_bytes(&child_path),
        reference_snapshot_bytes(&child_path)
    );
}

// ---------------------------------------------------------------------------
// History usage / limits
// ---------------------------------------------------------------------------

#[test]
fn history_memory_usage_sums_snapshots_and_defaults_to_unlimited() {
    let mut history = History::new(8);
    assert_eq!(history.memory_usage(), 0);
    assert_eq!(history.snapshot_bytes(), 0);
    assert_eq!(history.memory_limit(), 0, "default is unlimited");

    let doc = Document::new(1, 1);
    history.record(doc.snapshot());
    assert_eq!(history.memory_usage(), 286);
    history.record(doc.snapshot());
    assert_eq!(history.memory_usage(), 572);
    assert_eq!(history.snapshot_bytes(), history.memory_usage());

    // `memory_usage` equals the sum of the individual snapshot estimates.
    let mut doc = pixel_document(4, 4);
    let mut history = History::new(8);
    history.record(doc.snapshot());
    doc.active_layer_mut().surface.fill(Rgba8::opaque(5, 5, 5));
    doc.set_selection(Some(Selection::rectangle(4, 4, Rect::new(0, 0, 2, 2))));
    history.record(doc.snapshot());
    let expected = 346 + 346 + SELECTION_OVERHEAD_BYTES + 16;
    assert_eq!(history.memory_usage(), expected);

    // Empty history after clear/set.
    history.clear();
    assert_eq!(history.memory_usage(), 0);
    assert_eq!(history.undo_len(), 0);
}

#[test]
fn byte_limit_evicts_oldest_undo_entries_and_keeps_the_newest() {
    let doc = Document::new(1, 1); // every snapshot is 286 bytes
    let mut history = History::new(10);
    history.set_memory_limit(600);
    history.record_labeled(doc.snapshot(), "A");
    history.record_labeled(doc.snapshot(), "B");
    history.record_labeled(doc.snapshot(), "C");
    // 3 x 286 = 858 > 600 -> the two newest remain (572 <= 600).
    assert_eq!(history.undo_len(), 2);
    assert_eq!(labels(&history), ["C", "B"]);
    assert!(
        history.memory_usage() <= 600,
        "usage {}",
        history.memory_usage()
    );
    assert_eq!(history.memory_usage(), 572);
    assert_eq!(history.memory_limit(), 600);

    // Undo still works on the retained entries (labels unchanged).
    history.undo(&doc).expect("undo C");
    assert_eq!(history.undo_label(), Some("B"));
    assert_eq!(history.redo_label(), Some("C"));
    history.redo(&doc).expect("redo C");
    assert_eq!(history.undo_label(), Some("C"));

    // A limit of 1 byte keeps exactly one entry, even though it exceeds the limit.
    let mut history = History::new(10);
    history.set_memory_limit(1);
    for label in ["A", "B", "C"] {
        history.record_labeled(doc.snapshot(), label);
    }
    assert_eq!(history.undo_len(), 1, "at least the newest entry survives");
    assert_eq!(labels(&history), ["C"]);
    assert!(history.memory_usage() > 1);
    history.undo(&doc).expect("the newest entry stays undoable");
}

#[test]
fn set_memory_limit_trims_immediately_and_raising_it_restores_nothing() {
    let doc = Document::new(1, 1);
    let mut history = History::new(10);
    for label in ["A", "B", "C"] {
        history.record_labeled(doc.snapshot(), label);
    }
    assert_eq!(history.undo_len(), 3);
    history.set_memory_limit(600);
    assert_eq!(history.undo_len(), 2, "trim happens immediately");
    assert_eq!(labels(&history), ["C", "B"]);

    // Raising the limit cannot bring evicted entries back.
    history.set_memory_limit(10_000);
    assert_eq!(history.undo_len(), 2);
    assert_eq!(history.memory_limit(), 10_000);
    // 0 means unlimited again; new records are kept up to the count limit.
    history.set_memory_limit(0);
    for _ in 0..5 {
        history.record(doc.snapshot());
    }
    assert_eq!(history.undo_len(), 7);
    assert_eq!(history.memory_usage(), 7 * 286);
}

#[test]
fn count_and_byte_limits_are_independent_and_combined() {
    let doc = Document::new(1, 1);
    // Count limit alone (no byte limit).
    let mut history = History::new(2);
    for label in ["A", "B", "C"] {
        history.record_labeled(doc.snapshot(), label);
    }
    assert_eq!(history.undo_len(), 2);
    assert_eq!(labels(&history), ["C", "B"]);
    // Byte limit alone, generous count limit.
    let mut history = History::new(10);
    history.set_memory_limit(572);
    for label in ["A", "B", "C"] {
        history.record_labeled(doc.snapshot(), label);
    }
    assert_eq!(history.undo_len(), 2);
    // Both limits: the stricter one wins.
    let mut history = History::new(3);
    history.set_memory_limit(286 * 2);
    for label in ["A", "B", "C", "D"] {
        history.record_labeled(doc.snapshot(), label);
    }
    assert_eq!(history.undo_len(), 2);
    assert_eq!(labels(&history), ["D", "C"]);
    // set_limit also trims immediately and never allows zero entries.
    history.set_limit(1);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(labels(&history), ["D"]);
    history.set_limit(0);
    assert_eq!(history.limit(), 1, "set_limit clamps to at least 1");
}

#[test]
fn redo_entries_count_towards_usage_but_are_only_dropped_by_new_records() {
    let doc = Document::new(1, 1);
    let mut history = History::new(10);
    history.set_memory_limit(600);
    for label in ["A", "B", "C"] {
        history.record_labeled(doc.snapshot(), label);
    }
    assert_eq!(history.undo_len(), 2); // A was evicted by the byte limit
    history.undo(&doc).expect("undo C");
    history.undo(&doc).expect("undo B");
    assert_eq!(history.redo_len(), 2);
    // Redo entries are part of memory_usage.
    assert_eq!(history.memory_usage(), 2 * 286);
    // Trimming must not delete redo entries; there is no undo entry to evict.
    history.set_memory_limit(286);
    assert_eq!(history.undo_len(), 0);
    assert_eq!(history.redo_len(), 2);
    assert_eq!(history.memory_usage(), 2 * 286);
    // Redo stack iteration is newest-first: C was undone first, B last.
    assert_eq!(redo_labels(&history), ["B", "C"]);
    // A new record clears redo (standard semantics) and then trims.
    history.record_labeled(doc.snapshot(), "D");
    assert_eq!(history.redo_len(), 0);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(labels(&history), ["D"]);
}

#[test]
fn labels_and_undo_redo_semantics_survive_memory_limits() {
    let mut doc = pixel_document(2, 2);
    let snapshot_size = snapshot_bytes(&doc.snapshot());
    assert_eq!(snapshot_size, 298, "2x2 fresh document estimate");
    let mut history = History::new(10);
    history.set_memory_limit(3 * snapshot_size);
    // History stores the state *before* each mutation.
    history.record_labeled(doc.snapshot(), "eins");
    doc.active_layer_mut().surface.fill(Rgba8::opaque(10, 0, 0));
    history.record_labeled(doc.snapshot(), "zwei");
    doc.active_layer_mut().surface.fill(Rgba8::opaque(20, 0, 0));
    history.record_labeled(doc.snapshot(), "drei");
    doc.active_layer_mut().surface.fill(Rgba8::opaque(30, 0, 0));
    assert_eq!(labels(&history), ["drei", "zwei", "eins"]);
    assert_eq!(history.memory_usage(), 3 * snapshot_size);

    // The byte limit is exactly 3 snapshots: no eviction yet.
    history.set_memory_limit(3 * snapshot_size);
    assert_eq!(history.undo_len(), 3);
    // Undo/redo labels and pixels are unchanged by the limit.
    let snapshot = history.undo(&doc).expect("undo drei");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)).unwrap().r,
        20
    );
    assert_eq!(history.redo_label(), Some("drei"));
    let snapshot = history.undo(&doc).expect("undo zwei");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)).unwrap().r,
        10
    );
    assert_eq!(redo_labels(&history), ["zwei", "drei"]);
    let snapshot = history.redo(&doc).expect("redo zwei");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)).unwrap().r,
        20
    );
    // Shrinking the limit keeps the newest undo entry only.
    history.set_memory_limit(1);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(labels(&history), ["zwei"]);
    assert_eq!(redo_labels(&history), ["drei"]);
    assert!(history.memory_usage() > 1);
}

// ---------------------------------------------------------------------------
// Settings + UI display contract (app-private helpers mirrored)
// ---------------------------------------------------------------------------

const DEFAULT_UNDO_MEMORY_MB: u32 = 1024;
const MIN_UNDO_MEMORY_MB: u32 = 64;
const MAX_UNDO_MEMORY_MB: u32 = 8192;

fn undo_memory_limit_bytes(mb: u32) -> u64 {
    u64::from(mb.clamp(MIN_UNDO_MEMORY_MB, MAX_UNDO_MEMORY_MB)) * 1024 * 1024
}

fn format_mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

fn history_memory_text(used_bytes: u64, limit_bytes: u64) -> String {
    if limit_bytes == 0 {
        format!("{} / unbegrenzt", format_mib(used_bytes))
    } else {
        format!("{} / {}", format_mib(used_bytes), format_mib(limit_bytes))
    }
}

#[test]
fn undo_memory_settings_and_history_display_formatting() {
    // Settings default and clamp 64..=8192 MiB.
    assert_eq!(DEFAULT_UNDO_MEMORY_MB, 1024);
    assert_eq!(MIN_UNDO_MEMORY_MB, 64);
    assert_eq!(MAX_UNDO_MEMORY_MB, 8192);
    assert_eq!(
        undo_memory_limit_bytes(DEFAULT_UNDO_MEMORY_MB),
        1024 * 1024 * 1024
    );
    assert_eq!(
        undo_memory_limit_bytes(1),
        64 * 1024 * 1024,
        "clamped to min"
    );
    assert_eq!(
        undo_memory_limit_bytes(99_999),
        8192 * 1024 * 1024,
        "clamped to max"
    );
    assert_eq!(undo_memory_limit_bytes(512), 512 * 1024 * 1024);

    // History display: MiB with one decimal, limit 0 = unlimited.
    assert_eq!(format_mib(0), "0.0 MiB");
    assert_eq!(format_mib(1536 * 1024), "1.5 MiB");
    assert_eq!(format_mib(1024 * 1024), "1.0 MiB");
    assert_eq!(format_mib(286), "0.0 MiB");
    assert_eq!(
        history_memory_text(0, undo_memory_limit_bytes(1024)),
        "0.0 MiB / 1024.0 MiB"
    );
    assert_eq!(history_memory_text(0, 0), "0.0 MiB / unbegrenzt");
    assert_eq!(history_memory_text(286, 0), "0.0 MiB / unbegrenzt");
    assert_eq!(
        history_memory_text(1536 * 1024, 1024 * 1024 * 1024),
        "1.5 MiB / 1024.0 MiB"
    );

    // The default memory limit is applied to a fresh History (1024 MiB) and a
    // recorded snapshot shows up in the UI text immediately.
    let mut doc = Document::new(4, 4);
    let mut history = History::new(64);
    history.set_memory_limit(undo_memory_limit_bytes(DEFAULT_UNDO_MEMORY_MB));
    assert_eq!(history.memory_limit(), 1024 * 1024 * 1024);
    assert_eq!(history.memory_usage(), 0);
    history.record(doc.snapshot());
    assert!(history.memory_usage() > 0);
    let text = history_memory_text(history.memory_usage(), history.memory_limit());
    assert!(text.starts_with("0.0 MiB / 1024.0 MiB"), "ui text {text}");
    // The byte limit trims like `set_memory_limit` (UI slider path).
    history.set_memory_limit(undo_memory_limit_bytes(MIN_UNDO_MEMORY_MB));
    assert!(history.memory_usage() <= history.memory_limit());
    doc.active_layer_mut().surface.fill(Rgba8::opaque(7, 7, 7));
    history.record(doc.snapshot());
    assert!(history.memory_usage() > 0);
}

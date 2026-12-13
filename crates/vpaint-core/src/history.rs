use crate::document::{Document, DocumentSnapshot, snapshot_bytes};

/// Default label for [`History::record`] entries.
pub const DEFAULT_HISTORY_LABEL: &str = "Änderung";

#[derive(Clone, Debug)]
struct Entry {
    snapshot: DocumentSnapshot,
    label: String,
}

/// Undo/redo stack of full document snapshots with human-readable labels.
///
/// Call [`History::record`] / [`History::record_labeled`] with the snapshot taken
/// *before* a mutation. Every state pushed onto one stack is also pushed onto the
/// other during undo/redo, so duplicate states are preserved and redo always
/// replays the exact states that undoing produced. Labels move together with
/// their snapshots: an action keeps its label on the undo stack and on the redo
/// stack. The optional memory limit bounds the estimated snackhot bytes of both
/// stacks; a limit of `0` means unlimited.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    limit: usize,
    memory_limit: u64,
}

impl Default for History {
    fn default() -> Self {
        Self::new(64)
    }
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            memory_limit: 0,
        }
    }

    /// Record the pre-mutation snapshot with the default label
    /// ([`DEFAULT_HISTORY_LABEL`]). Clears the redo stack and drops the oldest
    /// undo entries once the limit is exceeded.
    pub fn record(&mut self, before: DocumentSnapshot) {
        self.record_labeled(before, DEFAULT_HISTORY_LABEL);
    }

    /// Record the pre-mutation snapshot with a custom label (for example
    /// `"Pinselstrich"` or `"Effekt: Glow"`).
    pub fn record_labeled(&mut self, before: DocumentSnapshot, label: impl Into<String>) {
        self.undo.push(Entry {
            snapshot: before,
            label: label.into(),
        });
        self.redo.clear();
        self.trim_undo();
    }

    /// Step back one state. Returns the snapshot to restore and stores the
    /// document's current state (with the same label) for redo.
    pub fn undo(&mut self, current: &Document) -> Option<DocumentSnapshot> {
        let entry = self.undo.pop()?;
        self.redo.push(Entry {
            snapshot: current.snapshot(),
            label: entry.label,
        });
        Some(entry.snapshot)
    }

    /// Step forward one state. Returns the snapshot to restore and stores the
    /// document's current state (with the same label) for undo.
    pub fn redo(&mut self, current: &Document) -> Option<DocumentSnapshot> {
        let entry = self.redo.pop()?;
        self.undo.push(Entry {
            snapshot: current.snapshot(),
            label: entry.label,
        });
        self.trim_undo();
        Some(entry.snapshot)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Label of the next undo step (the most recent action).
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|entry| entry.label.as_str())
    }

    /// Label of the next redo step.
    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|entry| entry.label.as_str())
    }

    /// Labels of the undo stack, newest first.
    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().rev().map(|entry| entry.label.as_str())
    }

    /// Labels of the redo stack, newest first.
    pub fn redo_labels(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|entry| entry.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Change the snapshot limit, trimming the oldest undo entries immediately.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.max(1);
        self.trim_undo();
    }

    /// Current estimated byte usage of both stacks (`0` for an empty history).
    pub fn memory_usage(&self) -> u64 {
        self.undo
            .iter()
            .chain(self.redo.iter())
            .map(|entry| snapshot_bytes(&entry.snapshot))
            .sum()
    }

    /// Recompute the byte usage of all stored snapshots (diagnostic only; same
    /// value as [`History::memory_usage`]).
    pub fn snapshot_bytes(&self) -> u64 {
        self.memory_usage()
    }

    /// Byte limit for both stacks; `0` means unlimited.
    pub fn memory_limit(&self) -> u64 {
        self.memory_limit
    }

    /// Set the estimated byte limit (`0` = unlimited) and trim the oldest undo
    /// entries immediately. At least the newest undo entry is always kept, even
    /// if it alone exceeds the limit.
    pub fn set_memory_limit(&mut self, bytes: u64) {
        self.memory_limit = bytes;
        self.trim_undo();
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    fn trim_undo(&mut self) {
        // Count limit first (the newest entry is always kept because `limit >= 1`).
        if self.undo.len() > self.limit {
            let excess = self.undo.len() - self.limit;
            self.undo.drain(..excess);
        }
        // Then the byte limit: evict the oldest undo entries while the estimated
        // usage of both stacks stays above the limit, but always keep at least one.
        if self.memory_limit > 0 {
            while self.undo.len() > 1 && self.memory_usage() > self.memory_limit {
                self.undo.remove(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, color::Rgba8, geom::Point, selection::Selection, surface::Surface};

    fn solid(doc: &mut Document, color: Rgba8) {
        doc.active_layer_mut().surface.fill(color);
    }

    fn pixel(doc: &Document) -> Rgba8 {
        doc.active_layer()
            .surface
            .get(Point::new(0, 0))
            .expect("document has pixels")
    }

    fn labels<'a>(iterator: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
        iterator.collect()
    }

    #[test]
    fn undo_redo_swaps_document_state() {
        let mut doc = Document::new(2, 2);
        let mut h = History::new(8);
        let before = doc.snapshot();
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        h.record(before);
        assert!(h.can_undo());
        let prev = h.undo(&doc).unwrap();
        doc.restore(prev);
        assert_eq!(pixel(&doc), Rgba8::WHITE);
        let next = h.redo(&doc).unwrap();
        doc.restore(next);
        assert_eq!(pixel(&doc), Rgba8::BLACK);
    }

    #[test]
    fn empty_history_returns_none() {
        let doc = Document::new(1, 1);
        let mut h = History::new(4);
        assert!(!h.can_undo() && !h.can_redo());
        assert!(h.undo(&doc).is_none());
        assert!(h.redo(&doc).is_none());
        assert_eq!(h.undo_label(), None);
        assert_eq!(h.redo_label(), None);
        assert!(labels(h.undo_labels()).is_empty());
        assert!(labels(h.redo_labels()).is_empty());
    }

    #[test]
    fn record_uses_the_default_label() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(4);
        h.record(doc.snapshot());
        assert_eq!(h.undo_label(), Some(DEFAULT_HISTORY_LABEL));
        assert_eq!(DEFAULT_HISTORY_LABEL, "Änderung");
        solid(&mut doc, Rgba8::BLACK);
        h.record_labeled(doc.snapshot(), "Pinselstrich");
        assert_eq!(h.undo_label(), Some("Pinselstrich"));
        assert_eq!(labels(h.undo_labels()), vec!["Pinselstrich", "Änderung"]);
    }

    #[test]
    fn undo_labels_are_newest_first() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        for label in ["Ebene", "Füllen", "Effekt: Glow"] {
            h.record_labeled(doc.snapshot(), label);
            solid(&mut doc, Rgba8::BLACK);
        }
        assert_eq!(
            labels(h.undo_labels()),
            vec!["Effekt: Glow", "Füllen", "Ebene"]
        );
        assert!(labels(h.redo_labels()).is_empty());
    }

    #[test]
    fn labels_travel_with_undo_and_redo() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        h.record_labeled(doc.snapshot(), "A");
        solid(&mut doc, Rgba8::BLACK);
        h.record_labeled(doc.snapshot(), "B");
        solid(&mut doc, Rgba8::WHITE);
        h.record_labeled(doc.snapshot(), "C");
        solid(&mut doc, Rgba8::RED);

        // Undo C: the label moves to the redo stack.
        assert_eq!(h.undo_label(), Some("C"));
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("B"));
        assert_eq!(h.redo_label(), Some("C"));
        assert_eq!(labels(h.redo_labels()), vec!["C"]);

        // Undo B as well: redo stack is C (older) below B (newer).
        assert_eq!(h.undo_label(), Some("B"));
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("A"));
        assert_eq!(h.redo_label(), Some("B"));
        assert_eq!(labels(h.redo_labels()), vec!["B", "C"]);

        // Redo B: its label moves back to the undo stack.
        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("B"));
        assert_eq!(h.redo_label(), Some("C"));
        assert_eq!(labels(h.undo_labels()), vec!["B", "A"]);

        // Redo C: undo stack is C, B, A (newest first).
        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("C"));
        assert_eq!(h.redo_label(), None);
        assert_eq!(labels(h.undo_labels()), vec!["C", "B", "A"]);
        assert!(labels(h.redo_labels()).is_empty());
    }

    #[test]
    fn new_record_clears_redo_and_its_labels() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        h.record_labeled(doc.snapshot(), "A");
        solid(&mut doc, Rgba8::BLACK);
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.redo_label(), Some("A"));
        h.record_labeled(doc.snapshot(), "Neu");
        assert!(!h.can_redo());
        assert_eq!(h.redo_label(), None);
        assert!(labels(h.redo_labels()).is_empty());
        assert_eq!(h.undo_label(), Some("Neu"));
    }

    #[test]
    fn limit_keeps_the_newest_labels() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(2);
        for label in ["alt1", "alt2", "neu1", "neu2"] {
            h.record_labeled(doc.snapshot(), label);
            solid(&mut doc, Rgba8::BLACK);
        }
        assert_eq!(h.undo_len(), 2);
        assert_eq!(labels(h.undo_labels()), vec!["neu2", "neu1"]);
        h.set_limit(1);
        assert_eq!(labels(h.undo_labels()), vec!["neu2"]);
    }

    #[test]
    fn clear_empties_snapshots_and_labels() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(4);
        h.record_labeled(doc.snapshot(), "A");
        solid(&mut doc, Rgba8::BLACK);
        doc.restore(h.undo(&doc).unwrap());
        assert!(h.can_redo());
        h.clear();
        assert!(!h.can_undo() && !h.can_redo());
        assert_eq!(h.undo_label(), None);
        assert_eq!(h.redo_label(), None);
        assert_eq!(h.undo_len(), 0);
        assert_eq!(h.redo_len(), 0);
    }

    #[test]
    fn duplicate_labels_and_empty_labels_are_preserved() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        h.record_labeled(doc.snapshot(), "Gleiches");
        h.record_labeled(doc.snapshot(), "Gleiches");
        h.record_labeled(doc.snapshot(), "");
        assert_eq!(labels(h.undo_labels()), vec!["", "Gleiches", "Gleiches"]);
        doc.restore(h.undo(&doc).unwrap());
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(labels(h.redo_labels()), vec!["Gleiches", ""]);
    }

    #[test]
    fn history_limit_evicts_oldest_snapshots() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(3);
        let colors = [
            Rgba8::new(10, 0, 0, 255),
            Rgba8::new(20, 0, 0, 255),
            Rgba8::new(30, 0, 0, 255),
            Rgba8::new(40, 0, 0, 255),
            Rgba8::new(50, 0, 0, 255),
        ];
        for color in colors {
            h.record(doc.snapshot());
            solid(&mut doc, color);
        }
        assert_eq!(h.undo_len(), 3, "limit must cap the undo stack");
        for expected in [
            Rgba8::new(40, 0, 0, 255),
            Rgba8::new(30, 0, 0, 255),
            Rgba8::new(20, 0, 0, 255),
        ] {
            let snap = h.undo(&doc).unwrap();
            doc.restore(snap);
            assert_eq!(pixel(&doc), expected);
        }
        assert!(!h.can_undo());
        assert!(h.undo(&doc).is_none());
    }

    #[test]
    fn duplicate_snapshots_are_preserved() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        h.record(doc.snapshot());
        h.record(doc.snapshot());
        assert_eq!(h.undo_len(), 2);
        let first = h.undo(&doc).unwrap();
        doc.restore(first);
        let second = h.undo(&doc).unwrap();
        doc.restore(second);
        assert!(!h.can_undo());
        assert_eq!(h.redo_len(), 2);
        doc.restore(h.redo(&doc).unwrap());
        doc.restore(h.redo(&doc).unwrap());
        assert!(!h.can_redo());
        assert_eq!(h.undo_len(), 2);
    }

    #[test]
    fn redo_respects_limit_and_set_limit_trims() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(2);
        for i in 0..5 {
            h.record(doc.snapshot());
            solid(&mut doc, Rgba8::new(i as u8 * 10, 0, 0, 255));
        }
        assert_eq!(h.undo_len(), 2);
        h.set_limit(1);
        assert_eq!(h.limit(), 1);
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.redo_len(), 0);
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_len(), 0);
        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.redo_len(), 0);
    }

    #[test]
    fn limit_zero_is_clamped_to_one() {
        let h = History::new(0);
        assert_eq!(h.limit(), 1);
        let mut h = History::default();
        h.set_limit(0);
        assert_eq!(h.limit(), 1);
    }
    // -----------------------------------------------------------------------
    // Memory limit
    // -----------------------------------------------------------------------

    /// Snapshot bytes of a fresh `Document::new(width, height)` with the default
    /// "Background" layer and the "Untitled" document name.
    fn fresh_snapshot_bytes(width: u32, height: u32) -> u64 {
        crate::document::SNAPSHOT_OVERHEAD_BYTES
            + "Untitled".len() as u64
            + 8
            + crate::document::LAYER_OVERHEAD_BYTES
            + "Background".len() as u64
            + u64::from(width) * u64::from(height) * 4
    }

    #[test]
    fn snapshot_bytes_counts_layers_surfaces_strings_and_selection() {
        let mut doc = Document::new(4, 4);
        assert_eq!(snapshot_bytes(&doc.snapshot()), fresh_snapshot_bytes(4, 4));
        assert_eq!(snapshot_bytes(&doc.snapshot()), 346);

        // Bigger surfaces add exactly `pixels * 4` bytes.
        let big = Document::new(8, 8);
        assert_eq!(snapshot_bytes(&big.snapshot()), fresh_snapshot_bytes(8, 8));
        assert_eq!(
            snapshot_bytes(&big.snapshot()) - snapshot_bytes(&doc.snapshot()),
            (8 * 8 - 4 * 4) * 4
        );

        // Extra layers add their overhead + name + surface bytes.
        doc.add_layer("Second");
        let expected = fresh_snapshot_bytes(4, 4)
            + crate::document::LAYER_OVERHEAD_BYTES
            + "Second".len() as u64
            + 4 * 4 * 4;
        assert_eq!(snapshot_bytes(&doc.snapshot()), expected);

        // Selections add the fixed overhead plus one byte per mask pixel.
        doc.set_selection(Some(Selection::full(4, 4)));
        assert_eq!(
            snapshot_bytes(&doc.snapshot()),
            expected + crate::document::SELECTION_OVERHEAD_BYTES + 16
        );

        // The document name is counted (delta, independent of the base shape).
        let before_name = snapshot_bytes(&doc.snapshot());
        doc.name = "Ein längerer Name".into();
        assert_eq!(
            snapshot_bytes(&doc.snapshot()) - before_name,
            "Ein längerer Name".len() as u64 - "Untitled".len() as u64
        );

        // Group children are counted recursively.
        let mut grouped = Document::new(4, 4);
        let before_group = snapshot_bytes(&grouped.snapshot());
        let group = grouped.add_group("Group");
        let after_group = snapshot_bytes(&grouped.snapshot());
        let group_bytes = crate::document::LAYER_OVERHEAD_BYTES + "Group".len() as u64 + 4 * 4 * 4;
        assert_eq!(after_group - before_group, group_bytes);
        grouped.add_layer_to_group(group, "Child").unwrap();
        let child_bytes = crate::document::LAYER_OVERHEAD_BYTES + "Child".len() as u64 + 4 * 4 * 4;
        // The active path grows from `[group]` to `[group, child]` (+8 bytes).
        assert_eq!(
            snapshot_bytes(&grouped.snapshot()) - after_group,
            child_bytes + 8
        );

        // Empty surfaces are handled without panicking.
        let empty = Document::from_surface(Surface::transparent(0, 0), "empty");
        let bytes = snapshot_bytes(&empty.snapshot());
        assert_eq!(
            bytes,
            crate::document::SNAPSHOT_OVERHEAD_BYTES
                + "empty".len() as u64
                + 8
                + crate::document::LAYER_OVERHEAD_BYTES
                + "Background".len() as u64
        );
    }

    #[test]
    fn history_memory_usage_matches_snapshot_bytes() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        assert_eq!(h.memory_usage(), 0);
        assert_eq!(h.snapshot_bytes(), 0);
        let first = doc.snapshot();
        h.record_labeled(first.clone(), "A");
        assert_eq!(h.memory_usage(), snapshot_bytes(&first));
        assert_eq!(h.snapshot_bytes(), h.memory_usage());

        solid(&mut doc, Rgba8::BLACK);
        let second = doc.snapshot();
        h.record_labeled(second.clone(), "B");
        assert_eq!(
            h.memory_usage(),
            snapshot_bytes(&first) + snapshot_bytes(&second)
        );
        assert_eq!(h.snapshot_bytes(), h.memory_usage());

        // Undo moves the entry to the redo stack (which still counts).
        let current = doc.snapshot();
        let previous = h.undo(&doc).unwrap();
        doc.restore(previous);
        assert_eq!(
            h.memory_usage(),
            snapshot_bytes(&first) + snapshot_bytes(&current)
        );
        assert_eq!(h.snapshot_bytes(), h.memory_usage());

        // A new record clears the redo stack and its memory.
        let third = doc.snapshot();
        h.record_labeled(third.clone(), "C");
        assert_eq!(
            h.memory_usage(),
            snapshot_bytes(&first) + snapshot_bytes(&third)
        );
        assert_eq!(h.snapshot_bytes(), h.memory_usage());
    }

    #[test]
    fn record_evicts_oldest_entries_until_the_memory_limit_holds() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(64);
        let bytes = fresh_snapshot_bytes(1, 1);
        assert_eq!(bytes, 286);
        // Two entries fit (572 <= 600), three do not.
        h.set_memory_limit(600);
        for label in ["A", "B", "C"] {
            h.record_labeled(doc.snapshot(), label);
            solid(&mut doc, Rgba8::BLACK);
        }
        assert_eq!(h.undo_len(), 2, "oldest entry evicted");
        assert_eq!(labels(h.undo_labels()), vec!["C", "B"]);
        assert!(h.memory_usage() <= 600, "usage {} <= 600", h.memory_usage());
        assert!(h.can_undo());
        assert_eq!(h.memory_limit(), 600);

        // The kept entries still undo correctly.
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("B"));
        doc.restore(h.undo(&doc).unwrap());
        assert!(!h.can_undo());
        assert_eq!(h.redo_len(), 2);
    }

    #[test]
    fn memory_limit_always_keeps_the_newest_entry() {
        let doc = Document::new(1, 1);
        let mut h = History::new(64);
        // A limit far below one snapshot must still keep the newest entry.
        h.set_memory_limit(1);
        h.record_labeled(doc.snapshot(), "A");
        h.record_labeled(doc.snapshot(), "B");
        h.record_labeled(doc.snapshot(), "C");
        assert_eq!(h.undo_len(), 1);
        assert_eq!(labels(h.undo_labels()), vec!["C"]);
        assert!(h.memory_usage() > 1, "single snapshot exceeds the limit");
        assert!(h.can_undo());
        assert!(h.undo(&doc).is_some());
    }

    #[test]
    fn memory_limit_zero_is_unlimited() {
        let doc = Document::new(1, 1);
        let mut h = History::new(64);
        assert_eq!(h.memory_limit(), 0, "default is unlimited");
        for label in ["A", "B", "C", "D", "E"] {
            h.record_labeled(doc.snapshot(), label);
        }
        assert_eq!(h.undo_len(), 5);
        h.set_memory_limit(0);
        assert_eq!(h.undo_len(), 5, "0 keeps everything");
        let before = h.memory_usage();
        h.set_memory_limit(0);
        assert_eq!(h.memory_usage(), before);
    }

    #[test]
    fn set_memory_limit_trims_immediately_and_count_stays_independent() {
        let doc = Document::new(1, 1);
        let mut h = History::new(64);
        for label in ["A", "B", "C"] {
            h.record_labeled(doc.snapshot(), label);
        }
        assert_eq!(h.undo_len(), 3);
        h.set_memory_limit(600);
        assert_eq!(h.undo_len(), 2, "trimmed on set_memory_limit");
        assert_eq!(labels(h.undo_labels()), vec!["C", "B"]);
        // Raising the limit does not restore evicted entries.
        h.set_memory_limit(10_000);
        assert_eq!(h.undo_len(), 2);

        // Count and memory limits both apply; the stricter one wins.
        let mut h = History::new(4);
        h.set_memory_limit(600);
        for label in ["A", "B", "C", "D"] {
            h.record_labeled(doc.snapshot(), label);
        }
        assert!(h.undo_len() <= 4);
        assert!(h.memory_usage() <= 600);
        h.set_limit(2);
        assert_eq!(h.undo_len(), 2);
        assert_eq!(labels(h.undo_labels()), vec!["D", "C"]);
        h.set_memory_limit(0);
        h.record_labeled(doc.snapshot(), "E");
        assert_eq!(h.undo_len(), 2, "count limit still applies");
        assert_eq!(labels(h.undo_labels()), vec!["E", "D"]);
    }

    #[test]
    fn memory_eviction_preserves_redo_and_labels() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(64);
        h.record_labeled(doc.snapshot(), "A");
        solid(&mut doc, Rgba8::BLACK);
        h.record_labeled(doc.snapshot(), "B");
        solid(&mut doc, Rgba8::WHITE);
        // Undo: B moves to the redo stack.
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.redo_label(), Some("B"));
        // A third record clears redo; a tight memory limit trims the older undo.
        h.set_memory_limit(600);
        h.record_labeled(doc.snapshot(), "C");
        assert!(!h.can_redo());
        assert_eq!(h.redo_label(), None);
        assert_eq!(labels(h.undo_labels()), vec!["C", "A"]);
        // Undo/redo still work with the surviving labels.
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("A"));
        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("C"));
        assert_eq!(h.snapshot_bytes(), h.memory_usage());
    }
}

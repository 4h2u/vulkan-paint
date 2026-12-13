use crate::document::{Document, DocumentSnapshot};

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
/// stack.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    limit: usize,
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

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    fn trim_undo(&mut self) {
        if self.undo.len() > self.limit {
            let excess = self.undo.len() - self.limit;
            self.undo.drain(..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, color::Rgba8, geom::Point};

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
}

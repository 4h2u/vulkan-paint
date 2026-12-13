use crate::document::{Document, DocumentSnapshot};

/// Undo/redo stack of full document snapshots.
///
/// Call [`History::record`] with the snapshot taken *before* a mutation. Every
/// state pushed onto one stack is also pushed onto the other during
/// undo/redo, so duplicate states are preserved (recording two no-op mutations
/// yields two undo steps) and redo always replays the exact states that undoing
/// produced.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<DocumentSnapshot>,
    redo: Vec<DocumentSnapshot>,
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

    /// Record the pre-mutation snapshot. Clears the redo stack and drops the
    /// oldest undo entries once the limit is exceeded.
    pub fn record(&mut self, before: DocumentSnapshot) {
        self.undo.push(before);
        self.redo.clear();
        self.trim_undo();
    }

    /// Step back one state. Returns the snapshot to restore and stores the
    /// document's current state for redo.
    pub fn undo(&mut self, current: &Document) -> Option<DocumentSnapshot> {
        let previous = self.undo.pop()?;
        self.redo.push(current.snapshot());
        Some(previous)
    }

    /// Step forward one state. Returns the snapshot to restore and stores the
    /// document's current state for undo.
    pub fn redo(&mut self, current: &Document) -> Option<DocumentSnapshot> {
        let next = self.redo.pop()?;
        self.undo.push(current.snapshot());
        self.trim_undo();
        Some(next)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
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
    }

    #[test]
    fn limit_evicts_oldest_snapshots() {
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

        // The two oldest snapshots (white, 10) were evicted; the newest three
        // remain and are returned in LIFO order.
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
    fn redo_replays_multiple_undo_steps_in_order() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(16);
        let red = Rgba8::new(255, 0, 0, 255);
        let green = Rgba8::new(0, 255, 0, 255);
        let blue = Rgba8::new(0, 0, 255, 255);

        h.record(doc.snapshot());
        solid(&mut doc, red);
        h.record(doc.snapshot());
        solid(&mut doc, green);
        h.record(doc.snapshot());
        solid(&mut doc, blue);

        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(pixel(&doc), green);
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(pixel(&doc), red);
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(pixel(&doc), Rgba8::WHITE);
        assert!(!h.can_undo());

        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(pixel(&doc), red);
        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(pixel(&doc), green);
        doc.restore(h.redo(&doc).unwrap());
        assert_eq!(pixel(&doc), blue);
        assert!(!h.can_redo());
    }

    #[test]
    fn new_record_clears_redo() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        h.record(doc.snapshot());
        solid(&mut doc, Rgba8::BLACK);
        doc.restore(h.undo(&doc).unwrap());
        assert!(h.can_redo());

        h.record(doc.snapshot());
        assert!(!h.can_redo(), "a new mutation invalidates the redo branch");
    }

    #[test]
    fn duplicate_snapshots_are_preserved() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        // Two records of the same (no-op) state must produce two undo steps;
        // the history must not deduplicate snapshots.
        h.record(doc.snapshot());
        h.record(doc.snapshot());
        assert_eq!(h.undo_len(), 2);

        let first = h.undo(&doc).unwrap();
        doc.restore(first);
        let second = h.undo(&doc).unwrap();
        doc.restore(second);
        assert!(!h.can_undo());
        assert_eq!(h.redo_len(), 2);

        // Redo returns both duplicates in order.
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

        // Undo then redo keeps the stacks within the limit.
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

    #[test]
    fn clear_empties_both_stacks() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(4);
        h.record(doc.snapshot());
        solid(&mut doc, Rgba8::BLACK);
        doc.restore(h.undo(&doc).unwrap());
        assert!(h.can_redo());
        h.clear();
        assert!(!h.can_undo() && !h.can_redo());
    }
}

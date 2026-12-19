use std::collections::HashMap;
use std::io::{Read, Write};

use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};

use crate::document::{
    Document, DocumentSnapshot, LAYER_OVERHEAD_BYTES, SNAPSHOT_OVERHEAD_BYTES, decode_snapshot,
    encode_snapshot,
};
use crate::{Layer, Surface};

mod delta;

use delta::{DeltaDirection, DocumentDelta};

/// Default label for [`History::record`] entries.
pub const DEFAULT_HISTORY_LABEL: &str = "Change";

/// Stored form of one history entry.
#[derive(Clone, Debug)]
enum EntryData {
    /// Uncompressed snapshot (the original form).
    Plain(DocumentSnapshot),
    /// Before-state awaiting its matching after-state at the next transition.
    Pending(DocumentSnapshot),
    /// Explicit changed layer/metadata before+after payload.
    Delta(DocumentDelta),
    /// Deflate level-1 compressed binary snapshot.
    Compressed { data: Vec<u8> },
}

#[derive(Clone, Debug)]
struct Entry {
    data: EntryData,
    label: String,
}

impl Entry {
    fn plain(snapshot: DocumentSnapshot, label: String) -> Self {
        Self {
            data: EntryData::Plain(snapshot),
            label,
        }
    }

    fn pending(snapshot: DocumentSnapshot, label: String) -> Self {
        Self {
            data: EntryData::Pending(snapshot),
            label,
        }
    }

    fn delta(delta: DocumentDelta, label: impl Into<String>) -> Self {
        Self {
            data: EntryData::Delta(delta),
            label: label.into(),
        }
    }

    fn is_compressed(&self) -> bool {
        matches!(self.data, EntryData::Compressed { .. })
    }

    /// Compress the entry in place. Returns `false` when it is already
    /// compressed or compression failed (the entry then stays plain).
    fn compress(&mut self) -> bool {
        let EntryData::Plain(snapshot) = &self.data else {
            return false;
        };
        let Some(data) = compress_snapshot(snapshot) else {
            return false;
        };
        self.data = EntryData::Compressed { data };
        true
    }

    fn snapshot(&self) -> Option<DocumentSnapshot> {
        match &self.data {
            EntryData::Plain(snapshot) | EntryData::Pending(snapshot) => Some(snapshot.clone()),
            EntryData::Delta(_) => None,
            EntryData::Compressed { data } => decompress_snapshot(data),
        }
    }

    fn apply(
        &self,
        current: DocumentSnapshot,
        direction: DeltaDirection,
    ) -> Option<DocumentSnapshot> {
        match &self.data {
            EntryData::Delta(delta) => delta.apply(current, direction),
            _ => self.snapshot(),
        }
    }

    fn can_compress(&self) -> bool {
        matches!(self.data, EntryData::Plain(_))
    }
}

/// Deflate level-1 compression of the binary snapshot codec representation.
fn compress_snapshot(snapshot: &DocumentSnapshot) -> Option<Vec<u8>> {
    let encoded = encode_snapshot(snapshot);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&encoded).ok()?;
    encoder.finish().ok()
}

/// Inverse of [`compress_snapshot`]; `None` for corrupt data.
fn decompress_snapshot(data: &[u8]) -> Option<DocumentSnapshot> {
    let mut decoder = ZlibDecoder::new(data);
    let mut decoded = Vec::new();
    decoder.read_to_end(&mut decoded).ok()?;
    decode_snapshot(&decoded)
}

#[derive(Default)]
struct MemoryAccount {
    bytes: u64,
    surfaces: HashMap<u64, u64>,
}

impl MemoryAccount {
    fn surface(&mut self, surface: &Surface) {
        let revision = surface.revision();
        self.surfaces
            .entry(revision.identity)
            .or_insert_with(|| surface.as_bytes().len() as u64);
    }

    fn layer(&mut self, layer: &Layer) {
        self.bytes += LAYER_OVERHEAD_BYTES + layer.name.len() as u64;
        self.bytes += layer.adjustment.map_or(0, |spec| {
            serde_json::to_vec(&spec).map_or(0, |bytes| bytes.len() as u64)
        });
        self.surface(&layer.surface);
        if let Some(mask) = &layer.mask {
            self.surface(&mask.surface);
        }
        for child in &layer.children {
            self.layer(child);
        }
    }

    fn snapshot(&mut self, snapshot: &DocumentSnapshot) {
        self.bytes += SNAPSHOT_OVERHEAD_BYTES
            + snapshot.name.len() as u64
            + snapshot.active_path.len() as u64 * 8;
        if let Some(selection) = &snapshot.selection {
            self.bytes += crate::SELECTION_OVERHEAD_BYTES + selection.mask().len() as u64;
        }
        for layer in &snapshot.layers {
            self.layer(layer);
        }
    }

    fn delta(&mut self, delta: &DocumentDelta) {
        self.bytes += delta.fixed_bytes();
        delta.visit_layers(|layer| self.layer(layer));
    }

    fn finish(mut self) -> u64 {
        self.bytes += self.surfaces.values().sum::<u64>();
        self.bytes
    }
}

/// Undo/redo stack with legacy COW snapshots and explicit before/after deltas.
///
/// `record_transition_labeled` stores changed layers/metadata immediately.
/// `begin_transition_labeled` supports existing before-only actions and turns
/// the pending state into a delta at the next transition or undo. Legacy
/// `record`/`record_labeled` preserve the original public behavior.
/// Call [`History::record`] / [`History::record_labeled`] with the snapshot taken
/// *before* a mutation. Every state pushed onto one stack is also pushed onto the
/// other during undo/redo, so duplicate states are preserved and redo always
/// replays the exact states that undoing produced. Labels move together with
/// their snapshots: an action keeps its label on the undo stack and on the redo
/// stack.
///
/// With a memory limit set, the oldest entries are transparently deflate level-1
/// compressed first; only if compressing everything cannot satisfy the limit are
/// the oldest undo entries evicted (the newest entry always survives).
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
    /// ([`DEFAULT_HISTORY_LABEL`]). Clears the redo stack and enforces the count
    /// and memory limits.
    pub fn record(&mut self, before: DocumentSnapshot) {
        self.record_labeled(before, DEFAULT_HISTORY_LABEL);
    }

    /// Record an explicit before/after transition as a changed-layer delta.
    pub fn record_transition_labeled(
        &mut self,
        before: DocumentSnapshot,
        after: DocumentSnapshot,
        label: impl Into<String>,
    ) {
        self.materialize_pending(before.clone());
        self.undo.push(Entry::delta(
            DocumentDelta::between(&before, &after),
            label.into(),
        ));
        self.redo.clear();
        self.trim_undo();
    }

    /// Start a transition for existing call sites that record before mutation.
    /// The next transition or undo/redo supplies the matching after-state.
    pub fn begin_transition_labeled(&mut self, before: DocumentSnapshot, label: impl Into<String>) {
        self.materialize_pending(before.clone());
        self.undo.push(Entry::pending(before, label.into()));
        self.redo.clear();
        self.trim_undo();
    }

    /// Complete the currently pending transition with an explicit after-state.
    pub fn finish_transition(&mut self, after: DocumentSnapshot) {
        self.materialize_pending(after);
        self.trim_undo();
    }

    fn materialize_pending(&mut self, after: DocumentSnapshot) {
        if let Some(entry) = self.undo.last_mut()
            && let EntryData::Pending(before) = &entry.data
        {
            entry.data = EntryData::Delta(DocumentDelta::between(before, &after));
        }
    }

    /// Record the pre-mutation snapshot with a custom label (for example
    /// `"Brush stroke"` or `"Effekt: Glow"`).
    pub fn record_labeled(&mut self, before: DocumentSnapshot, label: impl Into<String>) {
        self.materialize_pending(before.clone());
        self.undo.push(Entry::plain(before, label.into()));
        self.redo.clear();
        self.trim_undo();
    }

    /// Step back one state. Returns the snapshot to restore and stores the
    /// document's current state (with the same label) for redo. Compressed
    /// entries are decompressed transparently; corrupt data yields `None`.
    pub fn undo(&mut self, current: &Document) -> Option<DocumentSnapshot> {
        self.materialize_pending(current.snapshot());
        let snapshot = self
            .undo
            .last()?
            .apply(current.snapshot(), DeltaDirection::Before)?;
        let entry = self.undo.pop()?;
        if matches!(entry.data, EntryData::Delta(_)) {
            self.redo.push(entry);
        } else {
            self.redo
                .push(Entry::plain(current.snapshot(), entry.label));
        }
        self.trim_undo();
        Some(snapshot)
    }

    /// Step forward one state. Returns the snapshot to restore and stores the
    /// document's current state (with the same label) for undo.
    pub fn redo(&mut self, current: &Document) -> Option<DocumentSnapshot> {
        self.materialize_pending(current.snapshot());
        let snapshot = self
            .redo
            .last()?
            .apply(current.snapshot(), DeltaDirection::After)?;
        let entry = self.redo.pop()?;
        if matches!(entry.data, EntryData::Delta(_)) {
            self.undo.push(entry);
        } else {
            self.undo
                .push(Entry::plain(current.snapshot(), entry.label));
        }
        self.trim_undo();
        Some(snapshot)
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

    /// Change the snapshot count limit, trimming/compressing immediately.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.max(1);
        self.trim_undo();
    }

    /// Current estimated byte usage of both stacks (`0` for an empty history).
    /// Compressed entries count their compressed payload.
    pub fn memory_usage(&self) -> u64 {
        let mut account = MemoryAccount::default();
        for entry in self.undo.iter().chain(self.redo.iter()) {
            match &entry.data {
                EntryData::Plain(snapshot) | EntryData::Pending(snapshot) => {
                    account.snapshot(snapshot)
                }
                EntryData::Delta(delta) => account.delta(delta),
                EntryData::Compressed { data } => account.bytes += data.len() as u64,
            }
        }
        account.finish()
    }

    /// Recompute the byte usage of all stored snapshots (diagnostic only; same
    /// value as [`History::memory_usage`]).
    pub fn snapshot_bytes(&self) -> u64 {
        self.memory_usage()
    }

    /// Number of entries currently stored in compressed form (both stacks).
    pub fn compressed_count(&self) -> usize {
        self.undo
            .iter()
            .chain(self.redo.iter())
            .filter(|entry| entry.is_compressed())
            .count()
    }

    /// Byte limit for both stacks; `0` means unlimited.
    pub fn memory_limit(&self) -> u64 {
        self.memory_limit
    }

    /// Set the estimated byte limit (`0` = unlimited), compress the oldest
    /// entries and trim as needed immediately. At least the newest undo entry is
    /// always kept, even if it alone exceeds the limit.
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
        if self.memory_limit == 0 {
            return;
        }
        // 1) Compress the oldest plain undo entries first (oldest first).
        let positions: Vec<usize> = self
            .undo
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.can_compress())
            .map(|(index, _)| index)
            .collect();
        for index in positions {
            if self.memory_usage() <= self.memory_limit {
                break;
            }
            self.undo[index].compress();
        }
        // 2) If the limit is still exceeded, compress the redo entries too.
        let positions: Vec<usize> = self
            .redo
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.can_compress())
            .map(|(index, _)| index)
            .collect();
        for index in positions {
            if self.memory_usage() <= self.memory_limit {
                break;
            }
            self.redo[index].compress();
        }
        // 3) Only then evict the oldest undo entries, keeping at least one.
        while self.undo.len() > 1 && self.memory_usage() > self.memory_limit {
            self.undo.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::snapshot_bytes;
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
        assert_eq!(DEFAULT_HISTORY_LABEL, "Change");
        solid(&mut doc, Rgba8::BLACK);
        h.record_labeled(doc.snapshot(), "Brush stroke");
        assert_eq!(h.undo_label(), Some("Brush stroke"));
        assert_eq!(labels(h.undo_labels()), vec!["Brush stroke", "Change"]);
    }

    #[test]
    fn undo_labels_are_newest_first() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(8);
        for label in ["Layer", "Fill", "Effekt: Glow"] {
            h.record_labeled(doc.snapshot(), label);
            solid(&mut doc, Rgba8::BLACK);
        }
        assert_eq!(
            labels(h.undo_labels()),
            vec!["Effekt: Glow", "Fill", "Layer"]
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
        h.record_labeled(doc.snapshot(), "New");
        assert!(!h.can_redo());
        assert_eq!(h.redo_label(), None);
        assert!(labels(h.redo_labels()).is_empty());
        assert_eq!(h.undo_label(), Some("New"));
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
        doc.name = "A longer name".into();
        assert_eq!(
            snapshot_bytes(&doc.snapshot()) - before_name,
            "A longer name".len() as u64 - "Untitled".len() as u64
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
    fn record_compresses_before_evicting_under_the_memory_limit() {
        let mut doc = Document::new(1, 1);
        let mut h = History::new(64);
        let bytes = fresh_snapshot_bytes(1, 1);
        assert_eq!(bytes, 286);
        // Three plain entries need 858 bytes; level-1 compression makes them fit
        // into 600 bytes, so the oldest entries are compressed, not evicted.
        h.set_memory_limit(600);
        for label in ["A", "B", "C"] {
            h.record_labeled(doc.snapshot(), label);
            solid(&mut doc, Rgba8::BLACK);
        }
        assert_eq!(h.undo_len(), 3, "compression keeps all three entries");
        assert_eq!(labels(h.undo_labels()), vec!["C", "B", "A"]);
        assert!(h.compressed_count() >= 1, "oldest entries compressed");
        assert!(h.memory_usage() <= 600, "usage {} <= 600", h.memory_usage());
        assert!(h.memory_limit() == 600);
        // The kept entries still undo correctly (transparent decompression).
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("B"));
        doc.restore(h.undo(&doc).unwrap());
        assert_eq!(h.undo_label(), Some("A"));
        doc.restore(h.undo(&doc).unwrap());
        assert!(!h.can_undo());
        assert_eq!(h.redo_len(), 3);
    }

    #[test]
    fn eviction_happens_only_when_compression_cannot_meet_the_limit() {
        let doc = Document::new(1, 1);
        let mut h = History::new(64);
        // One byte is smaller than the compressed payload of even the newest
        // snapshot: compress everything, then evict down to the newest entry.
        h.set_memory_limit(1);
        for label in ["A", "B", "C"] {
            h.record_labeled(doc.snapshot(), label);
        }
        assert_eq!(h.undo_len(), 1);
        assert_eq!(labels(h.undo_labels()), vec!["C"]);
        assert_eq!(h.compressed_count(), 1, "the survivor is compressed");
        assert!(h.memory_usage() > 1);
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
        // Compression happens immediately and keeps the entries within budget.
        assert!(h.undo_len() >= 1);
        assert!(h.undo_len() <= 3);
        assert!(h.memory_usage() <= 600);
        assert!(h.compressed_count() >= 1);
        let kept = h.undo_len();
        h.set_memory_limit(10_000);
        assert_eq!(h.undo_len(), kept, "raising the limit restores nothing");
        assert!(
            h.compressed_count() >= 1,
            "compressed entries stay compressed"
        );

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
    // -----------------------------------------------------------------------
    // Compressed history
    // -----------------------------------------------------------------------

    #[test]
    fn compression_reduces_memory_and_undo_is_transparent() {
        // A large, highly compressible snapshot (uniform fill).
        let mut doc = Document::new(32, 32);
        doc.active_layer_mut()
            .surface
            .fill(Rgba8::opaque(200, 100, 50));
        let snapshot = doc.snapshot();
        let plain_bytes = snapshot_bytes(&snapshot);
        let mut h = History::new(8);
        h.record_labeled(snapshot.clone(), "Fill");
        assert_eq!(h.compressed_count(), 0);
        assert_eq!(h.memory_usage(), plain_bytes);
        h.set_memory_limit(plain_bytes / 2);
        assert!(h.compressed_count() >= 1, "entry compressed");
        assert!(
            h.memory_usage() < plain_bytes,
            "compressed {} < plain {}",
            h.memory_usage(),
            plain_bytes
        );
        assert_eq!(h.memory_usage(), h.snapshot_bytes());
        // Undo decompresses transparently and returns the identical snapshot.
        let restored = h.undo(&doc).expect("undo works after compression");
        assert_eq!(restored, snapshot);
        doc.restore(restored);
        assert_eq!(doc.snapshot(), snapshot);
        // Redo works as well.
        assert!(h.redo(&doc).is_some());
    }

    #[test]
    fn labels_and_counts_survive_compression() {
        let mut doc = Document::new(12, 12);
        let mut h = History::new(16);
        // Use a uniform fill so the snapshots compress well.
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        h.set_memory_limit(10_000); // large enough to keep everything
        for label in ["A", "B", "C"] {
            h.record_labeled(doc.snapshot(), label);
        }
        let before_labels: Vec<String> = labels(h.undo_labels())
            .into_iter()
            .map(str::to_owned)
            .collect();
        h.set_memory_limit(1000); // force compression but keep all entries
        assert_eq!(h.undo_len(), 3, "compression keeps the entries");
        assert!(h.compressed_count() >= 1);
        let after_labels: Vec<String> = labels(h.undo_labels())
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(after_labels, before_labels, "labels unchanged");
        assert_eq!(labels(h.undo_labels()), vec!["C", "B", "A"]);
        // Every kept entry can still be undone.
        for expected in ["B", "A"] {
            doc.restore(h.undo(&doc).unwrap());
            assert_eq!(h.undo_label(), Some(expected));
        }
        doc.restore(h.undo(&doc).unwrap());
        assert!(!h.can_undo());
        assert_eq!(labels(h.redo_labels()), vec!["A", "B", "C"]);
    }

    #[test]
    fn undo_and_redo_are_transparent_after_compression() {
        let mut doc = Document::new(16, 16);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        let first = doc.snapshot();
        let mut h = History::new(8);
        h.record_labeled(first.clone(), "White");
        doc.active_layer_mut().surface.fill(Rgba8::BLACK);
        let second = doc.snapshot();
        h.record_labeled(second.clone(), "Black");
        h.set_memory_limit(1); // compress as much as possible
        // Eviction may keep only the newest entry; both remaining paths must
        // still be transparent.
        assert!(h.compressed_count() >= 1);
        let restored = h.undo(&doc).expect("undo after compression");
        doc.restore(restored);
        // The restored state is one of the recorded snapshots.
        assert!(doc.snapshot() == first || doc.snapshot() == second);
        if h.can_redo() {
            let redone = h.redo(&doc).expect("redo after compression");
            doc.restore(redone);
        }
    }

    #[test]
    fn compressed_count_and_memory_limit_zero() {
        let doc = Document::new(8, 8);
        let mut h = History::new(8);
        h.record_labeled(doc.snapshot(), "A");
        h.record_labeled(doc.snapshot(), "B");
        assert_eq!(h.compressed_count(), 0, "unlimited history stays plain");
        h.set_memory_limit(0);
        assert_eq!(h.compressed_count(), 0);
        // A tiny limit compresses everything and evicts down to one entry.
        h.set_memory_limit(1);
        assert_eq!(h.compressed_count(), 1);
        assert_eq!(h.undo_len(), 1);
        // Reset to unlimited: existing entries stay compressed (transparent).
        h.set_memory_limit(0);
        assert_eq!(h.compressed_count(), 1);
        assert_eq!(h.memory_usage(), h.snapshot_bytes());
    }

    #[test]
    fn corrupt_compressed_entries_are_not_discarded_on_failed_decode() {
        let doc = Document::new(1, 1);
        let mut history = History::new(2);
        history.undo.push(Entry {
            data: EntryData::Compressed {
                data: vec![1, 2, 3],
            },
            label: "broken".to_owned(),
        });
        assert!(history.undo(&doc).is_none());
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 0);

        history.redo.push(Entry {
            data: EntryData::Compressed {
                data: vec![4, 5, 6],
            },
            label: "broken redo".to_owned(),
        });
        assert!(history.redo(&doc).is_none());
        assert_eq!(history.redo_len(), 1);
    }

    #[test]
    fn history_cow_shares_unchanged_layers_and_preserves_undo_redo() {
        let mut doc = Document::new(2, 1);
        doc.add_layer("Top");
        let mut history = History::new(4);
        history.record_labeled(doc.snapshot(), "base");
        assert!(
            history.undo[0].snapshot().unwrap().layers[0]
                .surface
                .shares_pixels_with(&doc.layers()[0].surface)
        );
        doc.layers_mut()[1]
            .surface
            .set(crate::Point::ZERO, crate::Rgba8::RED);
        assert!(
            history.undo[0].snapshot().unwrap().layers[0]
                .surface
                .shares_pixels_with(&doc.layers()[0].surface)
        );
        let changed = doc.composite();

        doc.restore(history.undo(&doc).expect("undo"));
        assert_eq!(
            doc.layers()[1].surface.pixels()[0],
            crate::Rgba8::TRANSPARENT
        );
        doc.restore(history.redo(&doc).expect("redo"));
        assert_eq!(doc.composite(), changed);
    }

    #[test]
    fn explicit_delta_stores_one_changed_layer_and_roundtrips() {
        let mut doc = Document::new(4, 3);
        doc.add_layer("untouched");
        let before = doc.snapshot();
        doc.layers_mut()[1].surface.set(Point::ZERO, Rgba8::RED);
        doc.layers_mut()[1].name = "changed".to_owned();
        doc.layers_mut()[1].adjustment = Some(crate::EffectSpec::Exposure { amount: 0.5 });
        doc.set_active_index(0);
        let after = doc.snapshot();
        let mut history = History::new(4);
        history.record_transition_labeled(before.clone(), after.clone(), "delta");
        assert!(matches!(history.undo[0].data, EntryData::Delta(_)));
        let EntryData::Delta(delta) = &history.undo[0].data else {
            unreachable!()
        };
        assert_eq!(
            delta.layers.len(),
            1,
            "ids={:?}",
            delta
                .layers
                .iter()
                .map(|layer| layer.id)
                .collect::<Vec<_>>()
        );
        assert_eq!(delta.layers[0].id, before.layers[1].id);
        assert!(delta.structure.is_none());

        doc.restore(history.undo(&doc).expect("undo delta"));
        assert_eq!(doc.snapshot(), before);
        doc.restore(history.redo(&doc).expect("redo delta"));
        assert_eq!(doc.snapshot(), after);
    }

    #[test]
    fn delta_roundtrips_groups_masks_layer_structure_and_selection() {
        let mut doc = Document::new(3, 2);
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Child").expect("child");
        doc.layers_mut()[group].children_mut()[child]
            .surface
            .fill(Rgba8::RED);
        doc.layers_mut()[group].children_mut()[child].mask =
            Some(crate::LayerMask::from_selection(&Selection::full(3, 2)));
        doc.layers_mut()[group].mask =
            Some(crate::LayerMask::from_selection(&Selection::full(3, 2)));
        let before = doc.snapshot();

        doc.layers_mut()[group].children_mut()[child]
            .surface
            .fill(Rgba8::BLUE);
        doc.layers_mut()[group].children_mut()[child]
            .mask
            .as_mut()
            .unwrap()
            .density = 0.4;
        doc.layers_mut()[group].mask.as_mut().unwrap().density = 0.7;
        doc.add_layer("Top");
        assert!(doc.move_layer(2, 0));
        doc.set_active_index(1);
        doc.set_selection(Some(Selection::full(3, 2)));
        let after = doc.snapshot();

        let mut history = History::new(4);
        history.record_transition_labeled(before.clone(), after.clone(), "structure");
        doc.restore(history.undo(&doc).expect("undo structure"));
        assert_eq!(doc.snapshot(), before);
        doc.restore(history.redo(&doc).expect("redo structure"));
        assert_eq!(doc.snapshot(), after);
    }

    #[test]
    fn pending_transition_materializes_at_next_record_and_undo() {
        let mut doc = Document::new(2, 1);
        let before = doc.snapshot();
        let mut history = History::new(4);
        history.begin_transition_labeled(before.clone(), "lazy");
        assert!(matches!(history.undo[0].data, EntryData::Pending(_)));
        doc.active_layer_mut().surface.fill(Rgba8::BLUE);
        let after = doc.snapshot();
        history.finish_transition(after.clone());
        assert!(matches!(history.undo[0].data, EntryData::Delta(_)));
        doc.restore(history.undo(&doc).expect("undo lazy"));
        assert_eq!(doc.snapshot(), before);
        doc.restore(history.redo(&doc).expect("redo lazy"));
        assert_eq!(doc.snapshot(), after);
    }

    #[test]
    fn delta_limit_and_corrupt_structure_are_safe() {
        let mut doc = Document::new(2, 1);
        let mut history = History::new(3);
        for value in [10, 20, 30] {
            let before = doc.snapshot();
            doc.active_layer_mut()
                .surface
                .fill(Rgba8::opaque(value, value, value));
            history.record_transition_labeled(before, doc.snapshot(), "step");
        }
        history.set_limit(2);
        assert_eq!(history.undo_len(), 2);
        doc.restore(history.undo(&doc).expect("undo newest"));
        assert_eq!(doc.active_layer().surface.pixels()[0].r, 20);
        doc.restore(history.undo(&doc).expect("undo oldest"));
        assert_eq!(doc.active_layer().surface.pixels()[0].r, 10);

        let before_layer = Layer::new(99, "known", Surface::new(1, 1, Rgba8::WHITE));
        let before = Document::from_layers(1, 1, "known", vec![before_layer])
            .expect("before")
            .snapshot();
        let mut after_doc = Document::new(1, 1);
        after_doc.restore(before.clone());
        after_doc.active_layer_mut().surface.fill(Rgba8::RED);
        let corrupt = DocumentDelta::between(&before, &after_doc.snapshot());
        let mut broken = History::new(2);
        broken.undo.push(Entry::delta(corrupt, "broken"));
        let unrelated = Document::new(1, 1);
        assert!(broken.undo(&unrelated).is_none());
        assert_eq!(broken.undo_len(), 1);
    }

    #[test]
    fn delta_4k_memory_and_transition_time_evidence() {
        let mut doc = Document::new(3840, 2160);
        for index in 0..7 {
            doc.add_layer(format!("Layer {index}"));
        }
        let before = doc.snapshot();
        let full_bytes = snapshot_bytes(&before);
        let start = std::time::Instant::now();
        doc.active_layer_mut().surface.set(Point::ZERO, Rgba8::RED);
        let after = doc.snapshot();
        let mut history = History::new(2);
        history.record_transition_labeled(before, after, "one pixel");
        let elapsed = start.elapsed();
        let delta_bytes = history.memory_usage();
        eprintln!(
            "PERF history delta 3840x2160 8 layers: full={full_bytes} bytes, delta={delta_bytes} bytes, transition={elapsed:?}"
        );
        assert!(
            delta_bytes < full_bytes / 2,
            "delta={delta_bytes} full={full_bytes}"
        );
        assert_eq!(history.undo_len(), 1);
    }
}

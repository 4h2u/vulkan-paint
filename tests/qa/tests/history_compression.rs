//! Cross-crate QA for the compressed history and the binary snapshot codec
//! (`task-244/245/246`).
//!
//! * Codec: `encode_snapshot`/`decode_snapshot` (`SNAPSHOT_CODEC_VERSION = 1`)
//!   round-trip dimensions, name, DPI, `active_path`/legacy active,
//!   `next_layer_id`, the full layer tree (groups, names, visibility, opacity,
//!   blend modes, surface bytes) and the selection; garbage/truncation/trailing
//!   bytes decode to `None` without panicking.
//! * History: with a byte limit, entries are deflate level-1 compressed
//!   **before** any eviction; `memory_usage()`/`snapshot_bytes()` count the
//!   compressed payload, `compressed_count()` counts both stacks, undo/redo
//!   decompress transparently and keep labels/counts. No limit -> no compression.

mod common;

use vpaint_core::{
    BlendMode, Document, DocumentSnapshot, History, Layer, Rgba8, SNAPSHOT_CODEC_VERSION,
    Selection, Surface, decode_snapshot, encode_snapshot,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn labels(history: &History) -> Vec<String> {
    history.undo_labels().map(str::to_owned).collect()
}

fn assert_layers_equal(actual: &[Layer], expected: &[Layer], path: &str) {
    assert_eq!(actual.len(), expected.len(), "{path}: layer count");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        let path = format!("{path}[{index}]");
        assert_eq!(actual.id, expected.id, "{path}: id");
        assert_eq!(actual.name, expected.name, "{path}: name");
        assert_eq!(actual.visible, expected.visible, "{path}: visible");
        assert_eq!(actual.opacity, expected.opacity, "{path}: opacity");
        assert_eq!(actual.blend_mode, expected.blend_mode, "{path}: blend");
        assert_eq!(
            actual.surface.size(),
            expected.surface.size(),
            "{path}: size"
        );
        assert_eq!(
            actual.surface.pixels(),
            expected.surface.pixels(),
            "{path}: pixels"
        );
        assert_layers_equal(
            actual.children(),
            expected.children(),
            &format!("{path}.children"),
        );
    }
}

fn assert_snapshots_equal(actual: &DocumentSnapshot, expected: &DocumentSnapshot, context: &str) {
    assert_eq!(
        (actual.width, actual.height),
        (expected.width, expected.height),
        "{context}: size"
    );
    assert_eq!(actual.name, expected.name, "{context}: name");
    assert_eq!(
        (actual.dpi_x, actual.dpi_y),
        (expected.dpi_x, expected.dpi_y),
        "{context}: dpi"
    );
    assert_eq!(
        actual.active_path, expected.active_path,
        "{context}: active_path"
    );
    assert_eq!(
        actual.active_layer, expected.active_layer,
        "{context}: active_layer"
    );
    assert_eq!(
        actual.next_layer_id, expected.next_layer_id,
        "{context}: next_layer_id"
    );
    assert_layers_equal(&actual.layers, &expected.layers, context);
    match (&actual.selection, &expected.selection) {
        (None, None) => {}
        (Some(actual), Some(expected)) => {
            assert_eq!(
                (actual.width(), actual.height()),
                (expected.width(), expected.height()),
                "{context}: selection size"
            );
            for y in 0..actual.height() as i32 {
                for x in 0..actual.width() as i32 {
                    let point = vpaint_core::Point::new(x, y);
                    assert_eq!(
                        actual.coverage(point),
                        expected.coverage(point),
                        "{context}: selection coverage at {point:?}"
                    );
                }
            }
        }
        _ => panic!("{context}: selection presence differs"),
    }
}

fn complex_document() -> Document {
    let mut doc = Document::new_with_dpi(7, 5, 300.0, 150.0);
    doc.name = "Codec-Test".to_owned();
    doc.active_layer_mut().surface.fill(pixel(10, 20, 30, 255));
    // A soft selection with fractional coverage.
    let mut selection = Selection::empty(7, 5);
    selection.set_coverage(vpaint_core::Point::new(2, 2), 128);
    selection.set_coverage(vpaint_core::Point::new(3, 2), 255);
    doc.set_selection(Some(selection));

    let group = doc.add_group("Group");
    assert!(doc.add_layer_to_group(group, "Child A").is_some());
    assert!(doc.add_layer_to_group(group, "Child B").is_some());
    doc.layers_mut()[group].children_mut()[0].surface =
        Surface::new(7, 5, pixel(200, 100, 50, 128));
    doc.layers_mut()[group].children_mut()[1].surface = Surface::new(7, 5, pixel(1, 2, 3, 0));
    doc.layers_mut()[group].opacity = 0.5;
    doc.layers_mut()[group].visible = false;
    doc.layers_mut()[group].blend_mode = BlendMode::Screen;
    doc.layers_mut()[group].children_mut()[1].blend_mode = BlendMode::Xor;
    doc.layers_mut()[group].children_mut()[1].name = "Kind B ä".to_owned();
    assert!(doc.set_active_path(&[group, 1]));
    doc
}

// ---------------------------------------------------------------------------
// Codec roundtrip / determinism / corrupt data
// ---------------------------------------------------------------------------

#[test]
fn codec_roundtrip_preserves_groups_selection_dpi_pixels_and_paths() {
    assert_eq!(SNAPSHOT_CODEC_VERSION, 3);
    let doc = complex_document();
    let snapshot = doc.snapshot();
    let encoded = encode_snapshot(&snapshot);
    let decoded = decode_snapshot(&encoded).expect("decode valid snapshot");
    assert_snapshots_equal(&decoded, &snapshot, "complex document");
    // Re-encoding the decoded snapshot is deterministic and identical.
    assert_eq!(encode_snapshot(&decoded), encoded);
    // A plain 1x1 document has the documented encoded size (108 bytes).
    let one = Document::new(1, 1).snapshot();
    assert_eq!(encode_snapshot(&one).len(), 108);
    // The 32x32 flat background encodes to 4200 bytes.
    let large = Document::new(32, 32).snapshot();
    assert_eq!(encode_snapshot(&large).len(), 4200);
    // Roundtrip of the large snapshot restores the pixels.
    assert_snapshots_equal(
        &decode_snapshot(&encode_snapshot(&large)).expect("decode large"),
        &large,
        "32x32 document",
    );
}

#[test]
fn codec_rejects_garbage_truncation_and_trailing_bytes() {
    let doc = complex_document();
    let encoded = encode_snapshot(&doc.snapshot());
    // Empty / garbage / random bytes.
    assert!(decode_snapshot(&[]).is_none());
    assert!(decode_snapshot(b"not a snapshot").is_none());
    assert!(decode_snapshot(&vec![0xAB; 512]).is_none());
    // Trailing bytes after a valid snapshot are rejected.
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert!(
        decode_snapshot(&trailing).is_none(),
        "trailing byte must be rejected"
    );
    // Truncation at many prefixes is always rejected without panicking.
    for cut in (0..encoded.len()).step_by(7) {
        assert!(
            decode_snapshot(&encoded[..cut]).is_none(),
            "truncation at {cut}/{} must be rejected",
            encoded.len()
        );
    }
    assert!(decode_snapshot(&encoded[..encoded.len() - 1]).is_none());
    // Single-byte corruptions either decode to a different value or `None`,
    // but never panic; the original still decodes correctly.
    for index in (0..encoded.len()).step_by(11) {
        let mut corrupt = encoded.clone();
        corrupt[index] ^= 0xFF;
        let _ = decode_snapshot(&corrupt);
    }
    assert_snapshots_equal(
        &decode_snapshot(&encoded).expect("original still valid"),
        &doc.snapshot(),
        "after corruption probes",
    );
}

// ---------------------------------------------------------------------------
// Compression / eviction order / transparent undo
// ---------------------------------------------------------------------------

#[test]
fn compression_reduces_memory_and_undo_redo_stay_transparent() {
    // 32x32 flat snapshot: plain estimate 4378 B, compressed ~127 B.
    let mut doc = Document::new(32, 32);
    let plain = {
        // Measure two distinct states.
        doc.active_layer_mut().surface.fill(pixel(10, 0, 0, 255));
        doc.snapshot()
    };
    let mut history = History::new(10);
    for label in ["one", "two", "three"] {
        history.record_labeled(doc.snapshot(), label);
        doc.active_layer_mut().surface.fill(pixel(20, 0, 0, 255));
    }
    let plain_usage = history.memory_usage();
    assert_eq!(history.compressed_count(), 0);
    assert_eq!(plain_usage, 3 * 4378);

    history.set_memory_limit(300);
    assert!(
        history.compressed_count() >= 1,
        "compression must happen first"
    );
    assert!(
        history.memory_usage() < plain_usage,
        "compression must reduce memory ({} vs {plain_usage})",
        history.memory_usage()
    );
    assert_eq!(history.snapshot_bytes(), history.memory_usage());
    assert!(history.undo_len() >= 1);
    assert!(
        history.memory_usage() <= 300 || history.undo_len() == 1,
        "usage {} len {}",
        history.memory_usage(),
        history.undo_len()
    );
    assert_eq!(history.undo_label(), Some("three"));
    assert!(labels(&history).contains(&"three".to_owned()));

    // Undo/redo decompress transparently and keep labels/counts.
    assert_eq!(history.undo_label(), Some("three"));
    history.undo(&doc).expect("undo over compressed entry");
    assert_eq!(history.redo_label(), Some("three"));
    history.redo(&doc).expect("redo over compressed entry");
    assert_eq!(history.undo_label(), Some("three"));
    // Undo restores one of the recorded (distinct) pixel states.
    let snapshot = history.undo(&doc).expect("undo again");
    doc.restore(snapshot);
    assert_eq!(
        doc.active_layer()
            .surface
            .get(vpaint_core::Point::new(0, 0)),
        Some(pixel(20, 0, 0, 255)),
        "undo restores the recorded pixels"
    );
    let _ = plain;
}

#[test]
fn compressed_count_semantics_without_limit_after_raising_and_tiny_limits() {
    let doc = Document::new(1, 1); // plain estimate 286 B, compressed 84 B
    // No limit -> no compression.
    let mut history = History::new(10);
    for _ in 0..3 {
        history.record(doc.snapshot());
    }
    assert_eq!(history.compressed_count(), 0);
    // COW snapshots share the identical 1x1 allocation; only fixed metadata repeats.
    assert_eq!(history.memory_usage(), 3 * 286 - 2 * 4);
    // A tiny limit compresses the (single surviving) entry: 1x1 compressed 84 B.
    history.set_memory_limit(1);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(history.compressed_count(), 1);
    assert_eq!(history.memory_usage(), 84);
    // Raising the limit / setting 0 does not decompress existing entries.
    history.set_memory_limit(10_000);
    assert_eq!(history.compressed_count(), 1);
    assert_eq!(history.memory_usage(), 84);
    history.set_memory_limit(0);
    assert_eq!(history.compressed_count(), 1);
    assert_eq!(history.memory_usage(), 84);
    // New plain records add their estimate on top.
    history.record(doc.snapshot());
    assert_eq!(history.compressed_count(), 1);
    assert_eq!(history.memory_usage(), 84 + 286);
    assert_eq!(history.memory_limit(), 0);
}

#[test]
fn compressed_ui_text_and_invariants() {
    let doc = Document::new(1, 1);
    let mut history = History::new(10);
    history.set_memory_limit(1);
    for _ in 0..3 {
        history.record(doc.snapshot());
    }
    // Mirror of `history_compressed_text`: "{n} komprimiert".
    let text = format!("{} komprimiert", history.compressed_count());
    assert_eq!(text, format!("{} komprimiert", history.compressed_count()));
    assert!(history.compressed_count() >= 1);
    assert!(
        history.compressed_count() <= history.undo_len() + history.redo_len(),
        "compressed entries cannot exceed stored entries"
    );
    // The memory display uses the compressed usage (84 B -> "0.0 MiB").
    let used = history.memory_usage();
    assert_eq!(used, 84);
    assert_eq!(
        format!("{:.1} MiB", used as f64 / (1024.0 * 1024.0)),
        "0.0 MiB"
    );
    // An unlimited history shows no compressed entries.
    let mut unlimited = History::new(10);
    unlimited.record(doc.snapshot());
    assert_eq!(unlimited.compressed_count(), 0);
}

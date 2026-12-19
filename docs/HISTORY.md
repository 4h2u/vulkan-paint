# Undo / History (v1.8)

## Core

`History` stores snapshots with a label:

```rust
record(before)                       // Default label "Change"
record_labeled(before, "Brush stroke")
undo_label() / redo_label()
undo_labels() / redo_labels()        // newest first
```

- The label stays with the action and moves between the stacks on undo/redo
- The limit trims the oldest undo entries; a new recording clears redo
- Pre-mutation snapshot: undo restores the state before the action

## UI

Right panel **"History"**:

- Undo/Redo buttons with hover label
- Undo list (newest first) and redo list
- Clicking an entry jumps several steps to that state
- Empty stacks: "(no history)"/"(empty)"
- Status message names the undone label

Labels include: Brush stroke, Eraser, Fill, Shape, Text, Gradient,
Clone Stamp, Effect: <name>, Selection: <action>, Layer: <action>,
Image: <action>, Paste, Import.

## Verification

- Core 299 tests (10 label tests)
- App 102 tests (labels + navigation)
- QA 12 tests (`tests/qa/tests/history_labels.rs`)
- Total: 497 workspace + 415 QA, 32 headless Vulkan tests

## Memory Limit (v1.34)

- `History::set_memory_limit(bytes)`; 0 = unlimited
- `memory_usage()`/`snapshot_bytes()`: estimate recursively over layer surfaces,
  selection mask, names/paths/metadata
- `record` evicts the oldest undo entries until the count **and** byte limits are
  satisfied; at least the newest remains
- Redo counts toward usage, but is discarded only by a new record
- Settings: **Undo memory 64–8192 MiB** (default 1024); history panel shows
  "x.x MiB / y.y MiB" or "/ unlimited"

## Compression (v1.42)

- Snapshot codec `VPSS` v1 (`encode_snapshot`/`decode_snapshot`): layer tree including
  groups, surface bytes, selection, path, IDs, name, DPI; strict/panic-free
- `History` stores `Plain` or `Compressed` (flate2 level 1)
- Under memory pressure: **first compress the oldest undo entries**, then
  evict; at least the newest remains
- `undo`/`redo` decompress transparently; labels/count unchanged
- `memory_usage()` counts compressed bytes; `compressed_count()` for the UI
- History panel shows "N compressed"
- Measurements: 1×1 286→83 B, 32×32 flat 4378→127 B, 64×64 noise 16666→12967 B

## Navigation (v1.47)

- Undo/redo labels in the history panel are clickable (newest first)
- Clicking index `k` (0 = newest) performs `k+1` undo/redo steps
- No new history entry; status "History: <Label>"
- Restore including `gpu_dirty`/`fit_pending`; no-op on empty/overshoot
- Works across compressed entries as well

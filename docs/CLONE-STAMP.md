# Clone Stamp (v1.2)

## Core

```rust
Tool::CloneStamp  // Shortcut S, Tool::COUNT = 15
clone_stamp(surface, selection, source, offset, settings, center) -> Option<Rect>
clone_line(surface, selection, source, offset, settings, from, to) -> Option<Rect>
```

- Sample: `source[center + offset]` (i64 mapping, out-of-bounds → skip)
- `offset = source_anchor − destination_anchor`
- Coverage: Brush falloff (radius/hardness/opacity) × selection coverage
- Normal blending, source alpha respected, alpha 0 skipped
- Source is a separate snapshot → **no feedback/smearing**
- Dirty rect only actually changed pixels; nothing changed → `None`

## UI

- Tool **Clone Stamp (S)**
- **Alt+Click** sets the source anchor (green ring, does not paint)
- Drag paints with a fixed offset; source crosshair shows the current source position
- Click = single dab
- Brush settings, selection, undo, GPU dirty
- Group selection blocks; without a source only a status message
- History only on an actual pixel change (no empty undo step)

## Verification

- Core 275 tests (9 clone tests, shared `DabGeometry` with brush)
- App 88 tests (offset/enabled/state logic)
- QA 13 tests (`tests/qa/tests/clone_stamp_tool.rs`) including 180-combination reference
- Total: 450 workspace + 349 QA, 29 headless Vulkan tests

# Settings, MRU and Clipboard (v0.4)

## Settings Persistence

`PersistedSettings` in `crates/vpaint-app/src/settings.rs`:

- Fields: version, color, brush (radius/hardness/opacity), shape style/stroke,
  `recent_files` (max 10), `last_path`
- Path: `$XDG_CONFIG_HOME/vpaint/settings.json`,
  fallback `~/.config/vpaint/settings.json`
- Load: missing or corrupt file → defaults (no panic), values sanitized
- Save: atomic (temp + fsync + rename), autosave ~1×/s on changes and
  on app exit
- On startup, color/brush/shapes and MRU are applied

## MRU

File → **Recently Opened**:

- Max 10 paths, newest first, deduplicated
- Only existing paths clickable, tooltip for missing ones
- "Clear list"
- Update after Open/Save; `last_path` as fallback

## Clipboard

| Action | Behavior |
|---|---|
| Ctrl+C | Copy active bitmap layer; with selection only selection bounds + coverage |
| Ctrl+X | Copy + clear selection (history) |
| Ctrl+V | Clipboard image as a new layer "Pasted" (top-left, clipped to canvas, history, GPU dirty) |

- `arboard::ImageData`, RGBA8; conversion/clipboard-image helpers testable
- No panic on missing/empty clipboard → status message
- Group selection: Copy/Cut blocked; clipboard is app-private (no lib target),
  therefore verified headless via app unit tests, system clipboard manually only

## Verification

- App: 72 tests (8 settings, 9 clipboard, 2 MRU, 10 text, remaining UI/core-adjacent)
- QA external: workspace/GPU run and observable settings file
- Total: 379 workspace + 269 QA, 27 headless Vulkan tests

## Extended Settings (v1.12)

- **Undo limit** 1–256 (default 64), takes effect immediately via `History::set_limit`
- **Checkerboard** on/off (default on), cell size 4–64 (default 8)
- Canvas draws transparency as a zoom-scaled 2×2 checkerboard,
  anchored at the document origin (pan-correct)
- Dialog **Edit → Settings…** shows undo limit, checkerboard,
  GPU backend info; Reset/OK/Esc; autosave

## Theme (v1.70)

- Settings → Theme: **Dark** (default) or **Light**
- Takes effect immediately via `egui::Visuals::dark()/light()`
- Saved in the settings and loaded on startup
- Document/history/dirty remain untouched

## Paste Variants (v1.74)

- **Ctrl+Shift+V** / Edit → "Paste into New Layer":
  - Clipboard image centered (larger images clipped at edges)
  - New **top-level bitmap layer** "Pasted" above the active one
  - One history step
- **Ctrl+Alt+V** / "Paste into New Image":
  - Clipboard image as a **new tab**
- Without an image: only a status message
- Copy/Cut/Paste/Copy Flattened unchanged

# 15 competitor gaps — implemented MVP controls and limits

All algorithms are implemented in this repository in Rust/WGSL. G'MIC is only an
optional external process; no GIMP/GEGL/G'MIC implementation code is embedded.

| # | Feature and real controls | Persistence / export | Deliberate MVP limits |
|---|---|---|---|
| 1 | Layer masks: **Mask from selection**, Enable, Invert, Delete, Density, Feather, **Edit mask with brush/eraser**. | `.vpaint` stores mask PNG + options; History codec v3 stores masks; flat exports composite them. | PDN bakes masks; no vector masks. |
| 2 | Free Transform on Move: existing move/scale/rotate handles, Shear X/Y, Perspective, nearest/bilinear, whole-pixel snap, Enter/Apply/Escape. | One paste-history transaction and undo. | Perspective is parameter-driven, not four independently draggable corner handles. |
| 3 | Healing tool: Radius, Hardness, Opacity, Spacing, Flow, Strength; Alt+click source. | One undo per stroke. | Weighted clone/blend repair, not generative texture synthesis. |
| 4 | 21 blend modes: Soft Light, Hard Light, Exclusion, Hue, Saturation, Color, Luminosity added; existing mode combo + opacity. | Serde IDs 14–20; CPU/GPU parity tests. | PDN has no codes for new modes and falls back to Normal. |
| 5 | Brush presets: name/save/select/reset, Radius, Hardness, Opacity, Spacing, Flow, Airbrush, size/opacity velocity dynamics. | Settings persist all values and named presets. | Dynamics use pointer velocity, not tablet pressure curves. |
| 6 | ORA layer import (Stored/Deflate ZIP, `stack.xml`, PNG layers, metadata/blends); PSD basic composite import (8-bit RGB/RGBA, Raw/PackBits). | Available in Open and Import as Layer. | ORA is read-only; PSD does not claim editable PSD layers. |
| 7 | Adjustment layers: Brightness/Contrast, Levels, Threshold, Hue/Saturation, Exposure, Curves; Enable plus every parameter slider. | `.vpaint` and History persist `EffectSpec`; PDN exports visible composite. | Exact display uses CPU composition for documents with adjustments. |
| 8 | Liquify: Push/Twirl/Pinch, Brush Size, Strength, Hardness. | One undo per stroke. | No mesh editor; inverse-mapped local warp only. |
| 9 | Path / Text on path: click points, Stroke Width, Text Size, Text Offset, text, Commit/Enter/double-click. | Raster output with one undo. | No editable Bézier object after raster commit. |
| 10 | Batch folder: input/output, effect, amount, PNG/JPEG/WebP, suffix, proportional resize width. | Writes output files and per-file error report. | Synchronous single-effect MVP; no mid-run interactive cancel or multi-effect chain editor. |
| 11 | Content-aware fill: Sample Radius, Patch Size, Seed, Blend. | Selection-coverage aware, alpha preserving, one undo. | Deterministic surrounding-patch fill, not AI. |
| 12 | Color management: display ICC, softproof target, enable, four rendering intents, PNG ICC embedding toggle. | Paths/options in Settings; real lcms2 conversion and PNG `iCCP`. | Softproof uses CPU preview; ICC embedding currently PNG-only. |
| 13 | Guides/Measure: ruler drag, add/clear/show/snap, guide color, px/cm units, angle snap. | Visibility/snap/color/units/angle in Settings; guides are session-only. | Measurement is a tool overlay, not a permanent annotation layer. |
| 14 | Timeline: Add/Duplicate/Delete/select frames, Delay, FPS, Loop, Onion Skin + opacity, Play/Pause, GIF/WebP export path. | GIF native; animated WebP via optional `img2webp`. | Frames are session-only and not yet stored in `.vpaint`. |
| 15 | Optional G'MIC: executable path, filter command, Run/Cancel. | Temp PNG exchange, errors, one undo on success. | External GPL program; not linked or bundled. |

Additional startup fix: radial text uses egui's guaranteed-bound `Proportional`
family, so font layout no longer depends on a custom family being registered first.

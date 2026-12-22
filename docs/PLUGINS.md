# Native Effect Plugins (ABI v1/v2, v1.46)

## Loading Plugins

- Directories: `$XDG_DATA_HOME/vpaint/plugins` (fallback
  `~/.local/share/vpaint/plugins`) and, for normal installs,
  `<prefix>/share/vpaint/plugins`; portable mode uses `<exe>/plugins`
- Files: `*.so`, loaded at startup via `libloading`
- A plugin exports:
  ```c
  const VpaintPlugin* vpaint_plugin_entry(void);
  ```
- The host reads the leading `abi_version` field and accepts **ABI v1**
  (legacy, still supported) and **ABI v2**.

### ABI v1 (legacy)

- `PluginDesc`, `EffectDesc`, up to 4 `ParamDesc` floats
  (name, min/max, default, step)
- `apply(in,w,h,params,n,out)` with straight RGBA8, return 0 = OK
- Host validates ABI, NUL/UTF-8 strings, bounds (`min<=max`, default in
  range, `step>0`), effect/parameter count; parameters are clamped to
  min/max, NaN/Inf → default

### ABI v2

ABI v2 adds typed controls, up to **64 parameters**, and preview flags. The
`vpaint_plugin_entry` symbol is unchanged; the descriptor begins with
`abi_version = 2` and uses the `*V2` layouts from `vpaint-plugin`.

```c
struct VpaintParamV2 {
    const char* name;
    uint32_t kind;              /* FLOAT=0, INT=1, BOOL=2, CHOICE=3, COLOR=4 */
    float min, max, default_value, step;
    uint32_t choice_count;      /* CHOICE only */
    const char* const* choices; /* CHOICE only */
};

struct VpaintEffectV2 {
    const char* name;
    uint32_t param_count;
    const VpaintParamV2* params;
    vpaint_apply_fn apply;
    uint32_t flags;             /* COMPOSITE=1, PREVIEW_ONLY=2, TOP_LEVEL_MENU=4 */
};

struct VpaintPluginV2 {
    uint32_t abi_version;       /* 2 */
    const char* name;
    uint32_t effect_count;
    const VpaintEffectV2* effects;
};
```

- Parameter values passed to `apply` remain a `const float*` array. `BOOL`
  uses `0/1`, `CHOICE` an integer index into `choice_count` labels, and
  `COLOR` a packed sRGB value `0xRRGGBB` (exactly representable in `f32`).
- `EFFECT_FLAG_PREVIEW_COMPOSITE` makes the live preview use the full
  composited document (wallpaper-style) instead of the active layer.
- `EFFECT_FLAG_PREVIEW_ONLY` hides Apply; the effect is a preview-only mode.
- `EFFECT_FLAG_TOP_LEVEL_MENU` adds a generic top-level menu named after the
  plugin. Its entries open the same typed settings/live-preview dialog. No
  descriptor layout changes and no effect on v1 plugins.
- Host validation covers the kind, ranges, choice labels, parameter count,
  unknown flags, strings and null pointers.

## Host UI and live preview

- **Plugins** menu lists dynamic effects.
- Flagged v2 plugins additionally appear beside File/Edit/Image/Layer/Effects/
  Plugins/View/Window/Help; **ASCII Wake** is the bundled example.
- ABI v2 controls are rendered according to their kind: float/int sliders,
  checkboxes, choice combos and sRGB color pickers. ABI v1 parameters remain
  sliders.
- Flagged previews render on the **main canvas** at the real document aspect
  ratio, zoom and pan (source capped at 1280 px). The settings window is
  movable/resizable/scrollable and stays beside the canvas. Closing it restores
  the normal document texture without an undo step. The source composite and
  plugin result are cached and updates are throttled; underlying edits remain
  possible while the preview is open.
- Non-flagged v1 dialogs retain their compact live preview. Composite previews
  show all visible layers; Apply still targets the active bitmap layer.
- Reset/Apply/Cancel/Esc work as before.
  Both v1 and v2 effects use this generic live CPU preview; v1 parameters
  remain plain float sliders.

## Sample plugins

- `plugins/vpaint-plugin-sepia` (ABI v1, "Sepia Sample"): Sepia with
  `Amount` 0–1; alpha unchanged, in-place safe.
- `plugins/vpaint-plugin-v2-preview` (ABI v2, "Preview Sample"): typed
  float/bool/choice/color parameters, composite preview-only flag and
  live-preview contract.
- `plugins/vpaint-plugin-ascii-wake` (ABI v2, "ASCII Wake"): static composite
  wallpaper preview with Shaded/Edges/Hybrid styles, ASCII/Kanji/Katakana/
  Hiragana/Block ramps, measured coverage-band random glyphs, global luma
  ranking, snap/chroma grading, palette edges and the original cyan-capable
  ImageTintHue ink transform. Defaults follow the real Kanji/random profile.
  Style 1/2 structurally ports `convert_array`: BOX analysis resize, quantize/
  label edges, denoise/thin restore, ridge merge/collapse, cell thresholding,
  idealized contour matching, Manhattan glyph SAD and isolate removal.
  It is preview-only and embeds DejaVu/Zen Kaku fonts; no Qt/KWin/Python process.
  Pointer, audio, video, fluid, mosaic and animated shader effects are not part
  of this static renderer. Normal `./install.sh` installs it under
  `$PREFIX/share/vpaint/plugins`; uninstall removes that owned library.
- Build: `cargo build -p vpaint-plugin-sepia` and/or
  `cargo build -p vpaint-plugin-v2-preview`.

## Test

- `tests/qa/tests/plugin_abi.rs` loads the real `.so` files, checks v1
  descriptors/pixels/errors/parameter clamping and the v2 typed descriptor,
  preview flags and apply function.
- `scripts/test-all.sh` builds both sample plugins.
- `tests/qa/tests/ascii_wake_plugin.rs` loads the real ASCII Wake `.so` and
  checks typed descriptors, flags, odd/tiny images, alpha and in-place apply.
- The host's own loader, validation and live-preview tests run in
  `vpaint-app`.

## Security

Native plugins are **fully trusted machine code** with the user's full
privileges. There is no sandbox. Library constructors and the entry function
run before descriptor validation, so validation is robustness checking, not a
security boundary. Install plugins only from sources you trust; faulty or
malicious plugins can crash the process, read/change user files and execute
arbitrary code. `apply` error codes are handled, but cannot contain native code.

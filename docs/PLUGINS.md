# Native Effect Plugins (ABI v1, v1.46)

## Loading Plugins

- Directory: `$XDG_DATA_HOME/vpaint/plugins` or
  `~/.local/share/vpaint/plugins`
- Files: `*.so`, loaded at startup via `libloading`
- A plugin exports:
  ```c
  const VpaintPlugin* vpaint_plugin_entry(void);
  ```
- ABI v1 (`ABI_VERSION = 1`): `PluginDesc`, `EffectDesc`, up to 4
  `ParamDesc` (name, min/max, default, step), `apply(in,w,h,params,n,out)`
  with straight RGBA8 and return 0 = OK
- Host validates ABI, NUL/UTF-8 strings, bounds (`min<=max`, default in
  range, `step>0`), effect/parameter count; parameters are clamped to
  min/max, NaN/Inf → default
- UI: **Plugins** menu with dynamic effects, generic dialog with up to
  4 sliders, Reset/Apply/Cancel/Esc; applied to the active bitmap layer,
  selection masks, one undo step, GPU dirty
- No EffectPreview for plugin effects (CPU)
- Native plugins are **fully trusted machine code** with the user's full
  privileges. There is no sandbox. Library constructors and the entry function
  run before descriptor validation, so validation is robustness checking, not a
  security boundary. Install plugins only from sources you trust; faulty or
  malicious plugins can crash the process, read/change user files and execute
  arbitrary code. `apply` error codes are handled, but cannot contain native code.

## Sample

`plugins/vpaint-plugin-sepia` (cdylib, "Sepia Sample"):

- Effect "Sepia", parameter "Amount" 0–1
- Sepia matrix, alpha unchanged, in-place safe
- Build: `cargo build -p vpaint-plugin-sepia`
- Artifact: `target/debug/libvpaint_plugin_sepia.so`

## Test

`tests/qa/tests/plugin_abi.rs` loads the real `.so`, checks descriptors,
sepia pixels/amount/alpha/in-place, error cases (ABI 99, missing symbol,
garbage) and host clamping. `scripts/test-all.sh` builds the sample as its own
step.

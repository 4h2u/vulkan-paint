# Native Effect Plugins (ABI v1, v1.46)

## Plugin laden

- Verzeichnis: `$XDG_DATA_HOME/vpaint/plugins` bzw.
  `~/.local/share/vpaint/plugins`
- Dateien: `*.so`, laden beim Start via `libloading`
- Ein Plugin exportiert:
  ```c
  const VpaintPlugin* vpaint_plugin_entry(void);
  ```
- ABI v1 (`ABI_VERSION = 1`): `PluginDesc`, `EffectDesc`, bis zu 4
  `ParamDesc` (Name, min/max, Default, Step), `apply(in,w,h,params,n,out)`
  mit straight RGBA8 und Rückgabe 0 = OK
- Host validiert ABI, NUL/UTF-8-Strings, Grenzen (`min<=max`, Default im
  Bereich, `step>0`), Effekt-/Parameterzahl; Parameter werden auf
  min/max geklemmt, NaN/Inf → Default
- UI: Menü **Plugins** mit dynamischen Effekten, generischer Dialog mit bis zu
  4 Slidern, Reset/Anwenden/Abbrechen/Esc; Anwendung auf aktive Bitmap-Ebene,
  Selection maskiert, ein Undo-Schritt, GPU-Dirty
- Kein EffectPreview für Plugin-Effekte (CPU)
- In-Process-Risiko: fehlerhafte Plugins können den Prozess beeinflussen;
  Loader validiert Deskriptoren, `apply`-Fehlercodes werden behandelt

## Sample

`plugins/vpaint-plugin-sepia` (cdylib, „Sepia Sample“):

- Effekt „Sepia“, Parameter „Amount“ 0–1
- Sepia-Matrix, Alpha unverändert, in-place sicher
- Build: `cargo build -p vpaint-plugin-sepia`
- Artefakt: `target/debug/libvpaint_plugin_sepia.so`

## Test

`tests/qa/tests/plugin_abi.rs` lädt das echte `.so`, prüft Deskriptoren,
Sepia-Pixel/Amount/Alpha/In-Place, Fehlerfälle (ABI 99, fehlendes Symbol,
Garbage) und Host-Clamping. `scripts/test-all.sh` baut das Sample als eigenen
Schritt.

# Testen — Vulkan Paint

Diese Datei beschreibt Testebenen, Befehle, Voraussetzungen, erwartete Ergebnisse
und bekannte Grenzen des Workspace. Sie ist die verbindliche QA-Referenz für
`task-12` (Grundgerüst), `task-18` (Effekte), `task-23` (Blur/Selection-Combine),
`task-27` (Layer-/Canvas-Operationen), `task-32` (Levels/Posterize/Feather/Magic Wand),
`task-36` (Canvas-Resize/Rotation), `task-41` (Pixelate/EdgeDetect/Threshold),
`task-46` (Noise/Sharpen/Emboss), `task-50` (Shapes/Text), `task-56` (Layer-Gruppen),
`task-59` (Settings/MRU/Clipboard), `task-63` (Canvas-Fill/Layer-Transformationen), `task-67` (Gradient-Tool),
`task-70` (Effekt-Vorschau), `task-75` (Curves), `task-80` (Glow),
`task-83` (neue Bildformate), `task-87` (Clone Stamp), `task-92`
(Oil Paint/Kuwahara), `task-95` (Bild als Ebene importieren), `task-100` (Motion Blur/Pencil Sketch), `task-104` (Selection-Invert/Copy-Merged), `task-107` (DDS-Export), `task-111` (History-Labels/Verlauf), `task-116` (Hue/Saturation), `task-120` (PDF-Export), `task-124` (Ebenen-Transform Rotation/Zoom), `task-127` (Settings-Persistenz/Checkerboard), `task-130` (JPEG XL), `task-133` (Ebenen-Thumbnails), `task-136` (AVIF-Export), `task-139` (Text-Formatierung), `task-142` (Move Selected Pixels), `task-145` (Farbwahl HSV/Hex/Palette), `task-148` (GPU-Layer-Cache), `task-152` (Dirty-Rect-Uploads), `task-155` (Grid/Lineale), `task-158` (Linux-Packaging), `task-163` (DPI) und den Integrationslauf
(`task-14`).

## Testebenen

| Ebene | Ort | Inhalt |
|---|---|---|
| Unit-Tests der Crates | `crates/*/src/**` (`#[cfg(test)]`) | ICC/lcms2-Anbindung (color), Layer-Gruppen/Settings-MRU-Clipboard/Undo-Limit/Checkerboard/Grid-Lineale/DPI-Dialog/Layer-Properties-Bildinfo/Linux-Packaging/Text-Formatierung/Effekt-Vorschau/Import-als-Ebene/Ebenen-Transform-UI/Ebenen-Thumbnails/Move-Selected-Pixels/Farbwahl/Partial-Upload-Recte (app), Blend/Effects/Gauß-Blur/Levels/Posterize/Selection+Combine/Invert/Copy-Merged/Feather/MagicWand/Layer-/Canvas-Ops/CanvasAnchor/freie Rotation/DPI/Ebenen-Transform/Brush/History+Labels/Document (core), Bild-/Projekt-(DPI)/PDF-IO (io, inkl. TGA/TIFF/QOI/DDS-Export+DXT/AVIF/JXL/AVIF-Tools), wgpu-Compositor+Layer-Textur-Cache+Dirty-Rect-Uploads, GPU-Effekt-/Blur-/LUT-/Neighborhood-Pipeline und Readback (gpu) |
| Cross-Crate-Integrationstests | `tests/qa/` (eigenes Cargo-Paket `vpaint-qa`) | Layer-Blend/Undo/Gruppen (Tree, active_path, Projekt v2), Selection/Brush/Combine/Feather/Magic Wand, Shapes (Rect/Ellipse/Line)/Gradient/Text-Tool, Merge Down/Crop/Rotate/Flip/Resize, Canvas-Anchors/freie Rotation + Fill, aktive-Ebene-Rotation/Flip, PNG- und `.vpaint`-Roundtrip, CPU-Effekte/Blur/Levels/Posterize/Pixelate/EdgeDetect/Threshold/Noise/Sharpen/Emboss + Masken, GPU-vs-CPU-Effekt-/Blur-/Levels-/Posterize-/Pixelate-/Edge-/Threshold-/Noise-/Sharpen-/Emboss-Parität (headless Vulkan), Fehlerfälle |
| Headless-GPU-Nachweis | `scripts/headless-gpu-check.sh` | `vulkaninfo --summary`, Vulkan-Loader/ICD, Adapter/Backend, `cargo test -p vpaint-gpu` (Compositor, Effekt- und Blur-Parität) |
| Gesamtlauf | `scripts/test-all.sh` | fmt, check, Sample-Plugin-Build, Workspace-Tests, QA-Suite, optional clippy + GPU-Check |

Es gibt **keinen** automatisierten GUI-End-to-End-Test: eframe/egui braucht ein
Display und echte Eingaben. Der GPU-Pfad wird stattdessen headless (Compute,
ohne Surface/Swapchain) getestet; die App selbst wird per manuellem Smoke-Test
geprüft (siehe unten).

## Voraussetzungen

- **Rust 1.98.1** — wird über `rust-toolchain.toml` gepinnt (rustup-kompatibel).
  Benötigte Komponenten: `rustfmt`, `clippy` (beide im Toolchain-File gesetzt).
- **Vulkan-Loader + ICD**: `libvulkan.so.1` und mindestens ein ICD-Manifest unter
  `/usr/share/vulkan/icd.d/`. Getestet mit Mesa **RADV** auf einer AMD Radeon 780M
  (Phoenix, integrated). Für andere GPUs genügt ein passender Mesa-/Hersteller-Treiber.
- **`vulkaninfo`** aus `vulkan-tools` — optional, aber empfohlen; ohne das Tool
  läuft der Check mit einer Warnung weiter.
- **Kein Display nötig.** Alle automatisierten Tests laufen headless
  (`DISPLAY`/`WAYLAND_DISPLAY` ungesetzt ist der Normalfall). Für `cargo run -p
  vpaint-app` wird X11 oder Wayland benötigt.
- Netzwerk wird zur Laufzeit nicht benötigt; der erste Build lädt die
  crates.io-Abhängigkeiten des Workspace.

## Befehle

| Ziel | Befehl |
|---|---|
| Workspace-Tests (Unit + Integration, alle Targets) | `cargo test --workspace --no-fail-fast` |
| Nur ein Crate | `cargo test -p vpaint-core` / `-p vpaint-io` / `-p vpaint-gpu` |
| QA-Integrationstests (Core+IO+Effekte+GPU) | `cargo test --manifest-path tests/qa/Cargo.toml --target-dir target --no-fail-fast` |
| Nur GPU-Effekt-Parität (headless Vulkan) | `cargo test --manifest-path tests/qa/Cargo.toml --target-dir target --test effects_gpu -- --nocapture` |
| App-private Logik (headless) | `cargo test -p vpaint-app settings` / `… clipboard` / `… recent` / `… text` / `… preview` / `… curves` / `… import` / `… invert` / `… copy_merged` |
| Format prüfen | `cargo fmt --all -- --check` |
| QA-Paket formatieren | `cargo fmt --manifest-path tests/qa/Cargo.toml` |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` |
| Headless-Vulkan-Nachweis | `scripts/headless-gpu-check.sh` |
| Nur Adapter-Info, keine Tests | `scripts/headless-gpu-check.sh --info-only` |
| Gesamter QA-Lauf | `scripts/test-all.sh --with-gpu --clippy` |

`--no-fail-fast` ist wichtig: `cargo test --workspace` bricht sonst nach dem
ersten fehlschlagenden Test-Target ab und verschweigt die restlichen Ergebnisse.

### QA-Paket `tests/qa`

Das Root-`Cargo.toml` ist ein virtuelles Workspace-Manifest ohne eigenes
`tests`-Paket; Integrationstests am Repo-Root würden von Cargo nicht kompiliert.
Deshalb liegt die QA-Suite in einem **eigenständigen Paket** (`vpaint-qa`,
eigene `[workspace]`-Sektion, eigenes `Cargo.lock`). Vorteile: keine Änderung am
Root-Manifest nötig, QA-Suite kann unabhängig von Worker-Crates laufen, und sie
greift nur über die öffentlichen APIs von `vpaint-core`/`vpaint-io`/`vpaint-gpu` zu.
`--target-dir target` teilt sich den Build-Cache mit dem Root-Workspace.
Die GPU-Effekt-Paritätstests brauchen `wgpu`/`pollster` (dev-dependencies) und
brauchen einen nutzbaren Vulkan-Adapter; ohne Adapter geben sie die Ursache auf
stderr aus und kehren früh zurück (Skip statt False-Negative).

| Datei | Geprüfter Bereich | Tests |
|---|---|---|
| `tests/core_blend_layers.rs` | `blend_over`-Referenz für alle 14 `BlendMode`s inkl. Transparenz-/Alpha-Regeln, Layer-Operationen (add/remove/move/duplicate/flatten), Composite-Reihenfolge/Opacity/Visibility, Snapshot-Tiefe, Serde-Schema der BlendModes | 20 |
| `tests/blend_modes_extra.rs` | Sechs neue BlendModes (ColorBurn/ColorDodge/Reflect/Glow/Negation/Xor): Katalog 14/`COUNT`/IDs 0…13/`from_shader_id(14)=None`/Labels+Display; Serde snake_case aller 14 + unbekannter Name; unabhängige `blend_channel`-Referenz über 8×8-Wertegrid je Modus, Grenzfälle (Burn s=0→0, Dodge/Reflect s=1→1, Glow b=1→1, Negation/Xor symmetrisch/Clamp, NaN/Inf); Alpha-/Opacity-Vertrag aller 14 (transparenter Backdrop/Basis, α-Formel, 8-Bit-Wrapper==f32); Projekt-Roundtrip aller 14 inkl. On-Disk-`blend_mode`-Namen + Gruppen; UI-ComboBox-Quelle (`ALL`, eindeutige Labels) | 7 |
| `tests/effects_bw_median.rs` | BlackAndWhite/MedianBlur CPU-Referenz: B&W unabhängige Gewichts-Referenz (`sum=red+green+blue`, `sum<=EPSILON`→Rec.601-Fallback, `v=clamp((R·red+G·green+B·blue)/sum)`, RGB=v, Alpha exakt) **byte-exakt** über Größen/Gewichte inkl. NaN/Clamp; Referenzen (200,100,50) Default→124, (1,0,0)→200, (2,1,1)→138, (0,0,0)→124, Grau bleibt 128, nie Identity; MedianBlur unabhängige Median-Referenz (`(2r+1)²`-Fenster, edge-repeat, Per-Kanal-u8-Median Index len/2, Alpha der Quelle) **byte-exakt** über Größen/Radien (0→1, clamp 1…5, 100→5), Flat byte-exakt, 5×5-Einzelimpuls radius1–3 komplett schwarz, 3×1-Beispiel, nie Identity; Mode 35/36/Label/Serde, Dispatch ohne Input-Mutation | 4 |
| `tests/effects_bulge_twist.rs` | Bulge/Twist CPU-Referenz: unabhängige inverse-/Rotations-Sampling-Referenz (Zentrum `((w−1)/2,(h−1)/2)`, `half_diag`, `r=dist/half_diag`, Nearest mit `+1e-4`-Bias + Clamp, **RGBA des Samples inkl. Alpha**) **byte-exakt** über Größen/Amounts −1…1/Angles −360…360 inkl. NaN/Inf/Clamp; Flatbild/1×1 byte-exakt; Zentrum unverändert; Bulge −1 (5×5 rot/ blau) → Nicht-Ecken rot, Ecken blau; Twist 120° → Ecken unverändert; Alpha-Sampling/Determinismus; Identities (amount/angle 0; Bulge-NaN identity, Twist-NaN→30 nicht), Konstanten/Bias, Mode 33/34/Label/Serde, Dispatch ohne Input-Mutation | 5 |
| `tests/effects_radial_zoom.rs` | RadialBlur/ZoomBlur CPU-Referenz: unabhängige 16-Sample-Referenz (Zentrum `((w−1)/2,(h−1)/2)`, `t=k/15`, Radial-Rotation `(cos,sin)`/Zoom `1−t·amount`, Nearest mit `+1e-4`-Bias + Clamp, **RGBA-Mittel inkl. Alpha**, `from_f32`) **byte-exakt** über Größen/Angles 0…360/Amounts 0…1 inkl. NaN/Inf/Clamp; Flatbild/1×1 byte-exakt; Zentrumspixel unverändert; Alpha-Mittel (Checkerboard → Zwischenwerte, nicht byte-erhaltend), Determinismus; Identities angle/amount≤0; Sanitizer/Konstanten, Mode 31/32/Label/Serde, Dispatch ohne Input-Mutation | 5 |
| `tests/effects_laplacian_directional.rs` | Additive Effekte CPU-Referenz: **SharpenLaplacian** unabhängige 4-Nachbar-Laplacian-Referenz (`c+amount·(4c−l−r−u−d)`, edge-repeat) byte-exakt über Größen/Amounts inkl. NaN/Inf/Clamp 0…10; 5×5 grau128+weiß Mitte → Mitte 255, Nachbar 1 @1 / 65 @0.5, Flat byte-exakt, amount≤0 Identity, Alpha exakt; **DirectionalEmboss** unabhängige Richtungs-/Luma-Referenz (`round(cos/sin)`-Offset, 0…255-Luma, Grau) byte-exakt über Größen/Angles 0…360/Strengths 0…10 inkl. NaN/Inf/Clamp; Graukeil angle0 `[64,0,0,1,65]`, angle180 `[192,255,255,255,191]`, angle90 128; Flat→128er Grau, 1×1→128 mit Alpha, nie Identity; Old-Serde `sharpen`/`emboss` unverändert | 5 |
| `tests/effects_outline.rs` | Outline CPU-Referenz: unabhängige Kreis-Dilatations-/Compose-Referenz (`dx²+dy²<=width²`, edge-repeat, Max-Filter; `outline_alpha=clamp(dilated·color.a/255)`, Source-over) **byte-exakt** über Größen/Widths (0…64)/Farben inkl. α0/128; 7×7-Referenz: weißes Pixel (3,3), width1 rote 4-Nachbarn α255, Diagonalen α0 (Kreis), Zentrum weiß; width3 (5,5) Kontur, (6,4) außerhalb; color.a128 → Kontur-α127/128; halbtransparente Quelle α128 + rote Outline → Zentrum α≈192/r255; Flat opak/transparent/1×1/leer unverändert; nie Identity (width0→1), Sanitizer 1…64, Mode 28/Label/Serde; **Alpha-Compose-Exception** | 5 |
| `tests/effects_drop_shadow.rs` | DropShadow CPU-Referenz: unabhängige Pipeline (Alpha-Maske → `gaussian_blur` → Offset → `alpha=clamp(blurred·opacity·color.a/255)` → Source-over-Shadow) **byte-exakt** über Größen/Offsets (−3…4096)/Radius (0…64, NaN)/Opacity (0…1, NaN)/Farben inkl. α0/128; 7×7-Referenz (Quelle unverändert, Schatten `(0,0,0,255)` bei (4,3), sonst α0; Opacity 0.5 → 127/128; color.a128 → 63/64; getönter Schatten); semi-transparente Komposition α≈192; Flatbild/transparent/geclippt unverändert; Identity byte-exakt (`radius<0.5 && opacity<=0`), Sanitizer, Mode 27/Label/Serde; **Alpha-Exception** (Compose ändert Alpha) dokumentiert/getestet | 5 |
| `tests/effects_ink_clouds.rs` | InkSketch/Clouds CPU-Referenz: unabhängige Sobel-Referenz (Rec.601-Luma, edge-repeat, `mag/4·strength`, `c·(1−edge)`, Alpha exakt) über 4 Größen × Strengths inkl. NaN/Clamp; Flat byte-exakt/Identity bei strength≤0; 4×2-Rot/Weiß-Kante (Edge ≈75–77 bei 1, ≈164–168 bei 0.5, Seiten unverändert); Clouds: Hash-Referenzwerte exakt, eigene 4-Oktaven-von-Neumann-fBm-Referenz (`clouds_value`-Gleichheit), Scale-Clamp 0≡4/1000≡256/NaN≡64, Grau/Alpha/Determinismus/Seed-/Scale-Variation, RGB-Eingabe ignoriert; Dispatch/Feld-/Serde-Contract | 6 |
| `tests/history_memory.rs` | History-Speicherlimit: unabhängige Größen-Schätzung (`snapshot_bytes` = 128 + Name + 8·Pfad + Σ Layer(128+Name+Surface+rekursive Kinder) + Auswahl(64+w·h)), Referenzwerte 286 B (1×1) / 346 B (4×4), Deltas für Name/Layer/Auswahl/Gruppenkind/Pfad +8; `memory_usage==snapshot_bytes`; Byte-Limit: **erst komprimieren** (Deflate Level 1), dann evictieren, min. 1 Eintrag bleibt; Invarianten `memory_usage<=Limit` bzw. `len==1`, `compressed_count>=1`, neueste Labels/Undo/Redo erhalten; Limit 0 = unbegrenzt (keine Kompression), Anheben dekomprimiert nicht, Count+Byte unabhängig, Redo zählt in Usage und wird nur durch neuen `record` gelöscht; Settings-Clamp 64…8192 MiB (Default 1024) und UI-Text „x.x MiB / Limit“ bzw. „/ unbegrenzt“ | 9 |
| `tests/effects_color_balance_tone.rs` | ColorBalance/HighlightsShadows CPU-Referenz: ColorBalance unabhängige Kanal-Referenz (`r'=clamp(r+0.2·cr)`, g/mg, b/yb; Komponenten −1…1 NaN→0) **byte-exakt** über Muster/Komponenten inkl. NaN/Inf/Clamp; Schwarz+1→(51,0,0), Grau128 ±1→179/77, Weiß+1 unverändert, Alpha exakt; HighlightsShadows unabhängige Rec.601-Referenz (`delta=shadows·0.5·(1−luma)²−highlights·0.5·luma²`, `c'=clamp(c+delta)`, Alpha exakt) **byte-exakt** über Muster/Komponenten inkl. NaN/Inf/Clamp; Schwarz shadows1→128/highlights1→0, Weiß highlights1→128/shadows1→255, Grau128 shadows1→160/highlights1→96, Rampe; Identities alle 0 (NaN intern 0 ⇒ no-op), Mode 41/42/Label/Serde, Dispatch ohne Input-Mutation | 3 |
| `tests/effects_fractals.rs` | JuliaFractal/Mandelbrot CPU-Referenz: unabhängige Mapping-/Iterationsreferenz (Zentrum `((w−1)/2,(h−1)/2)`, `scale=min(w,h)/2`; Julia `z0=(p−centre)/scale/zoom`, `c=0.7885·(cos,sin angle)`, Iterationen 16…256/0→64; Mandelbrot `c=center+(p−centre)/scale/zoom`, `z=0`, 128 Iterationen; Escape `|z|²>4` → `step+1`, sonst Iterationen; Grau=`escape/iterations`, RGB=grau, Alpha Quellpixel) über Größen/Zooms/Angles/Iterationen/Center inkl. NaN/Inf/Clamp; Referenzen Mandelbrot 1×1: (−0.5,0)/(0,0)/(−2,0)→255, (2.5,0)→2, (1.5,0)→4, (0.5,0)→10; Julia-Zentrum zoom-unabhängig; FMA-/Grenz-Caveat: ±2 Graustufen an der `|z|²=4`-Grenze möglich; Identities nie, Alpha exakt, Mode 43/44/Label/Serde, Dispatch ohne Input-Mutation | 4 |
| `tests/effects_fragment_tile.rs` | FragmentBlur/Tile CPU-Referenz: FragmentBlur unabhängige Offset-Referenz (Original + `fragments` Kopien, Winkel `rotation+k·360/fragments`, Offset `distance`, nearest+Bias+clamp, **RGBA-Mittel inkl. Alpha**) **byte-exakt** über Größen/fragments 0…50/distances/rotations inkl. NaN/Inf/Clamp; 9×9 schwarz+rotes Zentrum f2/d2 → (85,0,0,255), f4 → (51,0,0,255), distance0 Identity, Flat byte-exakt; Tile unabhängige Pinta-Displacement-Referenz (`scale=PI/tile_size`, `I=sign·intensity²/10`, `dx=I·sin((x·cosθ+y·sinθ)·scale)`, `dy=I·sin((−x·sinθ+y·cosθ)·scale)`, nearest+Bias+clamp, RGBA gesampelt) **byte-exakt** über Größen/Sizes 0…2000/Intensitäten/Rotationen inkl. NaN/Inf/Clamp; 0≡40, 1000≡200, NaN→8/30, intensity0 Identity, Flat byte-exakt; Alpha-Sampling/-Mittelung, Determinismus, Mode 39/40/Label/Serde, Dispatch ohne Input-Mutation | 3 |
| `tests/effects_surface_redeye.rs` | SurfaceBlur/RedEyeRemoval CPU-Referenz: SurfaceBlur unabhängige Luma-Fenster-Referenz (`luma255=255·luma`, `(2r+1)²`-Fenster edge-repeat, Nachbar bei `|Δluma|<=threshold` inkl. Zentrum, RGB-Mittel, Alpha exakt) **byte-exakt** über Größen/Radien 0…5/threshold 0…255; Referenzen 5×5-Impuls r1/th255 → Zentrum 28, r2 → 10, threshold0 Impuls unverändert, 3×1-Grau 100/110/100 th10 → 103 / th9 → 110, Flat byte-exakt; RedEye unabhängige Redness-Referenz (`(R−max(G,B))/255`, Schwelle 0.15, `t=clamp((redness−0.15)/0.85)·amount`, `R'=R(1−t)+((G+B)/2)t`, G/B/Alpha exakt) **byte-exakt** über Muster/Amounts inkl. NaN/Clamp; Referenzen (200,50,50) a1→123/a0.5→161, (200,100,50)→164, (145,100,100)→144, (138,100,100) unverändert; Identities (SurfaceBlur nie, RedEye amount≤0), Mode 37/38/Label/Serde, Dispatch ohne Input-Mutation | 4 |
| `tests/history_compression.rs` | Komprimierte History/Codec: `SNAPSHOT_CODEC_VERSION=1`, Codec-Roundtrip komplexer Dokumente (Gruppen/Kinder, Namen/IDs, Visibility/Opacity/Blend, Surface-Bytes, DPI, Name, `active_path` inkl. Kind, Selection-Coverage) byte-genau und deterministisch; Encoded-Größen 1×1=105 B/32×32=4197 B; leere/Garbage/Truncation an vielen Präfixen/Trailing-Byte → `None` ohne Panik; Kompression **vor** Eviction (32×32: plain 3×4378 B → komprimiert <Limit), `compressed_count`, `memory_usage==snapshot_bytes`, Undo/Redo dekomprimieren transparent/Labels; winzige Limits 1×1 → 83 B, Anheben/0 dekomprimiert nicht, ohne Limit `compressed_count()==0`; UI-Text „N komprimiert“/MiB-Anzeige | 5 |
| `tests/history_navigation.rs` | History-Navigation (Mehrfach-Undo/Redo per Panel-Klick): Klick-Mapping Eintrag `i` → `i+1` Schritte; Multi-Step-Undo/Redo bis zum erwarteten Zustand inkl. Restore + Label-Wanderung, `undo_label`/`redo_label`; kein neuer Eintrag (Undo+Redo-Anzahl konstant); neuer Record nach Jump löscht Redo; `steps=0`/leerer Verlauf/Overshoot = No-op mit erwartetem `performed`; Jumps transparent über komprimierten Einträgen (Restore/Labels/Counts); headless App-`jump_history`-Tests (`cargo test -p vpaint-app jump_history`, 2 Tests) grün | 5 |
| `tests/recolor_tool.rs` | Recolor-Tool (16): Tool-Metadaten (`COUNT=16`, ALL, Label/Shortcut R/serde, `is_paint`, eindeutige Shortcuts/Labels; Blend/Effekt-Counts unverändert); `recolor_matches` = max. Per-Kanal-Distanz über **R,G,B,A** ≤ Tolerance (0 = exakt inkl. Alpha, 1/2/5/255-Grenzen, Symmetrie); Stamp: Treffer→RGB-Lerp Richtung Zielfarbe, **Alpha unverändert**, Dirty-Rect exakt nur geänderte Pixel, Tolerance-0 nur exakte Farbe (+1-Kanal/Alpha bleiben), Tolerance 2 zieht Nachbarn mit; Selection (Rect/Fractional-128) + Falloff/Opacity-0.5-Lerp, Opacity 0/kein Treffer → None; Line: Endpunkte, kontinuierlich, überspringt Non-Matches, dicker Band; leere/0-Größen/Clipping → None ohne Panik | 7 |
| `tests/pdn_import.rs` | PDN via `jflib-img-pdn` (QA baut Fixtures unabhängig mit `img_pdn::encode`): Import 1/2/3 Ebenen (Reihenfolge bottom-up, BGRA→RGBA/Alpha exakt), Namen (UTF-8)/Opacity (u8/255)/Visible/**alle 14 PDNB-Blendmodes**/DPI (inch, cm→×2.54, pixel→96)/ICC (sRGB-Identität ≤1 LSB, korruptes Profil → Pixel unverändert); Export-Roundtrip 1/2/3 Ebenen inkl. Metadaten/DPI/Pixel, Gruppen werden via `render_layers()` gerendert; `save_project(.pdn)`-Routing, `save_image`-Export-Ablehnung, `load_image`/`load_project`-Routing; atomarer Overwrite ohne Temp-Dateien; korrupte Dateien → `PdnDecode` (negativer jflib-Code), fehlende → `ReadFile`, sparse >1 GiB → `PdnTooLarge`, 16385 px → `DimensionTooLarge`; NUL-Namen saniert | 10 |
| `tests/layer_properties_info.rs` | Layer Properties/Bild-Info: Namens-Sanitizing (Trim, Leer/Whitespace/NBSP→None, 128 **Zeichen** inkl. Multibyte, innere Spaces erhalten), Dialog-Defaults (leerer Pfad/Name, sichtbar, 100 %, Normal) und `from_layer`-Kopie; Apply aller vier Felder als **ein** History-Snapshot + Undo/Redo atomar, unveränderte Werte/leerer Name = No-Op; Opacity-Clamp 0…1, NaN→1 (Layer ignoriert NaN); Gruppen: Eigenschaften nur am Gruppenknoten (Kinder unverändert), Kind-Pfad editierbar, Gruppen-Metadaten-Projektroundtrip; Bild-Info read-only: Maße/Auflösung/Ebenen (Top-Level+gesamt)/Aktiver Pfad/Auswahl (keine/leer/rect)/GPU-Backend, DPI-/Pfad-Formatierung, Doc wird nicht mutiert | 8 |
| `tests/core_history.rs` | Undo/Redo-Kette, Redo-Invalidierung bei neuem Edit, History-Limit/Eviction, Default-Limit 64, Canvas-/Selection-Restore, `clear` | 8 |
| `tests/core_selection_brush.rs` | Rect-/Ellipse-/Polygon-Selection, Subtract/Invert, Brush-Kontinuität (horizontal/diagonal), Selection-Clipping, Erase/Opacity/Falloff, `fill_area`, Tool-Enum, `Document::paint_stroke` | 19 |
| `tests/io_roundtrip.rs` | PNG-Roundtrip (verlustfrei für sichtbare Pixel), Export = Composite, Format-Erkennung am Inhalt, `.vpaint`-Roundtrip inkl. Layer-Metadaten und aller 14 BlendModes, JSON-Schema v1, atomares Schreiben, Fehlerfälle (fehlende Datei, korruptes PNG, falsche Version, leeres Projekt, kaputtes Base64, Nicht-PNG-Layer, Layer-Größenmismatch, Dimensions-/Byte-Budget) | 21 |
| `tests/effects_auto_level.rs` | Auto Level CPU-Referenz: `auto_level_channel_stats` (min/max normalisiert, RGB-Reihenfolge, Alpha ignoriert, leere Surface → `[(0,1);3]`), Streckung `(c−min)/(max−min)` mit Referenz (10,0,50),(100,128,50),(200,255,50) → (0,0,50),(121,128,50),(255,255,50), Graukeil 100/150/200 → 0/128/255, Flatbild/1×1 unverändert, **1-Stufen-Spanne 100/101 → 0/255** (8-Bit-Vergleich), kanalunabhängige Spannen, Alpha byte-exakt, `apply_effect`-Dispatch, `AUTO_LEVEL_MIN_SPAN=1/255`, Modus 23/Serde/nie Identität | 5 |
| `tests/effects_vignette.rs` | Vignette CPU-Referenz: unabhängige Faktor-Formel (`nx/ny`, `d/FRAC_1_SQRT_2`, `radius>=1`-Sonderbranch, `t=clamp((d−radius)/(1−radius))`, Smoothstep `t²(3−2t)`, `factor=1−amount·falloff`) über 4 Größen × Amount/Radius-Raster; 9×9-Referenzen (amount1/r0 → Zentrum 255/Ecke 9/Kantenmitte 79, r0.5 → 255/32/213, amount0.5/r0 → Ecke 132, r1 unverändert, 1×1 unverändert); RGB-Skalierung + Alpha byte-exakt (auch Alpha 0), Zentrum heller als Kante als Ecke, größerer Radius heller; Identity=amount 0 (NaN→0), Sanitizer/Defaults, `apply_effect`-Dispatch, Modus 24/Label/Serde, `from_mode_id(COUNT)=None` | 4 |
| `tests/effects_cpu.rs` | `EffectSpec`-Metadaten/Serde-Schema (**23** Varianten inkl. Curves/Glow/Oil Paint/MotionBlur/PencilSketch/HueSaturation/**Exposure/TemperatureTint/Desaturate/InvertAlpha**), Formeln für Invert/Grayscale (Rec. 601)/Sepia/Brightness-Contrast/Levels (LUT)/Posterize (LUT), Alpha-Erhalt, Parameter-Sanitizing (Clamp/NaN/Inf/Swap/Zero-Span/Band-/Block-/Strength-/Level-/Amount-Clamps), `apply_masked` mit voller/leerer/teilweiser/weicher Selection, Maskierung auf Dokument-Layer + Undo, Effekt-Layer im Projekt-Roundtrip | 21 |
| `tests/effects_extra_cpu.rs` | Vier Farb-/Ton-Effekte CPU-Referenz: Exposure `c·2^amount` (Referenz (100,200,50)@1→(200,255,100), ±5 saturiert, −5→(3,6,2), NaN→0, α exakt), TemperatureTint `r·(1+0.3t)`/`b·(1−0.3t)`/`g·(1+0.3tint)` (Referenz (130,128,140)/(70,128,255)/(100,166,200)), Desaturate Rec.601 (124er-Grau, 0.5→(162,112,87), 0/NaN No-op, >1→1), InvertAlpha (0↔255, 128↔127, RGB unverändert, doppelt=Identität, absichtlich nicht α-erhaltend), `apply_effect`-Dispatch, `sanitized`/Serde; alle Helfer crate-root erreichbar (core-Guard `api_contract::effect_helpers_are_exported_at_crate_root`) | 6 |
| `tests/effects_polar_soften.rs` | PolarInversion/Soften CPU-Referenz: unabhängige radiale Inversions-Referenz (Zentrum `((w−1)/2,(h−1)/2)`, `radius2`, `factor=1+(radius2/max(|d|²,1e−6)−1)·amount`, Nearest+Bias+Clamp) **byte-exakt** über Größen/Amounts ±4 inkl. NaN/Inf/100; Flat unverändert, Zentrum+4 Ecken fix, 1×1/leer Clone, +1≠−1, 100≡4/−100≡−4/NaN≡0, radialsymmetrisch bleibt symmetrisch, **Alpha gesampelt** (Checker); Soften: `amount·8` == `gaussian_blur` für 1/0.5/0.25/0.125/0.0625, 0.05 No-op, Flat/1×1/leer unverändert, 100≡1/NaN≡0, **Alpha byte-identisch**; Sanitizer/Konstanten/Mode 48+49/Label/Serde/Identity/NaN/COUNT=50/Dispatch/Determinismus | 3 |
| `tests/effects_reduce_noise.rs` | Reduce Noise CPU-Referenz: unabhängige **luma-weight-Referenz** (Fenster `(2r+1)²` edge-repeat, Zentrum w=1, Nachbar `w=clamp(1−strength·|Δluma255|/255,0,1)`, gewichtetes RGB-Mittel einmal gerundet, Alpha exakt) **byte-exakt** über Größen/Radii 0…100/Strengths 0…100 inkl. NaN/Inf; Referenzen 9×9 RGB100+Zentrum200: r1/s1→**117**, r1/s0.5→**113**, r2/s1→**106**; Kante schwarz/weiß: s1→255 (Kante erhalten), s0.5→~204; Flat byte-exakt; 1×1/leer unverändert; Radius0≡1/100≡5, NaN-strength≡0.5, strength100≡1, −1/0 Identity; Alpha byte-identisch; Sanitizer/Konstanten/Mode 50/Label/Serde/Identity/COUNT=51/Dispatch | 3 |
| `tests/effects_gpu.rs` | headless Vulkan-Parität `GpuEngine::apply_effect` vs. CPU: alle **51** Specs inkl. NaN/Inf/Clamp-Parameter, **Exposure/Desaturate/InvertAlpha ≤1 (gemessen 0 LSB), TemperatureTint ≤1**, Alpha byte-identisch bzw. InvertAlpha exakt 255−α, **DropShadow ≤2 (gemessen 0) mit komponiertem Alpha GPU==CPU, Outline ≤2 (gemessen 0) mit komponiertem Alpha GPU==CPU, Sharpen(Laplacian)/Emboss(Directional) ≤1 (gemessen 1), **RadialBlur/ZoomBlur ≤2 RGB und Alpha ≤2 (Mittelung, gemessen 1), Bulge/Twist ≤0 RGB (bit-exakt) mit gesampeltem Alpha, **BlackAndWhite/MedianBlur bit-exakt (0 LSB), Alpha byte-identisch, SurfaceBlur ≤1 LSB (Luma-Plane) / RedEye 0 LSB mit exaktem Alpha, **FragmentBlur ≤1 LSB / Tile 0 LSB mit gemitteltem/gesampeltem Alpha, ColorBalance/HighlightsShadows ≤1 LSB mit exaktem Alpha, **Julia/Mandelbrot bit-exakt (0 LSB) mit exaktem Alpha (FMA-Grenz-Caveat ≤2 bei |z|²=4), **Lens/Dents bit-exakt (0 LSB) mit gesampeltem Alpha, **Bevel ≤1 LSB (gemessen 1) mit exaktem Alpha; PolarInversion 0 LSB (Alpha gesampelt, Toleranz 2); Soften ≤1 LSB, Alpha exakt, == GaussianBlur-Radius (GPU byte-gleich, CPU-Ref ≤2); Reduce Noise ≤1 LSB mit exaktem Alpha**, Levels/Posterize/Threshold/Noise/Curves/Glow/**MotionBlur/PencilSketch bit-exakt (Toleranz 0)**, **OilPaint/HueSaturation ≤1 LSB** inkl. 256×1-Byte-Ramp und Impuls/Flachgrau, Emboss ≤1/Sharpen ≤2/Pixelate+Edge ≤2 LSB, Noise-Determinismus über GPU-Aufrufe, Größen 1x1…70x5 inkl. 256-Byte-Row-Padding-Grenzen, Alpha byte-identisch, Input unvermutet, ungültige Größen als `GpuError::InvalidSize`, Engine danach weiter nutzbar, maskierte Komposition (Editor-Pfad) | 32 |
| `tests/blur_combine_cpu.rs` | Gauß-Blur: Kernel/Sigma/Radius-Regeln gegen unabhängige Formel-Reimplementierung, exakte Identität bei Radius ≤0/NaN, separable Faltung vs. **unabhängige Referenzimplementierung** (Größen 1x1…70x5, Radien 0…64), Alpha byte-identisch, Impuls-Symmetrie + Edge-Repeat, Radien > Bildgröße, Masken-Komposition, Dokument/Undo. Selection-Combine: alle 5 Modi gegen dokumentierte 8-bit-Coverage-Formeln (Raster 0…255), Rechteck-Shapes, leer/voll, AA-Ellipsen-Kanten, Dimensionsmismatch, Editor-Flow + Undo | 20 |
| `tests/blur_gpu.rs` | headless Vulkan-Parität des separablen Blur-Shaders vs. CPU: Radien 0/0.4/0.5/1/2/2.5/5/12/64 auf 1x1, 3x2, 13x7, 9x9, 70x5 (Pad-Grenzen), Identität bei Radius ≤0/NaN, Uniform-Fläche ohne Randabdunklung (Edge-Repeat), Eckimpuls, Riesenradien auf 2x1, ungültige Größen → `GpuError::InvalidSize`, maskierter Blur-Pfad | 7 |
| `tests/layer_canvas_ops.rs` | Merge Down (Composite-Gleichheit für Normal-Unterlage über alle 14 BlendModes × Opacity-Kombinationen, Formel vs. `blend_over`, Opacity-Baking, Guard-Rejects, gemischte Sichtbarkeit, beide unsichtbar, Identität/Active-Index, Undo), Crop/Crop-to-Selection (alle Layer, Bounds-Clipping, Miss/leer, Selection-Clear, Undo), Rotate 90° CW/CCW + Flip (unabhängige Pixel-Mapping-Referenzen, Dimensions-Swap, Inversen/4×-Identität, Flip×2 = 180°, Undo), Resize Nearest/Bilinear (unabhängige Pixel-Center-/Premultiplied-Referenz, keine dunklen Fransen, Clamps [1, 16384], Same-Size-No-op, alle Layer, Selection-Clear, Undo, Filter-Metadaten), UI-Vertrag headless (UI-Predikat vs. Core-Guard für alle Sichtbarkeits-Kombinationen, Resize-Dialog-Limits) | 26 |
| `tests/feather_magic_wand.rs` | Feather: unabhängige separable-Gauß-Referenz auf der Maske (Radien 0.5…12), Identität bei Radius ≤0/NaN, Symmetrie/weiche Kante, uniforme Masken invariant, Radius-Clamp 64, non-mutating, Undo, weiche Effekt-Maskierung, Selections ephemer (nicht im Projekt). Magic Wand: Metadata/Serde, Contiguous (4-Nachbar) vs. Global, Toleranz = max. Per-Kanal-Distanz inkl. Alpha (Grenzfälle 9/10), Bounds/Out-of-Bounds/leere Surface, binäre Maske, Combine-Integration (Add/Subtract/Intersect/Xor), Editor-Pfad „Wand-Auswahl maskiert Brush-Stroke“ | 15 |
| `tests/canvas_resize_rotate.rs` | CanvasAnchor: Metadata/Serde/Labels (9, row-major), Offset-Formel unabhängig (wachsen/schrumpfen/ungerade Deltas, Center-floor), Resize an allen 9 Ankern gegen unabhängige Referenz, transparentes Padding, Layer-Metadaten, Clamps [1, 16384], No-Op, Undo, UI-No-Op-Regel. Freie Rotation: `rotated_canvas_size`-Formel (0/90/180/270/±/NaN/Inf, 45°/30°, Clamps), exakte 90/180/270-Permutationen, 0/360/NaN = No-Op, 10–300° gegen unabhängige inverse-bilineare Referenz, 45°-Zentrum/transparente Ecken/keine dunklen Fransen, alle Layer, Canvas-Expansion, Selection-Clear, Undo, Doppel-45°-Verhalten | 15 |
| `tests/pixelate_edge_threshold.rs` | Pixelate: Block-Durchschnitt gegen unabhängige Referenz (Größen 5x3…7x5, Block 0/1/2/3/4/8/64), Identität 0/1, Edge-Blöcke mit tatsächlicher Pixelanzahl, Block-Ausrichtung am Ursprung, Alpha byte-exakt, Riesenblock. EdgeDetect: Sobel-Referenz (Luma-Plane, Edge-Repeat) für Größen inkl. 1x1/1x9 und Stärken 0…4/NaN/Inf, uniforme Bilder schwarz, Vertikalkanten-Symmetrie, Stärke-Skalierung. Threshold: Luma-`>=`-Regel inkl. Gleichheits-/1-ULP-Grenze, Level-Clamp/NaN, binäres RGB, Alpha; Maskierung, UI-Identitäts-Skip, Undo | 18 |
| `tests/noise_sharpen_emboss.rs` | Noise: unabhängige wrapping-u32-Hash-Referenz (inkl. u32::MAX-Koordinaten), `noise_unit` in [0,1), Determinismus über Aufrufe + absolute Koordinaten, Monochrom (R=G=B) vs. farbig (Seeds 0/1/2), Amount-Bereich/Clamps (0/NaN = Identität, Delta-Grenzen), Alpha; Sharpen: 3×3-Kernel-Referenz inkl. Edge-Repeat (Größen 5x3…7x5/1x1/1x9, Amounts 0/0.25/0.5/1/2/NaN/Inf/-1/3), Flachbild-Fixpunkt, Amount-Blending, Alpha; Emboss: Kernel/Luma-Referenz, Flachbild → Uniform-Grau, Amount 1 → neutrales Grau, Alpha; Maskierung, UI-NoOp (amount 0), Undo | 19 |
| `tests/shapes_tools.rs` | Shapes: `ShapeStyle`/`ShapeOptions`-Metadaten + Stroke-Clamps, Rect filled/outline (inkl. fraktionaler AA-Innenkante, Outline > Form = gefüllt) gegen unabhängige Overlap-Referenz, Ellipse gegen unabhängige 4×4-Supersampling-Referenz, Linie gegen unabhängige Distanz-zu-Segment-Referenz (Breiten 1/2/3.5, Dot, Diagonale), Clipping/Selection-Masken/Alpha-Blending, Extremkoordinaten/NaN/Inf ohne Panic, Dokument/Undo; Tools: 13er-Enum inkl. Rectangle/Ellipse/Line/Text, `is_shape`/`is_text`, Shortcuts U/O/L/T, Serde-Namen, Dispatch-Mapping der Zeichenwerkzeuge | 22 |
| `tests/layer_groups.rs` | Gruppen: Konstruktion/Flattening verschachtelter Gruppen, rekursive LayerMeta+Serde, Komposition gegen unabhängige rekursive Referenz (alle BlendModes × Opacity × Visibility, versteckte Kinder, leere Gruppen), `render_layers()`-Synthetik (GPU-Contract), add/group/ungroup/move/add-child inkl. Guards, `active_path`-Validierung/Tiefe 2, Snapshot/Undo mit tiefen Kopien, rekursive Canvas-Transformationen (Rotate/Flip/Crop/Resize auf Kinder), Flatten/Merge-Down–Reduktion, Duplicate mit frischen IDs, UI-Enabled-Regeln headless, GPU akzeptiert Gruppen-Dokument | 21 |
| `tests/project_groups_io.rs` | Projekt-v2-Roundtrip (Gruppen-Tree, Metadaten, Pixelverlustfreiheit, Composite), `kind`-JSON-Schema (Layer/Group, flache Kinder), v1-Kompatibilität für gruppenfreie Dokumente, leere/versteckte Gruppen, Ablehnung verschachtelter Gruppen mit Pfad, Child-Fehler (Base64/Nicht-PNG/Größenmismatch), Versionsfehler, atomares Speichern, Undo nach Group/Ungroup | 8 |
| `tests/layer_transform_ops.rs` | Canvas-Fill `resize_canvas_anchored_with_fill` gegen unabhängige Referenz (9 Anker × grow/shrink/odd × Fill-Alpha 0/128/255, Gruppen rekursiv), Fill-Alpha/`TRANSPARENT`-Äquivalenz, Clamps/No-Op/Undo; aktive-Ebene-Rotation 90/180/270 exakt+zentriert, freie Winkel gegen inverse-bilineare Referenz, Group-Guards, Selection-Erhalt, Flip, UI-Enabled-Regel gespiegelt | 13 |
| `tests/gradient_tool.rs` | Gradient (7 Typen): `GradientKind`/`GradientOptions`-Metadaten+Serde (COUNT=7, ALL-Reihenfolge, Labels, alte `linear`/`radial` parsebar), Literal-Referenzzeilen (Linear `[0,64,128,191,255]`, Radial `[255,128,0,128,255]`), unabhängige Referenz für Linear/LinearReflected/Diamond/Radial/Conical/SpiralCW/SpiralCCW (Größen/Richtungen/Farben inkl. Alpha), **t-Referenzzeilen** (Linear 0.5/0/1, Reflected ±2→0.5, Diamond (1,1)→0.5, Radial (3,4)→1, Conical 0.25/0.5/0.75/0, Spiralen .75/.5/0 sowie (2,2) CW≈.8321/CCW≈.4179), 7 paarweise verschiedene Bilder, from==to→Startfarbe, LinearReflected-Symmetrie, Conical-Rotation, Selection-Coverage→Alpha128, from-Pixel Startfarbe, Opaque→Alpha255, 0-Größen, Extremkoordinaten (i32-Overflow-Regression), Tool-Mapping (Shortcut G), UI-Degenerate-Regel | 17 |
| `tests/effect_preview_contract.rs` | Core-Contract der Effekt-Vorschau: Preview-Dimensionen-Regel (max. 256/Aspect/0→0) als Referenz, CPU-Effekte auf bilinear verkleinerter Surface deterministisch, maskierte Vorschau (Selection/None/leer), 0-/1-px-/huge-Inputs panic-frei | 4 |
| `tests/curves_tool.rs` | Curves: 256er-LUT gegen unabhängige piecewise-lineare Referenz (10 Kontrollpunkt-Sets), Spanne-63-Diskriminator x=254, Endpunkt-Clamps, alle 256 auf Rampe, Alpha byte-identisch, Maskierung, Identity-No-Op, Undo | 7 |
| `tests/glow_tool.rs` | Glow: unabhängige Blur+Screen-Referenz (Größen/Radien/Intensitäten inkl. NaN/Inf), Literal-Referenz 51-Grau (r5/i1=92, i2=133), Screen-Tonkurve, Identity/Grenzen/NaN-Intensität, Alpha, Impuls-Halo, Maskierung, Undo, UI-NoOp | 10 |
| `tests/image_formats.rs` | Neue Bildformate: TGA/TIFF/QOI-Roundtrip pixel-/alpha-exakt, DXT-DDS-Fixture, AVIF-Import-Fixture, AVIF-Export tool-aware (avifenc), Content-Detection vs. TGA-Endung, Case-Insensitivity, korrupt/fehlend/Oversize → `IoError`/`DimensionTooLarge`, PNG/WebP/BMP/JPEG-Regression, Projekt-PNG unverändert | 17 |
| `tests/clone_stamp_tool.rs` | Clone Stamp: Offset-Mapping/kein Feedback, unabhängige Dab-Referenz (Radien/Härte/Opacity/Selections/Offsets), Falloff/Opacity, Selection, Source-Alpha, Line-Stamps/Degenerate/OOB, dirty Rect exakt, Extremkoordinaten, Tool COUNT 15/Shortcut S, Undo/leere History-Schritte, UI-Offset-State | 13 |
| `tests/import_layer_contract.rs` | Import als Ebene: Zentrierung/Clipping gegen dokumentierte Offset-Regel (Größen inkl. überdimensioniert/0), ungerade Deltas (Top-Left-Rundung), Einfügen über aktiver Top-Level-Ebene (0/1/2, letzter), Gruppen-Kind aktiv → über Gruppe + Gruppe intakt, Aktivierung, Undo, Namensregeln (Stem/Fallback), Fehlerpfad ohne Doc-Mutation, UI-Entry-Vertrag | 9 |
| `tests/motion_blur_pencil_sketch.rs` | MotionBlur: unabhängige Tap-Referenz (Taps `round(t·cos),round(t·sin)`, Duplikate, Edge-Repeat, RGB-Mittel, Alpha Zentrum) über Größen/Distanzen/Winkel inkl. NaN/Inf; Literal 7x1-Impuls `[0,51,51,51,51,51,0]`, 90°-vertikal, 45°-Diagonale 51/102; Distanz-Rundung half-away/Clamp 64, Identity `distance<0.5`, Winkelperiodizität. PencilSketch: Sobel-Referenz, 4x2-Kante (Kanten 0/flach 255, Strength 0.5 → 128, Strength 0 → weiß), Flatbild weiß, Strength-Clamp, nie Identity. Beide: Maskierung/Undo/Serde | 12 |
| `tests/selection_invert_copy_merged.rs` | Selection-Invert: `inverted()` komplementiert jeden Coverage-Wert (255−v, Receiver unverändert, Involution), Empty↔Full, weiche Kanten bleiben weich, 0-Größe; `Document::invert_selection` (None→Full, komplementiert, stale Maße→Full, immer true, Undo-/History-Contract, Integration mit `apply_masked`); Copy-Merged-Contract (Composite als Quelle, Selection-Bounds + Alpha×Coverage, leere Selection→None, Composite/Doc unverändert) inkl. Ctrl+I/Ctrl+Shift+C-Mapping | 11 |
| `tests/dds_export.rs` | DDS-Export: Header-Validierung (Magic/124-Byte/Flags `CAPS/HEIGHT/WIDTH/PITCH/PIXELFORMAT`/Pitch `w*4`/Mip 0/`DDPF_RGB+ALPHAPIXELS`/FourCC 0/32 bpp/BGRA-Masks/`DDSCAPS_TEXTURE`/128-Byte-Gesamtgröße), BGRA-Top-Down-Payload == Composite; Re-Import Pixel/Alpha/Größe/Name; 1x1/1xN/7x1/5x3/13x2; layered Composite; atomarer Overwrite ohne Temp-Reste; Content-Detection `.dat`; korrupt/truncated/bad-masks/Oversize → `IoError`/`DimensionTooLarge` vor Decode; DXT-Fixture-Regression; Case-Insensitive | 11 |
| `tests/history_labels.rs` | History-Labels: Default-Label „Änderung“, `record_labeled`-Reihenfolge (neueste zuerst), Label-Wanderung Undo↔Redo inkl. gemischter Sequenz, Limit-Trim (alt → weg), `new(0)`→1/Default 64, `set_limit` sofort/≥1, `clear` behält Limit, neuer Record leert Redo-Labels, UTF-8/verbatim-Labels; Headless-Spiegel der Panel-Jumps (Eintrag `i` = `i+1` Schritte, Überlauf stoppt) | 12 |
| `tests/hue_saturation.rs` | Hue/Saturation: `rgb_to_hsl`/`hsl_to_rgb` gegen Primär-/Sekundärfarben + Grau (Roundtrip), unabhängige HSL-Referenz über Größen/Parameter inkl. NaN/Inf/Clamp; Literal-Referenzen (Rot+120→Grün, Blau+120→Rot, Rot−120→Blau, Rot sat−1→Grau 128, Rot light±0.5→Weiß/Schwarz, Grau+Sat→Rotstich, Grau hue-only unverändert, **+240 clamp→+180=Cyan**); Identity Early-Return byte-exakt, Sanitizing, Alpha byte-identisch, Maskierung, Undo, Serde/Mode 18/Label | 11 |
| `tests/pdf_export.rs` | PDF-Export (unabhängig geparst): `%PDF-1.4`-Header/EOF, 5 indirekte Objekte, xref-Tabelle mit exakten Objekt-Offsets + Trailer `/Size`/`/Root`, `startxref` == xref-Offset; A4 595.28×841.89, Letter 612×792, ImageSize 1px=1pt (Rand ignoriert); Layout unabhängig (fit+center in Seite−Rand) über Größen/Ränder; Seiten-`/MediaBox`; Content-Stream `q/w 0 0 h x y cm/Im0 Do/Q`; Bild-XObject RGB8/FlateDecode via `flate2`-ZlibDecoder == Composite über Weiß (Alpha-Flattening), 1×1; atomarer, deterministischer Overwrite ohne Temp-Reste; Fehler (Margin NaN/Inf/negativ/zu groß → `InvalidPdfOptions`, ImageSize >14.400pt → `PdfPageTooLarge`, 0-Größe → `InvalidDimensions`, fehlendes Verzeichnis → `WriteFile`) | 10 |
| `tests/layer_transform.rs` | `transform_active_layer`: Identity (0/360/NaN/Inf angle, NaN-Scale) ohne Änderung/History, Winkel-Normalisierung (450/-270==90, NaN/Inf→0), Scale-Clamp 0.01..16; 90/180/270 bei Scale 1 exakt+zentriert (Quadrat/Nicht-Quadrat, andere Layer/Selection unverändert), freie Winkel & Scale 2/0.5/1.25/0.75/3 gegen unabhängige inverse bilineare Premultiplied-Referenz, Kombinationen 6 Winkel × 3 Scales, Zentrum/Ecken/Alpha (keine dunklen Fransen), Group-Guard (Top-Level-Gruppe false, Bitmap-Kind transformiert), 0-Größen, Undo/keine leeren Schritte, UI-Parameter/NoOp-Spiegel | 13 |
| `tests/settings_checker_contract.rs` | Settings/Checkerboard headless: Defaults `undo_limit=64`/`checkerboard=true`/`checker_size=8`, Grenzen 1..256/4..64; Undo-Limit-Anwendung auf `History` (Init + `set_limit` trimm/retain, Slider-Werte 1..256, Reset-Werte); Checkerboard-Zellgröße `clamp(size,1,128)·clamp(zoom,0.01,64)`, min 0,5 px, Monotonie; 2×2-Textur-Parität (diagonal gleich, benachbart verschieden, unabhängig von Zellgröße); Settings-Clamp 4..64 ⊂ Helper-Clamp 1..128 | 6 |
| `tests/jxl_export.rs` | JPEG XL (optional `djxl`/`cjxl`): q90-Gradienten-Roundtrip 64×64 (Magic bare/ISO-BMFF, Größe/Name, max. Δ≤32, Mittel≤6), Alpha exakt (0/1/128/255), 1×1/3×2/7×1/1×5, `.JXL`-Routing case-insensitiv, echte JXL ohne `.jxl` → `UnsupportedFormat` (Extension-Routing, kein Content-Sniff), Fake-JXL → `ExternalToolFailed`, atomarer Overwrite, korrupte Datei/fehlendes Zielverzeichnis → strukturierte `IoError`, keine `.vpaint-jxl-*`-Temp-Reste, PNG/WebP/BMP/TIFF/QOI/TGA unverändert; **Skip mit Grund, falls Tools fehlen** | 8 |
| `tests/layer_thumbnails_contract.rs` | Ebenen-Thumbnails headless: Dimensionen unabhängig (`≤48` lange Kante, Aspect-Rundung, kein Upscaling, beide ≥1, 0-Größen → (0,0); Tabellenfälle 100×50/95×47/1000×1/16384×8192…), 40-px-Display-Box (Aspect exakt außer 1-px-Floor, kein Upscaling), Cache-Quell-IDs == sichtbare Baumzeilen (Gruppen-Composite + Kinder), kollabierte Gruppen verstecken Zeilen, Kinder bleiben gecacht, Stale-Removal beim Refresh, LayerId-Stabilität über Surface-Edits/Undo/Add/Remove, Gruppen-Composite aus `render_layers()` | 9 |
| `tests/avif_export.rs` | AVIF-Export (optional `avifenc`): q90-Gradienten-Roundtrip 32×32 (ISO-BMFF `ftyp`/`avif`-Magic, Größe/Name, max. Δ≤24, Mittel≤6), Alpha lossless (0/1/128/255), 1×1/3×2/7×1/1×5, `.AVIF`-Case-Routing, atomarer Overwrite ohne `.vpaint-tool-*`-Reste, korrupte Datei/fehlendes Zielverzeichnis → `IoError`, AVIF-Import-Fixture + PNG/WebP/BMP/TIFF/QOI/TGA/DDS unverändert; **Skip mit Grund, falls avifenc fehlt** | 7 |
| `tests/text_assets_contract.rs` | Text-Formatierung (Asset-Contract): vier eingebettete DejaVu-Fonts existieren, valider sfnt-Header + Tabellendirectory (cmap/glyf/head/hhea/hmtx/loca/maxp/name in Datei), unitsPerEm/numGlyphs/cmap plausibel, vier Varianten inhaltlich verschieden (FNV-Hash + Größen), Lizenzdatei nennt DejaVu/Bold/Oblique, Style-Slot-Matrix (Regular/Bold/Oblique/BoldOblique) vollständig | 4 |
| `tests/move_selected_contract.rs` | Move Selected Pixels headless: Lift-Formel (floating α=floor(α·cov/255), Base α=floor(α·(255−cov)/255), Farben erhalten, Alpha-Split ≤1 LSB), Bounds-Schnitt/leer/0-Größe → None; Offset-Komposition (Normal-Blend, Zero-Offset=Original, Überlappung/Clipping), Selection-Offset (Coverage-Shift inkl. Canvas-Clipping), Fallback ohne Auswahl (ganze Ebene translatieren/clippen), Commit/Undo-Restore von Pixel+Selection, Shortcut-Konsistenz (Move=M, V ungebunden, Roundtrip/Uniqueness) | 8 |
| `tests/color_picker_contract.rs` | Farbwahl (Spez-Contract, unabhängige Referenz): HSV↔RGB Primär-/Sekundärfarben, Grau/H Schwarz-Weiß, Hue-Wrap 480°/360°/−120°, NaN/Clamps; Roundtrip über >400 RGB-Gitter ≤1 LSB, Alpha separat; Hex `#RRGGBB`/`RRGGBB`/`#RGB`/`RGB` case-insensitiv/trim, Kurzform ×17, Alpha 255, 11 Fehlerformen, Format `#RRGGBB` uppercase + Palette-Roundtrip; Palette 24 deckend/eindeutig inkl. Graurampe; Primär-/Sekundär-Default/Labels | 6 |
| `tests/gpu_layer_cache.rs` | GPU-Layer-Textur-Cache headless (Vulkan): erster Composite lädt alle sichtbaren Layer (3), identischer Composite 0 Uploads über mehrere Frames, 1-Pixel-Änderung = 1 Upload, 2 geänderte Layer = 2, Add = 1/Cache+1, Remove = 0 + Prune, hidden Layer bleiben gecacht (Toggle 0 Uploads, Änderung hidden 0 → sichtbar 1), Canvas-Größenwechsel leert Cache + Re-Upload, Gruppen-Composite = synthetische `render_layers()`-Textur (Kind-Änderung = 1 Upload), unsichtbare/Opacity-0-Layer nicht geladen; `last_layer_uploads`/`cached_layer_count`/`size` | 8 |
| `tests/gpu_partial_uploads.rs` | Dirty-Rect-Uploads headless (Vulkan): Full-Composite-Bytes (3 Layer), Partial 2×3 = 24 B/1 Upload, danach 0 Uploads/0 Bytes, wiederholtes Partial bleibt autoritativ; alle 4 Ecken + OOB/Teil-Clipping (Bytes = geclippte Fläche×4), OOB(-5,-3,9,8)→4×5; unbekannte ID/Gruppe/fehlender Cache/Größenwechsel → Full-Fallback, leer/komplett außerhalb → Full-Pfad bei geänderter Surface; geänderter nicht-deklarierter Layer = Full-Upload im selben Pass; Cache-Count stabil | 8 |
| `tests/dirty_rect_ui_contract.rs` | UI-Dirty-Rect-Contract headless: Same-Layer-Rects → Bounding-Box-Union (überlappend/adjacent/disjoint), `take()` konsumiert; leere/fehlende Rects ignoriert, Ebenenwechsel ersetzt Akkumulation, nur Top-Level-Bitmaps aktivieren Partial (Gruppe/Kind deaktivieren), `clear`; Canvas-Clipping → Byte-Accounting (`area*4`), leere Canvas clip't alles | 4 |
| `tests/grid_ruler_contract.rs` | Grid/Lineale (Spez-Contract, unabhängige Referenz): Rasterlinien = Vielfache des Schritts im Bereich (inkl. negativer/unsortierter Bereiche, 0-Schritt→1, 4096-Cap, Spacing exakt), Origin 0/negative Koordinaten; Ruler-Step-Formel (Zoom 0.01…100, min_px 10…200, NaN-Defaults, Monotonie, ≥min_px/Step), Ticks = Rasterlinien/Labels verbatim; Settings-Defaults (`show_grid=false`, `grid_size=32`, `show_rulers=true`), Clamp 4…256, Reset-Werte, `RULER_THICKNESS=18` | 7 |
| `tests/selection_boundary.rs` | `Selection::boundary_segments(threshold)`: Rechteck 3×2→10, 2×1-Domino→6, Vollfläche 4×3→14, Einzelpixel→4, 2×2→8, 4×4→16; Zeile `[255,128,64,0]` thresholds 0→8/128→6/129→4/255→4; Coverage-1-Pixel 0/1→4, 2→0; threshold0 wählt nur `coverage>0` (kein „alles“), 0-Wert ausgeschlossen; leere/0-Größen für alle Thresholds leer ohne Panic; Innenkanten zwischen zwei ausgewählten Pixeln fehlen, jede Kante genau einmal, Einheitskanten, Koordinaten 0..=w/h, deterministische reihenweise Ordnung (top/bottom/left/right) | 5 |
| `tests/selection_outline_shapes.rs` | Auswahl-Kontur der Werkzeuge: Rechteck→Bounding-Box/Perimeter, Ellipse innerhalb BBox/keine Innenkanten/monotone Thresholds, Lasso-Polygon und Magic-Wand (Contiguous+Global) als echte Masken-Grenze; unabhängige Kantenzählung + Kantenvalidierung (jede Kante trennt ausgewählt/nicht), keine Duplikate, UI-Spiegel `selection_outline_screen` mit Offset-/Skalierungs-Mapping, Schwelle 128 (127 ausgeschlossen) | 4 |
| `tests/file_browser_contract.rs` | Datei-Browser (Spiegel der App-Helfer): Endungsfilter je Dialog (case-insensitiv, Ordner immer sichtbar, keine Endung→ausgeblendet), Sortierung Ordner zuerst/dann Name, fehlende Endungen; Navigation Elternkette bis Wurzel, Dateiname/Eltern-Pfad, Dialog-Defaults (`.vpaint`/`.png`/`.pdf`/`.pdn`, Open leer); Zielpfad relativ im Browser-Verzeichnis, absolute Pfade gewinnen, leere Dateinamen abgelehnt; fehlende/unlesbare Verzeichnisse und Datei-als-Verzeichnis → Fehlertext statt Panic, leeres Verzeichnis ok; Eintragsnamen ohne Pfadtrenner/`..`; App-`browser`+`selection_outline`-UI-Tests grün | 4 |
| `tests/pencil_freeform_shape.rs` | Pencil/Freeform-Shape CPU-Referenz: **Pencil** Bresenham `(1,2)→(6,2)` Dirty `Rect(1,2,6,1)`/6 Pixel/Zeilen 1+3 unberührt, `(0,0)→(3,1)` exakt `(0,0),(1,0),(2,1),(3,1)` und richtungsunabhängig, Diagonale 5 Pixel, `from==to` 1 Pixel/1×1, Selection-Coverage (255/128 → Alpha 128, Rest unberührt), leere Maske/transparente Farbe/leere Surface → `None`, Offscreen-Clipping `(-10,2)→(10,2)` auf 5×4 → `Rect(0,2,5,1)`/5 Pixel, komplett außerhalb → `None`, `i32::MIN/MAX` ohne Panic; **Polygon** Fill-Pixelmenge == `Selection::from_polygon`-Coverage, (2,2) innen weiß/(7,7)+(8,8) leer, Fill α128 auf Transparent → α128, Stroke width1 (Innen leer, Kanten inkl. Schlusskante), width3 mehr Pixel, width0/NaN≡1, Selection-Clip x<5, <3 Punkte/leere Surface/transparente Farbe/leere Maske → `None`, Dirty == BBox der bemalten Pixel, Offscreen/extrem → kein Panic; **Tool COUNT=18**, Pencil/Freeform am Ende von ALL, Labels/Serde/Shortcuts `p`/`k`/`is_paint`/`is_shape`, eindeutige Shortcuts/Labels | 6 |
| `tests/paintnet_hotkeys.rs` | Paint.NET-Hotkeys & `Selection::translate`: `Tool::COUNT=21` (`Zoom`/`Pan`/`MoveSelection` additiv am Ende, Labels/Serde, alle Klassifikationen false); eindeutige Tasten B/E/F/G/P/L/R/K/T/Z/H, Gruppen `S`/`O`/`M` mit geteiltem Key und `from_shortcut`→erster Eintrag; `shortcut_group`/`shortcut_group_for`/`shortcut_cycle` (vorwärts/rückwärts mit Wrap, `None` außerhalb Gruppen), alte Tasten I/U/V/S ungebunden; `Selection::translate` Referenzen `(2,0)→Rect(3,1,2,2)`, `(-1,0)→(0,1,2,2)`, `(0,2)→(1,3,2,2)`, `(0,-1)→(1,0,2,2)`, `(3,-2)→(4,0,2,1)`, Identity, weite Offsets→leer (Dimensionen erhalten), `full(5,3).translate(1,0)`→Spalte 0 leer/`Rect(1,0,4,3)`, Antialias-Pixel-Mapping `(x,y)←(x-dx,y-dy)`, extreme `i32`-Offsets ohne Panic | 5 |
| `tests/live_preview_hotkeys.rs` | Live-Effektvorschau & restliche Hotkeys: Throttle **50 ms** (49 ms nein, 50 ms ja, Fenster-Reset); Vorschau arbeitet auf **Kopie** (History unverändert), identische Spec/Old-Spec-Start vom Basis-Doc, Cancel/Esc/Fenster-Close stellt Basis exakt wieder her, **Apply genau 1 Schritt** (Label, Undo→Basis), NoOp/Gruppen/deaktivierte Vorschau ohne Doc-/History-Änderung; Backspace-Fill = 1 History-Schritt mit Selection-Bounds/Primärfarbe, ohne/leere Auswahl kein Schritt; Layer-Move/Delete als je 1 Undo-Schritt mit Order-Restore; App-Unit-Tests `live_effect_preview`, `zoom_to_selection_and_remaining_hotkey_support`, `backspace_fill` grün | 6 |
| `tests/panel_toggles.rs` | F5–F8-Panel-Toggles: Mapping F5/F6/F7/F8 → Werkzeugleiste/Verlauf/Ebenen/Farben und `Ctrl+Shift+F5…F8` (eindeutig, Labels); Defaults alle sichtbar (Settings-Default identisch); Toggle aus/an inkl. Status „sichtbar/ausgeblendet“, Show ist idempotent, alle 16 Teilmengen erreichbar, „alle aus → alle an“ ohne Layout-/Panik-Fall; Settings-Roundtrip über alle 16 Kombinationen (Serde-Feldnamen, unbekannte Extra-Felder ignoriert); App-Tests `panel_toggles_defaults_reset_and_persistence` + `roundtrip_save_load_preserves_values` grün | 4 |
| `tests/effects_lens_dents.rs` | Lens/Dents CPU-Referenz: **Lens** unabhängige Mapping-Referenz (`half_diag`, `r=|v|/half_diag`, `r_src=r/(1+amount·(1−r))`, Sample `c+v·(r_src/r)`, nearest+Bias+clamp, RGBA inkl. Alpha) **byte-exakt** über Größen/Amounts −1…1 inkl. NaN/Inf/Clamp; Flat unverändert, Zentrum+4 Ecken für jedes amount fix, +1≠−1, 1×1/leer Clone, Alpha-Sampling; **Dents** unabhängige Clouds-Noise-Referenz (`noise=clouds_value(x,y,scale,0/1)`, Offset `depth·(noise−0.5)`, nearest+Bias+clamp) **byte-exakt** über Größen/Scales 4…256/Depths 0…32 inkl. NaN/Inf/Clamp; Flat/1×1/leer unverändert, depth0 Identity, depth/scale wirken, deterministisch, Alpha-Sampling; Identities (Lens amount0, Dents depth0; NaN-depth keine Identity), Mode 45/46/Label/Serde, Dispatch ohne Input-Mutation | 3 |
| `tests/multi_document_tabs.rs` | Multi-Dokument-Tabs: Session-Stash/Load trennt **Doc+History** je Tab (eigene Pixel/Labels/Dirty, `fit_pending` beim Stash, nach Load gelöscht, Status „Tab n: Name“, gleicher/ungültiger Index No-op); Neu/Öffnen ersetzt unbenutzte leere Session (sonst Stash+Append), Name aus Datei-Stem, frischer History, `dirty=false`; `+`/Neu = 1280×800 „Unbenannt“; Save aktualisiert Name/Pfad/Dirty in der Session; Close bei Dirty → Prompt ohne Entfernen, clean → entfernen/Index-Shift, letzter Tab → frischer leerer Tab (nie 0 Tabs), `any_dirty` über alle Tabs, ungültiger Close No-op; App-Tests `sessions_stash_load_and_keep_separate_history`/`sessions_new_open_close_and_last_tab`/`session_save_updates_name_path_and_dirty`/`paint_dotnet_shortcut_table_is_corrected_and_conflict_free` (Ctrl+W/Q) grün | 4 |
| `tests/printing.rs` | Drucken/PDF-Vorschau: `print_command`/`preview_command` liefern **Programm + getrennte Argument-Vektoren** (`lp -n N path`, `xdg-open path`) — Pfade mit Leerzeichen/`;`/`$()`/Backticks/Newline/`-n` bleiben ein literales Argument (keine Shell-Injection), Kopien 1…99 geklemmt; Dialog-Defaults A4/18 pt/1 Kopie, Margin-Clamp 0…100 (NaN/±Inf→18), `pdf_options` (ImageSize→0 Rand, sonst PDF-Rand 0…144/NaN→36), Seitengrößen; `unique_temp_pdf_path` im Temp-Verzeichnis mit PID/vpaint-print/.pdf und kollisionsfrei (1 ms); **headless PDF-Erzeugung** für A4/Letter/ImageSize (`%PDF-`-Header, non-empty), fehlender Zielordner→Err; fehlende `lp`/`xdg-open`-Binaries → `NotFound` statt Panic; App-Tests Druckdialog/PDF-Export/Ctrl+P-Tabelle grün | 4 |
| `tests/curve_shape.rs` | Curve/Bézier-Werkzeug: unabhängige Quadratik-Referenz (Kontrollpunkt `mid+normal·bend·len/2`, Segmentzahl `ceil(|from−control|+|control−to|)` clamp 16…256, Polyline-Rundung, Segmente via `paint_line_shape_dirty`) **byte-exakt** über Endpunkte/Bends −2…2/NaN/Inf/Breiten 0…NaN; `bend 0==Line` byte-exakt (Surface+Dirty, NaN ebenso), `from==to` Dot; Kontrollpunkt (5,5)/Mittelpunkt (5,3), Bogen (2,8)→(18,8) mit Start/Ende/(10,12) bemalt und Chorde (10,8) leer, **bend−1 exaktes Spiegelbild**; Selection-Clip x<10 (x≥10 transparent), breiterer Strich mehr Pixel, leere Surface/transparent/leere Maske→`None`, Extremkoordinaten panikfrei; Sanitizer/Breite; Tool `COUNT=22`, `CurveShape` Label „Curve“/Serde `curve_shape`/Shortcut O/`is_shape`, 5er-O-Gruppe Line→Curve→Rect→Ellipse→Freeform inkl. Cycle/Backwards/from_shortcut | 5 |
| `tests/acquire.rs` | Acquire: Screenshot-Resolver (`spectacle -b -n -o`, `gnome-screenshot -f`, `grim`, `scrot` in Prioritätsreihenfolge, **getrennte Argumente**, Pfad mit `;`/Leerzeichen ein Literal, kein `-c`/Shell); Tool-Erkennung über `PATH`/absoluten Pfad (fehlend/leer/nicht vorhanden→false), Resolver nimmt erstes verfügbares Tool (Fake-Tools in Temp-PATH, höhere Priorität gewinnt, keine Tools→None); `rgba_to_surface` kopiert Straight-Alpha byte-genau, falsche Länge/0-Größen/`u32::MAX`-Dimensionen→None ohne Panik; Temp-PNG-Pfad (Temp-Dir/PID/vpaint-screenshot/.png, kollisionsfrei); fehlende/nicht-null-exitende Tools→Fehlertext ohne Panic; App-Acquire-Unit-Tests grün | 5 |
| `tests/effects_bevel.rs` | Bevel CPU-Referenz: unabhängige Alpha-Sobel-/Licht-Referenz (8-Nachbar-Sobel auf Alpha/255, edge-repeat, `L=(cosθ,sinθ)`, `lit=−(gx·Lx+gy·Ly)/4`, `delta=strength·lit·255`, `RGB+delta` clamp, Alpha exakt) **byte-exakt** über Größen/Angles 0…360/Strengths 0…2 inkl. NaN/Inf/Clamp; Silhouetten-Rows 6×4 (Alpha links255/rechts0): angle0 → x2/x3 weiß, angle180 → 0, angle90 unverändert, Ränder unverändert; umgekehrter Sprung → 0; schwacher Sprung 255↔128 strength1→127/2→254; Flat/volle Alpha/1×1/0-Größen unverändert, strength0 byte-exakt Identity; Identities (NaN-strength keine), Mode 47/Label/Serde, Dispatch/Determinismus | 4 |
| `tests/single_instance_crash.rs` | Single-Instance/Crash-Log: Socket-Pfad `$XDG_RUNTIME_DIR/vpaint.sock` bzw. `/tmp/vpaint-<uid>.sock` (UID-/PID-Fallback), **NUL-Roundtrip** (Leerzeichen/UTF-8/leere Teile); echte Temp-Socket: bind/permissions **0600**, Listener-Thread, Arg-Handoff Primary→Secondary, **stale Socket** erkannt/entfernt/neu gebunden, unerreichbarer Pfad→`Unavailable` ohne Panik; Crash: Pfad `$XDG_STATE_HOME/vpaint/crash-<ts>.log`/`~/.local/state/...`/Temp-Fallback, Inhalt (Message/Location/Backtrace/Time, `<unbekannt>`), Schreiben legt Verzeichnisse an, unschreibbarer Pfad→`Err`; App-Instance-/Crash-Unit-Tests (9) grün | 5 |
| `tests/thumbnailer_cli.rs` | Thumbnailer-CLI (`vpaint --thumbnail`): **echte** PNG/VPaint/PDN-Fixtures → PNG mit 0-Exit, Header, Seitenverhältnis 2:1 (32→32×16), Composite-Alpha (links 255/rechts 0); Größen 16/64/1024 → (16,8)/(64,32)/(1024,512); **Exit-Codes** 2 für fehlende/ungültige/zu kleine/zu große/zusätzliche Argumente & unbekannte Option, 1 für fehlende/kaputte Eingabe und Nicht-PNG-Ausgabe; Manifest `packaging/vpaint.thumbnailer` (`[Thumbnailer Entry]`, `TryExec`/`Exec=vpaint --thumbnail %i %o %s`, 14 MimeTypes, keine Shell), Install/Uninstall unter `$PREFIX/share/thumbnailers` (0644) und `--help`-Eintrag | 4 |
| `tests/portable_mode.rs` | Portable-Modus: Pfade `vpaint-settings.json`/`plugins`/`crashes` neben der Exe (Fallback `.` bei relativem Namen), Env-Aktivierung (`1`/`true`/`yes`, nicht `0`/`false`/leer, CLI gewinnt); **XDG/HOME bleiben unberührt** (Portable überschreibt Settings/Plugins/Crashes, Standardpfade sonst unverändert); CLI `--portable` mit `--help`/`-V`/Dateipfaden, `VPAINT_PORTABLE=1`+`--help` ohne Dateierzeugung, **GUI-loses `--thumbnail`** im Portable-Modus (Exit 0, korrekte Größe), Usage-Fehler Exit 2; App-Portable-Unit-Tests grün | 4 |
| `tests/text_families.rs` | Text-Schriftfamilien: `system_families` dedupe/trim/sort inkl. DejaVu-Default und leerer Einträge, idempotent/deterministisch, Assets (4 DejaVu-Schnitte + Lizenz) vorhanden; unbekannte/leere/Default-Familie (case-insensitiv) → eingebetteter DejaVu, **Style-Query** (Regular/Bold/Italic/BoldItalic), bekannte Systemfamilie, **Cache-Wiederverwendung** (spätere Systemänderung invalidiert nicht, neue Familie/Style frisch); UI-`TextParams.family`-Default/Trim/Sanitize; App-Text-/Familien-Unit-Tests (Layout/Render/Metrik/Alpha/Selection, DejaVu+Systemfamilie) grün | 4 |
| `tests/appimage_packaging.rs` | AppImage-Packaging: Desktop-Einträge (`packaging/vpaint.desktop` == AppImage-Variante, Type/Name/`Exec=vpaint %F`/TryExec/Icon/Terminal=false/Categories/MimeType für 13 Typen), MIME-XML (Custom-Typen + Globs, optional `desktop-file-validate`/`xmllint`), Icon; **AppRun** (executable, `sh -n`, fake AppDir: Argumente inkl. Leerzeichen/`--portable`/`--thumbnail` literal weitergegeben, `PATH`/`LD_LIBRARY_PATH` prepended); `build-appimage.sh` (`bash -n`, `--help` exit0 inkl. Env-/No-Download-Hinweis, unbekanntes Arg exit2, fehlendes/nicht-ausführbares `linuxdeploy`/fehlendes `appimagetool` → exit1 mit „kein Auto-Download"), keine Download-/Shell-Injection-Kommandos, `DIST`/`APPDIR`/`ARCH`/`VulkanPaint-$ARCH.AppImage`/`--no-appstream` und installierte Pfade | 4 |
| `tests/flatpak_appstream.rs` | Flatpak/AppStream: Manifest-JSON (`app-id`/Runtime 24.08/Sdk/Command `vpaint`/`rust-stable`-Extension/`append-path`/`CARGO_HOME`/`RUST_BACKTRACE`), **finish-args** (ipc/x11/wayland/dri/home/`/run/media`/Portal/`WGPU_BACKEND=vulkan`), Modul/Build-Commands (Release, `/app/bin/vpaint`, Desktop/Icon/MIME/Thumbnailer/Metainfo mit Rechten), lokale `dir`-Source aufs Repo-Root, alle Dateien vorhanden; Metainfo ID/Name/Summary de/Lizenzen/Developer/**Launchable**/Binary/13 Mediatypes/Kategorien/OARS/Release 0.1.0, Flatpak-Desktop (Exec/TryExec/Icon/StartupWMClass/MimeType), app-id-Konsistenz, optionale `appstreamcli validate`/`desktop-file-validate` (nur Fehler zählen); Build-Skript (`bash -n`, `--help` exit0 inkl. Env/No-Download, unbekanntes Arg exit2, fehlende Tools/Runtime/SDK/Rust-Extension exit1), keine Downloads/Remote-Adds, `DIST`/`MANIFEST`/Repo/State/`--share=network` | 4 |
| `tests/tab_navigation_save_all.rs` | Tab-Navigation/Save All: **next/prev Wrap** (letzter→erster, erster→letzter, Rundlauf), Single-Tab No-op; **Ctrl+1..8** 1-basiert mit Clamp auf letzten Tab, **Ctrl+9+** immer letzter Tab, Ctrl+0/leer ignoriert, Grenzen 1..12 Tabs; **Save All** speichert nur **Pfad+dirty** (Reihenfolge, Datei-Stem-Rename, clean), **unbenannt übersprungen+gezählt**, **Fehler gesammelt ohne Abbruch** (späterer Tab wird noch gespeichert), failed bleibt dirty, aktiver Tab unverändert, **keine History-Änderung**, alles-clean 0/0/0 ohne Schreibzugriff; App-Tab-/Save-All-/Shortcut-Tests grün | 4 |
| `tests/selection_transform.rs` | Auswahl-Transformation (`Selection::transformed`): **unabhängige inverse Mapping-Referenz** (Zentrum `(w/2,h/2)`, `R(−angle)·((p−c)/scale)+c`, **nearest/round**, außerhalb→0, exakte Coverage-Kopie, Dimensionen fix) über Größen/Scales 0.05…20 inkl. NaN/Inf/Clamp und Winkel inkl. NaN/Inf/±450; **Identity** (0/±360/720, weiche Masken), 90≡450/−90≡270, NaN-Scale/Angle≡1/0; Einzelpixel: scale2→2×2-Block, 0.5→nur Zentrum, (2,1)→1×2, **Zentrum Fixpunkt** jeder Skalierung/Rotation, 1×1-Rotation→0; Weichpixel 128: 90°→(3,3), 180°→(2,3), zwei 90° == 180°, Vollmaske 6×4 scale2==voll / 0.5 Ecken0, Block; nur Quell-Coverages (oder 0), Clamps `(0,0)`≡`(0.05,0.05)`, `(1000,−5)`≡`(20,0.05)`, 0-Größen leer gleicher Maße | 4 |
| `tests/theme_setting.rs` | Hell/Dunkel-Theme: **Default Dark**, `Theme::ALL` [Dark, Light] mit Labels „Dunkel"/„Hell", Serde `"dark"`/`"light"` Roundtrip (unbekannt abgelehnt); Settings-Schema: Dark-Default, **Light-Roundtrip**, fehlendes `theme`→Dark (`serde(default)`), unbekannte Felder toleriert; UI-Verdrahtung (ComboBox-Salt `vpaint_theme`, `Theme::ALL`-Schleife, `selectable_value`, `label()`; `apply_theme` nutzt `Visuals::dark()/light()`); App-Tests: Default Dark, Light-Visuals, Umschalten ohne Doc/History, Light aus geladenen Settings, Settings-Default/-Roundtrip | 3 |
| `tests/release_packaging.rs` | Release/CI: `package-release.sh` (`bash -n`, executable, `--help` exit0 inkl. Env/No-Download, unbekanntes Arg exit2, fehlende `cargo`/`tar`/`sha256sum` exit1); **End-to-End** mit `SKIP_BUILD=1`+Fake-Binary: `dist/vpaint-<v>-x86_64-linux/` mit bin (0755)/README/**LICENSE-MIT+LICENSE-APACHE+THIRD-PARTY.md**/LICENSES-thirdparty/VERSION (`name/version/target/built/commit`)/Desktop/Icon/MIME/Metainfo/Thumbnailer/7 Docs, `.tar.gz`-Inhalt, `.sha256` verifiziert (`sha256sum -c` + Hash-Gleichheit), ungültige Version abgelehnt ohne Output; keine Downloads/`eval`/`sh -c`, Pfade gequotet; CI `.github/workflows/ci.yml`: Jobs test/headless-gpu, Ubuntu, Checkout/Rust-Toolchain/Cache/System-Deps, fmt/check/test/clippy/Build-Sepia/QA-Commands, GPU-Job optional per `headless-gpu-check.sh`, **keine Secrets**/kein `pull_request_target`, optional actionlint | 3 |
| `tests/license_hygiene.rs` | Lizenz-/Release-Hygiene: `LICENSE-MIT` (MIT-Header/Copyright/Erlaubnis-/Warranty-Text, >900 B) und `LICENSE-APACHE` (Apache-2.0-Header + Sektionen 1–9/END, >10 kB); `THIRD-PARTY.md` (MIT OR Apache-2.0, Verweise auf beide Lizenzen, egui/wgpu/fontdue/DejaVu/jflib); README-Links auf `LICENSE-MIT`/`LICENSE-APACHE`/`THIRD-PARTY.md`; `Cargo.toml` `license = "MIT OR Apache-2.0"`; Package-Release kopiert **beide Texte + THIRD-PARTY.md** (Stage byte-gleich, kein `LICENSE`-Fallback) und Tarball-Memberliste enthält sie; `assets/LICENSES.txt` bleibt | 3 |
| `tests/clipboard_paste.rs` | Clipboard-Erweiterung: `ClipboardImage`-Validierung (0-Größen/falsche Länge/Overflow); **zentriertes** Einfügen (Offset `(doc−img)/2`, 10×6+4×2→(3,2), größere Bilder geklippt) vs. oben links (0,0) inkl. Clip; neues Dokument 1:1 mit Name/Layer „Eingefügt" und Pixeln; neue Top-Level-Ebene „Eingefügt" aktiv, **ein History-Schritt**/Undo (App-Test), dirty/gpu_dirty/Status „zentriert", Fehler ohne Bild/ungültige Daten→Status statt Panik; Shortcuts **Ctrl+Shift+V** (zentriert) / **Ctrl+Alt+V** (neues Bild/Tab) verdrahtet; bestehende Copy/Cut/Paste-Funktionen unverändert | 4 |
| `tests/scanner_sane.rs` | SANE-Scanner: `scanimage`-Argumente (`--format=png`, getrenntes `--output-file <pfad>`, `--resolution`), **DPI-Clamp** 75/150/300/600 (nächste Auflösung, Default 300), Pfad mit Leerzeichen/`;` ein Literal, keine Shell; PNG-Validierung (fehlt/leer/kein PNG/Signatur), Laden als Dokument „Scan"; **Fake-`scanimage`** (isolierter PATH): Erfolg + Temp-PNG-Cleanup, Exit≠0→Fehler, Exit0 ohne PNG→Fehler, ungültiges PNG→Fehler + Cleanup, fehlendes Tool→„sane-utils"-Hinweis; Menü „Scanner…"/Dialog/DPI, Erfolg öffnet **neuen Tab** („Scan übernommen (N dpi)"), fehlendes Tool setzt Status/Error statt Panik; App-Scanner-Unit-Tests | 4 |
| `tests/packaging_linux.rs` | Linux-Packaging: `.desktop`-Schlüssel (Type/Name/Exec `vpaint %F`/TryExec/Icon/Terminal=false/Categories Graphics/MimeType) + `desktop-file-validate`; MIME-XML (`application/x-vpaint`, `*.vpaint`, case-insensitive) und SVG (`<svg>/viewBox`, keine externen Refs) + `xmllint --noout`; `bash -n` + Executable-Bits; `--help` Exit 0 / unbekanntes Argument Exit 2; Install/Uninstall in temporärem `PREFIX` (Binary-Copy + Symlink `../lib/vpaint/vpaint`, Icon/Desktop/MIME byte-gleich, **Fremddateien bleiben**, idempotentes Uninstall, `--uninstall`-Flag); README-Abschnitt | 7 |
| `tests/dpi_contract.rs` | DPI: Defaults (96/1/1000) aller Konstruktoren, `new_with_dpi`/`set_dpi` sanitisieren (NaN→96, Clamp 1…1000, Inf), Pixel/Größe/Layer unverändert; Snapshot-Felder + Restore (inkl. Reparatur von NaN/0), History-Undo/Redo; DPI-Erhalt über Resize/Rotate/Flip/Transform/Selection/Layer-Struktur/Flatten/Remove; Projekt: v1 ohne DPI-Felder (Extra-Felder ignoriert→96), v2 Custom-/Fraktional-DPI + Gruppen-Roundtrip, fehlende Felder→96, Custom-DPI erzwingt v2 (auch Y-only), Out-of-Range-Clamp beim Laden, Nicht-Float-DPI → `ProjectJson`-Fehler | 8 |
| `tests/icc_color.rs` | ICC: `LIBRARY_NAMES`/`available`; `srgb_profile_bytes` mit gültigem ICC-Header (deklarierte Größe, `RGB `, `acsp`); sRGB-Konvertierung nahezu identisch (≤1 LSB RGB, Alpha exakt), leere Puffer/Size-Fehler, korrupte/leere Profile → `Profile`/`Transform` ohne Buffer-Änderung; 8 Threads deterministisch; PNG ohne iCCP byte-gleich, synthetischer sRGB-iCCP-Chunk (eigener CRC32/Zlib-Bau) ≤1 LSB, korrupte/zu kurze/überlange/zu späte iCCP-Chunks → Pixel unverändert, andere Formate unberührt; Skip mit Grund ohne liblcms2 | 9 |
| `tests/oil_paint_tool.rs` | Oil Paint/Kuwahara: unabhängige Referenz (r=clamp 1..8, vier (r+1)²-Quadranten inkl. Zentrum/edge-repeat, Rec.601-Luma-Populationsvarianz, Epsilon-Tie-Break TL→TR→BL→BR, RGB-Mittel), Parity über Größen 1x1…12x7 × brush 0…10, Flatbild byte-exakt, Impuls 9x9 r2 Zentrum=28, 1×N TL-Sieg, brush-Clamp 0→1/9+→8, Alpha byte-identisch, Maskierung, Undo, Serde/Mode 15/COUNT | 9 |
| `tests/plugin_abi.rs` | Native Plugin-ABI v1: baut das Sample-Plugin (`cargo build -p vpaint-plugin-sepia`) und lädt `libvpaint_plugin_sepia.so` per `libloading`; Deskriptor-Validierung (ABI 1, Namen NUL/UTF-8/Längen, Effekt-/Parameterzahlen, finite Min/Max/Defaults), Sepia-Matrix byte-genau (200,100,50)@1→(165,147,114), Amount 0/0.5/NaN/Clamp, Alpha-Erhalt, In-Place (`input==output`), fehlende Parameter=Volleffekt; Host-Sanitizing-Spiegel (Clamp 0…1, non-finite→Default); rustc-Fixtures: falsche ABI (99) wird abgelehnt, fehlendes `vpaint_plugin_entry`, Garbage/trunkierte `.so` laden nicht, gültiger Deskriptor mit `APPLY_INVALID`-Rückgabe, Null-Pointer/0-Größe/zu viele Parameter → `APPLY_INVALID`; headless App-Plugin-/Menü-Unit-Tests (`cargo test -p vpaint-app plugin`, 7 Tests) grün; Script-Schritt `build-sepia-plugin` | 5 |

Nicht aus `tests/qa` importierbar sind die Module der **Bin-Crate** `vpaint-app`
(`text`, `settings`, `clipboard`): Sie werden headless über die App-Unit-Tests
(`cargo test -p vpaint-app …`) und den Workspace-Lauf verifiziert; die
Tool-Verdrahtung in `vpaint-core` deckt die QA-Suite ab.

Summe: **805 QA-Tests**. Temp-Verzeichnisse erzeugt `tests/qa/tests/common/mod.rs`
ohne zusätzliche Crate (kein `tempfile`), damit die Suite offline-fähig bleibt.

## Headless-GPU-Check

```bash
scripts/headless-gpu-check.sh              # Vulkan-Info + cargo test -p vpaint-gpu
scripts/headless-gpu-check.sh --info-only  # nur Loader/ICD/Adapter, keine Tests
scripts/headless-gpu-check.sh --require-vulkaninfo  # fehlendes vulkaninfo ist fatal
```

Der Check

1. protokolliert Display-/Session-Status (headless ist erwartet und in Ordnung),
2. prüft Vulkan-Loader (`libvulkan.so.1`) und ICD-Manifeste,
3. ruft `vulkaninfo --summary` auf und druckt Adapter, `driverID`, `driverName`,
   `driverInfo`, `apiVersion` und `deviceType`; Software-Adapter (llvmpipe/
   lavapipe) werden als Warnung markiert,
4. setzt `WGPU_BACKEND=vulkan` (falls nicht überschrieben) und führt
   `cargo test -p vpaint-gpu -- --nocapture` aus, damit die Adapter-/Backend-Zeilen
   aus der Testausgabe sichtbar werden,
5. fasst alles mit `RESULT: PASS|FAIL` zusammen.

Exit-Codes: `0` = alle harten Checks grün (Warnungen erlaubt), `1` = harter Check
rot (kein Vulkan-Device, GPU-Tests rot, `--require-vulkaninfo` + fehlendes Tool),
`2` = Aufruffehler. Logs: `target/qa/vulkaninfo-summary.txt`, `target/qa/gpu-tests.log`.

Erwarteter Adapter auf der Referenzmaschine (headless, ohne Display):

```
adapter : AMD Radeon 780M Graphics (RADV PHOENIX)
driver  : radv (Mesa 26.3.1)
apiVer  : 1.4.363
```

`vulkaninfo` schreibt im Headless-Betrieb `'DISPLAY' environment variable not
set... skipping surface info` auf stderr. Das ist erwartet; der Check wertet es
als Bestätigung, dass keine Surface-Prüfung nötig war.

## Gesamtlauf `scripts/test-all.sh`

```bash
scripts/test-all.sh                 # fmt, check, Sample-Plugin-Build, Workspace-Tests, QA-Suite
scripts/test-all.sh --with-gpu      # zusätzlich headless-GPU-Check
scripts/test-all.sh --clippy        # zusätzlich clippy mit -D warnings
```

Jeder Schritt wird geloggt unter `target/qa/<schritt>.log`; am Ende steht eine
Tabelle mit OK/FAIL, Dauer und Logpfad. Der Lauf hat ohne optionale Schritte
**6 Schritte**, mit `--clippy` 8 und mit `--clippy --with-gpu` **9 Schritte**
(inkl. `build-sepia-plugin`, das das Sample-Plugin für den ABI-Test baut).
Exit-Code 0 nur, wenn alle Schritte grün sind. Der Gesamtlauf ist die Referenz für `task-14` (Integration), `task-18` (Effekte)
`task-23` (Blur/Selection-Combine), `task-32` (Levels/Posterize/Feather/Magic Wand)
`task-36` (Canvas-Resize/Rotation), `task-41` (Pixelate/EdgeDetect/Threshold)
`task-46` (Noise/Sharpen/Emboss), `task-50` (Shapes/Text), `task-56`
(Layer-Gruppen), `task-59` (Settings/MRU/Clipboard), `task-63`
(Canvas-Fill/Layer-Transformationen), `task-67` (Gradient-Tool) und
`task-70` (Effekt-Vorschau), `task-75` (Curves), `task-80` (Glow) und
`task-83` (neue Bildformate), `task-87` (Clone Stamp), `task-92`
(Oil Paint/Kuwahara), `task-95` (Bild als Ebene importieren), `task-100` (Motion Blur/Pencil
Sketch), `task-104` (Selection-Invert/Copy-Merged), `task-107` (DDS-Export)
, `task-111` (History-Labels/Verlauf), `task-116` (Hue/Saturation), `task-120` (PDF-Export), `task-124` (Ebenen-Transform Rotation/Zoom), `task-127`
(Settings-Persistenz/Checkerboard), `task-130` (JPEG XL), `task-133`
(Ebenen-Thumbnails), `task-136` (AVIF-Export), `task-139` (Text-Formatierung), `task-142` (Move Selected Pixels), `task-145` (Farbwahl HSV/Hex/Palette)
, `task-148` (GPU-Layer-Cache), `task-152` (Dirty-Rect-Uploads), `task-155` (Grid/Lineale), `task-158` (Linux-Packaging) und `task-163` (DPI), `task-167` (ICC-Farbmanagement), `task-171` (weitere Blend-Modi), `task-174` (PDN3-Import), `task-177` (Layer-Properties/Bildinfo), `task-182` (vier Farb-/Ton-Effekte), `task-185` (PDN-Mehr-Ebenen), `task-190` (Auto Level), `task-195` (Vignette), `task-199` (PDN via jflib), `task-203` (Recolor), `task-207` (History-Speicherlimit), `task-212` (Ink Sketch/Clouds), `task-217` (Drop Shadow), `task-222` (Outline), `task-227` (Sharpen/Emboss additiv), `task-232` (Radial/Zoom Blur), `task-237` (Bulge/Twist), `task-242` (Black & White/Median Blur), `task-246` (komprimierte History), `task-251` (Surface Blur/Red Eye), `task-256` (Fragment Blur/Tile), `task-261` (Color Balance/Lichter & Schatten), `task-265` (Native Plugin-ABI), `task-268` (History-Navigation), `task-273` (Julia/Mandelbrot), `task-276` (Auswahl-Kontur/Datei-Browser), `task-280` (Pencil/Freeform Shape), `task-283` (Paint.NET-Hotkeys), `task-286` (Live-Preview/restliche Hotkeys), `task-289` (F5–F8-Panel-Toggles), `task-293` (Lens/Dents), `task-295` (Multi-Dokument-Tabs), `task-297` (Drucken), `task-300` (Curve-Werkzeug), `task-302` (Acquire), `task-305` (7 Gradiententypen), `task-309` (Bevel), `task-311` (Single-Instance/Crash-Log), `task-313` (Thumbnailer), `task-315` (Portable-Modus), `task-317` (Text-Schriftfamilien), `task-319` (AppImage-Packaging), `task-323` (Polar Inversion/Soften), `task-325` (Flatpak/AppStream), `task-327` (Tab-Navigation/Save All), `task-330` (Auswahl-Transformation), `task-332` (Hell/Dunkel-Theme), `task-336` (Reduce Noise), `task-338` (Release-Tarball/CI), `task-339` (Lizenz-/Release-Hygiene), `task-341` (Clipboard-Paste), `task-343` (SANE-Scanner) und den
Integrationslauf (`task-14`).

## Erwartete Ergebnisse (verifizierter Endstand, 2026-12-13, QA-Lauf `qa-dev`)

Referenzkommando: `scripts/test-all.sh --clippy --with-gpu` → **RESULT: PASS**
(8/8 Schritte, 0 Failed; Logs unter `target/qa/`).

| Schritt | Ergebnis |
|---|---|
| `cargo fmt --all -- --check` | grün (keine Diffs) |
| `cargo fmt --manifest-path tests/qa/Cargo.toml -- --check` | grün |
| `cargo check --workspace --all-targets` | grün, keine Fehler |
| `cargo build -p vpaint-plugin-sepia` | grün (erzeugt `target/debug/libvpaint_plugin_sepia.so` für `tests/plugin_abi.rs`) |
| `cargo test --workspace --no-fail-fast` | **958 Tests grün, 0 rot** — `vpaint-app` 259 (3 Scanner-Tests, 4 Clipboard-Paste-Tests, 2 Reduce-Noise-UI-Tests, 1 Theme-Test, 2 Auswahl-Transformations-/Dialog-Tests, 2 Tab-/Save-All-Tests, 2 Polar-/Soften-UI-Tests, 4 Schriftfamilien-Tests, 6 Portable-Modus-Tests, 5 Thumbnailer-/CLI-Tests, 9 Single-Instance-/Crash-Log-Tests, 2 Bevel-UI-Tests, 1 Gradiententyp-UI-Test, 5 Acquire-UI-Tests, 2 Curve-UI-Tests, 1 Druck-/PDF-UI-Test, 3 Multi-Dokument-Tab-UI-Tests, 2 Lens-/Dents-Parameter-/Preview-Tests, 3 F5–F8-Panel-Toggle-UI-Tests, 3 Live-Preview-/Rest-Hotkey-UI-Tests, 3 Paint.NET-Hotkey-/Zoom-/Pan-/Move-Selection-UI-Tests, 4 Pencil-/Freeform-Shape-UI-Tests, 1 Auswahl-Kontur-UI-Test, 2 Datei-Browser-UI-Tests, 2 Julia-/Mandelbrot-Parameter-/Preview-Tests, 2 History-Navigations-Tests, 7 Plugin-Menü-/Host-Loader-Tests, 2 Color-Balance-/Lichter-&-Schatten-Parameter-/Preview-Tests, 2 Fragment-Blur-/Tile-Parameter-/Preview-Tests, 2 Surface-Blur-/Red-Eye-Parameter-/Preview-Tests, 2 Black-&-White-/Median-Parameter-/Preview-Tests, 2 Bulge-/Twist-Parameter-/Preview-Tests, 2 Radial-/Zoom-Blur-Parameter-/Preview-Tests, 1 zusätzlicher Sharpen-/Emboss-Parameter-/Preview-Test, 2 Outline-Parameter-/Preview-Tests, 2 Drop-Shadow-Parameter-/Preview-Tests, 2 Ink-/Clouds-Parameter-/Preview-Tests, 2 Undo-Speicher-Settings-/UI-Tests, 2 Recolor-UI-/History-Tests, 3 PDN-Routing-/Dialog-Tests, 2 Vignette-Parameter-/NoOp-/Preview-Tests, 3 Auto-Level-History-/NoOp-/Preview-Tests, 4 Farb-/Ton-Parameter-/NoOp-Tests, 2 Layer-Properties-Tests, 4 DPI-Dialog-/History-Tests, 2 Grid-/Lineal-Tests, 2 Partial-Upload-Rect-Tests, 7 Farbwahl-Tests, 7 Lift/Move-Tests, 17 Text-Formatierungs-Tests, 5 Thumbnail-Tests, 2 PDF-Dialog-/Options-Tests, 2 Ebenen-Transform-UI-Tests, 10 Settings-Tests inkl. Undo-Limit/Checkerboard, History-Panel/Jump, 9 Preview-, 10 Text-, 9 Clipboard-, 2 Glow-, 2 Oil-Paint-, 2 Motion-/Pencil-, 2 Hue/Saturation-, 2 Selection-Invert/Copy-Merged-, 4 Import-Ebene-, 1 Clone-State-Test), `vpaint-color` 8 (lcms2-Anbindung), `vpaint-core` 476 (inkl. 4 Reduce-Noise-, 4 Auswahl-Transformations-, 5 Polar-/Soften-, 5 Bevel-, 5 Gradiententyp-, 4 Curve-/Bézier-, 5 Lens-/Dents-, 2 Paint.NET-Hotkey-/Translate-, 10 Pencil-/Freeform-Shape-, 7 Boundary-Segment-, 4 Julia-/Mandelbrot-, 4 Color-Balance-/Lichter-&-Schatten-, 5 Fragment-Blur-/Tile-, 4 Surface-Blur-/Red-Eye-, 8 History-Kompressions-/Codec-, 4 B&W-/Median-, 6 Bulge-/Twist-, 5 Radial-/Zoom-Blur-, 5 Laplacian-/Directional-Emboss-, 7 Outline-, 8 Drop-Shadow-Effekt-, 5 Ink-/Clouds-Effekt-, 7 History-Speicher-, 9 Recolor-, 7 DPI-, 4 Blend-Modus-, 6 Farb-/Ton-Effekt-, 5 Auto-Level-, 5 Vignette- und API-Contract-Test), `vpaint-gpu` 78 (4 Blend-Modus-, 2 Farb-/Ton-, 1 Auto-Level-, 1 Vignette-, 2 Ink-/Clouds-, 1 Drop-Shadow-, 1 Outline-, 2 Laplacian-/Directional-, 1 Radial-/Zoom-, 2 Bulge-/Twist-, 1 B&W-/Median-, 1 Surface-Blur-/Red-Eye-, 1 Fragment-Blur-/Tile-, 1 Color-Balance-/Tone-, 1 Julia-/Mandelbrot-, 1 Lens-/Dents-, 1 Bevel-, 1 Polar-/Soften- und 1 Reduce-Noise-Paritätstest, 6 Gruppen-, 5 Layer-Cache-, 5 Dirty-Rect-Tests), `vpaint-io` 123 (Formate inkl. PDN-jflib/PNG-iCCP/Projekt-DPI/JXL/AVIF-Tools/PDF/DDS), `vpaint-plugin` 5 (ABI-Deskriptor-Konstanten), `vpaint-plugin-sepia` 8 (Descriptor/Matrix/Fehlerpfade des Sample-Plugins) + 1 Doc-Test |
| QA-Suite `tests/qa` | **805 grün, 0 rot** (davon 21 GPU-vs-CPU-Paritätstests auf Vulkan: 14 Effekt-Testgruppen inkl. Oil Paint/Motion Blur/Pencil Sketch/HueSaturation, 7 Blur; zusätzlich 1 GPU-Gruppen-Akzeptanztest + 8 Layer-Cache-Upload-/Prune-Tests + 12 Dirty-Rect-Tests) |
| `cargo clippy --workspace --all-targets -- -D warnings` | grün, keine Warnungen |
| `cargo clippy tests/qa … -D warnings` | grün, keine Warnungen |
| `scripts/headless-gpu-check.sh` | **PASS**: Vulkan 1.4.363, Loader + RADV-ICD, Adapter „AMD Radeon 780M Graphics (RADV PHOENIX)“, Mesa 26.3.1; `cargo test -p vpaint-gpu` **78/78 grün** headless ohne Display (inkl. GPU-Effekt-, Levels/Posterize-, Neighborhood-, Noise/Sharpen/Emboss-, Blur- und 6 Gruppen-Tests: GPU-Display vs. CPU-Composite ±2 LSB); Settings/MRU/Clipboard headless via `cargo test -p vpaint-app settings|clipboard|recent`; Text-Rasterisierung headless via `cargo test -p vpaint-app text` (10 Tests) |

Die Zahlen oben sind der reproduzierbare Endstand; die Rohdaten stehen in
`target/qa/test-workspace.log`, `target/qa/test-qa.log`,
`target/qa/gpu-headless.log` und `target/qa/clippy-*.log`.

## Bekannte Grenzen

1. **PNG-Export ist nur für sichtbare Pixel verlustfrei.** `save_image` schreibt
   das Composite; `blend_over` short-circuitet `src.a == 0`, daher kann das RGB
   vollständig transparenter Pixel beim Export auf `0,0,0` normalisiert werden
   (Alpha bleibt 0, Pixel bleibt unsichtbar). Das `.vpaint`-Projektformat speichert
   pro Layer ein verlustfreies PNG und erhält auch RGB unter Alpha 0 exakt.
2. **GPU-Vergleich mit Toleranz.** wgpu/unorm-Rundung erlaubt ±1 (einzelne Modi)
   bis ±2 (Mehrfach-Komposition) pro RGB-Kanal; die GPU-Tests kodieren diese
   Toleranz (Compositor 2, Effekt-Parität 2, maskierte Effekt-Komposition 3 durch
   zusätzliche Lerp-Rundung). **Alpha muss bei Effekten byte-identisch bleiben**
   und wird ohne Toleranz geprüft. Größere Abweichungen sind echte Formelfehler,
   keine Rundung. Beim Effekt-Readback wird das 256-Byte-Row-Padding von wgpu
   korrekt entfernt; die QA-Tests decken Breiten 1, 9, 13, 17, 63 und 65 px
   (unter/über der 64-px-Paddinggrenze) ab. Für den Gauß-Blur gilt: max. 1 LSB
   Abweichung gemessen (QA prüft ≤2), Alpha byte-identisch; Radien werden auf
   `[0, 64]` geklemmt und ganzzahlig gerundet (`0.4→0`, `0.5→1`, `2.5→3`), Ränder
   per Edge-Repeat geklemmt (keine Randabdunklung bei uniformen Flächen), und
   Radien größer als das Bild sind gültig (kein Fehler).
3. **Selection-Combine rundet pro Kanal.** Die Coverage-Formeln (`max`,
   `a*(1-b)`, `a*b`, `a+b-2ab`) laufen auf 8-bit-Coverage und runden das Produkt
   auf ganze Werte; dadurch ist die Kombination nicht exakt assoziativ. Die
   QA-Tests prüfen deshalb die dokumentierten Formeln pixelgenau statt
   Assoziativität.
4. **Kein GUI-E2E-Test.** Headless kann egui-Eingaben/Canvas nicht testen. Der
   GPU-/Core-Pfad ist abgedeckt, die App muss manuell geprüft werden.
   Headless-automatisierbar ist die CLI-Seite (`cargo build -p vpaint-app`, dann
   `./target/debug/vpaint`); verifiziert am 2026-12-13:
   `--version` → `Vulkan Paint 0.1.0` (exit 0), `--help` (exit 0),
   unbekannte Option (exit 2), Start ohne Display → saubere winit-Fehlermeldung
   mit Vulkan-Hinweis (exit 1), fehlende Startdatei → exit 1.
   Manueller Smoke-Test mit Display:
   ```bash
   cargo run -p vpaint-app                 # mit Display
   cargo run -p vpaint-app -- bild.png    # optional mit Startdatei
   ```
   Ablauf: Open (PNG), Brush-Strich, Layer hinzufügen/Blend ändern,
   Ctrl+Z/Ctrl+Shift+Z, Save `.vpaint`, Export PNG, App neu starten und Projekt
   erneut öffnen. Effekte zusätzlich manuell prüfen: „Effekte“-Menü →
   Invert/Grayscale/Sepia sowie Helligkeit/Kontrast-Dialog (Slider),
   jeweils mit und ohne Selection anwenden, Ergebnis per Ctrl+Z zurücknehmen.
   Gauß-Blur: „Effekte“-Menü → Gauß-Blur, Radius-Slider (0 = neutral → kein
   Undo-Eintrag), auf Layer mit/ohne Selection anwenden.
   Selection-Combine: Modus-ComboBox (Replace/Add/Subtract/Intersect/Xor) in der
   Toolbar prüfen, neue Rect-/Ellipse-/Lasso-Auswahl mit bestehender Auswahl
   kombinieren; Shift/Alt als Add/Subtract-Modifikatoren testen; Undo entfernt
   die kombinierte Auswahl wieder. Die UI-nahe Effekt-/Combine-Logik selbst
   (Parameter-Sanitizing, Masken-Komposition, identitäts-Skip, Combine-Aktionspfad)
   ist durch `cargo test -p vpaint-app` (28 Tests) abgedeckt.
   Layer-/Canvas-Operationen: Layer-Panel → Merge Down (auch gesperrt bei
   gemischter Sichtbarkeit prüfen), Bild-Menü → Crop, Crop to Selection,
   Rotate CW/CCW, Flip Horizontal/Vertical, Resize-Dialog (Seitenverhältnis-
   Lock, Nearest/Bilinear, Min/Max-Clamps); jeweils Ctrl+Z danach.
   Levels/Posterize/Feather/Magic Wand: Effekte-Menü → Levels… (black/white/
   gamma) und Posterize… (Levels 2..32) mit/ohne Selection anwenden; Auswahl →
   Feather… (Radius 0..64) auf eine bestehende Auswahl; Magic-Wand-Tool (W) im
   Canvas klicken, Toleranz-Slider 0..255 und Contiguous-Checkbox testen,
   Ergebnis mit Add/Subtract/Intersect/Xor kombinieren; jeweils Ctrl+Z.
   Canvas-Größe/Rotation: Bild-Menü → Canvas-Größe… (Breite/Höhe, 3×3-Anker-
   Grid; No-Op bei unveränderter Größe), Bild-Menü → Drehen… (freier Winkel,
   z. B. 0/45/90/270; Canvas wächst auf die rotierte Bounding-Box, Ecken
   transparent); jeweils Ctrl+Z.
   Pixelate/Edge/Threshold: Effekte-Menü → Pixelate… (Blockgröße 1..64),
   Edge Detect… (Stärke 0..4), Threshold… (Level 0..1) mit/ohne Selection
   anwenden; Pixelate mit Größe 1 sowie Edge/Threshold dürfen nie als No-Op
   gelten; jeweils Ctrl+Z.
   Noise/Sharpen/Emboss: Effekte-Menü → Rauschen… (Stärke 0..1,
   Monochrom-Checkbox), Schärfen… (0..2), Relief… (0..2) mit/ohne Selection
   anwenden; Amount 0 muss als No-Op ohne History-Eintrag durchgehen; jeweils
   Ctrl+Z.
5. **`vulkaninfo` optional.** Fehlt das Tool, prüft der Check nur Loader/ICD und
   verlässt sich auf die `cargo test -p vpaint-gpu`-Ausgabe. `--require-vulkaninfo`
   macht das Fehlen fatal (für CI mit garantierter Tool-Umgebung).
6. **Software-Vulkan (lavapipe/llvmpipe)** funktioniert, ist aber langsam; der
   Headless-Check warnt. Für aussagekräftige GPU-Tests echten ICD (RADV) nutzen.
7. **QA-Paket ist ein eigenes Workspace-Mitglied-freies Paket.** Wird es künftig
   in `Cargo.toml` als Member aufgenommen, `[workspace]` aus
   `tests/qa/Cargo.toml` entfernen und die Pfad-Dependencies auf
   `workspace = true` umstellen.
8. **Noch keine CI-Konfiguration im Repo.** Vorschlag für einen Headless-Job:
   ```yaml
   # Beispiel (GitHub Actions, Ubuntu mit Mesa/RADV)
   - run: rustup toolchain install 1.98.1
   - run: sudo apt-get install -y mesa-vulkan-drivers vulkan-tools
   - run: cargo fmt --all -- --check
   - run: cargo test --workspace --no-fail-fast
   - run: cargo test --manifest-path tests/qa/Cargo.toml --target-dir target --no-fail-fast
   - run: scripts/headless-gpu-check.sh --require-vulkaninfo
   ```

9. **Merge Down ist bewusst kein allgemeiner Composite-Ersatz.** Das ist
   dokumentierte Semantik, kein Testfehler: Gemischte Sichtbarkeit (eine Ebene
   sichtbar, die andere nicht) wird abgelehnt (`false`, keine Änderung), weil
   eine gemergte Ebene nur ein Visibility-Flag hat; beide unsichtbar ist erlaubt
   und das Ergebnis bleibt unsichtbar. Der BlendMode der **unteren** Ebene wird
   nicht eingebacken (er wirkt nur relativ zu darunterliegenden Ebenen) und auf
   `Normal` zurückgesetzt — bei einer unteren Ebene mit Nicht-Normal-Blend kann
   sich das Composite dadurch sichtbar ändern. QA vergleicht deshalb nur für
   Normal-Unterlagen exakt mit `composite()`; RGB unter vollständig
   transparenten Pixeln ist wie beim PNG-Export nicht Teil der sichtbaren
   Gleichheit.
10. **Canvas-Operationen leeren die Auswahl.** `crop`, `resize_image`, Rotation
    und Spiegelung setzen die Selection auf `None`, weil die Maske nach
    Dimensions-/Koordinatenänderung nicht mehr passt. Die UI muss die Auswahl
    danach neu zeichnen; das ist getestet und dokumentiert.
11. **Bilinear resampelt in premultiplied sRGB-Werten.** Das verhindert dunkle
    Fransen an Transparenzkanten, ist aber keine gamma-korrekte
    Linearlicht-Interpolation; für 8-bit-Editor-Downscaling ist das die
    erwartete, dokumentierte Näherung.

12. **Levels/Posterize sind LUT-basiert und byte-exakt.** `levels_lut`/
    `posterize_lut` sind die einzige Wahrheit; die GPU lädt sie als
    Read-only-Storage-Buffer, daher Toleranz 0 (kein `pow`-Mismatch). Semantik:
    Levels klemmt `black`/`white` auf `[0,1]` und tauscht vertauschte Punkte,
    erzwingt eine Mindestspanne, `gamma` auf `[0.1, 10]` (NaN→1); neutral
    (`0/1/1`) ist Identität. Posterize klemmt Bänder auf `[2, 32]` und
    quantisiert immer (auch 2 Bänder), `is_identity()` ist daher immer `false`.
13. **Feather ist eine reine Masken-Operation.** Radius wird auf `[0, 64]`
    geklemmt und ganzzahlig gerundet (Radius ≤ 0/NaN = exakte Kopie); gefaltet
    wird die 8-bit-Coverage mit Edge-Repeat (keine Randabdunklung, uniforme
    Masken bleiben uniform). Die Auswahl ist Dokumentzustand und wird **nicht**
    im `.vpaint`-Format gespeichert (Projekt-Roundtrip lädt ohne Selection).
14. **Magic Wand liefert eine binäre Maske.** Ein Pixel ist ausgewählt, wenn die
    **maximale Per-Kanal-Distanz inkl. Alpha** zum Seed-Farbwert `<= tolerance`
    ist (nicht die Summe). `Contiguous` ist ein 4-Nachbar-Floodfill,
    `Global` ignoriert Konnektivität; ein Out-of-Bounds-Seed oder eine leere
    Surface ergibt eine leere Auswahl. Die UI kombiniert das Ergebnis über
    `SelectionCombineMode` mit der bestehenden Auswahl.

15. **Canvas-Resize ist ein reines Canvas-Reframing.** `CanvasAnchor` legt fest,
    wie der alte Inhalt im neuen Canvas liegt: Wachsen fügt auf der
    Gegenseite transparente Fläche hinzu, Schrumpfen schneidet ab; bei
    ungeraden Deltas hält `Center` den `floor`-Anteil oben/links
    (`dx.div_euclid(2)`), `0`/`dx` gelten für die äußeren Bänder. Größen werden
    auf `[1, 16384]` geklemmt; gleiche Größe nach Clamping ist ein No-Op
    (`false`), und die Selection wird immer geleert.
16. **Freie Rotation expandiert auf die rotierte Bounding-Box.** 0/90/180/270
    sind exakte Pixel-Permutationen; alle anderen Winkel laufen über inverse
    bilineare Premultiplied-Sampling mit transparentem Außenbereich, d. h. sie
    können Farben an Kanten anti-aliasing-bedingt mischen. Der Winkel wird in
    `[0, 360)` normalisiert, NaN/Inf werden zu 0 (No-Op); wiederholte 45°-
    Rotationen vergrößern den Canvas jeweils erneut, da jede Rotation neu auf
    die Bounding-Box expandiert.
17. **Rotation/Canvas-Resize erzeugen keine History-Snapshots selbst.** Wie
    alle Dokumentmutationen muss die UI `history.record(before)` vorher
    aufrufen; die QA prüft den Undo-Pfad über `DocumentSnapshot`/`History`.

18. **Pixelate mittelt RGB pro achsenparallellem Block.** Blöcke sind am
    Canvas-Ursprung ausgerichtet (`block = (x/size, y/size)`), Randblöcke werden
    über die tatsächlich vorhandenen Pixel gemittelt. Alpha wird aus dem
    Quellpixel kopiert (nicht gemittelt), Größe 0/1 ist Identität, sonst
    `clamp(size, 2, 64)`. GPU weicht durch f32-Division an `.5`-Grenzen um
    maximal 1 LSB ab (QA-Toleranz 2).
19. **EdgeDetect ist Sobel auf der Rec.601-Luma-Ebene mit Edge-Repeat.**
    `m = clamp(sqrt(gx²+gy²)/4, 0, 1) * strength`, `strength` in `[0, 4]`
    (NaN→1); Ergebnis grau in allen drei Kanälen, Alpha byte-exakt.
    `strength = 0` ergibt ein **schwarzes** Bild (kein No-Op), daher ist
    EdgeDetect nie eine Identität; uniforme Bilder werden immer schwarz.
20. **Threshold ist ein harter Luma-Split.** `L >= level` → RGB 255, sonst 0
    (Gleichheit ist inklusiv); `level` in `[0, 1]` (NaN→0.5), Alpha bleibt
    exakt erhalten. Threshold ist nie eine Identität (schreibt immer 0/255);
    die GPU-Parität ist bit-exakt.

21. **Noise ist deterministisch und ortsabhängig.** Der additiv wirkende Wert
    kommt aus einem reinen wrapping-u32-Hash über *absolute* Pixelkoordinaten
    (Seeds 0 bzw. 0/1/2 für R/G/B), daher ist das Ergebnis bei gleichem Bild
    reproduzierbar, aber vom Crop-Ursprung abhängig. `amount` wird auf `[0, 1]`
    geklemmt (NaN→0; 0 = Identität), Monochrom nutzt einen Wert für alle Kanäle.
    Die GPU ist bit-exakt (Toleranz 0), Alpha bleibt byte-identisch.
22. **Sharpen klemmt auf [0, 1].** Der Kernel `[0,-1,0;-1,5,-1;0,-1,0]` läuft
    pro RGB-Kanal mit Edge-Repeat, das Ergebnis wird auf `[0,1]` geklemmt und
    mit `amount` (`[0, 2]`, NaN→1) zum Original gemischt. Dadurch sind
    Flachbilder und harte 0/255-Kanten (in 8-bit) Fixpunkte; Amount 0 ist
    Identität. GPU weicht um max. 1 LSB ab (QA-Toleranz 2).
23. **Emboss ist ein Luma-Relief.** Der Kernel `[-2,-1,0;-1,1,1;0,1,2]` läuft
    auf der Rec.601-Luma-Ebene (Edge-Repeat), wird um 0.5 zentriert und mit
    `amount` (`[0, 2]`, NaN→1) zum Original gemischt; `amount = 1` liefert ein
    neutrales Graustufen-Relief, Flachbilder werden uniform grau. Alpha bleibt
    exakt. GPU-Parität gemessen 0 LSB (QA-Toleranz 1).

24. **Shape-Koordinaten sind kontinuierlich.** `Rect`-Ecken sind Pixelkanten
    (`Rect::new(1,1,2,2)` deckt die Pixel (1,1)/(2,2) ganz), Linien-Endpunkte
    sind Pixelmitten (`(x+0.5, y+0.5)`). Rechtecke anti-aliasen analytisch über
    die Pixel/Rect-Überlappung (nur bei fraktionaler Outline-Breite sichtbar),
    Ellipsen über 4×4-Supersampling, Linien über eine analytische Distanz zum
    Segment (`clamp(breite/2 + 0.5 - distanz)`). Stroke-Breiten werden auf
    `[1, 16384]` geklemmt (NaN→1); ist der Stroke breiter als die Form, wird
    gefüllt. Selection-Coverage multipliziert die Shape-Coverage, Alpha wird
    mit `BlendMode::Normal` über den bestehenden Pixel geblendet.
25. **Text lebt in `vpaint-app` (fontdue + eingebettete DejaVu Sans).** Layout
    bricht an harten `
`, dann an Wortgrenzen, überlange Wörter zeichenweise;
    Rasterisierung respektiert Selection und Surface-Clipping, Alpha 0/leerer
    Text ist ein No-Op. Die Text-Tests laufen headless über
    `cargo test -p vpaint-app text`, sind aber wegen der Bin-Crate nicht aus
    `tests/qa` importierbar — QA deckt Tool-Verdrahtung und Workspace-Lauf ab.
26. **Shape-/Text-Tools sind keine Paint-/Selection-Tools.** `Tool::is_shape()`
    gilt nur für Rectangle/Ellipse/Line, `is_text()` nur für Text; Shortcuts
    sind U/O/L/T. Die UI entscheidet über Filled/Outline und Stroke-Breite; QA
    prüft das headless über `ShapeOptions`/die Dispatch-Mapping-Tests.

27. **Gruppen sind eine Ebene tief.** Gruppen enthalten Bitmap-Kinder (keine
    verschachtelten Gruppen): `Layer::group` flacht verschachtelte Gruppen beim
    Bauen eine Ebene herunter, und das Projektformat v2 **lehnt** verschachtelte
    Gruppen mit `IoError::NestedGroup` ab. Die aktive Ebene wird über
    `active_path` adressiert (`[top]` oder `[top, child]`, max. Tiefe 2);
    ungültige Pfade werden abgelehnt.
28. **Gruppenkomposition ist zweistufig.** Zuerst komponieren sich die Kinder
    (in Reihenfolge, eigene Visibility/Opacity/Blend je Kind), dann wird die
    Gruppensurface mit `group.visible/opacity/blend_mode` über die darunter
    liegenden Ebenen geblendet. `render_layers()` liefert für GPU/UI je
    Top-Level-Eintrag eine synthetische Bitmap (Gruppen-Kinder komponiert,
    Gruppenmetadaten erhalten, keine Gruppen mehr). `merge_down` und `flatten`
    reduzieren Gruppen auf Bitmaps; der BlendMode der unteren Ebene wird dabei
    wie dokumentiert verworfen.
29. **Projektformat v2 ist additiv.** `save_project` schreibt v2 nur, wenn
    Gruppen vorhanden sind, sonst weiterhin v1 (gruppenfreie Dokumente bleiben
    rückwärtskompatibel). Der Loader akzeptiert v1 flach und v2; Gruppen
    belegen im Byte-Budget zusätzlich eine transparente Platzhalter-Surface.
    Unbekannte Versionen (z. B. 3) werden abgelehnt.
30. **Gruppen-Strukturedits sind nicht bitmap-spezifisch.** Löschen/Moven/
    Duplizieren wirkt auf Top-Level-Einträge; `remove_layer` schützt weiterhin
    die letzte Ebene, `ungroup` lehnt das Auflösen der letzten leeren Gruppe ab.
    Die UI sperrt Group/Ungroup/Move über Enabled-Regeln, die QA headless gegen
    die Core-Guards spiegelt.

31. **Settings liegen app-privat in `vpaint-app`.** Gespeichert wird versioniert
    (Schema 1) als JSON unter `$XDG_CONFIG_HOME/vpaint/settings.json` bzw.
    `$HOME/.config/vpaint/settings.json`; fehlende/korrupte Dateien führen ohne
    Panik zu Defaults, Werte werden geklemmt, gespeichert wird atomar (Temp +
    Rename). Die MRU-Liste ist auf 10 Einträge begrenzt, dedupliziert und nutzt
    `last_path` als Fallback. Die XDG-Env-Auflösung ist über
    `config_dir_from`/`settings_path_from` unit-getestet (XDG-Vorrang,
    HOME-Fallback, ohne beide `None`).
32. **Clipboard-Konvertierung ist headless testbar, das System-Clipboard nicht.**
    `ClipboardImage` validiert Dimensionen/Byte-Länge und konvertiert verlustfrei
    zu/von `arboard::ImageData`; Copy nutzt bei Auswahl Bounding-Box + Coverage
    (leere Auswahl → `None`), Paste legt oben links an und clippt auf die
    Dokumentgröße. Die `arboard`-Anbindung selbst läuft nur in den App-Aktionen
    und wird per manuellem Smoke-Test (mit Display) geprüft.
33. **MRU-/Cut-Paste-Helfer sind UI-Pfade.** `remember_recent`,
    `clear_recent_files`, Copy/Cut/Paste-Aktionen sind an den Editor gebunden
    (Bin-Crate); QA prüft die zugrundeliegenden Helfer über die App-Tests und
    die Core-/Projekt-Contracts (z. B. Paste legt Layer/Surface konsistent an).

34. **Canvas-Fill legt die Füllfarbe unter die kopierten Pixel.** Bei
    `resize_canvas_anchored_with_fill` wird die neue Surface komplett mit
    `fill` (inkl. Alpha) initialisiert und der alte Inhalt am Anker-Offset
    darüber kopiert; nur die neu sichtbare Fläche zeigt die Füllung, bestehende
    Pixel bleiben byte-genau inkl. Alpha. Das gilt rekursiv für Gruppen-Kinder
    und den Gruppen-Platzhalter; Größen werden auf `[1, 16384]` geklemmt, die
    Selection wird geleert, gleiche Größe ist ein No-Op.
35. **Aktive-Ebene-Transformationen ändern die Dokumentgröße nicht.**
    `rotate_active_layer` dreht nur die aktive **Bitmap**-Ebene: 90/180/270 sind
    exakte Permutationen und werden bei nicht-quadratischer Canvas zentriert
    (transparentes Crop/Pad), andere Winkel laufen über inverse bilineare
    Premultiplied-Sampling in derselben Canvas-Größe. Winkel 0/NaN/Inf sind
    No-Ops; Gruppen (Top-Level oder als Kind) werden abgelehnt. Die
    Dokument-Selection bleibt bei Layer-Rotation/Flip erhalten (im Gegensatz zu
    Canvas-/Dokument-Operationen, die sie leeren).
36. **Layer-Flip betrifft nur die aktive Bitmap.** `flip_active_layer_*`
    spiegelt ausschließlich die aktive Bitmap (Top-Level oder Kind einer
    Gruppe), lässt Dokumentgröße, andere Ebenen und die Selection unverändert
    und lehnt Gruppen ab; doppelter Flip ist die Identität. Beide
    Transformationen werden von der UI über `can_transform_layer` freigeschaltet
    (nur Bitmap-Ziele) und gehören in die `record_before`-History.

37. **Gradient-Formeln und Pixelzentren.** Linear: `t = clamp(dot(p-from,
    to-from)/|to-from|², 0, 1)`, Radial: `t = clamp(|p-from|/|to-from|, 0, 1)`;
    Farben werden per Kanal in straight RGBA (`Rgba8::lerp`) interpoliert und
    mit `BlendMode::Normal` über den Bestand gemalt. Punkte adressieren
    Pixelzentren (die 0.5-Offsets heben sich auf), `from == to` füllt mit der
    Startfarbe, Selection-Coverage skaliert das Quell-Alpha, außerhalb der
    Surface wird geclippt. Extreme Koordinaten sind seit dem QA-Fix
    overflow-sicher (Cast vor Subtraktion).
38. **Tool-Vertrag nach Gradient/Clone Stamp:** `Tool::COUNT`/`ALL` sind jetzt
    **15** (Gradient, Clone Stamp); `Tool::Gradient` hat Shortcut `G`, ist
    `is_paint()` und serialisiert als `"gradient"`; `Tool::CloneStamp` hat
    Shortcut `S` und serialisiert als `"clone_stamp"`. Die UI prüft
    Degenerate-Drags über `gradient_is_degenerate` (`from == to`) und zeigt
    eindeutige Kind-Labels (Linear/Radial).

39. **Die Effekt-Vorschau ist CPU-only und app-privat.** Sie verkleinert die
    aktive Bitmap-Ebene bilinear auf max. 256 px lange Kante (Seitenverhältnis
    gerundet, min. 1 px), wendet den CPU-Effekt an und maskiert mit einer
    box-gesampelten Selection (2×2-Samples, weiche Kanten bleiben). Cache-Keys
    sind Effekt-Spec + gesampelte Surface-Signatur + Selection-Signatur
    (FNV-1a über ≤4 KiB plus gleichmäßige Stichproben), die Textur liegt als
    egui-`TextureHandle` im Cache. Leere Surfaces liefern `None` statt Panic.
    Die Helper sind wegen der Bin-Crate nur über `cargo test -p vpaint-app
    preview` testbar; der Core-Teil der Pipeline ist in
    `tests/effect_preview_contract.rs` abgedeckt.

40. **Curves ist eine stückweise lineare 5-Punkt-Kurve.** Kontrollpunkte sind die
    y-Werte an `x = 0,64,128,192,255` (`CURVE_KNOTS`); pro Segment wird in f64
    linear interpoliert, das Ergebnis kaufmännisch gerundet und auf `0..=255`
    geklemmt. Wichtig: das letzte Segment (192..255) hat die Spanne **63**, nicht
    64. Endpunkte sind für beliebige Kontrollpunkte konstant; nicht-monotone
    Kontrollpunkte sind erlaubt (die LUT ist dann nicht-monoton). Die LUT wird
    per RGB-Kanal angewandt, Alpha bleibt byte-identisch. Identität ist exakt
    `CURVES_IDENTITY`; Verhalten außerhalb der Knoten ist durch das LUT definiert.
41. **Curves ist auf der GPU bit-exakt.** Der pointwise LUT-Pfad lädt exakt
    `curves_lut(points)` in den Read-only-Storage-Buffer; QA misst Toleranz 0
    (inkl. 256×1-Byte-Rampe); Alpha byte-identisch. `EffectSpec::COUNT`/`ALL` sind
    damit **14** (mode 13, Label „Curves“); die UI-Graph-/Identity-Logik
    (`CurvesParams`) lebt in der Bin-Crate und ist über
    `cargo test -p vpaint-app curves` abgedeckt.

42. **Glow = Blur + Screen-Composition.** Die RGB-Kanäle werden mit demselben
    Gauß-Kernel wie `GaussianBlur` (Edge-Repeat) geblurrt, mit `intensity`
    skaliert/geklemmt und per Screen über das Original gelegt:
    `c' = clamp(1-(1-c)*(1-clamp(blur*intensity,0,1)), 0, 1)`; Alpha bleibt
    byte-identisch. `radius <= 0 || intensity <= 0` ist Identität; Radius wird
    auf `[0, 64]` (NaN→0), Intensität auf `[0, 4]` (NaN→1) geklemmt. Daraus
    folgt: eine Intensität < ~0.002 (≤0.5/255 LSB) ist nicht-identisch, kann
    aber keinen sichtbaren Byte ändern — die UI-NoOp-Regel nutzt die
    parameterbasierte `is_identity()`-Definition.
43. **Glow ist auf der GPU bit-exakt.** Der GPU-Pfad nutzt einen f32-Gauß
    (`blur32.wgsl`, Rgba32Float-Zwischenpuffer, Taps aus `gaussian_kernel`) und
    einen Screen-Combine (`glow.wgsl`) mit identischer Quantisierung wie
    `Rgba8::from_f32`; QA/GPU messen Toleranz 0, Alpha byte-identisch.
    `EffectSpec::COUNT`/`ALL` sind jetzt **15** (mode 14, Label „Glow“).

44. **Bildformat-Matrix.** Import: PNG, JPEG, WebP, BMP, TGA, TIFF, QOI, DDS
    (DXT **und** unkomprimiertes BGRA) und — bei aktivem Default-Feature `avif`
    über System-libdav1d — AVIF; zusätzlich JPEG XL, **falls** die externen
    libjxl-Tools `djxl`/`cjxl` installiert sind (`.jxl`, Extension-Routing; ohne
    Tools schlägt nur `.jxl` strukturiert fehl). Paint.NET (`.pdn`) wird über `jflib-img-pdn` importiert **und exportiert**
    (alle Ebenen mit Name/Opacity/Visible/Blend/DPI/ICC; Gruppen werden beim
    Export gerendert, atomarer Write). PNG-`iCCP`-Profile werden beim Import best effort nach sRGB
    konvertiert (ohne liblcms2 unverändert). Export: PNG, JPEG, WebP, BMP,
    TGA, TIFF, QOI, unkomprimiertes DDS, JXL (`cjxl -q 90`, lossy) und AVIF
    (`avifenc -q 90 --qalpha 100`, RGB lossy/Alpha lossless) — JXL/AVIF nur mit
    installierten Tools; ohne sie schlägt nur der jeweilige Export strukturiert
    fehl. Import-only-Formate gibt es damit keine mehr. TGA hat keine Magic-Bytes und benötigt die Endung
    `.tga`; alle anderen Formate werden am Content erkannt (Endung nur als
    Hinweis). Exporte schreiben atomar (Temp + Rename). `--no-default-features`
    entfernt AVIF-Decoding und die libdav1d-Build-Abhängigkeit.
45. **Export schreibt den sichtbaren Composite.** `save_image` komponiert die
    Layer und schreibt dieses Bild; `blend_over` normalisiert RGB-Werte unter
    Alpha 0 (transparente Pixel bleiben transparent, ihre RGB-Information geht
    verloren). Das gilt einheitlich für alle Exportformate und ist in den
    Roundtrip-Tests berücksichtigt. Größen-/Byte-Limits (`MAX_IMAGE_DIMENSION`,
    `MAX_DECODED_BYTES`) greifen bereits beim Header-Lesen, vor jeder
    Pixel-Allokation; kaputte Dateien liefern `IoError` statt Panics.

46. **Clone Stamp arbeitet gegen einen unveränderlichen Snapshot.** Der Offset
    ist `Quellanker − erster Zielpunkt` und bleibt für den gesamten Strich
    konstant; Zielpixel `p` sampelt `source[p + offset]`. Die Quelle wird als
    `&Surface`-Snapshot übergeben, daher kann der Stempel nie seine eigenen
    frisch gemalten Pixel lesen (kein Smearing). Compositing = Dab-Coverage
    (`falloff * opacity`, Falloff 1 innerhalb `radius*hardness`, linear auf 0 bei
    `radius`) × Selection-Coverage, straight-alpha `Normal`; Source-Pixel mit
    Alpha 0 werden übersprungen, OOB-Ziel-/Quellpixel ebenfalls. Bei opaker
    Quelle und Coverage 1 entspricht jeder bemalte Pixel exakt `source[p+offset]`.
    Das dirty Rect ist die exakte Bounding-Box der tatsächlich geänderten Pixel.
47. **Clone-Line-Stempel und UI-Status.** `clone_line` setzt Stempel alle
    `radius * spacing` Pixel (mindestens 1 px, Gesamtzahl auf 100 000 gedeckelt)
    und stempelt beide Endpunkte, sofern sie in der Surface liegen und die
    Quellpixel im Snapshot vorhanden sind; überlappende Dabs addieren partielle
    Coverage. Die UI setzt die Quelle per Alt+Klick **innerhalb** der Canvas,
    hält den Offset pro Strich konstant und schreibt den Undo-Snapshot nur,
    wenn der Stempel tatsächlich Pixel ändert (OOB/Opacity 0 = kein leerer
    History-Schritt).

48. **Oil Paint ist ein Kuwahara-Filter mit deterministischem Tie-Break.**
    `r = clamp(brush_size, 1, 8)`; vier `(r+1)²`-Quadranten inkl. Zentrum,
    Edge-Repeat, Rec.601-Luma-Populationsvarianz, Epsilon-Tie-Break `1e-5` in
    Reihenfolge TL→TR→BL→BR; Ausgabe = RGB-Mittel des varianzärmsten Quadranten,
    Alpha byte-identisch. Flatbilder sind byte-exakt, Oil Paint ist nie eine
    Identität (brush 0→1), brush_size >8 clamp auf 8. `EffectSpec::COUNT`/`ALL`
    sind jetzt **16** (mode 15, Label „Oil Paint“).
49. **Oil Paint ist auf der GPU ≤1 LSB zur CPU.** Der `neighborhood.wgsl`-Pfad
    implementiert dieselben Quadranten/Varianz/Tie-Break-Regeln (f32) und
    quantisiert am Ende; QA/GPU messen max. 1 LSB auf allen Pad-/Kanten-/Impuls-
    Größen, Flatbilder sind byte-exakt, Alpha byte-identisch.

50. **Import als Ebene platziert zentriert und clippt auf die Dokumentgröße.**
    Die Quelle wird auf eine transparente Surface der Dokumentgröße gesetzt,
    Offset = `(Dokument − Quelle)/2` per Rust-Integerdivision (bei ungeraden
    Deltas bleibt der größere Rand rechts/unten); Pixel außerhalb werden
    abgeschnitten, bestehende Ebenen bleiben unverändert. Der Ebenenname ist der
    getrimmte Dateistamm, Fallback „Importiert“.
51. **Import-Einfügung und UI.** Die neue Bitmap-Ebene wird als Top-Level direkt
    über der aktiven Top-Level-Ebene eingefügt (bei aktivem Gruppen-Kind über der
    Gruppe), wird selbst aktiv und ist per Undo rückgängig zu machen. Fehler beim
    Laden führen zu Status/Fehlertext, nie zu einer Dokumentmutation. Der
    Datei-Menü-Eintrag „Als Ebene importieren…“ ist immer aktiv; `Ctrl+O` auf
    einem Bild routet im Datei-Öffnen-Dialog in den Als-Ebene-Import.

52. **Motion Blur.** `d = round(clamp(distance, 0, 64))` mit half-away-from-zero
    (0.5→1, 1.5→2, 2.5→3); `2d+1` Taps bei `(round(t·cos(angle)),
    round(t·sin(angle)))` — Duplikate zählen, Edge-Repeat pro Achse, RGB-Mittel,
    Alpha vom Zentrum byte-identisch. Identity genau bei `d == 0`, also
    `distance < 0.5` (NaN/negative → 0); Winkel in Grad, endlich unverändert
    (periodisch, 450°==90°), NaN/Inf → 0. `EffectSpec::COUNT`/`ALL` sind jetzt
    **18** (mode 16 = Motion Blur, 17 = Pencil Sketch).
53. **Pencil Sketch.** Sobel wie EdgeDetect auf Rec.601-Luma,
    `edge = clamp((|grad|/4)·strength, 0, 1)`, Ausgabe `RGB = 1−edge` (weiß),
    Alpha byte-identisch; Flatbilder sind weiß. Strength clamp `[0,4]` (NaN→1),
    **nie** Identity (Strength 0 schreibt trotzdem Weiß). Beide Effekte sind auf
    der GPU bit-exakt (Toleranz 0 gemessen); die half-away-Rundung der
    Tap-Offsets ist im Shader identisch nachgebildet.

54. **Selection invertieren ist ein reines Coverage-Komplement.** `Selection::inverted`
    liefert `255 - coverage` pro Pixel (Receiver unverändert, Dimensionen bleiben,
    Involution, Empty↔Full), weiche Kanten bleiben weich.
    `Document::invert_selection` erzeugt immer eine Auswahl: ohne Auswahl eine
    Vollauswahl, bei passenden Maßen das Komplement, bei veralteten Maßen eine
    Vollauswahl; History-Verantwortung liegt beim Aufrufer (UI-Helfer
    `apply_selection_change_with_history`).
55. **Copy-Merged kopiert das Composite.** Quelle ist `doc.composite()`; ohne
    Selection wird die ganze Surface kopiert, mit Selection nur die Bounding-Box,
    wobei das Alpha jedes Pixels mit der Selection-Coverage multipliziert wird
    (weiche Kanten bleiben erhalten, RGB unverändert). Eine leere Selection
    liefert `None`; Dokument und Composite werden nicht verändert. UI-Shortcuts:
    Ctrl+I = invertieren, Ctrl+Shift+C = zusammengeführt kopieren, `I` allein
    bleibt der Eyedropper.

56. **DDS-Export ist unkomprimiertes BGRA.** `save_image` schreibt Magic +
    124-Byte-Header (`CAPS|HEIGHT|WIDTH|PITCH|PIXELFORMAT`,
    `DDPF_RGB|ALPHAPIXELS`, FourCC 0, 32 bpp, BGRA-Masks, `DDSCAPS_TEXTURE`,
    ein Mip), Pitch `width*4`, Top-Down-Zeilen mit straight Alpha — atomar über
    Temp + Rename. Der `image`-Decoder unterstützt nur DXT, daher erkennt der
    Fallback-Reader (nach Decode-Fehler) exakt dieses Layout (Magic, Flags,
    Masks, Mip ≤1) und liest die BGRA-Pixel selbst; DXT-Dateien gehen weiterhin
    durch `image`. Oversize-Header werden vor jeder Pixel-Allokation abgelehnt.

57. **History-Labels und Panel-Sprünge.** `record`/`record_labeled` legen den
    **Pre-Mutation**-Snapshot mit Label ab (Default „Änderung“); Labels wandern
    mit ihren Snapshots zwischen Undo- und Redo-Stack, `undo_label`/`redo_label`
    bezeichnen den nächsten Schritt, `undo_labels`/`redo_labels` sind
    neueste-zuerst. Limit ist ≥1 (Default 64), Trim entfernt die ältesten
    Undo-Einträge, `set_limit` trimmt sofort, `clear` leert beide Stacks und
    behält das Limit; jeder neue Record leert die Redo-Liste. Das Verlauf-Panel
    springt beim Klick auf Eintrag `i` um `i+1` Schritte (`undo`/`redo` in
    Schleife); jenseits des Stacks stoppt der Sprung ohne Fehler.

58. **Hue/Saturation arbeitet in HSL.** RGB (sRGB-codiert) → HSL (`h` in Grad
    0..360, Grau bei `max-min <= 1.19e-7` → `h=0,s=0`), dann
    `h=(h+hue) rem_euclid 360`, `s=clamp(s+sat)`, `l=clamp(l+light)` und
    klassisches hue2rgb zurück; Alpha byte-identisch. Shifts werden geklemmt:
    Hue **±180** (NaN→0; +240 wirkt wie +180, also Rot→Cyan, kein zweiter Wrap),
    Sättigung/Helligkeit `[-1,1]` (NaN→0, Infinities saturieren). Alle drei exakt
    0 = byte-exakter Early-Return-Identity; `is_identity` bewertet den
    sanitisierten Spec. `EffectSpec::COUNT`/`ALL` sind jetzt **19** (mode 18).
59. **Hue/Saturation ist auf der GPU ≤1 LSB zur CPU.** Der pointwise Shader
    (`effect.wgsl`) nutzt dieselben HSL-Formeln/Epsilon-Fälle, baut
    `rem_euclid` nach und rundet am Ende wie die CPU; QA/GPU messen 1 LSB,
    Alpha ist byte-identisch.

60. **PDF-Export ist ein einseitiges PDF 1.4 mit fünf Objekten.** Catalog →
    Pages → Page (`/MediaBox`, `/Resources` mit `/XObject /Im0`) → Flate-loser
    Content-Stream (`q … cm /Im0 Do Q`) → Bild-XObject (RGB8,
    `/Filter /FlateDecode`). xref-Tabelle + Trailer (`/Size 6`, `/Root 1 0 R`)
    und `startxref` sind konsistent; die Datei wird atomar (Temp + Rename)
    geschrieben und ist bei gleicher Eingabe deterministisch.
61. **PDF-Seiten und Bildplatzierung.** A4 = 595.28×841.89 pt, Letter =
    612×792 pt; das Bild wird proportional skaliert (auch hochskaliert) und im
    Bereich `Seite − 2·margin` zentriert; `ImageSize` macht die Seite exakt so
    groß wie das Bild (1 px = 1 pt) und ignoriert den Rand. Seiten über
    `MAX_PDF_PAGE_POINTS` (14.400 pt) werden abgelehnt. Das Bild ist das
    Composite **über Weiß geflattet** (Alpha 0 → weiß), weil PDF-Druck keine
    Transparenz zeigt; Fehler sind strukturierte `IoError`-Varianten
    (`InvalidPdfOptions`, `PdfPageTooLarge`, `InvalidDimensions`, `WriteFile`,
    `PdfWrite`).

62. **Ebenen-Transformation (Rotation + Zoom).** `transform_active_layer`
    rotiert im Uhrzeigersinn und skaliert uniform um das Ebenenzentrum, wobei
    die Dokumentgröße unverändert bleibt: Inverse Mapping `source = centre +
    rotate(dest − centre, −angle) / scale` mit bilinearem Premultiplied-Sampling
    (außerhalb transparent). Winkel werden normalisiert (NaN/Inf → 0), Scale
    clampt auf `[0.01, 16]` (NaN → 1). 90/180/270 mit Scale 1 sind exakte, ins
    Canvas zentrierte Permutationen (bei Nicht-Quadrat wird geclippt/gepolstert).
    Identity (`angle == 0 && scale == 1`) liefert `false`; Gruppen `false`,
    Bitmap-Kinder einer Gruppe sind gültige Ziele. Selection und andere Layer
    bleiben unverändert, Undo ist Sache des Aufrufers (UI zeichnet nur bei
    `true` einen Schritt auf).
63. **UI-Parameter sind strenger als der Core.** Der Transform-Dialog clampt
    den Winkel auf ±180° (0.1°-Rundung, NaN→0) und die Skalierung auf 0.1…4
    (0.01-Rundung, non-finite→1); die NoOp-Regel (`Winkel 0 && Scale ≈1`) prüft
    die sanitisierten Werte, bevor der Core aufgerufen wird. Die Core-Clamps
    (`0.01…16`) gelten für direkte API-Aufrufe.

64. **Erweiterte Settings-Felder.** Die Settings-Datei (Schema 1) enthält neben
    Farben/Pinsel/Shapes/Gradient/MRU jetzt `undo_limit` (Default 64, Clamp
    1..=256), `checkerboard` (Default `true`) und `checker_size` (Default 8,
    Clamp 4..=64). Laden bleibt robust (fehlend/korrupt → Defaults, atomares
    Speichern); das Undo-Limit wird beim Start in `History::new` gesetzt und im
    Einstellungsdialog sofort via `set_limit` angewendet (Trim der ältesten
    Einträge, Erhöhen holt nichts zurück). Reset stellt die drei Defaults wieder
    her.
65. **Checkerboard ist eine 2×2-Repeat-Textur mit zoom-skalierter Zelle.**
    Hell 190 / Dunkel 135, Nearest-Filter, 2×2-Muster (Zellparität
    `(cx+cy) % 2`); die Bildschirm-Zellgröße ist
    `clamp(checker_size, 1, 128) · clamp(zoom, 0.01, 64)`, mindestens 0,5 px,
    damit die UV-Rechnung definiert bleibt. Der Dialog bietet Zellgrößen 4…64
    (Teilmenge des Helper-Clamps); der Canvas-Außenbereich bleibt unverändert.

66. **JPEG XL ist ein optionales Tool-Format.** `.jxl` wird über die Endung
    geroutet (case-insensitiv, **kein** Content-Sniffing — eine umbenannte
    JXL-Datei ohne `.jxl` wird als `UnsupportedFormat` abgelehnt). Import läuft
    über `djxl` in eine Temp-PNG im Quellverzeichnis und dann durch den normalen
    PNG-Loader (gleiche Dimensions-/Byte-Limits, RGBA8, Name = `.jxl`-Stamm);
    Export schreibt Composite-PNG, `cjxl -q 90` (lossy VarDCT) und benennt
    atomar um. Temporäre Dateien (`.vpaint-jxl-*`) werden auf Erfolg und allen
    Fehlerpfaden entfernt; fehlende Tools oder Tool-Fehler sind strukturierte
    `IoError`-Varianten (`ExternalToolNotFound`/`ExternalToolFailed`). q90 ist
    lossy: QA akzeptiert max. 32 LSB pro Kanal und Mittel ≤6 (Alpha bleibt
    exakt); ohne installierte Tools skippen die JXL-Tests mit Grund, alle
    anderen Formate bleiben unberührt.

67. **Ebenen-Thumbnails.** Pro `LayerId` hält der Panel-Cache eine egui-Textur
    mit max. **48 px** langer Kante (Aspect per Rundung, beide Seiten ≥1, kein
    Upscaling; 0-Größen → keine Textur). Gruppen-Thumbnails sind das Composite
    der Kinder (`render_layers()`-Surface), Kinder werden einzeln gecacht –
    auch wenn eine kollabierte Gruppe ihre Zeilen versteckt. Aufgefrischt wird
    nur bei Dokumentänderungen; IDs ohne Quelle werden entfernt (stale removal),
    gleiche Größe aktualisiert die Textur in place. Die UI zeigt Thumbnails in
    einer 40-px-Box mit erhaltenem Aspect (1-px-Mindestbreite); die Zeilen sind
    topmost-first, Kinder unter ihrer Gruppe.

68. **AVIF-Export ist ein optionales Tool-Format.** `.avif` wird über die Endung
    geroutet (case-insensitiv) und mit `avifenc -q 90 --qalpha 100` aus einem
    Temp-PNG im Zielverzeichnis erzeugt; Output-Prüfung + atomarer Rename, Temp-
    Dateien (`.vpaint-tool-*`) werden auf allen Pfaden entfernt. RGB ist lossy
    (QA akzeptiert max. 24 LSB/Kanal, Mittel ≤6), **Alpha bleibt via
    `--qalpha 100` exakt**. Fehlende Tools/Tool-Fehler sind strukturierte
    `IoError` (`ExternalToolNotFound`/`ExternalToolFailed`/
    `ExternalToolOutputMissing`); AVIF-Import bleibt unverändert beim
    `image`-Decoder. Ohne `avifenc` skippen die Export-Roundtrips mit Grund, alle
    anderen Formate bleiben unberührt.

69. **Text-Formatierung nutzt eingebettete DejaVu-Fonts.** Vier Varianten
    (Regular/Bold/Oblique/BoldOblique) liegen unter `assets/` und werden per
    `fontdue` geladen; fehlt eine Stilvariante, fällt die Auswahl auf Regular
    zurück (ohne Regular gibt es keine Glyphen). `TextStyle` bildet
    (bold, italic) auf den Slot ab, `TextAlign` (Links/Zentriert/Rechts) liefert
    den Zeilen-Offset (negative Breiten → 0). Das Layout bricht an Wortgrenzen um,
    überlange Wörter zeichenweise, harte Newlines bleiben erhalten; Schriftgröße
    4…512 (NaN→32). Gerendert wird straight-alpha über `blend_over` mit
    Selection-Coverage und Surface-Clipping; Alpha 0/leer/0-Größe sind No-Ops.

70. **Move Selected Pixels** hebt die ausgewählten Pixel in eine Floating-Surface
    (Bounds = Selection-Bounds ∩ Surface): floating α = `floor(α·coverage/255)`,
    die Basis behält `floor(α·(255−coverage)/255)` (Farben bleiben, Split verliert
    ≤1 LSB). Beim Drag wird `cleared + floating@(bounds+offset)` (Normal)
    komponiert; Offset `(0,0)` liefert exakt das Original. Die Auswahlmaske wandert
    mit (Clipping am Canvas). Ohne Auswahl wird die ganze Ebene verschoben
    (Fallback), leere Auswahl/0-Größe liftet nicht. History wird erst bei
    tatsächlicher Bewegung aufgezeichnet (Label „Auswahl verschieben"); Undo
    stellt Pixel und Selection wieder her. Gruppen werden von `begin_move`
    abgewiesen (Bitmap-Kinder sind gültig); Move-Shortcut ist **M** (kein „V").

71. **Farbwahl: HSV, Hex und Palette.** `rgb_to_hsv` liefert Hue in Grad
    (0..360), S/V in 0..1; Graustufen H=S=0. `hsv_to_rgb` wrappt Hue per
    `rem_euclid(360)`, klemmt S/V auf `[0,1]` (NaN→0) und setzt Alpha separat.
    Hex akzeptiert `#RRGGBB`, `RRGGBB`, `#RGB`, `RGB` (getrimmt,
    case-insensitiv), Kurzform expandiert ×17, Alpha ist immer 255; formatiert
    wird uppercase `#RRGGBB`. Die Palette hat 24 deckende, eindeutige Farben
    (Graurampe 0/64/128/192/255 + Farbrad + Pastell/Dunkeltöne); der Picker
    adressiert standardmäßig `Primary`, die Sekundärfarbe wird explizit gewählt.
    Die produktiven Helfer sind app-privat (7 App-Tests); QA pinnt die Formeln
    als unabhängigen Spez-Contract.

72. **Layer-Textur-Cache im GPU-Compositor.** Pro gerendertem `LayerId` wird
    eine `Rgba8Unorm`-Textur mit FNV-1a-Signatur über `Surface::as_bytes()`
    gehalten. `composite` lädt nur geänderte **sichtbare** Layer (visible,
    Opacity > 0, Dokumentgröße), pruned IDs, die nicht mehr in
    `render_layers()` vorkommen (hidden Layer bleiben gecacht), leert den Cache
    bei Canvas-Größenwechsel und nutzt für Gruppen die synthetische
    `render_layers()`-Textur statt der Kinder. `last_layer_uploads()` und
    `cached_layer_count()` sind öffentliche Metriken; das Ergebnis bleibt
    bit-identisch zur CPU-Referenz. Die Display-Textur hat keinen öffentlichen
    Readback — visuelle Parität wird in der GPU-Crate gemessen, die Cache-Zahlen
    in der QA-Suite.

73. **Dirty-Rect-Uploads.** Beim Pinseln/Kopierstempeln akkumuliert die UI pro
    **Top-Level-Bitmap**-Ebene Dirty-Rects zur Bounding-Box (leere/None ignoriert,
    Ebenenwechsel ersetzt, Gruppen/Kinder deaktivieren Partial) und übergibt sie
    als `PartialUpload { layer_id, rect }` an
    `GpuEngine::composite_with_partial`. Die Engine schreibt nur den auf die
    Canvas geclippten Rect (`bytes_per_row = Breite·4`, Origin = Rect) in die
    gecachte Textur und aktualisiert die Signatur auf den aktuellen
    Surface-Stand → nächster unveränderter Frame = **0 Uploads/0 Bytes**.
    Unbekannte ID/Gruppe/fehlender Cache/Größenwechsel/leerer oder komplett
    außerhalb liegender Rect → Full-Upload-Pfad. `last_upload_bytes()` misst die
    Bytes des letzten Composite; das Rendering bleibt bit-identisch.

74. **Grid & Lineale.** Das Dokumentraster zeigt Linien an Vielfachen von
    `grid_size` (Default 32, Clamp 4…256, Default aus) im sichtbaren
    Dokumentbereich: erster Wert `floor(start/step)·step`, aufsteigend bis
    `end`, maximal 4096 Linien (kein Endlos-Loop bei extremer Auflösung); Origin
    ist Dokument (0,0), negative Koordinaten funktionieren. Die Lineale (Default
    an, 18 px dick) wählen eine „schöne“ Schrittweite aus
    `1,2,5,10,20,50,100,200,500,1000,2000,5000,10000,20000`, sodass
    `step·zoom ≥ min_px` (Default 50, NaN→50, Zoom <0.01/NaN→1); Ticks sind die
    Rasterlinien dieser Schrittweite, Labels die Dokumentkoordinate als Ganzzahl.

75. **Linux-Packaging (lokal, ohne Root).** `scripts/install-local.sh` baut bei
    Bedarf `target/release/vpaint` und installiert nach `$PREFIX` (Default
    `~/.local`): Binary unter `lib/vpaint/vpaint`, Symlink
    `bin/vpaint -> ../lib/vpaint/vpaint`, SVG-Icon unter
    `share/icons/hicolor/scalable/apps/vpaint.svg`, Desktop-Datei unter
    `share/applications/vpaint.desktop` (`Exec=vpaint %F`, Icon `vpaint`) und
    MIME-XML unter `share/mime/packages/vpaint.xml` (`*.vpaint` =
    `application/x-vpaint`, case-insensitiv). Caches
    (`update-desktop-database`/`update-mime-database`/`gtk-update-icon-cache`/
    `xdg-mime`) sind best effort. `--help` → Exit 0, unbekanntes Argument →
    Exit 2; `--uninstall`/`uninstall-local.sh` entfernen ausschließlich die
    eigenen Dateien (Fremddateien bleiben, leere Verzeichnisse werden nur dann
    entfernt), wiederholtes Uninstall ist idempotent. Die QA-Suite validiert
    Desktop/MIME/SVG mit den System-Tools (sofern installiert) und führt einen
    vollständigen Install/Uninstall-Zyklus in einem temporären `PREFIX` aus.

76. **DPI-Metadaten.** Dokumente haben `dpi_x`/`dpi_y` (`DPI_DEFAULT=96`,
    Clamp `[1,1000]`, NaN→96, Infinities saturieren). `Document::new`/
    `from_surface`/`from_layers` starten bei 96; `new_with_dpi`/`set_dpi`
    sanitisieren beide Achsen, ohne Pixel, Größe oder Layer zu ändern. Snapshots
    tragen die Werte, `restore` repariert ungültige alte Snapshots; History
    Undo/Redo stellt sie gemeinsam mit dem Zustand wieder her. Alle Bild-/Layer-
    Operationen (Resize, Rotate/Flip, Transform, Selection, Gruppen, Flatten)
    erhalten die Auflösung. Das Projektformat speichert DPI nur in Schema v2 als
    optionale `dpi_x`/`dpi_y` (fehlend → 96, Out-of-Range wird beim Laden
    geklemmt, Nicht-Float ist ein Schemafehler); v1-Dateien haben keine
    DPI-Felder und laden immer mit 96 (Extra-Felder werden ignoriert).
    Custom-DPI erzwingt v2, auch ohne Gruppen; Änderungen an der Auflösung sind
    ein eigener History-Schritt (UI-Dialog „Größe ändern…“).

77. **ICC-Farbmanagement ist optional und best effort.** `vpaint-color` lädt
    `liblcms2.so.2`/`liblcms2.so` zur Laufzeit; fehlt sie, liefern alle
    Einstiegspunkte `ColorError::LibraryMissing` und Aufrufer behalten ihre
    Pixel. `convert_to_srgb(profile, &mut rgba)` arbeitet in-place auf
    straight-alpha RGBA8 (Alpha unverändert, Länge muss ein Vielfaches von 4
    sein, leer = No-op), erzeugt pro Aufruf eigene lcms2-Transforms (thread-safe)
    und ist für ein sRGB-Profil nahezu identisch (≤1 LSB RGB). PNG-Import liest
    den `iCCP`-Chunk selbst (Keyword ≤79 B, zlib, Profil 128 B…16 MiB, vor IDAT)
    und konvertiert best effort; fehlende/korrupte/zu große Profile, ein Fehler
    von lcms2 oder eine fehlende Bibliothek lassen die dekodierten Pixel
    unverändert. Export schreibt sRGB ohne eingebettetes Profil.

78. **14 Blend-Modi.** `BlendMode::ALL`/`COUNT` = 14 (IDs 0…13): Normal,
    Multiply, Screen, Overlay, Darken, Lighten, Difference, Add, **Color Burn,
    Color Dodge, Reflect, Glow, Negation, Xor**. Formeln (auf `[0,1]`
    geclammten Kanälen): ColorBurn `s=0→0` sonst `1-min(1,(1-b)/s)`; ColorDodge
    `s=1→1` sonst `min(1,b/(1-s))`; Reflect `s=1→1` sonst `min(1,b²/(1-s))`;
    Glow `b=1→1` sonst `min(1,s²/(1-b))`; Negation `1-|1-b-s|`; Xor
    `b+s-2bs`. Serde-Namen (`color_burn`…`xor`) sind Teil des Projektschemas.
    Die GPU reproduziert die Formeln (Alpha byte-exakt, RGB-Toleranz 2, gemessen
    0 LSB) und rundet Zwischenergebnisse CPU-identisch; die UI-ComboBox listet
    `BlendMode::ALL` vollständig.

79. **PDN (Paint.NET) über `jflib-img-pdn`.** Import und Export laufen über den
    MS-NRBF-Codec: Ebenen bottom-up (BGRA mit ggf. gepaddetem Stride →
    straight RGBA8), Name (UTF-8 lossy), Opacity (`u8/255`, export quantisiert),
    Sichtbarkeit und **alle 14** Paint.NET-Blendmodi (PDNB_*↔`BlendMode`);
    DPI aus `MeasurementUnit`+dots-per-unit (inch direkt, cm×2.54, pixel→96);
    eingebettetes ICC wird best effort nach sRGB konvertiert (fehlende liblcms2/
    kaputte Profile → Pixel unverändert). Gruppen existieren in PDN nicht und
    werden beim Export über `render_layers()` zu Bitmaps (deren Metadaten
    bleiben). Export schreibt Metadaten + DPI + sRGB-ICC atomar (temp+rename);
    `.pdn` ist über `load_image`/`load_project`/`save_project` geroutet,
    `save_image` lehnt PDN-Export ab. Grenzen: Datei ≤1 GiB (`PdnTooLarge`, nur
    Metadaten), Decode-Cap 16384² (`ImgDec.maxpx`), Editor-Dimensions-/Budget-
    Limits (`DimensionTooLarge`/`ByteBudgetExceeded`), Codec-Fehler →
    `PdnDecode`/`PdnEncode` mit negativem jflib-Code. Nur die Opacity-
    Quantisierung (u8) und der sRGB-ICC-Roundtrip (±1 LSB RGB) sind verlustig.

82. **Auto Level (COUNT = 24, Modus 23).** Parameterlos; pro RGB-Kanal wird
    datenabhängig auf die volle Spanne gestreckt:
    `min/max = auto_level_channel_stats` (normalisiert, R/G/B, Alpha ignoriert;
    leere Surface → `[(0,1);3]`), `c' = clamp((c−min)/(max−min))`. Ein Kanal
    mit 8-Bit-Spanne < `AUTO_LEVEL_MIN_SPAN` (`1/255`) bleibt unverändert; der
    Vergleich läuft in 8-Bit-Schritten, eine 1-Stufen-Spanne (100/101) wird
    gestreckt (→ 0/255). Alpha ist byte-identisch. Auto Level ist nie eine
    parameter-level Identität (Flatbild ist ein datenabhängiger No-Op; die UI
    erkennt ihn am Ergebnis und spart den History-Schritt). GPU: CPU berechnet
    die (min,span)-Uniforms, Shader streckt mit identischer 8-Bit-Schwelle;
    Parität ≤1 LSB (gemessen 1), Alpha byte-exakt. Serde `"auto_level"`.

83. **Vignette (COUNT = 25, Modus 24).** `Vignette { amount, radius }`
    (Defaults 0.5/0.5, beide `[0,1]`; NaN→0 bzw. 0.5): normalisierte
    Koordinaten `nx=(x+0.5)/w−0.5`, `ny=(y+0.5)/h−0.5`,
    `d = sqrt(nx²+ny²)/0.70710678` (1 an den idealen Ecken),
    `t = clamp((d−radius)/(1−radius))` (bei `radius==1` nur ideale Ecken),
    Smoothstep `falloff = t²(3−2t)`, `factor = clamp(1−amount·falloff)`; RGB
    wird mit `factor` multipliziert, Alpha ist byte-identisch. Identity genau
    `amount == 0` (Radius dann irrelevant). Referenz 9×9 weiß: amount 1/r0 →
    Zentrum 255, Ecke 9, Kantenmitte 79; r0.5 → 255/32/213; amount 0.5/r0 →
    Ecke 132; r1 unverändert; 1×1 unverändert. GPU nutzt dieselbe Formel mit
    `textureDimensions` (Parität gemessen 0 LSB), Serde `"vignette"`.

84. **Recolor-Tool (Tool 16, Shortcut R).** Ein Pixel matcht, wenn die größte
    Per-Kanal-Distanz über **R, G, B, A** zur Zielfarbe `<= tolerance` ist
    (`0` = exakt inkl. Alpha). Treffer werden per Brush-Falloff × Opacity ×
    Selection-Coverage in Richtung Zielfarbe ge-lerpt (jeder RGB-Kanal einzeln,
    gerundet); **Alpha wird nie geändert**, das Dirty-Rect enthält nur
    tatsächlich geänderte Pixel. Kein Treffer/Opacity 0 → `None`; Dabs werden an
    der Surface geclippt, komplett außerhalb/leere oder 0-große Surface →
    `None`. `recolor_line` stempelt Dabs entlang der Strecke (Endpunkte immer,
    Spacing `radius*spacing`, Non-Match-Pixel werden übersprungen, from==to
    einmal). Recolor ist ein Paint-Tool (`is_paint`, nicht Selection/Shape/Text),
    serde `"recolor"`; `Tool::COUNT` ist damit **16**.

85. **History-Speicherlimit & Kompression.** Zusätzlich zum Count-Limit hält
    `History` ein Byte-Budget (`set_memory_limit(bytes)`, `0` = unbegrenzt,
    Default 0; `memory_limit()`/`memory_usage()`/`snapshot_bytes()`); die
    Schätzung ist `128 + name.len() + 8·active_path.len() +
    Σ Layer(128 + name.len() + surface.as_bytes().len() + Kinder rekursiv) +
    Auswahl(64 + width*height)` (`Document::new(1,1)` = 286 B, `new(4,4)` =
    346 B). Bei Überschreitung werden Einträge **erst mit Deflate Level 1
    komprimiert** (`compressed_count()`, `memory_usage` zählt dann die
    komprimierten Bytes; binärer Snapshot-Codec `SNAPSHOT_CODEC_VERSION=1` mit
    `encode_snapshot`/`decode_snapshot`, Groups/Selection/DPI/Pixel), und nur
    wenn das Limit weiterhin nicht hält, werden älteste Undo-Einträge entfernt
    (min. 1 bleibt, auch wenn er allein über dem Limit liegt). Undo/Redo
    dekomprimieren transparent und behalten Labels/Counts; Anheben des Limits
    oder `0` dekomprimiert nichts, ohne Limit wird nie komprimiert. Der Codec
    lehnt Garbage, Truncation und Trailing-Bytes mit `None` ab (kein Panic).
    Die App klemmt den MiB-Wert auf 64…8192 (Default 1024), zeigt
    „x.x MiB / Limit“ bzw. „/ unbegrenzt“ sowie „N komprimiert“.
86. **Ink Sketch (COUNT = 27, Modus 25).** Sobel-Kernel auf der
    Rec.601-Luma (edge-repeat, wie PencilSketch), `mag = |g|/4` (clamp 0…1),
    `edge = clamp(mag·strength)`, `c' = c·(1−edge)` je RGB-Kanal (Quellfarbe
    bleibt, wird nie aufgehellt), Alpha byte-identisch. `strength` 0…4,
    NaN→1; `strength<=0` ist eine byte-exakte Kopie, ein Flatbild ist immer
    unverändert. **Clouds (Modus 26).** Deterministisches 4-Oktaven-Value-Noise
    (fBm): wrapping-u32-Lattice-Hash (Referenzwerte in TESTING.md), bilineare
    Interpolation mit Smoothstep `t²(3−2t)`, Amplituden `0.5^o`, Summe/1.875;
    Ausgabe `round(value·255)` als graue RGB, Alpha byte-identisch, völlig
    unabhängig vom Quell-RGB. `scale` 4…256 px pro Feature (NaN→64), `seed`
    beliebiges u32. GPU: InkSketch bit-exakt (0 LSB), Clouds ≤1 LSB, Alpha
    jeweils byte-exakt; Serde `ink_sketch`/`clouds`.

87. **Drop Shadow (COUNT = 28, Modus 27).** `DropShadow { offset_x, offset_y,
    radius, opacity, color }`: Quell-Alpha-Maske → Gauß-Blur (bestehender
    Kernel/Taps, edge-repeat) → Verschiebung um den Offset (außerhalb 0) →
    Tönung `color.rgb`; Schatten-Alpha
    `clamp(blurred_alpha·opacity·color.a/255)`. Komposition: Quelle **Normal
    über** Schatten, d. h. volle Quellpixel bleiben byte-exakt, der Schatten
    erscheint hinter transparenten/halbtransparenten Pixeln; **die
    Ausgabe-Alpha wird dadurch verändert** (Ausnahme von der
    Byte-Identitäts-Alpha-Liste). Offsets clampen ±4096, Radius 0…64
    (NaN→0, `sanitize_gaussian_radius`), Opacity 0…1 (NaN→1). Identity genau
    `radius < 0.5 && opacity <= 0` (byte-exakt; `opacity==0` ist auch bei
    größerem Radius ein datenabhängiger No-Op). Referenz 7×7: weißes Pixel
    (2,2), Offset (2,1), Radius 0 → Quelle unverändert, Schatten `(0,0,0,255)`
    bei (4,3); Opacity 0.5 → α127/128; `color.a=128`×0.5 → α63/64; Quelle α128
    über Schatten α128 → α≈192. GPU bit-exakt (0 LSB), Alpha exakt; Serde
    `drop_shadow`, Defaults Offset 4, Radius 6, Opacity 0.5, Farbe Schwarz.

88. **Outline (COUNT = 29, Modus 28).** `Outline { width, color }` (Default
    Breite 3, Farbe Schwarz): Die Quell-Alpha-Maske wird mit einem
    **Kreis-Max-Filter** dilatiert (`dx²+dy² <= width²`, Radius = width,
    edge-repeat), mit `color.rgb` getönt; Outline-Alpha =
    `clamp(dilated_alpha·color.a/255)`. Die Quelle wird **Normal über** der
    Outline komponiert (volle Quellpixel und das Innere bleiben byte-exakt; die
    Kontur erscheint nur um die Alpha-Silhouette), wodurch **die Ausgabe-Alpha
    verändert wird** (Ausnahme von der Byte-Identitäts-Alpha-Liste).
    `width` clampen 1…64 (0→1); Outline ist **nie** eine parameter-level
    Identity. Referenz 7×7: weißes Pixel (3,3), Breite 1 → rote 4-Nachbarn mit
    α255, Diagonalen α0 (Kreis); Breite 3 → (5,5) Kontur, (6,4) außerhalb;
    color.a=128 → Kontur-α127/128; halbtransparente Quelle α128 über roter
    Outline → Zentrum α≈192, r255; `outline_alpha<=0` → Quelle byte-exakt. GPU
    bit-exakt (0 LSB), Alpha exakt; Serde `outline`.

89. **Additive Sharpen-/Emboss-Varianten (COUNT = 31).** Die bestehenden
    `Sharpen` (Mode 11, 5-Kernel) und `Emboss` (Mode 12, 3×3) bleiben
    unverändert (Serde `sharpen`/`emboss`); neu sind:
    **SharpenLaplacian { amount }** (Mode 29, Default 1,0): 4-Nachbar-Laplacian
    je RGB-Kanal `c' = clamp(c + amount·(4c−l−r−u−d))` auf normalisierten
    sRGB-Werten (edge-repeat), amount 0…10 (NaN→0), amount≤0 Identity,
    Alpha byte-identisch. Referenz: Flat byte-exakt; 5×5 grau128+weiß Mitte →
    Mitte 255, Nachbar 1 bei amount 1, 65 bei 0,5.
    **DirectionalEmboss { angle, strength }** (Mode 30, Defaults 45°/1,0):
    `off = (round(cos θ), round(sin θ))`, `v = clamp(128 + (luma(x−off) −
    luma(x+off))·strength)` auf 0…255-Luma (edge-repeat), Ausgabe grau,
    Quell-Alpha byte-identisch; angle 0…360 (NaN→45), strength 0…10 (NaN→1);
    nie Identity. Graukeil 0/64/128/192/255: angle 0 → `[64,0,0,1,65]`,
    angle 180 → `[192,255,255,255,191]`, angle 90 → 128; 1×1 → 128 mit
    Quell-Alpha. GPU-Parität ≤1 LSB (gemessen 1), Alpha exakt.

90. **Radial Blur (31) / Zoom Blur (32), COUNT = 33.** Beide verwenden
    `BLUR_SAMPLE_COUNT = 16` Samples pro Pixel mit Zentrum
    `((w−1)/2, (h−1)/2)`, `t = k/15`, Nearest-Neighbour-Sampling mit
    `+NEAREST_SAMPLE_BIAS` (`1e-4`, deterministischer `.5`-Tie-Break) und Clamp;
    **RGBA wird gemittelt (Alpha inklusive)** und mit `Rgba8::from_f32`
    quantisiert — diese Effekte sind daher **nicht** alpha-byte-erhaltend
    (Compose-Exception). RadialBlur (`angle_degrees`, Default 15, clamp 0…360,
    NaN→15) rotiert den Radiusvektor um `t·angle`; ZoomBlur (`amount`, Default
    0,1, clamp 0…1, NaN→0,1) tastet `c + v·(1−t·amount)` ab. `angle/amount <= 0`
    sind byte-exakte Identities; Flatbilder und 1×1 sind byte-exakt, das
    Zentrum eines ungeraden Bildes bleibt unverändert. GPU-Parität: RGB ≤2,
    Alpha ≤2 (Mittelung, gemessen 1 LSB), Identities/Flat byte-exakt; Serde
    `radial_blur`/`zoom_blur`.

91. **Bulge (33) / Twist (34), COUNT = 35.** Beide verzerren um das Zentrum
    `((w−1)/2,(h−1)/2)` mit `half_diag = sqrt(cx²+cy²)` und
    `r = dist/half_diag` (Ecken r=1); das **RGBA des Samples wird inklusive
    Alpha** geschrieben (Nearest mit `+NEAREST_SAMPLE_BIAS` = `1e-4`,
    clamped) — daher alpha-**nicht**-byte-erhaltend. **Bulge** (`amount`,
    Default 0,5, clamp −1…1, NaN→0): `r_src = r^(1/(1+amount))`, Sample
    `c + v·(r_src/r)`; bei `amount = −1` wird r<1 auf das Zentrum abgebildet,
    die Ecken (r=1) bleiben. **Twist** (`angle_degrees`, Default 30, clamp
    −360…360, NaN→30): Rotation um `angle·(1−r)` bei gleichem Radius (Ecken
    bleiben). Identities: Bulge `amount==0`, Twist `angle==0` (byte-exakt);
    Flatbilder/1×1 sind byte-exakt, das Zentrum unverändert. GPU bit-exakt
    (0 LSB RGB), Alpha gesampelt (≤2 LSB Toleranz); Serde `bulge`/`twist`.

92. **Black & White (35) / Median Blur (36), COUNT = 37.** Beide sind **Alpha
    byte-identisch** und **nie** parameter-level Identities.
    **BlackAndWhite** (`red`, `green`, `blue`; Defaults 0,299/0,587/0,114,
    clamp 0…2, NaN→Defaults): `sum = red+green+blue`; bei
    `sum <= f32::EPSILON` Fallback auf Rec.601;
    `v = clamp((R·red + G·green + B·blue)/sum)` wird in RGB geschrieben.
    Referenz (200,100,50): Default→124, (1,0,0)→200, (2,1,1)→138,
    (0,0,0)→124; Grau bleibt 128. **MedianBlur** (`radius`, Default 2, clamp
    1…5, 0→1): Per-Kanal-`u8`-Median des `(2r+1)²`-Fensters (edge-repeat,
    Index len/2), Alpha vom Quellpixel; Flatbilder byte-exakt, ein
    Einzelimpuls verschwindet (5×5 radius1–3 komplett schwarz). GPU bit-exakt
    (0 LSB), Alpha exakt; Serde `black_and_white`/`median_blur`.

93. **Surface Blur (37) / Red Eye Removal (38), COUNT = 39.** Beide
    **Alpha byte-identisch**. **SurfaceBlur** (`radius`, Default 2, clamp 1…5,
    0→1; `threshold`, Default 32, 0…255): `luma255 = 255·(0.299r+0.587g+
    0.114b)`; pro Pixel wird das `(2r+1)²`-Fenster (edge-repeat) über die
    Nachbarn gemittelt, deren `|luma255(n) − luma255(c)| <= threshold` ist
    (Zentrum zählt immer), nur RGB, f32-Summe/Count einmal gerundet. Impuls
    5×5: r1/th255 → 28, r2 → 10; threshold 0 lässt den Impuls unverändert;
    3×1-Grau 100/110/100: th10 → 103, th9 → 110; nie Identity.
    **RedEyeRemoval** (`amount`, Default 1, clamp 0…1, NaN→1):
    `redness = (R − max(G,B))/255`; bei `redness > 0.15` ist
    `t = clamp((redness−0.15)/0.85)·amount` und
    `R' = round(R·(1−t) + ((G+B)/2)·t)`; G/B/Alpha unverändert. Referenzen:
    (200,50,50) a1→123/a0,5→161, (200,100,50)→164, (145,100,100)→144,
    (138,100,100) unverändert; Identity genau `amount <= 0`. GPU: SurfaceBlur
    ≤1 LSB (CPU-vorberechnete Luma-Plane, nach ULP-Fix), RedEye 0 LSB, Alpha
    exakt; Serde `surface_blur`/`red_eye_removal`.

94. **Fragment Blur (39) / Tile (40), COUNT = 41.** **FragmentBlur**
    (`fragments`, Default 8, clamp 2…50, 0→2; `distance`, Default 8, clamp
    0…100, NaN→8; `rotation_degrees`, Default 0, clamp 0…360, NaN→0): Das
    Original wird mit `fragments` Kopien gemittelt, die auf gleichmäßig über
    360° verteilten, um `rotation` gedrehten Offsetvektoren der Länge `distance`
    liegen (nearest mit `NEAREST_SAMPLE_BIAS`, clamp); **RGBA inkl. Alpha** wird
    einmal gerundet gemittelt. Referenz 9×9 schwarz+rotes Zentrum: f2/d2 → 85,
    f4/d2 → 51; `distance <= 0` ist byte-exakte Identity. **Tile**
    (`tile_size`, Default 40, clamp 2…200, **0→40**; `intensity`, Default 8,
    clamp −20…20, NaN→8; `rotation_degrees`, Default 30, clamp −45…45,
    NaN→30): Pinta-Displacement `scale = PI/tile_size`, `I =
    sign(intensity)·intensity²/10`, `dx = I·sin((x·cosθ+y·sinθ)·scale)`,
    `dy = I·sin((−x·sinθ+y·cosθ)·scale)`, Sample `p+(dx,dy)` nearest/clamped,
    **gesampeltes RGBA**. `intensity == 0` ist Identity. Beide Alpha-Exceptions
    zur Byte-Identitätsliste; GPU: FragmentBlur ≤1 LSB, Tile 0 LSB, Alpha ≤2;
    Serde `fragment_blur`/`tile`.

95. **Color Balance (41) / Highlights & Shadows (42), COUNT = 43.** Beide
    **Alpha byte-identisch**. **ColorBalance** (`cyan_red`, `magenta_green`,
    `yellow_blue`; je clamp −1…1, NaN→0): normalisierte Kanäle
    `r' = clamp(r + 0.2·cyan_red)`, `g'` mit `magenta_green`, `b'` mit
    `yellow_blue`; Referenz Schwarz+1→(51,0,0), Grau128 ±1→179/77, Weiß+1
    bleibt; Identity alle Komponenten 0. **HighlightsShadows**
    (`highlights`, `shadows`; je clamp −1…1, NaN→0): Rec.601-Luma,
    `delta = shadows·0.5·(1−luma)² − highlights·0.5·luma²`,
    `c' = clamp(c + delta)` für RGB. Referenz Schwarz shadows1→128,
    highlights1→0; Weiß highlights1→128, shadows1→255; Grau128
    shadows1→160, highlights1→96; Schatten heben dunkle, Lichter senken helle
    Töne. Identity 0/0 (NaN wird intern als 0 behandelt und ist dann ein
    byte-exakter No-op, der parameter-level Check vergleicht aber exakte 0.0);
    GPU je ≤1 LSB, Alpha exakt; Serde `color_balance`/`highlights_shadows`.

96. **Native Plugin-ABI v1.** Plugins sind dynamische Bibliotheken (`.so`) in
    `$XDG_DATA_HOME/vpaint/plugins` (Fallback `~/.local/share/vpaint/plugins`).
    Die Bin-Crate `vpaint-app` lädt sie mit `libloading`, löst
    `vpaint_plugin_entry` auf und validiert den `PluginDesc` (ABI-Version exakt
    1, NUL-terminierte UTF-8-Namen ≤128/256 B, 1…64 Effekte, ≤4 Parameter,
    finite Min/Max/Defaults, `apply` gesetzt), kopiert die Metadaten und hält
    die Bibliothek am Leben. Das Sample-Plugin `vpaint-plugin-sepia`
    (`cargo build -p vpaint-plugin-sepia`) liefert den Effekt „Sepia" mit
    Amount 0…1 (Default 1, Step 0.05): klassische Sepia-Matrix, mit dem
    Original gemischt, Alpha unverändert, In-Place-fähig; `apply` meldet
    `APPLY_INVALID`/`APPLY_INTERNAL` statt zu panicken, fehlende Parameter
    bedeuten Volleffekt. Der Host sanitisiert Parameter (`[min,max]`,
    non-finite→Default). Fehlerhafte Bibliotheken/Symbole/ABI-Versionen werden
    als Statusfehler gemeldet, nicht als Panik (In-Process-Ausführung bleibt
    dokumentiertes Risiko). Der ABI-Test läuft über `libloading` direkt, da der
    Host bin-only ist; die UI-/Menü-Tests laufen headless über
    `cargo test -p vpaint-app plugin`, und `scripts/test-all.sh` baut das
    Sample-Plugin vor der QA-Suite (9 Schritte mit `--clippy --with-gpu`).

97. **History-Navigation.** Das Verlauf-Panel führt Klicks auf einen Eintrag
    als Mehrfach-Schritt aus: Eintrag `i` (neueste zuerst) = `i+1`
    Undo-/Redo-Schritte (`undo_steps_for_entry`/`redo_steps_for_entry`); jeder
    Schritt restauriert den Snapshot, Labels wandern mit, der Status nennt das
    Label des zuletzt ausgeführten Schritts. Ein Klick erzeugt keinen neuen
    Eintrag (Undo+Redo-Anzahl konstant), `steps = 0` bzw. leerer Verlauf sind
    No-ops, überzählige Schritte stoppen am Ende, und komprimierte Einträge
    werden transparent dekomprimiert. Der Klick-Handler lebt in der Bin-Crate
    `vpaint-app`; die QA prüft ihn über den Headless-Spiegel auf `History` und
    die App-Tests (`cargo test -p vpaint-app jump_history`).

98. **Julia Fractal (43) / Mandelbrot (44), COUNT = 45.** Beide **Alpha
    byte-identisch** (Quell-Alpha), nie parameter-level Identity. Mapping:
    Zentrum `((w−1)/2,(h−1)/2)`, `scale = min(w,h)/2`. **JuliaFractal**
    (`zoom` 0,1…8 NaN→1, `angle_degrees` 0…360 NaN→45, `iterations` 16…256
    0→64): `z0 = (p−centre)/scale/zoom`, `c = 0,7885·(cos θ, sin θ)`.
    **Mandelbrot** (`zoom` 0,1…8, `center_x/y` −2,5…2,5 NaN→−0,5/0):
    `c = center + (p−centre)/scale/zoom`, `z = 0`, fest 128 Iterationen.
    Escape beim ersten Schritt mit `|z|²>4` (`escape = step+1`), sonst
    `iterations`; Grau = `escape/iterations` (RGB = grau). Referenz 1×1
    Mandelbrot: (−0,5,0)/(0,0)/(−2,0)→255, (2,5,0)→2, (1,5,0)→4, (0,5,0)→10;
    Julia-Zentrum ist zoom-unabhängig. **FMA-Caveat:** Die GPU nutzt die
    RADV/ACO-Kontraktion; die CPU-Referenz ist daran gebunden. Auf dem
    Standard-Sweep bit-exakt (0 LSB), an der exakten `|z|²=4`-Grenze kann ein
    Escape-Schritt (≤2 Graustufen) kippen (QA-Fund: Mandelbrot Center −2,
    Zoom 0,5, 5×5 Pixel 3 → GPU 4 vs CPU 2); andere GPU-Backends müssten das
    Muster neu verifizieren. Serde `julia_fractal`/`mandelbrot`.

99. **Auswahl-Kontur (`boundary_segments`) & Datei-Browser.** Die Kontur nutzt
    `Selection::boundary_segments(threshold)` (ausgewählt := `coverage > 0 &&
    coverage >= threshold`): pro ausgewähltem Pixel wird jede Seite emittiert,
    deren Nachbar fehlt oder nicht ausgewählt ist; Innenkanten zwischen zwei
    ausgewählten Pixeln fehlen, jede Kante genau einmal, Koordinaten
    `0..=width`/`0..=height`, Reihenfolge deterministisch (y, dann x; top,
    bottom, left, right). Referenzen: Rechteck 3×2→10, Domino 2×1→6,
    Vollfläche 4×3→14, Einzelpixel→4, 2×2→8, 4×4→16; Zeile `[255,128,64,0]`
    thresholds 0→8, 128→6, 129→4, 255→4; threshold 0 wählt nur `coverage > 0`
    (0-Werte bleiben außen), leere/0-Größen liefern leer. Die App kartiert mit
    `SELECTION_OUTLINE_THRESHOLD = 128` auf Bildschirmsegmente
    (`selection_outline_screen`). Der Datei-Browser (bin-only `vpaint-app`)
    zeigt Ordner immer und Dateien nur mit Dialog-Endung (case-insensitiv),
    sortiert Ordner zuerst/dann nach Name, navigiert über Eltern-Verzeichnisse,
    liefert Defaults (`.vpaint`/`.png`/`.pdf`/`.pdn`) und meldet Lese-/Eingabe-
    fehler als Text statt Panic; Verzeichnis-Einträge sind `file_name()`-basiert
    (keine Trenner/`..`), absolute Pfadeingaben sind bewusst erlaubt. QA prüft
    den Vertrag über Headless-Spiegel und die App-Unit-Tests
    (`cargo test -p vpaint-app browser|selection_outline`).

100. **Pencil (`p`) & Freeform Shape (`k`), Tool-COUNT = 18.** Beide sind
    **additive** Tools am Ende von `Tool::ALL`; bestehende Indizes bleiben.
    **Pencil** (`is_paint`): `paint_pencil_line` malt eine harte
    1-Pixel-Bresenham-Linie (Endpunkte inklusive), Offscreen-Segmente werden per
    Liang-Barsky auf die Surface geclippt (kein Milliarden-Pixel-Loop),
    Selection-Coverage multipliziert die Quell-Alpha (Normal-Blend), voll
    maskierte/transparente/leere Ziele liefern `None`; `i32::MIN/MAX` sind
    panikfrei. Referenzen: `(1,2)→(6,2)` Dirty `Rect(1,2,6,1)`/6 Pixel;
    `(0,0)→(3,1)` → `(0,0),(1,0),(2,1),(3,1)`; Diagonale 5 Pixel;
    `from==to` → 1 Pixel/1×1; Offscreen `(-10,2)→(10,2)` auf 5×4 →
    `Rect(0,2,5,1)`. **FreeformShape** (`is_shape`): `paint_polygon_shape`
    füllt bei `fill=true` das `Selection::from_polygon`-Maskeninnere (weiche
    Coverage × Selection, Normal-Blend) oder malt bei `fill=false` alle
    Polygonkanten inkl. Schlusskante per `paint_line_shape_dirty`
    (Breite saniert 1…20, 0/NaN→1). <3 Punkte, leere Surface, transparente
    Farbe, volle leere Selection oder ganz offscreen → `None`; Dirty ist die
    Bounding-Box der bemalten Pixel. UI: Punkt-/Parameterlogik headless in
    `vpaint-app`.

101. **Paint.NET-Hotkeys & `Selection::translate`, Tool-COUNT = 21.** Additiv am
    Ende von `Tool::ALL`: `Zoom` (`z`), `Pan` (`h`), `MoveSelection` (`m`);
    alle drei sind weder Paint/Selection/Shape/Text. Paint.NET-Tasten:
    **B/E/F/G/P/L/R/K/T/Z/H** (Clone Stamp `L` statt `S`, Eyedropper `K` statt
    `I`), Gruppen **S** = RectSelect→Lasso→Ellipse→MagicWand, **O** =
    Line→Rectangle→Ellipse→FreeformShape, **M** = Move→MoveSelection. `shortcut()`
    liefert Gruppenmitgliedern den gemeinsamen Key, `from_shortcut` den ersten
    Gruppeneintrag, `shortcut_group`/`shortcut_group_for` das Gruppen-Array und
    `shortcut_cycle(backwards)` den nächsten/vorherigen Eintrag mit Wrap (`None`
    außerhalb von Gruppen; App: erneuter Tastendruck im Repeat-Fenster zyklisch,
    Shift rückwärts). `Selection::translate(dx,dy)` erzeugt eine gleich große
    Maske mit Ziel `(x,y)` ← Quelle `(x-dx,y-dy)` (außerhalb 0); Referenzen
    Rechteck `(1,1,2,2)`→`(2,0)`=Rect(3,1,2,2), `(-1,0)`=Rect(0,1,2,2),
    `(0,2)`=Rect(1,3,2,2), `(0,-1)`=Rect(1,0,2,2), `(3,-2)`=Rect(4,0,2,1);
    `(0,0)` Identity; weite/extreme Offsets (inkl. `i32::MIN/MAX`) → leer,
    Dimensionen erhalten; `full(5,3).translate(1,0)` → Spalte 0 leer,
    Rect(1,0,4,3). MoveSelection nutzt dies app-seitig mit genau einem
    Undo-Schritt.

102. **Live-Effektvorschau & restliche Hotkeys.** Effekt-Dialoge wenden ihre
    Parameter live auf eine **Kopie** des Basis-Dokuments an; Updates sind auf
    `LIVE_EFFECT_PREVIEW_INTERVAL = 50 ms` gedrosselt, identische Specs werden
    übersprungen und jeder neue Spec startet vom Basis-Dokument. Die History
    bleibt bis zum Apply unverändert; **Esc/Fenster schließen** stellt das
    Basis-Dokument exakt wieder her, **OK** übernimmt und erzeugt genau einen
    Undo-Schritt. NoOp-Specs, aktive Gruppen (`active_layer().is_group()`) und
    die deaktivierte Vorschau-Option ändern weder Dokument noch History.
    Restliche Hotkeys: **Backspace** füllt die aktive Auswahl mit der
    Primärfarbe (ein Schritt „Auswahl füllen“, ohne/leere Auswahl kein Schritt),
    **Ctrl+Shift+B** zoomt auf die Auswahl-Bounds (keine Auswahl → Status),
    Alt+PgUp/PgDn verschiebt Ebenen (mit/ohne Ctrl für top/bottom),
    Strg+Shift+Entf löscht die Ebene, und die Adjustment-Dialoge öffnen mit
    Strg+L (Levels), Strg+B/Strg+Shift+T (Helligkeit/Kontrast), Strg+U
    (Hue/Saturation), Strg+Shift+G (Schwarzweiß), Strg+Shift+M (Curves) u. a.
    Zustandsmaschine/Keymap sind bin-only; QA spiegelt die Semantik auf
    `Document`/`History` und führt die App-Unit-Tests aus.

103. **F5–F8 Panel-Toggles.** Vier Panel-Sichtbarkeiten (Werkzeugleiste, Verlauf,
    Ebenen, Farben) sind per **F5/F6/F7/F8** umschaltbar; **Ctrl+Shift+F5–F8**
    blendet das jeweilige Panel sicher ein (Reset, idempotent). Defaults: alle
    vier sichtbar; die Flags werden in den Settings persistiert
    (`show_tools_panel`/`show_history_panel`/`show_layers_panel`/
    `show_colors_panel`, Serde-Roundtrip, unbekannte Felder ignoriert) und ein
    Status nennt „<Panel>: sichtbar/ausgeblendet“. Alle 16 Teilmengen sind per
    Toggle erreichbar, „alle aus“ und „alle an“ sind layout- und panikfrei.
    Zustandsautomat bin-only in `vpaint-app`; QA prüft den Vertrag headless und
    die App-Unit-Tests (`cargo test -p vpaint-app panel_toggles|
    roundtrip_save_load_preserves_values`).

104. **Lens (45) / Dents (46), COUNT = 47.** Beide sampeln RGBA inklusive Alpha
    (Compose-Exception). **Lens** (`amount`, clamp −1…1, NaN→0): Zentrum
    `((w−1)/2,(h−1)/2)`, `half_diag` = Zentrum→Ecke, `r = |v|/half_diag`,
    `r_src = r/(1 + amount·(1−r))`, Sample `c + v·(r_src/r)` nearest mit
    `NEAREST_SAMPLE_BIAS` und Clamp; Zentrum (`r=0`) und Ecken (`r=1`) bleiben
    für jedes amount fix, Flatbilder unverändert, `amount == 0` ist ein
    byte-exakter Clone, 1×1/leer sind Clones. **Dents** (`scale`, Default 32,
    clamp 4…256, NaN→32; `depth`, Default 4, clamp 0…32, NaN→4):
    `noise_x = clouds_value(x,y,scale,0)`, `noise_y = clouds_value(x,y,scale,1)`,
    Offset `(depth·(noise_x−0.5), depth·(noise_y−0.5))`, Sample nearest/geclamped;
    `depth == 0` ist ein Clone, 1×1/leer Clones, deterministisch; `scale`/`depth`
    ändern das Ergebnis. GPU bit-exakt (0 LSB), Alpha ≤2; Serde
    `lens`/`dents`.

105. **Multi-Dokument-Tabs.** Jeder Tab ist eine `DocumentSession` aus
    Dokument, History, Pfad, Dirty-Marker, Zoom/Offset, `fit_pending` und Name.
    `stash_active_session` schreibt die aktiven Felder zurück (setzt
    `fit_pending=true`), `load_active_session` stellt sie wieder her (History
    getrennt, `gpu_dirty`, Status „Tab n: Name“), `switch_session` stasht zuerst
    und ignoriert gleiche/ungültige Indizes. Öffnen/Neu ersetzt eine unbenutzte
    leere Session (kein Pfad, nicht dirty, keine History, ≤1 Layer), sonst wird
    die aktive Session gestasht und ein Tab angehängt; der Tab-Name kommt aus
    dem Datei-Stem (Fallback `Unbenannt`), die History startet frisch,
    `dirty=false`; `+`/Neu erzeugt 1280×800 „Unbenannt“. Schließen fragt bei
    ungespeicherten Änderungen per Prompt nach (kein Entfernen), entfernt sonst
    und hält den aktiven Index gültig (Index-Shift bei Tabs davor); der letzte
    Tab wird durch einen frischen leeren ersetzt (nie 0 Tabs). `any_dirty`
    berücksichtigt alle Sessions; Speichern aktualisiert Name/Pfad/Dirty in der
    Session. `Ctrl+W` schließt den Tab, `Ctrl+Q` beendet die App. QA prüft den
    Vertrag headless und die App-Session-/Shortcut-Tests.

106. **Drucken & PDF-Vorschau.** Der Druckdialog (Ctrl+P) hat die Felder Seite
    (A4/Letter/Bildgröße), Rand (Default 18 pt, clamp 0…100, NaN/±Inf→18) und
    Kopien (Default 1, clamp 1…99). `lp` wird als **`lp -n N <pdf>`** mit
    getrennten Argumenten ausgeführt (keine Shell; Pfade mit
    Leerzeichen/`;`/`$()`/Backticks/Newline bleiben ein Argument), die
    „PDF-Vorschau“ ruft **`xdg-open <pdf>`**. Vorher wird ein temporäres PDF
    (`unique_temp_pdf_path`: Temp-Verzeichnis, `vpaint-print-<pid>-<nanos>.pdf`)
    über `vpaint_io::save_pdf` erzeugt; `ImageSize` nutzt Rand 0, sonst gelten
    PDF-Rand 0…144 pt (NaN→36). Nach `lp` wird das Temp-PDF entfernt. Fehlende
    Binaries, ein Nicht-Null-`lp`-Exit oder ein PDF-Fehler werden als
    Status/Fehlertext gemeldet (kein Panik); QA prüft zusätzlich die headless
    PDF-Erzeugung und die App-Druck-/Shortcut-Tests.

107. **Curve-Werkzeug (`O`-Gruppe), Tool-COUNT = 22.** `Tool::CurveShape`
    (Label „Curve", Serde `curve_shape`, Shortcut `O`, `is_shape`) ist additiv am
    Ende von `ALL`; die Shape-Gruppe ist `[Line, Curve, Rectangle, Ellipse,
    Freeform]` (Cycle Line→Curve→Rectangle→Ellipse→Freeform→Line; rückwärts
    Line→Freeform; alle Mitglieder `shortcut()==Some('o')`, `from_shortcut('o')`
    →Line). `paint_curve_shape` zeichnet eine quadratische Bézier-Kurve:
    Kontrollpunkt `midpoint + normal·bend·|to−from|/2` (bend clamp −2…2,
    NaN→0), Segmentzahl `ceil(|from−control|+|control−to|)` clamp 16…256,
    Polyline-Punkte ganzzahlig gerundet, jedes Segment via
    `paint_line_shape_dirty` (Selection/Alpha/Breite wie Line). `bend == 0`
    (und `from == to`) delegiert byte-exakt an die Linienform. Referenzen:
    from(0,0)→(10,0) bend1: Kontrollpunkt (5,5), B(0.5)=(5,3); from(2,8)→
    (18,8) bend1: Start/Ende/(10,12) bemalt, Chorde (10,8) leer; bend−1
    exaktes Spiegelbild; breitere Striche/Selection maskieren wie erwartet;
    leere Surface/transparent/leere Maske→`None`, Extremkoordinaten panikfrei.

108. **Acquire (Screenshot/Zwischenablage).** Der Screenshot-Resolver probiert
    in Prioritätsreihenfolge **spectacle** (`-b -n -o <png>`),
    **gnome-screenshot** (`-f <png>`), **grim** (`<png>`) und **scrot**
    (`<png>`) mit getrennten Argumenten (kein Shell-String); Pfade mit
    Leerzeichen/`;` bleiben ein Literal. `command_available` prüft `PATH` bzw.
    absolute Pfade; der Resolver liefert das erste verfügbare Werkzeug oder
    `None`. Ein eindeutiges Temp-PNG
    (`vpaint-screenshot-<pid>-<nanos>.png`) wird geladen und danach entfernt;
    fehlende/nicht-null-exitende Tools oder ein fehlendes PNG werden als
    `Err`-Text gesammelt (inkl. Installationshinweis), nie Panik.
    `rgba_to_surface` akzeptiert nur exakt `w·h·4` Bytes bei `w,h > 0`
    (checked Multiplikation; sonst `None`) und kopiert Straight-Alpha-RGBA8
    byte-genau. Die System-Zwischenablage (`arboard`) liefert bei fehlendem
    Bild/Headless einen Fehlertext; das Dokument heißt „Zwischenablage“.
    Helfer sind bin-only (`vpaint-app::acquire`); QA testet den Vertrag headless.

109. **7 Gradiententypen, `GradientKind::COUNT = 7`.** Stabile Reihenfolge:
    `Linear`, `LinearReflected`, `Diamond`, `Radial`, `Conical`,
    `SpiralClockwise`, `SpiralAnticlockwise`; Default `Linear`. Labels
    „Linear", „Linear Reflected", „Diamond", „Radial", „Conical",
    „Spiral Clockwise", „Spiral Anticlockwise"; Serde `linear`,
    `linear_reflected`, `diamond`, `radial`, `conical`, `spiral_clockwise`,
    `spiral_anticlockwise` (alte `linear`/`radial` bleiben parsebar). Formeln
    mit `v=to−from`, `len=|v|`, `d=p−from`, jeweils clamp 0…1: Linear
    `dot(d,v)/len²`; LinearReflected `|dot(d,v)|/len²` (symmetrisch um **from**);
    Diamond `(|dx|+|dy|)/len`; Radial `|d|/len`; Conical
    `(atan2(dy,dx)−atan2(vy,vx)).rem_euclid(2π)/2π`; SpiralCW
    `(conical+radial).rem_euclid(1)`; SpiralCCW
    `(conical−radial).rem_euclid(1)`. Referenz `v=(4,0)`: Linear d(2,0)=.5,
    d(−1,0)=0, d(6,0)=1; Reflected d(±2,0)=.5; Diamond (1,1)=.5,(2,2)=1;
    Radial (2,0)=.5,(3,4)=1; Conical (0,1)=.25,(−1,0)=.5,(0,−1)=.75,(1,0)=0;
    Spiralen (0,2)=.75,(2,0)=.5,(−2,0)=0; (2,2) CW≈.8321, CCW≈.4179.
    `from==to` füllt mit der Startfarbe, Selection-Coverage skaliert die
    Quell-Alpha (128→Alpha 128), Alpha-Lerp zwischen Start/Ende wie bisher.

110. **Bevel (47), COUNT = 48.** Alpha-Sobel auf der Alpha-Maske (8-Nachbar,
    edge-repeat, Alpha 0…1, Kernel-Summen `/4`), Lichtvektor
    `L = (cos θ, sin θ)`, `lit = −(gx·Lx + gy·Ly)/4`,
    `delta = strength·lit·255`, `RGB' = clamp(RGB + delta)`; **Alpha
    byte-identisch**. `angle_degrees` clamp 0…360 (NaN→45), `strength` 0…2
    (NaN→0,5); `strength == 0` ist ein byte-exakter Clone, NaN-strength (→0,5)
    keine Identity. Referenz 6×4 RGB100, Alpha links 255/rechts 0: angle0
    strength1 → Übergangsspalten weiß (Alpha exakt), angle180 → RGB 0, angle90
    unverändert; umgekehrter Sprung angle0 → 0; schwacher Sprung 255↔128,
    Basis 0: strength1 → 127, strength2 → 254; volle/flache/transparente Alpha,
    1×1 und 0-Größen unverändert. GPU ≤1 LSB (gemessen 1), Alpha exakt; Serde
    `bevel`.

111. **Single-Instance & Crash-Log.** Die erste Instanz bindet einen Unix-Socket
    `$XDG_RUNTIME_DIR/vpaint.sock` (Fallback `/tmp/vpaint-<uid>.sock`, ohne UID
    PID) mit Modus **0600**; weitere Instanzen senden ihre Dateipfade
    **NUL-getrennt** (`encode_message`/`decode_message`, Leerzeichen/UTF-8/
    leere Teile) und beenden sich als `Secondary`, die erste Instanz öffnet die
    Pfade in Tabs. Ein **stale** Socket (Datei ohne Listener) wird entfernt und
    neu gebunden; schlägt das Binden fehl, läuft die App als `Unavailable`
    ohne Weiterleitung weiter (Fehler nie fatal). Der Panic-Hook verkettet den
    vorherigen Hook und schreibt `$XDG_STATE_HOME/vpaint/crash-<unix_ts>.log`
    (Fallback `~/.local/state/vpaint`, sonst Temp), Inhalt: Header, Message,
    Location (`<unbekannt>` bei fehlender), Unix-Zeit und Backtrace;
    Schreibfehler werden ignoriert bzw. als `io::Error` gemeldet, nie als
    Panik. QA prüft den Vertrag mit echten Temp-Sockets/Dateien und die
    App-Unit-Tests.

112. **Thumbnailer (`--thumbnail`).** `vpaint --thumbnail <in> <out.png>
    <size>` läuft ohne GUI und ohne Single-Instance-Socket. Eingaben: alle
    unterstützten Bildformate, `.vpaint`-Projekte und `.pdn`; das Composite wird
    bilinear auf die maximale Kantenlänge `size` skaliert (Aspect erhalten,
    längere Kante = `size`), Alpha bleibt, Ausgabe muss `.png` sein. `size`
    liegt bei 16…1024; Usage-Fehler (fehlende/ungültige/zu kleine/zu große/
    zusätzliche Argumente, unbekannte Option) enden mit **Exit-Code 2**,
    Lade-/Schreibfehler (fehlende/kaputte Eingabe, Nicht-PNG-Ausgabe) mit **1**,
    Erfolg mit **0**. `packaging/vpaint.thumbnailer` enthält
    `[Thumbnailer Entry]`, `TryExec=vpaint`,
    `Exec=vpaint --thumbnail %i %o %s` und MimeTypes für PNG/JPEG/WebP/BMP/GIF/
    TIFF/TGA/QOI/DDS/AVIF/JXL, `application/x-vpaint`, `image/x-paintnet`/PDN;
    `scripts/install-local.sh` installiert es nach
    `$PREFIX/share/thumbnailers/vpaint.thumbnailer` (0644),
    `uninstall-local.sh` entfernt es wieder. QA baut das echte Binary und
    prüft Fixtures/Aspect/Alpha/Exit-Codes/Manifest/Install-Pfad.

113. **Portable-Modus.** `--portable` bzw. `VPAINT_PORTABLE` (aktiv bei
    `1`/`true`/`yes`, inaktiv bei `0`/`false`/leer; CLI-Flag gewinnt) legt alle
    veränderlichen Daten **neben die ausführbare Datei**: Settings
    `vpaint-settings.json`, Plugins `plugins/`, Crash-Logs `crashes/`
    (`crash-<unix_ts>.log`). Die XDG-/HOME-Verzeichnisse bleiben unberührt
    (Standardpfade gelten nur ohne Portable). Ein relativer Exe-Name ohne
    Elternpfad fällt auf das aktuelle Verzeichnis (`.`) zurück. `--portable`
    kombiniert mit Dateipfaden, `--help`/`-V` und dem GUI-losen `--thumbnail`;
    Help/Versionsausgabe erzeugt keine Dateien, Usage-Fehler behalten Exit-Code
    2, Thumbnail-Fehler Exit 1. Portalfehler (nicht schreibbare Pfade) sind nie
    fatal – die App läuft mit Defaults weiter.

114. **Text-Schriftfamilien.** Neben dem eingebetteten **DejaVu Sans** (4
    Schnitte: Regular/Bold/Oblique/BoldOblique, `assets/DejaVuSans*.ttf`)
    nutzt das Text-Werkzeug Systemschriften über `fontdb`.
    `system_families()` trimmt Namen, verwirft leere, dedupliziert, sortiert
    und enthält immer „DejaVu Sans"; die Liste ist deterministisch/idempotent.
    `font_for_family(family, style)` liefert für leere/„DejaVu Sans"
    (case-insensitive) den eingebetteten Schnitt, fragt sonst den gewünschten
    Stil ab (`Regular`/`Bold`/`Italic`/`BoldItalic`), fällt bei unbekannten
    Familien auf DejaVu zurück (auch wenn der Stil fehlt → Regular) und cached
    Fonts pro `(Familie, Bold, Italic)`; spätere Systemänderungen invalidieren
    den Cache nicht. `TextParams.family` (Dialog/Feld) wird getrimmt, leer →
    „DejaVu Sans", persistiert in den Settings; Layout (Umbruch/Metriken),
    Render (Straight-Alpha, Clipping), Selection-Coverage und Alpha-Verhalten
    bleiben unverändert. QA prüft den Vertrag headless und die App-Text-Tests
    (inkl. Layout/Render mit DejaVu und Systemfamilie, falls installiert).

115. **AppImage-Packaging.** `scripts/build-appimage.sh` baut das Release-Binary,
    erzeugt `build/AppDir` mit `usr/bin/vpaint`, `vpaint.svg`, Desktop-Eintrag,
    Thumbnailer und executable `AppRun`, bündelt Bibliotheken mit lokalem
    `linuxdeploy` und paketiert mit `appimagetool --no-appstream` nach
    `dist/VulkanPaint-<ARCH>.AppImage` (`DIST`/`APPDIR`/`ARCH`/`CARGO`/
    `LINUXDEPLOY`/`APPIMAGETOOL` überschreibbar). **Keine Downloads** (kein
    `curl`/`wget`/`git clone`/`apt`/`cargo install`): fehlendes oder nicht
    ausführbares `linuxdeploy`/`appimagetool` → Exit 1 mit Meldung
    („kein Auto-Download“), `--help` Exit 0, unbekanntes Argument Exit 2.
    `packaging/appimage/AppRun` (`#!/bin/sh`, `set -eu`) setzt
    `PATH=$HERE/usr/bin:…` und `LD_LIBRARY_PATH=$HERE/usr/lib:…` und `exec`t
    `usr/bin/vpaint "$@"` (Argumente literal). Die AppImage-Desktop-Datei
    entspricht `packaging/vpaint.desktop` (Exec `vpaint %F`, TryExec, Icon,
    MimeType für VPaint/PDN und alle Bildformate); `vpaint-mime.xml` liefert
    die Custom-MIME-Typen/Globs; Installation/Deinstallation der
    Thumbnailer-/Desktop-/MIME-Dateien über `install-local.sh`/
    `uninstall-local.sh`.

116. **PolarInversion (48) & Soften (49), COUNT = 50.** PolarInversion:
    Zentrum `((w−1)/2,(h−1)/2)`, `radius2 = cx²+cy²`, `d = p−centre`,
    `inverted = radius2/max(|d|², 1e−6)`, `factor = 1+(inverted−1)·amount`,
    Sample `centre+d·factor` mit Nearest+Bias (1e−4)+Clamp; **RGBA inkl. Alpha
    wird gesampelt**. Amount clamp −4…4 (NaN→0); `amount == 0` byte-exakter
    Clone, Zentrum und Ecken sind Fixpunkte, Flat/1×1/leer unverändert,
    radialsymmetrische Bilder bleiben symmetrisch, +1 und −1 unterscheiden
    sich, 100≡4 / −100≡−4 / NaN≡0. Soften: Gauß-Blur mit Radius `amount·8`
    (bestehender Kernel, edge-repeat), Amount 0…1 (NaN→0); `amount == 0`
    Clone, Amounts <1/16 sind No-ops (Radius rundet auf 0), 100≡1, NaN≡0,
    Alpha **byte-identisch**; `soften(1.0)==gaussian_blur(8.0)` usw.
    GPU: Polar 0 LSB, Soften ≤1 LSB (Gemessen 1), Alpha: Polar gesampelt
    (Toleranz 2), Soften exakt. Serde `polar_inversion`/`soften` (`amount`).

117. **Flatpak & AppStream.** `packaging/flatpak/org.vpaint.VulkanPaint.json`
    (app-id `org.vpaint.VulkanPaint`) nutzt Runtime/Sdk
    `org.freedesktop.Platform`/`org.freedesktop.Sdk` **24.08** und die
    `org.freedesktop.Sdk.Extension.rust-stable` (`append-path`,
    `CARGO_HOME=/run/build/vpaint/cargo`, `RUST_BACKTRACE=1`), Command
    `vpaint`. Finish-Args: `--share=ipc`, `--socket=x11`, `--socket=wayland`,
    `--device=dri`, `--filesystem=home`, `--filesystem=/run/media`,
    `--talk-name=org.freedesktop.portal.Desktop`, `--env=WGPU_BACKEND=vulkan`.
    Das `simple`-Modul baut `cargo build --release -p vpaint-app` und
    installiert Binary (0755), Desktop, Icon, MIME-XML, Thumbnailer und
    Metainfo nach `/app`; Source ist eine lokale `dir`-Source aufs Repo-Root
    (kein git/archive/URL). Metainfo: gleiche ID, Launchable
    `org.vpaint.VulkanPaint.desktop`, Name/Summary (en/de), CC0/MIT OR
    Apache-2.0, Developer, Binary `vpaint`, 13 Mediatypes, Kategorien
    Graphics/2DGraphics, OARS-1.1 und Release 0.1.0 (2026-12-13);
    `appstreamcli validate` meldet nur die Warnung `url-homepage-missing`
    (keine Fehler), `desktop-file-validate` ist sauber.
    `scripts/build-flatpak.sh` baut `dist/flatpak`-Repo
    (`--repo`/`--state-dir`/`--force-clean`/`--share=network`), prüft
    flatpak-builder/flatpak/Runtimes/Rust-Extension lokal und lädt **nichts**
    herunter (kein `remote-add`, kein automatisches `flatpak install`);
    `--help` Exit 0, unbekanntes Argument Exit 2, fehlende Voraussetzungen
    Exit 1 mit Meldung.

118. **Tab-Navigation & Save All.** `Ctrl+Tab`/`Ctrl+PgDn` und
    `Ctrl+Shift+Tab`/`Ctrl+Shift+PgUp` wechseln zyklisch zum nächsten/vorherigen
    Tab (Wrap letzter→erster bzw. erster→letzter); bei einem einzigen Tab ist
    der Wechsel ein No-op. `Ctrl+1…8` wählt den 1-basierten Tab (auf den letzten
    geklemmt), `Ctrl+9` und höher den letzten Tab, `Ctrl+0` wird ignoriert.
    `Ctrl+Alt+S` (Save All) speichert nur Tabs mit **Pfad und dirty**: der
    Tab wird clean und nach dem Datei-Stem benannt; unbenannte Tabs werden
    übersprungen und gezählt; Schreibfehler werden gesammelt
    (`"<pfad>: <fehler>; …"`), brechen den Vorgang nicht ab und lassen den Tab
    dirty. Der aktive Tab bleibt unverändert, es entsteht **kein
    History-Eintrag**; die Statuszeile meldet
    `"Alle speichern: N gespeichert, N unbenannt übersprungen, N Fehler"`,
    `error` ist bei Fehlern gesetzt, sonst `None`.

119. **Auswahl-Transformation.** `Selection::transformed(scale_x, scale_y,
    angle_degrees)` skaliert/rotiert die Maske um `(w/2, h/2)` und behält die
    Dimensionen. Inverse Abbildung
    `p_src = R(−angle)·((p_dst−centre)/scale)+centre`; nearest mit
    `round()` (halbe Werte von null weg), Quelle außerhalb → Coverage 0,
    sonst exakte **Coverage-Kopie** (weiche Kanten unverändert, keine
    Interpolation). `scale_x`/`scale_y` clampen 0.05…20 (NaN→1),
    `angle_degrees` mod 360 normalisiert (nicht-finite→0); 0-Größen bleiben
    leere Masken gleicher Maße. Konstanten:
    `SELECTION_TRANSFORM_MIN_SCALE=0.05`,
    `SELECTION_TRANSFORM_MAX_SCALE=20.0`,
    `SELECTION_TRANSFORM_DEFAULT_SCALE=1.0`,
    `sanitize_selection_transform_scale`. Referenz: 4×4-Pixel (2,2) scale2 →
    (1,1),(2,1),(1,2),(2,2); scale0.5 → nur (2,2); (2,1) → (1,2),(2,2);
    Zentrum ist Fixpunkt jeder Skalierung/Rotation; 5×5-Weichpixel (3,2)=128
    angle90 → (3,3)=128, angle180 → (2,3)=128; zwei 90° == 180°; Vollmaske
    6×4 scale2 == voll, scale0.5 Ecken 0; 1×1-Rotation kann das Pixel aus der
    Maske mappen (0). UI-Dialog (Scale %/Winkel, Clamps, Defaults) ist
    Identität bei 100 %/0° und erzeugt dann keinen History-Eintrag.

120. **Hell/Dunkel-Theme.** `Theme` (Default **Dark**) hat die Varianten
    `Dark`/`Light` mit den Labels „Dunkel"/„Hell" und den Serde-Namen
    `dark`/`light`; `Theme::ALL` ist `[Dark, Light]`. Das Theme wird in
    `PersistedSettings.theme` gespeichert (fehlendes Feld → Dark via
    `serde(default)`, unbekannte Felder werden toleriert) und beim Start
    übernommen. Die Einstellungen zeigen ein ComboBox (`vpaint_theme`) über
    `Theme::ALL`; `apply_theme` setzt `egui::Visuals::dark()` bzw.
    `light()` vor dem UI-Aufbau. Umschalten ändert weder Dokument noch
    Undo-History noch Dirty-Status – nur die Darstellung.

121. **Reduce Noise (50), COUNT = 51.** `radius` clamp 1…5 (0→1), `strength`
    0…1 (NaN→0,5). Für jedes Pixel wird das `(2r+1)²`-Fenster (edge-repeat)
    luma-gewichtet gemittelt: Zentrum w=1, Nachbar
    `w = clamp(1 − strength·|luma255(q) − luma255(centre)|/255, 0, 1)`;
    die RGB-Kanäle werden mit diesen Gewichten gemittelt
    (`Σ(w·RGB)/Σw`, einmal gerundet), **Alpha byte-identisch**.
    `strength <= 0` ist ein byte-exakter Clone; NaN-strength (→0,5) ist keine
    Identity. Referenzen (9×9 RGB100, Zentrum 200): r1/s1 → 117, r1/s0,5 →
    113, r2/s1 → 106; schwarz/weiße Kante: s1 → weiße Seite 255 (Kante
    erhalten), s0,5 → ≈204; Flat byte-exakt; 1×1/leer unverändert.
    Radius 100≡5, strength 100≡1, −1≡0; Serde `reduce_noise`. GPU ≤1 LSB,
    Alpha exakt.

122. **Release-Tarball & CI.** `scripts/package-release.sh` (Bash) baut die
    Release-Binary (`cargo build --release -p vpaint-app`; `SKIP_BUILD=1`
    nutzt `target/release/vpaint`) und erzeugt
    `dist/vpaint-<version>-x86_64-linux/` mit Binary (0755), README,
    LICENSE (bzw. Dual-Lizenz-Notiz), `LICENSES-thirdparty.txt`, `VERSION`
    (`name/version/target/built/commit`), Desktop/Icon/MIME/Metainfo/
    Thumbnailer und den Docs HOTKEYS/PACKAGING/PORTABLE/PLUGINS/THUMBNAILER/
    TABS/EFFECTS/API-CONTRACT, danach `.tar.gz` und `.sha256`
    (`sha256sum`-Format, verifizierbar). `VERSION` kommt aus `Cargo.toml`
    oder der Umgebung und wird auf `[0-9A-Za-z.+_-]` validiert; fehlende
    Tools (`cargo`/`tar`/`sha256sum`) oder Paketdateien enden mit Exit 1.
    Es werden **keine Dateien heruntergeladen** und alle Pfade sind gequotet
    (kein `eval`, kein `sh -c`). `.github/workflows/ci.yml` läuft auf
    `ubuntu-latest` mit Checkout/Rust-Toolchain/Cache/System-Deps und
    `cargo fmt --all -- --check`, `cargo check --workspace --all-targets`,
    `cargo test --workspace --no-fail-fast`,
    `cargo clippy --workspace --all-targets -- -D warnings`,
    `cargo build -p vpaint-plugin-sepia`,
    `cargo test --manifest-path tests/qa/Cargo.toml --no-fail-fast`; der
    headless-Vulkan-Job (`scripts/headless-gpu-check.sh`) ist
    `continue-on-error`. Keine `secrets`, kein `pull_request_target`.

123. **Lizenz-/Release-Hygiene.** Im Repo liegen vollständige
    **`LICENSE-MIT`** (MIT) und **`LICENSE-APACHE`** (Apache License 2.0,
    Sektionen 1–9 inkl. „END OF TERMS AND CONDITIONS“) sowie
    **`THIRD-PARTY.md`** mit den Direkt-Dependencies/Assets (egui, wgpu,
    fontdue, DejaVu, jflib, …). README und `Cargo.toml` nennen die
    SPDX-Expression **MIT OR Apache-2.0** und verlinken die Dateien.
    `scripts/package-release.sh` kopiert beide Lizenztexte und
    `THIRD-PARTY.md` in das Release-Layout (Dateien byte-gleich) und damit in
    den Tarball; ein synthetisierter `LICENSE`-Fallback entsteht nur, wenn
    beide Texte fehlen. Die Asset-Liste `assets/LICENSES.txt` bleibt als
    `LICENSES-thirdparty.txt` im Layout. QA prüft Header/Inhalt/Längen,
    README-/Cargo-Konsistenz und die echte Tarball-Memberliste.

124. **Clipboard-Paste: neue Ebene/neues Bild.** `Ctrl+Shift+V` liest das
    Zwischenablage-Bild und fügt es **zentriert** als neue **Top-Level-Ebene
    „Eingefügt"** über der aktiven Ebene ein: Offset `(doc−image)/2`, größere
    Bilder werden an den Rändern geklippt, genau **ein History-Schritt**
    (Label „Einfügen (zentriert)"), `dirty`/`gpu_dirty` gesetzt, Status
    „… (zentriert, W×H → W×H)". `Ctrl+Alt+V` erzeugt ein **neues Dokument**
    im Tab (Name/Layer „Eingefügt", 1:1-Größe) über
    `document_from_image`. Ohne Clipboard-Bild (headless), bei ungültigen
    Daten oder nicht passendem Canvas wird nur die Statuszeile gesetzt –
    keine Panik, kein History-Eintrag, kein geändertes Dokument. Das
    bestehende Top-Left-Paste und die Copy-/Cut-Funktionen
    (`copy_active_layer_to_clipboard`, `cut_active_layer_to_clipboard`,
    `copy_merged_to_clipboard`, `paste_layer_from_clipboard`) bleiben
    unverändert. `ClipboardImage::new/validate` verlangt `w,h > 0` und exakt
    `w*h*4` Bytes (overflow-sicher).

125. **SANE-Scanner (`scanimage`).** Der Dialog (Datei → „Scanner…") bietet
    **75/150/300/600 dpi** (Default 300); die DPI wird auf die nächste
    erlaubte Auflösung geklemmt. `scanimage` wird mit **getrennten Argumenten**
    aufgerufen: `--format=png`, `--output-file <pfad>`, `--resolution <dpi>`
    (kein Shell-String; Pfade mit Leerzeichen/`;` bleiben ein Argument). Das
    erzeugte PNG wird geprüft (Datei vorhanden, nicht leer,
    PNG-Signatur `\x89PNG\r\n\x1a\n`), als Dokument **„Scan"** geladen und
    in einem **neuen Tab** geöffnet (Status „Scan übernommen (N dpi)"); das
    Temp-PNG wird in jedem Fall entfernt. Fehlt `scanimage` (Paket
    sane-utils), erscheint ein Hinweis auf sane-utils (Status/Error) statt
    einer Panik; Exit≠0, fehlende Ausgabe oder ungültige PNGs liefern
    Fehlertexte. QA validiert den Vertrag mit einem Fake-`scanimage` auf
    isoliertem PATH (Erfolg/Exit/PNG-Fehler/Temp-Cleanup).

126. **Solarize/Vibrance/Colorize/Scanlines/Chromatic/Frosted, COUNT = 57.**
    Modi 51–56. Solarize invertiert Kanäle `c > threshold` (Identity 1).
    Vibrance skaliert den Luma-Abstand (Identity 0). Colorize ersetzt den
    HSL-Farbton und lerpt mit amount (Identity 0). Scanlines dunkelt Zeile
    `spacing-1` (Identity strength 0, Alpha byte-identisch). ChromaticAberration
    holt Rot von `x-offset` und Blau von `x+offset` (Kante geklemmt, Identity 0,
    Alpha am Zielpixel). FrostedGlass holt RGB von einem Hash-Nachbarn im Radius
    (span `2r+1`, Identity radius 0, Alpha am Zielpixel). GPU ≤2 LSB.

127. **Wave/Kaleidoscope/Halftone/Duotone/Slice/Thermal, COUNT = 63.**
    Modi 57–62, Integer-Arithmetik. Wave verschiebt jede Zeile um
    `tri * 2 * amplitude / half - amplitude` (Identity amplitude 0).
    Kaleidoscope faltet x in eine gespiegelte Kachel und lerpt byteweise
    (Identity amount-Byte 0). Halftone setzt einen Punkt, wenn
    `dist2 * 255² <= darkness² * half²` (Identity strength-Byte 0).
    Duotone mischt zwei Farben über das Luma-Byte `(299r+587g+114b)/1000`.
    Slice verschiebt jedes Band um `hash % (2*amount+1) - amount`
    (Identity amount 0). Thermal legt dieselbe Luma auf die Stops
    0/64/128/192/255. Alpha bleibt am Zielpixel. GPU ≤2 LSB.

128. **Mirror/Offset/Shear/Ripple/Bayer/BlockShift/SplitTone/BleachBypass/Cyanotype/NightVision, COUNT = 73.**
    Modi 63–72, Integer-Arithmetik. Mirror faltet eine Hälfte (Achse 0 = x).
    Offset bricht um (±64). Shear verschiebt um `y * amount / 8`. Ripple nutzt
    den Chebyshev-Abstand zur Mitte. Bayer dithered 4×4 auf 2..=8 Stufen.
    BlockShift verschiebt Zellen per Hash. SplitTone lässt Luma 128 stehen.
    BleachBypass mischt Kontrast ×3/2 zur Luma. Cyanotype legt eine feste
    Blau-Rampe. NightVision färbt grün und dunkelt Zeile `y % 3 == 2`.
    Alpha bleibt am Zielpixel. GPU ≤2 LSB.

## Effekt-, Blur- und Selection-Combine-Verifikation (task-18/23)

Die Effekt-Implementierung (`vpaint-core::effects`, `vpaint-gpu`-Compute-Pass,
`vpaint-app`-UI) wurde kreuzweise geprüft — CPU-Referenz, GPU-Pfad und
Editor-Komposition unabhängig voneinander:

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Formeln, Alpha-Erhalt, Parameter-Sanitizing (`[−1,1]`, NaN→0, ±Inf saturierend) | `tests/effects_cpu.rs` + Core-Unit-Tests | grün |
| Masken-Komposition (`apply_masked`): None/voll/leer/harte Rect-Kante/weiche Ellipse/fraktionale Coverage 64/128/192, Alpha-Lerp | `tests/effects_cpu.rs` | grün |
| Dokument-/Undo-Integration (Effekt auf Layer, Selection-Maske, Ctrl+Z) und Projekt-Roundtrip des geänderten Layers | `tests/effects_cpu.rs` | grün |
| **GPU-vs-CPU-Parität headless auf Vulkan**: alle Specs inkl. NaN/Inf/Clamp, Größen 1x1–65x2, Alpha byte-identisch, Input unverändert | `tests/effects_gpu.rs` | **6/6 grün**, Adapter „AMD Radeon 780M Graphics (RADV PHOENIX)“, Mesa 26.3.1 |
| Ungültige Größen (`0x0`, `0x5`, `5x0`, `70000x1`) → `GpuError::InvalidSize`, Engine danach weiter nutzbar | `tests/effects_gpu.rs` | grün |
| GPU-Effekt + Selection-Maske (Editor-Pfad) entspricht CPU-Pipeline (Toleranz 3 LSB RGB, Alpha exakt) | `tests/effects_gpu.rs` | grün |
| CPU-Blur gegen unabhängige Neuimplementierung: Radien 0–64, Größen 1x1–70x5, Alpha byte-identisch, Impuls/Edge-Repeat, Radien > Bildgröße | `tests/blur_combine_cpu.rs` | grün |
| Selection-Combine aller 5 Modi gegen dokumentierte 8-bit-Coverage-Formeln, AA-Kanten, leere/volle Masken, Dimensionsmismatch | `tests/blur_combine_cpu.rs` | grün |
| **GPU-vs-CPU-Blur headless auf Vulkan**: Radien 0/0.4/0.5/1/2/2.5/5/12/64, Größen mit Pad-Grenzen, Uniform-Fläche ohne Randabdunklung, Eckimpuls, Riesenradius auf 2x1 | `tests/blur_gpu.rs` | **7/7 grün**, Adapter „AMD Radeon 780M Graphics (RADV PHOENIX)“, Mesa 26.3.1 |
| UI-Parameter/Maskenlogik (Sanitizing, Größen-Guard `compose_masked_effect` → `None`, Identitäts-Skip), Blur-Dialog, Combine-Aktionen | `cargo test -p vpaint-app` (UI-Scope) | 25 Tests grün |

Vulkan-Evidenz stammt aus `cargo test … --test effects_gpu -- --nocapture`
(stderr-Zeile `[qa-effects-gpu] adapter: … | backend Vulkan | … | driver radv
Mesa 26.3.1`) und aus `scripts/headless-gpu-check.sh` (`13/13` GPU-Tests).
Ohne Vulkan-Adapter überspringen die Paritätstests mit Begründung auf stderr,
statt falsch-rot zu werden.

## Layer-/Canvas-Operationen (task-27)

Merge Down, Crop/Crop-to-Selection, Rotation/Spiegelung und Bild-Resize wurden
pixelgenau gegen unabhängige Referenzimplementierungen geprüft (nicht nur gegen
dieselbe Hilfsfunktion) und mit Undo/Redo sowie den UI-Regeln abgeglichen:

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Merge Down == sichtbares Composite bei Normal-Unterlage (alle 14 BlendModes × 3 Opacity-Kombinationen), Formel `blend_over(lower.scaled_alpha, upper, mode, opacity)`, Opacity-Baking in Alpha | `tests/layer_canvas_ops.rs` | grün |
| Merge-Guards: unterste Ebene, Out-of-Range, **gemischte Sichtbarkeit** (WYSIWYG) → `false` ohne Änderung; beide unsichtbar → erlaubt, Ergebnis bleibt unsichtbar; Id/Name/Active-Index/Undo | `tests/layer_canvas_ops.rs` | grün |
| Crop/Crop-to-Selection: alle Layer identisch beschnitten, Bounds-Clipping, Miss/leeres Rect abgelehnt, Selection wird geleert, Undo | `tests/layer_canvas_ops.rs` | grün |
| Rotate 90° CW/CCW und Flip H/V: unabhängige Pixel-Mapping-Referenzen, Dimensions-Swap, CW∘CCW = Identität, 4×-Rotation = Identität, Flip×2 = Identität, H+V = 180°, alle Layer, Selection-Clear, Undo | `tests/layer_canvas_ops.rs` | grün |
| Resize Nearest: Pixel-Center-Mapping exakt für Up-/Downscale (1x1…10x8); Resize Bilinear: premultiplied-Alpha-Referenz exakt, keine dunklen Fransen an Transparenz-Kanten, Clamps `[1, 16384]`, Same-Size-No-op, alle Layer, Selection-Clear, Undo, Filter-Metadaten/Serde | `tests/layer_canvas_ops.rs` | grün |
| UI-Vertrag headless: UI-Predikat `merge_down_block_reason` (Index + Sichtbarkeit) deckt sich mit dem Core-Guard für alle Sichtbarkeits-Kombinationen; Resize-Dialog-Limits = Core-Clamps | `tests/layer_canvas_ops.rs` | grün |
| UI-Dialoge (Resize-Aspect-Lock/Clamps/Validierung, Merge-Block-Grund-Menü) | `cargo test -p vpaint-app` (UI-Scope) | 28 Tests grün |

## Levels/Posterize/Feather/Magic Wand (task-32)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Levels: LUT == dokumentierte Kurve `t^(1/gamma)` für 7 Parametersätze inkl. Swap, Zero-Span, NaN; Anwendung pro RGB-Kanal, Alpha byte-exakt; neutral = Identität | `tests/effects_cpu.rs` | grün |
| Posterize: LUT == `floor(c*n)/(n-1)` für Bandzahlen 0/1/2/3/4/7/8/16/32/33/1000 (Clamp 2..32), ≤ n distinkte Werte, Alpha exakt; 4 Bänder = 0/85/170/255 | `tests/effects_cpu.rs` | grün |
| **GPU-vs-CPU Levels/Posterize headless auf Vulkan**: 14 Varianten inkl. NaN/Inf/black>white/zero-span/gamma 0.1–10 und Posterize 0…1000, Größen 1x1/3x2/13x7/70x5 (Pad) → **bit-exakt (Toleranz 0)**, Alpha exakt | `tests/effects_gpu.rs` | **7/7 grün**, Adapter „AMD Radeon 780M Graphics (RADV PHOENIX)“, Mesa 26.3.1 |
| Feather: unabhängige Gauß-Referenz auf der Maske (Radien 0.5–12, Rect/Ellipse/Voll), Radius 0/NaN = exakte Kopie, Symmetrie & weiche Kante, uniforme Masken invariant, Clamp 64, non-mutating, Undo, weiche Effekt-Maskierung | `tests/feather_magic_wand.rs` | grün |
| Magic Wand: Contiguous (4-Nachbar) vs. Global, Toleranz = max. Per-Kanal-Distanz inkl. Alpha (Grenze 9/10), Out-of-Bounds/leere Surface → leer, binäre Maske, Combine-Modi, Brush-Maskierung | `tests/feather_magic_wand.rs` | grün |
| UI-nahe Logik (Levels-/Posterize-Dialoge, Feather-Button, Magic-Wand-Tool/Shortcut/Slider/Checkbox, Undo) | `cargo test -p vpaint-app` (UI-Scope) | 35 Tests grün |

## Canvas-Resize und freie Rotation (task-36)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `CanvasAnchor`-Metadaten/Serde/Labels (9 Anker, row-major), Offset-Formel unabhängig nachgerechnet für Wachsen/Schrumpfen/ungerade Deltas inkl. Center-floor | `tests/canvas_resize_rotate.rs` | grün |
| Resize an allen 9 Ankern (7x6 grow, 2x2 shrink, ungerade 5x4/6x2) gegen unabhängige Pixel-Referenz für **alle Layer**, transparentes Padding, Layer-Metadaten erhalten, Selection-Clear, Clamps `[1, 16384]`, No-Op, Undo | `tests/canvas_resize_rotate.rs` | grün |
| `rotated_canvas_size`: exakte Bounding-Box-Formel für 0/45/90/180/270, negative/360+/NaN/Inf-Winkel, Clamps | `tests/canvas_resize_rotate.rs` | grün |
| Freie Rotation: 90/180/270 als exakte Pixel-Permutationen (== `rotate_90_cw/ccw`, 180 == 2x), 0/360/NaN/±Inf = No-Op ohne Änderung, 10–300° gegen unabhängige inverse-bilineare Referenz (premultiplied, außen transparent), 45°-Solid-Fläche: Zentrum deckend, Ecken transparent, keine dunklen Fransen, alle Layer, Canvas-Expansion, Selection-Clear, Undo, Doppel-45°-Verhalten | `tests/canvas_resize_rotate.rs` | grün |
| UI-nahe Logik: Canvas-Größe-Dialog (3×3-Anker-Grid, No-Op-Regel) und Rotations-Dialog | `cargo test -p vpaint-app` (UI-Scope) | 38 Tests grün |

## Pixelate/EdgeDetect/Threshold (task-41)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Pixelate: Block-Durchschnitt RGB gegen unabhängige Referenz (Größen 5x3/6x4/7x5/1x1, Block 0/1/2/3/4/8/64), Edge-Blöcke mit tatsächlicher Pixelanzahl, Ausrichtung am Ursprung, Alpha aus Quellpixel (nicht gemittelt), Riesenblock | `tests/pixelate_edge_threshold.rs` | grün |
| EdgeDetect: Sobel-Formel auf Rec.601-Luma gegen unabhängige Referenz (Edge-Repeat, 1x1/1x9), Stärken 0…4/NaN/Inf, uniformes Bild = schwarz, Vertikalkanten-Symmetrie, Stärke-Skalierung, Alpha exakt | `tests/pixelate_edge_threshold.rs` | grün |
| Threshold: Luma-`>=`-Regel inklusive Gleichheitsgrenze und 1-ULP-darüber, Level-Clamp/NaN, RGB strikt 0/255, Alpha exakt; Maskierung mit weicher Auswahl; UI-Identitäts-Skip; Undo | `tests/pixelate_edge_threshold.rs` | grün |
| **GPU-vs-CPU headless auf Vulkan**: Pixelate (0/1/2/3/7/64/1000), EdgeDetect (-1/0/0.5/1/4/5/NaN/Inf), Threshold (-1/0/0.25/0.5/0.75/1/2/NaN/Inf) auf 1x1/3x2/13x7/70x5 (Pad) — Pixelate/Edge ≤2 LSB (gemessen: Pixelate max 1, Edge 0), **Threshold bit-exakt**, Alpha exakt | `tests/effects_gpu.rs` | **8/8 grün**, Adapter „AMD Radeon 780M Graphics (RADV PHOENIX)“, Mesa 26.3.1 |
| UI-nahe No-Op-Logik (Pixelate ≤1 = Identität, Edge/Threshold nie) + Dialoge | `tests/pixelate_edge_threshold.rs` / `cargo test -p vpaint-app` | grün (39 UI-Tests) |

## Noise/Sharpen/Emboss (task-46)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Noise: Hash-Referenz (wrapping u32, u32::MAX-Koordinaten), `noise_unit`-Bereich, Determinismus über Aufrufe und absolute Koordinaten, Monochrom-neutral vs. farbig (Seeds 0/1/2), Amount-Clamps (0/NaN = Identität), Delta-Grenzen, Alpha byte-exakt | `tests/noise_sharpen_emboss.rs` | grün |
| Sharpen: 3×3-Kernel gegen unabhängige Referenz (Edge-Repeat, Größen 5x3…7x5/1x1/1x9, Amounts 0/0.25/0.5/1/2/-1/3/NaN/Inf), Flachbild bleibt Flachbild, Amount-0-Identität, Half-Amount-Blending, Alpha exakt | `tests/noise_sharpen_emboss.rs` | grün |
| Emboss: Kernel/Luma-Referenz (Edge-Repeat, gleiche Größen/Amounts), Flachbild → uniformes Grau, Amount 1 → neutrales Grau-Relief, Alpha exakt | `tests/noise_sharpen_emboss.rs` | grün |
| **GPU-vs-CPU headless auf Vulkan**: alle 13 Specs, Größen 1x1/3x2/13x7/70x5 (Pad); Noise **bit-exakt (0 LSB)**, Emboss ≤1, Sharpen ≤2, Alpha exakt; Noise-Determinismus über GPU-Aufrufe; Maskierung mit weicher Selection | `tests/effects_gpu.rs` | **9/9 grün**, Adapter „AMD Radeon 780M Graphics (RADV PHOENIX)“, Mesa 26.3.1 |
| UI-nahe No-Op-Logik (Amount 0 = Identität, kleine Amounts nicht) + Dialoge | `tests/noise_sharpen_emboss.rs` / `cargo test -p vpaint-app` | grün (40 UI-Tests) |

## Shapes und Text (task-50)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `ShapeStyle`/`ShapeOptions`: Metadaten, Serde, Stroke-Width-Clamp `[1, 16384]` (NaN→1, ±Inf saturierend) | `tests/shapes_tools.rs` | grün |
| `paint_rect`: filled/outline gegen unabhängige Pixel-Overlap-Referenz, fraktionale AA-Innenkante, Outline breiter als die Form = gefüllt, Clipping, Selection-Maske (auch weich), Alpha-Blending, transparente Farbe = No-Op, Extremwerte/0-Größen | `tests/shapes_tools.rs` | grün |
| `paint_ellipse`: gefüllt und Outline gegen unabhängige 4×4-Supersampling-Referenz, Zentrum/Kanten/transparente Ecken, Clip + Selection | `tests/shapes_tools.rs` | grün |
| `paint_line_shape`: horizontale/diagonale Linien, Breiten 1/2/3.5 gegen unabhängige Distanz-zu-Segment-Referenz, Zero-Length-Dot, `i32::MIN/MAX`-Koordinaten und ±Inf/1e9-Breiten ohne Panic, Clipping, Selection | `tests/shapes_tools.rs` | grün |
| Tool-Mapping headless: 13er-`Tool`-Enum inkl. Rectangle/Ellipse/Line/Text, `is_shape`/`is_text`, Shortcuts U/O/L/T, Serde-Namen, Dispatch der Zeichenwerkzeuge auf die passenden Shape-Helper, Dokument/Undo | `tests/shapes_tools.rs` | grün |
| **Text (App-Scope, headless):** eingebettete DejaVu-Sans lädt; Layout mit harten Zeilenumbrüchen, Wort-Wrap und zeichenweisem Umbruch langer Wörter; Rasterisierung malt Pixel, respektiert Selection, clippt an Surface-Grenzen und ist bei Alpha 0/leerem/außerhalb liegendem Text ein No-Op | `cargo test -p vpaint-app text` | **10 Tests grün** (kein Display nötig) |

Hinweis zur Testebene: Text-Layout/Rasterisierung lebt in der Bin-Crate
`vpaint-app` (fontdue, eingebettete DejaVu Sans) und ist damit nicht aus
`tests/qa` importierbar. QA verifiziert die Tool-Verdrahtung in `vpaint-core`
sowie die Text-Tests über die Workspace-Suite; der manuelle UI-Smoke-Test deckt
die eigentliche Bedienung ab.

## Layer-Gruppen (task-56)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Komposition: Gruppen komponieren erst ihre Kinder, dann gelten Gruppen-Visibility/Opacity/BlendMode; versteckte Kinder/leere Gruppen/Opacity 0 korrekt; unabhängige rekursive Referenz für alle 14 BlendModes × Opacity × Visibility | `tests/layer_groups.rs` | grün |
| `render_layers()`: flache Liste mit synthetischen Bitmap-Ebenen (Gruppen-Kinder komponiert, Metadaten erhalten, keine Gruppen); Compositing der flachen Liste == Dokument-Composite (GPU-Contract) | `tests/layer_groups.rs` | grün |
| Struktur: add_group/add_layer_to_group/group_layer/ungroup/move_layer_into_group inkl. Guards, `active_path`-Validierung (max. Tiefe 2), aktive Ebene/Kind-Adressierung, `LayerMeta`-Serde, Duplicate mit frischen IDs | `tests/layer_groups.rs` | grün |
| Rekursive Canvas-Ops: Rotate/Flip/Crop/Resize transformieren alle Gruppen-Kinder; Flatten/Merge-Down reduzieren Gruppen auf Bitmaps; Snapshot/Restore inkl. `active_path`; Undo/Redo für Strukturedits | `tests/layer_groups.rs` | grün |
| **GPU-Gruppenrender == CPU**: GPU-Display vs. `doc.composite()` ±2 LSB, 6 Tests (Kinder, Metadaten, leere/verschachtelte/zwischen Ebenen liegende Gruppen) | `vpaint-gpu`-Suite | **27/27 grün** auf RADV PHOENIX, Mesa 26.3.1 |
| Projekt v2: Roundtrip von Gruppen-Tree/Metadaten/Pixeln (verlustfrei), `kind`-Schema, v1-Kompatibilität (gruppenfreie Dokumente bleiben v1), leere/versteckte Gruppen, verschachtelte Gruppen werden mit Pfad abgelehnt, Child-Fehler (Base64/Nicht-PNG/Größenmismatch), Version 3 abgelehnt | `tests/project_groups_io.rs` | grün |
| UI-nahe Pfad-/Enabled-Logik (Group/Ungroup/Move nur bei sinnvollen Zielen, Tiefe 2) | `tests/layer_groups.rs` + `cargo test -p vpaint-app` (55 UI-Tests) | grün |

## Settings/MRU/Clipboard (task-59)

Diese Logik lebt in der Bin-Crate `vpaint-app` und ist bewusst nicht aus
`tests/qa` importierbar (kein lib-Target, kein Umbau in dieser Runde). QA
verifiziert sie headless über die App-Unit-Tests plus den Workspace-Lauf:

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `PersistedSettings`: Default versioniert/neutral, JSON-Roundtrip save/load, fehlende + **korrupte** Datei → Defaults, Verzeichnis-Anlage, Werte-Sanitizing, Schema-Version 1 | `cargo test -p vpaint-app settings` | **8 Tests grün** |
| MRU: Dedupe, Cap 10, leere Pfade raus, `last_path`-Fallback, `push_recent` | `cargo test -p vpaint-app settings` (Filter `recent`) | **2 Tests grün** |
| Settings-Pfad: `$XDG_CONFIG_HOME/vpaint/settings.json`, Fallback `$HOME/.config/vpaint/settings.json`, ohne beides Defaults/`None`; atomares Speichern (Temp + Rename) | `cargo test -p vpaint-app settings` (`xdg_config_dir_resolution`) | **grün** (XDG-Vorrang, leeres XDG → HOME-Fallback, ohne beides `None`, via `config_dir_from`/`settings_path_from`) |
| `ClipboardImage`: Dimensions-/Byte-Längen-Validierung, arboard-Konvertierung hin/zurück (Pixel exakt), Ablehnung ungültiger Bilder | `cargo test -p vpaint-app clipboard` | **9 Tests grün** |
| Copy/Cut mit/ohne Selection: ohne Auswahl ganze Surface, mit Auswahl Bounding-Box + Coverage, leere Auswahl → `None`; Paste: Top-Left, Clipping übergroßer Bilder, Dokumentgröße bleibt, Copy→Paste-Identität | `cargo test -p vpaint-app clipboard` | grün |
| Kein echtes System-Clipboard nötig/verfügbar: alle Tests laufen auf synthetischen `ClipboardImage`-Puffern; die `arboard`-Anbindung wird nur in den App-Aktionen benutzt (manueller Smoke-Test mit Display) | `crates/vpaint-app/src/clipboard.rs` | headless grün |

Externe QA-Tests für die Settings-Datei sind nicht sinnvoll möglich: Pfadwahl
und Schreiblogik sind app-privat und werden erst beim GUI-Start/-Ende ausgelöst;
headless lässt sich die Datei nicht beobachten, ohne die Bin-Crate zu importieren.

## Canvas-Fill und Layer-Transformationen (task-63)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `resize_canvas_anchored_with_fill`: alle 9 Anker × Wachsen/Schrumpfen/ungerade Deltas × Fill-Alpha 0/128/255 gegen unabhängige Referenz (Fill unter kopierten Pixeln, bestehende Pixel+Alpha unverändert, neue Fläche exakt Fill inkl. Alpha) | `tests/layer_transform_ops.rs` | grün |
| Fill rekursiv: Gruppen-Platzhalter und Bitmap-Kinder werden identisch reframed/gefüllt; `TRANSPARENT`-Fill == `resize_canvas_anchored`; Clamps `[1, 16384]`, Same-Size-No-Op, Selection wird geleert, Undo inkl. Kinder/Selection | `tests/layer_transform_ops.rs` | grün |
| UI-Dialog-Contract: Apply nur bei geclamper Größenänderung; gewählte Fill-Farbe inkl. Alpha erscheint im neuen Rand (nur bei Vergrößerung) | `tests/layer_transform_ops.rs` | grün |
| `rotate_active_layer`: 90/180/270/-90/450 als exakte Permutationen, bei Nicht-Quadrat-Canvas zentriert (crop/pad, Dokumentgröße bleibt); freie Winkel 30/45/135/200/300 gegen unabhängige inverse-bilineare Referenz in derselben Canvas-Größe; 45°-Zentrum deckend/Ecken transparent | `tests/layer_transform_ops.rs` | grün |
| Guards/Selektion: Winkel 0/360/NaN/Inf = No-Op; Top-Level-Gruppe → `false`, Bitmap-Kind in Gruppe → nur Kind transformiert; Document-Selection bleibt erhalten; andere Layer unangetastet; Undo | `tests/layer_transform_ops.rs` | grün |
| `flip_active_layer_horizontal/vertical`: nur die aktive Bitmap gespiegelt, Dokumentgröße/Selection/andere Layer unverändert, Doppel-Flip = Identität, Group-Guard + Bitmap-Kind, Undo | `tests/layer_transform_ops.rs` | grün |
| UI-Enabled-Regel headless gespiegelt (`can_transform_layer`: nur Bitmap-Top-Level oder Bitmap-Kind, keine Gruppen/ungültigen Pfade) | `tests/layer_transform_ops.rs` + `cargo test -p vpaint-app transform` | grün (App-Test `layer_transform_enabled_logic`) |

## Gradient-Tool (task-67)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `GradientKind`/`GradientOptions`: Metadaten, Default (Linear, Schwarz→Weiß), Serde-Schema; `Tool::COUNT == 14`, `Tool::Gradient` Shortcut **G**, `is_paint`, Serde `"gradient"` | `tests/gradient_tool.rs` | grün |
| Literal-Referenzzeilen: Linear 5x1 (0,0)→(4,0) Schwarz→Weiß = `[0,64,128,191,255]` (und umgekehrt), Radial 5x1 (2,0)→(4,0) = `[255,128,0,128,255]` | `tests/gradient_tool.rs` | grün |
| Unabhängige Referenz: Linear (Projektion) und Radial (Distanz) über Größen 5x1…7x5, Richtungen inkl. außerhalb, Farben inkl. Alpha 0/255 — pixelgenau; senkrechte Konstanz bei Linear, Monotonie/center-start/edge-end bei Radial | `tests/gradient_tool.rs` | grün |
| `from == to`: füllt mit Startfarbe (Linear+Radial), transparenter Start = No-Op; Selection hart/weich (Coverage×Alpha)/leer; Alpha-Interpolation (0→255), Blend über Bestand; Clipping und Extremkoordinaten ohne Panic | `tests/gradient_tool.rs` | **grün inkl. Regressionstest für gefundenen Overflow-Bug** |
| Undo auf Dokument-Ebene (nur aktive Ebene bemalt, andere unangetastet); UI-nahe Degenerate-Regel (`from==to`) und eindeutige Kind-Labels headless gespiegelt | `tests/gradient_tool.rs` | grün |

**Gefundener + behobener Fehler:** `paint_gradient` panikte bei Extremkoordinaten
(`i32::MIN`/`i32::MAX`) in Debug-Builds an `(to.x - from.x)` (Attempt to subtract
with overflow). QA-Reproduktion → Meldung an core-dev; Fix: Cast **vor** der
Subtraktion (`to.x as f32 - from.x as f32`, analog y) plus Core-Regressionstest
`gradient_handles_extreme_coordinates_without_overflow`; QA-Guard bleibt aktiv.

## Effekt-Vorschau (task-70)

Die Preview-Helfer (`preview_dimensions`, `resample_selection`, `build_preview`,
`SurfaceSignature`/`SelectionSignature`, `EffectPreview`-Cache) liegen in der
Bin-Crate `vpaint-app` und sind dadurch nicht aus `tests/qa` importierbar. QA
verifiziert sie headless über die App-Unit-Tests plus die Core-Contract-Tests
der Pipeline:

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Downscale: max. 256 px auf der langen Kante, Seitenverhältnis, kleine Bilder unverändert, 0-Größe → (0,0) | `cargo test -p vpaint-app preview` (`preview_dimensions_downscale_to_max_256`) | **9 Preview-Tests grün** |
| Vorschau == CPU-Effekt auf bilinear verkleinerter Basis; Identitäts-Effekt erhält die verkleinerten Pixel | `cargo test -p vpaint-app preview` (`preview_downscales_bilinearly_and_applies_effect`, `identity_effect_keeps_downscaled_pixels`) | grün |
| Selection-Maske: Auswahl wird box-gesampelt auf Preview-Größe skaliert und maskiert (links invertiert/rechts original); 0-Size → `None`, keine Panic | `cargo test -p vpaint-app preview` (`preview_is_masked_by_selection`, `resampled_selection_keeps_coverage`, `zero_sized_surfaces_yield_none`) | grün |
| Cache/Signaturen: gleiche Basis+Spec+Selection ⇒ gleiche Signatur/Textur-ID; Änderung an Pixel/Spec/Selection invalidiert; leere Surface → `None`; `clear()` leert | `cargo test -p vpaint-app preview` (`signatures_change_only_on_real_changes`, `cache_key_tracks_spec_base_and_selection`, `texture_cache_hits_without_work_and_updates_on_change`) | grün (egui-Kontext headless) |
| Core-Contract der Pipeline: Preview-Dimensionen-Regel als Referenz, alle 13 Effekt-Specs deterministisch auf 256×128, maskierte Vorschau (None/leer/Selection), 0-/1-px-/huge-Inputs panic-frei | `tests/effect_preview_contract.rs` | 4 Tests grün |
| UI-Toggle: Checkbox „Vorschau (CPU, max. 256 px)“; GPU-Pfad unabhängig (Vorschau nutzt nur CPU) | manueller Smoke-Test (Display) | dokumentiert |

## Curves (task-75)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| 256er-LUT == unabhängige piecewise-lineare Referenz für 10 Kontrollpunkt-Sets (Identity, S-Kurve, invertiert, alle-schwarz/weiß, nicht-monoton, flach, Endpunkt-konstant, Zig-Zag); `curve_channel` == LUT für alle 256 | `tests/curves_tool.rs` | grün |
| Letztes Segment 192..255 mit **Spanne 63** (Diskriminator x=254: korrekt 255 vs. Span-64-Variante 254), Knoten `[0,64,128,192,255]`, Endpunkte konstant geklemmt, S-Kurve-Referenzwerte (x=96→80, x=160→176, x=192→224) | `tests/curves_tool.rs` | grün |
| Alle 256 Eingabe-Bytes auf 256×1-Rampe (R/G/B + Alpha), Alpha byte-identisch, Maskierung, Identity = byte-exakter No-Op, jede nicht-neutrale Kurve ändert das Bild, Undo | `tests/curves_tool.rs` | grün |
| **GPU-vs-CPU bit-exakt (Toleranz 0)**: 7 Kontrollpunkt-Sets (inkl. nicht-monoton/konstant) auf 1x1/3x2/13x7/70x5 (Pad-Grenzen) plus 256×1-Byte-Rampe | `tests/effects_gpu.rs` | **28/28 GPU-Tests grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI-nah: Graph-Mapping/Kontrollpunkt-Auswahl (`curve_graph_mapping_and_nearest_point`), Identity/No-Op der `CurvesParams`, Label „Curves“/mode 13/`EffectSpec::COUNT=14` | `cargo test -p vpaint-app curves` + `tests/effects_cpu.rs` | grün |

## Glow (task-80)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| CPU-Glow == unabhängige **Blur+Screen-Referenz** (Größen 5x3…7x5, Radien 0.5/1/2/5/12/64, Intensitäten 0.25/0.5/1/2/4/NaN/−1/9), Alpha byte-identisch, Input unmutiert | `tests/glow_tool.rs` | grün |
| Literal-Referenz: flaches 51-Grau, Radius 5 → Intensität 1 = **92**, Intensität 2 = **133**; Screen-Tonkurve für Uniform-Level 0…255 × Intensitäten | `tests/glow_tool.rs` | grün |
| Identity/Grenzen: `radius<=0` (inkl. NaN→0) OR `intensity<=0` = byte-exakt; NaN-Intensität→1 ist **nicht** identisch; Radius-Clamp [0,64], Intensität [0,4]; winzige Intensität (<0.5 LSB) ist nicht-identisch, kann aber unsichtbar sein (dokumentierte Test-Erwartung, von core-dev bestätigt) | `tests/glow_tool.rs` | grün |
| Impuls-Halo (Radius-Streuung, Zentrum bleibt weiß, weit außen schwarz), Maskierung mit weicher Selection + Alpha, Undo auf Dokument-Ebene, UI-NoOp-Regel | `tests/glow_tool.rs` | grün |
| **GPU-vs-CPU bit-exakt (Toleranz 0)**: 8 Radius-/Intensity-Sets inkl. NaN/Inf auf 1x1/3x2/13x7/70x5 (Pad-Grenzen) plus Impuls- und Flachgrau-Referenz; f32-Blur + quantisierter Screen-Combine; Alpha exakt | `tests/effects_gpu.rs` | **29/29 GPU-Tests grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI-nah: `GlowParams`-Clamp/No-Op, Glow-Vorschau == CPU-Referenz/Identity | `cargo test -p vpaint-app glow` | 2 App-Tests grün |

## Neue Bildformate (task-83)

Import: PNG/JPEG/WebP/BMP **+ TGA/TIFF/QOI/DDS/AVIF**; Export: PNG/JPEG/WebP/BMP
**+ TGA/TIFF/QOI**; DDS/AVIF sind import-only (kein Encoder). Format-Erkennung
läuft über Content-Magic mit Dateiendung als Hinweis; TGA hat keine Magic-Bytes
und braucht zwingend `.tga`. Alle Exporte schreiben atomar (Temp + Rename).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| TGA/TIFF/QOI Roundtrip pixel- und alpha-exakt (5x4-Muster mit sichtbaren Alphas, .tif/.tiff/Uppercase, 1x1, atomare Writes ohne Temp-Reste) | `tests/image_formats.rs` | grün |
| Import-only DDS (4x4-DXT1-Fixture, rotes Pixel) und AVIF (2x2-Fixture, rgb(200,60,30) ±12, Default-Feature `avif`/libdav1d) | `tests/image_formats.rs` (Fixtures in `tests/qa/testdata/`) | grün |
| DDS/AVIF-Export wird als `UnsupportedExtension` abgelehnt, ohne Datei anzulegen | `tests/image_formats.rs` | grün |
| Content-Detection: TIFF/QOI/DDS-Magic in `.dat` lädt; TGA ohne `.tga` → `UnsupportedFormat`; Endungs-Case-Insensitivity | `tests/image_formats.rs` | grün |
| Fehlerpfade: korrupte/trunkierte/fehlende Dateien → `IoError` ohne Panic; Oversize-Header (QOI/TGA/DDS) → `DimensionTooLarge` **vor** Decode; `.exr`-Export → `UnsupportedExtension` | `tests/image_formats.rs` + `tests/io_roundtrip.rs` | grün |
| Regression PNG/WebP/BMP pixel-exakt, JPEG opak/dimensionsstabil; Projekt-PNG-Payload unverändert | `tests/image_formats.rs` | grün |
| Hinweis: `save_image` schreibt den **Composite**; `blend_over` normalisiert RGB unter Alpha 0 (transparente Pixel bleiben transparent, RGB geht verloren) — für alle Exportformate gleich, in den Roundtrip-Tests berücksichtigt | `tests/image_formats.rs` | dokumentiert |

## Clone Stamp (task-87)

Der Clone Stamp kopiert Pixel aus einem **unveränderlichen Source-Snapshot**:
Zielpixel `p` sampelt `source[p + offset]` (Offset = Quellanker − erster
Zielpunkt, bleibt pro Strich konstant). Compositing = Brush-Dab
(`falloff * opacity`) × Selection-Coverage, straight-alpha Normal; transparente
Source-Pixel werden übersprungen, OOB-Ziel-/Quellpixel ebenfalls. Kein Feedback
ist durch die Snapshot-Übergabe konstruktiv ausgeschlossen.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Offset-Mapping `source[p+offset]` für alle bemalten Pixel (opake Quelle, volle Coverage) | `tests/clone_stamp_tool.rs` | grün |
| Exakte unabhängige Referenz: Dab-Geometrie (Falloff/Opacity) × Selection, Normal-Blending über 5 Radien × 4 Härte-/Opazitäts-Paare × 3 Selections × 3 Offsets = 180 Kombinationen, plus dirty Rect | `tests/clone_stamp_tool.rs` | grün |
| Kein Feedback: überlappende Stempel auf opakem Input bleiben reine Source-Mappings (Snapshot wird nie gelesen, nachdem er bemalt wurde) | `tests/clone_stamp_tool.rs` | grün |
| Falloff/Opacity: Zentrum > Rand, Opacity 0.5 ≈ halbe Alpha, Opacity 0 = No-Op/`None`; Source-Alpha: transparent überspringt, halbtransparent blendet über Bestand, opak ersetzt | `tests/clone_stamp_tool.rs` | grün |
| Selection (hart/leer/weich), Line-Stamps (Endpunkte, Referenzzentren, Degenerate, OOB), dirty Rect = exakte BBox der geänderten Pixel, Extremkoordinaten (`i32::MIN/MAX`, Offset-Mapping über i64) ohne Panic | `tests/clone_stamp_tool.rs` | grün |
| Tool-Metadaten: `Tool::COUNT == 15`, Shortcut **S**, `is_paint`, Serde `"clone_stamp"`, Settings-Sanitizing (Radius ≤ 4096) | `tests/clone_stamp_tool.rs` | grün |
| Editor: Undo nach Stempel, kein leerer History-Schritt bei OOB (nur bei `Some(dirty)` gespeichert), UI-Offset-State (Anker→Offset konstant, `source_position(first)==anchor`) | `tests/clone_stamp_tool.rs` + `cargo test -p vpaint-app clone` | grün |

## Oil Paint / Kuwahara (task-92)

Kuwahara-Filter: `r = clamp(brush_size, 1, 8)`; für jeden Pixel werden vier
`(r+1)²`-Quadranten (TL/TR/BL/BR inkl. Zentrum, Edge-Repeat-Sampling) über
Rec.601-Luma-Populationsvarianz verglichen; der varianzärmste Quadrant gewinnt
(Epsilon-Tie-Break `1e-5`, Reihenfolge TL→TR→BL→BR), Ausgabe ist dessen
RGB-Mittel; Alpha bleibt byte-identisch. Oil Paint ist **nie** eine Identität
(brush 0→1), das Flatbild ist byte-exakt.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| CPU == unabhängige Kuwahara-Referenz (Quadranten/Varianz/Tie-Break/Mittel) über Größen 1x1/3x2/6x5/9x9/12x7/1x9/9x1 × brush 0…10 sowie 9/20/u32::MAX (Clamp) | `tests/oil_paint_tool.rs` | grün |
| Klassiker: Flatbild byte-exakt (5 Farben inkl. Alpha 0/128), Impuls 9x9 r2 Zentrum = **28**, 1×N-TL-Sieg (Rampen-Referenz), isolierter Ausreißer wird geglättet | `tests/oil_paint_tool.rs` | grün |
| brush_size-Clamp 0→1/9→8/u32::MAX→8 (`sanitize_oil_brush_size`), Alpha byte-identisch, Input unmutiert, `is_identity()` immer false; Serde `{"oil_paint":{"brush_size":3}}`, Mode 15, Label „Oil Paint“, `COUNT == ALL.len()` | `tests/oil_paint_tool.rs` + `tests/effects_cpu.rs` | grün |
| Maskierung (Selection/leer), Undo auf Dokument-Ebene | `tests/oil_paint_tool.rs` | grün |
| **GPU-vs-CPU ≤1 LSB**: brush 0/1…8/100 auf 1x1/3x2/13x7/70x5 (Pad-Grenzen), Impuls und Flachbild (flach byte-exakt), Epsilon-Tie-Break bei 1×N; Alpha exakt | `tests/effects_gpu.rs` | **30/30 GPU-Tests grün** auf RADV PHOENIX (Mesa 26.3.1), gemessen max. 1 LSB |
| UI-nah: `OilPaintParams`-Clamp, Oil-Paint-Vorschau == CPU-Referenz | `cargo test -p vpaint-app oil` | 2 App-Tests grün |

## Bild als Ebene importieren (task-95)

Die Editor-Helfer (`centered_surface`, `insert_imported_layer`,
`import_layer_name`, `import_layer_from_path`) liegen in der Bin-Crate
`vpaint-app`; `cargo test -p vpaint-app import` prüft sie direkt. Die QA-Suite
pinnt den Vertrag zusätzlich über die öffentlichen Core-/IO-APIs.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Zentrierung über die dokumentierte Offset-Regel `(Dokument − Quelle)/2` (Rust-Integerdivision, Top-Left-Rundung bei ungeraden Deltas), transparente Auffüllung, Pixel byte-exakt | `tests/import_layer_contract.rs` | grün |
| Überdimensionierte Quellen werden auf Dokumentgröße geclippt (nur der zentrale Bereich sichtbar, außen transparent), nie größer als das Dokument | `tests/import_layer_contract.rs` | grün |
| Einfügen als Top-Level direkt über der aktiven Top-Level-Ebene (Position 0/1/2 und letzter), neue Ebene aktiv, bestehende Reihenfolge/Pixel unverändert; Gruppen-Kind aktiv → Einfügen über der Gruppe, Gruppe + Kind intakt | `tests/import_layer_contract.rs` | grün |
| Undo stellt Ebenenzahl/Reihenfolge/Pixel wieder her; Fehlerpfad (fehlende/korrupte Datei) mutiert das Dokument nicht; Namensregeln (Dateistamm, `.PNG`, doppelte Endungen, leer/`.`/`..` → „Importiert“) | `tests/import_layer_contract.rs` | grün |
| UI-nah: Datei-Menü-Eintrag „Als Ebene importieren…“ ist immer aktiv (nur die MRU-Liste ist gegated) und öffnet den Import-Dialog; Helfer-Tests im App-Crate laufen headless | `cargo test -p vpaint-app import` | 4 App-Tests grün |

## Motion Blur / Pencil Sketch (task-100)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| MotionBlur == unabhängige Tap-Referenz: `d = round(clamp(distance,0,64))` (half-away), Taps `t=-d..=d` mit `round(t·cos)`, `round(t·sin)` (Duplikate zählen), per-Achsem Edge-Repeat, RGB-Mittel, Alpha Zentrum — Größen 1x1…9x9 × Distanzen 0…100/NaN/Inf/−2 × Winkel 0…360/NaN/Inf | `tests/motion_blur_pencil_sketch.rs` | grün |
| Literal-Referenzen: 7×1-Impuls d2/0° = `[0,51,51,51,51,51,0]`, 90° vertikal analog, 45°-5×5-Impuls (2,2)=51 und (3,3)=102; Rundungs-/Clamp-Fälle (0.5→1, 1.5→2, 2.5→3, >64→64) | `tests/motion_blur_pencil_sketch.rs` | grün |
| MotionBlur-Identity `distance<0.5` (inkl. NaN/negativ), Winkelperiodizität (450°==90°), NaN/Inf-Winkel→0, Flatbild invariant, Alpha byte-identisch | `tests/motion_blur_pencil_sketch.rs` | grün |
| PencilSketch == unabhängige Sobel-Referenz (Rec.601-Luma, `edge=clamp(mag/4·strength)`, RGB=1−edge); 4×2-Kante: Kantenspalten 0 / flache Seiten 255, Strength 0.5 → 128, Strength 0 → ganz weiß; Flatbilder weiß (Alpha erhalten); Strength-Clamp 0..4/NaN→1; nie Identity | `tests/motion_blur_pencil_sketch.rs` | grün |
| Beide: `apply_effect`-Dispatch, Selection-Maskierung (inkl. leer), Undo; Serde/Mode 16/17/Label/`COUNT == ALL.len()`; UI-nah `cargo test -p vpaint-app motion`/`pencil` (Parameter-Clamp/NoOp, Preview == CPU-Referenz) | `tests/motion_blur_pencil_sketch.rs` + `tests/effects_cpu.rs` | grün |
| **GPU-vs-CPU bit-exakt (Toleranz 0)**: beide Effekte auf 1x1/3x2/13x7/70x5 (Pad-Grenzen), Impuls/Kante, Distanz-/Winkel-/Strength-Extremen inkl. NaN/Inf; PencilSketch-Flatbild weiß | `tests/effects_gpu.rs` | **32/32 GPU-Tests grün** auf RADV PHOENIX (Mesa 26.3.1), gemessen 0 LSB |

## Selection invertieren & Copy-Merged (task-104)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `Selection::inverted`: komplementiert **jeden** Coverage-Wert (255−v, inkl. 0/1/127/128/129/254/255), Receiver unverändert, Dimensionen gleich, Involution, Empty↔Full, weiche Ellipsen-/Rechteckkanten bleiben weich, 0-Größe ohne Panic | `tests/selection_invert_copy_merged.rs` | grün |
| `Document::invert_selection`: ohne Auswahl → Vollauswahl; vorhandene Maske → Komplement (inkl. Soft-Edge); **stale Maße → Full**; gibt immer `true` zurück; History-Contract des UI-Helfers (Snapshot nur bei Änderung, Undo stellt `None`/Maske wieder her); Integration: invertierte Maske steuert `apply_masked` exakt (Coverage-Lerp) | `tests/selection_invert_copy_merged.rs` | grün |
| Copy-Merged-Contract (`clipboard::copy_surface` gespiegelt): Quelle = `doc.composite()`, ohne Selection ganze Surface, mit Selection Bounding-Box, Alpha × Coverage (Floor, weiche Kanten erhalten), leere Selection → `None`, Composite/Dokument bleiben unverändert | `tests/selection_invert_copy_merged.rs` | grün |
| UI-nah: Ctrl+I invertiert (ohne Auswahl alles), Ctrl+Shift+C kopiert zusammengeführt, `I` allein bleibt Eyedropper; App-Tests `invert_without_selection_selects_all` und `copy_merged_uses_composite_and_selection_bounds` grün | `cargo test -p vpaint-app` + Shortcut-Mirror | grün |

## DDS-Export (task-107)

DDS-Export schreibt ein **unkomprimiertes 32-Bit-BGRA**-DDS (128-Byte-Dateiheader,
Top-Down-Zeilen, straight Alpha, atomar). Der `image`-Decoder kann nur
DXT-komprimierte DDS; für dieses exakte Layout gibt es einen eigenen
Fallback-Reader. DXT-DDS-Import läuft weiter über `image`; AVIF bleibt
import-only.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Header unabhängig geparst: Magic `DDS `, Header-Größe 124, Flags `CAPS|HEIGHT|WIDTH|PITCH|PIXELFORMAT`, Height/Width, Pitch `width*4`, Depth 0, Mip 0, `reserved1` genullt, Pixelformat 32 mit `DDPF_RGB|ALPHAPIXELS`, FourCC 0, 32 bpp, BGRA-Masks, `DDSCAPS_TEXTURE`, Rest genullt; Gesamtlänge 128 + w·h·4 | `tests/dds_export.rs` | grün |
| Payload = Composite in BGRA (Top-Down, straight Alpha); Re-Import erhält Pixel/Alpha/Größe, Ebenenname und Single-Layer-Dokument bei Größen 1x1/1×7/7×1/5×3/13×2 sowie layered Documents | `tests/dds_export.rs` | grün |
| Atomarer Overwrite: vorhandene Garbage-Datei wird ersetzt, größere Dokumente hinterlassen keine Alt-Bytes, genau eine Datei (kein Temp-Rest); `.DDS`-Endung case-insensitiv; Content-Detection über `.dat` | `tests/dds_export.rs` | grün |
| Fehlerpfade: truncated Header/Payload, manipulierte Masks → `IoError` ohne Panic; Oversize-Header → `DimensionTooLarge` **vor** Decode; fehlende Datei → `ReadFile`; fehlendes Zielverzeichnis → `WriteFile` ohne Datei | `tests/dds_export.rs` | grün |
| DXT-Regression: `tiny.dds` (DXT1, 4×4 rot) lädt weiterhin über den `image`-Decoder, auch als `.dat`; Fallback-Reader übernimmt nur das unkomprimierte BGRA-Layout | `tests/dds_export.rs` + `tests/image_formats.rs` | grün |

## History-Labels & Verlauf-Panel (task-111)

`History::record_labeled` speichert pro Snapshot ein Label (Default „Änderung“);
Labels wandern mit ihren Snapshots zwischen Undo- und Redo-Stack,
`undo_labels`/`redo_labels` liefern neueste zuerst. Das Panel zeigt beide Listen,
Hover-Texte mit Labels und springt per Klick um `i+1` Schritte
(`undo_steps_for_entry`/`redo_steps_for_entry`).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Default-/Custom-Labels, Reihenfolge (neueste zuerst), Label-Wanderung bei Undo/Redo inkl. gemischter Sequenz, Labels bleiben an ihren Snapshots | `tests/history_labels.rs` | grün |
| Limit: Trim der ältesten Undo-Labels, `new(0)`→1, Default 64, `set_limit` trimmt sofort und bleibt ≥1; `clear` leert beide Stacks, behält Limit; neuer Record leert die Redo-Labels | `tests/history_labels.rs` | grün |
| Leere History (keine Labels/Jumps), UTF-8-/verbatim-Labels, Sprung-Logik: Eintrag `i` = `i+1` Schritte, Überlauf stoppt ohne Panic, Restore-Zustand nach Jump korrekt | `tests/history_labels.rs` | grün |
| UI-nah: App-Tests `history_labels_and_navigation_steps`, `labeled_history_navigation_and_jump_semantics`; Panel-Hover/Undo-/Redo-Liste und Jump-Verdrahtung manuell im Smoke-Test | `cargo test -p vpaint-app` | grün |

## Hue/Saturation (task-116)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `rgb_to_hsl`/`hsl_to_rgb` gegen Primär-/Sekundärfarben (Rot/Grün/Blau/Gelb/Cyan/Magenta), Weiß/Schwarz/Grau, RGB↔HSL-Roundtrip; klassische hue2rgb-Werte; Hilfsfunktions-Parität zur unabhängigen Referenz | `tests/hue_saturation.rs` | grün |
| HueSaturation == unabhängige RGB→HSL→Shift→RGB-Referenz über Größen 1x1…9x9 × Hue/Sat/Light inkl. ±180/±1/NaN/Inf/out-of-range | `tests/hue_saturation.rs` | grün |
| Literal-Referenzen: Rot+120→Grün, Blau+120→Rot (Wrap), Rot−120→Blau, Rot±180 gleich, **Rot+240 = Rot+180 = Cyan (Clamp, kein zweiter Wrap)**; Rot sat−1→Grau 128; Rot light+0.5→Weiß, −0.5→Schwarz; Grau+Sat→Rotstich (R>G=B); Grau hue-only unverändert | `tests/hue_saturation.rs` | grün |
| Identity (alle drei 0, inkl. −0.0) byte-exakt mit Early-Return (auch Alpha-0-RGB), Sanitizing (±180/±1, NaN→0), Alpha byte-identisch, Input unmutiert, Selection-Maskierung, Undo, Serde/Mode 18/Label/`COUNT == ALL.len()` | `tests/hue_saturation.rs` + `tests/effects_cpu.rs` | grün |
| **GPU-vs-CPU ≤1 LSB**: 11 Parameter-Sets auf 1x1/3x2/13x7/70x5 (Pad-Grenzen) plus Primärfarben-Referenzen (Rot+120→Grün etc.); pointwise HSL im Shader mit identischer `rem_euclid`/hue2rgb-Logik; Alpha exakt | `tests/effects_gpu.rs` | **33/33 GPU-Tests grün** auf RADV PHOENIX (Mesa 26.3.1), gemessen 1 LSB |
| UI-nah: `HueSaturationParams`-Clamp/NoOp, Preview == CPU-Referenz | `cargo test -p vpaint-app hue` | 2 App-Tests grün |

## PDF-Export (task-120)

`save_pdf` schreibt ein einseitiges PDF 1.4 mit fünf indirekten Objekten
(Catalog, Pages, Page, Contents, Bild-XObject), korrekter xref-Tabelle/Trailer
und atomarem Write. Das Bild ist das Composite, **über Weiß geflattet** (Alpha
geht in die RGB-Werte ein), als RGB8-XObject mit `FlateDecode`; A4/Letter
platzieren es proportional zentriert im Randbereich, `ImageSize` nutzt
1 px = 1 pt ohne Rand (Limit 14.400 pt/Seite).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Container: `%PDF-1.4`-Header, 4-Byte-Binärmarker, 5 Objekte in Reihenfolge, xref-Tabelle (Einträge 0..5, `n`-Offsets zeigen exakt auf `N 0 obj`), Trailer `/Size 6 /Root 1 0 R`, `startxref` == xref-Offset, `%%EOF` | `tests/pdf_export.rs` | grün |
| Seitengröße: A4 595.28×841.89, Letter 612×792, ImageSize = Bildgröße (Rand ignoriert); `/MediaBox`-Werte und Content-Stream-`cm` == unabhängige Fit+Center-Formel über Größen/Ränder; 1×1; Seite 1px=1pt | `tests/pdf_export.rs` | grün |
| Bild-Payload: `FlateDecode` via `flate2` dekomprimiert == `composite` über Weiß (RGB8, W·H·3 Bytes), Transparenz → Weiß, halbtransparentes Rot korrekt; Bild-Dict (`/Subtype /Image`, `/DeviceRGB`, `/BitsPerComponent 8`, `/Filter /FlateDecode`) | `tests/pdf_export.rs` | grün |
| Atomarer Overwrite (Garbage-Datei ersetzt, genau eine Datei), **deterministische** Bytes bei gleicher Eingabe; Extension-unabhängig (`.pdf`/`.dat`) | `tests/pdf_export.rs` | grün |
| Fehlerpfade: Margin NaN/Inf/negativ/zu groß → `InvalidPdfOptions`; ImageSize > 14.400 pt → `PdfPageTooLarge`; 0-Größe → `InvalidDimensions`; fehlendes Zielverzeichnis → `WriteFile` (keine Datei) | `tests/pdf_export.rs` | grün |
| UI-nah: PDF-Dialog-Parameter/Enabled + gültige PDF-Optionen | `cargo test -p vpaint-app pdf` | 2 App-Tests grün |

## Ebenen-Transform Rotation/Zoom (task-124)

`Document::transform_active_layer(angle, scale)` rotiert (im Uhrzeigersinn) und
skaliert die aktive **Bitmap**-Ebene um ihr Zentrum, ohne die Dokumentgröße zu
ändern: Inverse Mapping-Sampling (bilinear, premultiplied Alpha, außerhalb
transparent); 90/180/270 mit Scale 1 sind exakte, ins Canvas zentrierte
Pixel-Permutationen. Gruppen liefern `false`, Identity (`angle==0 && scale==1`
nach Normalisierung/Clamp) ändert nichts.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Identity: 0/360/−360/NaN/Inf-Winkel und NaN-Scale liefern `false` ohne Änderung; Winkel werden normalisiert (450 bzw. −270 == 90°, NaN/Inf → 0); Scale clamp `[0.01, 16]` | `tests/layer_transform.rs` | grün |
| 90/180/270 mit Scale 1 == exakte Permutationen zentriert ins Canvas (Quadrat + Nicht-Quadrat 4x9/9x4); andere Layer und Selection unverändert; Dokumentgröße bleibt | `tests/layer_transform.rs` | grün |
| Freie Winkel 30/45/60/135/200/300/−45 und Scales 2/0.5/1.25/0.75/3 sowie Kombinationen (6 Winkel × 3 Scales) == unabhängige inverse bilineare Premultiplied-Referenz | `tests/layer_transform.rs` | grün |
| Zentrum/Ecken (90°-Drehung des Impulses/der Ecke), Alpha bleibt, **keine dunklen Fransen** (solid Rot bleibt Rot an halbtransparenten Kanten), Group-Guard: Top-Level-Gruppe `false`, Bitmap-Kind transformiert nur das Kind; 0-Größen sicher | `tests/layer_transform.rs` | grün |
| Undo stellt Pixel/Layer wieder her; Identity erzeugt keinen History-Schritt; UI-Parameter-Spiegel (Winkel ±180/0.1°, Scale 0.1…4/0.01, NoOp-Regel) konsistent mit Core | `tests/layer_transform.rs` + `cargo test -p vpaint-app transform` | 2 App-Tests grün |

## Settings-Persistenz & Checkerboard (task-127)

`PersistedSettings` (Schema 1, JSON, XDG-Pfad, atomar, korrupt → Defaults)
speichert jetzt auch `undo_limit` (Default 64, Clamp 1..=256), `checkerboard`
(Default an) und `checker_size` (Default 8, Clamp 4..=64). Das Undo-Limit wird
beim Start in `History::new` gesetzt und im Dialog sofort via `set_limit`
angewendet. Das Schachbrett ist eine wiederholende 2×2-Textur (hell 190 / dunkel
135, Nearest) mit Zellgröße `clamp(checker_size,1,128) · clamp(zoom,0.01,64)`,
mindestens 0,5 px.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Settings-Defaults/Grenzen/Roundtrip/Clamp/Corrupt-Fallback/Verzeichnis-Anlage (inkl. `undo_limit`, `checkerboard`, `checker_size`) | `cargo test -p vpaint-app settings` | **10 App-Tests grün** |
| Defaults/Ranges: `undo_limit=64` (1..256), `checkerboard=true`, `checker_size=8` (4..64); Reset-Werte == Defaults | `tests/settings_checker_contract.rs` | grün |
| Undo-Limit-Anwendung: `History::new(limit)`, `set_limit` trimmt sofort (neueste bleiben), Erhöhen holt Alte nicht zurück, Slider-Werte 1/2/64/128/256 halten exakt N Einträge | `tests/settings_checker_contract.rs` | grün |
| Checkerboard-Zellgröße: linear mit Zoom (Default 8), Clamps 1..128/0.01..64, Minimum 0,5 px, monoton in Größe/Zoom | `tests/settings_checker_contract.rs` | grün |
| 2×2-Textur-Parität: diagonale Zellen gleich, benachbarte verschieden, Ursprung hell, unabhängig von der Zellgröße; Settings-Clamp 4..64 ist Teilmenge des Helper-Clamps 1..128 | `tests/settings_checker_contract.rs` | grün |

## JPEG XL (task-130)

JPEG XL ist **optional** über die externen libjxl-Tools `djxl`/`cjxl` angebunden
(auf der Referenzmaschine installiert: v0.13.0). `.jxl` wird über die Endung
geroutet (case-insensitiv), Import konvertiert nach Temp-PNG und nutzt den
normalen PNG-Loader (Limits/RGBA-Konvertierung geteilt), Export schreibt
Composite-PNG → `cjxl -q 90` → atomarer Rename. Temp-Dateien liegen neben
Quelle/Ziel und werden auf Erfolg **und** Fehlerpfaden entfernt.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| q90-Gradienten-Roundtrip 64×64: JXL-Magic (bare Codestream oder ISO-BMFF), Größe/Name, max. Kanal-Δ ≤32, Mittel-Δ ≤6; Alpha exakt (0/1/128/255); 1×1/3×2/7×1/1×5 | `tests/jxl_export.rs` | grün (djxl/cjxl 0.13.0 vorhanden) |
| Extension-Routing: `.JXL` case-insensitiv; echte JXL-Datei ohne `.jxl` wird bewusst **nicht** content-gesnifft (`UnsupportedFormat`); nicht-JXL mit `.jxl` → `ExternalToolFailed` ohne Panic | `tests/jxl_export.rs` | grün |
| Atomarer Overwrite (Garbage-Datei ersetzt, genau eine Datei) ohne `.vpaint-jxl-*`-Temp-Reste; korrupte Datei/fehlendes Zielverzeichnis → strukturierte `IoError`; keine Regression bei PNG/WebP/BMP/TIFF/QOI/TGA | `tests/jxl_export.rs` | grün |
| Fehlende Tools (injizierte Fake-Tools) → `ExternalToolNotFound`/`ExternalToolFailed`, Temp-Cleanup, kein Zielfile | `crates/vpaint-io/src/jxl.rs` (App-/IO-Unit-Tests) | grün |

**Beobachteter Test-Flake (kein Produktfehler):** Im vollen Workspace-Lauf
schlug einmal `jxl::tests::successful_export_uses_temp_files_and_atomic_rename`
mit `ExternalToolFailed ... (could not be started): Text file busy (os error 26)`
fehl — der frisch geschriebene Fake-Tool-Script wurde unter paralleler Last sofort
exec'ed (`ETXTBSY`). Einzeln und in Wiederholungen liefen alle
`vpaint-io`-Tests grün; Wiederholungslauf `scripts/test-all.sh` PASS. An io-dev
als möglicher Retry/Flake-Härtung gemeldet (Testcode in `crates/*/src`).

## Ebenen-Thumbnails (task-133)

Der Ebenen-Panel-Cache hält pro `LayerId` eine egui-Textur (max. 48 px lange
Kante, Aspect erhalten, kein Upscaling; Gruppen = Composite der Kinder). Er wird
nur bei Dokumentänderungen aufgefrischt und entfernt veraltete IDs; die 2×2-…
nein: die Thumbnails werden als 40-px-Box mit erhaltendem Aspect dargestellt.
Die Helfer liegen in der Bin-Crate (`cargo test -p vpaint-app thumbnail`/`row`);
QA pinnt den headless Vertrag über Core-Daten.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Dimensionen unabhängig: lange Kante ≤48, Aspect per Rundung, kein Upscaling, beide Seiten ≥1, 0-Größen → `(0,0)`; Tabellenfälle (100×50→48×24, 50×100→24×48, 49×49→48×48, 1000×1→48×1, 95×47→48×24, 16384×8192→48×24, …) | `tests/layer_thumbnails_contract.rs` | grün |
| 40-px-Display-Box: Aspect exakt (außer 1-px-Floor), kein Upscaling, `(0,0)` erreicht den Display-Pfad nie | `tests/layer_thumbnails_contract.rs` | grün |
| Cache-Quell-IDs == sichtbare Baumzeilen (Top-Level + Gruppen + Kinder), Zeilen topmost-first; kollabierte Gruppen verstecken Kind-Zeilen, Kinder bleiben im Cache; Refresh mit kleinerem Dokument entfernt **alle** stale IDs | `tests/layer_thumbnails_contract.rs` | grün |
| Gruppen-Thumbnail nutzt das `render_layers()`-Composite (Dokumentgröße → gleiche 48-px-Regel), Kinder eigene Surfaces; LayerIds stabil über Surface-Edits/Undo, neue IDs bei Add, verschwinden bei Remove | `tests/layer_thumbnails_contract.rs` | grün |
| App-seitig: `thumbnail_dimensions_keep_aspect_and_clamp`, `thumbnail_image_downscales_bilinearly`, `thumbnail_texture_updates_in_place_for_same_size`, `cache_refreshes_and_removes_stale_ids`, `cache_includes_group_composite_and_children`, `layer_tree_rows_orders_indents_and_marks_selection` | `cargo test -p vpaint-app thumbnail`/`row` | 5 Thumbnail- + 1 Row-Test grün |

## AVIF-Export (task-136)

AVIF-Import bleibt beim `image`-Crate (`avif-native`/dav1d); **Export** ist
optional über `avifenc` angebunden (auf der Referenzmaschine v1.4.2): Composite →
Temp-PNG im Zielverzeichnis → `avifenc -q 90 --qalpha 100 <png> <temp>.avif` →
Output-Prüfung → atomarer Rename. Temp-Dateien (`.vpaint-tool-*`) werden auf
Erfolg und Fehlerpfaden entfernt; fehlende Tools/failed encoder sind
strukturierte `IoError`.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| q90-Gradienten-Roundtrip 32×32 mit Alpha-Rampe: ISO-BMFF-Magic (`ftyp` + `avif`/`avis`), Größe/Name, max. Kanal-Δ ≤24, Mittel-Δ ≤6; **Alpha exakt** (`--qalpha 100`); 1×1/3×2/7×1/1×5 | `tests/avif_export.rs` | grün (avifenc 1.4.2 vorhanden) |
| `.AVIF`-Extension-Routing case-insensitiv (andere Endungen nehmen den Tool-Pfad nie); atomarer Overwrite (Garbage-Datei ersetzt, größere Dokumente, genau eine Datei) ohne `.vpaint-tool-*`-Reste | `tests/avif_export.rs` | grün |
| Fehlerpfade: fehlendes Zielverzeichnis → `WriteFile`; korrupte AVIF-Datei → strukturierter Decode-Fehler ohne Panic; fehlendes `avifenc` → `ExternalToolNotFound`/`ExternalToolFailed` (IO-Unit-Tests mit injizierten Tools) | `tests/avif_export.rs` + `crates/vpaint-io/src/avif.rs` | grün |
| Keine Regression: AVIF-Import-Fixture (2×2) weiterhin decodierbar, PNG/WebP/BMP/TIFF/QOI/TGA/DDS daneben unverändert, AVIF daneben ladbar | `tests/avif_export.rs` + `tests/image_formats.rs` | grün |

## Text-Formatierung (task-139)

Text-Layout/Rendering (`TextStyle`, `TextAlign`, `layout_text`, `render_text`,
`line_align_offset`) liegt in der Bin-Crate `vpaint-app` und ist über
`cargo test -p vpaint-app text` headless abgedeckt; die eingebetteten DejaVu-
Fonts werden zusätzlich als Asset-Contract geprüft.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Font-Laden: eingebettete Regular/Bold/Oblique/BoldOblique laden; fehlender Stil fällt auf Regular zurück; `font_loaded`/`fonts_loaded` | `cargo test -p vpaint-app text` | **17 App-Tests grün** |
| Layout: leere Eingabe, harte Newlines, Umbruch an Wortgrenzen, zeichenweiser Umbruch überlanger Wörter, Zeilenbreiten/Höhen | `cargo test -p vpaint-app text` | grün |
| Ausrichtung: `line_align_offset` (Left 0, Center halb, Right rechts, negative Breite geklemmt) und tatsächlich verschobene gerenderte Pixel | `cargo test -p vpaint-app text` | grün |
| Stile: Bold-Layout breiter als Regular (fontdue-Metriken), alle vier Varianten rendern | `cargo test -p vpaint-app text` | grün |
| Rendering: paintet Glyphen straight-alpha, respektiert Selection-Coverage, clippt an Surface-Grenzen, Alpha 0/leer/0-Größe = No-Op | `cargo test -p vpaint-app text` | grün |
| Dialog-Parameter: `TextParams::sanitized` (Größe 4…512, NaN→32, Text/Farbe erhalten) | `cargo test -p vpaint-app text_params` | grün |
| Assets (QA): vier gültige, verschiedene TrueType-Fonts (sfnt-Tabellen, unitsPerEm/numGlyphs/cmap plausibel), Lizenzdatei, vollständige Style-Slot-Matrix | `tests/text_assets_contract.rs` | 4 Tests grün |

## Move Selected Pixels (task-142)

Das Move-Werkzeug hebt die ausgewählten Pixel in eine Floating-Surface und
verschiebt die Auswahl mit; die Editor-Helfer (`lift_selection`,
`compose_lifted`, `moved_selection_surface`, `translated_selection`,
`translated_surface`, `begin/update/end_move`) liegen in der Bin-Crate und sind
über 7 App-Tests abgedeckt. QA pinnt die dokumentierten Formeln headless.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Lift: floating α = `floor(α·coverage/255)`, Base α = `floor(α·(255−coverage)/255)`, Farben erhalten, Split verliert ≤1 LSB; volle Coverage → Quelle transparent; Bounds = Selection-Bounds ∩ Surface; leer/0-Größe → `None` | `tests/move_selected_contract.rs` | grün |
| Offset-Komposition: `cleared` + Floating an `bounds + (dx,dy)` (Normal, volle Opacity), Zero-Offset == Original byte-exakt, Überlappungen/Clipping korrekt | `tests/move_selected_contract.rs` | grün |
| Selection-Offset: `translated_selection` verschiebt Coverage mit Clip am Canvas (starke Offsets → leer), Maskengröße bleibt | `tests/move_selected_contract.rs` | grün |
| Fallback ohne Auswahl: ganze Ebene um `(dx,dy)` translatieren, außerhalb transparent, Zurück-Translation stellt Pixel wieder her | `tests/move_selected_contract.rs` | grün |
| Commit/Undo: History-Label „Auswahl verschieben", Undo stellt Pixel **und** Selection-Position wieder her; No-op-Offset ändert nichts | `tests/move_selected_contract.rs` + `cargo test -p vpaint-app` (7 Tests) | grün |
| **Shortcut-Konsistenz:** `Tool::Move` = `M` (Core-Metadaten + App-Keymap + Tastenkürzel-Fenster), `V` ist nicht an Move gebunden (kein stale UI-Hinweis im Repo); alle Shortcuts unique/roundtrip-fähig | `tests/move_selected_contract.rs` | grün |
| Gruppen-Guard: `begin_move` bricht bei aktiver Gruppe früh ab (Code), **kein App-Unit-Test vorhanden** → als Testlücke an ui-dev gemeldet | `crates/vpaint-app/src/actions.rs` | Lücke gemeldet |

## Farbwahl HSV/Hex/Palette (task-145)

Die Farbwahl-Helfer liegen in der Bin-Crate (`color_ui.rs`) und sind über
`cargo test -p vpaint-app color` (7 Tests) direkt abgedeckt; QA pinnt die
dokumentierten Formeln zusätzlich als unabhängigen Spez-Contract.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| RGB→HSV: Rot/Grün/Blau/Gelb/Cyan/Magenta (H 0/60/120/180/240/300, S=V=1), Graustufen H=S=0, Schwarz/Weiß; HSV→RGB inkl. Hue-Wrap (480°==120°, 360°==0°, negative Hue), S/V/NaN-Clamps | `cargo test -p vpaint-app color` | 7 App-Tests grün |
| HSV-Roundtrip: RGB→HSV→RGB ≤1 LSB für Referenzfarben (App) bzw. >400-Gitter (QA-Spez-Contract); Alpha wird separat getragen | App + `tests/color_picker_contract.rs` | grün |
| Hex: `#RRGGBB`, `RRGGBB`, `#RGB`, `RGB` (case-insensitiv, getrimmt), Kurzform ×17, Alpha immer 255; 11 Fehlerformen; Format `#RRGGBB` uppercase + Parse-Roundtrip für die ganze Palette | App + `tests/color_picker_contract.rs` | grün |
| Palette: exakt 24 deckende, eindeutige Farben (Graurampe 0/64/128/192/255, Schwarz/Weiß/Rot enthalten) | App + `tests/color_picker_contract.rs` | grün |
| Primär-/Sekundärzuordnung: Default `Primary`, Labels „Primär"/„Sekundär" (`ColorTarget`), Sekundärfarbe gleiche RGBA-Form | App + `tests/color_picker_contract.rs` | grün |

## GPU-Layer-Textur-Cache (task-148)

`GpuEngine::composite` cached pro gerendertem `LayerId` eine `Rgba8Unorm`-Textur
mit FNV-1a-Signatur über `Surface::as_bytes()`: nur geänderte **sichtbare**
Layer werden hochgeladen, entfernte IDs gepruned, hidden Layer bleiben gecacht,
Canvas-Größenwechsel leert den Cache; Gruppen laufen über die synthetische
`render_layers()`-Textur. Neue Accessoren: `last_layer_uploads()`,
`cached_layer_count()`. Das Rendering bleibt bit-identisch (GPU-vs-CPU-Tests).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Upload-Zahlen: erster Composite = alle sichtbaren Layer; identischer Composite = **0 Uploads** über mehrere Frames; 1-Pixel-Änderung = 1; zwei geänderte Layer = 2 | `tests/gpu_layer_cache.rs` (Vulkan headless) | grün |
| Cache-Verwaltung: Add = 1 Upload/Cache +1, Remove = 0 Uploads + **Prune**, hidden Layer bleiben gecacht (Toggle 0, hidden-Änderung 0 → sichtbar 1), unsichtbare/Opacity-0-Layer werden nicht hochgeladen | `tests/gpu_layer_cache.rs` | grün |
| Canvas-Größenwechsel leert den Cache (Full-Re-Upload) und aktualisiert `size()`; Gruppen-Composite nutzt die synthetische Textur (Kind-Änderung = 1 Upload, Kinder werden nicht einzeln hochgeladen) | `tests/gpu_layer_cache.rs` | grün |
| Rendering bit-identisch GPU vs. CPU; 5 Engine-interne Cache-Tests (`layer_cache_*`) inkl. Perf-Messungen | `cargo test -p vpaint-gpu` | **40/40 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Perf-Evidenz (gpu-dev): 256×256/16 Layer/15 Frames — unchanged 0 Uploads vs. all-changed 16 Uploads (4096 KiB/Frame) → **~2 ms/Frame** gespart; 128×128/4 Layer unchanged ~1,96 ms/Frame | Engine-interne Messungen | dokumentiert |

## Dirty-Rect-Uploads (task-152)

Beim Malen/Kopierstempeln sammelt die UI pro aktiver Top-Level-Bitmap-Ebene die
Dirty-Rects (Bounding-Box-Union) und übergibt sie als
`GpuEngine::composite_with_partial(doc, Some(PartialUpload { layer_id, rect }))`.
Die Engine schreibt dann nur den geclippten Rect in die gecachte Layer-Textur
(`bytes_per_row = Breite*4`, Origin = Rect), setzt die Cache-Signatur auf den
aktuellen Surface-Stand (nächster unveränderter Frame = 0 Uploads/0 Bytes) und
fällt bei unbekannter ID, Gruppe, fehlendem Cache, Größenwechsel oder
leerem/komplett außerhalb liegendem Rect auf den Full-Upload-Pfad zurück.
Rendering ist bit-identisch zum Full-Composite. Neue Metrik:
`last_upload_bytes()`.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Bytes/Uploads: Full-Composite > Partial 2×3 = **24 B/1 Upload**, danach 0/0; wiederholtes Partial bleibt autoritativ; geänderter, nicht deklarierter Layer = Full-Upload im selben Pass | `tests/gpu_partial_uploads.rs` (Vulkan headless) | grün |
| Ecken + Clipping: alle 4 Ecken, voll überdeckende OOB-Rects (Bytes = geclippte Fläche×4, z. B. (−5,−3,9,8) → 4×5), teilweise außerhalb; Cache-Count stabil über viele Partials | `tests/gpu_partial_uploads.rs` | grün |
| Full-Fallbacks: unbekannte ID, Gruppe, fehlender Cache-Eintrag, Größenwechsel (Cache geleert → 2 Full-Uploads), leere/komplett außerhalb liegende Rects bei geänderter Surface | `tests/gpu_partial_uploads.rs` | grün |
| UI-Recte: Same-Layer-Union zur Bounding-Box (auch disjoint), leere/None ignoriert, Ebenenwechsel ersetzt, nur Top-Level-Bitmaps aktivieren Partial (Gruppe/Kind deaktivieren), `clear`/andere Mutationen reset; App-Tests `partial_upload_union_reset_and_validation`, `partial_upload_disabled_for_group_and_group_child` | `tests/dirty_rect_ui_contract.rs` + `cargo test -p vpaint-app partial` | grün |
| Rendering bit-identisch Partial vs. Full, 5 Engine-interne Dirty-Rect-Tests inkl. Byte-Savings | `cargo test -p vpaint-gpu` | **45/45 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Perf-Evidenz (gpu-dev): 512×512, 3 Layer — Partial 8×8 = **256 B/Frame** vs. Full-Layer 1.048.576 B/Frame → **4096×** weniger Upload-Bytes; 10 Frames 142,5 ms vs. 158,9 ms (Debug) | Engine-interne Messungen | dokumentiert |

## Grid & Lineale (task-155)

Die Helfer (`grid_lines_doc`, `ruler_step_doc`, `ruler_ticks`, `ruler_label`,
`RULER_THICKNESS`) und die Settings-Felder (`show_grid`, `grid_size`,
`show_rulers`) liegen in der Bin-Crate und sind über
`cargo test -p vpaint-app` abgedeckt; QA pinnt die Formeln headless.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Rasterlinien: exakte Vielfache des Schritts im Bereich, unsortierte/negative Bereiche normalisiert, `grid_size=0`→1, Cap 4096 Linien, gleichmäßiger Abstand, Origin 0 | `tests/grid_ruler_contract.rs` | grün |
| Ruler-Step: „schöne“ Schritte 1…20 000, erster Schritt mit `step·zoom ≥ min_px`, Zoom <0.01/NaN→1, min_px NaN→50, Monotonie in Zoom/min_px | `tests/grid_ruler_contract.rs` | grün |
| Ticks == Rasterlinien des Schritts, Labels = Dokumentkoordinaten (inkl. negativ/0), `RULER_THICKNESS=18` | `tests/grid_ruler_contract.rs` | grün |
| Settings: Defaults `show_grid=false`, `grid_size=32`, `show_rulers=true`; Clamp 4…256 (0→4, >256→256); Reset-Werte; App-Tests `grid_and_ruler_helpers`, `grid_settings_clamp` | `tests/grid_ruler_contract.rs` + `cargo test -p vpaint-app grid` | grün |

## Linux-Packaging (task-158)

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `.desktop`: `Type=Application`, `Name`, `Exec=vpaint %F`, `TryExec=vpaint`, `Icon=vpaint`, `Terminal=false`, `Categories` mit Graphics, `MimeType` mit `application/x-vpaint`/`image/png`/`image/jpeg`; `desktop-file-validate` (sofern installiert) | `tests/packaging_linux.rs` | grün |
| MIME-XML: `application/x-vpaint`, Glob `*.vpaint` (case-insensitive), `sub-class-of`; SVG: `<svg>`, `viewBox`, `<title>`, keine externen Refs; beide `xmllint --noout` (sofern installiert) | `tests/packaging_linux.rs` | grün |
| Shell: `bash -n` für Installer/Uninstaller + Executable-Bits; `--help` Exit 0 mit Nutzungstext, unbekanntes Argument Exit 2 für beide Skripte | `tests/packaging_linux.rs` | grün |
| Install/Uninstall im temporären `PREFIX` (Release-Binary vorhanden): Binary nach `lib/vpaint/vpaint` (executable, >1 MB), Symlink `bin/vpaint -> ../lib/vpaint/vpaint` (auflösbar), Icon/Desktop/MIME byte-gleich zur Quelle; **Fremddateien in `share/applications`, Icons und `lib` bleiben erhalten**; zweites Uninstall idempotent (Exit 0); `install-local.sh --uninstall` delegiert korrekt | `tests/packaging_linux.rs` | grün |
| README dokumentiert Installation (`## Linux-Installation`, Installer, `PREFIX`, `~/.local`, Zielpfade, `--uninstall`, `$PREFIX/bin`, `Exec=vpaint %F`) | `tests/packaging_linux.rs` | grün |

## DPI (task-163)

Dokumente tragen eine Auflösung in DPI (`DPI_DEFAULT=96`, Clamp `[1,1000]`,
NaN→96). `Document::dpi()/set_dpi/new_with_dpi`, Snapshots/History und alle
Bild-/Layer-Operationen erhalten bzw. restaurieren sie; das Projektformat
speichert DPI nur in v2 (`dpi_x`/`dpi_y`, optional, Default 96), v1 bleibt
DPI-frei und lädt mit 96. Custom-DPI erzwingt v2, auch ohne Gruppen.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Defaults aller Konstruktoren 96, `new_with_dpi`/`set_dpi` sanitieren (NaN→96, Clamp 1…1000, Infinities), Pixel/Größe/Layer unangetastet | `tests/dpi_contract.rs` + `cargo test -p vpaint-core dpi` | grün |
| Snapshot enthält `dpi_x/dpi_y`, Restore rekonstruiert sie, ungültige Snapshot-Werte werden repariert; History Undo/Redo stellt DPI wieder her | `tests/dpi_contract.rs` + Core-Tests | grün |
| DPI-Erhalt über `resize_image`, Canvas-Resize (mit/ohne Fill), Rotate/Flip (Dokument + aktive Ebene), Transform, Selection, Add/Group/Flatten/Remove | `tests/dpi_contract.rs` + Core-Test `image_operations_preserve_dpi` | grün |
| Projekt v1: keine DPI-Felder, Extra-Felder werden ignoriert → 96 DPI; v2: Custom-/Fraktional-DPI und Gruppen-Roundtrip, fehlende Felder → 96, Out-of-Range beim Laden geklemmt, Nicht-Float → `ProjectJson`-Schemafehler; Custom-DPI erzwingt v2 (auch Y-only) | `tests/dpi_contract.rs` | grün |
| UI-nah: DPI-Dialogparameter/Defaults, Größe-ändern mit DPI als **ein** History-Schritt inkl. Restore, neues Dokument mit DPI | `cargo test -p vpaint-app dpi` | 4 App-Tests grün |

## ICC-Farbmanagement (task-167)

`vpaint-color` lädt **liblcms2** zur Laufzeit via `libloading` (kein Build-/Link-
Dependency). Fehlt die Bibliothek, liefern alle Einstiegspunkte
`ColorError::LibraryMissing` und Bildimport behält die Pixel. Konvertierung ist
in-place straight-alpha RGBA8 (Alpha unverändert, Puffer muss ganze Pixel sein).
PNG-`iCCP`-Chunks werden vom IO-Layer gelesen und best effort nach sRGB
konvertiert; fehlende/korrupte/zu große Profile lassen die Pixel unverändert.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `LIBRARY_NAMES`/`available()`; `srgb_profile_bytes` mit gültigem ICC-Header (deklarierte Größe ≤ Buffer, `RGB `, `acsp`); sRGB-Konvertierung nahezu identisch (≤1 LSB RGB, Alpha byte-exakt), leere Puffer No-op, Nicht-4-Vielfache → `Size` | `tests/icc_color.rs` | grün (liblcms2 vorhanden) |
| Fehlerpfade: leeres/korruptes/zu kurzes Profil → `Profile`/`Transform`, kein Panic und kein Buffer-Change; ohne Bibliothek `LibraryMissing` (Skip-Pfad dokumentiert) | `tests/icc_color.rs` | grün |
| Thread-Safety: 8 Threads konvertieren eigene Puffer parallel, Ergebnisse == sequenzielle Referenz (deterministisch, kein gemeinsamer Zustand außer dem einmalig geladenen Handle) | `tests/icc_color.rs` | grün |
| PNG: ohne `iCCP` byte-gleich; synthetischer sRGB-`iCCP`-Chunk (QA baut CRC32/Zlib selbst) ≤1 LSB + Alpha exakt; korrupte/zu kurze/überlange und nach-IDAT-Platzierte Chunks → Pixel unverändert; TGA/QOI/BMP/TIFF/AVIF unberührt | `tests/icc_color.rs` + IO-interne Linear-RGB-Fixture | grün |
| IO-seitig: Linear-RGB-`iCCP`-Fixture wird sRGB-konvertiert, sRGB-Profil ≤1 LSB, ohne Profil unverändert, invalid/malformed Chunks unverändert | `crates/vpaint-io/src/{image_io,png_icc}.rs` | grün |

## Sechs weitere Blend-Modi (task-171)

`BlendMode::ALL`/`COUNT` sind jetzt **14** (IDs 0…13; neu 8…13: Color Burn,
Color Dodge, Reflect, Glow, Negation, Xor). GPU-Shader und Core-Referenz nutzen
dieselben Formeln/Grenzfälle; der GPU-Pfad rundet Zwischenergebnisse CPU-identisch
(Alpha byte-exakt, RGB-Toleranz 2, gemessen 0 LSB). Die UI-ComboBox baut auf
`BlendMode::ALL`, das Projektformat schreibt stabile snake_case-Namen.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Katalog: 14 Modi, `COUNT`, IDs 0…13, `from_shader_id(14)=None`, Labels/Display, eindeutige UI-Labels | `tests/blend_modes_extra.rs` | grün |
| Serde/Schema: `normal…xor` stabil, Roundtrip, unbekannter Name = Fehler; Projekt-Roundtrip aller 14 inkl. On-Disk-`blend_mode`-Namen und Gruppen | `tests/blend_modes_extra.rs` + `io_roundtrip` | grün |
| CPU-Formeln: unabhängige `blend_channel`-Referenz für alle 14 über 8×8-Wertegrid; Grenzfälle ColorBurn (s=0→0), ColorDodge/Reflect (s=1→1), Glow (b=1→1), Negation/Xor sym./geclampt, NaN/Inf | `tests/blend_modes_extra.rs` | grün |
| Alpha/Opacity: Source-over-α-Formel, transparenter Backdrop = Quellfarbe, Opacity 0/Source-α 0 = No-op; 8-Bit-Wrapper == f32-Referenz für alle 14 | `tests/blend_modes_extra.rs` | grün |
| GPU-vs-CPU alle 14: `gpu_matches_cpu_for_every_blend_mode`, `all_fourteen_blend_modes_boundaries_and_padding_match_cpu` (Palette × Alpha × Opacity × Größen inkl. 256-B-Padding), `shader_and_blend_mode_ids_are_in_sync`; gemessene max. Abweichung 0 LSB, Alpha exakt | `cargo test -p vpaint-gpu` | **46/46 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| QA-Regression behoben: `io_roundtrip`-Test für alle 14 Modi hatte u8-Overflow (`index*20`) und Opacity > 1 (Projekt clampt) — Testformeln korrigiert, Roundtrip prüft jetzt echt alle 14 | `tests/io_roundtrip.rs` | grün |

## PDN via jflib (task-197/198/199)

`.pdn` läuft vollständig über den `jflib-img-pdn`-Codec (MS-NRBF-Objektgraph,
deferred Pixel-Payloads, EXIF-DPI/ICC): Import aller Ebenen bottom-up
(BGRA→RGBA, straight alpha), Name (UTF-8 lossy), Opacity (`u8/255`),
Sichtbarkeit, **alle 14 Blendmodi**, DPI (inch/cm/pixel) und best-effort
ICC→sRGB; Export aus dem gerenderten Ebenenstapel (Gruppen werden zu Bitmaps)
mit Metadaten, DPI und sRGB-ICC, atomar (temp + rename). `.pdn` ist über
`load_image`/`load_project`/`save_project` geroutet; `save_image` exportiert
weiterhin kein PDN.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Import-Metadaten: 3 Ebenen (Reihenfolge, Namen inkl. UTF-8, Opacity 255/128/0, Visible, Blends Normal/Multiply/ColorBurn), DPI 300×150, BGRA→RGBA-Pixel/Alpha exakt; alle 14 PDNB-Modes korrekt gemappt | `tests/pdn_import.rs` | grün |
| DPI-Einheiten: inch (144/72), cm (100/50 → 254/127), pixel (→96/96); sRGB-ICC-Profil ≤1 LSB + Alpha exakt, korruptes ICC-Profil → Pixel byte-genau unverändert | `tests/pdn_import.rs` | grün |
| Export-Roundtrip 1/2/3 Ebenen (Namen/Visible/Blend/Opacity innerhalb 1/255, Pixel ±1 LSB wegen sRGB-ICC, Alpha exakt, DPI ±0,05); Gruppen-Export via `render_layers()` mit Metadaten des synthetischen Layers | `tests/pdn_import.rs` | grün |
| Routing/Atomic: `save_project(.pdn)`/`load_project`/`load_image`; `save_image` → `UnsupportedExtension` ohne Datei; zweimaliges Speichern hinterlässt **keine Temp-Datei**; NUL-Namen werden saniert | `tests/pdn_import.rs` | grün |
| Fehler/Limits: leer/garbage/truncated → `PdnDecode { code < 0 }`, fehlende Datei → `ReadFile`, sparse >1 GiB → `PdnTooLarge`, 16385 px breit → `DimensionTooLarge` | `tests/pdn_import.rs` | grün |
| UI: Open/Save-Dialog (`pdn_file_dialog_has_title_and_hint`), `.pdn`-Routing + Default-Pfad, Speichern/Reopen aller Ebenen | `cargo test -p vpaint-app` (`pdn_*`, `save_pdn_routes_and_reopens_all_layers`) | 3 App-Tests grün |

## Layer Properties & Image Info (task-177)

Der Dialog „Ebenen-Eigenschaften“ bearbeitet Name, Sichtbarkeit, Deckkraft und
Blend-Modus eines Baumknotens (Top-Level oder Gruppen-Kind) als **einen**
History-Schritt; „Bild → Informationen…“ zeigt read-only Maße, Auflösung,
Ebenen-Zähler, aktiven Pfad, Auswahl und GPU-Backend. Die App-Tests
(`layer_name_sanitizing_and_info_rows`,
`layer_properties_apply_in_one_history_step_and_undo`) sind die produktive
Autorität; QA pinnt die Verträge headless gegen Core-Daten.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Namens-Sanitizing: trimmen, leer/Whitespace/NBSP → `None`, 128 **Zeichen** (nicht Bytes, Multibyte-sicher), innere Spaces erhalten; Dialog-Defaults (leerer Pfad/Name, sichtbar, 100 %, Normal) und `from_layer`-Kopie aller Felder | `tests/layer_properties_info.rs` + App-Test | grün |
| Apply aller vier Felder = **ein** History-Snapshot; Undo stellt alle atomar wieder her, Redo wendet sie wieder an; unveränderte Werte und leerer Name sind No-Ops ohne History-Eintrag | `tests/layer_properties_info.rs` + App-Test | grün |
| Opacity: Clamp 0…1, NaN→1 im Dialog; `Layer::set_opacity` ignoriert NaN und clampt finite Werte | `tests/layer_properties_info.rs` | grün |
| Gruppen: Eigenschaften wirken nur am Gruppenknoten (Kinder Namen/Sichtbarkeit/Blend unverändert), Kind über Pfad `[group, child]` editierbar, Gruppen-Metadaten überleben Projekt-Roundtrip | `tests/layer_properties_info.rs` | grün |
| Bild-Info (read-only): Maße/DPI/Ebenen (Top-Level + gesamt rekursiv)/Aktiver Pfad/Auswahl (keine/leer/Rechteck)/GPU-Backend; DPI-Formatierung (Ganzzahl vs. 1 Dezimale, NaN/Clamp), Pfad-Formatierung; Berechnung mutiert das Dokument nicht | `tests/layer_properties_info.rs` + App-Test | grün |
| Abbrechen: Dialog schließt ohne `record_before`, Zustand bleibt unverändert (App-Test/UI-Pfad) | `panels.rs`/`actions.rs` | grün |

## Vier Farb-/Ton-Effekte (task-182)

`EffectSpec` hat jetzt **23** Varianten (Modes 19…22): **Exposure**
(`c·2^amount`, `amount [-5,5]`), **TemperatureTint**
(`r·(1+0.3t)`, `b·(1−0.3t)`, `g·(1+0.3·tint)`, beide `[-1,1]`), **Desaturate**
(`lerp(c, Rec.601-Luma, amount)`, `amount [0,1]`) und **InvertAlpha**
(`α' = 255−α`, RGB unverändert). Die ersten drei sind Alpha-erhaltend und nur
bei neutralen Parametern Identitäten; InvertAlpha ist nie eine Identität und
ändert Alpha absichtlich. Die GPU nutzt CPU-vorberechnete Faktoren.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige CPU-Referenzwerte/Formeln: Exposure (1→(200,255,100), ±5 saturiert, −5→(3,6,2)), TemperatureTint ((1,0)→(130,128,140), (−1,0)→(70,128,255), (0,1)→(100,166,200)), Desaturate (1→124-Grau, 0.5→(162,112,87)), InvertAlpha (0↔255, 128↔127, doppelt=Identität, RGB unverändert) | `tests/effects_extra_cpu.rs` + Core-Tests | grün |
| Sanitizing/Clamps: Exposure ±5 (NaN→0, ±Inf saturierend), TemperatureTint ±1, Desaturate 0…1; `EffectSpec::sanitized`/Serde (`exposure`, `temperature_tint`, `desaturate`, `invert_alpha`) | `tests/effects_extra_cpu.rs` + `effects_cpu.rs` | grün |
| Metadaten: `COUNT=23`, Labels „Exposure/Temperature/Tint/Desaturate/Invert Alpha“, IDs 19…22, `from_mode_id(23)=None`, Identity-Regeln (InvertAlpha nie) | `tests/effects_cpu.rs` | grün |
| GPU-vs-CPU (headless Vulkan): alle vier Effekte über Padding-Größen 1×1/3×2/13×7/70×5 mit Parameter-/NaN-/Inf-Matrix, **≤1 LSB** (gemessen 0 für Exposure/Desaturate/InvertAlpha, 1 für TemperatureTint), Alpha byte-exakt bzw. InvertAlpha exakt `255−α`, RGB unverändert; alle 23 Specs geprüft | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **47/47 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI-NoOp: neutrale Parameter (Exposure 0, Temp/Tint 0/0, Desaturate 0) → kein History-Schritt; Dialogparameter/Defaults | `cargo test -p vpaint-app` (`exposure_temperature_desaturate_params_and_noop`, `color_effect_previews…`) | grün |
| **QA-Befund (behoben):** die neuen Helfer fehlten in der crate-root-Re-Export-Liste; core-dev hat alle `pub fn`/`pub const` aus `effects.rs` crate-root re-exportiert und einen Compile-Time-Guard `api_contract::effect_helpers_are_exported_at_crate_root` ergänzt. QA importiert wieder über `vpaint_core::…` (Core **333/333**) | `crates/vpaint-core/src/lib.rs` | behoben |

## Auto Level (task-190)

`EffectSpec::AutoLevel` (modus 23, parameterlos) streckt jeden RGB-Kanal
datenabhängig auf die volle Spanne: `c' = clamp((c−min)/(max−min))` mit
`auto_level_channel_stats` (normalisiert, R/G/B). Kanäle mit 8-Bit-Spanne
< `AUTO_LEVEL_MIN_SPAN` (`1/255`) bleiben unverändert — der Vergleich läuft in
8-Bit-Schritten, eine 1-Stufen-Spanne (100/101) wird also gestreckt. Alpha ist
byte-identisch; ein Flatbild ist ein datenabhängiger No-Op, aber Auto Level ist
nie eine parameter-level Identität (die UI erkennt den No-Op am Ergebnis und
spart History).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| CPU-Statistik: min/max pro Kanal normalisiert in RGB-Reihenfolge, Alpha ignoriert, leere Surface → `[(0,1);3]`; `AUTO_LEVEL_MIN_SPAN = 1/255` | `tests/effects_auto_level.rs` + Core-Tests | grün |
| Streckung: Referenz (10,0,50),(100,128,50),(200,255,50) → (0,0,50),(121,128,50),(255,255,50); Graukeil 100/150/200 → 0/128/255; Flatbild/1×1 unverändert; 1-Stufen-Spanne 100/101 → 0/255; kanalunabhängige Spannen (konstantes R bleibt) | `tests/effects_auto_level.rs` | grün |
| Alpha byte-exakt, `apply_effect`-Dispatch, Modus 23/`from_mode_id`, Serde `"auto_level"`, nie Identität; `COUNT=24`/Labels | `tests/effects_auto_level.rs` + `effects_cpu.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen 1×1/3×2/13×7/70×5, Flatbild/1×1 byte-exakt, 0…255-Rampe byte-exakt, Graukeil/Referenzen **±1 LSB** (CPU-vorberechnete min/span-Uniforms, Schwellen 1:1 Core), 1-Stufen-Kanal → 0/255, Alpha byte-exakt; alle 24 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **48/48 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI-No-Op/History: Flatbild → kein History-Schritt; kontrastarmes Bild → genau ein Schritt + Undo; Preview == CPU-Referenz | `cargo test -p vpaint-app` (`auto_level_without_change_skips_history`, `auto_level_change_is_one_history_step_and_undoable`, `auto_level_preview…`) | 3 App-Tests grün |

## Vignette (task-195)

`EffectSpec::Vignette { amount, radius }` (Modus 24, Defaults 0.5/0.5)
verdunkelt radial: `nx=(x+0.5)/w−0.5`, `ny=(y+0.5)/h−0.5`,
`d=|n|/0.70710678` (1 an idealen Ecken), `t=clamp((d−radius)/(1−radius))`
(bei `radius=1` nur ideale Ecken), Smoothstep `falloff=t²(3−2t)`,
`factor=1−amount·falloff`; RGB×factor (clamped), Alpha byte-identisch.
Identity genau `amount==0`; `amount`/`radius` in `[0,1]` (NaN→0 bzw. 0.5).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Faktor-Formel über Größen/Amount/Radius-Raster (inkl. Radius-1-Sonderbranch), Zentrum 1, Kante/Ecke dunkler, größerer Radius heller, leere Flächen Factor 1 | `tests/effects_vignette.rs` | grün |
| 9×9-Referenzen: amount1/r0 → Zentrum 255/Ecke 9/Kantenmitte 79; r0.5 → 255/32/213; amount0.5/r0 → Ecke 132; r1 unverändert; 1×1 unverändert | `tests/effects_vignette.rs` | grün |
| RGB-Skalierung + Alpha byte-exakt (auch Alpha 0), Identity `amount==0` (inkl. NaN→0), Sanitizer/Defaults, `apply_effect`-Dispatch, Modus 24/Label/Serde, `from_mode_id(COUNT)=None` | `tests/effects_vignette.rs` + `effects_cpu.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding 1×1/3×2/13×7/33×21/70×5 + Alpha-Palette, Amount/Radius-Sweep inkl. NaN/±Inf/Clamp, Toleranz 2 (gemessen **0 LSB**), Alpha byte-exakt; amount 0/radius 1 byte-identisch; 1×1 unverändert; 9×9-Referenzen ±1; alle 25 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **49/49 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI-No-Op/Preview: Stärke 0 → kein History-Schritt, Parameter-Clamps, Preview == CPU-Referenz | `cargo test -p vpaint-app` (`vignette_params_clamp_and_noop`, `vignette_preview…`) | 2 App-Tests grün |

## Recolor (task-203)

`Tool::Recolor` (Tool 16, Shortcut **R**, serde `"recolor"`, Paint-Tool)
färbt Pixel um, deren maximale Per-Kanal-Distanz über **R, G, B und A** zur
Zielfarbe `<= tolerance` ist (`0` = exakt inkl. Alpha). Treffer werden per
Brush-Falloff × Opacity × Selection-Coverage in Richtung Zielfarbe ge-lerpt;
**Alpha bleibt unverändert**, Dirty-Rects enthalten nur tatsächlich geänderte
Pixel. Linien setzen Dabs entlang der Strecke (Endpunkte immer, Non-Matches
werden übersprungen); leere/geclippte/0-große Eingaben → `None`.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Tool-Metadaten: `COUNT=16`, ALL, Label „Recolor“, Shortcut R (case-insensitiv), serde, `is_paint`, alle Shortcuts/Labels eindeutig; Blend-/Effekt-Counts unverändert (14/25) | `tests/recolor_tool.rs` | grün |
| Match: max. Distanz über R/G/B/A, Tolerance 0 exakt (inkl. Alpha), Grenzen 1/2/5/255, Symmetrie, größte Differenz entscheidet | `tests/recolor_tool.rs` | grün |
| Stamp: Treffer → RGB-Lerp, Alpha exakt, Dirty-Rect nur geänderte Pixel; Tolerance 0 nur exakte Farbe (+1-Kanal und Alpha-1 bleiben), Tolerance 2 zieht Nachbarn mit; kein Treffer → `None` ohne Änderung | `tests/recolor_tool.rs` | grün |
| Selection (Rect, fraktionale 128-Coverage) und weicher Falloff/Opacity skalieren den Lerp; Opacity 0 → `None`; Linie: Endpunkte/kontinuierlich/Non-Match-Lücke/dickes Band; from==to ein Dab | `tests/recolor_tool.rs` | grün |
| Grenzen: leere Surface-Varianten, Dab komplett außerhalb, Eck-Clipping (Dirty-Rect innerhalb der Surface), keine Panik | `tests/recolor_tool.rs` | grün |
| UI: Tool-Mapping/Sampling/Enabled, Strich ersetzt nur Ziel-Farbe als **ein** History-Schritt | `cargo test -p vpaint-app` (`recolor_tool_mapping_sampling_and_enabled`, `recolor_stroke_replaces_target_only_and_is_one_history_step`) | 2 App-Tests grün |

## History-Speicherlimit (task-207)

`History` kann zusätzlich zum Count-Limit ein Byte-Limit halten
(`set_memory_limit`, `0` = unbegrenzt, Default 0). Die Größe eines Snapshots
wird deterministisch geschätzt: `128 + name.len() + 8·active_path.len() +
Σ Layer(128 + name.len() + surface.as_bytes().len() + Kinder rekursiv) +
Auswahl(64 + width*height)`. Eviction entfernt älteste **Undo**-Einträge, bis
Count- und Byte-Limit halten, lässt aber immer mindestens einen Eintrag stehen;
Redo-Einträge zählen in `memory_usage`, werden aber nur durch einen neuen
`record` gelöscht (der Redo ohnehin leert). Labels/Undo/Redo bleiben unverändert.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Größen-Schätzung: Konstanten 128/128/64, Referenz 286 B (1×1) und 346 B (4×4); Deltas für Dokumentname (+1 B/Zeichen), zusätzliche Ebene (128+Name+Surface), Auswahl (64+w·h), Gruppenkind rekursiv, `active_path`-Eintrag (+8); `memory_usage==snapshot_bytes` | `tests/history_memory.rs` | grün |
| Byte-Eviction: 3×286 B bei 600-B-Limit → 2 bleiben (`["C","B"]`, Usage 572 ≤ 600); Limit 1 → genau 1 Eintrag (286 > Limit, undo-bar); Trims sofort; Anheben bringt nichts zurück; 0 = unbegrenzt; Count- und Byte-Limit unabhängig/ kombiniert | `tests/history_memory.rs` | grün |
| Redo: zählt in `memory_usage`, wird beim Trimmen nicht gelöscht (nur Undo, min. 1), neuer `record` leert Redo; Labels/Undo/Redo-Semantik (Pixel-Restore) bleiben unter Limits erhalten | `tests/history_memory.rs` | grün |
| Settings/UI: Default 1024 MiB, Clamp 64…8192 MiB (`undo_memory_limit_bytes`), Anzeige-Format „x.x MiB / y.y MiB“ bzw. „/ unbegrenzt“, frisches History mit Default-Limit und Usage 0 | `tests/history_memory.rs` + `cargo test -p vpaint-app` (`undo_memory_settings_and_formatting`, `undo_memory_limit_clamps`) | grün |

## Ink Sketch & Clouds (task-212)

`EffectSpec::COUNT` ist jetzt **27** (Modes 25/26):
**InkSketch `{ strength }`** (0…4, NaN→1) dunkelt RGB per Sobel-Kante auf
Rec.601-Luma (edge-repeat): `mag=|g|/4`, `edge=clamp(mag·strength)`,
`c'=c·(1−edge)`, Alpha byte-exakt; Flatbild byte-exakt, strength 0 Identity.
**Clouds `{ scale, seed }`** erzeugt deterministisches 4-Oktaven-Value-Noise-fBm
(wrapping-u32-Hash, Bilinear/Smoothstep, Amplituden 0.5^o): graue RGB,
`round(value·255)`, Alpha byte-exakt, unabhängig von Quell-RGB; Scale 4…256
(NaN→64).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| InkSketch: unabhängige Sobel-Referenz über Größen/Strengths (inkl. NaN, Clamp 0…4), Flatbild byte-exakt, strength≤0 Identity, 4×2-Rot/Weiß-Kante (Edge-Rot ≈75–77 @1, ≈164–168 @0.5), uniforme Bereiche unverändert, RGB wird nie aufgehellt, Alpha exakt | `tests/effects_ink_clouds.rs` | grün |
| Clouds: Hash-Referenzwerte exakt, eigene fBm-Referenz == `clouds_value` (grid/scale/seed), Werte in [0,1], Scale-Clamp, grau/Alpha exakt, deterministisch, Seed-/Scale-Variation, Quell-RGB ignoriert | `tests/effects_ink_clouds.rs` | grün |
| GPU-vs-CPU (headless Vulkan): InkSketch **bit-exakt (0 LSB)** über Padding-Größen/Strengths/NaN/Inf/Clamp, Identity/Flat, 4×2-Kante-Rotation, kein Aufhellen; Clouds **≤1 LSB** über Größen/Scales/Seeds, Grau/Alpha/Determinismus/RGB-Unabhängigkeit, 64×64; alle 27 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **51/51 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=27`, Labels „Ink Sketch"/„Clouds", IDs 25/26, `from_mode_id(27)=None`, Serde `ink_sketch`/`clouds`, Identity-Regeln (InkSketch strength≤0, Clouds nie) | `tests/effects_cpu.rs` | grün |
| UI-NoOp/Preview: Parameter/Sanitizing, neutrale Stärke → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app` (`ink_sketch_and_clouds_params`, `ink_sketch_and_clouds_previews_match_cpu_reference`) | 2 App-Tests grün |

## Drop Shadow (task-217)

`EffectSpec::COUNT` ist jetzt **28** (Mode 27): **DropShadow
`{ offset_x, offset_y, radius, opacity, color }`**. Die Quell-Alpha-Maske wird
mit dem bestehenden Gauß-Kernel geblurrt, um den Offset verschoben und mit
`color.rgb` getönt; Schatten-Alpha = `clamp(blurred_alpha·opacity·color.a/255)`.
Die Quelle wird **Normal über** den Schatten komponiert (`source over shadow`),
d. h. volle Quellpixel bleiben unverändert, der Schatten scheint durch
transparente/halbtransparente Pixel. Offsets clampen ±4096, Radius 0…64
(NaN→0), Opacity 0…1 (NaN→1). Identity: `radius < 0.5 && opacity <= 0`;
**DropShadow ändert die Ausgabe-Alpha (Compose) und gehört daher nicht in die
Byte-Identitäts-Alpha-Liste.**

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Alpha-Blur+Offset+Compose-Referenz byte-exakt über Größen/Offsets/Radien/Opacity/Farben; 7×7-Referenz (Quelle weiß, Schatten `(0,0,0,255)` bei (4,3), sonst α0), Opacity 0.5 → 127/128, color.a128 → 63/64, getönter Schatten | `tests/effects_drop_shadow.rs` | grün |
| Compose-Alpha: semi-transparente Quelle über Schatten → α≈192; Flatbild opak/transparent/geclippt unverändert; Identity byte-exakt; Sanitizer ±4096/Radius/Opacity; Mode 27/Label/Serde; Alpha-Exception explizit | `tests/effects_drop_shadow.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding 1×1/3×2/13×7/70×5, Alpha-Palette, Offsets (−3…±4096), Radius 0…64/NaN/±Inf/Clamp, Opacity 0…1/NaN/±Inf, Farben inkl. α0/128; Toleranz 2 (gemessen **0 LSB bit-exakt**), Alpha exakt; Referenzen 7×7/Opacity/color.a/α≈192/Flat/Identity; alle 28 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **52/52 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=28`, Label „Drop Shadow“, ID 27, Serde `drop_shadow`, `from_mode_id(28)=None`, Identity-Regel | `tests/effects_cpu.rs` | grün |
| UI-NoOp/Preview: Parameter-Clamps, neutrales Set (radius<0.5 & opacity 0) → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app` (`drop_shadow_params_clamp_and_noop`, `drop_shadow_preview…`) | 2 App-Tests grün |

## Outline (task-222)

`EffectSpec::COUNT` ist jetzt **29** (Mode 28): **Outline `{ width, color }`**
(Default width 3, Farbe Schwarz). Die Quell-Alpha-Maske wird mit einem
**Kreis-Max-Filter** dilatiert (`dx²+dy² <= width²`, edge-repeat), mit
`color.rgb` getönt; Outline-Alpha = `clamp(dilated_alpha·color.a/255)`. Die
Quelle wird **Normal über** der Outline komponiert, sodass opake Quellpixel und
das Innere unverändert bleiben und die Kontur nur um die Alpha-Silhouette
erscheint. `width` clampen 1…64 (0→1); **nie eine parameter-level Identity**,
und die **Ausgabe-Alpha wird verändert** (nicht in der Byte-Identitätsliste).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Kreis-Dilatations-Referenz byte-exakt über Größen/Widths (0…64)/Farben inkl. α0/128; 7×7-Referenz (Zentrum weiß, width1 rote 4-Nachbarn α255, Diagonalen α0; width3 (5,5) Kontur, (6,4) außerhalb); color.a128 → α127/128; halbtransparente Quelle α128 über roter Outline → Zentrum α≈192/r255 | `tests/effects_outline.rs` | grün |
| Composed-Alpha/Flat: Flatbild opak/transparent/1×1/leer unverändert (`outline_alpha<=0` byte-exakt), Sanitizer 1…64 (0→1), nie Identity, Mode 28/Label/Serde/Dispatch | `tests/effects_outline.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding 1×1/3×2/13×7/70×5 + Alpha-Palette, Widths 0…64, Farben inkl. α0/64/128, Toleranz 2 (gemessen **0 LSB bit-exakt**), Alpha exakt; 7×7-Referenz/Kreisform/compose α≈192/Flat/leer (GPU `InvalidSize`); alle 29 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **53/53 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=29`, Label „Outline“, ID 28, Serde `outline`, `from_mode_id(29)=None`, `is_identity()==false` (width 0→1) | `tests/effects_cpu.rs` | grün |
| UI-NoOp/Preview: Parameter-Clamp, neutrales Set? (Outline ist nie Identity; width 0==width 1), Preview == CPU-Referenz | `cargo test -p vpaint-app` (`outline_params_clamp_and_noop`, `outline_preview_matches_cpu_reference_and_expands_alpha`) | 2 App-Tests grün |

## Sharpen (Laplacian) & Emboss (Directional) (task-227)

Wegen der Namenskollision mit den bestehenden `Sharpen` (11) und `Emboss` (12)
wurden die neuen Varianten **additiv** ergänzt: `EffectSpec::COUNT` ist jetzt
**31**. **SharpenLaplacian `{ amount }`** (Mode 29, Default 1.0) nutzt einen
4-Nachbar-Laplacian pro RGB-Kanal (`c + amount·(4c−l−r−u−d)`, edge-repeat,
amount 0…10 NaN→0); **DirectionalEmboss `{ angle, strength }`** (Mode 30,
Defaults 45°/1.0) berechnet die Luma-Differenz entlang der gerundeten Richtung
(`v = 128 + (luma(p−off) − luma(p+off))·strength` auf 0…255, grau; angle 0…360
NaN→45, strength 0…10 NaN→1). Beide Alpha byte-identisch; SharpenLaplacian ist
bei amount≤0 Identity, DirectionalEmboss nie. Die alten Serde-Namen
`sharpen`/`emboss` bleiben unverändert.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| SharpenLaplacian: unabhängige Laplacian-Referenz byte-exakt über Größen/Amounts inkl. NaN/Inf/Clamp; 5×5 grau128+weiß Mitte → Mitte 255, Nachbar 1 @1 / 65 @0.5; Flat byte-exakt; amount≤0 Identity; Alpha exakt; Sanitizer 0…10 | `tests/effects_laplacian_directional.rs` | grün |
| DirectionalEmboss: unabhängige Richtungs-/Luma-Referenz byte-exakt über Größen/Angles/Strengths inkl. NaN/Inf/Clamp; Graukeil angle0 `[64,0,0,1,65]`, angle180 `[192,255,255,255,191]`, angle90 128; Flat→128er Grau, 1×1→128 mit Quell-Alpha; Alpha exakt; nie Identity | `tests/effects_laplacian_directional.rs` | grün |
| Metadaten: `COUNT=31`, Labels „Sharpen (Laplacian)"/„Emboss (Directional)", IDs 29/30, Serde `sharpen_laplacian`/`directional_emboss`, `from_mode_id(31)=None`; alte Modes/Serde unverändert | `tests/effects_cpu.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Amounts/Offsets inkl. NaN/±Inf/Clamp, Kante/Impuls/Alpha-Palette; **≤1 LSB** (gemessen 1), Alpha byte-exakt; Identity/Flat-Referenzen, Graukeil-Werte, 1×1; alle 31 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **57/57 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI-NoOp/Preview: Parameter-Clamps, SharpenLaplacian neutral (amount 0) → kein History-Schritt, Preview == CPU-Referenz, alte Menüeinträge weiter funktionsfähig | `cargo test -p vpaint-app` (`noise_sharpen_emboss_params_clamp_and_noop`, `sharpen_and_emboss_previews_match_cpu_reference`) | grün |

## Radial Blur & Zoom Blur (task-232)

`EffectSpec::COUNT` ist jetzt **33** (Modes 31/32): **RadialBlur
`{ angle_degrees }`** (Default 15°) und **ZoomBlur `{ amount }`** (Default 0,1).
Beide mitteln 16 Nearest-Neighbour-Samples (Zentrum `((w−1)/2,(h−1)/2)`,
`t=k/15`, `+1e-4`-Bias vor dem Runden, Clamp) inklusive **Alpha** und
quantisieren mit `Rgba8::from_f32`. Radial rotiert den Radiusvektor um
`t·angle`, Zoom tastet `c + v·(1−t·amount)` ab. `angle` clampen 0…360
(NaN→15), `amount` 0…1 (NaN→0,1); `<= 0` ist Identity. Flatbild/1×1 bleiben
byte-exakt, das Zentrum eines ungeraden Bildes unverändert. Die Alpha-Mittelung
ist eine **Compose-Exception** (nicht byte-identisch).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige 16-Sample-Referenz (Rotation/Zoom, Nearest-Bias, Clamp, RGBA-Mittel) byte-exakt über Größen/Angles/Amounts inkl. NaN/Inf/Clamp; Flatbild/1×1 byte-exakt; Zentrum unverändert; Determinismus; Alpha-Mittel liefert Zwischenwerte | `tests/effects_radial_zoom.rs` | grün |
| Identities angle/amount≤0, Sanitizer 0…360/0…1 (NaN-Defaults), Clamps 1000≡360 bzw. ≡1, Konstanten (`BLUR_SAMPLE_COUNT=16`, `NEAREST_SAMPLE_BIAS=1e-4`), Mode 31/32/Label/Serde/Dispatch | `tests/effects_radial_zoom.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Angles/Amounts inkl. NaN/±Inf/Clamp, Alpha-Surface/Checkerboard; RGB ≤2, **Alpha ≤2 (Mittelung, gemessen 1)**, Identities/Flat byte-exakt, Zentrum, Determinismus; alle 33 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **58/58 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=33`, Labels „Radial Blur"/„Zoom Blur", IDs 31/32, Serde `radial_blur`/`zoom_blur`, `from_mode_id(33)=None`, Identity-Regeln | `tests/effects_cpu.rs` | grün |
| UI: Parameter/Sanitizing, Preview == CPU-Referenz, neutrale Werte (0) → kein History-Schritt | `cargo test -p vpaint-app` (`radial_and_zoom_blur_previews_match_cpu_reference` u. a.) | 2 App-Tests grün |

## Bulge & Twist (task-237)

`EffectSpec::COUNT` ist jetzt **35** (Modes 33/34): **Bulge `{ amount }`**
(Default 0,5, clamp −1…1, NaN→0) und **Twist `{ angle_degrees }`** (Default 30°,
clamp −360…360, NaN→30). Beide verzerren um das Zentrum
`((w−1)/2,(h−1)/2)` mit `half_diag = sqrt(cx²+cy²)`, `r = dist/half_diag`
(Ecken r=1) und **sampeln das RGBA (inkl. Alpha)** nearest-neighbour mit
`+1e-4`-Bias + Clamp. Bulge: `r_src = r^(1/(1+amount))`, Sample
`c + v·(r_src/r)` (amount −1: r<1 → Zentrum, Ecken r=1 bleiben); Twist:
Rotation um `angle·(1−r)` bei gleichem Radius (Ecken unverändert). Identities:
Bulge `amount==0`, Twist `angle==0`; Alpha ist **nicht** byte-erhalten
(Sampling-Exception).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige inverse-/Rotations-Sampling-Referenz byte-exakt über Größen/Amounts/Angles inkl. NaN/Inf/Clamp; Flatbild/1×1 byte-exakt; Zentrum unverändert; Bulge −1 (5×5 rot/blau) → Nicht-Ecken rot/Ecken blau; Twist 120° Ecken unverändert; Alpha-Sampling/Determinismus | `tests/effects_bulge_twist.rs` | grün |
| Identities (amount/angle 0; Bulge NaN→0 identity, Twist NaN→30 nicht), Sanitizer/Clamps/Bias, Mode 33/34/Label/Serde, Dispatch ohne Input-Mutation | `tests/effects_bulge_twist.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Amount-/Angle-Sweep inkl. NaN/±Inf/Clamp, Alpha-Surface/Flat/5×5-Referenz; **RGB bit-exakt (0 LSB)**, Alpha ≤2 (gesampelt); Identities/Flat byte-exakt, Zentrum, Determinismus; alle 35 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **60/60 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=35`, Labels „Bulge"/„Twist", IDs 33/34, Serde `bulge`/`twist`, `from_mode_id(35)=None`, Identity-Regeln | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, neutrale Werte (0) → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app` (`bulge_and_twist_params_clamp_and_noop`, `bulge_and_twist_previews_match_cpu_reference`) | 2 App-Tests grün |

## Black & White & Median Blur (task-242)

`EffectSpec::COUNT` ist jetzt **37** (Modes 35/36): **BlackAndWhite
`{ red, green, blue }`** (Defaults 0,299/0,587/0,114) und **MedianBlur
`{ radius }`** (Default 2, clamp 1…5, 0→1). B&W gewichtet die Kanäle
(`sum = red+green+blue`; `sum <= f32::EPSILON` → Rec.601-Fallback) und schreibt
`v = clamp((R·red+G·green+B·blue)/sum)` in RGB; MedianBlur nimmt den
Per-Kanal-`u8`-Median eines `(2r+1)²`-Fensters (edge-repeat) mit dem Alpha des
Quellpixels. Beide sind **Alpha byte-identisch** (keine Sampling-/Compose-
Exception) und **nie** parameter-level Identities (auch Grau wird bei B&W
rewritten; der Median ist datenabhängig).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| B&W unabhängige Gewichts-Referenz byte-exakt über Größen/Gewichte inkl. NaN/Clamp; Referenzen (200,100,50) Default→124, (1,0,0)→200, (2,1,1)→138, (0,0,0)→124; Grau bleibt 128; Alpha exakt; nie Identity; Mode 35/Label/Serde | `tests/effects_bw_median.rs` | grün |
| MedianBlur unabhängige Median-Referenz byte-exakt über Größen/Radien inkl. 0→1 und Clamp 1…5; Flat byte-exakt; 5×5-Einzelimpuls radius1–3 komplett schwarz; 3×1-Beispiel; Alpha exakt; nie Identity; Mode 36/Label/Serde; Dispatch ohne Input-Mutation | `tests/effects_bw_median.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Gewichte-/Radius-Sweep inkl. NaN/±Inf/Clamp, Alpha-Palette; **bit-exakt (0 LSB)**, Alpha byte-identisch; Referenzen (B&W 124/200/138/124, Grau 128), Median Flat/Impuls/3×1; alle 37 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **62/62 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=37`, Labels „Black & White"/„Median Blur", IDs 35/36, Serde `black_and_white`/`median_blur`, `from_mode_id(37)=None`, `is_identity()==false` | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, neutrale Werte? (beide nie Identity), Preview == CPU-Referenz | `cargo test -p vpaint-app` (`black_and_white_and_median_params`, `black_and_white_and_median_previews_match_cpu_reference`) | 2 App-Tests grün |

## Komprimierte History & Snapshot-Codec (task-246)

Der Verlauf komprimiert Einträge jetzt **vor** einer Eviction: Deflate Level 1
über einen binären Snapshot-Codec (`SNAPSHOT_CODEC_VERSION = 1`). Erst wenn
Kompression das Byte-Limit nicht einhalten kann, werden älteste Undo-Einträge
entfernt (min. 1 bleibt). `memory_usage()`/`snapshot_bytes()` zählen bei
komprimierten Einträgen die tatsächlichen Deflate-Bytes, `compressed_count()`
zählt beide Stacks; `undo`/`redo` dekomprimieren transparent, Labels/Counts
bleiben. Ohne Limit wird nichts komprimiert.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Codec-Roundtrip komplex (Gruppen/Kinder, Namen inkl. UTF-8/IDs, Visibility/Opacity/Blend, Surface-Bytes, DPI, Name, `active_path` inkl. Kind, Selection-Coverage) byte-genau; deterministische Kodierung; Encoded 1×1=105 B, 32×32=4197 B | `tests/history_compression.rs` | grün |
| Korrupte Daten: leer/Garbage/Truncation an vielen Präfixen/Trailing-Byte → `None` ohne Panik; Original weiterhin dekodierbar | `tests/history_compression.rs` | grün |
| Kompression vor Eviction: 32×32 plain 3×4378 B → mit 300-B-Limit deutlich reduziert, `compressed_count>=1`, `memory_usage<=Limit` bzw. `len==1`, neueste Labels; Undo/Redo dekomprimieren transparent und restaurieren die erwarteten Pixel | `tests/history_compression.rs` | grün |
| Grenzfälle: 1×1 komprimiert 83 B, winziges Limit → genau 1 Eintrag; Anheben/0 dekomprimiert nicht; ohne Limit `compressed_count()==0` und Usage = Summe der Schätzungen; UI-Text „N komprimiert“ + MiB-Anzeige konsistent | `tests/history_compression.rs` + `cargo test -p vpaint-app` | grün |
| 4 alte `history_memory`-Tests auf die neue Semantik umgestellt (Kompression statt reiner Byte-Eviction, Invarianten statt fester Längen) | `tests/history_memory.rs` | grün |

## Surface Blur & Red Eye Removal (task-251)

`EffectSpec::COUNT` ist jetzt **39** (Modes 37/38): **SurfaceBlur
`{ radius, threshold }`** (Radius 1…5, 0→1; Default 2/32) und **RedEyeRemoval
`{ amount }`** (Default 1). SurfaceBlur berechnet `luma255 = 255·luma` und
mittelt pro Pixel die RGB-Werte des `(2r+1)²`-Fensters (edge-repeat), deren
Luma sich höchstens um `threshold` vom Zentrum unterscheidet (Zentrum zählt
immer); nur RGB, Alpha byte-identisch. RedEye entfernt Rotstich-Pixel:
`redness = (R − max(G,B))/255`, bei `redness > 0.15`
`t = clamp((redness−0.15)/0.85)·amount`, `R' = round(R·(1−t) + ((G+B)/2)·t)`;
G/B/Alpha bleiben. SurfaceBlur ist nie Identity, RedEye ist es für
`amount <= 0` (NaN→1).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| SurfaceBlur unabhängige Luma-Fenster-Referenz byte-exakt über Größen/Radien/threshold; Impuls r1/th255→28, r2→10, threshold0 unverändert, 3×1-Grau th10→103/th9→110, Flat byte-exakt; Alpha exakt; nie Identity; Mode 37/Label/Serde | `tests/effects_surface_redeye.rs` | grün |
| RedEye unabhängige Redness-Referenz byte-exakt über Muster/Amounts inkl. NaN/Clamp; Referenzen 123/161/164/144/unverändert; G/B/Alpha exakt; Identity amount≤0; Mode 38/Label/Serde; Dispatch ohne Input-Mutation | `tests/effects_surface_redeye.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Radien/Thresholds/Amounts inkl. NaN/±Inf/Clamp, Alpha-Palette; **SurfaceBlur ≤1 LSB** (CPU-vorberechnete Luma-Plane, nach GPU-ULP-Fix), **RedEye 0 LSB**, Alpha exakt; Referenzwerte/Flat; alle 39 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **66/66 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=39`, Labels „Surface Blur"/„Red Eye Removal", IDs 37/38, Serde `surface_blur`/`red_eye_removal`, `from_mode_id(39)=None`, Identity-Regeln | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, SurfaceBlur nie neutral, RedEye amount 0 → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app` (2 Surface-Blur-/Red-Eye-Tests) | 2 App-Tests grün |

## Fragment Blur & Tile (task-256)

`EffectSpec::COUNT` ist jetzt **41** (Modes 39/40): **FragmentBlur
`{ fragments, distance, rotation_degrees }`** (Fragmente 2…50, 0→2; Distanz
0…100, NaN→8; Rotation 0…360, NaN→0) und **Tile `{ tile_size, intensity,
rotation_degrees }`** (Größe 2…200, **0→40**; Intensität −20…20, NaN→8;
Rotation −45…45, NaN→30). FragmentBlur mittelt das Original plus
`fragments` gedrehte, um `distance` versetzte Kopien (nearest+Bias+clamp,
**RGBA inkl. Alpha**); Tile verschiebt jeden Pixel per Pinta-Displacement
`dx=I·sin(...)`, `dy=I·sin(...)` mit `I=sign·intensity²/10` und `scale=PI/tile_size`
und schreibt das **gesampelte RGBA**. Identities: FragmentBlur `distance<=0`,
Tile `intensity==0` (NaN→8 ist keine Identity).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| FragmentBlur unabhängige Offset-Referenz byte-exakt über Größen/Fragmente/Distanzen/Rotationen inkl. NaN/Inf/Clamp; Referenzen f2→85, f4→51; distance0 Identity; Flat byte-exakt; Alpha-Mittelung/Determinismus; Mode 39/Label/Serde | `tests/effects_fragment_tile.rs` | grün |
| Tile unabhängige Pinta-Displacement-Referenz byte-exakt über Größen/Sizes/Intensitäten/Rotationen inkl. NaN/Inf/Clamp; 0≡40, 1000≡200, NaN→8/30, intensity0 Identity; Flat byte-exakt; Alpha gesampelt; Mode 40/Label/Serde; Dispatch ohne Input-Mutation | `tests/effects_fragment_tile.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Fragment-/Size-/Intensity-/Rotation-Sweep inkl. NaN/±Inf/Clamp, Alpha-Palette; **FragmentBlur ≤1 LSB**, **Tile 0 LSB**, Alpha ≤2 (Mittelung/Sampling); Referenzwerte/Identities/Clamps, Determinismus; alle 41 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **68/68 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=41`, Labels „Fragment Blur"/„Tile", IDs 39/40, Serde `fragment_blur`/`tile`, `from_mode_id(41)=None`, Identity-Regeln | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, FragmentBlur/Tile neutral (distance/intensity 0) → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app` (`fragment_and_tile_params_clamp_and_noop`, `fragment_and_tile_previews_match_cpu_reference`) | 2 App-Tests grün |

## Color Balance & Highlights/Shadows (task-261)

`EffectSpec::COUNT` ist jetzt **43** (Modes 41/42). **ColorBalance
`{ cyan_red, magenta_green, yellow_blue }`**: Komponenten clampen auf −1…1
(NaN→0), normalisierte Kanäle `r' = clamp(r + 0.2·cr)` (analog g/b); Alpha
byte-identisch. **HighlightsShadows `{ highlights, shadows }`**: Rec.601-Luma,
`delta = shadows·0.5·(1−luma)² − highlights·0.5·luma²`, `c' = clamp(c+delta)`
für RGB; Alpha byte-identisch. Identities: alle Komponenten 0 (die Effekte
behandeln NaN intern als 0 und sind dann byte-exakte No-ops; der
parameter-level `is_identity`-Check vergleicht exakte 0.0).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| ColorBalance unabhängige Kanal-Referenz byte-exakt über Muster/Komponenten inkl. NaN/Inf/Clamp; Schwarz+1→51, Grau128 ±1→179/77, Weiß+1 unverändert; Alpha exakt; Identity alle 0; Mode 41/Label/Serde | `tests/effects_color_balance_tone.rs` | grün |
| HighlightsShadows unabhängige Rec.601-Referenz byte-exakt über Muster/Komponenten inkl. NaN/Inf/Clamp; Schwarz shadows1→128/highlights1→0, Weiß highlights1→128/shadows1→255, Grau128 shadows1→160/highlights1→96; Rampe; Alpha exakt; Identity 0/0; Mode 42/Label/Serde | `tests/effects_color_balance_tone.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Komponenten-Sweep inkl. NaN/±Inf/Clamp, Alpha-Palette; **je ≤1 LSB**, Alpha exakt; Referenzwerte/Identities (inkl. NaN-No-op), Determinismus; alle 43 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **69/69 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=43`, Labels „Color Balance"/„Highlights & Shadows", IDs 41/42, Serde `color_balance`/`highlights_shadows`, `from_mode_id(43)=None`, Identity-Regeln | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, neutrale Werte (0) → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app` (`color_balance_and_highlights_shadows_params`, `color_balance_and_highlights_shadows_previews_match_cpu_reference`) | 2 App-Tests grün |

## Native Plugin-ABI v1 (task-265)

Der Editor lädt native Effekt-Plugins (`.so`) aus
`$XDG_DATA_HOME/vpaint/plugins` (Fallback `~/.local/share/vpaint/plugins`) über
den in der Bin-Crate `vpaint-app` implementierten Host (ABI v1,
`vpaint_plugin_entry`, Deskriptor-Validierung, Parameter-Sanitizing,
in-process `apply`). Die QA-Suite kann den bin-only Host nicht importieren und
prüft dieselbe Schnittstelle von außen: Sie baut das Sample-Plugin, lädt es mit
`libloading`, validiert den Deskriptor, führt Sepia auf RGBA8 aus (inkl.
In-Place) und kompiliert feindliche `rustc`-Fixtures für ABI-/Symbol-/Lade-/
`apply`-Fehler. Die headless Menü-/Host-Unit-Tests der App werden als
Integrationsschritt mit ausgeführt.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Sample-Plugin baut (`build-sepia-plugin`) und lädt; Deskriptor ABI 1, „Sepia Sample"/„Sepia", 1 Param „Amount" 0…1 Default 1 Step 0.05, `apply` gesetzt | `tests/plugin_abi.rs` + `scripts/test-all.sh` | grün |
| Sepia-Matrix byte-genau ((200,100,50)@1→(165,147,114)), Amount 0/0.5/NaN/Clamp, Alpha-Erhalt, In-Place identisch, fehlende Parameter = Volleffekt; Host-Sanitizing (Clamp/non-finite→Default) gespiegelt | `tests/plugin_abi.rs` | grün |
| Fehlerfälle: falsche ABI (99) abgelehnt, fehlendes `vpaint_plugin_entry`, Garbage/trunkierte `.so` laden nicht, gültiger Deskriptor mit `APPLY_INVALID`, Null-Pointer/0-Größe/zu viele Parameter → `APPLY_INVALID` (kein Panic) | `tests/plugin_abi.rs` | grün |
| Headless UI-Menü/Host: `cargo test -p vpaint-app plugin` → 7 Tests (Deskriptor-Validierung, Host-Menü/Dir-Helper, RGBA-Apply/Fehlercodes) | Workspace-Lauf | grün |

## History-Navigation (task-268)

Das Verlauf-Panel führt Klicks auf ältere Einträge als **Mehrfach-Undo/Redo**
aus: Eintrag `i` (neueste zuerst) entspricht `i+1` Schritten, jeder Schritt
restauriert seinen Snapshot (Labels wandern mit), und der Status nennt das Label
des zuletzt ausgeführten Schritts. Ein Klick erzeugt **keinen neuen
Verlaufseintrag** (Undo+Redo-Anzahl bleibt konstant), `0` Schritte bzw. ein
leerer Verlauf sind No-ops, und über komprimierten Einträgen funktioniert die
Navigation transparent. Der Klick-Handler lebt in der Bin-Crate `vpaint-app`;
die QA spiegelt die dokumentierte Logik headless auf `History` und führt die
App-`jump_history`-Tests als Integrationsschritt aus.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Klick-Mapping `i → i+1`; Multi-Step-Undo bis zum erwarteten Zustand, Labels/`undo_label`/`redo_label`, Undo+Redo-Anzahl konstant (kein neuer Eintrag) | `tests/history_navigation.rs` | grün |
| Multi-Step-Redo zurück zum geklickten Zustand; neuer `record` nach Jump löscht Redo; `steps=0`/leerer Verlauf/Overshoot = No-op mit korrektem `performed` | `tests/history_navigation.rs` | grün |
| Kompression: Jumps über komprimierte Einträge dekomprimieren transparent, Restore/Labels/Counts bleiben korrekt | `tests/history_navigation.rs` | grün |
| Headless UI: `cargo test -p vpaint-app jump_history` → 2 Tests (Mehrfach-Undo/Redo, No-op, Panel-Labels) | Workspace-Lauf | grün |

## Julia Fractal & Mandelbrot (task-273)

`EffectSpec::COUNT` ist jetzt **45** (Modes 43/44): **JuliaFractal
`{ zoom, angle_degrees, iterations }`** (Zoom 0,1…8, NaN→1; Winkel 0…360,
NaN→45; Iterationen 16…256, 0→64) und **Mandelbrot `{ zoom, center_x, center_y }`**
(Zoom 0,1…8; Center −2,5…2,5, NaN→−0,5/0). Mapping: Zentrum
`((w−1)/2,(h−1)/2)`, `scale = min(w,h)/2`; Julia startet bei
`z0=(p−centre)/scale/zoom` mit `c=0,7885·(cos θ, sin θ)`, Mandelbrot bei `z=0`
mit `c=center+(p−centre)/scale/zoom` (fest 128 Iterationen). Escape beim ersten
Schritt mit `|z|²>4` (`escape = step+1`), sonst `iterations`; Grau =
`escape/iterations`, RGB = grau, **Alpha aus Quellpixel**. Nie Identity.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Mapping-/Iterationsreferenz über Größen/Zooms/Angles/Iterationen/Center inkl. NaN/Inf/Clamp; Mandelbrot-1×1-Referenzen 255/2/4/10; Julia-Zentrum zoom-unabhängig; Alpha exakt; nie Identity; Mode 43/44/Label/Serde; Dispatch ohne Input-Mutation | `tests/effects_fractals.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Zoom-/Winkel-/Iterations-/Center-Sweep inkl. NaN/±Inf/Clamp, Alpha-Palette; **FMA-Caveat**: Standard-Sweep bit-exakt (0 LSB), an der exakten `|z|²=4`-Grenze kann ein Escape-Schritt (≤2 Graustufen) kippen (QA-Fund: Mandelbrot Center −2, Zoom 0,5, 5×5 Pixel 3 → GPU 4 vs CPU 2; CPU-Referenz nutzt die RADV/ACO-FMA-Kontraktion, andere Backends müssten neu verifiziert werden); Alpha exakt; Grau-Check, Determinismus; alle 45 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **71/71 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=45`, Labels „Julia Fractal"/„Mandelbrot", IDs 43/44, Serde `julia_fractal`/`mandelbrot`, `from_mode_id(45)=None`, `is_identity()==false` | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, Preview == CPU-Referenz, neutral? (Fraktale nie Identity) | `cargo test -p vpaint-app` (`julia_and_mandelbrot_params`, `julia_and_mandelbrot_previews_match_cpu_reference`) | 2 App-Tests grün |

## Auswahl-Kontur & Datei-Browser (task-276)

Die Auswahl-Kontur nutzt jetzt die reine Core-API
`Selection::boundary_segments(threshold)` (ausgewählt := `coverage > 0 &&
coverage >= threshold`): Für jedes ausgewählte Pixel wird eine Seite nur dann
emittiert, wenn der Nachbar fehlt oder nicht ausgewählt ist; Innenkanten fehlen,
jede Kante erscheint genau einmal, Koordinaten sind Pixel-Ecken `0..=w/h`,
Reihenfolge ist deterministisch (y, x; top/bottom/left/right). Die App mappt die
Segmente mit `SELECTION_OUTLINE_THRESHOLD = 128` auf Bildschirmkoordinaten. Der
Datei-Browser zeigt Ordner immer und Dateien nur mit Dialog-Endung, sortiert
Ordner zuerst, navigiert explizit über Verzeichnisse und meldet Lese-/Eingabe-
fehler als Text. Die Helfer liegen bin-only in `vpaint-app`; die QA spiegelt den
Vertrag auf echten Temp-Verzeichnissen und führt die App-Unit-Tests aus.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Boundary-API: Referenzkanten (Rechteck 10/Domino 6/Vollfläche 14/Einzelpixel 4/2×2 8/4×4 16), Threshold-Zeile (8/6/4/4), Coverage-1-Grenzen; threshold0 = nur `coverage>0`; leere/0-Größen leer; Innenkanten fehlen, Kanten eindeutig/Einheitskanten/deterministisch | `tests/selection_boundary.rs` | grün |
| Werkzeug-Konturen: Rechteck/Ellipse/Lasso/Magic-Wand gegen unabhängige Kantenzählung und Bounding-Box, Kantenvalidierung (ausgewählt/nicht), Threshold-Monotonie, UI-Mapping inkl. Schwelle 128 | `tests/selection_outline_shapes.rs` | grün |
| Datei-Browser: Filter/Sortierung/Defaults/Navigation/Zielpfade/Fehlerfälle, keine Pfadtrenner in Einträgen, absolute Pfade dokumentiert; App-`browser`+`selection_outline`-Tests grün | `tests/file_browser_contract.rs` + `cargo test -p vpaint-app browser|selection_outline` | grün |
| Headless UI: `cargo test -p vpaint-app selection_outline` (1 Test) und `cargo test -p vpaint-app browser` (2 Tests) | Workspace-Lauf | grün |

## Pencil & Freeform Shape (task-280)

`Tool::COUNT` ist jetzt **18**; additiv am Ende von `Tool::ALL` stehen
**`Pencil`** (Label „Pencil", Shortcut `p`, `is_paint()`) und
**`FreeformShape`** (Label „Freeform Shape", Shortcut `k`, `is_shape()`), alle
bestehenden Indizes bleiben unverändert. Der Pencil zeichnet eine harte
1-Pixel-Bresenham-Linie (`paint_pencil_line`, Endpunkte inklusive, Offscreen
per Liang-Barsky geclippt, Selection-Coverage multipliziert die Alpha);
Freeform Shape füllt das `Selection::from_polygon`-Maskeninnere oder malt alle
Polygonkanten inkl. Schlusskante (`paint_polygon_shape`, `paint_line_shape_dirty`).
Beide liefern das Dirty-Rechteck der bemalten Pixel oder `None` (leere Surface,
transparente Farbe, voll maskiert, <3 Punkte/offscreen).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Pencil: Bresenham-Referenzen (horizontal/`(0,0)→(3,1)`/Diagonale/`from==to`), Richtungsunabhängigkeit, Dirty-Rects, Selection-Coverage (255/128→Alpha128), leere Maske/transparent/leer/offscreen, komplett außerhalb, `i32`-Extreme ohne Panic | `tests/pencil_freeform_shape.rs` | grün |
| Polygon: Fill-Pixelmenge == `Selection::from_polygon`, Innen/Außen-Pixel, α128-Fill, <3 Punkte/leere Surface/transparent/leere Maske → `None`, Dirty == BBox, Offscreen/extrem kein Panic; Stroke inkl. Schlusskante, Innen leer, Breite 3 > Breite 1, Breite 0/NaN≡1, Selection-Clip | `tests/pencil_freeform_shape.rs` | grün |
| Tool-Metadaten: `COUNT=18`, `ALL`-Reihenfolge/Indizes, Labels, Serde `pencil`/`freeform_shape`, Shortcuts `p`/`k` (case-insensitiv), `is_paint`/`is_shape`, eindeutige Labels/Shortcuts; stale `Tool::COUNT`-Erwartungen in 3 QA-Dateien und `is_shape`-Liste angepasst | `tests/pencil_freeform_shape.rs`, `clone_stamp_tool.rs`, `layer_transform.rs`, `recolor_tool.rs`, `shapes_tools.rs` | grün |
| UI: Punkt-/Parameterlogik headless über die App-Unit-Tests (4 neue Pencil-/Freeform-Tests) | `cargo test -p vpaint-app pencil|freeform` | grün |

## Paint.NET-Hotkeys & Selection::translate (task-283)

`Tool::COUNT` ist jetzt **21**; additiv am Ende von `ALL` stehen `Zoom` (`z`),
`Pan` (`h`) und `MoveSelection` (`m`). Die Tastatur folgt Paint.NET:
**B/E/F/G/P/L/R/K/T/Z/H** sind eindeutig (Clone Stamp jetzt `L`, Eyedropper
jetzt `K`), die Gruppen **S** (RectSelect→Lasso→Ellipse→MagicWand), **O**
(Line→Rectangle→Ellipse→FreeformShape) und **M** (Move→MoveSelection) teilen
ihren Key; `from_shortcut` liefert den ersten Gruppeneintrag,
`shortcut_cycle(backwards)` wandert mit Wrap (Shift rückwärts).
`Selection::translate(dx, dy)` verschiebt die Maske mit gleichen Dimensionen
(Ziel `(x,y)` ← Quelle `(x-dx, y-dy)`, außerhalb 0) — Basis für das
MoveSelection-Werkzeug (App-seitig mit genau einem Undo-Schritt).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Tool-Katalog `COUNT=21`, neue Tools/Serde/Klassifikation, eindeutige Tasten B/E/F/G/P/L/R/K/T/Z/H, ungültige/alten Tasten (I/U/V) ungebunden | `tests/paintnet_hotkeys.rs` | grün |
| Gruppen S/O/M: Array-Inhalte, geteilter Key, `from_shortcut`→erster, `shortcut_group`/`shortcut_group_for`, `shortcut_cycle` vorwärts/rückwärts inkl. Wrap, `None` für Unique-Tools | `tests/paintnet_hotkeys.rs` | grün |
| `Selection::translate`: alle Referenz-Rects, Identity, weite/extreme Offsets→leer, Dimensionen erhalten, `full(5,3).translate(1,0)`, Antialias-Coverage-Mapping `(x,y)←(x-dx,y-dy)`, 0-Größen, `i32`-Extreme ohne Panic | `tests/paintnet_hotkeys.rs` | grün |
| Stale Tool-Erwartungen (Counts/Shortcuts/`is_shape`) in 6 QA-Dateien angepasst (clone_stamp S→L, Pencil/Freeform K→O, Gruppen-Shortcut-Roundtrips) | `clone_stamp_tool.rs`, `layer_transform.rs`, `recolor_tool.rs`, `pencil_freeform_shape.rs`, `shapes_tools.rs`, `move_selected_contract.rs` | grün |
| UI: Paint.NET-Tasten/Gruppen-Zyklus, Zoom/Pan/MoveSelection, Menu-Shortcut-Mapping headless | `cargo test -p vpaint-app tool_shortcuts|paint_dotnet|move_selection` | 3 App-Tests grün |

## Live-Effektvorschau & restliche Hotkeys (task-286)

Effekt-Dialoge zeigen die Wirkung jetzt **live** auf dem Canvas: Updates laufen
über ein gecachtes Basis-Dokument und höchstens alle **50 ms**
(`LIVE_EFFECT_PREVIEW_INTERVAL`), identische Specs werden übersprungen und
jedes Update startet vom Basis-Dokument (nicht vom vorherigen Vorschau-Zustand).
Die History bleibt während der Vorschau unverändert; **Esc/Fenster schließen**
stellt das Basis-Dokument wieder her, **OK** übernimmt die Vorschau und erzeugt
genau einen Undo-Schritt. NoOp-Effekte, aktive Gruppen und die deaktivierte
Vorschau-Option ändern nichts. Zusätzlich sind die restlichen Hotkeys
abgedeckt: **Backspace** füllt die Auswahl mit der Primärfarbe, **Ctrl+Shift+B**
zoomt auf die Auswahl, Layer-Move/Delete-Tasten (Alt+PgUp/PgDn,
Strg+Shift+Entf) und Adjustment-Dialoge (Strg+L/B/U/G/M). Die Zustandsmaschine
und Keymap liegen bin-only in `vpaint-app`; QA spiegelt die Semantik auf
`Document`/`History` und führt die App-Unit-Tests aus.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Throttle 50 ms inkl. Fenster-Reset; Vorschau auf Kopie, History unverändert; identische Spec no-op; neuer Spec startet vom Basis-Doc | `tests/live_preview_hotkeys.rs` | grün |
| Cancel/Esc/Fenster-Close stellt Basis wieder her; Apply = genau 1 Label-Schritt, Undo→Basis; zweites Apply ohne Vorschau zeichnet nichts auf | `tests/live_preview_hotkeys.rs` | grün |
| NoOp/Gruppen/deaktivierte Vorschau ohne Doc-/History-Änderung | `tests/live_preview_hotkeys.rs` | grün |
| Backspace-Fill (Selection-Bounds/Primärfarbe, 1 Schritt, keine/leere Auswahl kein Schritt); Layer-Move/Delete je 1 Undo-Schritt mit Order-Restore | `tests/live_preview_hotkeys.rs` | grün |
| App-UI: `cargo test -p vpaint-app live_effect_preview|zoom_to_selection_and_remaining_hotkey_support|backspace_fill` → 3 Tests grün | Workspace-Lauf | grün |

## F5–F8 Panel-Toggles (task-289)

Vier UI-Panels sind per Funktionstaste umschaltbar: **F5** Werkzeugleiste,
**F6** Verlauf, **F7** Ebenen, **F8** Farben; **Ctrl+Shift+F5–F8** blendet das
jeweilige Panel sicher ein (Reset, idempotent). Standardmäßig sind alle vier
sichtbar; die Sichtbarkeit wird in den Settings persistiert (Serde-Roundtrip)
und ein Status nennt „<Panel>: sichtbar/ausgeblendet“. Der Zustandsautomat
(`PanelKind`, `toggle_panel`, `show_panel`) lebt bin-only in `vpaint-app`; QA
spiegelt den Vertrag headless (alle 16 Teilmengen, alle aus→alle an,
Status/Defaults, Settings-Roundtrip) und führt die App-Unit-Tests aus.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Mapping F5–F8 + Ctrl+Shift-Varianten eindeutig, Labels, Defaults aller Panels sichtbar (App- und Settings-Default gleich) | `tests/panel_toggles.rs` | grün |
| Toggle aus/an mit Status, Show idempotent, alle 16 Teilmengen erreichbar, „alle aus → alle an“ ohne Panik/Layout-Fehler | `tests/panel_toggles.rs` | grün |
| Settings-Roundtrip über alle 16 Kombinationen (Feldnamen, Extra-Felder ignoriert) | `tests/panel_toggles.rs` | grün |
| App-UI: `cargo test -p vpaint-app panel_toggles` und `roundtrip_save_load_preserves_values` → grün | Workspace-Lauf | 2 App-Tests grün |

## Lens & Dents (task-293)

`EffectSpec::COUNT` ist jetzt **47** (Modes 45/46): **Lens `{ amount }`**
(−1…1, NaN→0) und **Dents `{ scale, depth }`** (Scale 4…256, NaN→32; Depth
0…32, NaN→4). Lens berechnet `half_diag` (Zentrum→Ecke), `r = |v|/half_diag`,
`r_src = r/(1 + amount·(1−r))` und tastet `c + v·(r_src/r)` (nearest + `1e-4`
Bias + Clamp); Zentrum (`r=0`) und Ecken (`r=1`) bleiben fix, `amount == 0` ist
ein byte-exakter Clone. Dents verschiebt jeden Pixel um
`(depth·(noise_x−0.5), depth·(noise_y−0.5))` mit deterministischem
Clouds-fBm (`clouds_value(x,y,scale,0/1)`); `depth == 0` ist ein Clone. Beide
sampeln **RGBA inklusive Alpha** (Compose-Exception).

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Lens unabhängige Mapping-Referenz byte-exakt über Größen/Amounts inkl. NaN/Inf/Clamp; Flat unverändert, Zentrum+4 Ecken fix, +1≠−1, 1×1/leer Clone; Alpha-Sampling; Mode 45/Label/Serde/Identity | `tests/effects_lens_dents.rs` | grün |
| Dents unabhängige Clouds-Noise-Referenz byte-exakt über Größen/Scales/Depths inkl. NaN/Inf/Clamp; Flat/1×1/leer unverändert, depth0 Identity, depth/scale wirken, deterministisch; Alpha-Sampling; Mode 46/Label/Serde | `tests/effects_lens_dents.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Amount-/Scale-/Depth-Sweep inkl. NaN/±Inf/Clamp, Alpha-Palette; **bit-exakt (0 LSB)**, Alpha ≤2 (gesampelt); Referenzen/Identities/Determinismus; alle 47 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **72/72 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| Metadaten: `COUNT=47`, Labels „Lens"/„Dents", IDs 45/46, Serde `lens`/`dents`, `from_mode_id(47)=None`, Identity-Regeln (NaN-depth keine Identity) | `tests/effects_cpu.rs` | grün |
| UI: Parameter-Clamps, neutrale Werte (0) → kein History-Schritt, Preview == CPU-Referenz | `cargo test -p vpaint-app lens|dents` | 2 App-Tests grün |

## Multi-Dokument-Tabs (task-295)

Der Editor hält mehrere Dokumente als Tabs; jeder Tab besitzt eine eigene
`DocumentSession` (Dokument, History, Pfad, Dirty-Marker, Zoom/Offset,
`fit_pending`, Name). `stash_active_session` schreibt die aktiven Felder zurück
und setzt `fit_pending`, `load_active_session` stellt sie inkl. History und
`gpu_dirty` wieder her; `switch_session` stasht zuerst. Öffnen/Neu ersetzt eine
unbenutzte leere Session, sonst wird gestasht und ein Tab angehängt; der Name
kommt aus dem Datei-Stem (sonst `Unbenannt`), History startet frisch,
`dirty=false`. Schließen fragt bei ungespeicherten Änderungen nach (Prompt),
entfernt sonst und hält den aktiven Index gültig; der letzte Tab wird durch
einen frischen leeren ersetzt. `Ctrl+W` schließt den Tab, `Ctrl+Q` beendet;
`any_dirty` berücksichtigt alle Tabs. Zustandsverwaltung bin-only; QA spiegelt
den Vertrag auf `Document`/`History` und führt die App-Unit-Tests aus.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Stash/Load trennt Doc+History je Tab (Pixel/Labels/Dirty, `fit_pending`), Wechsel/Restore, gleicher/ungültiger Index no-op | `tests/multi_document_tabs.rs` | grün |
| Neu/Öffnen: unbenutzte leere Session ersetzt, sonst Append; Name aus Stem, frische History, `dirty=false`; `+`=1280×800 „Unbenannt“; Save-Name/Pfad/Dirty | `tests/multi_document_tabs.rs` | grün |
| Close: Dirty→Prompt, clean→entfernen/Index-Shift, letzter Tab→frischer leerer Tab, `any_dirty`, ungültiger Index no-op | `tests/multi_document_tabs.rs` | grün |
| App-UI: Session-Tests + Shortcut-Tabelle (Ctrl+W/Q) grün | `cargo test -p vpaint-app sessions_*|session_save|paint_dotnet` | 4 App-Tests grün |

## Drucken & PDF-Vorschau (task-297)

Der Druckdialog (Ctrl+P) bietet Seite (A4/Letter/Bildgröße), Rand und Kopien;
beim Drucken wird zuerst ein **temporäres PDF** erzeugt
(`unique_temp_pdf_path`, `vpaint_io::save_pdf`), dann über **`lp -n N <pdf>`**
an CUPS gesendet und die Temp-Datei aufgeräumt. Die „PDF-Vorschau“ öffnet
dieselbe Datei mit **`xdg-open <pdf>`**. Beide Befehle werden als **Programm +
getrennte Argumente** ausgeführt (kein Shell-String), sodass Pfade mit
Leerzeichen/Metazeichen literal bleiben; fehlende Binaries oder ein
fehlgeschlagenes `lp` werden als Status/Fehler gemeldet, nie als Panik.
Rand clampen 0…100 pt (NaN/±Inf→18), Kopien 1…99; Defaults A4/18 pt/1.
Helfer sind bin-only; QA spiegelt sie und prüft die PDF-Erzeugung headless.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Befehle: Programm+Argumente getrennt, Shell-Metazeichen/Leerzeichen als ein Argument, keine `-c`/Shell, Kopien-Clamp | `tests/printing.rs` | grün |
| Dialog-Defaults/Clamps (A4/18/1, Margin 0…100 NaN→18, Kopien 1…99), `pdf_options` (ImageSize→0, PDF-Rand 0…144 NaN→36), Seitengrößen | `tests/printing.rs` | grün |
| Temp-PDF-Pfad (Temp-Dir, PID/Prefix/.pdf, kollisionsfrei) und **headless PDF-Erzeugung** für A4/Letter/ImageSize (`%PDF-`, non-empty); Fehler bei fehlendem Zielordner | `tests/printing.rs` | grün |
| Fehlende `lp`/`xdg-open`-Binaries → `NotFound` ohne Panic; App-UI `print_dialog_defaults_commands_and_temp_paths`, `pdf_export_options_produce_valid_pdf`, Ctrl+P-Tabelle grün | `tests/printing.rs` + Workspace-Lauf | grün |

## Curve-Werkzeug (task-300)

`Tool::COUNT` ist jetzt **22**: **`CurveShape`** (Label „Curve", Serde
`curve_shape`, Shortcut **O**, `is_shape`) steht am Ende von `ALL`; die
**O-Gruppe** ist jetzt `[Line, Curve, Rectangle, Ellipse, Freeform]` (Cycle mit
Wrap, `from_shortcut('o')`→Line). `paint_curve_shape` zeichnet eine quadratische
Bézier-Kurve: Kontrollpunkt
`midpoint + normal·bend·|to−from|/2` (bend clamp −2…2, NaN→0), Segmentzahl
`ceil(|from−control| + |control−to|)` clamp **16…256**, Polyline-Punkte gerundet
und jedes Segment via `paint_line_shape_dirty` gepinselt. `bend == 0` (und
`from == to`) ist byte-exakt die Linienform; Auswahl/Strichbreite/Alpha gelten
wie bei den anderen Shapes.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Bézier-Referenz (Kontrollpunkt/Segmente/Polyline) **byte-exakt** über Endpunkte/Bends/NaN/Inf/Breiten; Dirty-Rects gleich; Segmentzahl immer 16…256 | `tests/curve_shape.rs` | grün |
| `bend 0`/NaN = `paint_line_shape` byte-exakt (Surface+Dirty), `from==to` Dot; Kontrollpunkt (5,5)/Mittelpunkt (5,3); Bogen start/end/(10,12) bemalt, Chorde leer; **bend−1 Spiegelbild** | `tests/curve_shape.rs` | grün |
| Selection-Clip x<10, breiterer Strich mehr Pixel, leere Surface/transparent/leere Maske→`None`, Extremkoordinaten panikfrei, Sanitizer/Breite | `tests/curve_shape.rs` | grün |
| Tool-Metadaten: `COUNT=22`, `ALL[21]=CurveShape`, Label/Serde/Shortcut O/`is_shape`, 5er-O-Gruppe inkl. Cycle/Backwards/from_shortcut; stale Counts/Gruppen in 6 QA-Dateien angepasst | `tests/curve_shape.rs`, `paintnet_hotkeys.rs`, `shapes_tools.rs`, `pencil_freeform_shape.rs`, `recolor_tool.rs`, `clone_stamp_tool.rs`, `layer_transform.rs` | grün |
| UI: Bend-Parameter/History headless über die 2 neuen App-Curve-Tests | `cargo test -p vpaint-app curve` | 2 App-Tests grün |

## Acquire (task-302)

„Acquire“ übernimmt Bilder aus Screenshots oder der System-Zwischenablage als
neues Dokument. Der Screenshot-Resolver probiert **spectacle → gnome-screenshot
→ grim → scrot** in dieser Reihenfolge, jeweils mit **getrennten Argumenten**
(kein Shell-String), erzeugt ein eindeutiges Temp-PNG
(`vpaint-screenshot-<pid>-<nanos>.png`), lädt es über `vpaint_io` und entfernt
es wieder. `rgba_to_surface` validiert Länge/Größe (0 oder falsche Länge →
`None`) und kopiert Straight-Alpha-RGBA8 byte-genau. Fehlende Tools, nicht-null
Exits und Clipboard-Fehler werden als `Err`-Text gemeldet, nie als Panik; die
Helfer sind bin-only, QA spiegelt sie und führt die App-Acquire-Tests aus.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Command-Liste/Resolver: Priorität spectacle→gnome-screenshot→grim→scrot, getrennte Argumente, Metazeichen-Pfad literal, `PATH`/absolute Erkennung, erstes verfügbares Tool, keine Tools→None | `tests/acquire.rs` | grün |
| `rgba_to_surface`: Straight-Alpha byte-genau, falsche Länge/0-Größen/`u32::MAX`→None ohne Panik | `tests/acquire.rs` | grün |
| Temp-PNG-Pfad (Temp-Dir/PID/Prefix/.png, kollisionsfrei) und Fehleraggregation fehlender/nicht-null-exitender Tools ohne Panik | `tests/acquire.rs` | grün |
| App-Acquire-Unit-Tests (5: Commands/Resolver/Temp-Pfad/RGBA/Clipboard-Fehler) grün | `cargo test -p vpaint-app acquire` | 5 App-Tests grün |

## 7 Gradiententypen (task-305)

`GradientKind::COUNT` ist jetzt **7** (Reihenfolge stabil): `Linear`,
`LinearReflected`, `Diamond`, `Radial`, `Conical`, `SpiralClockwise`,
`SpiralAnticlockwise`; Default bleibt `Linear`, alte Serde-Namen `linear`/
`radial` bleiben parsebar. Formeln mit `v=to−from`, `len=|v|`, `d=p−from`
(jeweils clamp 0…1): Linear `dot(d,v)/len²`; LinearReflected
`|dot(d,v)|/len²` (symmetrisch um **from**); Diamond `(|dx|+|dy|)/len`;
Radial `|d|/len`; Conical `(atan2(dy,dx) − atan2(vy,vx)).rem_euclid(2π)/2π`;
SpiralCW `(conical + radial).rem_euclid(1)`, SpiralCCW
`(conical − radial).rem_euclid(1)`. `from==to` füllt mit der Startfarbe,
Selection-Coverage skaliert die Quell-Alpha.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Referenz für **alle 7** Typen byte-exakt über Größen/Richtungen/Farben inkl. Alpha; alle 7 Bilder paarweise verschieden | `tests/gradient_tool.rs` | grün |
| **t-Referenzzeilen** (Linear 0.5/0/1, Reflected ±2→0.5, Diamond (1,1)→0.5, Radial (3,4)→1, Conical 0.25/0.5/0.75/0, Spiralen .75/.5/0, (2,2) CW≈.8321/CCW≈.4179 ±2), from-Pixel Startfarbe, Opaque→Alpha255 | `tests/gradient_tool.rs` | grün |
| from==to→Startfarbe für alle Typen, Selection-Coverage→Alpha128, LinearReflected-Symmetrie um from, Conical-Rotation ändert Bild, 0-Größen panikfrei | `tests/gradient_tool.rs` | grün |
| Metadaten: COUNT=7, ALL-Reihenfolge, Labels, Serde (inkl. alter Namen), Default Linear, Optionen-Roundtrip, Tool-Mapping/Shortcut G | `tests/gradient_tool.rs` | grün |
| UI: Typ-Auswahl/Labels/Roundtrip headless über den neuen App-Gradiententyp-Test | `cargo test -p vpaint-app gradient` | grün |

## Bevel (task-309)

`EffectSpec::COUNT` ist jetzt **48** (Mode 47): **Bevel `{ angle_degrees,
strength }`** (Winkel 0…360, NaN→45; Stärke 0…2, NaN→0,5). Der Alpha-Sobel
(8-Nachbar-Kernel, edge-repeat, Alpha 0…1) wird mit `L=(cos θ, sin θ)`
beleuchtet: `lit = −(gx·Lx + gy·Ly)/4`, `delta = strength·lit·255`,
`RGB' = clamp(RGB + delta)`; **Alpha bleibt byte-identisch**. `strength == 0`
ist ein byte-exakter Clone; NaN-strength (→0,5) ist keine Identity.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige Alpha-Sobel-/Licht-Referenz **byte-exakt** über Größen/Winkel/Stärken inkl. NaN/Inf/Clamp; Alpha exakt | `tests/effects_bevel.rs` | grün |
| Silhouetten-Rows 6×4: angle0 x2/x3 weiß, angle180 →0, angle90 unverändert, Ränder unverändert; umgekehrter Sprung→0; schwacher Sprung 255↔128 strength1→127/2→254 | `tests/effects_bevel.rs` | grün |
| Flat/volle Alpha/1×1/0-Größen unverändert, strength0 Identity, NaN-strength keine Identity, Mode 47/Label/Serde, Dispatch/Determinismus | `tests/effects_bevel.rs` | grün |
| GPU-vs-CPU (headless Vulkan): Padding-Größen, Winkel-/Strength-Sweep inkl. NaN/±Inf/Clamp, Alpha-Palette; **≤1 LSB (gemessen 1)**, Alpha exakt; Silhouette/Flat/Identity, Determinismus; alle 48 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **74/74 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI: 2 Bevel-Parameter-/Preview-Tests (Winkel/Strength, Alpha unverändert) | `cargo test -p vpaint-app bevel` | grün |

## Single-Instance & Crash-Log (task-311)

Beim Start bindet die erste Instanz einen Unix-Socket
`$XDG_RUNTIME_DIR/vpaint.sock` (Fallback `/tmp/vpaint-<uid>.sock`, sonst PID)
mit Rechten **0600**; weitere Instanzen senden ihre Dateipfade **NUL-getrennt**
an den Listener und beenden sich (`Secondary`), damit die erste sie in Tabs
öffnet. Ist der Socket **stale** (niemand nimmt Verbindungen an), wird er
entfernt und neu gebunden; ist kein Socket möglich, läuft die App ohne
Weiterleitung weiter (`Unavailable`) – ohne Panik. Ein Panic-Hook schreibt
`$XDG_STATE_HOME/vpaint/crash-<unix_ts>.log` (Fallback
`~/.local/state/vpaint`), verkettet den vorherigen Hook und ignoriert
Schreibfehler.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Socket-Pfade (Runtime/UID/PID-Fallback) und NUL-Message-Roundtrip inkl. Leerzeichen/UTF-8/leerer Teile | `tests/single_instance_crash.rs` | grün |
| Echte Temp-Socket: bind, **0600**, Listener-Thread, Primary→Secondary Arg-Handoff; stale Socket erkannt/entfernt/neu gebunden | `tests/single_instance_crash.rs` | grün |
| Unmöglicher Socket-Pfad → `Unavailable` ohne Panik; Crash-Pfad/Inhalt (Message/Location/Backtrace/Time, `<unbekannt>`), Verzeichnisanlage, unschreibbarer Pfad → `Err` | `tests/single_instance_crash.rs` | grün |
| App-UI/Unit: Instance-/Crash-Modultests (9, inkl. Hook-/Fehlerpfade) grün | `cargo test -p vpaint-app instance|crash` | 9 App-Tests grün |

## Thumbnailer (task-313)

`vpaint --thumbnail <in> <out.png> <size>` rendert ohne GUI/Single-Instance ein
Vorschaubild: Eingabe kann PNG (bzw. alle unterstützten Bildformate),
`.vpaint`-Projekt oder `.pdn` sein; das Composite wird bilinear auf eine
maximale Kantenlänge `size` (16…1024) mit erhaltenem Seitenverhältnis skaliert
und als PNG (Alpha bleibt) geschrieben. Usage-Fehler enden mit Exit-Code **2**,
Lade-/Schreibfehler mit **1**, Erfolg mit **0**. Das Manifest
`packaging/vpaint.thumbnailer` (`[Thumbnailer Entry]`,
`Exec=vpaint --thumbnail %i %o %s`, MimeTypes für Bild-/VPaint-/PDN-Formate)
wird nach `$PREFIX/share/thumbnailers` installiert (`0644`) und beim
Deinstallieren entfernt.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Echte PNG/VPaint/PDN-Fixtures → PNG (Header), Aspect 32→32×16, Composite-Alpha 255/0, Input unverändert, Exit 0 | `tests/thumbnailer_cli.rs` | grün |
| Größen 16/64/1024 → korrekte Dimensionen; Exit **2** für fehlende/ungültige/15/1025/zusätzliche Args/`-1`/unbekannte Option; Exit **1** für fehlende/kaputte Eingabe und Nicht-PNG-Ausgabe | `tests/thumbnailer_cli.rs` | grün |
| Manifest: Section/TryExec/Exec-Platzhalter, 14 MimeTypes, keine Shell; Install nach `$PREFIX/share/thumbnailers` (0644), Uninstall entfernt; `--help` listet den Modus | `tests/thumbnailer_cli.rs` | grün |
| App-UI/Unit: Thumbnail-Dimensions/Alpha/Projekt+PDN/CLI-Parser-Tests (5) grün | `cargo test -p vpaint-app thumbnail` | 5 App-Tests grün |

## Portable-Modus (task-315)

Mit `--portable` (oder `VPAINT_PORTABLE=1`) liegen alle veränderlichen Daten
neben der ausführbaren Datei: Settings `vpaint-settings.json`, `plugins/` und
`crashes/`; die XDG-/HOME-Verzeichnisse bleiben unberührt. Die Env-Variable
aktiviert bei `1`/`true`/`yes` (nicht `0`/`false`/leer), das CLI-Flag hat
Vorrang. `--portable` lässt sich mit Dateipfaden, `--help`/`-V` und dem
GUI-losen `--thumbnail` kombinieren; der Fallback bei relativem Exe-Namen ist
das aktuelle Verzeichnis. Fehler in den Portable-Pfaden sind nie fatal.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Portable-Pfade (Settings/Plugins/Crashes) neben Exe, Fallback `.`, Env-Werte/CLI-Vorrang | `tests/portable_mode.rs` | grün |
| XDG/HOME bleiben unberührt: Portable überschreibt Settings/Plugins/Crashes, Standardpfade ohne Portable unverändert | `tests/portable_mode.rs` | grün |
| CLI: `--portable` mit `--help`/`-V`/Dateipfaden, `VPAINT_PORTABLE=1`+Help ohne Dateierzeugung, GUI-loses `--thumbnail` (Exit 0, Größe), Usage-Fehler 2 | `tests/portable_mode.rs` | grün |
| App-Unit: Portable-Pfade/Env/Settings/Plugins/Crash-Verzeichnis (6) grün | `cargo test -p vpaint-app portable` | 6 App-Tests grün |

## Text-Schriftfamilien (task-317)

Das Text-Werkzeug kann neben dem eingebetteten **DejaVu Sans** alle
Systemschriftfamilien nutzen. `system_families()` sammelt die Familien aus der
`fontdb`-Datenbank, trimmt/verwirft leere Namen, dedupliziert und sortiert und
enthält immer „DejaVu Sans". `font_for_family(family, style)` liefert für leere
oder (case-insensitive) DejaVu-Namen den eingebetteten Schnitt, fragt sonst
den gewünschten Stil (Regular/Bold/Italic/BoldItalic) ab, fällt bei
unbekannten Familien auf DejaVu zurück und cached geladene Fonts pro
Familie/Stil. `TextParams.family` wird getrimmt (leer → DejaVu) und
persistiert; Layout/Render/Selection/Alpha gelten unverändert.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Familienliste: trim/dedupe/sort inkl. DejaVu, leer→raus, deterministisch/idempotent; DejaVu-Assets (4 Schnitte + Lizenz) vorhanden | `tests/text_families.rs` | grün |
| Fallback/Stil-Query: leer/DejaVu (case-insensitiv)→eingebettet, unbekannt→DejaVu für alle 4 Stile, bekannte Systemfamilie; Cache-Wiederverwendung (spätere Änderung invalidiert nicht) | `tests/text_families.rs` | grün |
| UI: `TextParams.family` Default „DejaVu Sans", Whitespace→Default, Trim, Case bleibt erhalten | `tests/text_families.rs` | grün |
| App-Text-Unit-Tests: Layout/Render/Metrik/Alpha/Selection, DejaVu+Systemfamilie-Fallback (21 Text-/Familien-Tests) grün | `cargo test -p vpaint-app text` | grün |

## AppImage-Packaging (task-319)

`scripts/build-appimage.sh` baut eine AppImage-Distribution: Release-Binary
(`cargo build --release -p vpaint-app`), AppDir unter `build/AppDir` mit
`usr/bin/vpaint`, Icon, Desktop-Eintrag, Thumbnailer und **executable AppRun**,
Bibliotheksbündelung via lokalem `linuxdeploy` und Paketierung mit
`appimagetool --no-appstream` nach `dist/VulkanPaint-<ARCH>.AppImage`. Es werden
**keine Werkzeuge heruntergeladen**; fehlende/nicht-ausführbare Tools brechen
mit Exit 1 und klarer Meldung ab, `--help` mit Exit 0, unbekannte Argumente mit
Exit 2. AppRun setzt `PATH`/`LD_LIBRARY_PATH` auf das AppDir und reicht alle
Argumente literal an `vpaint` weiter.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Desktop-Einträge identisch/konsistent (Exec/TryExec/Icon/Terminal/Categories/13 MimeTypes), MIME-XML-Typen+Globs, Icon; optionale `desktop-file-validate`/`xmllint` | `tests/appimage_packaging.rs` | grün |
| AppRun executable/`sh -n`, fake AppDir: Argumente (Leerzeichen/`--portable`/`--thumbnail`) literal, `PATH`/`LD_LIBRARY_PATH` korrekt prepended | `tests/appimage_packaging.rs` | grün |
| Build-Skript: `bash -n`, `--help` Exit 0 (Env/No-Download), unbekanntes Arg Exit 2, fehlendes/nicht-ausführbares linuxdeploy bzw. fehlendes appimagetool → Exit 1 + „kein Auto-Download“ | `tests/appimage_packaging.rs` | grün |
| Keine Download-/Shell-Injection-Kommandos (`curl`/`wget`/`git clone`/`apt`/`eval`/`sh -c`), Pfade `DIST`/`APPDIR`/`ARCH`, `VulkanPaint-$ARCH.AppImage`, `--no-appstream`, installierte AppDir-Dateien | `tests/appimage_packaging.rs` | grün |

## Polar Inversion & Soften (task-323)

`EffectSpec::COUNT` ist jetzt **50**: **PolarInversion `{ amount }`** (Mode 48,
Amount −4…4, NaN→0) und **Soften `{ amount }`** (Mode 49, Amount 0…1, NaN→0).
PolarInversion invertiert radial um die Bildmitte:
`radius2 = cx²+cy²`, `d = p−centre`,
`inverted = radius2/max(|d|², 1e−6)`, `factor = 1+(inverted−1)·amount`,
Sample `centre + d·factor` (Nearest+Bias+Clamp) – das **RGBA inkl. Alpha** wird
gesampelt; Zentrum und Ecken sind Fixpunkte. Soften ist ein Gauß-Blur mit
Radius `amount·8` über den bestehenden Kernel (edge-repeat); **Alpha bleibt
byte-identisch**. Beide sind nur bei `amount == 0` (NaN→0) Identitäten.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige radiale Inversions-Referenz **byte-exakt** (Größen/Amounts ±4 inkl. NaN/Inf/100); Flat, Zentrum/Ecken fix, 1×1/leer Clone, +1≠−1, Clamps, Radialsymmetrie, **Alpha gesampelt** | `tests/effects_polar_soften.rs` | grün |
| Soften: `amount·8` == `gaussian_blur` (1/0.5/0.25/0.125/0.0625), 0.05 No-op, Flat/1×1/leer, 100≡1/NaN≡0, Alpha byte-identisch | `tests/effects_polar_soften.rs` | grün |
| Sanitizer/Konstanten, Mode 48/49, Labels/Serde/Identity (NaN identity), COUNT=50, Dispatch/Determinismus | `tests/effects_polar_soften.rs` | grün |
| GPU-vs-CPU: Polar **0 LSB** (Alpha gesampelt, Toleranz 2), Soften **≤1 LSB**, Alpha exakt, Soften == GPU-GaussianBlur byte-gleich / CPU-Ref ≤2 LSB; Größen inkl. Padding, Identity/Clamps, Determinismus; alle 50 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **76/76 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI: 2 Polar-/Soften-Parameter-/Preview-Tests (Amount/Alpha) | `cargo test -p vpaint-app polar` | grün |

## Flatpak & AppStream (task-325)

`packaging/flatpak/org.vpaint.VulkanPaint.json` baut das Flatpak mit
Runtime/Sdk `org.freedesktop.Platform`/`Sdk` **24.08**, der
`org.freedesktop.Sdk.Extension.rust-stable` (`append-path`, `CARGO_HOME`,
`RUST_BACKTRACE`), Command `vpaint` und Finish-Args für IPC, X11/Wayland, DRI,
Home/`/run/media`, das Portal und `WGPU_BACKEND=vulkan`. Der `simple`-Modul baut
`cargo build --release -p vpaint-app` und installiert Binary (0755), Desktop,
Icon, MIME-XML, Thumbnailer und Metainfo nach `/app`; Source ist das lokale
Repo-Root. Die AppStream-Metainfo nutzt dieselbe App-ID, als Launchable die
Flatpak-Desktop-Datei, Kategorien Graphics/2DGraphics, 13 Mediatypes und einen
0.1.0-Release. `scripts/build-flatpak.sh` baut ein Repo in `dist/flatpak`
(`--repo`/`--state-dir`/`--share=network`), prüft lokale Tools/Runtimes und
lädt **nichts** herunter.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Manifest: app-id/Runtime/Sdk/Command/Rust-Extension/Env/finish-args; Build-Commands + Install-Ziele/Rechte; lokale Repo-Source; referenzierte Dateien | `tests/flatpak_appstream.rs` | grün |
| Metainfo: ID/Name/Summary de/Lizenzen/Developer/Launchable/Binary/13 Mediatypes/Kategorien/OARS/Release 0.1.0; Desktop Exec/TryExec/Icon/StartupWMClass/MimeType + App-ID-Konsistenz; optionale Validatoren | `tests/flatpak_appstream.rs` | grün |
| Build-Skript: `bash -n`, `--help` exit0 (Env/No-Download), unbekanntes Arg exit2; fehlende `flatpak-builder`/`flatpak`/Runtime/SDK/Rust-Extension → exit1 mit klarer Meldung | `tests/flatpak_appstream.rs` | grün |
| No-Download: keine `curl`/`wget`/`git clone`/`apt`/`cargo install`/`remote-add`, Manifest nur `dir`-Source; `DIST`/`MANIFEST`/Repo/State-Pfade, Installation nur als Echo-Hinweis | `tests/flatpak_appstream.rs` | grün |

## Tab-Navigation & Save All (task-327)

`select_next_tab`/`select_previous_tab` wechseln zyklisch (letzter→erster bzw.
erster→letzter); bei nur einem Tab passiert nichts. `select_tab_number(n)`
wählt mit Ctrl+1…8 den 1-basierten Tab (auf den letzten geklemmt) und mit
Ctrl+9+ immer den letzten Tab; `0` wird ignoriert. **Save All**
(Ctrl+Alt+S) speichert alle Tabs, die einen Pfad haben **und** dirty sind:
unbenannte Tabs werden übersprungen und gezählt, Schreibfehler gesammelt (der
Vorgang bricht nicht ab, der Tab bleibt dirty), gespeicherte Tabs werden clean
und nach dem Datei-Stem benannt. Der aktive Tab bleibt unverändert, es entsteht
**kein History-Eintrag**; Status/Fehler fassen `gespeichert/übersprungen/Fehler`
zusammen.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| next/prev Wrap für 1…8 Tabs (letzter→erster, erster→letzter, Rundlauf), Single-Tab No-op | `tests/tab_navigation_save_all.rs` | grün |
| Ctrl+1..8 1-basiert + Clamp, Ctrl+9+ letzter, Ctrl+0 ignoriert, Grenzen 1/3/12 Tabs, gleicher Index No-op | `tests/tab_navigation_save_all.rs` | grün |
| Save All: nur Pfad+dirty (Reihenfolge, Stem-Rename, clean), unbenannt übersprungen+gezählt, Fehler gesammelt ohne Abbruch, failed bleibt dirty, aktiv unverändert, **keine History**, alles-clean 0/0/0 | `tests/tab_navigation_save_all.rs` | grün |
| App-UI/Unit: reale Tab-Navigation, Save All, Shortcut-Tabelle (2+ Tests) grün | `cargo test -p vpaint-app tab|save_all` | grün |

## Auswahl-Transformation (task-330)

`Selection::transformed(scale_x, scale_y, angle_degrees)` skaliert und rotiert
eine Auswahlmaske um das Zentrum `(w/2, h/2)` bei unveränderten Dimensionen.
Für jedes Zielpixel wird die Quelle über die inverse Abbildung
`p_src = R(−angle)·((p_dst−centre)/scale)+centre` bestimmt; gerundet wird auf
das nächste Pixel (`round`, halbe Werte von null weg), Quellen außerhalb der
Maske liefern 0, sonst wird die **Coverage exakt kopiert** (keine
Interpolation – weiche Kanten bleiben erhalten). `scale_x`/`scale_y` clampen
auf 0.05…20 (NaN→1), `angle_degrees` wird modulo 360 normalisiert (nicht-finite
→ 0); 0-Größen bleiben leere Masken gleicher Dimensionen. Zentrumspixel sind
Fixpunkte.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige inverse Mapping-Referenz byte-exakt über 1×1…13×6, Scales 0…1000/NaN/Inf und Winkel 0…450/NaN/Inf; nur Quell-Coverages (oder 0) | `tests/selection_transform.rs` | grün |
| Identity (0/±360/720, weiche Maske), 90≡450, −90≡270, NaN-Scale/Angle≡1/0; Dimensionen invariant, 0-Größen leer | `tests/selection_transform.rs` | grün |
| Einzelpixel: scale2→(1,1)(2,1)(1,2)(2,2), 0.5→nur (2,2), (2,1)→1×2, **Zentrum fix**, 1×1-Rotation→0; Weichpixel 90°/180°, zwei 90°==180°; Vollmaske scale2/0.5 (Ecken 0) | `tests/selection_transform.rs` | grün |
| UI: 2 Auswahl-Transformations-Dialog-/History-Tests (Defaults/Clamps/Identity, No-Op-History) grün | `cargo test -p vpaint-app selection_transform` | 2 App-Tests grün |

## Hell/Dunkel-Theme (task-332)

Die Oberfläche hat ein Hell-/Dunkel-Theme (`Theme::Dark` Default,
`Theme::Light`), wählbar über ein ComboBox in den Einstellungen; die Auswahl
landet in den persistierten Settings und wird beim Start übernommen. Das
Umschalten ändert nur die egui-Visuals (`Visuals::dark()`/`light()`) – weder
Dokument noch Undo-History oder Dirty-Status werden berührt. Labels sind
„Dunkel"/„Hell"; die Serde-Namen sind `dark`/`light`.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Default Dark, `Theme::ALL`-Reihenfolge/Labels, Serde-Roundtrip `dark`/`light`, unbekannter Wert abgelehnt | `tests/theme_setting.rs` | grün |
| Settings: Dark-Default, **Light-Roundtrip**, fehlendes `theme`→Dark, unbekannte Felder toleriert | `tests/theme_setting.rs` | grün |
| UI: ComboBox `vpaint_theme` mit `Theme::ALL`/`selectable_value`/`label()`, `apply_theme`→Dark/Light-Visuals; App-Tests für Umschalten ohne Doc/History und Light aus geladenen Settings | `tests/theme_setting.rs` + `cargo test -p vpaint-app theme` | grün |

## Reduce Noise (task-336)

`EffectSpec::COUNT` ist jetzt **51** (Mode 50): **ReduceNoise
`{ radius: u32, strength: f32 }`** (Radius 1…5, 0→1; Stärke 0…1, NaN→0,5).
Für jedes Pixel wird das `(2r+1)²`-Fenster (edge-repeat) luma-gewichtet
gemittelt: Zentrum w=1, Nachbar
`w = clamp(1−strength·|luma255(q)−luma255(centre)|/255, 0, 1)`;
`RGB' = Σ(w·RGB)/Σw` (einmal gerundet), **Alpha byte-identisch**.
`strength <= 0` ist ein byte-exakter Clone; NaN-strength (→0,5) ist keine
Identity.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Unabhängige luma-weight-Referenz **byte-exakt** über Größen/Radii/Strengths inkl. NaN/Inf/Clamp; Alpha byte-identisch | `tests/effects_reduce_noise.rs` | grün |
| Referenzen 117/113/106, Kanten-Erhalt (s1→255)/Mischung (s0,5→~204), Flat byte-exakt, 1×1/leer unverändert, Radius0≡1/100≡5, NaN→0,5, 100≡1, −1/0 Identity | `tests/effects_reduce_noise.rs` | grün |
| Sanitizer/Konstanten, Mode 50/Label/Serde/Identity, COUNT=51, Dispatch/Determinismus | `tests/effects_reduce_noise.rs` | grün |
| GPU-vs-CPU (Padding-Größen, Alpha-Palette, Raster, Radii/Strengths inkl. NaN/±Inf/Clamp): **≤1 LSB**, Alpha exakt; Referenzwerte/Kante/Flat/Identity; alle 51 Specs | `tests/effects_gpu.rs` + `cargo test -p vpaint-gpu` | **78/78 grün** auf RADV PHOENIX (Mesa 26.3.1) |
| UI: 2 Reduce-Noise-Parameter-/Preview-Tests | `cargo test -p vpaint-app reduce_noise` | grün |

## Release-Tarball & CI (task-338)

`scripts/package-release.sh` baut die Release-Binary
(`cargo build --release -p vpaint-app`, abkürzbar mit `SKIP_BUILD=1`), erzeugt
das Layout `dist/vpaint-<version>-x86_64-linux/` (Binary 0755, README, LICENSE,
Third-Party-Lizenzen, `VERSION` mit Name/Version/Target/Build-Zeit/Commit,
Desktop, Icon, MIME, Metainfo, Thumbnailer und ausgewählte Docs), packt es als
`.tar.gz` und schreibt die `.sha256`. Version aus `Cargo.toml` (oder `VERSION`)
wird auf `[0-9A-Za-z.+_-]` validiert; fehlende Tools/Dateien enden mit Exit 1.
**Keine Downloads, alle Pfade gequotet** (kein `eval`/`sh -c`). Die CI
(`.github/workflows/ci.yml`) fährt Fmt, Check, Workspace-Tests, Clippy,
Sepia-Plugin-Build und QA-Suite auf Ubuntu; der headless-Vulkan-Job ist
optional (`continue-on-error`) und nutzt `scripts/headless-gpu-check.sh`.
Keine Secrets, kein `pull_request_target`.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Skript: `bash -n`, executable, `--help` Exit 0 (Env/No-Download), unbekanntes Arg Exit 2, fehlende `cargo`/`tar`/`sha256sum` Exit 1 | `tests/release_packaging.rs` | grün |
| End-to-End (`SKIP_BUILD=1`, Fake-Binary): Layout/Rechte/VERSION/7 Docs, Tarball-Inhalt, SHA256-Datei + `sha256sum -c`, Hash-Gleichheit, ungültige Version ohne Output | `tests/release_packaging.rs` | grün |
| No-Download/No-Shell-Injection (kein `curl`/`wget`/`git clone`/`apt`/`cargo install`/`eval`/`sh -c`, gequotete Pfade); CI-Struktur/Jobs/Steps/Cargo-Befehle identisch zu `test-all.sh`, keine Secrets/kein `pull_request_target`, optional actionlint | `tests/release_packaging.rs` | grün |

## Lizenz-/Release-Hygiene (task-339)

Das Repository enthält vollständige **`LICENSE-MIT`**- und
**`LICENSE-APACHE`**-Texte (Apache 2.0) sowie **`THIRD-PARTY.md`** mit den
Direkt-Dependencies/Assets (egui, wgpu, fontdue, DejaVu, jflib, …). README und
`Cargo.toml` nennen dieselbe SPDX-Expression **MIT OR Apache-2.0**. Der
Release-Build kopiert **beide Lizenztexte und `THIRD-PARTY.md`** ins Layout und
damit in den Tarball (kein synthetisierter `LICENSE`-Fallback, solange beide
Texte vorhanden sind); die ältere Asset-Liste `assets/LICENSES.txt` bleibt als
`LICENSES-thirdparty.txt` erhalten.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `LICENSE-MIT`: MIT-Header, Copyright, Erlaubnis-/Warranty-Klauseln, plausible Länge | `tests/license_hygiene.rs` | grün |
| `LICENSE-APACHE`: Apache-2.0-Header und Sektionen 1–9 inkl. „END OF TERMS AND CONDITIONS“, plausible Länge | `tests/license_hygiene.rs` | grün |
| `THIRD-PARTY.md` (SPDX, Lizenz-Verweise, Dependencies/Assets), README-Links, `Cargo.toml`-Lizenz, `assets/LICENSES.txt` | `tests/license_hygiene.rs` | grün |
| `package-release.sh` kopiert beide Texte + `THIRD-PARTY.md`; Stage-Dateien byte-gleich, kein `LICENSE`-Fallback, Tarball enthält alle drei; Release/CI-QA ohne Regression | `tests/license_hygiene.rs`, `tests/release_packaging.rs` | grün |

## Clipboard-Paste: neue Ebene/neues Bild (task-341)

`Ctrl+Shift+V` fügt das Zwischenablage-Bild **zentriert** als neue
**Top-Level-Ebene „Eingefügt"** über der aktiven Ebene ein (Offset
`(doc−image)/2`, größere Bilder werden geklippt, ein History-Schritt,
dirty/gpu_dirty, Status mit „zentriert"); `Ctrl+Alt+V` öffnet das Bild als
**neues Dokument im Tab** (Name/Layer „Eingefügt", 1:1-Größe). Ohne
Clipboard-Bild oder bei ungültigen Daten wird eine Statusmeldung gesetzt –
keine Panik, keine History-/Dokumentänderung. Die bestehenden Copy/Cut/Paste-
Funktionen (aktive Ebene, zusammengeführt, Top-Left-Paste) bleiben erhalten.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| Validierung (0-Größen/falsche Länge/Overflow), zentrierte Offsets/Clip vs. oben links, Pixel-/Transparenzprüfung | `tests/clipboard_paste.rs` | grün |
| Neues Dokument 1:1 mit Name/Layer „Eingefügt"; neue Top-Level-Ebene aktiv, **ein History-Schritt**/Undo, dirty/gpu_dirty/Status; Fehler ohne Bild als Status | `tests/clipboard_paste.rs` + App-Tests | grün |
| Shortcuts Ctrl+Shift+V/Ctrl+Alt+V verdrahtet, bestehende Clipboard-Funktionen unverändert vorhanden | `tests/clipboard_paste.rs` | grün |
| App-Unit: zentriert/Top-Level/ein History-Schritt, neuer Tab, Fehler ohne Bild, Clipboard-Modultests grün | `cargo test -p vpaint-app clipboard` | grün |

## SANE-Scanner (task-343)

Der Scanner-Dialog (Datei-Menü → „Scanner…") bietet die SANE-Auflösungen
**75/150/300/600 dpi** (Default 300) und ruft `scanimage` mit **getrennten
Argumenten** auf: `--format=png`, `--output-file <pfad>`, `--resolution <dpi>`
(kein Shell-String). Die DPI wird auf die nächste erlaubte Auflösung geklemmt.
Das erzeugte PNG wird validiert (Existenz, nicht leer, PNG-Signatur), als
Dokument **„Scan"** geladen und in einem **neuen Tab** geöffnet
(„Scan übernommen (N dpi)"); das Temp-PNG wird in jedem Fall entfernt. Fehlt
`scanimage` (sane-utils), endet der Vorgang mit einem Hinweis auf sane-utils
(Status/Error) statt einer Panik; Exit≠0 oder ungültige PNGs liefern
Fehlertexte.

| Prüfung | Ort | Ergebnis |
|---|---|---|
| `scanimage`-Argumente getrennt/gequotet (Pfad mit Leerzeichen/`;` literal), DPI-Clamp 0/100/112/113/500/1000, Default 300, keine Shell | `tests/scanner_sane.rs` | grün |
| PNG-Validierung (fehlt/leer/kein PNG/Signatur) und Laden als Dokument „Scan" (7×5) | `tests/scanner_sane.rs` | grün |
| Fake-`scanimage`: Erfolg (4×3, Name „Scan") + Temp-Cleanup; Exit7→Fehler; Exit0 ohne PNG→Fehler; ungültiges PNG→Fehler + Cleanup; fehlendes Tool→sane-utils | `tests/scanner_sane.rs` | grün |
| Menü „Scanner…"/Dialog/DPI, Erfolg öffnet neuen Tab („Scan übernommen (N dpi)"), fehlendes Tool→Status+Error; App-Scanner-Unit-Tests (Argumente/Validierung/ohne Tool) | `tests/scanner_sane.rs` + `cargo test -p vpaint-app scan` | grün |

## Während der Worker-Phase gefundene und behobene Fehler

Belege für den Nutzen der Cross-Crate-Tests (jeweils vom Owner behoben und von
QA nachverifiziert):

| Befund | Symptom | Ursache | Status |
|---|---|---|---|
| GPU-Blend vs. CPU-Referenz | `headless::first_visible_layer_blend_quirks_match_cpu` und `headless::gpu_matches_cpu_for_every_blend_mode` rot auf RADV (Multiply: GPU=0, CPU=128) | `shaders/blend.wgsl` rechnete die alte Source-Over-Formel ohne `(1 - base.a) * src`-Term; core hatte ihn inzwischen | **behoben** (gpu-dev); danach GPU-vs-CPU für alle 8 Modi grün, 9/9 GPU-Tests |
| App-Lints | `cargo clippy -D warnings` rot mit 6 Lints (`int_plus_one`, `absurd_extreme_comparisons`, 4x `collapsible_if`) | UI-Code vor Clippy-Pass | **behoben** (ui-dev); Clippy workspace + QA jetzt grün |
| App-Formatierung | `cargo fmt --check` rot während der UI-Entwicklung | Worker-Zwischenstand | **behoben** (ui-dev) |
| Stale Ping-Pong-Textur | erste sichtbare Ebene konnte alte Akkumulator-Werte blenden | GPU-Compositor-Logik | **behoben** (gpu-dev); `first`-Flag behandelt die Textur nur noch als transparent |
| Gauß-Blur & Selection-Combine (task-20/21/22) | QA deckte keine Defekte auf: CPU-Blur == unabhängige Neuimplementierung, GPU-Blur ≤2 LSB/Alpha exakt, Combine-Formeln pixelgenau | – | **grün ohne Befund**; 20 CPU-/7 GPU-Tests neu |
| Merge Down + Sichtbarkeit (task-25/27) | `merge_down` komponierte eine **ausgeblendete** obere Ebene mit ein: vorher Schwarz, nach Merge Rot (nicht WYSIWYG) | Merge kannte nur ein Visibility-Flag für das Ergebnis | **behoben** (core-dev): gemischte Sichtbarkeit → `false`/keine Änderung, beide unsichtbar erlaubt; UI sperrt den Menüpunkt über `merge_down_block_reason` (ui-dev); QA-Cross-Check grün |
| Levels/Posterize/Feather/Magic Wand (task-29/30/31) | QA deckte keine Defekte auf: Levels/Posterize GPU **bit-exakt** über LUTs (Toleranz 0), Feather == unabhängige Gauß-Referenz, Wand-Toleranz- und Traversalsemantik korrekt, Combine-Integration grün | – | **grün ohne Befund**; 2 neue CPU-Effekt-, 1 GPU-Paritäts-, 15 Selection-Tests |
| Canvas-Resize + freie Rotation (task-34/35) | QA deckte keine Defekte auf: alle 9 Anker == unabhängige Offset-/Pixel-Referenz, Vierteldrehungen exakt, freie Winkel == unabhängige bilineare Referenz, No-Op/Clamp/Undo korrekt | – | **grün ohne Befund**; 15 neue Canvas-/Rotationstests |
| Pixelate/EdgeDetect/Threshold (task-38/39/40) | QA deckte keine Defekte auf: Pixelate == unabhängige Block-Referenz (max 1 LSB), Edge == unabhängige Sobel-Referenz (0 LSB), Threshold bit-exakt (0 LSB), Alpha überall byte-exakt | – | **grün ohne Befund**; 1 GPU-Paritäts-, 18 Neighborhood-CPU-Tests |
| Noise/Sharpen/Emboss (task-43/44/45) | QA deckte keine Defekte auf: Noise-Hash bit-exakt (0 LSB) und deterministisch, Sharpen/Emboss == unabhängige 3×3-Kernel-Referenzen (Sharpen max 1 LSB, Emboss 0 LSB), Alpha exakt | – | **grün ohne Befund**; 1 GPU-Paritäts-, 19 CPU-Tests |
| Shapes/Text (task-48/49) | QA deckte keine Defekte auf: Rect/Ellipse/Line == unabhängige Coverage-Referenzen, Selection/Alpha/Clipping korrekt, Tool-Enum/Shortcuts/Serde konsistent, Text-Tests (fontdue, Wrap, Alpha, Selection) grün | – | **grün ohne Befund**; 22 neue Shape-/Tool-Tests + 10 App-Text-Tests |
| Layer-Gruppen (task-52/53/54/55) | QA deckte keine Defekte auf: Gruppenkomposition == unabhängige rekursive Referenz, `render_layers()` flach/korrekt, Strukturops/Guards/Undo grün, Projekt-v2-Roundtrip inkl. v1-Kompatibilität und Nested-Rejection, GPU-Gruppenrender ±2 LSB | – | **grün ohne Befund**; 21 Gruppen- + 8 Projekt-v2-Tests; v2-Schema-Bump erforderte nur die erwartete Anpassung der alten Schema-Tests (flache Dokumente = v1, Version 3 unsupported) |
| Settings/MRU/Clipboard (task-58) | QA deckte keinen funktionalen Defekt auf; App-Tests grün (Default/Corrupt/Roundtrip/MRU-Cap/Copy-Paste/Clipping). Einzige Lücke: XDG-Env-Auflösung ohne direkten Unit-Test | – | **behoben** (ui-dev): `xdg_config_dir_resolution` ergänzt (XDG-Vorrang/HOME-Fallback/None), verifiziert; damit 8 Settings-Tests grün |
| Canvas-Fill + Layer-Transformationen (task-61/62) | QA deckte keine Defekte auf: Fill == unabhängige Anker-Referenz inkl. Alpha/Gruppen, Vierteldrehungen exakt/zentriert, freie Winkel == unabhängige bilineare Referenz, Selection-Erhalt und Group-Guards korrekt | – | **grün ohne Befund**; 13 neue Canvas-/Layer-Transform-Tests |
| Gradient-Tool (task-65/66) | **Panic** in `paint_gradient` bei Extremkoordinaten (`i32::MIN`/`MAX`): `attempt to subtract with overflow` an `(to.x - from.x)` | i32-Subtraktion vor dem f32-Cast | **behoben** (core-dev): Cast vor Subtraktion + Core-Regressionstest; QA-Regressionstest (`gradient_clips_to_the_surface_and_handles_extreme_coordinates`) grün; `Tool::COUNT` 14/Gradient im QA-Tooltest nachgezogen |
| Effekt-Vorschau (task-69) | QA deckte keinen funktionalen Defekt auf; 9 App-Preview-Tests grün (Downscale/Aspect/CPU-Parität/Selection/Cache/Zero-Size) | – | **grün ohne Befund**; 4 Core-Contract-Tests in `tests/effect_preview_contract.rs` ergänzt |
| Curves (task-72/73/74) | QA deckte keinen funktionalen Defekt auf; LUT == unabhängige Referenz (alle 256), S-Kurve/Spanne-63 korrekt, GPU bit-exakt, Alpha exakt | – | **grün ohne Befund**; 7 Curves-CPU-Tests + 1 GPU-Paritäts-/Ramp-Test; `EffectSpec::COUNT`/Label/GPU-Toleranz im Bestand nachgezogen |
| Glow (task-77/78/79) | QA deckte keinen Core-Defekt auf; ein rotes QA-Testdetail (`intensity 0.001` „must change pixels“) war eine **zu strenge Erwartung** (≤0.255 LSB, rundet immer auf 0) — von core-dev bestätigt, Test auf sichtbare Intensität umgestellt | – | **grün**; 10 Glow-CPU-Tests + 1 GPU-Paritätstest (bit-exakt 0), `EffectSpec::COUNT=15`/Label/Mode 14 nachgezogen |
| Neue Bildformate (task-82) | QA deckte keinen IO-Defekt auf; erwartete Anpassung nötig: der alte QA-Test `unsupported_output_extension_is_rejected_without_writing` nutzte `.tiff` als „ungültig“ — jetzt gültig, auf `.exr` umgestellt. Komposite-Normalisierung (RGB unter Alpha 0) in den Roundtrip-Erwartungen berücksichtigt. | – | **grün**; 17 neue Format-Tests, `vpaint-io` jetzt 57 Lib-Tests |
| Vier Farb-/Ton-Effekte (task-179/180) | QA musste Metadaten/Alpha-Tests auf 23 Modes aktualisieren (`effect_spec_identity…`, GPU-Alpha-Test: InvertAlpha invertiert α absichtlich). **API-Befund behoben:** neue Effekt-Helfer fehlten crate-root; core-dev ergänzte die Re-Exports + Compile-Time-Guard, QA importiert wieder `vpaint_core::…`; keine Produktdefekte in Formeln/GPU | `tests/effects_cpu.rs`, `tests/effects_gpu.rs`, `tests/effects_extra_cpu.rs` | **grün** (QA 581, gpu 47) |
| Layer Properties/Bild-Info (task-176) | QA deckte keinen Defekt auf: Namens-Sanitizing, ein History-Schritt mit atomarem Undo, Gruppen-Isolation, Opacity-Clamp/NaN und read-only Bild-Info-Felder korrekt | – | **grün ohne Befund**; 8 neue Contract-Tests |
| SANE-Scanner (task-342) | Neuer QA-Test `scanner_sane.rs` (scanimage-Argumente/DPI-Clamp/keine Shell, Fake-Tool Erfolg/Exit/PNG-Fehler/Temp-Cleanup, Menü/neuer Tab, App-Unit-Tests); keine Produktdefekte | `tests/scanner_sane.rs` | **grün** (QA 805, Workspace 958) |
| Clipboard-Paste (task-340) | Neuer QA-Test `clipboard_paste.rs` (zentriert/Top-Level/Ein-History/neuer Tab/Fehler ohne Bild/Shortcuts/bestehende Funktionen) plus App-Clipboard-Tests; keine Produktdefekte | `tests/clipboard_paste.rs` | **grün** (QA 801, Workspace 955) |
| Lizenz-/Release-Hygiene (task-339) | Neuer QA-Test `license_hygiene.rs` (MIT/Apache-Texte, THIRD-PARTY.md, README/Cargo-SPDX, Tarball enthält beide+THIRD-PARTY) + Release-Test-Erwartungen aktualisiert; keine Produktdefekte | `tests/license_hygiene.rs`, `tests/release_packaging.rs` | **grün** (QA 797) |
| Release-Tarball/CI (task-337) | Neuer QA-Test `release_packaging.rs` (Skript-Syntax/Help/Tool-Fehler, End-to-End-Tarball inkl. SHA256/Inhalt, No-Download/Shell-Injection, CI-Jobs/Steps/Cargo/keine Secrets); keine Produktdefekte | `tests/release_packaging.rs` | **grün** (QA 794) |
| Reduce Noise (task-333/334/335) | QA-Metadaten auf `COUNT=51`/Label/ID 50/Serde/Identity aktualisiert, unabhängige luma-weight-Referenz + Referenzwerte/Kante und GPU-Paritätstest (≤1 LSB, Alpha exakt) ergänzt; keine Produktdefekte | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_reduce_noise.rs`, `tests/effects_gpu.rs` | **grün** (QA 791, gpu 78) |
| Hell/Dunkel-Theme (task-331) | Neuer QA-Test `theme_setting.rs` (Default Dark, Light-Settings-Roundtrip, Visuals, ComboBox-Verdrahtung, Umschalten ohne Doc/History) plus App-Theme-/Settings-Tests; keine Produktdefekte | `tests/theme_setting.rs` | **grün** (QA 787, Workspace 943) |
| Auswahl-Transformation (task-328/329) | Neuer QA-Test `selection_transform.rs` (unabhängige inverse Mapping-Referenz, Identity/Scale/Rotation/Weichpixel/Center/Clipping/Grenzen) plus 2 App-Dialog-/History-Tests; keine Produktdefekte | `tests/selection_transform.rs` | **grün** (QA 784, Workspace 942) |
| Tab-Navigation/Save All (task-326) | Neuer QA-Test `tab_navigation_save_all.rs` (Wrap/Index-Grenzen/Save-All-Auswahl/Fehler/History/aktiver Tab) plus App-Unit-Tests; keine Produktdefekte | `tests/tab_navigation_save_all.rs` | **grün** (QA 780, Workspace 936) |
| Flatpak/AppStream (task-324) | Neuer QA-Test `flatpak_appstream.rs` (Manifest/finish-args/Rust-Extension/Install, Metainfo/Launchable/Desktop-Konsistenz, Skript-Syntax/Help/Tool-Fehler, No-Download, Dist/Repo-Pfade); AppStream-Warnung `url-homepage-missing` dokumentiert; keine Produktdefekte | `tests/flatpak_appstream.rs` | **grün** (QA 776) |
| PolarInversion/Soften (task-320/321/322) | QA-Metadaten auf `COUNT=50`/Labels/IDs 48+49/Serde/Identity/Alpha-Listen aktualisiert; unabhängige radiale Inversions- und Blur-Referenz, CPU-Tests und GPU-Parität (Polar 0 LSB, Soften ≤1 LSB, Alpha getrennt) ergänzt; Soften-GPU-gegen-CPU-Blur-Referenz auf dokumentierte ≤2 LSB korrigiert (kein Core-Bug) | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_polar_soften.rs`, `tests/effects_gpu.rs` | **grün** (QA 772, gpu 76) |
| AppImage-Packaging (task-318) | Neuer QA-Test `appimage_packaging.rs` (Desktop/MIME-Konsistenz, AppRun-Forwarding/PATH/LD, Build-Skript-Syntax/Help/Tool-Fehler, No-Download/No-Shell-Injection, Dist-Pfad); keine Produktdefekte | `tests/appimage_packaging.rs` | **grün** (QA 768) |
| Text-Schriftfamilien (task-316) | Neuer QA-Test `text_families.rs` (Familienliste/Fallback/Style-Query/Cache/UI-Sanitize) plus App-Text-Unit-Tests; keine Produktdefekte | `tests/text_families.rs` | **grün** (QA 764, Workspace 925) |
| Portable-Modus (task-314) | Neuer QA-Test `portable_mode.rs` (Pfade neben Exe, Env/CLI-Aktivierung, XDG/HOME unberührt, Help/Thumbnail-Kombination, Fallback) plus App-Unit-Tests; keine Produktdefekte | `tests/portable_mode.rs` | **grün** (QA 760, Workspace 921) |
| Thumbnailer (task-312) | Neuer QA-Test `thumbnailer_cli.rs` (echte PNG/VPaint/PDN-Fixtures, Aspect/Alpha/Größen, Exit-Codes 0/1/2, Manifest/MimeTypes/Install-Pfad, `--help`) plus App-Unit-Tests; keine Produktdefekte | `tests/thumbnailer_cli.rs` | **grün** (QA 756, Workspace 915) |
| Single-Instance/Crash-Log (task-310) | Neuer QA-Test `single_instance_crash.rs` (Socket-Pfade/NUL-Roundtrip/0600/Handoff/stale/Unavailable, Crash-Pfad/Inhalt/Write-Fehler) plus App-Unit-Tests; keine Produktdefekte | `tests/single_instance_crash.rs` | **grün** (QA 752, Workspace 910) |
| Bevel (task-306/307/308) | QA-Metadaten auf `COUNT=48`/Label/ID 47/Serde/Identity aktualisiert, unabhängige Alpha-Sobel-/Licht-Referenz und GPU-Paritätstest (≤1 LSB, Alpha exakt) ergänzt; keine Produktdefekte | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_bevel.rs`, `tests/effects_gpu.rs` | **grün** (QA 747, gpu 74) |
| 7 Gradiententypen (task-303/304) | QA-Referenz-Match um die 5 neuen Typen erweitert (`E0004`), Metadaten/Labels/Serde auf COUNT=7 aktualisiert; neue t-Referenz-/Eigenschaftstests (Symmetrie, Conical-Rotation, Spiralen, from==to, Selection-Alpha); keine Produktdefekte | `tests/gradient_tool.rs` | **grün** (QA 742, Workspace 892) |
| Acquire (task-301) | Neuer QA-Test `acquire.rs` (Resolver-Priorität/Argumente/keine Shell, PATH-Erkennung, RGBA→Surface-Bounds, Temp-PNG, Fehlerpfade ohne Panik) plus App-Unit-Tests; keine Produktdefekte | `tests/acquire.rs` | **grün** (QA 739, Workspace 886) |
| Curve-Werkzeug (task-298/299) | QA-Metadaten auf `Tool::COUNT=22` und 5er-O-Gruppe aktualisiert, unabhängige Bézier-Referenz + Tool-Metadaten ergänzt; keine Produktdefekte | `tests/curve_shape.rs`, `paintnet_hotkeys.rs`, `shapes_tools.rs`, `pencil_freeform_shape.rs`, `recolor_tool.rs`, `clone_stamp_tool.rs`, `layer_transform.rs` | **grün** (QA 734, Workspace 881) |
| Drucken/PDF-Vorschau (task-296) | Neuer QA-Test `printing.rs` (Argument-/Shell-Injection-Sicherheit, Dialog-Clamps/Defaults, Temp-PDF-Pfad, headless PDF-Erzeugung, fehlende Binaries) plus App-UI-Integration; keine Produktdefekte | `tests/printing.rs` | **grün** (QA 729, Workspace 875) |
| Multi-Dokument-Tabs (task-294) | Neuer QA-Test `multi_document_tabs.rs` (Stash/Load mit getrennter Doc+History, Öffnen/Neu, Close-Prompt/letzter Tab, Dirty-Marker, Save-Metadaten, App-UI inkl. Ctrl+W/Q); keine Produktdefekte | `tests/multi_document_tabs.rs` | **grün** (QA 725, Workspace 874) |
| Lens/Dents (task-290/291/292) | QA-Metadaten auf `COUNT=47`/Labels/IDs 45/46/Serde/Identity aktualisiert, unabhängige Lens-Mapping-/Dents-Noise-Referenz und GPU-Paritätstest (0 LSB, Alpha ≤2) ergänzt; keine Produktdefekte | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_lens_dents.rs`, `tests/effects_gpu.rs` | **grün** (QA 721, gpu 72) |
| F5–F8-Panel-Toggles (task-288) | Neuer QA-Test `panel_toggles.rs` (Mapping/Defaults/Toggle-Show/alle Teilmengen/Settings-Roundtrip) plus App-UI-Integration; QA-Dependency `serde` mit `derive` ergänzt. Keine Produktdefekte | `tests/panel_toggles.rs`, `tests/qa/Cargo.toml` | **grün** (QA 717, Workspace 863) |
| Live-Preview/restliche Hotkeys (task-284/285) | Neuer QA-Test `live_preview_hotkeys.rs` (Throttle, Vorschau-Kopie, Cancel-Restore, Apply=1 Schritt, NoOp/Gruppen, Backspace-Fill, Layer-Move/Delete, App-UI-Commands); keine Produktdefekte | `tests/live_preview_hotkeys.rs` | **grün** (QA 713, Workspace 860) |
| Paint.NET-Hotkeys (task-281/282) | QA-Tool-Erwartungen auf `COUNT=21`, Paint.NET-Shortcuts (L=Clone Stamp, K=Eyedropper, O=Shape-Gruppe, S=Selection-Gruppe, M=Move-Gruppe) und gruppenbewusste Roundtrips aktualisiert; neue Tests für S/O/M-Cycle+Shift, Tasten-Mapping, Konfliktregeln und `Selection::translate`. Keine Produktdefekte | `tests/paintnet_hotkeys.rs`, `clone_stamp_tool.rs`, `layer_transform.rs`, `recolor_tool.rs`, `pencil_freeform_shape.rs`, `shapes_tools.rs`, `move_selected_contract.rs` | **grün** (QA 707, Workspace 857) |
| Pencil/Freeform Shape (task-278/279) | QA-Metadaten auf `Tool::COUNT=18` (3 Dateien) und `is_shape` (FreeformShape) aktualisiert, CPU-Referenztests für Bresenham/Polygon (Fill/Stroke/Selection/Dirty/Grenzen) ergänzt; keine Produktdefekte | `tests/pencil_freeform_shape.rs`, `clone_stamp_tool.rs`, `layer_transform.rs`, `recolor_tool.rs`, `shapes_tools.rs` | **grün** (QA 702, Workspace 852) |
| Auswahl-Kontur/Datei-Browser (task-274/275) | Neue QA-Tests `selection_boundary.rs`, `selection_outline_shapes.rs`, `file_browser_contract.rs`; keine Produktdefekte (Boundary-Semantik, Werkzeugkonturen, Browser-Filter/-Fehler korrekt). Hinweis: Datei-Browser akzeptiert bewusst absolute Pfadeingaben; Einträge aus Verzeichnislisting enthalten keine Trenner/`..` | `tests/selection_boundary.rs`, `tests/selection_outline_shapes.rs`, `tests/file_browser_contract.rs` | **grün** (QA 696, Workspace 838) |
| Julia/Mandelbrot (task-270/271/272) | QA-Metadaten auf `COUNT=45`/Labels/IDs 43/44/Serde/`is_identity()==false` aktualisiert, unabhängige Mapping-/Escape-Referenz und GPU-Paritätstest ergänzt. **Befund:** GPU/CPU können an der exakten `|z|²=4`-Grenze um einen Escape-Schritt (≤2 Graustufen) kippen (FMA-Kontraktion), Standard-Sweep ist 0 LSB; als dokumentierte Toleranz + FMA-Caveat festgehalten (kein Produktdefekt, Core-Referenz bewusst RADV/ACO-gebunden) | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_fractals.rs`, `tests/effects_gpu.rs` | **grün** (QA 683, gpu 71) |
| History-Navigation (task-267) | Neuer QA-Test `history_navigation.rs` (Klick-Mapping, Multi-Step-Restore/Labels, kein neuer Eintrag, No-op/Overshoot, komprimierte Einträge) und App-`jump_history`-Integration; keine Produktdefekte | `tests/history_navigation.rs` | **grün** (QA 678, Workspace 820) |
| Native Plugin-ABI (task-263/264) | Neuer QA-Test `plugin_abi.rs` (echtes `.so`, ABI-/Deskriptor-/Sepia-/Fehlerfälle) plus `build-sepia-plugin`-Schritt in `scripts/test-all.sh`; keine Produktdefekte (Host-Validierung und Sample-Plugin korrekt) | `tests/plugin_abi.rs`, `tests/qa/Cargo.toml`, `scripts/test-all.sh` | **grün** (QA 673, Workspace 818) |
| Color Balance/Highlights-Shadows (task-258/259/260) | QA-Metadaten auf `COUNT=43`/Labels/IDs 41/42/Serde/Identity aktualisiert, GPU-Paritätstest ergänzt (je ≤1 LSB, Alpha exakt); keine Produktdefekte | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_color_balance_tone.rs`, `tests/effects_gpu.rs` | **grün** (QA 668, gpu 69) |
| Fragment Blur/Tile (task-253/254/255) | QA-Metadaten auf `COUNT=41`/Labels/IDs 39/40/Serde/Identity aktualisiert, Alpha-Sampling-Exception ergänzt und GPU-Paritätstest (FragmentBlur ≤1 LSB, Tile 0 LSB, Alpha ≤2) hinzugefügt; keine Produktdefekte | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_fragment_tile.rs`, `tests/effects_gpu.rs` | **grün** (QA 664, gpu 68) |
| Surface Blur/Red Eye (task-248/249/250) | QA-Metadaten auf `COUNT=39`/Labels/IDs 37/38/Serde/Identity aktualisiert, GPU-Paritätstest ergänzt (SurfaceBlur ≤1 LSB, RedEye 0 LSB, Alpha exakt). Produktseitig war die GPU-Luma-Berechnung 1 ULP daneben (threshold 0 schloss das Zentrum aus) — behoben, die QA-Referenz bestätigt die CPU-vorbereitete Luma-Plane | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_surface_redeye.rs`, `tests/effects_gpu.rs` | **grün** (QA 660, gpu 66) |
| Komprimierte History (task-244/245) | Vier QA-Tests an die neue Semantik „erst komprimieren, dann evictieren“ angepasst (Invarianten statt fester Längen, `compressed_count`, komprimierte Bytes); Codec-/Kompressions-/UI-Tests ergänzt. Keine Produktdefekte | `tests/history_memory.rs`, `tests/history_compression.rs` | **grün** (QA 655) |
| Black & White/Median Blur (task-239/240/241) | QA-Metadaten auf `COUNT=37`/Labels/IDs 35/36/Serde/`is_identity()==false` aktualisiert, GPU-Paritätstest für beide ergänzt (**0 LSB**, Alpha exakt); keine Produktdefekte in Gewichts-/Fallback-/Median-Logik, GPU oder UI | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_bw_median.rs`, `tests/effects_gpu.rs` | **grün** (QA 650, gpu 62) |
| Bulge/Twist (task-234/235/236) | QA-Metadaten auf `COUNT=35`/Labels/IDs 33/34/Serde/Identity aktualisiert und die Alpha-Sampling-Exception in den GPU-Alpha-Tests ergänzt; keine Produktdefekte in Sampling/Exponent/-1-Sonderfall/Rotation/Bias, GPU-Parität (0 LSB) oder UI | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_bulge_twist.rs`, `tests/effects_gpu.rs` | **grün** (QA 645, gpu 60) |
| Radial/Zoom Blur (task-229/230/231) | QA-Metadaten auf `COUNT=33`/Labels/IDs 31/32/Serde/Identity aktualisiert, **Alpha-Mittelungs-Exception** in den GPU-Alpha-Tests verankert (GPU==CPU ±2 statt byte-identisch); keine Produktdefekte in Sampling/Rotation/Zoom/Bias/Rundung, GPU-Parität (1 LSB) oder UI | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_radial_zoom.rs`, `tests/effects_gpu.rs` | **grün** (QA 639, gpu 58) |
| Sharpen/Emboss additiv (task-224/225/226) | QA-Metadaten auf `COUNT=31`/Labels/IDs 29/30/Serde/Identity aktualisiert (stale Counts in `effects_cpu.rs`/`recolor_tool.rs` 29→31), GPU-Paritätstest für beide neuen Varianten ergänzt (≤1 LSB); keine Produktdefekte in Laplacian-/Richtungs-Formeln, Alpha, GPU oder UI | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_laplacian_directional.rs`, `tests/effects_gpu.rs` | **grün** (QA 633, gpu 57) |
| Outline (task-219/220/221) | QA-Metadaten auf `COUNT=29`/Label/ID 28/Serde/`is_identity()==false` und die Alpha-Compose-Exception angepasst (GPU-Alpha-Test vergleicht für Outline GPU==CPU, `recolor_tool`-Count 28→29); keine Produktdefekte in Dilatation/Compose, GPU-Parität (0 LSB) oder UI | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_outline.rs`, `tests/effects_gpu.rs` | **grün** (QA 627, gpu 53) |
| Drop Shadow (task-214/215/216) | QA-Metadaten auf `COUNT=28`/Label/ID 27/Serde/Identity und die **Alpha-Compose-Exception** angepasst (GPU-Alpha-Test vergleicht GPU==CPU statt Byte-Identität, `recolor_tool`-Count 27→28); keine Produktdefekte in Blur/Offset/Compose, GPU-Parität (0 LSB) oder UI-NoOp | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_drop_shadow.rs`, `tests/effects_gpu.rs` | **grün** (QA 621, gpu 52) |
| Ink Sketch/Clouds (task-209/210/211) | Stale QA-Werte auf `COUNT=27` aktualisiert (u. a. `recolor_tool.rs` prüfte noch 25); keine Produktdefekte in Sobel-/fBm-Referenz, Determinismus, GPU-Parität (Ink 0, Clouds 1 LSB) oder UI-NoOp | `tests/effects_cpu.rs`, `tests/recolor_tool.rs`, `tests/effects_ink_clouds.rs`, `tests/effects_gpu.rs` | **grün** (QA 615, gpu 51) |
| History-Speicherlimit (task-205/206) | QA deckte keinen Defekt auf: Größenformel/Referenzwerte, Count-/Byte-Eviction, min. 1 Eintrag, Limit 0, Redo-Zählung, Labels/Undo/Redo und Settings-Clamp/UI-Format korrekt | – | **grün ohne Befund**; 9 neue History-Speicher-Tests |
| Recolor-Tool (task-201/202) | Stale QA-Assertions `Tool::COUNT == 15` in `clone_stamp_tool.rs` und `layer_transform.rs` auf **16** aktualisiert (übrige Checks nutzen `ALL.len()==COUNT`); keine Produktdefekte in Match/Tolerance/Falloff/Selection/Alpha/Line gefunden | – | **grün**; 7 neue Recolor-Tests, QA 599 |
| PDN via jflib (task-197/198/199) | QA-PDN-Tests von Hand-Byteformat auf `img_pdn::encode`-Fixtures/neue Semantik umgestellt (10 statt 12 Tests: Metadaten/14 Blends/DPI/ICC/Roundtrip/Routing/Fehler); keine Produktdefekte gefunden | `tests/pdn_import.rs`, `tests/qa/Cargo.toml` (jflib-Dev-Deps) | **grün** (QA 592) |
| Vignette (task-192/193/194) | QA-Metadaten auf `COUNT=25`/Label/ID 24/Serde/Identity aktualisiert, stale `from_mode_id(24)==None` in `effects_auto_level.rs` auf COUNT-basiert umgestellt; keine Produktdefekte in Formel/GPU-Parität/UI-No-Op | `tests/effects_cpu.rs`, `tests/effects_auto_level.rs`, `tests/effects_vignette.rs`, `tests/effects_gpu.rs` | **grün** (QA 594, gpu 49) |
| Auto Level (task-187/188/189) | QA-Metadaten auf `COUNT=24`/Label/ID 23/Serde/Identity aktualisiert; keine Produktdefekte in CPU-Streckung, GPU-Parität (±1 LSB) oder UI-No-Op/History | `tests/effects_cpu.rs`, `tests/effects_auto_level.rs`, `tests/effects_gpu.rs` | **grün** (QA 589, gpu 48) |
| PDN3-Mehr-Ebenen (task-184) | QA-Tests von v1.26-Ein-Ebenen-Semantik auf v1.29 umgestellt (Multi-Layer-Erfolg, Längenmismatch statt Truncation/Bomb-Cap, Layer-Cap 64, Namens-/Reihenfolge-Asserts); keine Produktdefekte gefunden | – | **grün ohne Befund**; `pdn_import` 10→12 Tests |
| PDN3-Import (task-173) | QA deckte keinen Defekt auf: BGRA/Alpha/Name, Mehr-Chunk/Junk, Multi-Layer-Ablehnung, Magic/XML/GZip/Längen-Fehler, Limits und `.pdn`-Routing korrekt; Export sauber abgelehnt | – | **grün ohne Befund**; 10 neue PDN-Tests (eigener Container-Builder) |
| Blend-Modi (task-169/170) | QA-Test bug gemeldet: `project_roundtrip_preserves_every_blend_mode` crashte am u8-Overflow `index as u8 * 20` bei index 13; zusätzlich Opacity `0.25+index*0.1` > 1 (Projekt clampt) → Testformeln korrigiert, Roundtrip prüft echt alle 14 Modi. Produktdefekte: keine; QA deckt Katalog/Serde/Grenzen/Alpha/Projekt-Roundtrip | `tests/io_roundtrip.rs`, `tests/blend_modes_extra.rs` | **grün**; 7 neue Blend-Modus-Tests, QA 556 |
| ICC-Farbmanagement (task-165/166) | QA deckte keinen Defekt auf: lcms2-Anbindung (Identität/Fehler/Threads), PNG-iCCP-Best-Effort inkl. korrupter/zu kurzer Profile und „ohne Profil unverändert“ korrekt; liblcms2 vorhanden | – | **grün ohne Befund**; 9 neue ICC-Tests (QA baut iCCP-Chunks mit eigenem CRC32/Zlib) |
| DPI (task-160/161/162) | QA deckte keinen Defekt auf: Defaults/Sanitizing, Snapshot/History, Operations-Erhalt und Projekt-v1/v2-DPI-Roundtrip (inkl. Clamp/Schemafehler, Custom-DPI→v2) korrekt | – | **grün ohne Befund**; 8 neue DPI-Contract-Tests |
| Linux-Packaging (task-157) | QA deckte keinen Defekt auf: Desktop-/MIME-/SVG-Dateien valide, Shell-Syntax und CLI-Exit-Codes korrekt, Install/Uninstall im Temp-Prefix mit Fremddatei-Erhalt und idempotentem Uninstall | – | **grün ohne Befund**; 7 neue Packaging-Tests |
| Grid/Lineale (task-154) | QA deckte keinen Defekt auf: Rasterlinien-/Step-/Tick-/Label-Formeln und Settings-Defaults/Clamps korrekt (App-Tests); QA-Spez-Contract (7 Tests) pinnt die Formeln unabhängig | – | **grün ohne Befund**; 7 neue Spez-Contract-Tests |
| Dirty-Rect-Uploads (task-150/151) | QA deckte keinen Defekt auf: Partial-Bytes/Uploads, Clipping/Ecken, Full-Fallbacks, Cache-Signatur (0 danach) und UI-Rect-Union/-Reset/Group-Guard korrekt; Rendering bit-identisch (Engine-Tests) | – | **grün ohne Befund**; 12 neue Vulkan-/Contract-Tests, `vpaint-gpu` jetzt 45 Lib-Tests |
| GPU-Layer-Textur-Cache (task-147) | QA deckte keinen Defekt auf: Upload-Zahlen (0/1/2), Prune, hidden-Cache, Größenwechsel und Gruppen-Synthese korrekt; Rendering bit-identisch (Engine-Tests). Kein Readback des Display-Textures öffentlich → visuelle Parität über `cargo test -p vpaint-gpu`, Cache-Verhalten über QA-Accessoren | – | **grün ohne Befund**; 8 neue Vulkan-Cache-Tests, `vpaint-gpu` jetzt 40 Lib-Tests |
| Farbwahl HSV/Hex/Palette (task-144) | QA deckte keinen Defekt auf: HSV-Referenz/Roundtrip/Clamps, Hex-Formen/Fehler, Palette 24 eindeutig und Primär/Sekundär-Default korrekt (7 App-Tests). QA-Spez-Contract (6 Tests) pinnt die Formeln unabhängig (produktive Autorität bleiben die App-Tests) | – | **grün ohne Befund**; 6 neue Spez-Contract-Tests |
| Move Selected Pixels (task-141) | QA deckte keinen funktionalen Defekt auf; Lift-/Compose-/Selection-Offset-Formeln und Commit/Undo korrekt (7 App-Tests). **Testlücke:** Gruppen-Guard in `begin_move` ist nicht app-unit-getestet → an ui-dev gemeldet (QA kann app-private `begin_move` nicht von außen testen). Shortcut-Check: Move=M, V ungebunden — konsistent | – | **grün**; 8 neue Headless-Contract-Tests |
| Text-Formatierung (task-138) | QA deckte keinen Defekt auf: Font-Laden/Fallback, Bold/Italic-Metriken, Alignment-Offsets, Wrap-/Layout-Regeln und Selection-/Clipping-Rendering korrekt (17 App-Tests); Font-Assets valide und verschieden | – | **grün ohne Befund**; 4 neue Asset-Contract-Tests + 17 App-Text-Tests |
| AVIF-Export (task-135) | QA deckte keinen Defekt auf: Roundtrip/Alpha-lossless/Extension-Routing/Temp-Cleanup/Overwrite korrekt; `avifenc` v1.4.2 vorhanden. Erwartete Anpassung: alter „AVIF ist import-only“-QA-Test auf tool-abhängigen Export umgestellt | – | **grün ohne Befund**; 7 neue AVIF-Tests, `vpaint-io` jetzt 92 Lib-Tests |
| Ebenen-Thumbnails (task-132) | QA deckte keinen Defekt auf: Dimensionen/Aspect/0-Größe, Cache-Refresh/Stale-Removal und Zeilen-/ID-Konsistenz korrekt. Testdetails: Cache-Quellen werden in Dokument-, Zeilen in topmost-first-Reihenfolge gesammelt (Mengen-Gleichheit), und 1-px-Rundung kann extreme Aspect-Verhältnisse verzerren (dokumentiert) | – | **grün ohne Befund**; 9 neue Headless-Contract-Tests + 5 App-Thumbnail-Tests |
| JPEG XL (task-129) | QA deckte keinen Defekt auf: Roundtrip/Alpha/Extension-Routing/Temp-Cleanup/Fehlerpfade korrekt; Tools `djxl`/`cjxl` v0.13.0 vorhanden. Erwartete Anpassung: Format-Matrix dokumentiert JXL als optionales Tool-Format (Skip ohne Tools) | – | **grün ohne Befund**; 8 neue JXL-Tests, `vpaint-io` jetzt 85 Lib-Tests |
| Settings/Checkerboard (task-126) | QA deckte keinen Defekt auf: Defaults/Clamps/Roundtrip/Corrupt-Fallback und Undo-Limit-Anwendung korrekt, Checkerboard-Zellformel/Parität konsistent | – | **grün ohne Befund**; 6 neue Headless-Contract-Tests + 10 App-Settings-Tests |
| Ebenen-Transform Rotation/Zoom (task-122/123) | QA deckte keinen Defekt auf: exakte Vierteldrehungen, freie Winkel/Scales gegen unabhängige Referenz, Guard-/Undo-/Selection-Verhalten korrekt. Ein Testdetail: eine **transparente, aber nicht-leere** Ebene transformiert erfolgreich (`true`, Pixel bleiben transparent) — nur 0-große Quellen liefern `false` | – | **grün ohne Befund**; 13 neue Layer-Transform-Tests |
| PDF-Export (task-118/119) | QA deckte keinen Defekt auf: Header/Objekte/xref/Trailer, A4/Letter/ImageSize, Fit+Center-Layout und Flate-Payload == Composite-über-Weiß korrekt. Testdetail: `/Type /Pages` enthält `/Type /Page` als Substring — Assertion auf `/Type /Page /Parent` präzisiert | – | **grün ohne Befund**; 10 neue PDF-Tests (QA nutzt `flate2` als Dev-Dependency), `vpaint-io` jetzt 75 Lib-Tests |
| Hue/Saturation (task-113/114/115) | QA deckte keinen Core-Defekt auf; zwei **stale QA-Pins** aus der MotionBlur-Runde (`from_mode_id(18) == None`) brachen, weil Mode 18 jetzt HueSaturation ist → auf `from_mode_id(COUNT)` umgestellt. Hue-Clamp-Semantik (+240 wirkt wie +180 = Cyan) in Referenztests festgehalten | – | **grün ohne Befund**; 11 neue Hue/Saturation-Tests + 1 GPU-Paritätstest |
| History-Labels/Verlauf (task-109/110) | QA deckte keinen Defekt auf: Label-Reihenfolge/-Wanderung, Trim/`set_limit`/`clear`, Sprung-Schritte korrekt. Ein Testdetail: Record speichert **Pre-Mutation**-Snapshots — Redo eines Schritts stellt den Zustand *nach* diesem Schritt wieder her (Erwartung präzisiert) | – | **grün ohne Befund**; 12 neue History-Label-Tests |
| DDS-Export (task-106) | QA deckte keinen Defekt auf: Header byte-genau nach DDS-Spec, BGRA-Payload = Composite, Fallback-Reader und DXT-Pfad korrekt getrennt; erwartete Anpassung: alte „DDS ist import-only“-Erwartungen auf Export umgestellt | – | **grün ohne Befund**; 11 neue DDS-Tests, `vpaint-io` jetzt 63 Lib-Tests |
| Selection-Invert/Copy-Merged (task-102/103) | QA deckte keinen Defekt auf: Komplement/Involution/stale Maße und Copy-Bounds/Coverage korrekt. Ein Testdetail: `apply_masked` nutzt einen straight-alpha `lerp` (nicht `blend_over`) — Erwartung entsprechend präzisiert | – | **grün ohne Befund**; 11 Contract-Tests + 2 App-Tests |
| Motion Blur/Pencil Sketch (task-97/98/99) | QA deckte keinen Defekt auf: Taps/Rundung/Winkel und Sobel/Strength == unabhängige Referenz, Flatbild/Kante/Impuls korrekt, GPU bit-exakt (0 LSB gemessen) | – | **grün ohne Befund**; 12 CPU-Tests + 1 GPU-Paritätstest; ein Bestands-Pin (`from_mode_id(16) == None`) auf `COUNT` umgestellt (neue Modes) |
| Oil Paint (task-89/90/91) | QA deckte keinen Defekt auf: CPU == unabhängige Kuwahara-Referenz (Quadranten/Varianz/Epsilon-Tie-Break), Flatbild byte-exakt, Impuls 28, 1×N-TL-Sieg, GPU ≤1 LSB gemessen | – | **grün ohne Befund**; 9 CPU-Tests + 1 GPU-Paritätstest; COUNT-Pin in `effects_cpu.rs` auf `EffectSpec::ALL.len()` umgestellt (weniger Pflege bei neuen Effekten) |
| Import als Ebene (task-94) | QA deckte keinen Defekt auf; ein QA-Namensdetail dokumentiert: `Path::file_stem` von `/tmp/` ist `tmp` (nicht Fallback) — Fallback greift nur bei leerem/`.`/`..`-Pfad, so wie im App-Helfer | – | **grün ohne Befund**; 9 Contract-Tests + 4 App-Tests |
| Clone Stamp (task-85/86) | QA deckte keinen Core-Defekt auf; ein QA-Testdetail („beide Line-Endpunkte immer exakt = Quelle“) war zu streng: bei OOB-Source bleibt der Endpunkt bewusst unangetastet, und überlappende Folge-Dabs addieren partielle Coverage. Test präzisiert (OOB-Skip + dirty-Rect + Referenzvergleich). | – | **grün**; 13 neue Clone-Stamp-Tests |

## Test-Metriken und Logs

- QA-Gesamtlauf: `target/qa/*.log` (pro Schritt) plus Konsolen-Summary.
- Headless-GPU: `target/qa/vulkaninfo-summary.txt`, `target/qa/gpu-tests.log`.
- Jeder Testlauf nennt die Zahl `passed`/`failed` in den `test result:`-Zeilen;
  `scripts/test-all.sh` summiert sie pro Schritt.
- GPU-Effekt-/Blur-Parität: `target/qa/test-qa.log` (Testlauf) bzw.
  `cargo test … --test effects_gpu -- --nocapture` / `--test blur_gpu` für die Adapterzeile.

## Ownership

`qa-dev` schreibt ausschließlich `tests/**`, `scripts/**` und diese Datei. Tests
ändern keine Produktionscrates (`crates/*/src`); gefundene Worker-Fehler werden
hier mit Datei/Zeile/Fehlerbild dokumentiert und an den jeweiligen Owner gemeldet.

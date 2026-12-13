# Feature-Matrix: Paint.NET 5.2.1 vs. Vulkan Paint (Rust)

> **Nachtrag Effects-Welle (2026-12-13):** Der unten beschriebene Snapshot
> (GPU/IO/App als Stubs, keine Effekte) ist überholt. Aktuell sind
> `vpaint-core` (468 Tests), `vpaint-gpu` (76 Headless-Vulkan-Tests),
> `vpaint-io` (123 Tests), `vpaint-app` (247 Tests), `vpaint-color` (8 Tests),
> `vpaint-plugin` (5 + 8 Sample-Tests) implementiert; Workspace 925 +
> 768 QA-Tests grün. Zusätzlich existieren **fünf GPU-/CPU-Effekte**
> (Invert, Grayscale, Brightness/Contrast, Sepia, Gauß-Blur) mit Maskierung/Undo
> sowie **13 Effekte (inkl. Levels/Posterize/Pixelate/Edge/Threshold/Noise/Sharpen/Emboss), Feather und Magic Wand**, **fünf Selection-Combine-Modi** (`docs/EFFECTS.md`, `docs/SELECTION-TOOLS.md`) **Shape-/Text-/Gradient-/Clone-Stamp-Tools**, **Layer-Gruppen**, **Settings/MRU/Clipboard** und **Layer-/Bildoperationen**
> (Merge Down, Crop, Rotate 90°/frei, Flip, Resize, Canvas-Größe mit Anchor;
> `docs/IMAGE-OPS.md`). Die Matrix bleibt als **Paritätsplan** gültig; die
> Spalte „Rust-Status v0.1“ ist ein Planungs-Snapshot, nicht der aktuelle
> Build-Stand. Aktueller Stand: `README.md`, `docs/STATUS.md`, `docs/EFFECTS.md`.

Ziel: priorisierte Paritätsplanung für den Rust/Vulkan-Editor auf Basis der statischen
Paint.NET-RE-Endberichte. Keine Codeänderung; nur diese Matrix.

**Stand:** 2026-12-13, Repo-Snapshot `/home/fj/Schreibtisch/vulkan-paint`.
`vpaint-core` ist implementiert (1.251 LOC: Document/Layer/Surface/Blend/Selection/History/Brush/Tool),
`vpaint-gpu`, `vpaint-io`, `vpaint-app` sind noch 1-Zeilen-Stubs (`pub fn placeholder() {}` bzw. `fn main() {}`).
Andere Swarm-Worker arbeiten parallel an genau diesen Stubs — die Rust-Status-Spalte ist daher ein
bewusster Snapshot und keine Aussage über den Endstand des laufenden Swarms.

**Quellen:** `05-architecture.md`, `10-core.md`, `20-rendering.md`, `30-filetypes-plugins.md`,
`40-native-security.md`, `50-ui-data.md`, `PAINT.NET-REVERSE-SWARM.md` unter
`/home/fj/Schreibtisch/re tools/reports/paintnet-reverse/`; `docs/ARCHITECTURE.md`,
`docs/API-CONTRACT.md`; Rust-Quellen im Repo (gelesen, nicht ausgeführt).

**Status-Legende** (Rust): `implementiert` = Code in v0.1 vorhanden · `MVP` = Zielumfang des
laufenden v0.1-Swarms (teils Stub/geplant) · `v0.2` = nächste Ausbaustufe · `später` = v1.x ·
`nicht` = bewusst nicht (siehe §4). **Aufwand:** S ≤ 1 Tag · M = 2–5 Tage · L > 1 Woche (je Feature
inkl. Tests); **Prio:** P0 = MVP-Blocker · P1 = v0.2-Kernparität · P2 = v1.0 · P3 = optional.

## 1. Dokument, Layer, Blend

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Dokumentmodell (P0) | `Document` = Container **ohne** Pixelpuffer: Layer-Liste, Größe, Metadaten, ColorProfile − s. `10-core §4`, Typ `0x02000009` | `implementiert`: `Document {width,height,layers,active_layer,selection,name}` | S | — |
| Bitmap-Layer/Surface (P0) | `BitmapLayer` hält genau eine `Surface` (`scan0`+`stride`, ROI-Fenster teilen Speicher) − `10-core §5/§8`, `0x02000008`, `0x0200005d` | `implementiert`: `Surface` (Vec<Rgba8>, get/set/fill/fill_rect/copy_from/cropped), `Layer` (id/name/visible/opacity/blend_mode) | S | GPU-Upload (v0.2) |
| Layer-Operationen (P0) | Add/Insert/Move/SetAt/SwapAt/Remove + `CheckLayerSize` − `10-core §5`, `0x060001b8–0x060001c3` | `implementiert`: add/remove/move/duplicate/flatten; **fehlt**: merge_down, Layer-Import, Gruppen | M | Selection, History |
| Layer-Eigenschaften (P0) | Name/Visible/Opacity/BlendMode/Metadata via PropertyCollection − `10-core §5`, `0x0400003a` | `implementiert`: Name/Visible/Opacity/BlendMode; Metadaten fehlen | S | Property-System (§7) |
| Blend-Modi (P1) | deutlich mehr als 8 Modi; `LayerBlendMode 0x02000035`/`LayerBlendModeUtil 0x02000037` (Werteliste im RE nicht enumeriert) | `implementiert`: 8 CPU-Modi (Normal, Multiply, Screen, Overlay, Darken, Lighten, Difference, Add) mit Straight-Alpha `blend_over` | M | GPU-Compositor (Parität), Farbraum |
| Canvas-Operationen (P1) | Resize/Rotate/Flip/Crop, Bild-Resample, Flatten, DPI/Resolution − `10-core §4/§8` | teilw. `implementiert`: `resize_canvas(anchor)`, `flatten`, `composite`; **fehlt**: Rotate/Flip/Resample/Crop | M | Resampling (CPU/GPU) |
| Metadaten/DPI/Profil (P2) | `Metadata` (EXIF/IPTC/XMP/ICC), `colorProfile`/`colorProfileLinear`, DPU − `10-core §4/§9`, `0x02000020` | `nicht` (Rgba8-sRGB only) | L | Farbmanagement (§8), I/O |
| GPU-Komposition/Anzeige (P0) | D2D-Compositor, ROI-Invalidierung, hw/sW-Pfad − `20-rendering §4` | `MVP` (Stub): `GpuEngine::composite` per API-Vertrag geplant | M | wgpu 24, eframe-RenderState |

## 2. Selection

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Geometrie-/Maskenmodell (P0) | `Selection` (`0x0200004c`) + `SelectionData` mit Base/Continuation-Geometrie, 24 Lazy-Caches, ClippingMask/BiLevel − `10-core §6` | `implementiert`: Byte-Maske, `coverage()`, rect/ellipse (2×2-Supersampling), bounds/clear | M | — |
| Combine-Modi (P1) | Replace/Add/Subtract/Intersect/Xor via `SetContinuationCombineMode`/`CommitContinuation` − `10-core §6` | nur Union (`add_rect`/`add_ellipse`); **fehlt** Rest | S | Selection-Kern |
| Transform/Interim (P1) | Auswahl verschieben/skalieren/rotieren mit `InterimTransform` + Commit − `10-core §6` | `nicht` | M | Selection, Overlay-UI, History |
| Auswahl-Tools/Feather (P2) | Rechteck/Ellipse/Lasso/MagicWand, Feather, Pixelated/BiLevel − `10-core §6` (`SelectionTool 0x020000a3`) | Rect/Ellipse-Maske ja, Tools-UI/Feather/Lasso/Wand fehlen | L | Tools (§3), UI |
| Clip/History (P0) | `ClipRectangle` bei Dokumentwechsel, `SelectionHistoryMemento 0x0200026f` | `MVP`: Selection liegt im `DocumentSnapshot` (Undo deckt sie mit ab) | S | History |

## 3. Tools

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Zeichen-Tools (P0) | Paintbrush/Pencil/Eraser/Paint Bucket/Gradient; Brush-Engine mit Spacing/Hardness/AA − `10-core §6` (Tool-Mementos `0x02000272`) | `implementiert` (Core): Brush/Eraser (`paint_line`/stamp, hardness/opacity/spacing, selection-aware), Fill (`fill_area` mit Coverage) | M | UI-Anbindung (§7), GPU-Brush v1 |
| Auswahl-Tools (P0) | Rectangle/Ellipse Select, später Lasso/MagicWand − `10-core §6` | `MVP`: Maskenerzeugung da, Tool-Enum da, UI/Interaktion fehlt | S | Selection, UI |
| Move (P0) | Move Selected Pixels / Move Selection / Move Layer (TransactedTool-Mementos) − `10-core §7` | `Tool::Move` nur im Enum, kein Verhalten | M | Selection, History, UI |
| Vektor-/Shape-Tools (P1) | Line/Curve, Rect/Ellipse/Freeform, Füllung/Kontur, AntiAlias − Paint.NET-Toolpalette (RE enumeriert Tools nicht vollständig) | `nicht` | L | Path-Rasterizer, Tool-Framework |
| Text-Tool (P2) | Volltext-Tool mit DirectWrite (Fonts/Kerning/Layer-Text/Re-Edit) − `20-rendering §6` (DWrite-Interop) | `nicht` | L | cosmic-text/rustybuzz, UI |
| Retusche/Klon/Recolor (P2) | Clone Stamp, Recolor, Smudge-ähnliche Werkzeuge | `nicht` | L | Brush, History |
| Navigation/Farbe (P0/P1) | Zoom, Pan, Color Picker, Crop to Selection | `MVP`: Zoom/Pan über egui-Canvas geplant; Eyedropper-Logik fehlt; Crop `v0.2` | S/M | UI, Canvas |
| Tool-Infrastruktur (P1) | Tool-Basisklassen, Cursor, ToolSettings, TransactedTool/Preview/Commit − `10-core §7` | `Tool`-Enum + `BrushSettings`; kein Tool-Trait/Preview/Commit | M | History, UI |

## 4. Effekte (Classic/GPU)

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Effekt-Framework (P1) | `EffectsCollection` (nur `ClassicEffectBase`/`EffectBase`), Treiber Classic/Bitmap/GPU, Tiling 2^9–2^12, Render-Thread + WorkItem-Dispatcher, Cancel, Clip-Masken − `20-rendering §2–§5` | `nicht` | L | wgpu, Threading, UI |
| Classic-CPU-Effekte (P1) | 2 Built-in + **43** Legacy-Effekte (`Effects.dll` Fassade → `Effects.Legacy`) − `20-rendering §2` | `nicht` | L | Effekt-Framework |
| GPU-Effekte (P2) | **60** D2D1-Pixel-Shader (`Effects.Gpu`), 192 generierte Shadertypen; kein Compute/D3D12 − `20-rendering §2/§4` | `nicht` | L | wgpu-Compute, `naga`-Toolchain |
| Effekt-Konfiguration (P1) | `PropertyBasedEffect` + IndirectUI-ConfigDialog, `EffectConfigToken`, RenderInfo − `20-rendering §3` | `nicht` | M | Property-Modell, egui-Dialoge |
| Effekt-Anwendung (P1) | Vorschau/Apply, Selection-Bounds, Progress, History-Memento, Clip-Maske `PixelKernels.Underwrite` − `20-rendering §4/§5` | `nicht` | M | Selection, History, Job-System |

## 5. FileTypes / Plugins

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Eingebaute Formate (P0) | PNG/JPEG in `paintdotnet.dll` (`BuiltInFileTypeFactory`), Bundled AVIF/DDS/JXL/WebP − `30 §2/§3` | `MVP`: `vpaint-io` mit `image`-Crate (PNG/JPEG/WebP/BMP/GIF) | M | image-Crate, Farbraum |
| Projektformat (P0) | `.pdn` (PDN3 + XML-Header + BinaryFormatter-Allow-List) **und** moderner `IFileType`-Layerpfad − `10-core §9` | `MVP`: `.vpaint` JSON v1 (Layer als PNG-Base64) laut API-Vertrag | M | serde, PNG-Encoder |
| Layer-Save-Semantik (P1) | SaveOptions, Auto-Flatten wenn Format keine Layer kann, Metadata/ColorContext-Erhalt − `30 §2` | `MVP`: Flatten beim Speichern; Layer-Save/Options-UI `v0.2` | M | I/O, UI |
| Format-Erkennung (P1) | Framework rein **extension-basiert**, Magic-Checks in Plugins − `30 §2` | `MVP`: Endung + Magic-Sniffing (image crate) | S | I/O |
| Plugin-ABI/-Loading (P2) | `IFileTypeFactory`/`IFileType(Loader/Saver)` ABI v0/1, collectible ALC, 132 Proxies, Legacy-Shims + Mono.Cecil-IL-Transforms, **keine Sandbox** − `30 §4/§5` | `nicht` — .NET-Binärkompatibilität ist bewusst kein Ziel | L | eigene ABI-Entscheidung (WASM) |
| Effekt-/Legacy-Plugin-Shims (P3) | 22 Effekt-Loader (u. a. G'MIC, PSFilterPdn, EdHarvey), 18-Typen-Compat-Shim − `20 §2`, `30 §5` | `nicht` (bewusst; .NET-spezifisch) | L | — |
| Optionale Formate (P2) | AVIF/JXL/DDS (+ TGA/PDF via Plugins) − `30 §3` | `später`: AVIF/JXL je nach Crate-Lizenz, DDS-Import v1 | M/L | Crates (libavif/libjxl), Lizenzprüfung |

## 6. Undo/Redo

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Memento-Modell (P1) | bidirektionaler Hand-off: beide Richtungen `PerformUndo`, neuer inverser Memento, `ID`/`SeriesGuid`; Tool-/Transacted-/Compound-/Selection-Mementos − `10-core §7` | `implementiert` (MVP-Niveau): Snapshot-Liste, `record/undo/redo`, Limit 64 | M | Selection, Tools |
| Granularität/Speicher (P1) | Surface-/Bitmap-Mementos statt Voll-Dokument, Progress, Cleanup − `10-core §7` | Voll-Document-Clone je Schritt (4K×1 Layer ≈ 33 MB) → speicherkritisch | L | Surface-Storage, Kompression |
| Step-Gruppen/Serien (P2) | `BeginStepGroup`/`EndStepGroup`, Tool-Serien − `10-core §7` | `nicht` | S/M | History-Kern |
| Undo-UI/Shortcuts (P0) | Menü + History-Panel, Ctrl+Z/Y, Progress | `MVP`: Ctrl+Z/Ctrl+Shift+Z geplant; Panel `v0.2` | S | egui-UI |

## 7. UI / Settings

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Haupt-UI (P0) | WinForms + eigener D2D-Control-Stack, 7 Menüs, 36 Actions, Workspace/Rulers/Pixelgrid − `50 §1/§3` | `MVP` (Stub): egui – Top-Menü, Toolbar, Canvas, Layer-/Color-/Brush-Panel | M | eframe/egui, GpuEngine |
| Dialoge/IndirectUI (P1) | TaskDialog, 27 IndirectUI-Propery-Controls, Effekt-/Tool-Config − `50 §3` | `nicht` | M | Property-Modell, egui |
| Settings (P1) | zwei Generationen (`Settings*` + altes `AppSettings`), JSON (portable)/Registry, 12 Pages, Scope/Hive − `50 §3` | `nicht` (in-memory) | M | serde, XDG-Pfade |
| Lokalisierung (P2) | 37 Sprachen, externe `.resources`, Locale-Fallback, Theme-Suffix − `50 §4` | `nicht` | M | i18n-Crate (fluent/rust-i18n) |
| Theme/VisualStyling (P1) | Aero/Dark-Theme, DWM-Composition, skalierte Icons/Cursor − `50 §1` | `MVP`: egui Dark/Light; keine DWM-Parität | S | egui |
| Clipboard/MRU (P1) | ClipboardService/Extensions, MostRecentFiles, Drag&Drop − `50 §3` | `nicht` | S/M | arboard, Settings |

## 8. Farbmanagement

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Arbeitsfarbraum/Profile (P2) | sRGB + ICC-Dokumentprofile, `colorProfileLinear`, D2D-Farbmanagement − `10-core §4`, `20 §3` | `nicht` (nur sRGB u8) | L | lcms2, f32-Renderpfad |
| Farbwahl/Paletten (P1) | ColorPicker (RGB/HSV), ColorWheel, `PalettesService` − `50 §3` | `nicht`; nur `Rgba8`-Typ | S/M | egui, Settings |
| Effekt-Farbkontext (P2) | `GpuEffectColorContext` (WorkingSpace/SRgb/ScRgb/D2D), BufferPrecision − `20 §3` | `nicht` | M | Effekt-Framework |
| ICC-Roundtrip (P2) | ICC in `Metadata`, FileType-ColorContext − `10-core §9`, `30 §3` | `nicht` | L | I/O, Farbmanagement |

## 9. Druck / Scan

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Drucken (P2) | `Print`-Action (36 Actions), WPF/System.Printing, Page-Setup/Skalierung − `50 §3` | `nicht`; Linux-Äquivalent: **PDF-Export als MVP-Ersatz** (S), CUPS/GTK-Print `v1` (M) | M | PDF-Crate, Renderpfad |
| Scan/Acquire (P3) | WIA-Interop (`Interop.WIA.dll` im Install); RE-Berichte decken Scanner **nicht** ab → Verhalten unklar | `nicht`; optional `später` über SANE (`scanimage`/sane-rs) | L | SANE |
| Export/DPI-Pipeline (P1) | DPI/Resolution beim Speichern/Drucken − `10-core §9` | `MVP`: Pixel-Export; DPI-Metadaten `v0.2` | S | I/O |

## 10. Shell / Update (Linux-Äquivalent)

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Linux-Äquivalent + Rust-Status | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Single-Instance/IPC (P1) | `SingleInstanceManager` (Core), Mutex + Message, 3-String-Payload, 2. Instanz sendet Args und beendet sich − `05 §5` | Unix-Socket `$XDG_RUNTIME_DIR/vpaint.sock` + Args-Handoff; Rust: `nicht` → `MVP` (S/M) | S/M | vpaint-app |
| Datei-Assoziationen/Thumbnails (P2) | Registry FileAssociations + In-Proc-ShellExtension (Thumbnails in `explorer.exe`) − `40 §4` | `.desktop` + MIME-XML + `xdg-mime`; Thumbnailer (Tumbler) `v1`; Rust: `nicht` | S/M | Packaging |
| Update/Verteilung (P3) | signierter Installer via WinTrust, Manifest/Mirror, kein Self-Update-Signaturgate − `40 §5` | Flatpak/AppImage/Distro-Paket; **kein** In-App-Self-Updater (bewusst); Rust: `nicht` | S | Packaging |
| Crash-Handling/Logs (P1) | CrashManager, `pdncrash.*.log`, Neustart mit `/showCrashLog` − `05 §7` | `~/.local/state/vpaint/crash-<ts>.log` + Backtrace + Dialog; Rust: `nicht` → `MVP` Log + `v0.2` Dialog | S | tracing/log |
| Portable/Install-Modi (P2) | classic/portable/MSIX, Session-/UserFiles-Pfade − `05 §4`, `50 §3` | XDG-Pfade (`dirs`) vs. `--portable` (neben Binary); Rust: `nicht` → `v0.2` | S | Settings |

## 11. Performance

| Feature (Prio) | Paint.NET 5.2.1 (Beleg) | Rust-Status v0.1 / Ziel | Aufwand | Abhängigkeiten |
|---|---|---|---|---|
| Komposition/Frame-Pfad (P0) | GPU-D2D-Composite, ROI-Invalidierung, dedizierter Render-Thread − `20 §4/§5` | CPU `composite()` O(W·H) je Dirty-Frame; `MVP` GPU-Compositor + Dirty-Rect; Ziel 4K-Composite < 4 ms GPU | M | wgpu, egui |
| Effekte/Brush-Latenz (P1) | Tile-parallel (2^9–2^12), WorkItem-Dispatcher, Cancel − `20 §5` | Brush per Pixel single-threaded; `v0.2` rayon + Tile-Scheduler; `v1` GPU-Brush | M | Effekt-Framework, Threading |
| Undo-/Speicher (P1) | Surface-ROI/Memento-Daten statt Vollkopien − `10-core §7/§8` | Voll-Snapshots → `v0.2` Layer-Deltas/Kompression | L | History |
| Startzeit/Backend (P0) | `GetStartupTimings`, Apphost→Run − `05 §3` | egui-Start, `wgpu`/Vulkan (RADV getestet); Ziel < 300 ms + Backend-Info | S | eframe |
| GPU-Kompatibilität (P1) | D2D/D3D11, HW→WARP-Fallback − `20 §5` | wgpu Vulkan + GL-Fallback (Feature-Gate); `MVP` Device-Auswahl | S/M | wgpu |

## 2. Die fünf wichtigsten Parity-Lücken

1. **Effekt-Pipeline fehlt vollständig (P1, L).** Paint.NET liefert 2 Built-in- + 43 Legacy-CPU-
   und 60 GPU-Effekte (`20-rendering §2`); Rust hat kein Effektmodell. Das ist die größte
   funktionale Lücke und blockiert „Paint.NET-Ersatz"-Wahrnehmung. **Kleinster Schritt:**
   CPU-Effekt-Trait (In/Out-Surface, ROI, Cancel) + 3 Effekte (Invert, Brightness/Contrast,
   Gaussian Blur) mit egui-Dialog und Undo-Integration.
2. **Datei-I/O und Persistenz nicht startklar (P0, M).** `vpaint-io` ist ein Stub; ohne
   PNG/JPEG/WebP-Import/-Export und `.vpaint`-Save ist die App nicht benutzbar. Paint.NET:
   PNG/JPEG built-in, AVIF/DDS/JXL/WebP gebündelt, Layer-Save mit Auto-Flatten (`30 §2/§3`).
   **Kleinster Schritt:** `load_image`/`save_image` (PNG/JPEG/WebP/BMP/GIF) + `.vpaint` v1
   inkl. Layer und Selection, Größen-/Byte-Budget wie API-Vertrag.
3. **GPU-Compositor/Anzeige steckt im Stub (P0, M).** Ohne `GpuEngine::composite` zeigt die App
   kein Bild; CPU-Composite ist nur Referenz. Paint.NET nutzt GPU-D2D mit ROI/Tiles
   (`20 §4/§5`). **Kleinster Schritt:** wgpu-Compositor (Layer-Texturen, `blend.wgsl`,
   `Rgba8UnormSrgb`-Display-Target) + egui-Texture-Registrierung + Dirty-Flag-Upload.
4. **Selection-/History-Engine ist MVP, nicht Paint.NET-tauglich (P1, M/L).** Rust: Byte-Maske
   ohne Combine/Transform, Undo als Voll-Dokument-Snapshot (33 MB/4K-Layer/Schritt); Paint.NET:
   Geometrie-Selection mit 24 Caches, Combine/Interim-Transform, Memento-Hand-off, Step-Groups
   (`10-core §6/§7`). **Kleinster Schritt:** Combine-Modi (Sub/Intersect/Xor) + Delta-History
   (Layer-/Tile-Snapshots, Compression) vor dem Tool-Ausbau.
5. **Tool-/UI-Breite und App-Umgebung (P1/P2, L).** Rust: 7 Tools (Brush/Eraser/RectSel/
   EllipseSel/Move/Fill/Eyedropper) vs. Paint.NET-Palette inkl. Shapes/Text/Clone/Lasso/
   MagicWand/Gradient/Crop; keine Settings-Persistenz, Lokalisierung, Clipboard/MRU,
   Single-Instance, Crash-Dialog. **Kleinster Schritt:** Tool-Trait + 4 fehlende Kern-Tools
   (Lasso, MagicWand, Gradient, Line/Shape) und JSON-Settings mit XDG-Pfaden.

Nicht in den Top 5 (bewusst später): Farbmanagement (ICC), Drucken, Datei-Assoziationen/
Thumbnailer, Plugin-ABI — hoher Aufwand, geringer MVP-Hebel (Details §4/§7/§9/§10).

## 3. Roadmap MVP → v0.2 → v1.0

| Phase | Umfang (priorisiert) | Exit-Kriterien |
|---|---|---|
| **MVP / v0.1** (2–3 Wochen, Swarm läuft) | P0-Zeilen: GPU-Compositor + egui-Canvas; 7 Tools inkl. Selection/Move/Fill/Eyedropper; 8 Blend-Modi; Rect/Ellipse-Selection mit Coverage; Undo/Redo (Snapshot, 64); PNG/JPEG/WebP/BMP/GIF + `.vpaint`; Layer-Panel/Color/Brush; Ctrl+Z/Y/S; Backend-Info; Headless-GPU-Check | App startet, Bild öffnen → malen → speichern; `cargo check/test --workspace` grün; CPU-/GPU-Composite konsistent (Referenztest); ein 4K-Bild flüssig darstellbar |
| **v0.2** (6–8 Wochen) | Selection v2 (Combine, Feather, Move/Scale, Clip), restliche Blend-Modi + GPU-Parität, Tool-Trait + Lasso/MagicWand/Gradient/Line/Shape/Move-Pixels, CPU-Effekt-Framework + 10–15 Effekte, Tiling/rayon, Delta-Undo + Step-Groups, Layer-Merge/Import, Settings-JSON/XDG/Portable, Clipboard/MRU, Single-Instance-Socket, Crash-Log/Dialog, DPI/ICC-Passthrough | 10–15 Effekte mit Vorschau/Apply/Cancel; Undo speichert < 25 % des Vollbilds; 4K-Composite < 4 ms GPU, Brush-Latenz < 16 ms; alle Kern-Tools vorhanden; Settings überleben Neustart |
| **v1.0** (4–6 Monate) | GPU-Compute-Effekte (wgpu, ~30 Effekte aus der 60er-Liste), Text-Tool (cosmic-text), Farbmanagement (lcms2 + linearer Arbeitsraum), PDF-Export/Drucken, Plugin-ABI (WASM-Sandbox statt .NET), Lokalisierung, Thumbnailer/MIME-Integration, Package-Formate (Flatpak/AppImage), Performance-Härtung | Parität bei Kern-Workflows (Layer/Dokument/Selection/Undo/Effekte/Dateien/UI) mit dokumentierter Abweichungsliste; Plugin-ABI stabil; reproduzierbare Benchmarks |
| **v1.x / später** | AVIF/JXL/DDS, SANE-Scan, Animation/PSD-Import, GPU-Tile-History, Farbprofile-UI | je nach Nutzerbedarf |
| **Bewusst nicht** | .NET-/WinForms-Plugin-Binärkompatibilität, IL-Transforms/Cecil, BinaryFormatter/`.pdn`-**Export** (Import optional), Windows-Registry/ShellExtension/MSIX, In-App-Selbstupdate mit WinTrust, D2D/DirectWrite-Parität, WPF-Controls | in §4 begründet |

## 4. Bewusste Nicht-Ziele (Design-Entscheidungen)

| Nicht-Ziel | Begründung |
|---|---|
| Paint.NET-Plugin-Binärkompatibilität (.NET/CIL, ALC, Mono.Cecil-Transforms) | `30 §4/§5`: ABI + IL-Transforms + 132 Proxies sind .NET-spezifisch; Portierung wäre ein eigener Runtime-Layer. Stattdessen eigene ABI (WASM bevorzugt, sandboxbar). |
| `.pdn`-Export (BinaryFormatter, PDN3-Header) | `10-core §9`: sicherheitskritischer Legacy-Serialisierer; Import als Nice-to-have, Export nicht nötig. Eigenes `.vpaint`-Format. |
| Windows-Shell-Extension/MSIX/Registry | `40 §4`, `50 §3`: OS-spezifisch; Linux nutzt .desktop/MIME/Thumbnailer bzw. XDG. |
| In-App-Selbstupdate mit Signaturkette | `40 §5`: WinTrust/Manifest-Modell nicht portierbar; Linux-Verteilung über Flatpak/AppImage/Distro. |
| D2D1-Pixel-Shader-/DirectWrite-Parität | `20 §4/§6`: durch wgpu-Compute bzw. cosmic-text ersetzt; keine 1:1-Portierung. |
| WIA-Scanner | Nische; Linux-SANE-Anbindung erst bei Bedarf (`später`), Scanner nicht im MVP. |

## 5. Annahmen, Risiken, offene Fragen

**Annahmen:** GPU-Pfad = wgpu 24 (Vulkan primär, GL-Fallback); UI = egui/eframe 0.31; Bilder
intern RGBA8 **straight** sRGB (wie `Rgba8` in `vpaint-core`); `.vpaint` v1 = JSON + PNG-Layer;
Plugin-ABI-Entscheidung fällt in v1.0 (WASM vs. native Rust-Dylib).

**Risiken:** (a) `image`-Crate deckt AVIF/JXL nicht ab → Lizenz-/Crate-Prüfung nötig;
(b) egui-Canvas skaliert bei 4K/8K nur mit Texture-Limit-/Zoom-Trick sauber (Canvas-Virtualisierung
nötig); (c) Voll-Snapshot-Undo sprengt bei großen Dokumenten den RAM (Lücke 4);
(d) straight-Alpha-CPU-Blend vs. prämultiplizierte GPU-Texturen → klare Konvertierungsregel nötig;
(e) Text/Shaping ist ein eigenes großes Paket (v1.0, nicht MVP); (f) Farbtiefe u8 reicht für
8-Bit-Workflows, lineare 16-Bit/Farbmanagement erst v1.0; (g) Performance-Ziele nur mit
Benchmark-Harness (`scripts/`) belastbar, das noch fehlt.

**Offene Fragen an den Lead:** (1) MVP-Formatumfang fix (PNG/JPEG/WebP + `.vpaint`, oder auch
BMP/GIF/TGA)? (2) Plugin-Strategie: WASM-Sandbox (Sicherheit/Portabilität) vs. native Rust-ABI
(Performance) — jetzt entscheiden oder v1.0? (3) Ist PDF-Export als Druck-MVP-Ersatz akzeptiert?
(4) Wird Lokalisierung/Theme für v0.2 oder erst v1.0 gebraucht? (5) Single-Instance im MVP nötig
oder v0.2? (6) Soll `.pdn`-Import (nur lesen) in v0.2 angeboten werden?

**Methodik-Hinweis:** Paint.NET-Verhalten stammt ausschließlich aus den statischen RE-Berichten
(Tokens/Artefakt-IDs dort); nicht enumerierte Details (z. B. vollständige Blend-/Tool-Listen)
sind als solche markiert. Keine Ausführung, kein Netzwerk, keine Änderung an `paintdotnet`-Zielen;
durch mich wurde im Workspace ausschließlich diese Matrix-Datei geschrieben (andere Worker-Dateien unberührt).

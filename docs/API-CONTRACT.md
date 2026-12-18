# API-Vertrag für den ersten Swarm

Dieser Vertrag ist verbindlich, damit `gpu-dev`, `io-dev` und `ui-dev` parallel
kompilierbaren Code liefern können. Der Lead integriert und darf Signaturen nur
nach Absprache ändern.

## vpaint-core (öffentlich)

```rust
pub struct Rgba8 { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }
pub enum BlendMode { Normal, Multiply, Screen, Overlay, Darken, Lighten, Difference, Add }
pub struct Point { pub x: i32, pub y: i32 }
pub struct Rect { pub x: i32, pub y: i32, pub width: u32, pub height: u32 }
pub struct Surface { /* width,height,pixels */ }
impl Surface {
    pub fn new(width: u32, height: u32, fill: Rgba8) -> Self;
    pub fn transparent(width: u32, height: u32) -> Self;
    pub fn from_pixels(width: u32, height: u32, pixels: Vec<Rgba8>) -> Option<Self>;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
    pub fn pixels(&self) -> &[Rgba8];
    pub fn pixels_mut(&mut self) -> &mut [Rgba8];
    pub fn as_bytes(&self) -> &[u8];
    pub fn get(&self, p: Point) -> Option<Rgba8>;
    pub fn set(&mut self, p: Point, color: Rgba8) -> bool;
    pub fn fill(&mut self, color: Rgba8);
}
pub struct Layer { pub id: u64, pub name: String, pub visible: bool, pub opacity: f32, pub blend_mode: BlendMode, pub surface: Surface }
impl Layer { pub fn new(id: u64, name: impl Into<String>, surface: Surface) -> Self; }
pub struct Selection { /* mask */ }
impl Selection { pub fn rectangle(w,h,rect)->Self; pub fn ellipse(w,h,rect)->Self; pub fn coverage(&self,p:Point)->u8; }
pub struct Document { /* ... */ }
impl Document {
    pub fn new(width: u32, height: u32) -> Self;
    pub fn from_surface(surface: Surface, name: impl Into<String>) -> Self;
    pub fn from_layers(w: u32, h: u32, name: impl Into<String>, layers: Vec<Layer>) -> Option<Self>;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
    pub fn layers(&self) -> &[Layer];
    pub fn active_layer(&self) -> &Layer;
    pub fn active_layer_mut(&mut self) -> &mut Layer;
    pub fn add_layer(&mut self, name: impl Into<String>) -> usize;
    pub fn remove_layer(&mut self, index: usize) -> bool;
    pub fn duplicate_layer(&mut self, index: usize) -> Option<usize>;
    pub fn move_layer(&mut self, from: usize, to: usize) -> bool;
    pub fn composite(&self) -> Surface;
    pub fn flatten(&mut self);
    pub fn selection(&self) -> Option<&Selection>;
    pub fn set_selection(&mut self, selection: Option<Selection>);
    pub fn snapshot(&self) -> DocumentSnapshot;
    pub fn restore(&mut self, snapshot: DocumentSnapshot);
}
pub struct History { /* ... */ }
impl History {
    pub fn new(limit: usize) -> Self;
    pub fn record(&mut self, before: DocumentSnapshot);
    pub fn undo(&mut self, current: &Document) -> Option<DocumentSnapshot>;
    pub fn redo(&mut self, current: &Document) -> Option<DocumentSnapshot>;
    pub fn can_undo(&self) -> bool;
    pub fn can_redo(&self) -> bool;
}
pub fn paint_line(surface: &mut Surface, selection: Option<&Selection>, color: Rgba8, settings: &BrushSettings, kind: BrushKind, from: Point, to: Point);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResampleFilter { Nearest, Bilinear }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasAnchor {
    TopLeft, Top, TopRight,
    Left, Center, Right,
    BottomLeft, Bottom, BottomRight,
}

impl Document {
    /// Merge layer `index` (upper) over layer `index - 1` (lower); `false` at bottom.
    pub fn merge_down(&mut self, index: usize) -> bool;
    /// Crop every layer to `rect` (clipped to the document); selection is cleared.
    pub fn crop(&mut self, rect: Rect) -> bool;
    /// Crop to the current selection bounds; returns false without a selection.
    pub fn crop_to_selection(&mut self) -> bool;
    pub fn rotate_90_cw(&mut self) -> bool;
    pub fn rotate_90_ccw(&mut self) -> bool;
    pub fn flip_horizontal(&mut self) -> bool;
    pub fn flip_vertical(&mut self) -> bool;
    pub fn resize_image(&mut self, width: u32, height: u32, filter: ResampleFilter) -> bool;
    /// Change the canvas size, keeping existing pixels at `anchor`.
    pub fn resize_canvas_anchored(&mut self, width: u32, height: u32, anchor: CanvasAnchor) -> bool;
    /// Same as `resize_canvas_anchored`, but new pixels use `fill` instead of transparent.
    pub fn resize_canvas_anchored_with_fill(&mut self, width: u32, height: u32, anchor: CanvasAnchor, fill: Rgba8) -> bool;
    /// Arbitrary-angle rotation (degrees, clockwise positive), expanding the
    /// canvas to the rotated bounds; transparent outside. Multiples of 90 use
    /// exact pixel permutations.
    pub fn rotate(&mut self, degrees: f32) -> bool;
    /// Rotate only the active bitmap layer around its center, keeping document size.
    pub fn rotate_active_layer(&mut self, degrees: f32) -> bool;
    pub fn flip_active_layer_horizontal(&mut self) -> bool;
    pub fn flip_active_layer_vertical(&mut self) -> bool;
}

pub enum EffectSpec {
    Invert,
    Grayscale,
    BrightnessContrast { brightness: f32, contrast: f32 },
    Sepia,
    GaussianBlur { radius: f32 },
    Levels { black: f32, white: f32, gamma: f32 },
    Posterize { levels: u32 },
    /// Block-average RGB with `size`×`size` blocks (2..=64); alpha preserved.
    Pixelate { size: u32 },
    /// Sobel edge magnitude on Rec.601 luma; `strength` 0..=4; alpha preserved.
    EdgeDetect { strength: f32 },
    /// Black/white split at `level` (0..=1) of Rec.601 luma; alpha preserved.
    Threshold { level: f32 },
    /// Deterministic additive RGB noise; `amount` 0..=1, monochrome optionally
    /// uses one hash value for R/G/B. Alpha preserved.
    Noise { amount: f32, monochrome: bool },
    /// 3×3 sharpen kernel blended by `amount` 0..=2; alpha preserved.
    Sharpen { amount: f32 },
    /// 3×3 emboss on Rec.601 luma, centered at 0.5, blended by `amount` 0..=2;
    /// alpha preserved.
    Emboss { amount: f32 },
}
impl EffectSpec {
    pub fn label(&self) -> &'static str;
}
/// Pointwise CPU reference (full surface, no mask).
pub fn apply_effect(input: &Surface, spec: &EffectSpec) -> Surface;
/// Masked composition of an effect result over the original surface.
pub fn apply_masked(base: &Surface, effected: &Surface, selection: Option<&Selection>) -> Surface;

/// Selection combination modes used by the selection tools.
pub enum SelectionCombineMode { Replace, Add, Subtract, Intersect, Xor }
impl Selection {
    pub fn combine(&mut self, other: &Selection, mode: SelectionCombineMode);
    /// Soften the mask edge with a separable Gaussian; radius 0 = identity.
    pub fn feather(&self, radius: f32) -> Selection;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MagicWandOptions { Contiguous, Global }
/// Color-keyed selection from `surface[seed]`; tolerance is max per-channel
/// distance in 0..=255 (including alpha). `Contiguous` uses 4-neighbour flood fill.
pub fn magic_wand(
    surface: &Surface,
    seed: Point,
    tolerance: u8,
    options: MagicWandOptions,
) -> Selection;
```

## vpaint-gpu

```rust
pub struct GpuEngine { /* owns device-dependent state */ }
impl GpuEngine {
    /// `device`/`queue` come from eframe's `RenderState` (Arc).
    pub fn new(device: std::sync::Arc<wgpu::Device>, queue: std::sync::Arc<wgpu::Queue>) -> Result<Self, GpuError>;
    /// Uploads all visible layers and composites them on the GPU.
    /// Returns the sRGB display texture view for egui registration.
    pub fn composite(&mut self, doc: &vpaint_core::Document) -> &wgpu::TextureView;
    pub fn display_view(&self) -> &wgpu::TextureView;
    pub fn size(&self) -> (u32, u32);
    pub fn backend_info(&self) -> String;
    /// Apply a pointwise effect on the GPU and read the result back into a
    /// CPU Surface (the CPU stays the source of truth).
    pub fn apply_effect(
        &mut self,
        input: &vpaint_core::Surface,
        spec: &vpaint_core::EffectSpec,
    ) -> Result<vpaint_core::Surface, GpuError>;
}
```

Die Display-Textur muss `wgpu::TextureFormat::Rgba8UnormSrgb` sein (egui-Anforderung).
`composite` darf bei Größenänderung interne Texturen neu anlegen. Fehler beim
Erzeugen der Pipeline werden als `GpuError` zurückgegeben; die App zeigt sie an.

## vpaint-io

```rust
pub fn load_image(path: &std::path::Path) -> anyhow::Result<vpaint_core::Document>;
pub fn save_image(doc: &vpaint_core::Document, path: &std::path::Path) -> anyhow::Result<()>;
pub fn load_project(path: &std::path::Path) -> anyhow::Result<vpaint_core::Document>;
pub fn save_project(doc: &vpaint_core::Document, path: &std::path::Path) -> anyhow::Result<()>;
```

`.vpaint` ist eine einzelne JSON-Datei: Schema `{version:1,width,height,name,layers:[{id,name,visible,opacity,blend_mode,png_base64}]}`.
Max. Bildgröße 16384×16384, max. 512 MB dekodierte Pixel.

## vpaint-app (UI)

- `EditorApp::new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self`
- `impl eframe::App for EditorApp`
- Tools: Brush, Eraser, RectSelect, EllipseSelect, Move, Fill, Eyedropper.
- Tastatur: B/E/M/F/I, Ctrl+Z/Ctrl+Shift+Z, Ctrl+S, Delete.
- UI: Top-Menü, linke Toolbar, rechte Layer-/Color-/Brush-Seite, zentrale Canvas.
- Canvas nutzt `egui::Image` mit der von `GpuEngine` registrierten Texture-ID.
- Jede Dokumentmutation: `history.record(before)` vorher; `dirty=true`.

## Build/Test

```bash
cargo check --workspace
cargo test --workspace
cargo run -p vpaint-app
scripts/headless-gpu-check.sh
```

## Shapes/Text (additiv, v0.3)

`Tool` wird um `RectangleShape`, `EllipseShape`, `LineShape`, `Text` erweitert
(Shortcuts U/O/L/T). Neue Core-Helfer:

```rust
pub enum ShapeStyle { Filled, Outline }
pub struct ShapeOptions { pub style: ShapeStyle, pub stroke_width: f32 }
pub fn paint_rect(surface: &mut Surface, selection: Option<&Selection>,
                  rect: Rect, color: Rgba8, options: ShapeOptions);
pub fn paint_ellipse(surface: &mut Surface, selection: Option<&Selection>,
                     rect: Rect, color: Rgba8, options: ShapeOptions);
pub fn paint_line_shape(surface: &mut Surface, selection: Option<&Selection>,
                        from: Point, to: Point, color: Rgba8, width: f32);
```

Alle Helfer: straight alpha, BlendMode::Normal, Selection-Coverage, AA-Ränder,
Clipping am Surface. Text wird in der App mit `fontdue` + eingebettetem
`assets/DejaVuSans.ttf` rasterisiert und über `blend_over` in die aktive Ebene
gestempelt; `TextParams` (text, size, color) lebt in der App.

## Layer Groups (additiv, v0.4, eine Ebene)

`Layer` erhält `children: Vec<Layer>`; `Layer::group(id, name, w, h, children)`
erzeugt eine Gruppe mit transparentem eigener Surface. Kinder sind Bitmap-Layer
(keine verschachtelten Gruppen in v0.4). Eigene Gruppen-Metadaten
(visible/opacity/blend_mode) wirken auf das kompositierte Kind-Ergebnis.

`Document`:
- `active_path() -> &[usize]` (`[top]` oder `[top, child]`), `set_active_path(&[usize])`.
- `active_layer()`/`active_layer_mut()` lösen den Pfad auf; `active_index()` bleibt `path[0]`.
- `add_group(name)`, `group_layer(index,name)` (Top-Level-Layer in Gruppe wrappen),
  `ungroup(index)`, `move_layer_into_group(layer_index, group_index)`,
  `add_layer_to_group(group_index,name)`, `total_layer_count()`.
- `composite()` rekursiert Gruppen; `render_layers() -> Vec<Layer>` liefert die
  flache Renderliste (Gruppen auf CPU zu einer synthetischen Bitmap komponiert,
  Gruppen-Opacity/Blend bleibt als Layer-Metadatum).
- `resize_image`/`crop`/`rotate`/`flip`/`resize_canvas` rekursieren in Kinder.
- `merge_down` arbeitet auf Top-Level; eine Gruppe wird dabei zu ihrem
  komponierten Bitmap reduziert.

**Projektformat v2:** `layers`-Einträge haben `kind:"layer"` (surface) oder
`kind:"group"` mit `children`; v1 (flaches Array) wird weiter geladen.

## Gradient Tool (additiv, v0.5)

```rust
pub enum GradientKind { Linear, Radial }
pub struct GradientOptions { pub kind: GradientKind, pub start: Rgba8, pub end: Rgba8 }
pub fn paint_gradient(surface: &mut Surface, selection: Option<&Selection>,
                      from: Point, to: Point, options: GradientOptions);
```

- Linear: Projektion auf `from -> to`, `t` clamp 0..1, Farb-Lerp start->end
- Radial: `t = |p - from| / |to - from|`, clamp 0..1
- `from == to`: Füllung mit `start`
- straight alpha, Selection-Coverage multipliziert Alpha, Clipping
- `Tool::Gradient` mit Shortcut `G` (Tool-Enum erweitern)

## Curves (additiv, v0.8)

```rust
EffectSpec::Curves { points: [u8; 5] }   // y-Werte an x = 0, 64, 128, 192, 255
```

- 5 Kontrollpunkte, y 0..=255; Identität = `[0, 64, 128, 192, 255]`
- 256er-LUT: piecewise lineare Interpolation zwischen den Kontrollpunkten,
  Endpunkte konstant; Alpha byte-identisch
- CPU und GPU laden dieselbe LUT → bit-exakt
- UI: Kurvengraph mit 5 ziehbaren Punkten, Vorschau, Reset/Anwenden/Abbrechen

## Glow (additiv, v0.9)

```rust
EffectSpec::Glow { radius: f32, intensity: f32 }
```

- `radius` clamp 0..=64 (NaN→0), `intensity` clamp 0..=4 (NaN→1)
- CPU: Gauß-Blur der RGB-Kanäle (bestehender Kernel), dann Screen-Blend:
  `c' = 1 − (1 − c)·(1 − glow·intensity)`, clamp; Alpha byte-identisch
- `intensity <= 0` oder `radius <= 0` = Identität
- GPU: Blur-Pass + Screen-Combine-Pass; CPU/GPU-Parität ≤2 LSB
- UI: Dialog mit Radius/Intensität, EffectPreview

## Clone Stamp (additiv, v1.2)

```rust
Tool::CloneStamp  // Shortcut S, Tool::COUNT = 15
pub fn clone_stamp(surface: &mut Surface, selection: Option<&Selection>,
                   source: &Surface, offset: Point,
                   settings: &BrushSettings, center: Point) -> Option<Rect>;
pub fn clone_line(surface: &mut Surface, selection: Option<&Selection>,
                  source: &Surface, offset: Point,
                  settings: &BrushSettings, from: Point, to: Point) -> Option<Rect>;
```

- Sample `source[center + offset]` (out of bounds → skip); stamp with the normal
  brush falloff/opacity/selection coverage, Normal blending, source alpha respected.
- `offset` = source anchor − first destination point; UI sets it via Alt+click.
- Source surface is the active layer snapshot at stroke start; no feedback.

## Oil Paint (Stylize, additiv, v1.3)

```rust
EffectSpec::OilPaint { brush_size: u32 }   // mode 15, COUNT = 16
```

- `brush_size` clamp 1..=8 (NaN/0→1); Fenster `(2r+1)²` (r = brush_size)
- Kuwahara: vier Quadranten (TL/TR/BL/BR) um das Pixel; pro Quadrant Mittelwert
  und Varianz der Rec.601-Luma; Ausgabe = RGB-Mittelwert des Quadranten mit
  **kleinster Varianz**; Alpha byte-identisch; edge-repeat
- Identity nur bei brush_size 0 (wird auf 1 geklemmt, also nie Identity)
- CPU/GPU-Parität ≤2 LSB
- UI: „Ölfarbe…“-Dialog mit Pinselgröße 1–8, EffectPreview

## Motion Blur / Pencil Sketch (additiv, v1.5)

```rust
EffectSpec::MotionBlur { distance: f32, angle: f32 }  // mode 16
EffectSpec::PencilSketch { strength: f32 }            // mode 17, COUNT = 18
```

- MotionBlur: distance 0..=64 (NaN→0), angle Grad (NaN→0), Richtung
  `(cos, sin)`, ganzzahlige Taps `-d..=d` mit `d = round(distance)`, RGB-Mittel,
  edge-repeat, Alpha byte-identisch; Identity distance<0.5
- PencilSketch: Sobel-Magnitude auf Rec.601-Luma (edge-repeat), `edge = clamp(mag/4 *
  strength,0..1)`, Ausgabe `255*(1-edge)` auf RGB, Alpha byte-identisch; strength
  0..=4 (NaN→1), nie Identity
- CPU/GPU-Parität ≤2 LSB

## Selection/Clipboard-Polish (additiv, v1.6)

```rust
impl Selection {
    /// `255 - coverage` per pixel.
    pub fn inverted(&self) -> Selection;
}
impl Document {
    pub fn select_all(&mut self);          // existiert
    pub fn invert_selection(&mut self) -> bool;
}
```

- UI: **Strg+A** Auswahl alles, **Strg+I** Auswahl invertieren, **Esc** aufheben
- Clipboard: **Ctrl+Shift+C** „Kopiert zusammengefügt“ (Composite statt aktive
  Ebene, Selection-Bounds/Coverage); Paste unverändert.

## History-Labels (additiv, v1.8)

```rust
impl History {
    pub fn record_labeled(&mut self, before: DocumentSnapshot, label: impl Into<String>);
    pub fn undo_label(&self) -> Option<&str>;
    pub fn redo_label(&self) -> Option<&str>;
    pub fn undo_labels(&self) -> impl Iterator<Item = &str>; // neueste zuerst
    pub fn redo_labels(&self) -> impl Iterator<Item = &str>;
}
```

- `record` bleibt kompatibel (Label „Änderung“/None)
- App übergibt sprechende Labels (Pinselstrich, Füllen, Effekt: X, Auswahl,
  Ebene, Bild, Einfügen, Import …)
- UI: Panel „Verlauf“ zeigt Undo-/Redo-Einträge; Klick auf Undo-Eintrag führt
  entsprechend viele Undo-Schritte aus (bis zu diesem Zustand), Redo analog.

## Hue/Saturation (additiv, v1.9)

```rust
EffectSpec::HueSaturation { hue: f32, saturation: f32, lightness: f32 } // mode 18
```

- `hue` Grad −180..=180 (NaN→0), `saturation`/`lightness` −1..=1 (NaN→0)
- RGB→HSL (sRGB-kodierte Werte), `h += hue` (wrap 360), `s = clamp(s+saturation)`,
  `l = clamp(l+lightness)`, HSL→RGB; Alpha byte-identisch
- Identity: alle drei 0
- CPU/GPU-Parität ≤2 LSB
- UI: „Farbton/Sättigung…“ mit drei Slidern, EffectPreview

## PDF-Export (additiv, v1.10)

```rust
pub enum PdfPageSize { A4, Letter, ImageSize }
pub struct PdfOptions { pub page: PdfPageSize, pub margin_pt: f32 }
pub fn save_pdf(doc: &Document, path: &Path, options: PdfOptions) -> anyhow::Result<()>;
```

- Ein-Seiten-PDF (PDF 1.4), RGB-Bild als FlateDecode-XObject, weißer Hintergrund
- A4/Letter mit Rand, Bild proportional eingepasst; ImageSize = Seitenmaß =
  Bildmaß in Punkten (1 px = 1 pt)
- Composite (sichtbare Ebenen) wird eingebettet, Alpha über Weiß
- Atomar (Temp + Rename); gültige xref/Trailer; keine externen Tools

## Layer Rotate/Zoom (additiv, v1.11)

```rust
impl Document {
    /// Combined rotate+uniform scale of the active bitmap layer around its
    /// centre, keeping the document size. Bilinear, premultiplied, transparent
    /// outside; groups -> false; angle NaN->0, scale clamp 0.01..=16 NaN->1;
    /// identity (angle 0 and scale 1) -> false.
    pub fn transform_active_layer(&mut self, angle_degrees: f32, scale: f32) -> bool;
}
```

UI: Ebene → „Ebene drehen/skalieren…“ mit Winkel −180..180 und Skalierung
0.1..4, Reset/Anwenden/Abbrechen/Esc, ein History-Schritt.

## Settings/Checkerboard (UI-only, v1.12)

`PersistedSettings` erhält:
- `undo_limit: usize` (Default 64, clamp 1..=256; `History::set_limit`)
- `checkerboard: bool` (Default true)
- `checker_size: u32` (Default 8, clamp 4..=64)

UI: **Bearbeiten → Einstellungen…** mit Undo-Limit, Checkerboard-Toggle/Größe,
GPU-Backend-Info, Reset. Canvas zeichnet bei transparenten Bereichen ein
Schachbrett.

## JXL über libjxl-CLI (optional, v1.13)

- `load_image` erkennt `.jxl`/Content-Detection? JXL Magic ist schwach; primär Endung
  `.jxl`; Decode über `djxl` nach temporärem PNG, dann normaler PNG-Loader.
- `save_image` mit `.jxl` encoded Composite über `cjxl` (Default-Qualität 90),
  temporäres PNG/JXL + atomarer Rename.
- Fehlt das Tool (`djxl`/`cjxl`), klare `IoError`-Meldung; andere Formate
  unabhängig davon.
- Keine externen Tools für PNG/JPEG/...; JXL ist optional (libjxl-tools).

## Layer-Thumbnails (UI-only, v1.14)

- Ebenen-Panel zeigt pro Zeile ein Thumbnail der Layer-Surface (bei Gruppen das
  synthetische `render_layers()`-Composite).
- Thumbnail max. 48×48 px, Seitenverhältnis erhalten, bilinear skaliert.
- Cache pro `LayerId` in `egui::TextureHandle`; Refresh nur bei `gpu_dirty`
  (bzw. nach Laden/Neuem Dokument); veraltete IDs werden entfernt.
- `LayerTreeRow` erhält die `LayerId` für die Zuordnung.

## AVIF-Export über avifenc (optional, v1.15)

- `save_image` mit `.avif`: Composite → temporäres PNG → `avifenc -q 90 --qalpha 100`
  → atomarer Rename; Temp-Cleanup.
- Import bleibt über `image`/`avif-native` (DDS/AVIF-Decode).
- Fehlt `avifenc`, klare `IoError`-Meldung (analog JXL); andere Formate unberührt.
- Alpha verlustfrei (qalpha 100), RGB q90-Toleranzen.

## Text-Formatierung (UI-only, v1.16)

- `TextStyle { bold: bool, italic: bool }` wählt zwischen eingebetteten
  DejaVuSans-Regular/Bold/Oblique/BoldOblique (`assets/`).
- `TextAlign { Left, Center, Right }`; mehrzeiliges Layout richtet jede Zeile an
  der Textposition aus; Zeilenabstand aus Font-Metriken.
- `TextParams` erhält `bold`, `italic`, `align`; Dialog-Checkboxen + Ausrichtung.
- Rendering weiterhin Glyph-Coverage × Selection × Alpha, blend_over.

## Move Selected Pixels (UI, v1.17)

- Move-Werkzeug mit aktiver Auswahl: nur die ausgewählten Pixel der aktiven
  Bitmap-Ebene werden verschoben; der Rest bleibt stehen.
- Lift: ausgewählte Pixel (Alpha × Selection-Coverage) in eine Floating-Surface,
  Quelle um Coverage reduziert; Selection wird mitverschoben.
- Drag: Base + Floating am Offset neu komponieren; Release committet, ein
  History-Schritt, GPU dirty. Ohne Auswahl bleibt das bisherige Ebenen-Verschieben.
- Gruppen-Auswahl blockt wie bisher; leere Auswahl = Ebenen-Verschieben.

## Erweiterte Farbwahl (UI-only, v1.18)

- Farb-Panel: zusätzlich **HSV-Slider** (H 0–360, S/V 0–100), **Hex-Feld**
  `#RRGGBB`/`RRGGBB` (+ Alpha separat) und **Standardpalette** (24 Farben).
- Hex-Parsing case-insensitiv, optional `#`, 3-stellige Kurzform wird akzeptiert
  (auf 6 Stellen expandiert); ungültige Eingabe bleibt ohne Änderung.
- HSV↔RGB-Referenz: H in Grad, S/V 0..1; Grau hat H=0.
- Primär- und Sekundärfarbe nutzen denselben Picker; Palette setzt Primär,
  Rechtsklick/Modifier setzt Sekundär.

## GPU-Layer-Cache (Performance, v1.19)

`GpuEngine::composite` cached Layer-Texturen pro `LayerId` + Inhalts-Signatur
(FNV-1a über die Surface-Bytes) für `doc.render_layers()`:
- unveränderte Layer werden nicht erneut hochgeladen,
- geänderte Layer (neue Signatur/Größe) werden neu hochgeladen,
- entfernte Layer-IDs werden aus dem Cache entfernt,
- Dokumentgrößenwechsel leert den Cache,
- Ergebnis/Rendering bleibt bit-identisch zur bisherigen Komposition.
`GpuEngine::last_layer_uploads()` liefert die Upload-Zahl des letzten
`composite`-Aufrufs (für Tests/Metriken).

## Dirty-Rect-Uploads (Performance, v1.20)

```rust
pub struct PartialUpload { pub layer_id: LayerId, pub rect: Rect }
GpuEngine::composite_with_partial(&mut self, doc: &Document, partial: Option<PartialUpload>)
```

- Nur für die aktive Bitmap-Ebene (Top-Level), deren Surface sich innerhalb
  `rect` geändert hat: bestehende Layer-Textur wird nur im Rect aktualisiert,
  Cache-Signatur wird auf den aktuellen Surface-Stand gesetzt.
- Kein Cache/ungültige layer_id/Gruppe/Größenwechsel → normaler Full-Upload.
- `composite(doc)` bleibt als Wrapper (`partial=None`) erhalten.
- `GpuEngine::last_upload_bytes()` für Tests/Metriken.
- UI: Pinsel-/Radierer-/Kopierstempel-Segmente liefern dirty Rects; alle anderen
  Mutationen setzen `partial=None`.

## Grid und Lineale (UI-only, v1.21)

- `PersistedSettings`: `show_grid: bool` (Default false), `grid_size: u32`
  (Default 32, clamp 4..=256), `show_rulers: bool` (Default true).
- Grid: Linien im Dokumentraster (`grid_size` px, zoom-skaliert), an der
  Dokument-Origin verankert, auf die Bildfläche geclippt, halbtransparent.
- Lineale: 18-px-Bänder oben/links im Canvas, Ticks in Dokumentpixeln,
  Labels alle `50 * 10^k` px (zoomabhängig), Mauspositions-Marker.
- Einstellungen-Dialog erweitert; Canvas-Zeichnung unabhängig von Bilddaten.

## Linux-Packaging (v1.22)

- `packaging/vpaint.desktop` (Exec `vpaint %F`, MIME `image/png;...;application/x-vpaint`),
  `packaging/vpaint-mime.xml` (`application/x-vpaint` mit Magic/Glob `*.vpaint`),
  `assets/vpaint.svg` Icon.
- `scripts/install-local.sh [--uninstall]`: User-Install unter `$PREFIX`
  (Default `$HOME/.local`), Binary + Desktop + Icon + MIME, Desktop-Datenbank/
  Icon-Cache best-effort; Uninstall entfernt genau diese Dateien.
- README-Abschnitt „Linux-Installation“; keine Root-Rechte.

## DPI / Auflösung (v1.23)

```rust
impl Document {
    pub fn dpi(&self) -> (f32, f32);
    pub fn dpi_x(&self) -> f32;
    pub fn dpi_y(&self) -> f32;
    pub fn set_dpi(&mut self, x: f32, y: f32); // clamp 1..=1000, NaN -> 96
}
pub fn Document::new_with_dpi(width, height, dpi_x, dpi_y) -> Self;
```

- Default 96×96; `from_surface`/`from_layers` behalten 96, `Document::new` 96.
- `DocumentSnapshot`/Restore inkl. DPI.
- `.vpaint` v2: optionale `dpi_x`/`dpi_y` (Default 96); v1 bleibt ladbar.
- UI: Neues-Dokument-Dialog DPI-Felder; Bild-skalieren-Dialog zeigt/setzt DPI;
  Statusbar zeigt DPI. PDF bleibt bei 1 px = 1 pt für `ImageSize`.
- Tests: Defaults/Clamp/NaN/Snapshot/Projekt-Roundtrip/UI-Dialogparameter.

## ICC-Farbmanagement (v1.24)

Neue Crate `vpaint-color` (dynamisches Laden von `liblcms2.so.2`, kein Link-Zwang):

```rust
pub fn convert_to_srgb(profile: &[u8], rgba: &mut [u8]) -> Result<(), ColorError>;
pub fn srgb_profile_bytes() -> Option<Vec<u8>>; // lcms2-generiert, für Tests/Export
```

- ICC-Profil (Memory) → sRGB, RGBA8 in-place; Fehler/fehlende liblcms2 → `ColorError`, Aufrufer behält Originalpixel.
- `.png` Import: iCCP-Chunk (keyword, zlib) wird extrahiert; wenn vorhanden und konvertierbar, werden Pixel nach sRGB konvertiert; sonst unverändert.
- Kein Embedded-Profile-Roundtrip beim Export (Dokument ist sRGB).
- Tests: sRGB-Profil-Identität ±Toleranz, ungültiges Profil, fehlende lib, PNG-iCCP-Pfad.

## Weitere Blend-Modi (v1.25)

`BlendMode` erhält sechs Modi (Shader-IDs 8–13):
- **ColorBurn**: `1 - min(1, (1 - b) / s)`; `s == 0` → 0
- **ColorDodge**: `min(1, b / (1 - s))`; `s == 1` → 1
- **Reflect**: `min(1, b² / (1 - s))`
- **Glow**: `min(1, s² / (1 - b))`
- **Negation**: `1 - |1 - b - s|`
- **Xor**: `b + s - 2·b·s`
- `ALL`/`COUNT` = 14, Labels/serde stabil, GPU `blend.wgsl` IDs 8..13
- CPU/GPU-Parität wie bisher (Toleranz ≤2, Alpha exakt)

## PDN3-Import (v1.26)

`.pdn` (Paint.NET 3-Container) wird als **Ein-Ebenen-Bild** importiert:
- Magic `PDN3`, 3-Byte-Little-Endian-Länge, XML-Header
  (`pdnImage width height layers savedWithVersion`) + Binärpayload.
- Payload: aufeinanderfolgende **GZip-Chunks** (flate2), deren dekomprimierte
  Bytes konkateniert die BGRA-Pixeldaten der Surface ergeben.
- Validierung: Dimensionen-/Bufferlimits, XML-Attribute, GZip-CRC/EOF.
- `layers > 1` → `IoError::PdnLayeredUnsupported` (keine Layer-Metadaten im
  Container ohne BinaryFormatter-Parser); 1 Layer wird vollständig geladen.
- Routing in `load_image` per Endung `.pdn`; Export bleibt `.vpaint`.
- Tests: synthetische PDN (1 Chunk/mehrere Chunks, BGRA→RGBA, Alpha),
  Multi-Layer-Ablehnung, kaputte Magic/XML/GZip/Länge.

## Layer Properties / Image Info (UI-only, v1.27)

- **Ebene → Eigenschaften…**: Dialog für aktive Ebene/Gruppe: Name (nicht leer,
  max. 128 Zeichen), Sichtbarkeit, Deckkraft 0–1, Blend-Modus (14). Anwenden als
  ein History-Schritt „Ebene: Eigenschaften“; Abbrechen/Esc ohne Änderung.
- **Bild → Informationen…**: read-only Dialog mit Breite×Höhe, DPI, Anzahl
  Top-Level-/Gesamt-Ebenen, aktivem Pfad, Auswahlstatus, GPU-Backend und
  Vulkan/CPU-Fallback.
- Doppelklick auf Ebenenname öffnet die Eigenschaften.
- Tests: Namens-Sanitizing/Default, Parameter, History/Undo, Info-Format.

## Farb-/Ton-Effektpaket (v1.28)

Vier neue pointwise Effekte (Mode-IDs 19–22, `COUNT = 23`):

- `Exposure { amount: f32 }` — amount −5..=5 (NaN→0); `c' = clamp(c * 2^amount)`
- `TemperatureTint { temperature: f32, tint: f32 }` — je −1..=1 (NaN→0);
  `r *= 1+0.3·temperature`, `b *= 1−0.3·temperature`, `g *= 1+0.3·tint`; clamp
- `Desaturate { amount: f32 }` — 0..=1 (NaN→0); Rec.601-Luma,
  `c' = lerp(c, luma, amount)`
- `InvertAlpha` — `alpha' = 255−alpha`, RGB unverändert; nie Identity
- Alpha bleibt bei Exposure/Temp/Desaturate byte-identisch
- GPU pointwise, CPU/GPU-Parität ≤2 LSB; UI-Dialoge mit EffectPreview

## PDN3 Mehr-Ebenen-Import (v1.29)

- `layers` aus dem XML-Header; dekomprimierte GZip-Bytes werden in
  `layers × width × height × 4` Bytes gelesen und in N BGRA-Surfaces gesplittet.
- Jede Surface wird als Bitmap-Layer importiert (Name „Ebene 1…N“, sichtbar,
  Opacity 1.0, Normal, Reihenfolge wie im Container gespeichert).
- **Per-Layer-Metadaten** (echte Namen/Opacity/Blend/Visibility/Gruppen) werden
  ohne BinaryFormatter-Parser nicht rekonstruiert; dokumentierte Näherung.
- `layers == 0`/inkonsistente Länge → Fehler; Cap 64 Layer; Datei-/Pixel-Limits
  bleiben.
- Ein-Ebenen-Verhalten unverändert; Export weiterhin nein.

## Auto-Level (v1.30)

`EffectSpec::AutoLevel` (mode 23, `COUNT = 24`):

- CPU: pro RGB-Kanal min/max über alle Pixel (Alpha ignoriert, Alpha bleibt
  byte-identisch); `c' = clamp((c−min)/(max−min))`; Kanal mit `max−min < 1/255`
  bleibt unverändert.
- GPU: CPU berechnet die sechs min/max-Werte und lädt sie als Uniform; Shader
  wendet dieselbe Streckung an (≤2 LSB).
- UI: **Effekte → Automatischer Kontrast** als Direkt-Effekt mit EffectPreview;
  Ergebnis kann identisch sein (dann kein History-Schritt über den bestehenden
  No-Op-Check? App darf einen Schritt erzeugen, wenn Pixel gleich sind? Besser:
  vergleicht Vor/Nach und recordet nur bei Änderung).

## Vignette (v1.31)

`EffectSpec::Vignette { amount: f32, radius: f32 }` (mode 24, `COUNT = 25`):

- `amount` clamp 0..=1 (NaN→0), `radius` clamp 0..=1 (NaN→0.5)
- Normalisierte Koordinaten `(x+0.5)/w`, `(y+0.5)/h`; `d = |p−center| / 0.70710678`
  (Eckradius 1); `t = clamp((d−radius)/(1−radius),0,1)`,
  `falloff = t·t·(3−2t)`; `factor = 1−amount·falloff`; RGB×factor; Alpha exakt
- Identity: amount 0; GPU pointwise (Dimensionen aus `textureDimensions`)
- UI: „Vignette…“ mit Stärke/Radius, EffectPreview

## PDN über jflib-img-pdn (v1.32)

Ersetzt den eigenen PDN-Parser durch `jflib-img-pdn 0.2.2`:
- **Import** (`load_pdn`/`load_image .pdn`): alle Layer bottom-up mit
  Pixel/BGRA→RGBA, Name, Opacity (u8/255), Visible, Blend (PDNB_* → `BlendMode`),
  DPI (unit/dpux/dpuy), ICC via `vpaint-color`; Gruppen gibt es in PDN nicht.
- **Export** (`save_pdn`): DocRef aus unseren Layern (Name/Opacity/Visible/Blend/
  DPI, sRGB-ICC), MS-NRBF + XML/Thumbnail; `.pdn` als Projektpfad.
- Limits: Datei ≤1 GiB, `ImgDec.maxpx` passend zu 16384²; Fehler → `IoError`.
- `.vpaint`-Projekt bleibt primär; `.pdn` über Open/Save-Dialog.

## Recolor-Werkzeug (v1.33)

```rust
Tool::Recolor // Shortcut R, Tool::COUNT = 16
pub fn recolor_stamp(surface, selection, target: Rgba8, color: Rgba8,
                     tolerance: u8, settings: &BrushSettings, center: Point) -> Option<Rect>;
pub fn recolor_line(... same ..., from: Point, to: Point) -> Option<Rect>;
```

- Match: max. Per-Kanal-Distanz (R,G,B,A) zu `target` ≤ tolerance
- Matching Pixel: RGB wird mit Brush-Coverage × Selection-Coverage in
  Richtung `color` interpoliert; **Alpha bleibt unverändert**
- Falloff/Spacing wie Brush, dirty Rect; out-of-bounds/clipping; tolerance 0
  matcht nur exakte Farbe
- UI: Tool „Farbe ersetzen“; erster Klick auf die aktive Ebene setzt die
  Ziel-Farbe, Drag ersetzt; Toleranz-Slider 0–255; Selection/Undo/GPU dirty

## History-Speicherlimit (v1.34)

```rust
impl History {
    pub fn set_memory_limit(&mut self, bytes: u64); // 0 = unbegrenzt
    pub fn memory_usage(&self) -> u64;
    pub fn snapshot_bytes(&self) -> u64; // nur Diagnose
}
```

- `DocumentSnapshot`-Größe: rekursiv Layer-Surfaces (`len*4`) + Selection-Maske +
  Strings/Pfade/Metadaten (Schätzung, dokumentiert).
- `record` evictet älteste Undo-Einträge, bis Count- **und** Speicherlimit
  eingehalten sind; mindestens der neueste bleibt.
- Settings: `undo_memory_mb` (Default 1024, 64..=8192), History-Panel zeigt
  aktuellen Speicherverbrauch.
- Tests: Bytes-Schätzung, Eviction, Limit 0, min. 1, Settings-Roundtrip.

## Ink Sketch / Clouds (v1.35)

Zwei neue Effekte (Mode-IDs 25/26, `COUNT = 27`):

- `InkSketch { strength: f32 }` — strength 0..=4 (NaN→1):
  Sobel auf Rec.601-Luma (edge-repeat), `edge = clamp(mag/4·strength,0,1)`;
  RGB wird Richtung Schwarz abgedunkelt (`c' = c·(1−edge)`), Alpha exakt;
  nie parameter-identity (strength 0 = Original? definiere: strength 0 Identity,
  is_identity = strength<=0).
- `Clouds { scale: f32, seed: u32 }` — scale 4..=256 Pixel pro Feature
  (NaN→64), deterministisches value-noise-fBm (4 Oktaven, wrapping u32 hash);
  Ausgabe Graustufen in RGB, Alpha exakt; deterministisch pro seed/scale.
- GPU pointwise/neighborhood; CPU/GPU ≤2 LSB; UI-Dialoge mit Preview.

## Drop Shadow (v1.36)

`EffectSpec::DropShadow { offset_x: i32, offset_y: i32, radius: f32, opacity: f32, color: Rgba8 }`
(Mode 27, `COUNT = 28`):

- offset clamp −4096..=4096, radius 0..=64 (NaN→0), opacity 0..=1 (NaN→1)
- CPU: Alpha-Maske der Quelle mit Gauß-Kernel (bestehende Taps) blurren, um
  `(offset_x, offset_y)` verschieben, mit `color` und `opacity` als Schatten
  einfärben; Schatten zuerst, Quelle Normal darüber; Alpha = compose(source, shadow)
- Identity: radius<0.5 und opacity<=0 (kein Schatten) → Original
- GPU: Alpha-Blur-Pass + Combine-Pass; CPU/GPU ≤2 LSB
- UI: „Schlagschatten…“ mit Offset X/Y, Radius, Deckkraft, Farbe, EffectPreview

## Outline (v1.37)

`EffectSpec::Outline { width: u32, color: Rgba8 }` (Mode 28, `COUNT = 29`):

- width 1..=64 (0→1)
- Alpha-Maske der Quelle mit Max-Filter (Dilatation) über einen Kreisradius
  `width` verbreitern (edge-repeat), Outline-Farbe mit `color.a`; Outline hinter
  der Quelle, Normal-Compose; Alpha-Ausgabe wird komponiert
- Identity: width 0 (wird auf 1 geklemmt, also nie Identity)
- GPU: Neighborhood-Max-Pass + Combine; CPU/GPU ≤2 LSB
- UI: „Kontur…“ mit Breite 1–64 und Farbe+Alpha, EffectPreview

## Sharpen / Emboss (v1.38)

Zwei Neighborhood-Effekte (Mode-IDs 29/30, `COUNT = 31`):

- `SharpenLaplacian { amount: f32 }` — amount 0..=10 (NaN→0), Identity 0:
  `c' = clamp(c + amount·(4c − links − rechts − oben − unten))`,
  Per-Kanal, edge-repeat, Alpha exakt.
- `DirectionalEmboss { angle: f32, strength: f32 }` — angle 0..360 (NaN→45),
  strength 0..=10 (NaN→1); Luma-Differenz entlang ±Richtung,
  `v = clamp(128 + (luma(−dir) − luma(+dir))·strength)`; RGB=v, Alpha exakt;
  nie Identity (strength 0 = grau).
- GPU neighborhood; CPU/GPU ≤2 LSB; UI-Dialoge mit Preview.

## Radial Blur / Zoom Blur (v1.39)

Zwei Sampling-Effekte (Mode-IDs 31/32, `COUNT = 33`), 16 Samples:

- `RadialBlur { angle_degrees: f32 }` — angle 0..=360 (NaN→15), Identity 0;
  Zentrum `((w−1)/2,(h−1)/2)`, pro Pixel den Radiusvektor um
  `t·angle` rotieren (t=0..1 in 16 Schritten), **nächster Nachbar** clamp-sampeln,
  RGBA mitteln.
- `ZoomBlur { amount: f32 }` — amount 0..=1 (NaN→0.1), Identity 0;
  pro Pixel entlang `c + v·(1 − t·amount)` 16 Schritte, nächster Nachbar,
  RGBA mitteln.
- Alpha wird gemittelt (Compose-Exception); GPU/CPU ≤2 LSB.
- UI: „Radialer Weichzeichner…“ (Winkel), „Zoom-Weichzeichner…“ (Stärke)
  mit EffectPreview.

## Bulge / Twist (v1.40)

Zwei Distortion-Sampling-Effekte (Mode-IDs 33/34, `COUNT = 35`):

- `Bulge { amount: f32 }` — amount −1..=1 (NaN→0), Identity 0;
  Zentrum `((w−1)/2,(h−1)/2)`, normierter Radius `r = dist / half_diag`
  (Eckradius 1); inverse Abbildung `r_src = r^(1/(1+amount))`,
  Sample `c + v·(r_src/r)`, nearest + `NEAREST_SAMPLE_BIAS`, clamp; RGBA
  des Samples (Alpha mit).
- `Twist { angle_degrees: f32 }` — angle −360..=360 (NaN→30), Identity 0;
  Quellwinkel `θ_src = θ + angle·(1−r)`; Sample bei gleichem Radius,
  nearest+Bias, clamp; RGBA des Samples.
- GPU/CPU ≤2 LSB; Alpha-Compose-Exception (wird mitgesamt).
- UI: „Ausbeulen…“ (Stärke −1..1), „Verdrehen…“ (Winkel −360..360)
  mit EffectPreview.

## Black & White / Median Blur (v1.41)

Zwei Effekte (Mode-IDs 35/36, `COUNT = 37`):

- `BlackAndWhite { red: f32, green: f32, blue: f32 }` — Gewichte 0..=2,
  NaN→0.299/0.587/0.114; `sum = r+g+b`; `v = (R·red + G·green + B·blue)/sum`
  (sum<=eps → Rec.601), clamp; RGB=v, Alpha exakt; nie Identity.
- `MedianBlur { radius: u32 }` — radius 1..=5 (0→1, >5→5); quadratisches
  Fenster `(2r+1)²`, Per-Kanal-Median (u8-Sortierung), edge-repeat, Alpha exakt;
  nie Identity.
- GPU Neighborhood; CPU/GPU ≤2 LSB; UI „Schwarzweiß…“ (RGB-Gewichte),
  „Median…“ (Radius) mit Preview.

## Komprimierte History (v1.42)

- `DocumentSnapshot` wird bei Speicherdruck transparent mit `flate2` (Level 1)
  komprimiert; älteste Undo-Einträge zuerst.
- `HistoryEntry` intern `Plain | Compressed { data, bytes }`; `undo`/`redo`
  dekomprimieren transparent; Labels/Count/Semantik unverändert.
- `memory_usage` zählt komprimierte Bytes (geschätzt inkl. Header);
  `compressed_count()` neu für Diagnose/UI.
- Reihenfolge: erst komprimieren, dann evictieren, bis Limit gehalten;
  mindestens der neueste Eintrag bleibt.
- Snapshot-Codec (`encode_snapshot`/`decode_snapshot`) ist privat/öffentlich
  testbar: Dimensionen, Layer-Baum inkl. Gruppen, Surface-Bytes, Selection,
  Pfad, IDs, Name, DPI; fehlerhafte Daten → `None`, kein Panic.
- UI: Verlauf-Panel zeigt zusätzlich „n komprimiert“.

## Surface Blur / Red Eye Removal (v1.43)

Zwei Effekte (Mode-IDs 37/38, `COUNT = 39`):

- `SurfaceBlur { radius: u32, threshold: u8 }` — radius 1..=5 (0→1),
  threshold 0..=255; quadratisches Fenster edge-repeat; nur Nachbarn mit
  `|luma255 − luma255(center)| <= threshold` werden gemittelt (Center zählt);
  RGB-Mittel, Alpha exakt; nie Identity.
- `RedEyeRemoval { amount: f32 }` — amount 0..=1 (NaN→1), Identity 0;
  `redness = (R − max(G,B))/255`; falls `redness > 0.15`:
  `t = clamp((redness−0.15)/0.85)·amount`; `R' = R·(1−t) + ((G+B)/2)·t`;
  Alpha exakt.
- GPU/CPU ≤2 LSB; UI „Oberflächen-Weichzeichner…“ (Radius/Schwelle),
  „Rote Augen entfernen…“ (Stärke) mit Preview.

## Fragment Blur / Tile (v1.44)

Zwei Sampling-Effekte nach Paint.NET/Pinta-Semantik (Mode 39/40, `COUNT = 41`):

- `FragmentBlur { fragments: u32, distance: f32, rotation_degrees: f32 }` —
  fragments 2..=50 (0→2), distance 0..=100 px (NaN→8), rotation 0..360
  (NaN→0); Original + `fragments` Kopien, Offsetvektoren gleichmäßig über
  360° verteilt und um rotation gedreht, Länge distance; nearest+Bias+clamp,
  RGBA-Mittel; distance 0 = Identity.
- `Tile { tile_size: u32, intensity: f32, rotation_degrees: f32 }` —
  tile_size 2..=200 (0→40), intensity −20..=20 (NaN→8, quadratisch/signiert
  wie `intensity²/10·sign`), rotation −45..=45 (NaN→30); Pinta-Displacement:
  `scale = π/tile_size`, `dx = I·sin((x·cosθ+y·sinθ)·scale)`,
  `dy = I·sin((−x·sinθ+y·cosθ)·scale)`, Sample `p+(dx,dy)` nearest+clamp;
  RGBA; intensity 0 = Identity.
- GPU/CPU ≤2 LSB; UI „Fragment…“ (Kopien/Abstand/Winkel), „Kacheln…“
  (Kachelgröße/Stärke/Winkel) mit Preview.

## Color Balance / Highlights & Shadows (v1.45)

Zwei pointwise Farbton-Effekte (Mode 41/42, `COUNT = 43`):

- `ColorBalance { cyan_red: f32, magenta_green: f32, yellow_blue: f32 }` —
  je −1..=1 (NaN→0), Identity alle 0; `r'=clamp(r + 0.2·cyan_red)`,
  `g'=clamp(g + 0.2·magenta_green)`, `b'=clamp(b + 0.2·yellow_blue)`;
  Alpha exakt.
- `HighlightsShadows { highlights: f32, shadows: f32 }` — je −1..=1 (NaN→0),
  Identity 0/0; `luma` Rec.601; `delta = shadows·0.5·(1−luma)² −
  highlights·0.5·luma²`; `c'=clamp(c + delta)` für RGB; Alpha exakt.
- GPU/CPU ≤2 LSB; UI „Farbbalance…“ (3 Slider), „Lichter & Schatten…“ (2 Slider)
  mit Preview.

## Native Effect Plugin ABI v1 (v1.46)

Neue Crate `crates/vpaint-plugin` (rlib, `#![forbid(unsafe_code)]`-API-Definitionen),
Sample `plugins/vpaint-plugin-sepia` (cdylib):

```c
typedef int32_t (*vpaint_apply_fn)(const uint8_t* in, uint32_t w, uint32_t h,
                                   const float* params, uint32_t nparams,
                                   uint8_t* out);
struct VpaintParam { const char* name; float min, max, default_value, step; };
struct VpaintEffect { const char* name; uint32_t param_count;
                      VpaintParam params[4]; vpaint_apply_fn apply; };
struct VpaintPlugin { uint32_t abi_version; const char* name;
                      uint32_t effect_count; const VpaintEffect* effects; };
const VpaintPlugin* vpaint_plugin_entry(void);
```
- Host lädt `~/.local/share/vpaint/plugins/*.so` via `libloading`, prüft
  `abi_version == 1`, NUL-terminierte Strings, `param_count <= 4`,
  endliche/geordnete Parameter; kopiert Deskriptoren (Library bleibt geladen).
- Apply: straight RGBA8, gleiche `w*h*4`, return 0 = ok; Host sanitisiert
  Parameter auf min/max/NaN, wendet auf aktive Bitmap-Ebene mit Selection an,
  History/Undo/Status; Fehler/Plugin-Crash werden als Fehler gemeldet (kein
  Host-Panic; Plugin-Prozess ist in-process, dokumentiertes Risiko).
- UI: Menü „Plugins“ mit dynamischen Effekten; generischer Dialog mit bis zu
  4 Slidern, Reset/Anwenden/Abbrechen/Esc; kein EffectPreview (Plugin-CPU).
- Tests: ABI-Deskriptor/Sample-Plugin, Loader mit temporärer `.so`-Fixture,
  Parameter-Clamps, Fehlerfälle, UI-Menüaufbau headless.

## History-Navigation (v1.47, UI-only)

- Verlauf-Panel: Undo-Einträge (neueste zuerst) und Redo-Einträge sind klickbar.
- Klick auf Undo-Eintrag `k` (0 = jüngster) führt `k+1` Undo-Schritte aus.
- Klick auf Redo-Eintrag `k` führt `k+1` Redo-Schritte aus.
- Kein neuer History-Eintrag; jeder Schritt restore + `gpu_dirty`; Status
  „Verlauf: <Label>“; Fehler/leere Stacks no-op.
- Bestehende Ctrl+Z/Y, Labels, Speicher-/Kompressionsanzeige unverändert.

## Julia Fractal / Mandelbrot (v1.48)

Zwei Render-Effekte (Mode 43/44, `COUNT = 45`):

- `JuliaFractal { zoom: f32, angle_degrees: f32, iterations: u32 }` —
  zoom 0.1..=8 (NaN→1), angle 0..360 (NaN→45), iterations 16..=256 (NaN→64);
  Zentrum `((w−1)/2,(h−1)/2)`, Skala `min(w,h)/2`;
  `z0 = ((x−cx)/skala/zoom, (y−cy)/skala/zoom)`,
  `c = 0.7885·(cos angle, sin angle)`; Iteration `z=z²+c`, Escape |z|>2;
  RGB = `escape_iter / iterations · 255` (Graustufen), Alpha exakt.
- `Mandelbrot { zoom: f32, center_x: f32, center_y: f32 }` — zoom 0.1..=8
  (NaN→1), center_x/y −2.5..=2.5 (NaN→−0.5/0), iterations fix 128;
  `c = center + ((x−cx)/skala, (y−cy)/skala)/zoom`, `z=0`; gleiche
  Escape-/Farbregel, Alpha exakt.
- GPU/CPU ≤2 LSB; UI „Julia-Fraktal…“ (Zoom/Winkel/Iterationen),
  „Mandelbrot…“ (Zoom/Mittelpunkt) mit Preview.

## Auswahl-Kontur + Datei-Browser (v1.49)

- `Selection::boundary_segments(threshold: u8) -> Vec<[Point; 2]>`: Pixelkanten
  zwischen ausgewählten (coverage >= threshold) und nicht ausgewählten Pixeln;
  Koordinaten in Pixel-Ecken `0..=w`/`0..=h`; Rechteck → 4 Randläufe als
  Segmente, Lasso/Magic-Wand → echte Maske (kein Bounding-Box-Rechteck).
- UI zeichnet die Auswahl aus diesen Segmenten (gelb) statt nur `bounds()`.
- **Datei-Browser-Dialog** für Open/SaveAs/Export/ImportLayer/SavePdn:
  Verzeichnisliste mit `..`, Home, Refresh; Filter nach Endungen des Dialogs;
  Doppelklick navigiert bzw. wählt Datei; Dateiname-Feld; OK/Abbrechen/Esc.
  Ein Ordnername im Feld wechselt in den Ordner, statt den Dialog zu schließen.
  Tests: Filter, Navigation, Auswahl, keine Panik bei fehlenden Rechten.
- **Bildwähler** für Open und ImportLayer (Save/Export bleiben die Liste):
  Orte (Home, Bilder, Desktop, Dokumente, Downloads), zuletzt geöffnete Dateien,
  Brotkrumen, Namensfilter, Kachel- oder Listenansicht, Dateiname mit
  Präfix-Vorschlägen (Tab vervollständigt, ↓ erster Treffer), Vorschau
  (Maße, Größe, Datum) im Hintergrundthread, max. 256 px, Dateien über 64 MB
  ohne Vorschau. Doppelklick oder Öffnen bestätigt.

## Pencil + Freeform Shape (v1.50)

Zwei neue Werkzeuge (`Tool::COUNT = 18`):

- `Tool::Pencil` (Shortcut P): 1-Pixel-Bresenham-Linie in Primärfarbe,
  keine Antialiasing-/Brush-Einstellungen; Selection-Coverage multipliziert
  Alpha; Normal-Blend; Dirty Rect.
  ```rust
  pub fn paint_pencil_line(surface, selection: Option<&Selection>,
                           color: Rgba8, from: Point, to: Point) -> Option<Rect>;
  ```
- `Tool::FreeformShape` (Shortcut F? belegt; Shortcut K): Polygon per Klick
  (`points`), Abschluss per Doppelklick/Enter; Füllung/Outline wie Shapes.
  ```rust
  pub fn paint_polygon_shape(surface, selection, points: &[Point], color: Rgba8,
                             fill: bool, stroke_width: f32) -> Option<Rect>;
  ```
  Fill über `Selection::from_polygon`-Maske (Coverage), Stroke entlang der
  Polygonkanten via Linien-Shape; Alpha/Selection wie bestehende Shapes.
- UI: Toolbar/Shortcuts, Panel für Füllung/Strichbreite, Lasso-artige
  Punktvorschau; Esc verwirft, Enter/Doppelklick schließt; Gruppen blocken.
- Tests: Bresenham-Pixel/Selection/Grenzen, Polygon Fill/Stroke/Selection,
  Tool-Metadaten/Shortcuts.

## Paint.NET-Hotkeys + Zoom/Pan/MoveSelection (v1.51)

- Neue Tools: `Zoom` (Z), `Pan` (H), `MoveSelection` (M-Gruppe), `COUNT=21`.
- Tool-Gruppen mit Wiederholungs-Cycle (<1 s):
  - **S**: Rectangle Select → Lasso → Ellipse → Magic Wand; Shift+S rückwärts
  - **O**: Line → Rectangle → Ellipse → Freeform Shape; Shift+O rückwärts
  - **M**: Move → MoveSelection; Shift+M rückwärts
- Weitere Tools: F Fill, B Brush, P Pencil, L Clone Stamp, T Text, G Gradient,
  E Eraser, K Color Picker, R Recolor.
- `Selection::translate(dx,dy) -> Selection` (Maske verschieben, außerhalb 0).
- Menü-Hotkeys (soweit Feature vorhanden): Ctrl+N/O/S/Shift+S/W, Ctrl+Z/Y,
  Ctrl+X/C/V/Shift+C, Shift+Delete, Delete/Backspace, Ctrl+A/D/I, Enter,
  Ctrl+Shift+X, Ctrl+R, Ctrl+Shift+R, Ctrl+H/G, Ctrl+Shift+F, Ctrl+Shift+N,
  Ctrl+Shift+Delete, Ctrl+Shift+D, Ctrl+M, Ctrl+, , F4, Alt+PgUp/PgDn,
  Ctrl+Alt+PgUp/PgDn, Alt+Shift+PgUp/PgDn, Ctrl+Alt+Shift+PgUp/PgDn,
  Ctrl+Shift+L/G/T/M/U, Ctrl+L/P/E/I, Ctrl+Alt+I, Ctrl+F, Ctrl+B/Shift+B,
  Ctrl+0, Ctrl+ +/-, X, [ ].
- Nicht vorhandene Features (Tabs, Print, Acquire, Zoom-to-Selection etc.)
  werden dokumentiert, nicht still ignoriert.

## Live-Effektvorschau (v1.52)

- Während ein Effekt-Dialog offen ist, wird die Wirkung **live auf der aktiven
  Bitmap-Ebene im Canvas** angezeigt (statt nur Thumbnail).
- `LiveEffectPreview { base: Document, last_spec }`: Basis-Snapshot beim ersten
  Dialog-Frame; bei Spec-Änderung Basis klonen, Effekt GPU-first/CPU-Fallback
  anwenden, Selection maskieren, in `doc` einsetzen, `gpu_dirty`; kein
  History-Eintrag, kein Dirty-Flag.
- **Anwenden** verwirft die Vorschau, stellt die Basis wieder her und nutzt den
  bestehenden Apply-Pfad (genau ein Undo-Schritt).
- **Abbrechen/Esc/Fenster schließen** stellt die Basis wieder her.
- Effekt-Dialoge behalten das Thumbnail optional; Canvas ist maßgeblich.
- Tests: Live-Anwendung/Reset/Cancel, History unverändert während Vorschau,
  Apply genau ein Schritt, Gruppen/leere Specs, Throttle.

## Panel-Toggles F5–F8 (v1.53)

- `show_tools_panel`, `show_history_panel`, `show_layers_panel`,
  `show_colors_panel`, `show_side_panel` (Default true), persistiert in Settings.
- Die rechte Leiste zeigt fest Ebenen, Ebeneneigenschaften und Farbe.
  Darunter nur die Settings des gewählten Werkzeugs. Verlauf bleibt F6.
  Beide Seitenleisten klappen in 0,22 s auf eine 48-px-Schiene ein.
  Der Chevron sitzt in der Kopfzeile, nicht unter der Scrollfläche.
- F5 toggelt Werkzeugleiste, F6 Verlauf, F7 Ebenen, F8 Farben;
  Ctrl+Shift+F5..F8 setzt den jeweiligen Toggle auf sichtbar (Reset).
- Menü „Ansicht“ enthält die vier Toggles mit Shortcut-Labels.
- Tests Toggle/Default/Settings-Roundtrip/Reset; kein Layout-Panik bei allen aus.

## Lens / Dents (v1.54)

Zwei Distortion-Effekte (Mode 45/46, `COUNT = 47`):

- `Lens { amount: f32 }` — amount −1..=1 (NaN→0), Identity 0;
  Zentrum `((w−1)/2,(h−1)/2)`, `half_diag`, `r = dist/half_diag`;
  inverse Abbildung `r_src = r / (1 + amount·(1−r))` (r=0/1 stabil),
  Sample `c + v·(r_src/r)`, nearest+`NEAREST_SAMPLE_BIAS`, clamp; RGBA.
- `Dents { scale: f32, depth: f32 }` — scale 4..=256 (NaN→32),
  depth 0..=32 (NaN→4), Identity depth 0; deterministisches Clouds-fBm
  (4 Oktaven) an `(x/scale, y/scale)` und versetztem Seed; Offset
  `dx = depth·(noise1−0.5)`, `dy = depth·(noise2−0.5)`; Sample `p+(dx,dy)`
  nearest+Bias+clamp; RGBA.
- GPU/CPU ≤2 LSB; UI „Linse…“ (Stärke), „Dellen…“ (Skala/Tiefe) mit Preview.

## Multi-Dokument-Tabs (v1.55)

- `DocumentSession { doc, history, path, dirty, zoom, offset, fit_pending, name }`.
- App hält `sessions: Vec<DocumentSession>` + `active_session`; die bestehenden
  Arbeitsfelder (`doc/history/path/dirty/zoom/offset/fit_pending`) bleiben die
  aktive Session. Beim Wechsel: aktive Felder in Session stashen, Ziel laden,
  GPU dirty/fit; History/Undo bleibt pro Tab.
- Tab-Leiste unter der Menüleiste: Name (Dateiname/„Unbenannt N"), Dirty-Marker,
  aktiver Tab, `×` schließen, `+` neuer Tab.
- **Neu/Öffnen** erzeugt neuen Tab (bestehende unbenutzte leere Session wird
  ersetzt); CLI/Drag&Drop öffnet im aktiven Tab.
- **Ctrl+W** schließt aktiven Tab (mit Dirty-Prompt); **Ctrl+Q** beendet.
- Schließen des letzten Tabs erzeugt ein neues leeres Dokument.
- Save/Save As/Export wirken auf aktiven Tab; Fenstertitel/Session-Name aktualisiert.
- Tests Session-Stash/Load, Tab-Wechsel (Dokument+History getrennt), Neu/Öffnen,
  Close/Prompt, letzter Tab, Dirty-Marker, Save-Name.

## Drucken (v1.56)

- Datei→„Drucken…“ / **Ctrl+P**: Dialog mit Seite (A4/Letter/Bildgröße),
  Rand 0–100 pt, Kopien 1–99, „Drucken“ und „PDF-Vorschau“.
- Drucken erzeugt ein temporäres PDF (`save_pdf`, bestehende Optionen) und ruft
  `lp -n <copies> <pdf>` auf, falls im PATH; sonst klare Fehlermeldung mit
  Hinweis auf PDF-Export. Kein Shell-String, Argumente getrennt.
- „PDF-Vorschau“ öffnet das temporäre PDF mit `xdg-open` (falls vorhanden).
- Tests: Options-/Command-Helfer (Programm/Argumente), Dialogzustand, kein
  Panic bei fehlendem `lp`/`xdg-open`; Ctrl+P-Mapping.

## Curve-Werkzeug (v1.57)

- `Tool::CurveShape` (Label „Curve", serde `curve_shape`, `is_shape`, COUNT=22,
  O-Gruppe: Line → Curve → Rectangle → Ellipse → Freeform; Shift rückwärts).
- `paint_curve_shape(surface, selection, from: Point, to: Point, bend: f32,
  color: Rgba8, stroke_width: f32) -> Option<Rect>`:
  - Quadratische Bézierkurve: Kontrollpunkt = Mittelpunkt + Normale ·
    `bend·|to−from|/2`, `bend` clamp −2..=2 (NaN→0); Sample-Polyline
    (mind. 16, max. 256 Segmente) mit `paint_line_shape`-Segmenten;
  - Selection/Alpharegel wie Linien-Shape, Dirty Rect, <2/0-Größen no-op.
  - `bend == 0` = gerade Linie (Identity zur LineShape).
- UI: Drag definiert from/to, Krümmungs-Slider im Formen-Panel, Release malt,
  Selection/Undo/GPU-Dirty; O-Cycle.
- Tests: Bézier-Punkte/Symmetrie, bend 0 = Linie, Selection, Breite, Grenzen.

## Acquire: Screenshot + Zwischenablage (v1.58)

- Datei→„Acquire“-Untermenü:
  - **Bildschirmfoto…**: ermittelt ein Screenshot-Werkzeug
    (`spectacle -b -n -o <tmp.png>`, `gnome-screenshot -f <tmp>`,
    `grim <tmp>`, `scrot <tmp>`) und führt es aus; danach `load_image` und
    neuer Tab. Fehlt ein Werkzeug, klare Statusmeldung.
  - **Aus Zwischenablage**: `arboard`-Bild als RGBA lesen, Surface bauen,
    neuer Tab; Fehler (kein Bild/Clipboard) als Status.
- Helfer `screenshot_command(tool, path) -> (program,args)` rein/testbar;
  Pfade als getrennte Argumente, keine Shell, Temp-Datei wird aufgeräumt.
- Tests: Command-Resolver, RGBA→Surface, Fehlerpfade, Menü-/Tab-Anbindung.

## 7 Gradiententypen (v1.59)

`GradientKind` erweitert (COUNT=7, Serde snake_case, Reihenfolge stabil):
`Linear`, `LinearReflected`, `Diamond`, `Radial`, `Conical`,
`SpiralClockwise`, `SpiralAnticlockwise`.

- `v=(to−from)`, `len=|v|`, `d=(p−from)`.
- Linear: `dot(d,v)/len²`
- LinearReflected: `|dot(d,v)|/len²`
- Diamond: `(|dx|+|dy|)/len`
- Radial: `|d|/len`
- Conical: `(atan2(dy,dx) − atan2(vy,vx)).rem_euclid(2π)/2π`
- Spiral CW/CCW: `(conical ± radial).rem_euclid(1)` (CW +, CCW −)
- jeweils clamp 0..1, Farb-Lerp/Selection/Alpha wie bisher; `from==to` = Startfarbe.
- UI-Gradienten-Panel: alle 7 Typen im ComboBox, Labels deutsch/englisch.
- Tests: t-Werte an Referenzpunkten, Rotation/Symmetrie, Serde-Altlasten,
  from==to, Selection, alle 7.

## Bevel (v1.60)

`EffectSpec::Bevel { angle_degrees: f32, strength: f32 }` (Mode 47, `COUNT = 48`):

- angle 0..=360 (NaN→45), strength 0..=2 (NaN→0.5), Identity strength==0.
- Alpha-Sobel `gx,gy` (edge-repeat); Lichtvektor `L=(cosθ,sinθ)`;
  `lit = -(gx·Lx + gy·Ly)`; `delta = strength · lit` (auf 0..255 normiert);
  RGB' = clamp(RGB + delta) (heller bei positiv, dunkler bei negativ);
  Alpha byte-identisch.
- Flache/volle Alpha → keine Änderung (Bevel nur an Kanten).
- GPU/CPU ≤2 LSB; UI „Abgeschrägt…“ (Winkel/Stärke) mit Live-Preview.

## Single-Instance + Crash-Log (v1.61)

- **Socket:** `$XDG_RUNTIME_DIR/vpaint.sock` (Fallback `/tmp/vpaint-<uid>.sock`).
- Beim Start: verbindet sich eine zweite Instanz, sendet sie die Dateiargumente
  (NUL-getrennt) an die erste und beendet sich mit 0.
- Erste Instanz bindet den Socket, lauscht in einem Thread und reicht Pfade per
  `mpsc` an die App; App öffnet sie in neuen Tabs. Stale-Socket (Connection
  refused) wird entfernt und neu gebunden; Fehler blockieren den Start nicht.
- **Crash-Log:** Panic-Hook schreibt
  `$XDG_STATE_HOME/vpaint/crash-<unix_ts>.log` (Fallback
  `~/.local/state/vpaint`) mit Zeit, Message, Location, Backtrace (falls
  verfügbar); Schreibfehler werden ignoriert; Hook ruft den vorherigen Hook.
- Tests: Socket-Pfad/Fallback, NUL-Message-Roundtrip (Temp-Socket), stale
  socket, crash log path/content, keine Panics bei fehlenden Rechten.

## Thumbnailer (v1.62)

- CLI-Modus `vpaint --thumbnail <input> <output.png> <size>`:
  - lädt Bild oder `.vpaint`/`.pdn` über `vpaint_io`,
  - komponiert sichtbare Layer,
  - skaliert bilinear auf maximal `size` px (16..=1024, Seitenverhältnis),
  - schreibt PNG atomar und beendet ohne GUI/Single-Instance.
- Fehler: Exit 1 mit Meldung auf stderr; keine Panik; unbekannte Formate klar.
- `packaging/vpaint.thumbnailer` (GNOME/KDE Tumbler):
  - `Exec=vpaint --thumbnail %i %o %s`
  - MimeTypes: PNG/JPEG/WebP/BMP/GIF/TGA/TIFF/QOI/DDS/AVIF/JXL + application/x-vpaint + image/x-paintdotnet.
- `scripts/install-local.sh` installiert Thumbnailer unter
  `$PREFIX/share/thumbnailers/vpaint.thumbnailer`.
- Tests: Thumbnail-Größe/Seitenverhältnis/Alpha, Projekt/PDN, Fehlerpfade,
  CLI-Arg-Parsing, Thumbnailer-Datei/Mime-Einträge.

## Portable-Modus (v1.63)

- CLI-Flag `--portable` (auch `VPAINT_PORTABLE=1`):
  - Einstellungen: `<exe_dir>/vpaint-settings.json`
  - Plugins: `<exe_dir>/plugins/`
  - Crash-Logs: `<exe_dir>/crashes/`
  - keine XDG-Pfade für diese drei Bereiche
- Default (ohne Flag) unverändert XDG.
- `--portable` mit Dateipfaden kombinierbar; `--thumbnail` bleibt GUI-los.
- Help-Text und Doku; Tests: Pfadauflösung mit synthetischem exe-Pfad,
  Settings-Roundtrip, Plugin-Dir, Fallback bei fehlendem exe-Dir.

## Text-Schriftfamilien (v1.64)

- Neue Dependency `fontdb` (std/fs/fontconfig) im App-Crate.
- `text::system_families() -> Vec<String>`: eindeutige Familien aus Systemfonts,
  sortiert; eingebettete DejaVu Sans ist immer als Fallback verfügbar.
- `text::FontFamily`/`font_for_family(family, style)`: Query
  `Family::Name(family)` + Weight/Style; unbekannte Familie → DejaVu-Fallback;
  Cache pro (family,bold,italic), headless testbar.
- `layout_text_with_family`/`render_text_with_family`; bestehende Default-
  APIs bleiben (DejaVu).
- TextParams.family: String (Default "DejaVu Sans"); Dialog ComboBox mit
  Systemfamilien + eingebetteter DejaVu; Rendering nutzt Auswahl.
- Tests: Familienliste nicht leer/duplikatfrei, unbekannte Familie Fallback,
  Render mit Systemfamilie (falls vorhanden) und DejaVu, Layout/Metrik.

## Packaging: AppImage + MIME (v1.65)

- `packaging/vpaint-mime.xml` erweitert:
  - `application/x-vpaint` (`.vpaint`)
  - `image/x-paintdotnet` (`.pdn`, subclass image)
  - Alias/Globs für `.tga`, `.qoi`, `.dds`, `.avif`, `.jxl`
- `packaging/vpaint.desktop` MimeType um TGA/QOI/DDS/AVIF/JXL/PDN erweitert.
- `scripts/build-appimage.sh`:
  - `--help`, prüft `cargo`, `linuxdeploy`, `appimagetool`
  - baut Release, kopiert Binary/Icon/Desktop/Thumbnailer in AppDir,
  - erzeugt `dist/VulkanPaint-x86_64.AppImage`
  - keine Netzwerk-Downloads, keine Shell-Injection; Fehler klar.
- `packaging/appimage/AppRun` (exec binary), AppImage-Desktop-Datei.
- Tests: XML/Desktop-Einträge, Script-Syntax/Help/Pfade, AppRun executable,
  kein Build ohne Tools (Exit != 0, klare Meldung).

## Polar Inversion / Soften (v1.66)

Zwei Effekte (Mode 48/49, `COUNT = 50`):

- `PolarInversion { amount: f32 }` — amount −4..=4 (NaN→0), Identity 0;
  Zentrum `((w−1)/2,(h−1)/2)`, `radius2 = (half_diag)²`, `d=p−center`;
  `factor = lerp(1, radius2 / max(|d|², eps), amount)`;
  Sample `center + d·factor`, nearest+Bias+clamp; RGBA inkl. Alpha.
- `Soften { amount: f32 }` — amount 0..=1 (NaN→0), Identity 0;
  Gauß-Blur mit Radius `amount·8`, bestehende Kernel/Edge-Repeat-Regel,
  Alpha byte-identisch.
- GPU/CPU ≤2 LSB; UI „Polare Inversion…“ (Stärke), „Weichzeichnen…“ (Stärke)
  mit Live-Preview.

## Flatpak + AppStream (v1.67)

- `packaging/flatpak/org.vpaint.VulkanPaint.json`:
  - app-id `org.vpaint.VulkanPaint`, runtime `org.freedesktop.Platform//24.08`,
    sdk `org.freedesktop.Sdk//24.08`, command `vpaint`
  - finish-args: `--share=ipc`, `--socket=x11`, `--socket=wayland`,
    `--device=dri`, `--filesystem=home`, `--filesystem=/run/media`,
    `--talk-name=org.freedesktop.portal.Desktop`, `--env=WGPU_BACKEND=vulkan`
  - build: `org.freedesktop.Sdk.Extension.rust-stable`, `cargo build --release`,
    install binary/desktop/icon/mime/thumbnailer/AppStream
- `packaging/flatpak/org.vpaint.VulkanPaint.metainfo.xml`:
  id/summary/description/categories/releases; launchable desktop-id.
- `scripts/build-flatpak.sh`: `--help`, prüft `flatpak-builder`, baut Repo in
  `dist/flatpak`, klare Fehler, keine Downloads.
- Tests: JSON-Schema-Felder, finish-args, App-ID/command, metainfo XML,
  Script-Syntax/Help/fehlende Tools, kein Shell-Risiko.

## Tab-Navigation + Save All (v1.68)

- **Ctrl+Tab / Ctrl+PgDn**: nächster Tab (Wrap); **Ctrl+Shift+Tab /
  Ctrl+Shift+PgUp**: vorheriger.
- **Ctrl+1..8**: Tab 1..8; **Ctrl+9**: letzter Tab.
- **Ctrl+Alt+S / Datei→„Alle speichern“**: speichert alle Tabs mit Pfad und
  Dirty-Flag; unbenannte Tabs werden übersprungen und im Status gezählt;
  Fehler pro Tab sammeln, kein Abbruch.
- Tab-Leiste bleibt; Status „Tab n/m: Name“.
- Tests: next/prev wrap, number keys, index bounds, Save-All nur Pfad+Dirty,
  Fehlerpfade, keine History-Änderung.

## Auswahl-Transformation (v1.69)

- `Selection::transformed(scale_x: f32, scale_y: f32, angle_degrees: f32) -> Selection`:
  - Zentrum `(w/2, h/2)`; inverse Abbildung Ziel→Quelle:
    `p_src = R(-angle)·((p_dst−c)/scale) + c`, nearest round; außerhalb → 0;
    Coverage kopiert (weiche Kanten); scale clamp 0.05..=20 (NaN→1), angle
    beliebig normalisiert; gleiche Dimensionen.
- UI: **Auswahl → Transformieren…** Dialog: Skalierung X/Y 10–400 %,
  Rotation −180..180°, Anwenden/Abbrechen/Esc; ein History-Schritt
  „Auswahl transformieren“, Status; leere Auswahl/Identity no-op.
- Tests: Identität/Scale/Uniform-Scale/Rotation 90° (Quadrat),
  Coverage-Erhalt, Zentrum, Clipping, Grenzen, UI-Werte/History.

## Theme Hell/Dunkel (v1.70)

- `Theme { Dark, Light }` (Default Dark), persistiert in Settings.
- App wendet das Theme pro Frame über `egui::Context::set_visuals` an
  (`Visuals::dark()`/`Visuals::light()`); Checkerboard/Canvas/Thumbnails
  unabhängig.
- Einstellungen-Dialog: ComboBox „Dunkel/Hell“, sofortige Anwendung.
- Tests: Default/Roundtrip, Visuals-Auswahl, Umschalten ohne Doc/History-
  Änderung.

## Reduce Noise (v1.71)

`EffectSpec::ReduceNoise { radius: u32, strength: f32 }` (Mode 50, `COUNT = 51`):

- radius 1..=5 (0→1), strength 0..=1 (NaN→0.5), Identity strength<=0.
- Für jedes Pixel: quadratisches Fenster `(2r+1)²`, edge-repeat; Zentrum zählt
  mit Gewicht 1; Nachbar `q` mit `w = 1 − strength·|luma255(q)−luma255(center)|/255`
  (clamp 0..1); gewichtetes RGB-Mittel, einmal gerundet; Alpha byte-identisch.
- GPU/CPU ≤2 LSB; UI „Rauschen entfernen…“ (Radius/Stärke) mit Live-Preview.

## Sechs weitere Effekte (v1.74)

`COUNT = 57`. Modi 51–56, jeweils Alpha des Zielpixels byte-identisch:

- `Solarize { threshold }` (51): Kanal über der Schwelle wird invertiert.
  threshold 0..=1, NaN→0.5, Identity 1.
- `Vibrance { amount }` (52): Luma-Abstand, amount −1..=1, NaN→0, Identity 0.
- `Colorize { hue, saturation, amount }` (53): HSL-Farbton, Lerp mit amount.
  hue 0..=360, saturation/amount 0..=1, Identity amount 0.
- `Scanlines { spacing, strength }` (54): Zeile `spacing-1` abdunkeln.
  spacing 2..=16, strength 0..=1, Identity strength 0.
- `ChromaticAberration { offset }` (55): Rot von `x-offset`, Blau von `x+offset`,
  Kante geklemmt. offset −32..=32, gerundet, Identity 0.
- `FrostedGlass { radius, seed }` (56): RGB vom Hash-Nachbarn, span `2r+1`.
  radius 0..=16, Identity 0. Seed ist frei.
- GPU/CPU ≤2 LSB. UI mit Live-Preview.

## Wave / Kaleidoscope / Halftone / Duotone / Slice / Thermal

`COUNT = 63`. Modi 57–62. Integer-Arithmetik, Alpha des Zielpixels byte-identisch:

- `Wave { wavelength, amplitude }` (57): Dreieckswelle. wavelength 4..=64,
  amplitude 0..=32, Identity 0.
- `Kaleidoscope { tile, amount }` (58): x-Faltung plus Spiegel, Byte-Lerp.
  tile 4..=128, amount 0..=1, NaN→0, Identity Byte 0.
- `Halftone { cell, strength }` (59): Punkt über
  `dist2 * 255² <= darkness² * half²`. cell 4..=16, Identity Byte 0.
- `Duotone { shadow_r/g/b, highlight_r/g/b, amount }` (60): Luma-Byte zwischen
  zwei Farben. Identity Byte 0.
- `Slice { band, amount, seed }` (61): Hash-Versatz pro Band. band 2..=64,
  amount 0..=48, Identity 0.
- `Thermal { amount }` (62): Falschfarben-Rampe, Stops 0/64/128/192/255.
  Identity Byte 0.
- GPU/CPU ≤2 LSB. UI mit Live-Preview.

## Mirror / Offset / Shear / Ripple / Bayer / BlockShift / SplitTone / BleachBypass / Cyanotype / NightVision

`COUNT = 73`. Modi 63–72. Integer-Arithmetik, Alpha des Zielpixels byte-identisch:

- `Mirror { axis, amount }` (63): Achse 0 faltet x, sonst y. Identity Byte 0.
- `Offset { dx, dy }` (64): Umbruch, ±64. Identity 0/0.
- `Shear { amount }` (65): `y * amount / 8`, ±32. Identity 0.
- `Ripple { wavelength, amplitude }` (66): Chebyshev-Ring, wavelength 4..=64,
  amplitude 0..=16. Identity 0.
- `Bayer { levels, amount }` (67): 4×4-Dither, levels 2..=8. Identity Byte 0.
- `BlockShift { cell, amount, seed }` (68): Hash-Versatz, cell 4..=32,
  amount 0..=16. Identity 0.
- `SplitTone { shadow rgb, highlight rgb, amount }` (69): Luma 128 bleibt.
- `BleachBypass { amount }` (70): Kontrast ×3/2, Mix zur Luma.
- `Cyanotype { amount }` (71): feste Blau-Rampe.
- `NightVision { amount }` (72): Grün, Zeile `y % 3 == 2` auf 3/4.
- GPU/CPU ≤2 LSB. UI mit Live-Preview.

## Release-Tarball + CI (v1.72)

- `scripts/package-release.sh [--help]`:
  - baut `cargo build --release -p vpaint-app`
  - erstellt `dist/vpaint-<version>-x86_64-linux/` mit:
    `bin/vpaint`, `README.md`, `LICENSE*`, Desktop, Icon, MIME-XML,
    Thumbnailer, AppStream-Metainfo, `docs/` (ausgewählte), `VERSION`
  - packt `dist/vpaint-<version>-x86_64-linux.tar.gz` + `.sha256`
  - keine Downloads, keine Shell-Injection, klare Fehler, `--help`.
- `.github/workflows/ci.yml`: rust stable, fmt, check, test workspace,
  clippy -D warnings, QA suite, headless-GPU (continue-on-error / optional),
  Cache; keine Secrets.
- Tests: Script-Syntax/Help/fehlende cargo/Output-Pfade/Tarball-Inhalt
  (headless), CI-YAML-Schlüssel (jobs/steps/cargo-Befehle).

## Lizenz-/Release-Hygiene (v1.73)

- `LICENSE-MIT` (MIT-Text) und `LICENSE-APACHE` (Apache-2.0-Text) im Repo.
- `THIRD-PARTY.md`: Übersicht der wichtigsten Dependencies + Lizenzen
  (egui/eframe MIT/Apache, wgpu MIT/Apache, image MIT/Apache, jflib MIT/Apache,
  fontdue MIT, fontdb MIT, arboard MIT/Apache, flate2 MIT/Apache, DejaVu-Fonts).
- `scripts/package-release.sh` kopiert beide Lizenztexte + THIRD-PARTY.md in
  den Tarball; `LICENSES-thirdparty.txt` bleibt als Sammelhinweis.
- README-Lizenzabschnitt verlinkt die Dateien; `cargo metadata` Lizenz bleibt
  `MIT OR Apache-2.0`.
- Tests: Dateien vorhanden/Header, Paket enthält sie, README-Links, keine
  Widersprüche zur Cargo-Lizenz.

## Clipboard: Paste New Layer/Image (v1.74)

- **Ctrl+Shift+V / Bearbeiten → „In neue Ebene einfügen“**:
  Zwischenablage-Bild laden, auf Dokumentgröße zentrieren/clippen, neue
  Bitmap-Ebene über der aktiven (Top-Level), Name „Eingefügt“, ein
  History-Schritt; Fehler als Status.
- **Ctrl+Alt+V / „In neues Bild einfügen“**: Zwischenablage-Bild als neuer Tab.
- Bestehende Copy/Cut/Paste/Copy-Flattened unverändert.
- Tests: Zentrierung/Clipping-Offset, neue Ebene/Name/Top-Level, History,
  neuer Tab, Fehler ohne Bild, Shortcuts.

## Acquire: SANE-Scanner (v1.75)

- Datei→Acquire→„Scanner…“:
  - prüft `scanimage` im PATH (SANE); fehlt es → Status mit Hinweis
    (`sane-utils`/`sane-backends`).
  - führt aus: `scanimage --format=png --output-file <tmp.png>`
    (getrennte Argumente, keine Shell; optional `--resolution <dpi>` wenn
    Auswahl 75/150/300/600, Default 300).
  - Exit != 0 / kein PNG → klare Fehlermeldung, Temp aufräumen.
  - Erfolg: `load_image` + neuer Tab, Temp aufräumen.
- Dialog/Status: Geräte-/DPI-Hinweis; keine GUI-Blockade (Command mit Timeout?
  dokumentiert synchron, typische Scan-Dauer).
- Tests: Command-Builder (scanimage/Argumente/DPI), fehlendes Tool, Exit-/
  PNG-Fehler, Temp-Pfad/Cleanup, Menü.

## Arch-Paket (v1.76)

- `packaging/arch/PKGBUILD`:
  - pkgname `vpaint`, Version aus Cargo, arch x86_64
  - license MIT/Apache, depends: gcc-libs, vulkan-icd-loader, libx11,
    libxkbcommon, libxcb, wayland
  - makedepends: cargo, rust
  - build: `cargo build --release --offline -p vpaint-app`
  - package: Binary, Desktop, Icon, MIME, Thumbnailer, Metainfo, Lizenzen, Docs
- `scripts/build-arch-package.sh`:
  - `--help`; prüft cargo/makepkg/tar
  - erzeugt Source-Tarball aus dem Repo (ohne target/.git) und baut in Temp
  - Ergebnis `dist/vpaint-<version>-<rel>-x86_64.pkg.tar.zst`
  - keine Netzwerk-Downloads, klare Fehler.
- Tests: PKGBUILD-Felder/Funktionen, Script-Syntax/Help/fehlende Tools,
  Tarball-/Paketpfad, keine Shell-Injection.

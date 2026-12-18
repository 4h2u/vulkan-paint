# Effekte (v0.2)

## Unterstützte Effekte

| Effekt | Parameter | Semantik |
|---|---|---|
| Invert | — | `1 - c` je RGB-Kanal, Alpha unverändert |
| Grayscale | — | Rec.601-Luma `0.299R + 0.587G + 0.114B`, Alpha unverändert |
| Brightness/Contrast | `brightness`, `contrast` ∈ [−1, 1] | `(c−0.5)·(1+contrast)+0.5+brightness`, clamp 0..1 |
| Sepia | — | klassische 3×3-Sepia-Matrix, Alpha unverändert |

Rechnung auf sRGB-kodierten Werten (keine Linearisierung), Ergebnis clamp 0..1.
NaN→0, ±Inf saturiert, Parameter werden vor CPU/GPU-Upload sanitisiert.

## Pfade

```
UI-Menü „Effekte“
   ├─ GPU vorhanden: GpuEngine::apply_effect (Vulkan-Compute, Readback)
   │      └─ Fehler: CPU-Fallback + Statusmeldung
   └─ keine GPU: vpaint_core::apply_effect
        │
        ▼
   apply_masked(base, effected, selection)
        │  außerhalb der Auswahl Original, innerhalb Coverage-Lerp
        ▼
   aktive Layer-Surface ersetzen + History-Snapshot
```

Der GPU-Pfad liest das Ergebnis synchron zurück, weil die CPU weiterhin die
Source of Truth für Undo/Speichern ist. Pro Effekt-Aufruf werden Quelle/Ziel-
Textur und Readback-Buffer neu angelegt; die Pipeline ist gecacht.

## API

```rust
use vpaint_core::{EffectSpec, apply_effect, apply_masked};

let effected = apply_effect(&layer_surface, &EffectSpec::Invert);
let result = apply_masked(&layer_surface, &effected, doc.selection());
```

GPU:

```rust
let out = gpu_engine.apply_effect(&layer_surface, &EffectSpec::Sepia)?;
```

## Tests

- CPU: `crates/vpaint-core/src/effects.rs` (Formeln, Alpha, Masken, NaN/Inf)
- GPU: `crates/vpaint-gpu/src/headless.rs` (Vulkan vs. CPU, alle Specs, Padding-Größen)
- QA: `tests/qa/tests/effects_cpu.rs`, `effects_gpu.rs`, `blur_combine_cpu.rs`, `blur_gpu.rs` (120 QA-Tests gesamt)
- UI: `crates/vpaint-app/src/effects.rs` (Parameter, Maskenlogik, Identität)

## Grenzen / nächste Effekte

- Punktweise Effekte + Gauß-Blur; noch kein Noise/Stylize/Levels/Curves.
- Keine Effekt-Vorschau vor Apply (nur Dialogparameter + Undo).
- GPU-Readback blockiert den UI-Thread bei sehr großen Bildern (bewusst einfach
  für v0.2; später asynchroner Job + Progress).
- Keine Paint.NET-`Effect`-ABI-Kompatibilität (bewusst; eigene Rust-API).

## Erweiterung (Blur + Combine)

- **Gauß-Blur**: `EffectSpec::GaussianBlur { radius }`, Radius 0..64; separable
  H/V-Faltung auf sRGB-Werten, Alpha byte-identisch, Edge-Repeat, CPU/GPU-Kernel
  aus derselben normalisierten Gewichtstabelle (`vpaint_core::gaussian_kernel`).
  GPU: zwei Compute-Pässe mit Ping-Pong, gemessene Abweichung CPU/GPU ≤2 LSB.
- **Selection-Combine**: `SelectionCombineMode {Replace, Add, Subtract, Intersect, Xor}`
  mit `Selection::combine/combined`; UI: ComboBox + Shift=Add, Alt=Subtract,
  Shift+Alt=Intersect, Ctrl/Cmd=Xor. Jede echte Änderung ist ein Undo-Schritt.

## Weiterer Effekt-Ausbau (v0.2)

- **Levels**: Schwarzpunkt/Weißpunkt/Gamma (0.1–10); CPU und GPU verwenden
  dieselbe 256er-LUT, daher **bit-exakt**; Alpha unverändert.
- **Posterize**: Stufen 2–32; Quantisierung `floor(c·n)/(n−1)` über CPU-LUT,
  GPU bit-exakt; immer eine Änderung (kein No-op).
- GPU-Uniforms: `mode + p0..p3`; Levels belegt p0=black, p1=white, p2=gamma;
  Posterize p0=levels. LUT als Storage-Buffer.

## Pixelate / Edge Detect / Threshold (v0.3)

- **Pixelate { size }** (2–64): Blockmittelwert RGB am Canvas-Ursprung,
  Randblöcke mit tatsächlicher Pixelanzahl, Alpha byte-identisch; size<=1 Identität.
- **Edge Detect { strength }** (0–4): Sobel auf Rec.601-Luma, edge-repeat,
  Magnitude `sqrt(gx²+gy²)/4 * strength`, R=G=B, Alpha unverändert.
  Stärke 0 ist **kein** No-op, sondern ein schwarzes Bild.
- **Threshold { level }** (0–1): Luma >= level → weiß, sonst schwarz; Alpha
  unverändert; Grenze ist inklusiv.
- GPU: Pixelate/EdgeDetect laufen über `neighborhood.wgsl`, Threshold über den
  pointwise-Pass. Parität: Pixelate ≤1 LSB, EdgeDetect 0 LSB, Threshold bit-exakt.

## Noise / Sharpen / Emboss (v0.4)

| Effekt | Parameter | Semantik |
|---|---|---|
| **Noise** | `amount` 0–1, monochrome bool | deterministischer wrapping-u32-Hash aus absoluten Pixelkoordinaten + Seeds; RGB additiv `clamp(c+(n−0.5)·amount)`; Alpha unverändert; amount 0 Identität |
| **Sharpen** | `amount` 0–2 | 3×3-Kernel `[0,-1,0;-1,5,-1;0,-1,0]` pro RGB, edge-repeat, `sharp` vor Mischen clampen, `c'=clamp(c+(sharp−c)·amount)`; Alpha unverändert |
| **Emboss** | `amount` 0–2 | 3×3-Kernel `[-2,-1,0;-1,1,1;0,1,2]` auf Rec.601-Luma, +0.5, grau; Alpha unverändert |

GPU: Noise im pointwise-Pass (bit-exakt), Sharpen/Emboss im neighborhood-Pass
(Sharpen ≤1 LSB, Emboss 0 LSB). `EffectSpec::COUNT = 13`.

## Effekt-Vorschau (v0.7)

- Alle 13 Effekt-Dialoge zeigen ein CPU-Thumbnail der aktiven Bitmap-Ebene,
  bilinear auf max. 256 px skaliert, inklusive Selection-Maske.
- Cache über `EffectSpec` + Surface-/Selection-Signatur; Parameteränderungen
  invalidieren gezielt.
- Globaler Toggle im Effekte-Menü: „Vorschau vor dem Anwenden“; Invert/
  Graustufen/Sepia nutzen bei aktivierter Vorschau einen Bestätigungs-Dialog.
- Anwenden selbst bleibt Full-Res und GPU-first mit CPU-Fallback; die Vorschau
  ist rein CPU und panikt nicht bei leerer/0-Größe-Ebene.

## Curves (v0.8)

- `EffectSpec::Curves { points: [u8;5] }`, mode 13, `COUNT = 14`
- 5 Kontrollpunkte an x = 0/64/128/192/255, y 0..=255
- 256er-LUT piecewise linear (letztes Segment Spanne 63), Endpunkte geklemmt;
  Identity `[0,64,128,192,255]`
- RGB über LUT, Alpha byte-identisch; CPU/GPU laden dieselbe LUT → **bit-exakt**
- UI: interaktiver Kurvengraph (5 ziehbare Punkte, Gitter/Achsen, numerische
  DragValues), EffectPreview, Reset/Anwenden/Abbrechen

## Glow (v0.9)

- `EffectSpec::Glow { radius, intensity }`, mode 14, `COUNT = 15`
- Radius 0–64 (NaN→0), Intensität 0–4 (NaN→1)
- CPU: Gauß-Blur RGB (bestehender Kernel), dann Screen
  `1 − (1 − c)(1 − glow·intensity)`, Alpha byte-identisch
- GPU: separabler Blur in `Rgba32Float` + quantisierter Screen-Combine →
  **bit-exakt (0 LSB)** zur CPU
- Identity: `radius <= 0 || intensity <= 0`
- UI: „Glühen…“-Dialog mit Radius/Intensität, EffectPreview

## Oil Paint / Kuwahara (v1.3)

- `EffectSpec::OilPaint { brush_size }`, mode 15, `COUNT = 16`
- brush_size clamp 1..=8 (Default 3), Fenster (2r+1)²
- Kuwahara: vier Quadranten (r+1)² inkl. Zentrum, Rec.601-Luma-Populationsvarianz,
  Ausgabe RGB-Mittel des varianzärmsten Quadranten; **Epsilon-Tie-Break 1e-5**
  (TL→TR→BL→BR), edge-repeat
- Alpha byte-identisch; nie Identity
- GPU ≤1 LSB (Epsilon verhindert Quadranten-Flip durch FMA-Rundung)
- UI: „Ölfarbe…“-Dialog (Pinselgröße 1–8) + EffectPreview

## Motion Blur / Pencil Sketch (v1.5)

- **Motion Blur** `{ distance, angle }`, mode 16: Distanz 0–64, Winkel Grad,
  `d=round(clamp(distance))`, Taps -d..=d entlang `(cos,sin)` mit Half-away-Rundung,
  RGB-Mittel, Edge-Repeat, Alpha zentriert; Identity `distance<0.5`
- **Pencil Sketch** `{ strength }`, mode 17: Sobel auf Rec.601-Luma,
  `edge=clamp(mag/4·strength)`, RGB = `1−edge` (heller Papier-Look),
  Alpha zentriert; nie Identity, strength 0–4
- GPU: beide **bit-exakt (0 LSB)** zur CPU, gleiche Tap-/Sobel-Reihenfolge
- UI: „Bewegungsunschärfe…“ und „Bleistiftskizze…“ mit EffectPreview

## Hue/Saturation (v1.9)

- `EffectSpec::HueSaturation { hue, saturation, lightness }`, mode 18, `COUNT = 19`
- Hue −180..=180 Grad (NaN→0), Sättigung/Helligkeit −1..=1 (NaN→0)
- RGB→HSL, Hue-Wrap 360, S/L add+clamp, HSL→RGB; Alpha byte-identisch
- Identity: alle drei 0 (byte-exakt)
- GPU ≤1 LSB (HSL-Pfad im pointwise-Shader)
- UI: „Farbton/Sättigung…“ mit drei Slidern + EffectPreview

## Exposure / Temperature-Tint / Desaturate / Invert Alpha (v1.28)

| Effekt | ID | Formel | Identity |
|---|---|---|---|
| **Exposure** | 19 | `c' = clamp(c · 2^amount)`, amount −5..5 | 0 |
| **Temperature/Tint** | 20 | `r *= 1+.3t`, `b *= 1−.3t`, `g *= 1+.3tint`, t/tint −1..1 | 0/0 |
| **Desaturate** | 21 | `c' = lerp(c, Rec.601-Luma, amount)`, 0..1 | 0 |
| **Invert Alpha** | 22 | `alpha' = 255−alpha`, RGB unverändert | nie |

- `COUNT = 23`; GPU pointwise, CPU/GPU ≤1 LSB (Exposure/Desat/Invert 0)
- Alpha byte-identisch außer InvertAlpha (absichtlich Alpha-invertierend)
- UI: Belichtung…, Temperatur/Farbton…, Entsättigen…, Alpha invertieren
  (Direkt/Preview-Bestätigung), jeweils EffectPreview

## Auto Level (v1.30)

- `EffectSpec::AutoLevel`, mode 23, `COUNT = 24`
- CPU: pro RGB-Kanal min/max über alle Pixel (Alpha ignoriert);
  `span_steps = round(max·255) − round(min·255)`;
  `span_steps < 1` → Kanal unverändert, sonst `c' = clamp((c/255 − min)/span)`
- Alpha byte-identisch; Flatbilder bleiben unverändert
- GPU: CPU berechnet `(min, span)` pro Kanal, Shader streckt identisch
  → ≤1 LSB
- UI: **Effekte → Automatischer Kontrast** (Direkt-Effekt, EffectPreview);
  pixelgleiches Ergebnis → kein Undo-Schritt

## Vignette (v1.31)

- `EffectSpec::Vignette { amount, radius }`, mode 24, `COUNT = 25`
- amount 0–1 (NaN→0), radius 0–1 (NaN→0.5)
- Normalisierte Koordinaten, `d = |p−center| / 0.70710678`, Eckradius 1
- `t = clamp((d−radius)/(1−radius))`, Smoothstep `t²(3−2t)`,
  `factor = 1−amount·falloff`; RGB×factor, Alpha byte-identisch
- Radius 1 → Identity (Pixelzentren erreichen d≥1 nie); 1×1 unverändert
- GPU pointwise mit `textureDimensions` → **0 LSB**
- UI: „Vignette…“ mit Stärke/Radius, EffectPreview

## Ink Sketch / Clouds (v1.35)

- **Ink Sketch** `{ strength }`, mode 25: Sobel auf Rec.601-Luma (edge-repeat),
  `edge = clamp(mag/4·strength)`, `RGB *= 1−edge`; Alpha exakt;
  strength 0 = Identity, 0–4; nie aufhellend; GPU **bit-exakt**
- **Clouds** `{ scale, seed }`, mode 26: deterministisches 4-Oktaven-value-noise-fBm
  mit wrapping-u32-Hash, smoothstep-Bilinear, `0.5^o`-Amplituden; Graustufen,
  Alpha exakt; scale 4–256, seed u32; GPU ≤1 LSB
- UI: „Tuscheskizze…“, „Wolken…“ (Skala/Seed + Neu würfeln) mit EffectPreview

## Drop Shadow (v1.36)

- `EffectSpec::DropShadow { offset_x, offset_y, radius, opacity, color }`, mode 27,
  `COUNT = 28`
- Offsets ±4096, Radius 0–64, Opacity 0–1, Farbe inkl. Alpha
- Alpha-Maske gauß-blurren (bestehende Taps), Offset, Schattenfarbe×Opacity,
  Schatten **unter** der Quelle; Alpha wird komponiert (Exception)
- Identity `radius<0.5 && opacity<=0` byte-exakt
- GPU: f32-Alpha-Blur + `drop_shadow.wgsl`-Combine → **0 LSB bit-exakt**
- UI: „Schlagschatten…“ mit Offset/Radius/Opacity/Farbe + EffectPreview

## Outline (v1.37)

- `EffectSpec::Outline { width, color }`, mode 28, `COUNT = 29`
- Breite 1–64, Farbe inkl. Alpha; Alpha-Maske kreisförmig dilatieren
  (`dx²+dy² <= width²`, edge-repeat), einfärben, **hinter** die Quelle legen;
  Alpha wird komponiert (Exception)
- `is_identity()` immer false; Breite 0→1
- GPU: Neighborhood-Max-Pass + DropShadow-Combine → **0 LSB bit-exakt**
- UI: „Kontur…“ mit Breite/Farbe, EffectPreview

## Sharpen (Laplacian) / Emboss (Directional) (v1.38)

- **SharpenLaplacian** `{ amount }`, mode 29: `c' = clamp(c + amount·(4c − l − r − u − d))`,
  4-Nachbarn edge-repeat, amount 0–10; Identity 0; Alpha exakt; GPU ≤1 LSB
- **DirectionalEmboss** `{ angle, strength }`, mode 30: Luma 0–255 entlang
  ±Richtung (Integer-Offset aus sin/cos), `v = clamp(128 + (L(−dir) − L(+dir))·strength)`,
  Graustufen, Alpha exakt; nie Identity; GPU ≤1 LSB
- UI: „Scharfzeichnen…“ / „Prägen…“ mit EffectPreview
- Hinweis: additive Varianten; ältere `Sharpen` (11) / `Emboss` (12) bleiben

## Radial Blur / Zoom Blur (v1.39)

- **RadialBlur** `{ angle_degrees }`, mode 31: 16 Samples, Radiusvektor um
  `t·angle` um das Zentrum rotiert, nearest+clamp, **RGBA gemittelt**;
  Winkel 0–360 (NaN→15), Identity 0; GPU ≤1 LSB
- **ZoomBlur** `{ amount }`, mode 32: 16 Samples entlang `c + v·(1−t·amount)`,
  nearest+clamp, RGBA gemittelt; Stärke 0–1 (NaN→0,1), Identity 0; GPU ≤1 LSB
- `NEAREST_SAMPLE_BIAS = 1e-4` für deterministische Sample-Wahl
- Alpha wird gemittelt → Compose-Exception
- UI: „Radialer Weichzeichner…“, „Zoom-Weichzeichner…“ mit EffectPreview

## Bulge / Twist (v1.40)

- **Bulge** `{ amount }`, mode 33: invers-radiale Abbildung um die Mitte,
  `r = dist/half_diag`, `r_src = r^(1/(1+amount))`, nearest+Bias+clamp,
  RGBA inkl. Alpha; amount −1..1 (NaN→0), Identity 0; GPU **0 LSB**
- **Twist** `{ angle_degrees }`, mode 34: `θ_src = θ + angle·(1−r)`,
  gleicher Radius, nearest+Bias+clamp, RGBA inkl. Alpha; angle −360..360
  (NaN→30), Identity 0; GPU **0 LSB**
- `amount == −1`-Sonderfall (Ecken selbst, Innen Zentrum) CPU/GPU mit
  `distance < half_diag`-Vergleich stabilisiert
- UI: „Ausbeulen…“, „Verdrehen…“ mit EffectPreview

## Black & White / Median Blur (v1.41)

- **BlackAndWhite** `{ red, green, blue }`, mode 35: Gewichte 0–2
  (NaN→Rec.601), `v = (R·red+G·green+B·blue)/sum` (sum≈0 → Rec.601),
  RGB=v; Alpha byte-identisch; nie Identity; GPU **0 LSB**
- **MedianBlur** `{ radius }`, mode 36: Radius 1–5, quadratisches Fenster
  `(2r+1)²`, Per-Kanal-u8-Median, edge-repeat; Alpha byte-identisch;
  nie Identity; GPU **0 LSB** (Histogramm pro Kanal neu genullt)
- UI: „Schwarzweiß…“, „Median…“ mit EffectPreview

## Surface Blur / Red Eye Removal (v1.43)

- **SurfaceBlur** `{ radius, threshold }`, mode 37: quadratisches Fenster
  `(2r+1)²`, edge-repeat; nur Nachbarn mit `|Δluma255| <= threshold` zählen
  (Zentrum inkl.), RGB-Mittel, Alpha byte-identisch; radius 1–5,
  threshold 0–255; nie Identity; GPU ≤1 LSB (CPU-vorbereitete Luma-Plane)
- **RedEyeRemoval** `{ amount }`, mode 38: `redness=(R−max(G,B))/255`,
  `t=clamp((redness−0.15)/0.85)·amount`, `R'=R(1−t)+((G+B)/2)t`;
  G/B/Alpha byte-identisch; amount 0 Identity; GPU **0 LSB**
- UI: „Oberflächen-Weichzeichner…“, „Rote Augen entfernen…“ mit Preview

## Fragment Blur / Tile (v1.44)

- **FragmentBlur** `{ fragments, distance, rotation_degrees }`, mode 39:
  Original + fragments Kopien auf einem Kreis (distance, rotation),
  nearest+Bias+clamp, RGBA-Mittel inkl. Alpha; distance 0 Identity;
  GPU ≤1 LSB
- **Tile** `{ tile_size, intensity, rotation_degrees }`, mode 40:
  Pinta-Displacement `scale=π/tile_size`, `I=sign·intensity²/10`,
  `dx/dy=I·sin(...)`, nearest+Bias+clamp, RGBA; intensity 0 Identity;
  GPU **0 LSB**
- UI: „Fragment…“, „Kacheln…“ mit EffectPreview

## Color Balance / Highlights & Shadows (v1.45)

- **ColorBalance** `{ cyan_red, magenta_green, yellow_blue }`, mode 41:
  je −1…1 (NaN→0), `r+=0.2·cr`, `g+=0.2·mg`, `b+=0.2·yb`, clamp;
  Alpha byte-identisch; Identity alle 0; GPU ≤1 LSB
- **HighlightsShadows** `{ highlights, shadows }`, mode 42: je −1…1,
  Rec.601-Luma, `delta = shadows·0.5·(1−luma)² − highlights·0.5·luma²`,
  `c+delta` clamp; Alpha byte-identisch; Identity 0/0; GPU ≤1 LSB
- UI: „Farbbalance…“, „Lichter & Schatten…“ mit EffectPreview

## Julia Fractal / Mandelbrot (v1.48)

- **JuliaFractal** `{ zoom, angle_degrees, iterations }`, mode 43:
  z0-Mapping, c=0.7885·(cos,sin), Iteration z²+c, Escape |z|>2,
  RGB=escape/iterations grau; Alpha exakt; GPU **0 LSB**
- **Mandelbrot** `{ zoom, center_x, center_y }`, mode 44: c=center+pixel,
  z=0, 128 Iterationen, gleiche Farbe; Alpha exakt; GPU **0 LSB**
- FMA-Kontraktion (nested FMA real, plain imag) an ACO/RADV gebunden;
  bei anderen Backends neu verifizieren
- UI: „Julia-Fraktal…“, „Mandelbrot…“ mit EffectPreview

## Live-Vorschau im Canvas (v1.52)

- Während ein Effekt-Dialog offen ist, zeigt der Canvas die Wirkung auf der
  aktiven Bitmap-Ebene (50-ms-Throttle) statt nur eines Thumbnails.
- Basis-Dokument wird beim ersten Frame gemerkt; Parameteränderungen wirken
  auf eine Kopie, ohne History-/Dirty-Eintrag.
- **Anwenden** verwirft die Vorschau, stellt die Basis wieder her und wendet den
  Effekt regulär an → genau **ein** Undo-Schritt.
- **Abbrechen/Esc/Fenster schließen** stellt die Basis wieder her.
- Thumbnail bleibt optional; Checkbox „Live-Vorschau auf Canvas“.

## Lens / Dents (v1.54)

- **Lens** `{ amount }`, mode 45: inverse radiale Abbildung
  `r_src = r/(1+amount·(1−r))`, Zentrum/Ecken stabil, nearest+Bias+clamp,
  RGBA inkl. Alpha; amount −1..1, Identity 0; GPU **0 LSB**
- **Dents** `{ scale, depth }`, mode 46: deterministisches Clouds-fBm-Displacement
  `dx/dy = depth·(noise−0,5)` (Seeds 0/1), nearest+Bias+clamp, RGBA;
  scale 4–256, depth 0–32, Identity depth 0; GPU **0 LSB**
- UI: „Linse…“, „Dellen…“ mit Live-Vorschau

## Bevel (v1.60)

- `EffectSpec::Bevel { angle_degrees, strength }`, mode 47, `COUNT = 48`
- Alpha-Sobel mit edge-repeat, Lichtvektor `L=(cosθ,sinθ)`
- `lit = −(gx·Lx + gy·Ly)/4`, `delta = strength·lit·255`
- RGB + delta clamp, **Alpha byte-identisch**
- Flache/volle Alpha unverändert; Stärke 0 = Identity
- Winkel 0–360°, Stärke 0–2
- GPU ≤1 LSB
- UI: „Abgeschrägt…“ mit Live-Preview

## Polar Inversion / Soften (v1.66)

- **PolarInversion** `{ amount }`, mode 48: radiale Inversion um die Mitte,
  `factor = lerp(1, radius2/|d|², amount)`, nearest+Bias+clamp, RGBA inkl.
  Alpha; amount −4..4, Identity 0; GPU **0 LSB**
- **Soften** `{ amount }`, mode 49: Gauß-Blur mit Radius `amount·8`, Alpha
  byte-identisch; amount 0–1, Identity 0; GPU ≤1 LSB
- UI: „Polare Inversion…“, „Weichzeichnen…“ mit Live-Preview
- **Meilenstein: 50 Effekte**

## Reduce Noise (v1.71)

- `EffectSpec::ReduceNoise { radius, strength }`, mode 50, `COUNT = 51`
- Radius 1–5, Stärke 0–1 (NaN→0,5), Identity Stärke ≤ 0
- Fenster `(2r+1)²`, edge-repeat; Zentrum w=1
- Nachbar `w = clamp(1 − strength·|Δluma255|/255, 0, 1)`
- gewichtetes RGB-Mittel, **Alpha byte-identisch**
- kantenbewahrend; GPU **≤1 LSB**
- UI: „Rauschen entfernen…“ mit Live-Preview

## Solarize / Vibrance / Colorize / Scanlines / Chromatic / Frosted (v1.74)

- **Solarize** `{ threshold }`, mode 51: Kanal `c > threshold` wird `1-c`, sonst
  unverändert; threshold 0–1 (NaN→0,5), Identity 1; Alpha byte-identisch
- **Vibrance** `{ amount }`, mode 52: blasse Farben anheben, gesättigte abflachen
  über Luma-Abstand; amount −1..1, Identity 0; Alpha byte-identisch
- **Colorize** `{ hue, saturation, amount }`, mode 53: HSL-Farbton bei erhaltener
  Helligkeit, dann Lerp; hue 0–360, saturation/amount 0–1, Identity amount 0
- **Scanlines** `{ spacing, strength }`, mode 54: Zeile `spacing-1` mit
  `rgb * (1-strength)`; spacing 2–16, strength 0–1, Identity strength 0;
  Alpha byte-identisch
- **ChromaticAberration** `{ offset }`, mode 55: Rot von `x-offset`, Blau von
  `x+offset`, Kante geklemmt; offset −32..32 (gerundet), Identity 0;
  Alpha bleibt am Zielpixel
- **FrostedGlass** `{ radius, seed }`, mode 56: RGB vom Hash-Nachbarn im Radius
  (span `2r+1`), Kante geklemmt; radius 0–16, Identity 0; Alpha bleibt am Zielpixel
- `COUNT = 57`
- UI: „Solarisation…“, „Leuchtkraft…“, „Einfärben…“, „Abtastzeilen…“,
  „Chromatische Aberration…“, „Milchglas…“ mit Live-Preview

## Wave / Kaleidoscope / Halftone / Duotone / Slice / Thermal

- **Wave** `{ wavelength, amplitude }`, mode 57: Dreieckswelle, Versatz
  `tri * 2 * amplitude / half - amplitude`; wavelength 4–64, amplitude 0–32,
  Identity 0; Alpha bleibt am Zielpixel
- **Kaleidoscope** `{ tile, amount }`, mode 58: x in Kachel der Breite `tile`
  falten und spiegeln, dann Byte-Lerp; tile 4–128, amount 0–1 (NaN→0),
  Identity Byte 0
- **Halftone** `{ cell, strength }`, mode 59: schwarzer Punkt auf Weiß, Radius
  über `dist2 * 255² <= darkness² * half²`; cell 4–16, strength 0–1, Identity 0
- **Duotone** `{ shadow rgb, highlight rgb, amount }`, mode 60: Luma-Byte
  `(299r+587g+114b)/1000` zwischen zwei Farben, dann Lerp; Identity amount-Byte 0
- **Slice** `{ band, amount, seed }`, mode 61: jede Bandhöhe ein Hash-Versatz
  in `±amount`; band 2–64, amount 0–48, Identity 0
- **Thermal** `{ amount }`, mode 62: dieselbe Luma auf eine 5-Stop-Rampe
  (0 / 64 / 128 / 192 / 255), dann Lerp; Identity amount-Byte 0
- `COUNT = 63`
- UI: „Welle…“, „Kaleidoskop…“, „Rasterpunkte…“, „Duoton…“, „Bandschnitt…“,
  „Wärme…“ mit Live-Preview

## Spiegeln / Versatz / Scherung / Ringwelle / Rasterdither / Blockversatz / Split-Ton / Bleichen / Cyanotypie / Nachtsicht

- **Mirror** `{ axis, amount }`, mode 63: Achse 0 faltet x, sonst y; Byte-Lerp;
  Identity amount-Byte 0
- **Offset** `{ dx, dy }`, mode 64: Umbruch, ±64; Identity 0/0
- **Shear** `{ amount }`, mode 65: `y * amount / 8`, ±32; Identity 0
- **Ripple** `{ wavelength, amplitude }`, mode 66: Chebyshev-Ring plus
  Dreieckswelle; wavelength 4–64, amplitude 0–16; Identity 0
- **Bayer** `{ levels, amount }`, mode 67: 4×4-Dither, levels 2–8; Identity
  amount-Byte 0
- **BlockShift** `{ cell, amount, seed }`, mode 68: Hash-Versatz pro Zelle;
  cell 4–32, amount 0–16; Identity 0
- **SplitTone** `{ shadow rgb, highlight rgb, amount }`, mode 69: Mitte
  (Luma 128) bleibt; Identity amount-Byte 0
- **BleachBypass** `{ amount }`, mode 70: Kontrast ×3/2, dann Mix zur Luma
- **Cyanotype** `{ amount }`, mode 71: feste Blau-Rampe
- **NightVision** `{ amount }`, mode 72: Grün, Zeile `y % 3 == 2` dunkler
- Alpha bleibt am Zielpixel. `COUNT = 73`
- UI: „Spiegeln…“, „Versatz…“, „Scherung…“, „Ringwelle…“, „Rasterdither…“,
  „Blockversatz…“, „Split-Ton…“, „Bleichen…“, „Cyanotypie…“, „Nachtsicht…“

# Line Art — Effektkategorie (nur Entwurf)

Stand: gelesen, nicht implementiert. Kimi ändert gerade den Baum; dieser Text ist die einzige neue Datei.
Nicht ASCII Wake. ASCII Wake ist ein Wallpaper-Plugin, kein Effekt.

## 1. Kurzrecherche

Alle Algorithmen werden in Rust neu geschrieben. Paper-Code, GIMP/GEGL, skimage und G’MIC nicht kopieren und nicht linken (GPL bzw. ACM-Quelltexte).

| Verfahren | Was es tut | Quelle | Lizenzlage |
|---|---|---|---|
| Sobel / Rec.601-Kante | Betrag des Luminanzgradienten | schon in vkpaint (`EdgeDetect`, `PencilSketch`, `InkSketch`) | eigene Implementierung |
| DoG | Differenz zweier Gauß-Unschärfen, Nulldurchgang = Kante | Winnemöller, Olsen, Gooch, *Real-Time Video Abstraction*, SIGGRAPH 2006 | ACM-Paper; Formel nachbauen, keinen Begleitcode |
| XDoG | DoG plus Schwellwert und weicher tanh-Schritt; Bleistift, Tusche, Ghosting | Winnemöller, *XDoG*, NPAR 2011, [DOI 10.1145/2024676.2024700](https://dl.acm.org/doi/10.1145/2024676.2024700) | ACM; Algorithmus ist öffentlich beschrieben, Code nicht übernehmen |
| FDoG / ETF | Kantenfluss glätten, DoG entlang der Tangente; zusammenhängende Striche | Kang, Lee, Chui, *Coherent Line Drawing*, NPAR 2007 | ACM; teuer (mehrere Pässe), Phase 2 |
| Canny | Glätten, Sobel, Non-Maximum-Suppression, Hysterese | Canny, IEEE TPAMI 1986, DOI 10.1109/TPAMI.1986.4767851 | Algorithmus frei beschreibbar; skimage-Code ist BSD/GPL-dual, nicht verwenden |
| Schraffur | Parallele oder gekreuzte Striche, Dichte aus Luminanz | klassische Zeichenlehre, kein einzelnes Patent | eigene Rasterisierung |
| Stipple | Punkte, Dichte aus Tonwert | Secord, *Weighted Voronoi Stippling*, NPAR 2002 | ACM; volle Lloyd-Iteration zu langsam für Live-Preview. Phase 1: Schwellen-Stipple |
| Kontur / Iso-Luminanz | Linien auf Helligkeitsstufen | Marching-Squares auf Luma | Standard, eigene Implementierung |
| Manga / Cel-Ink | harte Außenlinie, Fläche flach oder Original | Quantisierung + XDoG-Kante | eigene Kombination, kein Cel-Shader-Asset |
| Neon | Kante einfärben, weich ausleuchten | XDoG-Maske mal Akzent, plus vorhandenes Glow | eigene Kombination |

vkpaint hat in **Stylize** schon `PencilSketch` (Sobel, weißes Papier, Kante dunkel) und `InkSketch` (Sobel multipliziert die Originalfarbe). `EdgeDetect`, `Halftone`, `Bayer` liegen woanders. Die neue Kategorie ersetzt diese nicht im Datenformat. Sie gruppiert Linienzeichnung und bekommt eigene, parametrierbare Effekte.

## 2. Vorgeschlagene Effekte

Kategorie im Menü: **Line Art**, nach Stylize, vor Distort.
Bestehende Einträge `Pencil Sketch` und `Ink Sketch` nur umhängen (`as_str` bleibt `pencil_sketch` / `ink_sketch`). Keine neuen Shader-IDs dafür.

Gemeinsame Regeln, wie die übrigen Effekte: Alpha byte-identisch kopieren, NaN auf den Default, Auswahl maskiert, ein History-Schritt, Live-Preview auf der bestehenden Drossel.

### Phase A — Menü füllen, wenig neue Mathematik

| Effekt | Bild | Regler | Bereich | Default | Presets |
|---|---|---|---|---|---|
| Pencil Sketch (umgehängt) | graues Papier, Kante dunkel | Strength | 0…4 | 1 | Soft 0.6, Ink 2, Hard 3.5 |
| Ink Sketch (umgehängt) | Originalfarbe, Kanten abgedunkelt | Strength | 0…4, 0 = Identität | 1 | Light 0.7, Comic 2 |

### Phase B — Kern der Kategorie

**XDoG Ink** (Flaggschiff). Zwei Unschärfen, Differenz, weicher Schwellwert. Sieht aus wie Tusche auf weißem oder getöntem Papier, weniger rauschig als Sobel.

| Regler | Bereich | Default | Bedeutung |
|---|---|---|---|
| Radius σ | 0.4…8 px | 1.4 | feine vs. grobe Linie |
| Sharpness | 0.5…2 | 1.25 | Verhältnis der zweiten Gauß-Breite (φ in der XDoG-Formel, hier als Faktor auf σ) |
| Threshold ε | −0.05…0.2 | 0.0 | ab wann eine Kante Tinte wird |
| Softness φ | 0…1 | 0.35 | 0 = harte Tusche, 1 = Bleistiftgrau |
| Paper | Weiß / Getönt / Original | Weiß | Hintergrund |
| Ink | Schwarz / Akzent / Quelle | Schwarz | Strichfarbe |

Presets: `Comic` (σ 1.2, φ 0.1, schwarz/weiß), `Pencil` (σ 1.6, φ 0.8, getönt), `Ghost` (ε −0.02, φ 0.5, Original bleibt sichtbar).

**Cel Ink.** XDoG-Kante plus flache Farbflächen (Posterize der Luma, 3…8 Stufen, Farbe aus der Quelle). Sieht aus wie Manga-Fläche mit Outline.

| Regler | Bereich | Default |
|---|---|---|
| Line σ | 0.6…4 | 1.2 |
| Line weight | 0…1 | 0.7 |
| Levels | 3…8 | 4 |
| Line color | Schwarz / Akzent | Schwarz |

Preset `Manga`: 4 Stufen, weight 0.85, schwarz.

**Contour.** Linien nur dort, wo die Luminanz eine Stufe kreuzt. Dünn, technisch, keine Flächenfüllung.

| Regler | Bereich | Default |
|---|---|---|
| Levels | 2…12 | 5 |
| Thickness | 1…3 px | 1 |
| Color | Schwarz / Akzent / Quelle | Schwarz |
| Background | Weiß / Original | Weiß |

Preset `Topo`: 8 Stufen, 1 px, schwarz auf weiß.

**Neon Line.** Dieselbe Kantenmaske wie XDoG, Strich in Akzentfarbe, weicher Glow (vorhandene Glow-Formel, nicht ein zweites Glow-Menü).

| Regler | Bereich | Default |
|---|---|---|
| Radius σ | 0.4…6 | 1.2 |
| Glow | 0…4 | 1.5 |
| Color | Akzent / Wahl | Akzent |

Preset `Sign`: σ 1.0, Glow 2.2, Akzent.

### Phase C — nur wenn A+B sitzen

**Hatching.** Parallele Striche, Abstand aus der Luminanz. Winkel in Grad. Sieht aus wie Bleistift-Schraffur, nicht wie ein Foto.

| Regler | Bereich | Default |
|---|---|---|
| Angle | −180…180 | 45 |
| Spacing | 2…16 px | 5 |
| Thickness | 1…3 px | 1 |
| Density | 0…1 | 0.7 |
| Cross | aus / an | aus |

`Cross` an = zweite Lage bei Angle+90. Das ist Cross-Hatching, kein eigener Effekt.

**Stipple.** Punkte, Wahrscheinlichkeit aus der Luminanz, fester Seed. Kein Voronoi. Sieht aus wie Punktierung, bei kleinem Bild schnell, bei 4K nur in der Vorschau halbieren.

| Regler | Bereich | Default |
|---|---|---|
| Dot | 1…4 px | 1 |
| Density | 0.2…1 | 0.6 |
| Seed | 0…9999 | 1 |
| Paper | Weiß / Getönt | Weiß |

Nicht bauen in v1: Secord-Lloyd (zehn Iterationen über das ganze Bild), Canny als eigener Menüpunkt (XDoG deckt die Ästhetik besser; Canny bleibt interne Option, falls XDoG zu weich ist), ETF/FDoG (4–8 Pässe, eigener Shader).

## 3. Einbau in vkpaint

Nichts davon jetzt anfassen. Reihenfolge, wenn das Signal kommt.

### Menü

`EffectCategory` bekommt `LineArt` zwischen `Stylize` und `Distort`. Label `Line Art`.
`PencilSketch` und `InkSketch` in `category()` nach `LineArt` legen. `as_str` nicht ändern, sonst brechen „Zuletzt verwendet“ in den Settings.

Neue `EffectMenuId`: `XdogInk`, `CelInk`, `Contour`, `NeonLine`, später `Hatching`, `Stipple`.
`as_str`: `xdog_ink`, `cel_ink`, `contour`, `neon_line`, `hatching`, `stipple`.

### Kern

`EffectSpec` in `vpaint-core`, serde bleibt extern getaggt (`{"xdog_ink":{…}}`). Unbekannte Tags lehnt der bestehende Parser ab; alte Projekte ohne diese Tags bleiben gültig.

Nächste freie `mode_id` nach dem gelesenen Stand: **73** (NightVision ist 72). Nicht wiederverwenden, nicht Lücken füllen, falls Kimi inzwischen IDs vergeben hat. Vor dem Implementieren `mode_id` neu lesen.

CPU: `apply_effect` matcht und ruft eine Funktion auf, die eine neue `Surface` baut. Sobel/Gauß nicht duplizieren; die vorhandenen Trennungen (`gaussian_blur`, Rec.601) benutzen.
GPU: dieselbe Formel in `effect.wgsl`, bitgenau zur CPU wie bei den anderen Modi. XDoG ist zwei separable Unschärfen plus ein Pixelshader, kein Extra-Pass außer den Blurs, die es schon gibt.
Dialoge: ein Params-Struct pro Effekt in `vpaint-app/src/effects.rs`, `sanitized()`, `is_noop()`, `into_spec()`, Slider, drei Presets, Live-Preview über `EffectPreview`. Undo ist der bestehende eine History-Schritt.
Auswahl: `compose_masked_effect` unverändert. Ebenen: nur die aktive Fläche, wie heute. Keine Filter-Ebene.
Plugins: diese Effekte sind Kern, nicht ABI. Das ABI bleibt Pixel-rein und kennt die neuen IDs nicht.

### Tests, die mitkommen müssen

- NaN/Clamp jedes Reglers.
- Identität, wo sie versprochen ist (Ink strength 0, Neon glow 0 und keine Kante).
- Alpha unverändert, Eingabe nicht mutiert.
- JSON-Roundtrip.
- `mode_id` kollidiert nicht mit 0…72.
- Ein 8×8-Bild: XDoG auf einer harten Kante setzt dunkle Pixel, auf einer Fläche nicht.

## 4. Laufzeit

Richtwerte auf einer 2K-Fläche, ein CPU-Kern, bevor der GPU-Pfad da ist. Vorschau darf auf halbe Kantenlänge rechnen, das tut die bestehende Drossel schon.

| Effekt | Pässe | Erwartung |
|---|---|---|
| Pencil / Ink (schon da) | 1 Sobel | interaktiv |
| XDoG / Cel / Neon | 2 separable Blurs + 1 | wie Gaussian Blur, unkritisch |
| Contour | 1 | unkritisch |
| Hatching | 1, pro Pixel ein paar Strichtests | unkritisch |
| Stipple | 1, Hash pro Pixel | unkritisch; nicht iterativ |
| FDoG | ETF mehrere Pässe + gebogenes DoG | eigene Phase, nicht in die Vorschau ohne GPU |

Video und ASCII Wake: dieselben Kantenformeln taugen als Offline-Referenz für Linien aus einem Standbild. Sie sind kein Wallpaper-Shader und kein Glyph-Atlas. Nicht in den Effekt einbauen.

## 5. Risiken

- **ID-Kollision.** Kimi vergibt vielleicht schon `mode_id` über 72. Vor dem ersten Patch den Kommentar in `effects.rs` neu lesen.
- **Menü-Umzug.** Nur die Kategorie ändern, nicht `as_str` und nicht die JSON-Tags von Pencil/Ink.
- **XDoG-Parameter.** φ und ε aus dem Paper sind empfindlich. Defaults oben sind ein Start, keine Paper-Kopie. An einem Porträt und einer flachen Grafik nachziehen.
- **GPU-Parität.** Zwei Blur-Pässe müssen dieselben Randpixel (edge-repeat) wie die CPU sehen, sonst flackert die Vorschau beim Anwenden.
- **Stipple-Seed.** Ohne festen Seed ändert Undo das Bild. Seed ist Pflicht.
- **Nicht GPL.** Kein GEGL-`difference-of-gaussians`, kein skimage-Canny, kein G’MIC-`fx_pencil_portrait`.
- **Kein ASCII Wake.** Eigene Kategorie, eigene Dialoge, keine Glyph-Pipeline.

## Reihenfolge, wenn das Signal kommt

1. Kategorie + Umhängen von Pencil/Ink (kein neuer Shader).
2. XDoG Ink, CPU, Dialog, Tests.
3. GPU-Parität für XDoG.
4. Cel Ink und Contour (teilen die Kantenmaske).
5. Neon.
6. Hatching, dann Stipple.
7. FDoG nur, wenn 2–5 sitzen und die Vorschau unter 50 ms bleibt.

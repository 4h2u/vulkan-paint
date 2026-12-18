# vkpaint: Lücken zu Open-Source-Bildeditoren

Stand: Arbeitsbaum `/home/fj/Schreibtisch/vulkan-paint`, nur gelesen, kein Commit.
Vergleich gegen offizielle Doku, nicht gegen Marketing-Listen. Nicht-OSS ist als solches markiert.

## Quellen und Lizenzen

| Projekt | Rolle | Lizenz (offiziell) | Quelle |
|---|---|---|---|
| GIMP 3 + GEGL | Raster-Referenz | GPL-3.0-or-later | [Tools](https://docs.gimp.org/3.0/en/gimp-tools.html), [FAQ](https://www.gimp.org/docs/userfaq.html) |
| Krita 5.3 | Malen + Filter-Masken | GPL (App); Doku GFDL-1.3+ | [Filters](https://docs.krita.org/en/reference_manual/filters.html) |
| Pinta 3.1 | Paint.NET-Klon | MIT | [Metainfo](https://raw.githubusercontent.com/PintaProject/Pinta/3.1.2/xdg/com.github.PintaProject.Pinta.metainfo.xml.in) |
| MyPaint 2 | Pinsel-Engine | GPL (siehe Repo-Lizenzen) | [README](https://github.com/mypaint/mypaint) |
| Inkscape 1.4 | Vektor | GPL-2.0 | [inkscape.org](https://inkscape.org/) |
| darktable | RAW, nicht-destruktiv | GPL-3.0-or-later | [about](https://www.darktable.org/about/) |
| RawTherapee | RAW | GPL-3.0 | [rawtherapee.com](https://rawtherapee.com/) |
| digiKam | Verwaltung + Showfoto | GPL (KDE) | [Einführung](https://docs.digikam.org/en/getting_started/introduction.html) |
| GEGL | Filter-Graph | LGPL/GPL je Operation | [operations](https://www.gegl.org/operations/) |
| Paint.NET | Nicht-OSS, Vorbild von vkpaint/Pinta | seit 3.5 Freeware, nicht mehr MIT | [Blog](https://blog.getpaint.net/) |
| Photopea | Nicht-OSS, Browser | proprietär | [photopea.com](https://www.photopea.com/) |
| Photoshop / Affinity | Nicht-OSS | proprietär | nur als Funktionsnamen-Referenz |

Code nicht kopieren. GEGL/G’MIC/GIMP-Filter sind GPL: als Bibliothek einbinden würde vkpaint an GPL binden. Algorithmen neu in Rust schreiben ist der saubere Weg; G’MIC als optionaler externer Prozess ist eine spätere, klar getrennte Option.

## Was vkpaint schon hat

Geprüft in `crates/vpaint-core/src/tool.rs`, `effect_menu.rs`, `blend.rs`, `vpaint-io`.

- **29 Werkzeuge:** Pinsel, Radierer, Bleistift, Füllen, Verlauf, Klonstempel, Recolor, Pipette, Rechteck/Ellipse/Lasso/Zauberstab, Verschieben, Auswahl verschieben, Zoom, Hand, Zuschneiden, Formen (Rechteck, Ellipse, Linie, Kurve, Freihand, abgerundetes Rechteck), Text (gerastert), Wischfinger, Weich-/Scharfzeichner, Abwedeln, Nachbelichten.
- **71 Effekte** in Color / Blur / Photo / Stylize / Distort / Render: u. a. Gradationskurven, Tonwertkorrektur, Farbbalance, Lichter/Schatten, Farbton/Sättigung, Belichtung, Gauß/Bewegung/Radial/Zoom-Weichzeichner, Median, Surface Blur, Schärfen, Vignette, Schlagschatten, Kante, Öl, Kaleidoskop, Welle, Scherung. Auswahl maskiert die Anwendung.
- **Ebenen:** Gruppen, Deckkraft, Sichtbarkeit, 14 Blend-Modi, Zusammenführen, Abflachen, Duplizieren, Miniaturen.
- **Auswahl:** Rechteck, Ellipse, Lasso, Zauberstab, Kombinieren, weiche Kante, Maske transformieren.
- **I/O:** PNG (ICC → sRGB beim Import), JPEG, WebP, BMP, TGA, TIFF, QOI, DDS, GIF (lesen), JXL/AVIF über externe Tools, PDF, `.pdn`, eigenes `.vpaint`. Drucken, Scanner (`scanimage`), Screenshot.
- **Plugins:** natives ABI v1, in-process, Beispiel Sepia. Kein Skript, kein Batch.

Bewusst **nicht** als Lücke listen: Smudge, Dodge/Burn, Clone, Curves, Levels, Color Balance, Gaussian/Motion Blur, Red Eye, Vignette, Drop Shadow, Öl, Schärfen, Zauberstab, Zuschneiden, Text-Raster, PDN, Scanner-Dialog (der Dialog existiert; `UNSUPPORTED_HOTKEY_FEATURES` nennt Acquire nur als Hotkey-Lücke).

## Vergleichsmatrix

Status: **ja** / **teil** / **nein**. „Teil“ heißt: destruktiv oder nur ein Spezialfall.

| Fähigkeit | vkpaint | GIMP+GEGL | Krita | Pinta | Inkscape | darktable / RT |
|---|---|---|---|---|---|---|
| Pinsel + Dynamik/Presets | teil (Radius/Härte/Deckkraft) | ja | ja (Engine) | teil | n/a | n/a |
| Heilung / inhaltsbasiert | nein | ja (Heal) | teil | nein | nein | nein |
| Verflüssigen / Warp-Pinsel | nein | ja (Warp) | ja | nein | nein | nein |
| Perspektive / Käfig / 3D-Transform | nein | ja | teil | nein | ja (Vektor) | Perspektivkorrektur RAW |
| Frei transformieren (Griffe) | teil (Drehen/Skalieren Ebene+Auswahl) | ja | ja | ja | ja | nein |
| Text auf Pfad | nein | ja | teil | nein | ja | nein |
| Vektorpfade / boolesche Formen | nein (nur gerasterte Formen) | ja (Pfade) | Vektor-Ebenen | nein | ja | nein |
| Ebenenmaske / Filter-Maske | nein (nur Auswahlmaske) | ja | ja | teil | Clip | Masken im Darkroom |
| Einstellungsebenen, nicht-destruktiv | nein | ja | ja (Filter-Ebene) | nein | n/a | ja (RAW-Pipeline) |
| Blend-Modi | 14 | ~30+ | sehr viele | weniger | SVG-Blend | modulweise |
| CMYK / Druckseparation | nein | ja | ja | nein | teil | nein |
| RAW / Kamera-Profile | nein | über Plugins | nein | nein | nein | ja |
| PSD / ORA / XCF | nein (nur PDN + vpaint) | XCF, PSD teil | ORA, PSD teil | ORA | SVG | nein |
| Stapel / Skript / Makro | nein | Script-Fu, Python | Python | nein | Erweiterungen | Stapel, Lua (dt) |
| Animation / Zeitleiste | nein | ja (seit 3.x) | ja | nein | nein | nein |
| Farbmanagement / LUT | teil (PNG-ICC → sRGB) | ja | ja | nein | teil | ja |
| G’MIC / GEGL-Ökosystem | nein | ja | G’MIC optional | Add-ins | nein | nein |

## Top 15 fehlend

Rang nach Nutzen für einen Paint.NET-artigen Desktop-Editor, nicht nach Foto-RAW-Studio.

| # | Lücke | Wer hat es | Aufwand | Warum |
|---|---|---|---|---|
| 1 | Ebenenmasken (und Maske aus Auswahl) | GIMP, Krita | mittel | ohne sie bleibt Retusche destruktiv |
| 2 | Frei-Transform mit Griffen (Skalieren, Drehen, Scheren, Perspektive) | GIMP, Krita, Pinta | mittel | Scherung existiert nur als Effekt, nicht als Werkzeug |
| 3 | Heilpinsel / Fleckenreparatur | GIMP Heal | mittel | Klonstempel ist da, Heal fehlt |
| 4 | Mehr Blend-Modi (Soft Light, Hard Light, Hue/Sat/Color/Luminosity, Exclusion) | GIMP, Krita | klein–mittel | Shader-IDs sind schon nummeriert |
| 5 | Pinsel-Presets, Abstand, Airbrush, einfache Dynamik | GIMP, Krita, MyPaint | mittel | sonst bleibt der Pinsel ein Kreis |
| 6 | PSD- und ORA-Import (lesen reicht zuerst) | GIMP, Krita, Photopea* | groß (PSD) / mittel (ORA) | Austausch mit anderen Programmen |
| 7 | Nicht-destruktive Anpassungsebene für 4–5 Korrekturen | Krita, GIMP | groß | Kurven/Levels sind schon destruktiv da |
| 8 | Verflüssigen (Warp-Gitter, nicht KI) | GIMP Warp, Krita | groß | eigener Interaktionsmodus |
| 9 | Pfadwerkzeug + Text an Pfad (gerastert ausgeben) | GIMP, Inkscape | groß | Formen sind schon Raster |
| 10 | Makro/Stapel auf Ordner (eigene Effektliste, kein GEGL) | GIMP, darktable | mittel | ABI-Plugins können später einhängen |
| 11 | Inhaltsbasiert füllen (Patch, nicht generatives KI) | GIMP Resynthesizer* / PS* | groß | Forschung, nicht GPL-Code übernehmen |
| 12 | Farbmanagement: Anzeigeprofil, Softproof, exportiertes ICC | GIMP, Krita, darktable | mittel | `vpaint-color` kann schon wandeln |
| 13 | Ausrichtungs-/Messwerkzeug, Hilfslinien, magnetisches Raster | GIMP, Inkscape, Pinta | klein–mittel | Raster/Lineale sind schon da |
| 14 | Animationsstreifen (GIF/WebP-Frames, keine Krita-Timeline) | GIMP, Photopea* | groß | GIF wird heute nur gelesen |
| 15 | Optionales G’MIC als externer Prozess, nicht gelinkt | Krita, GIMP | mittel | GPL-Grenze halten |

\* Nicht-OSS oder separates Plugin, nicht Kern von GIMP.

Bewusst später, nicht in den Top 15 für dieses Produkt: RAW-Entwicklung (darktable/RawTherapee sind die richtigen Programme), CMYK-Separation, voller SVG-Editor, Zeitleisten-Animation wie Krita, generatives Inpainting.

## Roadmap

### Schnell (Tage, wenig Architektur)

- Blend-Modi Soft Light, Hard Light, Exclusion, Hue, Saturation, Color, Luminosity im vorhandenen Shader. Abhängigkeit: keine. Lizenz: eigene Formeln.
- Hilfslinien ziehen, Ausrichten an Auswahl/Dokument, Messlinie. Lineale existieren.
- Airbrush = Pinsel mit Abstand/Fluss. Kein neues Werkzeug-Enum nötig, nur Optionen.
- „Maske aus Auswahl“ als Alpha-Kanal der Ebene vorbereiten, auch wenn die UI zuerst nur „Auswahl als Maske anwenden“ ist.
- Effekt-Favoriten sind da (5 zuletzt). Daraus einen kleinen „Wiederholen + zuletzt“-Workflow schärfen, kein neues System.

### Mittel (Wochen)

- Ebenenmaske: zweite Surface pro Ebene, GPU-Composite erweitern. Größter Hebel gegenüber Pinta.
- Transform-Werkzeug: Bounding-Box, Scheren, Perspektive als eine Geste. Scherung/Drehen/Skalieren existieren getrennt.
- Heilpinsel: gewichtetes Klonen aus der Umgebung (nicht Resynthesizer). Klonstempel ist die Vorlage.
- ORA (ZIP + PNG-Stapel, offen dokumentiert) vor PSD. PSD nur lesend und unvollständig ankündigen.
- Stapel: Ordner, eine Effektkette, PNG/JPEG raus. Kein Skript nötig.
- Anzeige-ICC und „in sRGB exportieren“ explizit machen. Die Wandlung beim PNG-Import ist schon da.

### Groß (Monate, eigene Wetten)

- Nicht-destruktive Anpassungsebene nur für Kurven, Tonwert, Farbton/Sättigung, Belichtung. Nicht den ganzen Effektkatalog nicht-destruktiv machen.
- Warp-Gitter (Verflüssigen) als eigene Surface-Deformation, CPU-Referenz plus Compute-Shader.
- Pfad → Raster (Text an Pfad, Strich aus Pfad). Inkscape nicht einbetten.
- Frame-Streifen für GIF/WebP, Export über vorhandene Encoder. Keine Audio-/Kamera-Timeline.
- Plugin-ABI um „Werkzeug“ erweitern, nicht nur Pixel-Effekt. G’MIC nur als optionaler Subprozess, klar als GPL-Fremdprogramm gekennzeichnet.

## Was wir nicht nachbauen sollten

- GEGL-Graph oder GIMP-Script-Fu einlinken (GPL, falsche Architektur).
- RAW-Modul (darktable/RawTherapee, [darktable about](https://www.darktable.org/about/), [RawTherapee](https://rawtherapee.com/)).
- Voller Illustrator-Ersatz (Inkscape, [inkscape.org](https://inkscape.org/)).
- Foto-DAM (digiKam, [docs.digikam.org](https://docs.digikam.org/en/getting_started/introduction.html)).
- Photopea-PSD-Vollständigkeit. Photopea ist proprietär und kein Vorbild zum Kopieren ([photopea.com](https://www.photopea.com/)).

## Fazit

vkpaint ist kein leerer Paint-Klon: Pinsel, Auswahl, 71 Effekte, Ebenengruppen, PDN, Druck und Scanner sind da. Die Lücke zu GIMP/Krita ist nicht „noch ein Weichzeichner“, sondern **Masken, Transform-Griffe, Heilung, mehr Blend-Modi, Austauschformate und ein bisschen Nicht-Destruktivität**. Pinta bleibt der engste OSS-Vergleich (MIT, Paint.NET-artig, weniger Effekte als vkpaint). GIMP/Krita sind die Decke, nicht das nächste Release.

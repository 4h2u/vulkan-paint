# Vulkan Paint (`vpaint`)

Linux-native Bildeditor in **Rust**, mit **wgpu/Vulkan**-GPU-Komposition. Der
funktionale und architektonische Nachbau orientiert sich an Paint.NET 5.2.1;
es wird **kein Paint.NET-Code** verwendet oder gelinkt. Die Paint.NET-Reports
dienten ausschließlich als Verhaltens-/Architektur-Referenz.

## Status

**v0.1 MVP läuft** (Stand 2026-12-18):

- **Sakura-UI als Default** (Dark/Light bleiben wählbar), **englische Oberfläche**;
  Theme- und Font-Selector direkt in der Seitenleiste; UI-Standardschrift **Lato Thin**
  (Lato Light/Regular, DejaVu Sans, Shippori Mincho wählbar), inklusive
  Shippori-Fallback für Japanisch; sichtbare Hintergrundsymbolik (Seigaiha,
  Sakura-Zweig, Ensō/朝, Katze, Illustration) hinter den Panels und im
  Canvas-Hintergrund; Washi-Rahmen und Sakura-Lineale
- **Drag & Drop:** Bilder aus Dateimanager/Browser/Firefox; unter Linux startet
  vpaint dafür über **X11/XWayland** (XDND), weil winit unter Wayland kein
  Datei-DnD liefert; Drop von mehreren Dateien/`file://`-URIs und `Ctrl`-Drop
  als Ebene werden unterstützt
- Dokument-/Layer-Modell mit RGBA8-Surfaces, Sichtbarkeit, Opacity,
  **14 Blend-Modi** (Normal … Xor)
- **Layer-Gruppen** (eine Ebene): Baum-Panel, Gruppen-Opacity/Blend/Visibility,
  Group/Ungroup, In-Gruppe-verschieben, GPU-Rendering über flache Renderliste
- GPU-Compositor über **Vulkan** (AMD RADV getestet) mit WGSL-Compute,
  Ping-Pong-Texturen und sRGB-Display-Textur für egui
- Brush/Eraser mit Radius, Härte, Opacity, Spacing und Selection-Clipping
- Rechteck-/Ellipse-/Lasso-Auswahl mit **Replace/Add/Subtract/Intersect/Xor**
  (ComboBox + Shift/Alt/Ctrl-Modifier), **Feather**, **Magic Wand** (W),
  Fill, Move, Eyedropper, Delete
- **Bildoperationen:** Crop/Crop-to-Selection, Rotate 90° CW/CCW, freie Rotation,
  Flip H/V, Resize (Nearest/Bilinear) mit Aspect-Lock, Canvas-Größe mit 3×3-Anker
  und optionaler Füllfarbe
- **Layer-Transformationen:** aktive Bitmap-Ebene 90°/180°/frei drehen,
  **frei skalieren** (Rotate/Zoom-Dialog), horizontal/vertikal spiegeln
  (Dokumentgröße bleibt, Undo)
- **Bild als Ebene importieren** (Datei-Menü oder Ctrl+Drag&Drop), zentriert/geclippt
- **Formen:** Rechteck (U), Ellipse (O), Linie (L), Filled/Outline + Konturbreite
- **Farbverlauf (G):** Linear/Radial, Primär→Sekundärfarbe, Live-Vorschau, Selection
- **Kopierstempel (S):** Alt+Klick Quelle, Snapshot ohne Feedback, Selection/Undo
- **Bleistift (P)**, **Freiform-Form (K)** und **Kurve (O-Gruppe)**
- **Farbe ersetzen (R):** Klick sampelt Ziel-Farbe, Ziehen ersetzt per Toleranz,
  Alpha bleibt
- **Move (M):** ganze Ebene oder – bei aktiver Auswahl – nur die ausgewählten
  Pixel mit mitwandernder Selection
- **Auswahl:** Select All (Ctrl+A), Invertieren (Ctrl+I), Deselect (Esc);
  **Copy Merged** (Ctrl+Shift+C) aus dem Composite
- **Text (T):** fontdue/DejaVu Sans, mehrzeilig, Wortumbruch, Größe/Farbe,
  **Fett/Kursiv**, Ausrichtung links/zentriert/rechts, Selection-Clipping
- Undo/Redo mit 64 Snapshots (Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y) und
  **Verlauf-Panel** mit Labels, Undo-/Redo-Listen und Sprung zu Zuständen
- **GPU-Performance:** Layer-Textur-Cache (0 Uploads bei unveränderten Layern)
  und **Dirty-Rect-Uploads** für Pinselstriche (nur geänderte Region, bis 4096×
  weniger Upload-Bytes), bit-identisches Rendering
- **GPU-Effekte:** Invert, Grayscale, Brightness/Contrast, Sepia, Gauß-Blur,
  Levels, Posterize, Pixelate, Edge Detect, Threshold, Noise, Sharpen, Emboss,
  Curves, Glow, Oil Paint, Motion Blur, Pencil Sketch, Hue/Saturation,
  Exposure, Temperature/Tint, Desaturate, Invert Alpha, Auto Level, Vignette,
  Ink Sketch, Clouds, Drop Shadow, Outline, Sharpen (Laplacian), Emboss
  (Directional), Radial Blur, Zoom Blur, Bulge, Twist, Black & White,
  Median Blur, Surface Blur, Red Eye Removal, Fragment Blur, Tile,
  Color Balance, Highlights/Shadows, Julia-Fraktal und Mandelbrot über
  Vulkan-Compute mit CPU-Referenz, Selection-Maskierung, Undo und
  automatischem CPU-Fallback
- **Effekt-Vorschau:** CPU-Thumbnail (max. 256 px, Selection-Maske, Cache) in
  allen 13 Effekt-Dialogen, global zuschaltbar
- Import: PNG/JPEG/WebP/BMP/GIF/TGA/TIFF/QOI/DDS/AVIF, **JXL** (optional via
  libjxl-CLI), **PDN3** (Paint.NET-Projekt, alle Layer/Metadaten);
  Export: PNG/JPEG/WebP/BMP/TGA/TIFF/QOI/DDS, **PDN3**,
  **JXL**, **AVIF**, **PDF** (A4/Letter/Bildgröße); `.vpaint` v2 mit Layer-Baum
- eframe/egui-Editor: Menü, Toolbar, Canvas mit Zoom/Pan, Layer-Baum mit
  **Thumbnails**, Eigenschaften-Panel, Color-Picker, Brush-Settings, Drag&Drop
- **Paint.NET-Hotkeys** (Werkzeuge, Gruppen-Cycle, Menü-/Anpassungs-
  Shortcuts, Zoom/Pan/Move Selection)
- **Multi-Dokument-Tabs** mit getrennter History, Dirty-Prompt, Tab-Navigation
  (Ctrl+Tab/1–9), **Alle speichern** und Ctrl+W/Q
- **Drucken / PDF-Vorschau** über CUPS (`lp`) bzw. `xdg-open`
- **Acquire** aus Screenshot (spectacle/gnome-screenshot/grim/scrot),
  Zwischenablage oder **SANE-Scanner** (`scanimage`) als neuer Tab
- **Single-Instance** via Unix-Socket (Pfade an laufende Instanz) und
  **Crash-Log** unter `~/.local/state/vpaint`
- **Desktop-Thumbnailer** (`--thumbnail`) für Bild-/Projektdateien
- **Portable-Modus** (`--portable`) mit Settings/Plugins/Crashes neben dem Binary
- **AppImage-Paketierung** (`scripts/build-appimage.sh`), erweiterte
  MIME-/Desktop-Zuordnungen inkl. `.pdn`
- **Flatpak-Manifest + AppStream-Metadaten** (`scripts/build-flatpak.sh`)
- **Release-Tarball** (`scripts/package-release.sh`) und **GitHub-Actions-CI**
- **System-Schriftfamilien** fürs Text-Werkzeug (fontdb/fontconfig)
- **Settings-Persistenz** (XDG JSON, atomar), **Einstellungen-Dialog**
  (Undo-Limit, Undo-Speicher, Checkerboard, Grid/Lineale,
  **Theme- und Font-Selector**), **MRU** (max. 10)
- **Clipboard nach Paint.NET:** `Ctrl+C` kopiert die Auswahl (mit Maske/Ursprung)
  oder die aktive Ebene; `Ctrl+X` schneidet aus und lässt die Auswahl bestehen;
  `Ctrl+V` fügt sofort auf der aktiven Ebene an der Kopier-/Maskenposition ein
  und startet eine MovePixels-Transaktion (Pixel sofort ausgewählt, kein
  Enter/Esc-Commit); `Ctrl+Shift+V` fügt in eine neue Ebene darüber ein;
  `Ctrl+Alt+V` öffnet ein neues Bild/Tab; `Ctrl+Shift+C` kopiert das Composite.
  Externe Clipboard-Bilder bekommen eine Rechtecksmaske bei `(0,0)`.
  Ist das Bild größer als der Canvas, fragt vpaint **Expand Canvas / Keep Canvas
  (clip) / Cancel**; Expand wächst links/oben und erhält Pixel sowie Maskenursprung.
  **Edit → Copy Selection** und **Edit → Paste Selection** unterstützen
  Replace / Add (Union) / Subtract / Intersect / Xor für reine Auswahlgeometrie
  (soft coverage, ein Selection-History-Schritt; App-intern, Pixel unverändert).
- **Farbwahl** mit HSV-Slidern, Hex-Feld und 24-Farben-Palette für Primär/Sekundär
- **Canvas-Overlays:** optionales Dokumentraster, Lineale mit Ticks/Labels und
  Mauspositions-Marker
- **DPI/Auflösung:** neue Dokumente und Bild-Skalierung mit DPI, Statusbar,
  Projektformat v2
- **Ebenen-Eigenschaften** (Name/Sichtbarkeit/Opacity/Blend, Doppelklick) und
  **Bild-Informationen** (Maße, DPI, Ebenen, Auswahl, Backend)
- **Native Effekt-Plugins** (ABI v1): `.so` aus
  `~/.local/share/vpaint/plugins`, dynamisches Plugins-Menü, generische
  Parameter-Dialoge, Sample-Plugin Sepia
- **ICC-Farbmanagement:** PNG-iCCP-Import wird nach sRGB konvertiert
  (`vpaint-color`, lcms2 zur Laufzeit, Fallback ohne Profil)
- Automatisierte Tests: `cargo test --workspace` (App-Crate zuletzt 291 Tests), Clippy/Fmt clean

**Bewusst noch offen** (Stand 2026-12-18, siehe auch
`docs/FEATURE-MATRIX.md`):

- Effekt-**Breite** (Legacy-/Stylize-Effekte, Effect-Broadening), weitere
  Paint.NET-Detaildialoge.
- Selection-only Clipboard ist App-intern (kein OS-Clipboard-Roundtrip, keine
  eigenen Hotkeys); Bild-Clipboard/Browser-Paste bleibt unverändert.
- Einige UI-/Doku-Texte außerhalb der bereits englischen Oberfläche.

## Voraussetzungen

- Linux x86_64, Rust **1.98.1** (`rust-toolchain.toml`)
- Vulkan-Loader + ICD (getestet: Vulkan 1.4.363, AMD Radeon 780M, RADV/Mesa 26.3.1)
- Für die UI: X11 oder Wayland; kein Windows/WPF nötig. Für Datei-Drag&Drop
  unter KDE startet vpaint über X11/XWayland (XDND), da winit/Wayland keine
  Datei-Drops liefert.

## Bauen und starten

```bash
cd '/home/fj/Schreibtisch/vulkan-paint'
cargo build --release -p vpaint-app
./target/release/vpaint                      # neue Datei
./target/release/vpaint bild.png             # Bild/Projekt öffnen
./target/release/vpaint --version
```

Die App nutzt **ausschließlich den Vulkan-Backend** (`wgpu::Backends::VULKAN`);
ohne Vulkan-Adapter startet sie mit einer klaren Fehlermeldung und ohne
stillen GL-/CPU-Fallback der Anzeige.

## Linux-Installation (lokal, ohne Root)

Für Startmenü, Icon und die Zuordnung von `*.vpaint`-Dateien gibt es ein
lokales Installationsskript. Standardpräfix ist `~/.local`:

```bash
scripts/install-local.sh
```

Das Skript baut bei Bedarf `target/release/vpaint` (`cargo build --release -p
vpaint-app`) und installiert:

| Inhalt | Ziel unter `$PREFIX` (Default `~/.local`) |
|---|---|
| Binary | `lib/vpaint/vpaint` mit Symlink `bin/vpaint` |
| Icon (SVG) | `share/icons/hicolor/scalable/apps/vpaint.svg` |
| Desktop-Datei | `share/applications/vpaint.desktop` (`Exec=vpaint %F`, Icon `vpaint`, `application/x-vpaint` + Bildformate) |
| MIME-Typ | `share/mime/packages/vpaint.xml` (`*.vpaint` = `application/x-vpaint`) |

`update-desktop-database`, `update-mime-database`, `gtk-update-icon-cache` und
`xdg-mime` werden **best effort** ausgeführt; fehlende Werkzeuge brechen die
Installation nicht ab. Ein anderes (schreibbares) Präfix lässt sich über die
Umgebungsvariable `PREFIX` wählen:

```bash
PREFIX="$HOME/.local" scripts/install-local.sh   # Standard
PREFIX=/tmp/vpaint-test scripts/install-local.sh # z. B. zum Testen
```

Deinstallieren entfernt ausschließlich die eigenen Dateien (fremde Inhalte in
den Zielverzeichnissen bleiben unangetastet):

```bash
scripts/install-local.sh --uninstall
# alternativ: PREFIX=/tmp/vpaint-test scripts/uninstall-local.sh
```

Damit `vpaint` direkt im Terminal startet, muss `$PREFIX/bin` im `PATH` liegen
(z. B. `export PATH="$HOME/.local/bin:$PATH"`). Aufruf: `vpaint [DATEI]`.

## Steuerung

| Eingabe | Wirkung |
|---|---|
| `B`, `E`, `M`, `F`, `I` | Brush, Eraser, Move, Fill, Eyedropper |
| Rechteck-/Ellipse-/Lasso-Tool | Auswahl aufziehen |
| `Ctrl+Z`, `Ctrl+Shift+Z` / `Ctrl+Y` | Undo/Redo |
| `Ctrl+S`, `Ctrl+Shift+S`, `Ctrl+O`, `Ctrl+N` | Speichern/Speichern unter/Öffnen/Neu |
| Mausrad / Mittelmaustaste | Pan |
| `Ctrl+Mausrad` | Zoom (Cursoranker) |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | Auswahl/Ebene kopieren, ausschneiden, nach Paint.NET einfügen (sofort ausgewählt, Move) |
| `Ctrl+Shift+V`, `Ctrl+Alt+V`, `Ctrl+Shift+C` | In neue Ebene einfügen, neues Bild/Tab, Composite kopieren |
| `Entf` | Auswahl löschen / Layer leeren |
| Rechtsklick | Farbe aufnehmen (Pipette) |
| Drag&Drop | Bild/Projekt öffnen |
| Theme/Font | Direkt in der rechten Seitenleiste wählbar |

## Architektur

```
Bilddatei ──vpaint-io──▶ Document (vpaint-core, CPU Source of Truth)
                              │  Layer-Surfaces (RGBA8)
                              ▼
                    GpuEngine::composite(doc)
                              │  WGSL-Compute, Vulkan
                              ▼
                    Rgba8UnormSrgb Display-Textur
                              │  egui_wgpu native texture
                              ▼
                         egui-Canvas
```

Crates:

| Crate | Inhalt |
|---|---|
| `vpaint-core` | Document, Layer, Surface, Selection, History, Brush, Blend, Tool |
| `vpaint-gpu` | wgpu/Vulkan-Compositor, Layer-Upload, Ping-Pong, Shader, Resize |
| `vpaint-io` | Bildimport/-export, `.vpaint`-Projektformat, Limits/Atomarität |
| `vpaint-app` | eframe/egui-Editor, Canvas, Panels, Aktionen, GPU-Bridge |

Details: `docs/ARCHITECTURE.md`, `docs/API-CONTRACT.md`, `docs/TESTING.md`,
`docs/FEATURE-MATRIX.md` (Paint.NET-Paritätsplan), `docs/IMAGE-OPS.md`, `docs/SELECTION-TOOLS.md`, `docs/SHAPES-TEXT.md`, `docs/LAYER-GROUPS.md`, `docs/SETTINGS-CLIPBOARD.md`.

## Tests

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
bash scripts/headless-gpu-check.sh
bash scripts/test-all.sh --clippy --with-gpu
```

Automatisierte Tests: `cargo test --workspace` (App-Crate zuletzt **291 Tests**;
Workspace-/QA-Suiten laufen mit). Headless-Vulkan-Checks über
`scripts/headless-gpu-check.sh`; Adapter zuletzt `AMD Radeon 780M (RADV PHOENIX)`.

## Reverse-Engineering-Grundlage

Die Paint.NET-5.2.1-Analyse (Architektur, Core, Rendering, FileTypes/Plugins,
Native/Trust, UI) liegt unter:

```text
/home/fj/Schreibtisch/re tools/reports/paintnet-reverse/
```

Speziell Clipboard/Selection/Paste: `60-clipboard-selection.md` (zword, MethodDef-/Artefakt-IDs).

Die dort dokumentierten Tokens/Artefakte sind Referenz, nicht kopierter Code.

## Bekannte Grenzen

- Selection-only Clipboard ist App-intern (kein OS-Clipboard, keine Hotkeys).
- Effektpalette und einige Paint.NET-Detaildialoge sind noch nicht vollständig.
- Datei-Drag&Drop benötigt unter Linux den X11/XWayland-Pfad; Wayland-only
  Umgebungen ohne XWayland können keine Datei-Drops empfangen.
- Der X11-Start wird nur erzwungen, wenn `DISPLAY` und `XAUTHORITY` (oder
  `~/.Xauthority`) vorhanden sind; sonst bleibt Wayland aktiv.

## Nächste Schritte (Priorität)

1. Effekt- und Dialog-Breite weiter an Paint.NET annähern.
2. Optional: Selection-Clipboard über das OS-Clipboard + eigene Hotkeys.
3. Weitere UI-/Doku-Texte auf Englisch vereinheitlichen.
4. Performance und Speicherverbrauch bei großen Dokumenten/Layerstapeln prüfen.

## Lizenz

Vulkan Paint ist **MIT OR Apache-2.0** lizenziert:

- [LICENSE-MIT](LICENSE-MIT)
- [LICENSE-APACHE](LICENSE-APACHE)
- [THIRD-PARTY.md](THIRD-PARTY.md) — Übersicht der Dependencies und Assets

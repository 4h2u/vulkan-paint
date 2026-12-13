# Settings, MRU und Clipboard (v0.4)

## Settings-Persistenz

`PersistedSettings` in `crates/vpaint-app/src/settings.rs`:

- Felder: version, Farbe, Brush (Radius/Härte/Opacity), Shape-Style/Stroke,
  `recent_files` (max 10), `last_path`
- Pfad: `$XDG_CONFIG_HOME/vpaint/settings.json`,
  Fallback `~/.config/vpaint/settings.json`
- Laden: fehlende oder korrupte Datei → Defaults (kein Panic), Werte sanitisiert
- Speichern: atomar (Temp + fsync + Rename), Autosave ~1×/s bei Änderungen und
  beim App-Exit
- Beim Start werden Farbe/Pinsel/Formen und MRU angewendet

## MRU

Datei → **Zuletzt geöffnet**:

- max. 10 Pfade, neueste zuerst, dedupliziert
- nur existierende Pfade klickbar, Tooltip bei fehlenden
- „Liste leeren“
- Update nach Open/Save; `last_path` als Fallback

## Clipboard

| Aktion | Verhalten |
|---|---|
| Ctrl+C | aktive Bitmap-Ebene kopieren; mit Auswahl nur Selection-Bounds + Coverage |
| Ctrl+X | Copy + Auswahl leeren (History) |
| Ctrl+V | Clipboard-Bild als neue Ebene „Eingefügt“ (Top-Left, auf Canvas geclippt, History, GPU dirty) |

- `arboard::ImageData`, RGBA8; Konvertierungs-/ClipboardImage-Helfer testbar
- keine Panic bei fehlender/leerer Zwischenablage → Statusmeldung
- Gruppen-Auswahl: Copy/Cut gesperrt; Clipboard ist app-privat (kein lib-Target),
  daher headless über App-Unit-Tests verifiziert, System-Clipboard nur manuell

## Verifikation

- App: 72 Tests (8 Settings, 9 Clipboard, 2 MRU, 10 Text, restliche UI/Core-nahe)
- QA extern: Workspace-/GPU-Lauf und beobachtbare Settings-Datei
- Gesamt: 379 Workspace + 269 QA, 27 Headless-Vulkan-Tests

## Erweiterte Einstellungen (v1.12)

- **Undo-Limit** 1–256 (Default 64), wirkt sofort via `History::set_limit`
- **Checkerboard** an/aus (Default an), Zellgröße 4–64 (Default 8)
- Canvas zeichnet Transparenz als zoom-skaliertes 2×2-Schachbrett,
  am Dokument-Origin verankert (pan-korrekt)
- Dialog **Bearbeiten → Einstellungen…** zeigt Undo-Limit, Checkerboard,
  GPU-Backend-Info; Reset/OK/Esc; Autosave

## Theme (v1.70)

- Einstellungen → Theme: **Dunkel** (Default) oder **Hell**
- wirkt sofort über `egui::Visuals::dark()/light()`
- wird in den Settings gespeichert und beim Start geladen
- Dokument/History/Dirty bleiben unberührt

## Paste-Varianten (v1.74)

- **Ctrl+Shift+V** / Bearbeiten → „In neue Ebene einfügen“:
  - Clipboard-Bild zentriert (größere Bilder an Rändern geclippt)
  - neue **Top-Level-Bitmap-Ebene** „Eingefügt“ über der aktiven
  - ein History-Schritt
- **Ctrl+Alt+V** / „In neues Bild einfügen“:
  - Clipboard-Bild als **neuer Tab**
- ohne Bild: nur Statusmeldung
- Copy/Cut/Paste/Copy-Flattened unverändert

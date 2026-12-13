# Acquire: Screenshot & Zwischenablage (v1.58)

## Bildschirmfoto

**Datei → Acquire → Bildschirmfoto…**

Verwendet das erste verfügbare Werkzeug:

1. `spectacle -b -n -o <tmp.png>`
2. `gnome-screenshot -f <tmp.png>`
3. `grim <tmp.png>`
4. `scrot <tmp.png>`

- Argumente getrennt, keine Shell
- temporäres PNG im Temp-Verzeichnis
- danach `load_image` und **neuer Tab**
- fehlt ein Werkzeug oder liefert es kein Bild: Status-/Fehlermeldung mit
  Installationshinweis, kein Panic
- Temp-PNG wird aufgeräumt

## Aus Zwischenablage

**Datei → Acquire → Aus Zwischenablage**

- arboard-Bild → straight RGBA
- Surface/Dokument bauen → neuer Tab
- ohne Bild/Clipboard-Zugriff sauberer Fehlerstatus

## Tests

- Command-Resolver/Priorität/getrennte Argumente (keine Injection)
- RGBA→Surface inkl. Alpha/Größen-/Bounds-Validierung
- Temp-Pfad, Fehlerpfade, Clipboard-Fehler headless

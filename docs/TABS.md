# Multi-Dokument-Tabs (v1.55)

## Bedienung

- Tab-Leiste unter der Menüleiste
- Klick wechselt Tab (Dokument, History, Zoom/Pan, Pfad, Dirty getrennt)
- **×** schließt; bei ungespeicherten Änderungen Prompt
- **+** neuer leerer Tab
- **Ctrl+W** schließt aktiven Tab, **Ctrl+Q** beendet
- letzter Tab → neues leeres Dokument (nie 0 Tabs)
- Datei → Neu/Öffnen erzeugt neuen Tab; eine unbenutzte leere Session
  wird ersetzt; Drag&Drop/CLI öffnet im aktiven Tab
- Speichern/Exportieren wirkt auf den aktiven Tab; Name/Fenstertitel und
  Dirty-Marker („•“) werden aktualisiert

## Session

`DocumentSession { doc, history, path, dirty, zoom, offset, fit_pending, name }`

- Beim Wechsel werden die aktiven Felder in die Session gestasht und die
  Ziel-Session geladen; GPU wird neu komponiert, `fit_pending` gesetzt
- History/Undo bleibt pro Tab getrennt
- Live-Effektvorschau/Dialoge werden beim Tab-Wechsel verworfen

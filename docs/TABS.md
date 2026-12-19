# Multi-Document Tabs (v1.55)

## Controls

- Tab bar below the menu bar
- Click switches tab (document, history, zoom/pan, path, dirty kept separate)
- **×** closes; prompt on unsaved changes
- **+** new empty tab
- **Ctrl+W** closes the active tab, **Ctrl+Q** quits
- Last tab → new empty document (never 0 tabs)
- File → New/Open creates a new tab; an unused empty session
  is replaced; drag&drop/CLI opens in the active tab
- Save/Export applies to the active tab; name/window title and
  dirty marker ("•") are updated

## Session

`DocumentSession { doc, history, path, dirty, zoom, offset, fit_pending, name }`

- On switching, the active fields are stashed into the session and the
  target session loaded; GPU is recomposited, `fit_pending` set
- History/undo stays separate per tab
- Live effect preview/dialogs are discarded on tab switch

## Navigation & Save All (v1.68)

- Ctrl+Tab / Ctrl+PgDn: next tab (wrap)
- Ctrl+Shift+Tab / Ctrl+Shift+PgUp: previous
- Ctrl+1…8: tab 1…8, Ctrl+9: last
- Ctrl+Alt+S / File → Save All:
  - Saves all tabs with a path and dirty flag
  - Unnamed tabs are skipped and counted
  - Errors are collected, no abort
  - No undo steps

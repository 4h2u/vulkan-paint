# Single-Instance & Crash-Log (v1.61)

## Single-Instance

- Socket: `$XDG_RUNTIME_DIR/vpaint.sock`
  - Fallback: `/tmp/vpaint-<uid>.sock`
- Zweiter Start sendet Dateipfade **NUL-getrennt** an die laufende Instanz
  und beendet sich mit Exit 0
- Erste Instanz:
  - bindet den Socket (Rechte 0600)
  - Listener-Thread → `mpsc` → App
  - öffnet übermittelte Pfade als **neue Tabs**
- Stale Socket (Connection refused) wird entfernt und neu gebunden
- Fehler blockieren den Start nicht (`Unavailable`)

## Crash-Log

- Panic-Hook schreibt
  `$XDG_STATE_HOME/vpaint/crash-<unix_ts>.log`
  (Fallback `~/.local/state/vpaint`)
- Inhalt: Zeit, Message, Location, Backtrace (falls verfügbar)
- ruft den vorherigen Hook auf
- Schreibfehler werden ignoriert

## Tests

- Socket-Pfad/Fallback, 0600, NUL-Handoff, stale-Rebind
- Crash-Pfad/-Inhalt/Hook-Verkettung, unschreibbare Pfade ohne Panic

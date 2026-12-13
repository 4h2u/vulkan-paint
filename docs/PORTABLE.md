# Portable-Modus (v1.63)

## Start

```bash
vpaint --portable
VPAINT_PORTABLE=1 vpaint
```

- `--portable` gewinnt gegenüber der Env-Variable
- Env aktiv: `1`/`true`/`yes`; aus: `0`/`false`/leer
- mit Dateipfaden und `--help` kombinierbar
- `--thumbnail` bleibt GUI-los

## Pfade

| Bereich | Portable | Default |
|---|---|---|
| Settings | `<exe>/vpaint-settings.json` | `$XDG_CONFIG_HOME/vpaint/settings.json` |
| Plugins | `<exe>/plugins/` | `~/.local/share/vpaint/plugins` |
| Crash-Logs | `<exe>/crashes/` | `$XDG_STATE_HOME/vpaint/` |

Single-Instance-Socket und MRU bleiben unverändert.

## Tests

- Pfadauflösung (Fallback `.` bei relativem Namen)
- Env-/CLI-Aktivierung
- Settings-Roundtrip im Portable-Verzeichnis
- Plugin-Dir/Fallback, Crash-Pfad
- XDG bleibt unberührt

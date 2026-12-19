# Portable Mode (v1.63)

## Start

```bash
vpaint --portable
VPAINT_PORTABLE=1 vpaint
```

- `--portable` takes precedence over the env variable
- Env active: `1`/`true`/`yes`; off: `0`/`false`/empty
- Combinable with file paths and `--help`
- `--thumbnail` remains GUI-less

## Paths

| Area | Portable | Default |
|---|---|---|
| Settings | `<exe>/vpaint-settings.json` | `$XDG_CONFIG_HOME/vpaint/settings.json` |
| Plugins | `<exe>/plugins/` | `~/.local/share/vpaint/plugins` |
| Crash logs | `<exe>/crashes/` | `$XDG_STATE_HOME/vpaint/` |

Single-instance socket and MRU remain unchanged.

## Tests

- Path resolution (fallback `.` for a relative name)
- Env/CLI activation
- Settings roundtrip in the portable directory
- Plugin dir/fallback, crash path
- XDG remains untouched

# Single Instance & Crash Log (v1.61)

## Single Instance

- Socket: `$XDG_RUNTIME_DIR/vpaint.sock`
  - Fallback: `/tmp/vpaint-<uid>.sock`
- A second start sends file paths **NUL-separated** to the running instance
  and exits with exit 0
- First instance:
  - Binds the socket (permissions 0600)
  - Listener thread → `mpsc` → app
  - Opens submitted paths as **new tabs**
- Stale socket (connection refused) is removed and rebound
- Errors do not block startup (`Unavailable`)

## Crash Log

- Panic hook writes
  `$XDG_STATE_HOME/vpaint/crash-<unix_ts>.log`
  (fallback `~/.local/state/vpaint`)
- Content: time, message, location, backtrace (if available)
- Calls the previous hook
- Write errors are ignored

## Tests

- Socket path/fallback, 0600, NUL handoff, stale rebind
- Crash path/content/hook chaining, unwritable paths without panic

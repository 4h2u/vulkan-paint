//! Crash-Log: Panic-Hook schreibt Meldung, Location und Backtrace nach
//! `$XDG_STATE_HOME/vpaint/crash-<unix_ts>.log` (Fallback
//! `~/.local/state/vpaint`). Schreibfehler werden ignoriert; der vorherige
//! Panic-Hook wird immer noch aufgerufen.

use std::backtrace::Backtrace;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static CRASH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Zustandsverzeichnis für Crash-Logs.
pub(crate) fn state_dir() -> PathBuf {
    if let Some(state_home) = std::env::var_os("XDG_STATE_HOME") {
        PathBuf::from(state_home).join("vpaint")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("vpaint")
    } else {
        std::env::temp_dir().join("vpaint-state")
    }
}

/// Zustandsverzeichnis: Portable-Modus (`<exe>/crashes`), sonst XDG/HOME.
pub(crate) fn state_dir_in(portable_root: Option<&Path>) -> PathBuf {
    portable_root
        .map(|root| root.join("crashes"))
        .unwrap_or_else(state_dir)
}

/// Crash-Log-Pfad mit optionalem Portable-Verzeichnis.
#[cfg(test)]
pub(crate) fn crash_log_path_in(portable_root: Option<&Path>, timestamp: u64) -> PathBuf {
    state_dir_in(portable_root).join(format!("crash-{timestamp}.log"))
}

/// Aktueller Unix-Zeitstempel (Sekunden).
pub(crate) fn unix_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn next_crash_log_path(portable_root: Option<&Path>) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = CRASH_COUNTER.fetch_add(1, Ordering::Relaxed);
    state_dir_in(portable_root).join(format!(
        "crash-{nanos}-{}-{counter}.log",
        std::process::id()
    ))
}

/// Formatierter Crash-Log-Inhalt (Message, Location, Backtrace).
pub(crate) fn format_crash_log(
    message: &str,
    location: Option<&str>,
    backtrace: &Backtrace,
) -> String {
    format!(
        "Vulkan Paint crash log\n\
         =====================\n\
         Message: {message}\n\
         Location: {}\n\
         Time (unix): {}\n\
         Backtrace:\n{backtrace}\n",
        location.unwrap_or("<unbekannt>"),
        unix_timestamp()
    )
}

/// Schreibt das Log (legt das Verzeichnis an); Fehler werden ignoriert.
pub(crate) fn write_crash_log(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    std::io::Write::write_all(&mut file, content.as_bytes())
}

/// Panic-Hook mit optionalem Portable-Verzeichnis.
pub(crate) fn install_hook_in(portable_root: Option<PathBuf>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string panic>".to_owned());
        let location = info.location().map(|location| location.to_string());
        let backtrace = Backtrace::force_capture();
        let content = format_crash_log(&message, location.as_deref(), &backtrace);
        // Schreibfehler nie fatal: Crash-Log ist Diagnose, kein Muss.
        let _ = write_crash_log(&next_crash_log_path(portable_root.as_deref()), &content);
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_log_path_uses_state_dir_and_timestamp() {
        let path = crash_log_path_in(None, 1_700_000_000);
        assert!(path.starts_with(state_dir()));
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        assert_eq!(name, "crash-1700000000.log");
    }

    #[test]
    fn format_contains_message_location_and_backtrace() {
        let content = format_crash_log(
            "Test-Panic",
            Some("src/main.rs:42:7"),
            &Backtrace::force_capture(),
        );
        assert!(content.contains("Test-Panic"));
        assert!(content.contains("src/main.rs:42:7"));
        assert!(content.contains("Backtrace:"));
    }

    #[test]
    fn write_crash_log_ignores_or_reports_errors_without_panicking() {
        let dir = std::env::temp_dir().join(format!("vpaint-crash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("crash-1.log");
        write_crash_log(&path, "contents").expect("write");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "contents");
        let _ = std::fs::remove_dir_all(&dir);
        // Unschreibbarer Pfad: Err statt Panik.
        assert!(write_crash_log(Path::new("/dev/null/nope/crash.log"), "x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn crash_logs_are_private_and_never_follow_precreated_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("vpaint-crash-secure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crash.log");
        write_crash_log(&path, "secret").unwrap();
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(write_crash_log(&path, "replace").is_err());

        let victim = dir.join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        let link = dir.join("linked.log");
        symlink(&victim, &link).unwrap();
        assert!(write_crash_log(&link, "overwrite").is_err());
        assert_eq!(std::fs::read(victim).unwrap(), b"keep");
        let first = next_crash_log_path(None);
        let second = next_crash_log_path(None);
        assert_ne!(first, second);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unix_timestamp_is_plausible() {
        assert!(unix_timestamp() > 1_600_000_000);
    }
    #[test]
    fn portable_crash_dir_is_next_to_executable() {
        let root = Path::new("/opt/vpaint");
        let path = crash_log_path_in(Some(root), 123);
        assert_eq!(
            state_dir_in(Some(root)),
            std::path::PathBuf::from("/opt/vpaint/crashes")
        );
        assert_eq!(path, root.join("crashes").join("crash-123.log"));
    }
}

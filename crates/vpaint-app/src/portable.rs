//! Portable-Modus: Einstellungen, Plugins und Crash-Logs liegen neben der
//! ausführbaren Datei statt in den XDG-Verzeichnissen. Aktivierung über
//! `--portable` oder `VPAINT_PORTABLE=1`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Umgebungsvariable zur Aktivierung des Portable-Modus.
pub(crate) const PORTABLE_ENV: &str = "VPAINT_PORTABLE";

/// Aufgelöste Pfade im Portable-Modus (alle unter dem Exe-Verzeichnis).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PortablePaths {
    pub(crate) root: PathBuf,
    pub(crate) settings: PathBuf,
    pub(crate) plugins: PathBuf,
    pub(crate) crashes: PathBuf,
}

/// Pfade für ein gegebenes Exe-Verzeichnis/Exe-Pfad.
pub(crate) fn portable_paths(exe: &Path) -> PortablePaths {
    let root = match exe.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    PortablePaths {
        settings: root.join("vpaint-settings.json"),
        plugins: root.join("plugins"),
        crashes: root.join("crashes"),
        root,
    }
}

/// `true`, wenn die Env-Variable den Portable-Modus aktiviert.
pub(crate) fn env_enabled(value: Option<&OsStr>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let text = value.to_string_lossy();
    let text = text.trim();
    !text.is_empty() && text != "0" && !text.eq_ignore_ascii_case("false")
}

/// Kombinierte Erkennung aus CLI-Flag und Umgebung.
pub(crate) fn enabled(cli_flag: bool, env: Option<&OsStr>) -> bool {
    cli_flag || env_enabled(env)
}

/// Aktuelle Portable-Pfade (Exe-Pfad canonicalisiert, Fallback roh).
pub(crate) fn current(cli_flag: bool) -> Option<PortablePaths> {
    let env = std::env::var_os(PORTABLE_ENV);
    if !enabled(cli_flag, env.as_deref()) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    Some(portable_paths(&exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_paths_are_next_to_the_executable() {
        let paths = portable_paths(Path::new("/opt/vpaint/vpaint"));
        assert_eq!(paths.root, PathBuf::from("/opt/vpaint"));
        assert_eq!(
            paths.settings,
            PathBuf::from("/opt/vpaint/vpaint-settings.json")
        );
        assert_eq!(paths.plugins, PathBuf::from("/opt/vpaint/plugins"));
        assert_eq!(paths.crashes, PathBuf::from("/opt/vpaint/crashes"));
        // Relativer Exe-Name ohne Elternpfad → aktuelles Verzeichnis.
        let fallback = portable_paths(Path::new("vpaint"));
        assert_eq!(fallback.root, PathBuf::from("."));
    }

    #[test]
    fn env_activation_values() {
        assert!(env_enabled(Some(OsStr::new("1"))));
        assert!(env_enabled(Some(OsStr::new("true"))));
        assert!(env_enabled(Some(OsStr::new("yes"))));
        assert!(!env_enabled(None));
        assert!(!env_enabled(Some(OsStr::new(""))));
        assert!(!env_enabled(Some(OsStr::new("0"))));
        assert!(!env_enabled(Some(OsStr::new("false"))));
        assert!(!env_enabled(Some(OsStr::new("  "))));
        assert!(enabled(true, Some(OsStr::new("0"))));
        assert!(enabled(false, Some(OsStr::new("1"))));
        assert!(!enabled(false, None));
    }
}

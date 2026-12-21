//! „Acquire“: Bildschirmfoto über verbreitete Werkzeuge und Bild aus der
//! System-Zwischenablage. Alle externen Prozesse laufen mit getrennten
//! Argumenten (keine Shell-Strings); fehlende Werkzeuge/Fehler werden als
//! `Err`-Text zurückgegeben statt zu panicken.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use vpaint_core::Document;
#[cfg(test)]
use vpaint_core::geom::Point;
#[cfg(test)]
use vpaint_core::{Rgba8, Surface};

/// Ordnet den Werkzeugen ihre Argumente zu (getrennte Argumente, kein Shell).
pub(crate) fn screenshot_commands(png: &Path) -> Vec<(String, Vec<String>)> {
    let path = png.display().to_string();
    vec![
        (
            "spectacle".to_owned(),
            vec![
                "-b".to_owned(),
                "-n".to_owned(),
                "-o".to_owned(),
                path.clone(),
            ],
        ),
        (
            "gnome-screenshot".to_owned(),
            vec!["-f".to_owned(), path.clone()],
        ),
        ("grim".to_owned(), vec![path.clone()]),
        ("scrot".to_owned(), vec![path]),
    ]
}

/// `true`, wenn `program` im `PATH` liegt (oder als Pfad existiert).
pub(crate) fn command_available(program: &str) -> bool {
    if program.contains(std::path::MAIN_SEPARATOR) || program.contains('/') {
        return std::path::Path::new(program).is_file();
    }
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| {
        let candidate = dir.join(program);
        candidate.is_file()
    })
}

/// Erstes verfügbares Screenshot-Werkzeug (Resolver für Tests/Fehlertexte).
pub(crate) fn find_screenshot_command(png: &Path) -> Option<(String, Vec<String>)> {
    screenshot_commands(png)
        .into_iter()
        .find(|(program, _)| command_available(program))
}

/// Eindeutiger Temp-Pfad für ein Screenshot-PNG.
#[cfg(test)]
pub(crate) fn unique_temp_png_path() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "vpaint-screenshot-{}-{nanos}.png",
        std::process::id()
    ))
}

static TEMP_OUTPUT_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempOutput {
    directory: PathBuf,
    path: PathBuf,
}

impl TempOutput {
    fn new(tag: &str) -> Result<Self, String> {
        for _ in 0..16 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|error| error.to_string())?
                .as_nanos();
            let unique = TEMP_OUTPUT_COUNTER.fetch_add(1, Ordering::Relaxed);
            let directory = std::env::temp_dir().join(format!(
                "vpaint-{tag}-{}-{nanos}-{unique}",
                std::process::id()
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        path: directory.join("output.png"),
                        directory,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("Could not create a private temporary directory.".to_owned())
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// SANE-Scanner: erlaubte Auflösungen (DPI).
pub(crate) const SCAN_DPI_OPTIONS: [u32; 4] = [75, 150, 300, 600];
/// Default-Auflösung für Scans.
pub(crate) const DEFAULT_SCAN_DPI: u32 = 300;

/// Klemmt die Auflösung auf die nächste erlaubte SANE-Auflösung.
pub(crate) fn sanitize_scan_dpi(dpi: u32) -> u32 {
    SCAN_DPI_OPTIONS
        .into_iter()
        .min_by_key(|candidate| candidate.abs_diff(dpi))
        .unwrap_or(DEFAULT_SCAN_DPI)
}

/// `true`, wenn `scanimage` (sane-utils) im PATH liegt.
pub(crate) fn scanimage_available() -> bool {
    command_available("scanimage")
}

/// Argumente für `scanimage` (getrennte Argumente, keine Shell).
pub(crate) fn scanimage_arguments(output: &Path, dpi: u32) -> Vec<String> {
    vec![
        "--format=png".to_owned(),
        "--output-file".to_owned(),
        output.display().to_string(),
        "--resolution".to_owned(),
        sanitize_scan_dpi(dpi).to_string(),
    ]
}

/// Prüft, dass `path` eine nicht-leere PNG-Datei ist.
pub(crate) fn validate_png_file(path: &Path) -> Result<(), String> {
    const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|err| format!("Scan file missing ({}): {err}", path.display()))?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(format!(
            "Scan file is not a regular file: {}",
            path.display()
        ));
    }
    if metadata.len() == 0 {
        return Err(format!("Scan file is empty: {}", path.display()));
    }
    let bytes = std::fs::read(path)
        .map_err(|err| format!("Scan file not readable ({}): {err}", path.display()))?;
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(format!("Scan file is not a PNG: {}", path.display()));
    }
    Ok(())
}

/// Lädt ein gescanntes PNG als Dokument (Name „Scan“).
pub(crate) fn load_scanned_png(path: &Path) -> Result<Document, String> {
    validate_png_file(path)?;
    let mut document = vpaint_io::load_image(path)
        .map_err(|err| format!("Scan PNG could not be loaded: {err:#}"))?;
    document.name = "Scan".to_owned();
    Ok(document)
}

/// Führt `scanimage` aus und lädt das erzeugte PNG als Dokument.
///
/// Temp-PNG wird in jedem Fall entfernt; fehlendes `scanimage` liefert einen
/// Hinweis auf sane-utils statt zu panicken. Keine Shell-Strings.
pub(crate) fn capture_scan(dpi: u32) -> Result<Document, String> {
    if !scanimage_available() {
        return Err(
            "scanimage not found. Install \"sane-utils\" (scanimage) and check the scanner connection."
                .to_owned(),
        );
    }
    let temp = TempOutput::new("scan")?;
    let png = temp.path.clone();
    let args = scanimage_arguments(&png, dpi);
    let outcome = match std::process::Command::new("scanimage").args(&args).status() {
        Ok(status) if status.success() => load_scanned_png(&png),
        Ok(status) => Err(format!("scanimage: Exit {status}")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Err("scanimage not found. Install \"sane-utils\".".to_owned())
        }
        Err(err) => Err(format!("scanimage could not be started: {err}")),
    };
    outcome
}

/// Straight-alpha RGBA8 -> Surface (None bei falscher Länge/0-Größe).
#[cfg(test)]
pub(crate) fn rgba_to_surface(width: u32, height: u32, bytes: &[u8]) -> Option<Surface> {
    if width == 0 || height == 0 || bytes.len() != width as usize * height as usize * 4 {
        return None;
    }
    let pixels = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| Rgba8::new(chunk[0], chunk[1], chunk[2], chunk[3]))
        .collect();
    Surface::from_pixels(width, height, pixels)
}

/// Führt das erste verfügbare Screenshot-Werkzeug aus und lädt das PNG.
///
/// Das Temp-PNG wird nach dem Laden (auch im Fehlerfall) entfernt.
pub(crate) fn capture_screenshot() -> Result<Document, String> {
    let temp = TempOutput::new("screenshot")?;
    let png = temp.path.clone();
    let available = find_screenshot_command(&png);
    let mut errors: Vec<String> = Vec::new();
    for (program, args) in screenshot_commands(&png) {
        match std::process::Command::new(&program).args(&args).status() {
            Ok(status) if status.success() => {
                if let Err(error) = validate_png_file(&png) {
                    errors.push(format!("{program}: {error}"));
                    continue;
                }
                let loaded = vpaint_io::load_image(&png);
                return match loaded {
                    Ok(mut doc) => {
                        doc.name = "Screenshot".to_owned();
                        Ok(doc)
                    }
                    Err(err) => Err(format!("Screenshot PNG could not be loaded: {err:#}")),
                };
            }
            Ok(status) => errors.push(format!("{program}: Exit {status}")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("{program}: not installed"));
            }
            Err(err) => errors.push(format!("{program}: {err}")),
        }
    }
    let hint = if available.is_some() {
        "The detected tool produced no image."
    } else {
        "Installiere z. B. „spectacle“, „grim“ oder „scrot“."
    };
    Err(format!(
        "Screenshot fehlgeschlagen ({}). {hint}",
        if errors.is_empty() {
            "unknown error".to_owned()
        } else {
            errors.join("; ")
        }
    ))
}

/// Übernimmt ein Bild aus der System-Zwischenablage als Dokument.
pub(crate) fn capture_clipboard_image() -> Result<Document, String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|err| format!("Clipboard not available: {err}"))?;
    let image = clipboard
        .get_image()
        .map_err(|err| format!("No image in the clipboard: {err}"))?;
    let image = crate::clipboard::ClipboardImage::from_arboard(&image).ok_or_else(|| {
        "Clipboard image exceeds the size budget or has invalid RGBA data.".to_owned()
    })?;
    let surface = crate::clipboard::image_to_surface(&image)
        .ok_or_else(|| "Clipboard image has invalid RGBA data.".to_owned())?;
    let doc = Document::from_surface(surface, "Zwischenablage");
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_commands_use_separate_arguments_in_order() {
        let png = Path::new("/tmp/mein foto.png");
        let commands = screenshot_commands(png);
        let programs: Vec<&str> = commands
            .iter()
            .map(|(program, _)| program.as_str())
            .collect();
        assert_eq!(
            programs,
            vec!["spectacle", "gnome-screenshot", "grim", "scrot"]
        );
        assert_eq!(commands[0].1, vec!["-b", "-n", "-o", "/tmp/mein foto.png"]);
        assert_eq!(commands[1].1, vec!["-f", "/tmp/mein foto.png"]);
        assert_eq!(commands[2].1, vec!["/tmp/mein foto.png"]);
        assert_eq!(commands[3].1, vec!["/tmp/mein foto.png"]);
        // Keine Shell-Strings: kein Argument ist "-c" oder enthält ein Semikolon.
        for (_, args) in &commands {
            assert!(!args.iter().any(|arg| arg == "-c" || arg.contains(';')));
        }
    }

    #[test]
    fn command_available_and_resolver_do_not_panic() {
        // `sh` existiert auf Unix-Systemen, ein Fantasiename nicht.
        assert!(command_available("sh"));
        assert!(!command_available("vpaint-definitely-missing"));
        assert!(!command_available(""));
        // Resolver liefert entweder ein sinnvolles Werkzeug oder None.
        if let Some((program, args)) = find_screenshot_command(Path::new("/tmp/x.png")) {
            assert!(!program.is_empty());
            assert!(args.iter().any(|arg| arg.ends_with("x.png")));
        }
    }

    #[test]
    fn temp_png_path_is_unique_shape() {
        let path = unique_temp_png_path();
        assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("png"));
        assert!(path.to_string_lossy().contains("vpaint-screenshot"));
    }

    #[cfg(unix)]
    #[test]
    fn private_temp_output_rejects_symlink_and_has_restrictive_directory() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = TempOutput::new("test").expect("temp");
        assert_eq!(
            std::fs::metadata(&temp.directory)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let victim = temp.directory.join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        symlink(&victim, &temp.path).unwrap();
        assert!(validate_png_file(&temp.path).is_err());
        assert_eq!(std::fs::read(victim).unwrap(), b"keep");
    }

    #[test]
    fn rgba_to_surface_validates_and_copies_pixels() {
        let bytes = vec![10, 20, 30, 255, 40, 50, 60, 128];
        let surface = rgba_to_surface(2, 1, &bytes).expect("surface");
        assert_eq!(
            surface.get(Point::new(0, 0)),
            Some(Rgba8::new(10, 20, 30, 255))
        );
        assert_eq!(
            surface.get(Point::new(1, 0)),
            Some(Rgba8::new(40, 50, 60, 128))
        );
        assert!(rgba_to_surface(2, 1, &bytes[..7]).is_none());
        assert!(rgba_to_surface(0, 1, &[]).is_none());
        assert!(rgba_to_surface(1, 0, &[]).is_none());
    }

    #[test]
    fn capture_errors_are_reported_without_panicking() {
        // Headless/ohne Bild: Fehlertext statt Panik (kein .unwrap).
        let result = capture_clipboard_image();
        if let Err(message) = result {
            assert!(!message.is_empty());
        }
    }
    #[test]
    fn scanimage_arguments_are_separate_and_clamped() {
        let path = PathBuf::from("/tmp/scan test.png");
        let args = scanimage_arguments(&path, 300);
        assert_eq!(
            args,
            vec![
                "--format=png",
                "--output-file",
                "/tmp/scan test.png",
                "--resolution",
                "300"
            ]
        );
        // Kein Shell-String: Pfad mit Leerzeichen bleibt ein Argument.
        assert_eq!(args[2], "/tmp/scan test.png");
        assert_eq!(
            scanimage_arguments(&path, 100)[4],
            "75",
            "next allowed resolution"
        );
        assert_eq!(scanimage_arguments(&path, 500)[4], "600");
        assert_eq!(scanimage_arguments(&path, 0)[4], "75");
        assert_eq!(sanitize_scan_dpi(DEFAULT_SCAN_DPI), 300);
        assert_eq!(SCAN_DPI_OPTIONS, [75, 150, 300, 600]);
    }

    #[test]
    fn scanned_png_validation_loads_and_rejects_bad_files() {
        let dir = std::env::temp_dir().join(format!("vpaint-scan-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let good = dir.join("scan.png");
        vpaint_io::save_image(&Document::new(7, 5), &good).expect("save png");
        let document = load_scanned_png(&good).expect("load scan");
        assert_eq!((document.width(), document.height()), (7, 5));
        assert_eq!(document.name, "Scan");

        let empty = dir.join("empty.png");
        std::fs::write(&empty, b"").expect("write empty");
        assert!(validate_png_file(&empty).is_err());
        let text = dir.join("text.png");
        std::fs::write(&text, b"no png").expect("write text");
        assert!(validate_png_file(&text).is_err());
        assert!(load_scanned_png(&dir.join("fehlt.png")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn capture_scan_without_tool_reports_sane_utils_without_panic() {
        if scanimage_available() {
            return;
        }
        let error = capture_scan(300).expect_err("scanimage fehlt");
        assert!(error.contains("sane-utils"), "{error}");
        assert!(!error.contains("panicked"));
    }
}

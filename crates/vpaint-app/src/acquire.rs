//! „Acquire“: Bildschirmfoto über verbreitete Werkzeuge und Bild aus der
//! System-Zwischenablage. Alle externen Prozesse laufen mit getrennten
//! Argumenten (keine Shell-Strings); fehlende Werkzeuge/Fehler werden als
//! `Err`-Text zurückgegeben statt zu panicken.

use std::path::{Path, PathBuf};

use vpaint_core::{Document, Rgba8, Surface, geom::Point};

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

/// Straight-alpha RGBA8 -> Surface (None bei falscher Länge/0-Größe).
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
    let png = unique_temp_png_path();
    let available = find_screenshot_command(&png);
    let mut errors: Vec<String> = Vec::new();
    for (program, args) in screenshot_commands(&png) {
        match std::process::Command::new(&program).args(&args).status() {
            Ok(status) if status.success() => {
                if !png.is_file() {
                    errors.push(format!("{program}: kein PNG erzeugt (abgebrochen?)"));
                    continue;
                }
                let loaded = vpaint_io::load_image(&png);
                let _ = std::fs::remove_file(&png);
                return match loaded {
                    Ok(mut doc) => {
                        doc.name = "Bildschirmfoto".to_owned();
                        Ok(doc)
                    }
                    Err(err) => Err(format!(
                        "Screenshot-PNG konnte nicht geladen werden: {err:#}"
                    )),
                };
            }
            Ok(status) => errors.push(format!("{program}: Exit {status}")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("{program}: nicht installiert"));
            }
            Err(err) => errors.push(format!("{program}: {err}")),
        }
    }
    let _ = std::fs::remove_file(&png);
    let hint = if available.is_some() {
        "Das gefundene Werkzeug lieferte kein Bild."
    } else {
        "Installiere z. B. „spectacle“, „grim“ oder „scrot“."
    };
    Err(format!(
        "Screenshot fehlgeschlagen ({}). {hint}",
        if errors.is_empty() {
            "unbekannter Fehler".to_owned()
        } else {
            errors.join("; ")
        }
    ))
}

/// Übernimmt ein Bild aus der System-Zwischenablage als Dokument.
pub(crate) fn capture_clipboard_image() -> Result<Document, String> {
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|err| format!("Zwischenablage nicht verfügbar: {err}"))?;
    let image = clipboard
        .get_image()
        .map_err(|err| format!("Kein Bild in der Zwischenablage: {err}"))?;
    let width =
        u32::try_from(image.width).map_err(|_| "Zwischenablage-Bild ist zu breit.".to_owned())?;
    let height =
        u32::try_from(image.height).map_err(|_| "Zwischenablage-Bild ist zu hoch.".to_owned())?;
    let surface = rgba_to_surface(width, height, &image.bytes)
        .ok_or_else(|| "Zwischenablage-Bild hat ungültige RGBA-Daten.".to_owned())?;
    let mut doc = Document::new(width.max(1), height.max(1));
    doc.name = "Zwischenablage".to_owned();
    doc.active_layer_mut().surface = surface;
    // Leere Auswahl bleibt leer; Hintergrund-Ebene trägt das Bild.
    let _ = Point::ZERO;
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
        assert!(!command_available("vpaint-definitiv-nicht-vorhanden"));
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
}

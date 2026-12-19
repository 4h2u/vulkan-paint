//! QA for the Acquire feature (`task-301/302`): screenshot tool resolver,
//! RGBA→Surface conversion, temp paths and error paths without panics.
//!
//! All helpers live bin-only in `vpaint-app::acquire`; this suite mirrors their
//! documented contract and runs the app's acquire unit tests. External tools are
//! always spawned with **separate arguments** (no shell string); missing tools
//! produce `Err` texts instead of panics.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use vpaint_core::{Point, Rgba8, Surface};

// ---------------------------------------------------------------------------
// Mirrors of the app helpers
// ---------------------------------------------------------------------------

fn screenshot_commands(png: &Path) -> Vec<(String, Vec<String>)> {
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

fn command_available_in(program: &str, path_var: Option<&str>) -> bool {
    if program.contains(std::path::MAIN_SEPARATOR) || program.contains('/') {
        return Path::new(program).is_file();
    }
    let Some(path) = path_var else {
        return false;
    };
    std::env::split_paths(path).any(|dir| dir.join(program).is_file())
}

fn find_screenshot_command_in(png: &Path, path_var: Option<&str>) -> Option<(String, Vec<String>)> {
    screenshot_commands(png)
        .into_iter()
        .find(|(program, _)| command_available_in(program, path_var))
}

fn unique_temp_png_path() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "vpaint-screenshot-{}-{nanos}.png",
        std::process::id()
    ))
}

fn rgba_to_surface(width: u32, height: u32, bytes: &[u8]) -> Option<Surface> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if bytes.len() != expected {
        return None;
    }
    let (chunks, _) = bytes.as_chunks::<4>();
    let pixels: Vec<Rgba8> = chunks
        .iter()
        .map(|chunk| Rgba8::new(chunk[0], chunk[1], chunk[2], chunk[3]))
        .collect();
    Surface::from_pixels(width, height, pixels)
}

fn unique_temp_dir(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vpaint-qa-acquire-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, b"#!/bin/sh\nexit 1\n").expect("write fake tool");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn command_resolver_priority_arguments_and_no_shell() {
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
    // Path with shell metacharacters stays one literal argument.
    let tricky = Path::new("/tmp/a;rm -rf /.png");
    for (_, args) in screenshot_commands(tricky) {
        assert!(args.iter().any(|arg| arg == "/tmp/a;rm -rf /.png"));
        assert!(!args.iter().any(|arg| arg == "-c" || arg == "sh"));
    }
    // Resolver picks the first available tool in priority order.
    let dir = unique_temp_dir("resolver");
    for tool in ["grim", "scrot"] {
        make_executable(&dir.join(tool));
    }
    let path_var = dir.display().to_string();
    let (program, args) = find_screenshot_command_in(png, Some(&path_var)).expect("resolver");
    assert_eq!(program, "grim", "grim comes before scrot");
    assert_eq!(args, vec!["/tmp/mein foto.png"]);
    // Adding a higher-priority tool wins.
    make_executable(&dir.join("spectacle"));
    let (program, _) = find_screenshot_command_in(png, Some(&path_var)).expect("resolver");
    assert_eq!(program, "spectacle");
    // No tools at all -> None.
    assert!(find_screenshot_command_in(png, None).is_none());
    let empty = unique_temp_dir("empty");
    assert!(find_screenshot_command_in(png, Some(&empty.display().to_string())).is_none());
    std::fs::remove_dir_all(dir).expect("cleanup");
    std::fs::remove_dir_all(empty).expect("cleanup");
}

#[test]
fn command_available_checks_path_and_absolute_paths() {
    let dir = unique_temp_dir("available");
    make_executable(&dir.join("vpaint-qa-fake-tool"));
    let path_var = dir.display().to_string();
    assert!(command_available_in("vpaint-qa-fake-tool", Some(&path_var)));
    assert!(!command_available_in("vpaint-qa-fake-tool", None));
    assert!(!command_available_in(
        "vpaint-qa-missing-tool",
        Some(&path_var)
    ));
    assert!(!command_available_in("", Some(&path_var)));
    // Absolute/relative paths check the file directly.
    let absolute = dir.join("vpaint-qa-fake-tool");
    assert!(command_available_in(&absolute.display().to_string(), None));
    assert!(!command_available_in("/nonexistent/vpaint-tool", None));
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn rgba_to_surface_validates_alpha_size_and_bounds() {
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
    // Alpha/colour bytes are copied verbatim (straight alpha).
    assert_eq!(surface.pixels()[0].a, 255);
    assert_eq!(surface.pixels()[1].a, 128);
    // Wrong length / zero dimensions / absurd dimensions -> None, no panic.
    assert!(rgba_to_surface(2, 1, &bytes[..7]).is_none());
    assert!(rgba_to_surface(2, 1, &[0u8; 12]).is_none());
    assert!(rgba_to_surface(0, 1, &[]).is_none());
    assert!(rgba_to_surface(1, 0, &[]).is_none());
    assert!(rgba_to_surface(0, 0, &[]).is_none());
    assert!(rgba_to_surface(u32::MAX, u32::MAX, &[]).is_none());
    assert!(rgba_to_surface(u32::MAX, 1, &[]).is_none());
    // 1x1 opaque and transparent pixels work.
    let one = rgba_to_surface(1, 1, &[1, 2, 3, 4]).expect("1x1");
    assert_eq!(one.get(Point::new(0, 0)), Some(Rgba8::new(1, 2, 3, 4)));
}

#[test]
fn temp_png_paths_and_missing_tool_errors_are_safe() {
    let path = unique_temp_png_path();
    assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));
    assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("png"));
    assert!(path.to_string_lossy().contains("vpaint-screenshot"));
    assert!(
        path.to_string_lossy()
            .contains(&std::process::id().to_string())
    );
    std::thread::sleep(std::time::Duration::from_millis(1));
    assert_ne!(path, unique_temp_png_path());

    // Missing tools / empty command lists produce Err texts without panicking;
    // mirror of capture_screenshot's error aggregation.
    fn capture_with(commands: &[(String, Vec<String>)]) -> Result<(), String> {
        let mut errors = Vec::new();
        for (program, args) in commands {
            match Command::new(program).args(args).status() {
                Ok(status) if status.success() => return Ok(()),
                Ok(status) => errors.push(format!("{program}: Exit {status}")),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    errors.push(format!("{program}: nicht installiert"));
                }
                Err(err) => errors.push(format!("{program}: {err}")),
            }
        }
        Err(format!(
            "Screenshot fehlgeschlagen ({}).",
            if errors.is_empty() {
                "unbekannter Fehler".to_owned()
            } else {
                errors.join("; ")
            }
        ))
    }
    let missing = vec![(
        "vpaint-qa-definitely-missing-screenshot-tool".to_owned(),
        vec![],
    )];
    let error = capture_with(&missing).expect_err("no screenshot tool in PATH");
    assert!(error.contains("Screenshot fehlgeschlagen"), "{error}");
    assert!(error.contains("nicht installiert"), "{error}");
    // A tool that exits non-zero is reported as an exit status.
    let fake = unique_temp_dir("failing");
    let script = fake.join("vpaint-qa-fail");
    make_executable(&script);
    let failing = vec![(script.display().to_string(), vec![])];
    let error = capture_with(&failing).expect_err("non-zero exit");
    assert!(error.contains("Exit"), "{error}");
    std::fs::remove_dir_all(fake).expect("cleanup");
    // Clipboard/image capture errors (headless) are `Err` texts, not panics.
    // The app's own unit tests cover the real clipboard path; here a missing
    // program must not unwind.
    assert!(Command::new("vpaint-qa-missing-tool").output().is_err());
}

#[test]
fn app_acquire_unit_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let output = Command::new("cargo")
        .args([
            "test",
            "-p",
            "vpaint-app",
            "--target-dir",
            "target",
            "acquire",
        ])
        .current_dir(&root)
        .output()
        .expect("cargo test -p vpaint-app acquire");
    assert!(
        output.status.success(),
        "app acquire tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("test result: ok"), "{stdout}");
    assert!(
        !stdout.contains("0 passed"),
        "expected acquire tests:\n{stdout}"
    );
}

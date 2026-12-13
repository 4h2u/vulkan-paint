//! QA for the SANE scanner integration (`task-342/343`): `scanimage` argument
//! construction (separate args, no shell), DPI clamping, PNG validation,
//! missing-tool/exit/PNG errors, temp cleanup, and the menu/new-tab wiring.
//!
//! The real helpers live bin-only in `vpaint-app::acquire`; this suite mirrors
//! them, exercises a **fake `scanimage`** on an isolated PATH, and runs the
//! app's scanner unit tests.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use vpaint_core::Document;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vpaint-qa-scan-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn make_executable(path: &Path, content: &str) {
    std::fs::write(path, content).expect("write executable");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}

// ---------------------------------------------------------------------------
// Mirrors
// ---------------------------------------------------------------------------

const SCAN_DPI_OPTIONS: [u32; 4] = [75, 150, 300, 600];
const DEFAULT_SCAN_DPI: u32 = 300;

fn sanitize_scan_dpi(dpi: u32) -> u32 {
    SCAN_DPI_OPTIONS
        .into_iter()
        .min_by_key(|candidate| candidate.abs_diff(dpi))
        .unwrap_or(DEFAULT_SCAN_DPI)
}

fn scanimage_arguments(output: &Path, dpi: u32) -> Vec<String> {
    vec![
        "--format=png".to_owned(),
        "--output-file".to_owned(),
        output.display().to_string(),
        "--resolution".to_owned(),
        sanitize_scan_dpi(dpi).to_string(),
    ]
}

fn available_in(program: &str, path_var: &str) -> bool {
    std::env::split_paths(path_var).any(|dir| dir.join(program).is_file())
}

fn validate_png_file(path: &Path) -> Result<(), String> {
    const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let metadata = std::fs::metadata(path)
        .map_err(|err| format!("Scan-Datei fehlt ({}): {err}", path.display()))?;
    if metadata.len() == 0 {
        return Err(format!("Scan-Datei ist leer: {}", path.display()));
    }
    let bytes = std::fs::read(path)
        .map_err(|err| format!("Scan-Datei nicht lesbar ({}): {err}", path.display()))?;
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(format!("Scan-Datei ist kein PNG: {}", path.display()));
    }
    Ok(())
}

fn load_scanned_png(path: &Path) -> Result<Document, String> {
    validate_png_file(path)?;
    let mut document = vpaint_io::load_image(path)
        .map_err(|err| format!("Scan-PNG konnte nicht geladen werden: {err:#}"))?;
    document.name = "Scan".to_owned();
    Ok(document)
}

/// Mirror of `capture_scan` with an injectable PATH/temp path.
fn capture_scan_mirror(path_var: &str, png: &Path, dpi: u32) -> Result<Document, String> {
    if !available_in("scanimage", path_var) {
        return Err(
            "scanimage nicht gefunden. Installiere „sane-utils“ (scanimage) und prüfe die Scanner-Verbindung."
                .to_owned(),
        );
    }
    let args = scanimage_arguments(png, dpi);
    let outcome = match Command::new("scanimage")
        .args(&args)
        .env("PATH", path_var)
        .status()
    {
        Ok(status) if status.success() => load_scanned_png(png),
        Ok(status) => Err(format!("scanimage: Exit {status}")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Err("scanimage nicht gefunden. Installiere „sane-utils“.".to_owned())
        }
        Err(err) => Err(format!("scanimage konnte nicht gestartet werden: {err}")),
    };
    let _ = std::fs::remove_file(png);
    outcome
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn scanimage_arguments_dpi_clamping_and_no_shell() {
    assert_eq!(SCAN_DPI_OPTIONS, [75, 150, 300, 600]);
    assert_eq!(DEFAULT_SCAN_DPI, 300);
    assert_eq!(sanitize_scan_dpi(300), 300);
    // Nearest allowed resolution; ties keep the first (lower) option.
    assert_eq!(sanitize_scan_dpi(0), 75);
    assert_eq!(sanitize_scan_dpi(75), 75);
    assert_eq!(sanitize_scan_dpi(100), 75);
    assert_eq!(sanitize_scan_dpi(112), 75);
    assert_eq!(sanitize_scan_dpi(113), 150);
    assert_eq!(sanitize_scan_dpi(500), 600);
    assert_eq!(sanitize_scan_dpi(1000), 600);
    let path = Path::new("/tmp/scan test.png");
    let args = scanimage_arguments(path, 300);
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
    // The path with spaces is a single argument and there is no shell string.
    assert_eq!(args[2], "/tmp/scan test.png");
    assert!(!args.iter().any(|arg| arg == "-c" || arg.contains("sh -c")));
    assert_eq!(scanimage_arguments(path, 100)[4], "75");
    assert_eq!(scanimage_arguments(path, 500)[4], "600");
    // Path with shell metacharacters stays literal.
    let tricky = scanimage_arguments(Path::new("/tmp/a;rm -rf /.png"), 150);
    assert_eq!(tricky[2], "/tmp/a;rm -rf /.png");
}

#[test]
fn png_validation_and_load_name() {
    let dir = temp_dir("png");
    let good = dir.join("scan.png");
    vpaint_io::save_image(&Document::new(7, 5), &good).expect("save png");
    assert!(validate_png_file(&good).is_ok());
    let document = load_scanned_png(&good).expect("load scan");
    assert_eq!((document.width(), document.height()), (7, 5));
    assert_eq!(document.name, "Scan");
    let empty = dir.join("leer.png");
    std::fs::write(&empty, b"").expect("write empty");
    assert!(validate_png_file(&empty).is_err());
    let text = dir.join("text.png");
    std::fs::write(&text, b"kein png").expect("write text");
    assert!(validate_png_file(&text).is_err());
    assert!(load_scanned_png(&dir.join("fehlt.png")).is_err());
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn fake_scanimage_success_errors_and_temp_cleanup() {
    let root = temp_dir("fake");
    let fake_bin = root.join("bin");
    std::fs::create_dir_all(&fake_bin).expect("bin dir");
    let path_var = fake_bin.display().to_string();
    let png = root.join("scan-out.png");
    // Missing tool: isolated PATH without scanimage.
    let error = capture_scan_mirror(&path_var, &png, 300).expect_err("missing scanimage");
    assert!(error.contains("sane-utils"), "{error}");
    // Build a real PNG fixture for the fake scanner to copy.
    let fixture = root.join("fixture.png");
    vpaint_io::save_image(&Document::new(4, 3), &fixture).expect("fixture");
    let scanimage = fake_bin.join("scanimage");
    make_executable(
        &scanimage,
        &format!(
            "#!/bin/sh\n# args: --format=png --output-file PATH --resolution DPI\nout=\"$3\"\ncp '{}' \"$out\"\nexit 0\n",
            fixture.display()
        ),
    );
    // The fake scanner needs `cp` from the system PATH.
    let scan_path = format!("{}:/usr/bin:/bin", fake_bin.display());
    let document = capture_scan_mirror(&scan_path, &png, 300).expect("fake scan");
    assert_eq!((document.width(), document.height()), (4, 3));
    assert_eq!(document.name, "Scan");
    assert!(!png.exists(), "temp PNG must be removed on success");
    // Non-zero exit: error text, temp removed.
    make_executable(&scanimage, "#!/bin/sh\nexit 7\n");
    let png2 = root.join("scan-2.png");
    let error = capture_scan_mirror(&scan_path, &png2, 150).expect_err("exit 7");
    assert!(error.contains("scanimage: Exit"), "{error}");
    assert!(!png2.exists(), "temp PNG must be removed on failure");
    // Exit 0 but no PNG produced -> validation error, temp absent.
    make_executable(&scanimage, "#!/bin/sh\nexit 0\n");
    let png3 = root.join("scan-3.png");
    let error = capture_scan_mirror(&scan_path, &png3, 75).expect_err("missing png");
    assert!(error.contains("Scan-Datei fehlt"), "{error}");
    assert!(!png3.exists());
    // Exit 0 with a non-PNG file -> validation error + cleanup.
    make_executable(
        &scanimage,
        "#!/bin/sh\nout=\"$3\"\nprintf 'not a png' > \"$out\"\nexit 0\n",
    );
    let png4 = root.join("scan-4.png");
    let error = capture_scan_mirror(&scan_path, &png4, 600).expect_err("bad png");
    assert!(error.contains("kein PNG"), "{error}");
    assert!(!png4.exists(), "temp PNG must be removed on invalid PNG");
    std::fs::remove_dir_all(&root).expect("cleanup");
}

#[test]
fn menu_dialog_new_tab_wiring_and_app_scanner_tests() {
    let root = workspace_root();
    let panels =
        std::fs::read_to_string(root.join("crates/vpaint-app/src/panels.rs")).expect("panels.rs");
    let actions =
        std::fs::read_to_string(root.join("crates/vpaint-app/src/actions.rs")).expect("actions.rs");
    // Menu entry opens the scanner dialog; dialog has DPI and a scan action.
    assert!(panels.contains("Scanner…"));
    assert!(panels.contains("self.open_scanner_dialog()"));
    assert!(panels.contains("scanner_dialog"));
    assert!(actions.contains("fn open_scanner_dialog"));
    assert!(actions.contains("fn acquire_scan"));
    assert!(actions.contains("show_scanner_dialog = true"));
    assert!(actions.contains("scan_dpi"));
    // Successful scan opens a new tab with a status mentioning the DPI.
    assert!(
        actions.contains(
            "open_document_in_tab(document, None, format!(\"Scan übernommen ({dpi} dpi)\")"
        )
    );
    // Missing tool sets a status + error instead of panicking.
    assert!(actions.contains("Scanner: scanimage nicht gefunden."));
    assert!(actions.contains("sane-utils"));
    // App unit tests for arguments/clamping, PNG validation and missing tool.
    for filter in [
        "scanimage_arguments_are_separate_and_clamped",
        "scanned_png_validation_loads_and_rejects_bad_files",
        "capture_scan_without_tool_reports_sane_utils_without_panic",
    ] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("cargo test -p vpaint-app scan");
        assert!(
            output.status.success(),
            "app test filter {filter} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("test result: ok"),
            "filter {filter}:\n{stdout}"
        );
        assert!(
            !stdout.contains("0 passed"),
            "expected tests for filter {filter}:\n{stdout}"
        );
    }
}

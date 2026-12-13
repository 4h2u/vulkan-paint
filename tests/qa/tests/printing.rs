//! QA for printing / PDF preview (`task-296/297`).
//!
//! The print dialog and command helpers live bin-only in `vpaint-app`. This
//! suite mirrors their contract (separate program + argument vectors, no shell
//! string; margin/copies clamps and defaults; unique temp PDF paths; Ctrl+P
//! mapping) and verifies the headless temp-PDF creation through
//! `vpaint_io::save_pdf`. Missing `lp`/`xdg-open` binaries must fail without a
//! panic; the app unit tests are run as an authoritative integration step.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use vpaint_core::Document;
use vpaint_io::{PdfOptions, PdfPageSize, save_pdf};

const DEFAULT_PRINT_MARGIN_PT: f32 = 18.0;
const MIN_PRINT_MARGIN_PT: f32 = 0.0;
const MAX_PRINT_MARGIN_PT: f32 = 100.0;
const MIN_PRINT_COPIES: u32 = 1;
const MAX_PRINT_COPIES: u32 = 99;
const DEFAULT_PDF_MARGIN_PT: f32 = 36.0;
const MAX_PDF_MARGIN_PT: f32 = 144.0;

// ---------------------------------------------------------------------------
// Mirrors of the app helpers
// ---------------------------------------------------------------------------

fn sanitize_print_margin(margin: f32) -> f32 {
    if margin.is_finite() {
        margin.clamp(MIN_PRINT_MARGIN_PT, MAX_PRINT_MARGIN_PT)
    } else {
        DEFAULT_PRINT_MARGIN_PT
    }
}

fn sanitize_print_copies(copies: u32) -> u32 {
    copies.clamp(MIN_PRINT_COPIES, MAX_PRINT_COPIES)
}

fn print_command(copies: u32, pdf: &Path) -> (String, Vec<String>) {
    (
        "lp".to_owned(),
        vec![
            "-n".to_owned(),
            sanitize_print_copies(copies).to_string(),
            pdf.display().to_string(),
        ],
    )
}

fn preview_command(pdf: &Path) -> (String, Vec<String>) {
    ("xdg-open".to_owned(), vec![pdf.display().to_string()])
}

fn unique_temp_pdf_path() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("vpaint-print-{}-{nanos}.pdf", std::process::id()))
}

fn sanitize_pdf_margin(margin: f32) -> f32 {
    if margin.is_nan() {
        DEFAULT_PDF_MARGIN_PT
    } else {
        margin.clamp(0.0, MAX_PDF_MARGIN_PT)
    }
}

fn pdf_options(page: PdfPageSize, margin: f32) -> PdfOptions {
    let margin_pt = match page {
        PdfPageSize::ImageSize => 0.0,
        _ => sanitize_pdf_margin(margin),
    };
    PdfOptions { page, margin_pt }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn print_and_preview_commands_use_separate_arguments_without_shell() {
    // Spaces and shell metacharacters stay inside one argument.
    for name in [
        "/tmp/mein bild.pdf",
        "/tmp/a;rm -rf /.pdf",
        "/tmp/$(touch pwned).pdf",
        "/tmp/`id`.pdf",
        "/tmp/a && echo pwned.pdf",
        "/tmp/-n.pdf",
        "/tmp/line\nbreak.pdf",
    ] {
        let pdf = PathBuf::from(name);
        let (program, args) = print_command(3, &pdf);
        assert_eq!(program, "lp");
        assert_eq!(args.len(), 3, "{name}: args");
        assert_eq!(args[0], "-n");
        assert_eq!(args[1], "3");
        assert_eq!(args[2], name, "path must stay one literal argument");
        assert!(!args[0].contains("sh") && !args[0].contains("-c"));
        let (program, args) = preview_command(&pdf);
        assert_eq!(program, "xdg-open");
        assert_eq!(args, vec![name.to_owned()]);
    }
    // Copies clamp to 1..=99 and are passed as a decimal argument.
    for (copies, expected) in [(0u32, "1"), (1, "1"), (42, "42"), (99, "99"), (500, "99")] {
        let (_, args) = print_command(copies, Path::new("/tmp/x.pdf"));
        assert_eq!(args[1], expected, "copies {copies}");
    }
    // Program names are fixed constants, never taken from user input.
    assert_eq!(preview_command(Path::new("/tmp/x.pdf")).0, "xdg-open");
}

#[test]
fn dialog_defaults_and_clamps() {
    // Defaults: A4, 18 pt margin, one copy.
    assert_eq!(DEFAULT_PRINT_MARGIN_PT, 18.0);
    assert_eq!(MAX_PRINT_MARGIN_PT, 100.0);
    assert_eq!(MAX_PRINT_COPIES, 99);
    // Margin: finite clamp 0..=100; NaN/±Inf -> default.
    assert_eq!(sanitize_print_margin(0.0), 0.0);
    assert_eq!(sanitize_print_margin(-5.0), 0.0);
    assert_eq!(sanitize_print_margin(999.0), 100.0);
    assert_eq!(sanitize_print_margin(18.0), 18.0);
    assert_eq!(sanitize_print_margin(f32::NAN), 18.0);
    assert_eq!(sanitize_print_margin(f32::INFINITY), 18.0);
    assert_eq!(sanitize_print_margin(f32::NEG_INFINITY), 18.0);
    // Copies: clamp 1..=99.
    assert_eq!(sanitize_print_copies(0), 1);
    assert_eq!(sanitize_print_copies(1), 1);
    assert_eq!(sanitize_print_copies(99), 99);
    assert_eq!(sanitize_print_copies(1000), 99);
    // PDF options: ImageSize ignores the margin; other pages sanitize it
    // (NaN/too large margin -> default/clamped PDF margin).
    assert_eq!(
        pdf_options(PdfPageSize::ImageSize, 50.0),
        PdfOptions {
            page: PdfPageSize::ImageSize,
            margin_pt: 0.0
        }
    );
    assert_eq!(pdf_options(PdfPageSize::A4, 18.0).margin_pt, 18.0);
    assert_eq!(pdf_options(PdfPageSize::A4, f32::NAN).margin_pt, 36.0);
    assert_eq!(pdf_options(PdfPageSize::Letter, 999.0).margin_pt, 144.0);
    // Page labels/sizes are stable.
    assert_eq!(PdfPageSize::A4.size_pt(100, 100), (595.28, 841.89));
    assert_eq!(PdfPageSize::ImageSize.size_pt(320, 200), (320.0, 200.0));
}

#[test]
fn temp_pdf_paths_are_contained_and_pdfs_are_created_headless() {
    // Unique temp path: temp dir, vpaint-print prefix, .pdf extension.
    let path = unique_temp_pdf_path();
    assert_eq!(path.parent(), Some(std::env::temp_dir().as_path()));
    assert!(path.to_string_lossy().contains("vpaint-print"));
    assert_eq!(path.extension().and_then(|ext| ext.to_str()), Some("pdf"));
    assert!(
        path.to_string_lossy()
            .contains(&std::process::id().to_string())
    );
    // Two calls produce distinct paths (nanosecond component).
    let a = unique_temp_pdf_path();
    std::thread::sleep(std::time::Duration::from_millis(1));
    let b = unique_temp_pdf_path();
    assert_ne!(a, b);

    // Headless PDF creation into a fresh temp file (mirror of write_print_pdf).
    let mut doc = Document::new(8, 6);
    doc.name = "Druck-Test".to_owned();
    for (page, margin) in [
        (PdfPageSize::A4, 18.0f32),
        (PdfPageSize::Letter, f32::NAN),
        (PdfPageSize::ImageSize, 50.0),
    ] {
        let pdf = unique_temp_pdf_path();
        let options = pdf_options(page, margin);
        save_pdf(&doc, &pdf, options).expect("save pdf");
        let bytes = std::fs::read(&pdf).expect("read pdf");
        assert!(bytes.starts_with(b"%PDF-"), "page {page:?}: header");
        assert!(bytes.len() > 200, "page {page:?}: non-empty");
        std::fs::remove_file(&pdf).expect("cleanup pdf");
    }
    // Missing/corrupt output path is an error, not a panic.
    let missing_dir = std::env::temp_dir()
        .join(format!("vpaint-qa-print-missing-{}", std::process::id()))
        .join("out.pdf");
    assert!(save_pdf(&doc, &missing_dir, PdfOptions::default()).is_err());
}

#[test]
fn missing_print_helpers_and_app_print_tests() {
    // Spawning a missing lp/xdg-open equivalent returns an IO error (no panic);
    // the app maps this to a status/error instead of crashing.
    for program in ["vpaint-qa-missing-lp", "vpaint-qa-missing-xdg-open"] {
        let error = Command::new(program)
            .args(["-n", "1", "/tmp/x.pdf"])
            .status()
            .expect_err("missing binary must fail to spawn");
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{program}");
    }
    // App print dialog/commands/PDF-export + Ctrl+P shortcut table.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for filter in [
        "print_dialog_defaults_commands_and_temp_paths",
        "pdf_export_options_produce_valid_pdf",
        "paint_dotnet_shortcut_table_is_corrected_and_conflict_free",
    ] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("cargo test -p vpaint-app");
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

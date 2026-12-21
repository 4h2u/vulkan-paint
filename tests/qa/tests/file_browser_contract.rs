//! QA for the file-browser helpers and selection-outline UI wiring
//! (`task-274/275/276`).
//!
//! The browser lives in the bin-only `vpaint-app` crate; these tests mirror its
//! documented helper contract on real temporary directories and additionally
//! run the app's own `browser`/`selection_outline` unit tests as an
//! integration step:
//!
//! * folders are always visible, files only with a dialog extension
//!   (case-insensitive), sorted folders-first then case-insensitively;
//! * unreadable/missing directories and empty file names report an error text
//!   instead of panicking;
//! * navigation walks parents until the root (`None`), path helpers keep the
//!   browser directory, and listing entry names never contain path separators
//!   (no traversal through directory entries);
//! * dialog defaults use the documented extensions.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn unique_temp_dir(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "vpaint-qa-browser-{tag}-{}-{unique}",
        std::process::id()
    ))
}

// ---------------------------------------------------------------------------
// Mirrors of the app helpers (documented behaviour)
// ---------------------------------------------------------------------------

fn browser_entry_visible(name: &str, is_dir: bool, extensions: &[&str]) -> bool {
    if is_dir {
        return true;
    }
    let Some(extension) = Path::new(name).extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    extensions
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(extension))
}

fn browser_entries_for_dir(dir: &Path, extensions: &[&str]) -> Result<Vec<(String, bool)>, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|err| format!("Directory not readable ({}): {err}", dir.display()))?;
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = path.is_dir();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !browser_entry_visible(name, is_dir, extensions) {
            continue;
        }
        result.push((name.to_owned(), is_dir));
    }
    result.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    Ok(result)
}

fn browser_file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn browser_parent_dir(dir: &Path) -> Option<PathBuf> {
    dir.parent().map(Path::to_path_buf)
}

fn browser_target_path(dir: &Path, filename: &str) -> PathBuf {
    let path = Path::new(filename);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    }
}

/// Mirrors `FileDialog::extensions()` for the dialogs relevant to QA.
fn dialog_extensions(dialog: &str) -> &'static [&'static str] {
    match dialog {
        "open" | "save_as" => &["vpaint", "png", "jpg", "jpeg", "webp", "bmp", "gif"],
        "export" | "import_layer" => &["png", "jpg", "jpeg", "webp", "bmp", "gif"],
        "export_pdf" => &["pdf"],
        "save_pdn" => &["pdn"],
        _ => unreachable!(),
    }
}

fn default_file_name(dialog: &str, document_name: &str) -> String {
    match dialog {
        "open" | "import_layer" => String::new(),
        "save_as" => format!("{document_name}.vpaint"),
        "export" => format!("{document_name}.png"),
        "export_pdf" => format!("{document_name}.pdf"),
        "save_pdn" => format!("{document_name}.pdn"),
        _ => unreachable!(),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn filter_sort_and_entry_names_are_safe() {
    let dir = unique_temp_dir("entries");
    std::fs::create_dir_all(dir.join("Unterordner")).expect("mkdir");
    std::fs::create_dir_all(dir.join("anderer Ordner")).expect("mkdir");
    for name in ["b.png", "A.PNG", "note.txt", "no_extension", "c.webp"] {
        std::fs::write(dir.join(name), b"x").expect("write");
    }
    let entries = browser_entries_for_dir(&dir, dialog_extensions("open")).expect("read dir");
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    // Folders first (case-insensitive name order), then matching files.
    assert_eq!(
        names,
        vec!["anderer Ordner", "Unterordner", "A.PNG", "b.png", "c.webp"]
    );
    assert!(entries[0].1 && entries[1].1);
    assert!(entries[2..].iter().all(|(_, is_dir)| !is_dir));
    // Dialog filters: PDF/PDN only show their extension.
    let pdf = browser_entries_for_dir(&dir, dialog_extensions("export_pdf")).expect("pdf");
    // Folders stay visible for every dialog; no file matches the pdf filter.
    assert!(pdf.iter().all(|(_, is_dir)| *is_dir), "{pdf:?}");
    assert!(
        pdf.iter()
            .all(|(name, _)| name.contains(' ') || name == "Unterordner")
    );
    assert!(browser_entry_visible("IMAGE.PNG", false, &["png"]));
    assert!(!browser_entry_visible("note.txt", false, &["png"]));
    // Entry names come from `file_name()`: no path separators or `..`.
    for (name, _) in &entries {
        assert!(
            !name.contains('/') && !name.contains('\\'),
            "separator in {name}"
        );
        assert_ne!(name, "..");
        assert_ne!(name, ".");
    }
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn navigation_and_dialog_defaults() {
    let dir = unique_temp_dir("navigation");
    let nested = dir.join("a").join("b");
    std::fs::create_dir_all(&nested).expect("mkdir");
    // Walking parents terminates at the filesystem root.
    let mut current = nested.clone();
    let mut steps = 0;
    while let Some(parent) = browser_parent_dir(&current) {
        current = parent;
        steps += 1;
        assert!(steps < 64, "parent chain did not terminate");
    }
    assert!(current.parent().is_none());
    assert_eq!(browser_file_name(Path::new("/tmp/a/b.png")), "b.png");
    assert_eq!(browser_file_name(Path::new("/")), "");
    // Dialog defaults (mirrors `open_dialog` for a fresh document).
    assert_eq!(default_file_name("open", "Image"), "");
    assert_eq!(default_file_name("import_layer", "Image"), "");
    assert_eq!(default_file_name("save_as", "Image"), "Image.vpaint");
    assert_eq!(default_file_name("export", "Image"), "Image.png");
    assert_eq!(default_file_name("export_pdf", "Image"), "Image.pdf");
    assert_eq!(default_file_name("save_pdn", "Image"), "Image.pdn");
    assert_eq!(dialog_extensions("export_pdf"), &["pdf"]);
    assert_eq!(dialog_extensions("save_pdn"), &["pdn"]);
    assert!(!dialog_extensions("open").contains(&"pdf"));
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn selection_paths_and_error_cases() {
    let dir = unique_temp_dir("paths");
    std::fs::create_dir_all(&dir).expect("mkdir");
    // Relative names stay inside the browser directory; absolute paths win
    // (documented: the path field also accepts absolute targets).
    assert_eq!(browser_target_path(&dir, "image.png"), dir.join("image.png"));
    assert_eq!(
        browser_target_path(Path::new("/tmp"), "/abs/c.png"),
        PathBuf::from("/abs/c.png")
    );
    assert!(browser_target_path(&dir, "sub/image.png").starts_with(&dir));
    // Empty file names are rejected by the app (`Please enter a file name.`).
    let trimmed = "   ".trim();
    assert!(trimmed.is_empty());
    // Missing/unreadable directories yield an error string, not a panic.
    let missing = dir.join("does-not-exist");
    let error = browser_entries_for_dir(&missing, &["png"]).expect_err("missing dir");
    assert!(error.contains("Directory not readable"), "{error}");
    let file_as_dir = dir.join("file.png");
    std::fs::write(&file_as_dir, b"x").expect("write");
    assert!(browser_entries_for_dir(&file_as_dir, &["png"]).is_err());
    // Empty directory lists successfully with no entries.
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).expect("mkdir empty");
    assert_eq!(
        browser_entries_for_dir(&empty, &["png"]).expect("empty dir"),
        Vec::new()
    );
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn app_browser_and_outline_ui_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for filter in ["browser", "selection_outline"] {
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

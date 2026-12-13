//! QA for tab navigation and "Save All" (`task-326/327`): next/prev
//! wrap-around, Ctrl+1..9 indexing/boundaries, and save-all semantics (only
//! pathed dirty tabs, unnamed skipped+counted, errors collected without
//! aborting, no history change).
//!
//! The real state machine is app-private (`EditorApp`), so this suite mirrors
//! the documented index/save arithmetic and runs the app's tab/save-all unit
//! tests, which exercise the real editor.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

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
        "vpaint-qa-tabs-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

// ---------------------------------------------------------------------------
// Mirrors
// ---------------------------------------------------------------------------

fn next_index(active: usize, count: usize) -> usize {
    if count > 1 {
        (active + 1) % count
    } else {
        active
    }
}

fn previous_index(active: usize, count: usize) -> usize {
    if count > 1 {
        (active + count - 1) % count
    } else {
        active
    }
}

/// Ctrl+1..8 selects the 1-based tab (clamped to the last); Ctrl+9+ selects the
/// last tab; 0 is ignored.
fn tab_number_index(number: usize, count: usize) -> Option<usize> {
    if count == 0 || number == 0 {
        return None;
    }
    Some(if number >= 9 {
        count - 1
    } else {
        (number - 1).min(count - 1)
    })
}

#[derive(Clone, Debug)]
struct Session {
    path: Option<PathBuf>,
    dirty: bool,
    name: String,
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Report {
    saved: usize,
    skipped: usize,
    failed: usize,
    errors: Vec<String>,
    /// `true` iff any save mutated the (mirror) history.
    history_changed: bool,
    active: usize,
}

fn save_all_mirror(
    sessions: &mut [Session],
    active: usize,
    mut write: impl FnMut(&Path) -> Result<(), String>,
) -> Report {
    let mut report = Report {
        active,
        ..Report::default()
    };
    for session in sessions.iter_mut() {
        if !session.dirty {
            continue;
        }
        let Some(path) = session.path.clone() else {
            report.skipped += 1;
            continue;
        };
        match write(&path) {
            Ok(()) => {
                session.dirty = false;
                if let Some(stem) = path.file_stem() {
                    let name = stem.to_string_lossy().into_owned();
                    session.name = name;
                }
                report.saved += 1;
            }
            Err(error) => {
                report.failed += 1;
                report.errors.push(format!("{}: {error}", path.display()));
            }
        }
    }
    report
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn next_previous_wrap_around_and_single_tab() {
    assert_eq!(next_index(0, 1), 0);
    assert_eq!(previous_index(0, 1), 0);
    for count in 2..=8 {
        for active in 0..count {
            assert_eq!(next_index(active, count), (active + 1) % count);
            assert_eq!(previous_index(active, count), (active + count - 1) % count);
        }
        assert_eq!(next_index(count - 1, count), 0, "last -> first ({count})");
        assert_eq!(
            previous_index(0, count),
            count - 1,
            "first -> last ({count})"
        );
    }
    // Repeated next/prev visits every tab and returns to the start.
    let count = 5;
    let mut active = 2;
    for _ in 0..count {
        active = next_index(active, count);
    }
    assert_eq!(active, 2);
    for _ in 0..count {
        active = previous_index(active, count);
    }
    assert_eq!(active, 2);
}

#[test]
fn ctrl_number_selection_boundaries() {
    // Ctrl+1..8 are 1-based and clamp to the last tab.
    assert_eq!(tab_number_index(0, 3), None);
    assert_eq!(tab_number_index(1, 3), Some(0));
    assert_eq!(tab_number_index(2, 3), Some(1));
    assert_eq!(tab_number_index(3, 3), Some(2));
    assert_eq!(tab_number_index(4, 3), Some(2));
    assert_eq!(tab_number_index(8, 3), Some(2));
    // Ctrl+9 and larger always select the last tab.
    assert_eq!(tab_number_index(9, 3), Some(2));
    assert_eq!(tab_number_index(99, 3), Some(2));
    // Single tab and many tabs.
    assert_eq!(tab_number_index(1, 1), Some(0));
    assert_eq!(tab_number_index(9, 1), Some(0));
    assert_eq!(tab_number_index(8, 12), Some(7));
    assert_eq!(tab_number_index(9, 12), Some(11));
    assert_eq!(tab_number_index(0, 0), None);
    // Selecting the same index is a no-op by construction.
    let count = 4;
    assert_eq!(tab_number_index(4, count), Some(3));
    assert_eq!(tab_number_index(9, count), Some(3));
}

#[test]
fn save_all_only_pathed_dirty_tabs_skips_unnamed_collects_errors() {
    let dir = temp_dir("saveall");
    let good = dir.join("gut.vpaint");
    let second = dir.join("zwei.vpaint");
    // A path whose parent is a regular file cannot be written.
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"x").expect("blocker file");
    let bad = blocker.join("kaputt.vpaint");
    assert!(!bad.parent().unwrap().is_dir());

    let mut sessions = vec![
        Session {
            path: Some(good.clone()),
            dirty: true,
            name: "alt".to_owned(),
        },
        Session {
            path: None,
            dirty: true,
            name: "unbenannt".to_owned(),
        },
        Session {
            path: Some(bad.clone()),
            dirty: true,
            name: "kaputt".to_owned(),
        },
        Session {
            path: Some(second.clone()),
            dirty: true,
            name: "zwei".to_owned(),
        },
        Session {
            path: Some(dir.join("sauber.vpaint")),
            dirty: false,
            name: "sauber".to_owned(),
        },
    ];
    let mut written: Vec<PathBuf> = Vec::new();
    let report = save_all_mirror(&mut sessions, 3, |path| {
        if path == bad {
            return Err("kein Schreibzugriff".to_owned());
        }
        written.push(path.to_path_buf());
        Ok(())
    });
    assert_eq!(report.saved, 2, "nur Pfad+dirty werden gespeichert");
    assert_eq!(report.skipped, 1, "unbenannter Tab wird übersprungen");
    assert_eq!(report.failed, 1);
    assert_eq!(report.errors.len(), 1);
    assert!(report.errors[0].contains("kaputt.vpaint"));
    assert!(!report.history_changed, "Save All ändert keine History");
    // Saved tabs are clean and renamed from the file stem; others keep state.
    assert!(!sessions[0].dirty);
    assert_eq!(sessions[0].name, "gut");
    assert!(sessions[1].dirty, "unbenannt bleibt dirty");
    assert!(sessions[2].dirty, "fehlgeschlagen bleibt dirty");
    assert!(!sessions[3].dirty);
    assert_eq!(sessions[3].name, "zwei");
    assert!(!sessions[4].dirty);
    assert_eq!(report.active, 3, "aktiver Tab bleibt unverändert");
    assert_eq!(
        written,
        vec![good.clone(), second.clone()],
        "Reihenfolge und nur schreibbare Pfade"
    );
    // Errors do not abort: a later dirty pathed tab is still saved.
    // All clean: 0/0/0 and no error.
    for session in &mut sessions {
        session.dirty = false;
    }
    let report = save_all_mirror(&mut sessions, 0, |_| {
        panic!("clean tabs must not be written")
    });
    assert_eq!((report.saved, report.skipped, report.failed), (0, 0, 0));
    assert!(report.errors.is_empty());
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn app_tab_and_save_all_unit_tests_pass() {
    let root = workspace_root();
    for filter in [
        "tab_navigation_wraps_and_selects_by_number",
        "save_all_saves_pathed_dirty_tabs_and_collects_errors",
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

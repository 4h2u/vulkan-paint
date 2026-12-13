//! QA for the multi-document tabs (`task-294/295`).
//!
//! The tab/session manager (`DocumentSession`, stash/load/switch/open/close)
//! lives bin-only in `vpaint-app`. This suite mirrors the documented Session
//! contract on `Document`/`History` (each tab keeps its own document *and*
//! history, stash sets `fit_pending`, switching restores it, opening replaces an
//! unused empty tab, closing dirty tabs prompts, closing the last tab creates a
//! fresh empty one) and runs the app's session unit tests.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use vpaint_core::{Document, History, Point, Rgba8};

const NEW_TAB_SIZE: (u32, u32) = (1280, 800);
const NEW_TAB_NAME: &str = "Unbenannt";

#[derive(Clone)]
struct Session {
    doc: Document,
    history: History,
    path: Option<PathBuf>,
    dirty: bool,
    fit_pending: bool,
    name: String,
}

fn fresh_session(doc: Document, path: Option<PathBuf>, dirty: bool) -> Session {
    let name = path
        .as_ref()
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| doc.name.clone());
    let mut doc = doc;
    doc.name = name.clone();
    Session {
        doc,
        history: History::new(64),
        path,
        dirty,
        fit_pending: true,
        name,
    }
}

fn empty_doc(width: u32, height: u32, name: &str) -> Document {
    let mut doc = Document::new(width, height);
    doc.name = name.to_owned();
    doc
}

/// Mirror of the app's tab fields + session transitions.
struct Tabs {
    sessions: Vec<Session>,
    active: usize,
    pending: Option<usize>,
    // Active working fields (mirror of `EditorApp`).
    doc: Document,
    history: History,
    path: Option<PathBuf>,
    dirty: bool,
    fit_pending: bool,
}

impl Tabs {
    fn new(doc: Document) -> Self {
        let session = fresh_session(doc.clone(), None, false);
        Self {
            sessions: vec![session],
            active: 0,
            pending: None,
            doc,
            history: History::new(64),
            path: None,
            dirty: false,
            fit_pending: false,
        }
    }

    fn snapshot(&self) -> Session {
        Session {
            doc: self.doc.clone(),
            history: self.history.clone(),
            path: self.path.clone(),
            dirty: self.dirty,
            fit_pending: self.fit_pending,
            name: self.doc.name.clone(),
        }
    }

    fn stash(&mut self) {
        let mut session = self.snapshot();
        session.fit_pending = true;
        self.sessions[self.active] = session;
    }

    fn load(&mut self) {
        let session = self.sessions[self.active].clone();
        self.doc = session.doc;
        self.history = session.history;
        self.path = session.path;
        self.dirty = session.dirty;
        self.fit_pending = session.fit_pending;
        self.sessions[self.active].fit_pending = false;
        if !session.name.is_empty() {
            self.doc.name = session.name;
        }
    }

    fn switch(&mut self, index: usize) -> bool {
        if index == self.active || index >= self.sessions.len() {
            return false;
        }
        self.stash();
        self.active = index;
        self.load();
        true
    }

    fn unused_empty(&self) -> bool {
        self.path.is_none()
            && !self.dirty
            && !self.history.can_undo()
            && !self.history.can_redo()
            && self.doc.total_layer_count() <= 1
    }

    fn open(&mut self, doc: Document, path: Option<PathBuf>) {
        let session = fresh_session(doc, path, false);
        if self.unused_empty() {
            self.sessions[self.active] = session;
        } else {
            self.stash();
            self.sessions.push(session);
            self.active = self.sessions.len() - 1;
        }
        self.load();
    }

    fn new_empty_tab(&mut self) {
        self.open(
            empty_doc(NEW_TAB_SIZE.0, NEW_TAB_SIZE.1, NEW_TAB_NAME),
            None,
        );
    }

    fn remove(&mut self, index: usize) {
        if index >= self.sessions.len() {
            return;
        }
        if index == self.active {
            self.sessions.remove(index);
            if self.sessions.is_empty() {
                let doc = empty_doc(NEW_TAB_SIZE.0, NEW_TAB_SIZE.1, NEW_TAB_NAME);
                self.sessions.push(fresh_session(doc, None, false));
                self.active = 0;
            } else {
                self.active = index.min(self.sessions.len() - 1);
            }
            self.load();
        } else {
            self.sessions.remove(index);
            if index < self.active {
                self.active -= 1;
            }
        }
    }

    fn close(&mut self, index: usize) {
        if index >= self.sessions.len() {
            return;
        }
        let dirty = if index == self.active {
            self.dirty
        } else {
            self.sessions[index].dirty
        };
        if dirty {
            self.pending = Some(index);
            return;
        }
        self.remove(index);
    }

    fn any_dirty(&self) -> bool {
        self.dirty || self.sessions.iter().any(|session| session.dirty)
    }

    fn save_metadata(&mut self, name: &str, path: PathBuf) {
        self.doc.name = name.to_owned();
        self.path = Some(path);
        self.dirty = false;
        if self.sessions.get(self.active).is_some() {
            self.sessions[self.active] = self.snapshot();
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn stash_load_keeps_document_and_history_separate() {
    let mut tabs = Tabs::new(empty_doc(4, 4, "A"));
    tabs.doc
        .active_layer_mut()
        .surface
        .fill(Rgba8::opaque(10, 0, 0));
    tabs.history
        .record_labeled(tabs.doc.snapshot(), "A: Schritt 1");
    tabs.doc
        .active_layer_mut()
        .surface
        .fill(Rgba8::opaque(20, 0, 0));
    tabs.dirty = true;
    assert!(!tabs.unused_empty());

    // Open a second tab: the active session is stashed, the new one is active.
    tabs.open(empty_doc(6, 3, "B"), Some(PathBuf::from("/tmp/Bild.png")));
    assert_eq!(tabs.sessions.len(), 2);
    assert_eq!(tabs.active, 1);
    assert_eq!(tabs.doc.width(), 6);
    assert_eq!(tabs.doc.name, "Bild");
    assert_eq!(tabs.history.undo_len(), 0);
    assert!(!tabs.dirty);
    assert_eq!(tabs.path.as_deref(), Some(Path::new("/tmp/Bild.png")));
    // Tab 1 kept its own document/history/dirty marker.
    assert_eq!(tabs.sessions[0].doc.width(), 4);
    assert_eq!(tabs.sessions[0].history.undo_len(), 1);
    assert!(tabs.sessions[0].dirty);
    assert!(tabs.sessions[0].fit_pending);

    // Switch back: the last snapshot wins and history labels survive.
    assert!(tabs.switch(0));
    assert_eq!(tabs.doc.width(), 4);
    assert_eq!(
        tabs.doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::opaque(20, 0, 0))
    );
    assert_eq!(tabs.history.undo_len(), 1);
    assert_eq!(tabs.history.undo_label(), Some("A: Schritt 1"));
    assert!(tabs.dirty);
    assert!(tabs.fit_pending);
    // Stash/load clears the tab's own fit flag after loading it.
    assert!(!tabs.sessions[0].fit_pending);
    // Switching to the active/invalid index is a no-op.
    assert!(!tabs.switch(0));
    assert!(!tabs.switch(99));
    // Stashing the active session again preserves its history.
    tabs.switch(1);
    assert_eq!(tabs.sessions[0].history.undo_len(), 1);
    assert_eq!(tabs.sessions[0].doc.width(), 4);
}

#[test]
fn open_replace_unused_and_save_metadata() {
    // An unused empty tab is replaced instead of adding a second tab.
    let mut tabs = Tabs::new(empty_doc(1, 1, "Unbenannt"));
    assert!(tabs.unused_empty());
    tabs.open(empty_doc(5, 5, "X"), Some(PathBuf::from("/tmp/neu.vpaint")));
    assert_eq!(tabs.sessions.len(), 1);
    assert_eq!(tabs.doc.name, "neu");
    assert_eq!(tabs.path.as_deref(), Some(Path::new("/tmp/neu.vpaint")));
    // A used tab is stashed and a new tab is appended.
    tabs.doc.active_layer_mut().surface.fill(Rgba8::RED);
    tabs.dirty = true;
    tabs.open(empty_doc(3, 3, "Y"), None);
    assert_eq!(tabs.sessions.len(), 2);
    assert_eq!(tabs.active, 1);
    // `+`/new empty tab: 1280x800, "Unbenannt", not dirty.
    tabs.new_empty_tab();
    // The unused empty active tab (Y) is replaced rather than duplicated.
    assert_eq!(tabs.sessions.len(), 2);
    assert_eq!((tabs.doc.width(), tabs.doc.height()), NEW_TAB_SIZE);
    assert_eq!(tabs.doc.name, NEW_TAB_NAME);
    assert!(!tabs.dirty);
    assert!(tabs.path.is_none());
    // Save updates name/path/dirty in the active session.
    tabs.save_metadata("Gespeichert", PathBuf::from("/tmp/Gespeichert.vpaint"));
    assert_eq!(tabs.sessions[tabs.active].name, "Gespeichert");
    assert_eq!(
        tabs.sessions[tabs.active].path.as_deref(),
        Some(Path::new("/tmp/Gespeichert.vpaint"))
    );
    assert!(!tabs.sessions[tabs.active].dirty);
    // The earlier tab X is still dirty, so any_dirty stays true.
    assert!(tabs.any_dirty());
}

#[test]
fn close_prompt_last_tab_and_dirty_markers() {
    let mut tabs = Tabs::new(empty_doc(4, 4, "A"));
    tabs.doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    tabs.dirty = true;
    tabs.history.record_labeled(tabs.doc.snapshot(), "A");
    // Dirty active tab: closing prompts instead of removing.
    tabs.close(0);
    assert_eq!(tabs.pending, Some(0));
    assert_eq!(tabs.sessions.len(), 1);
    // Accept the prompt (discard) and open a second clean tab.
    tabs.pending = None;
    tabs.dirty = false;
    tabs.open(empty_doc(5, 5, "B"), None);
    assert_eq!(tabs.sessions.len(), 2);
    // Closing a clean non-active tab removes it and keeps the active index.
    tabs.close(0);
    assert!(tabs.pending.is_none());
    assert_eq!(tabs.sessions.len(), 1);
    assert_eq!(tabs.active, 0);
    assert_eq!(tabs.doc.name, "B");
    // Closing the last tab creates a fresh empty one (never zero tabs).
    tabs.remove(0);
    assert_eq!(tabs.sessions.len(), 1);
    assert_eq!((tabs.doc.width(), tabs.doc.height()), NEW_TAB_SIZE);
    assert_eq!(tabs.doc.name, NEW_TAB_NAME);
    assert!(!tabs.dirty);
    assert_eq!(tabs.history.undo_len(), 0);
    // Dirty marker incl. other tabs; a used tab makes the next open append.
    tabs.open(empty_doc(2, 2, "C"), None);
    tabs.history.record_labeled(tabs.doc.snapshot(), "C");
    tabs.open(empty_doc(3, 3, "D"), None);
    assert_eq!(tabs.active, 1);
    assert_eq!(tabs.sessions.len(), 2);
    tabs.sessions[0].dirty = true;
    assert!(tabs.any_dirty());
    tabs.sessions[0].dirty = false;
    assert!(!tabs.any_dirty());
    // Closing the active clean tab falls back to the previous tab.
    tabs.close(1);
    assert_eq!(tabs.sessions.len(), 1);
    assert_eq!(tabs.active, 0);
    assert_eq!(tabs.doc.name, "C");
    // Closing an invalid index is a no-op.
    tabs.close(99);
    assert_eq!(tabs.sessions.len(), 1);
}

#[test]
fn app_session_and_shortcut_unit_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for filter in [
        "sessions_stash_load_and_keep_separate_history",
        "sessions_new_open_close_and_last_tab",
        "session_save_updates_name_path_and_dirty",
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

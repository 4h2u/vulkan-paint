//! Shared helpers for the cross-crate integration tests.

#![allow(dead_code)]

pub mod gpu;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Minimal, dependency-free temporary directory.
///
/// We deliberately avoid `tempfile` so the QA workspace needs no crates outside
/// the workspace dependency set (headless/offline builds stay possible).
pub struct TempDir {
    path: PathBuf,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl TempDir {
    pub fn new(label: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("vpaint-qa-{}-{}-{}", std::process::id(), label, n));
        std::fs::create_dir_all(&path).expect("create QA temp dir");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Assert that a channel is within `tol` of an expected floating point value.
pub fn assert_close(actual: u8, expected: f32, tol: f32, ctx: &str) {
    let diff = (actual as f32 - expected).abs();
    assert!(
        diff <= tol,
        "{ctx}: expected ~{expected:.2} +/- {tol}, got {actual} (diff {diff:.2})"
    );
}

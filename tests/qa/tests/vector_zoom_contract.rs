//! Cross-crate contract for display-only image magnification.
//! The concrete filters, persistence and app state are tested in vpaint-app;
//! this QA checks the public wiring and runs those tests without a real GPU.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

#[test]
fn vector_zoom_has_two_settings_controls_and_no_ui_scaling() {
    let root = workspace_root();
    let panels = std::fs::read_to_string(root.join("crates/vpaint-app/src/panels.rs"))
        .expect("panels source");
    let app =
        std::fs::read_to_string(root.join("crates/vpaint-app/src/app.rs")).expect("app source");
    let canvas = std::fs::read_to_string(root.join("crates/vpaint-app/src/canvas.rs"))
        .expect("canvas source");
    assert!(panels.contains("\"Vector zoom\""));
    assert!(panels.contains("self.vector_zoom_content(ui, \"sidebar\")"));
    assert!(panels.contains("self.vector_zoom_content(ui, \"dialog\")"));
    assert!(panels.contains("vpaint_vector_zoom_{id_salt}"));
    assert!(panels.contains("VectorZoomMode::ALL"));
    assert!(
        app.contains("ctx.set_zoom_factor(0.7)"),
        "existing fixed UI scale must remain"
    );
    assert!(
        !app.contains("settings.vector_zoom *"),
        "image setting must not become UI scale"
    );
    assert!(canvas.contains("self.vector_zoom_cache.texture"));
    assert!(canvas.contains("self.zoom"));
}

#[test]
fn app_vector_zoom_algorithm_settings_cache_and_mapping_tests_pass() {
    let root = workspace_root();
    for filter in [
        "image_zoom::tests",
        "vector_zoom_defaults_legacy_serde_and_roundtrip",
        "vector_zoom_mode_changes_display_only_and_preserves_mapping",
        "cpu_fallback_texture_refilters_without_document_mutation",
    ] {
        let output = Command::new("cargo")
            .args(["test", "-p", "vpaint-app", "--target-dir", "target", filter])
            .current_dir(&root)
            .output()
            .expect("run app vector zoom tests");
        assert!(
            output.status.success(),
            "{filter} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("test result: ok") && !stdout.contains("; 0 passed"),
            "{filter}: {stdout}"
        );
    }
}

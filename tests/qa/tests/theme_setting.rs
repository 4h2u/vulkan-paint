//! QA for the Hell/Dunkel theme (`task-331/332`): Dark default, settings
//! roundtrip for Light, visuals selection and the Settings combo box, without
//! touching documents or history.
//!
//! The real `Theme`/`PersistedSettings`/`EditorApp` live bin-only in
//! `vpaint-app`; this suite mirrors the serialized contract, checks the UI
//! wiring in the sources and runs the app's theme/settings unit tests.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

// ---------------------------------------------------------------------------
// Mirror of the documented theme/settings contract
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    const ALL: [Self; 2] = [Self::Dark, Self::Light];

    const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dunkel",
            Self::Light => "Hell",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    theme: Theme,
    #[serde(default)]
    extra: Vec<String>,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn theme_metadata_and_serde_roundtrip() {
    assert_eq!(Theme::default(), Theme::Dark, "Default ist dunkel");
    assert_eq!(Theme::ALL, [Theme::Dark, Theme::Light]);
    assert_eq!(
        Theme::ALL
            .iter()
            .map(|theme| theme.label())
            .collect::<Vec<_>>(),
        vec!["Dunkel", "Hell"]
    );
    for (theme, json) in [(Theme::Dark, "\"dark\""), (Theme::Light, "\"light\"")] {
        let encoded = serde_json::to_string(&theme).unwrap();
        assert_eq!(encoded, json);
        assert_eq!(serde_json::from_str::<Theme>(&encoded).unwrap(), theme);
    }
    // Unknown theme names are rejected by the (strict) enum schema.
    assert!(serde_json::from_str::<Theme>("\"auto\"").is_err());
}

#[test]
fn settings_roundtrip_preserves_dark_and_light_and_defaults_missing_theme() {
    // Dark default and Light roundtrip through the serialized settings.
    let default = Settings::default();
    assert_eq!(default.theme, Theme::Dark);
    let dark_json = serde_json::to_string(&default).unwrap();
    assert!(dark_json.contains("\"theme\":\"dark\""), "{dark_json}");
    assert_eq!(
        serde_json::from_str::<Settings>(&dark_json).unwrap(),
        default
    );

    let light = Settings {
        theme: Theme::Light,
        extra: vec!["a".to_owned()],
    };
    let light_json = serde_json::to_value(&light).unwrap();
    assert_eq!(light_json["theme"], "light");
    let decoded: Settings =
        serde_json::from_str(&serde_json::to_string(&light).unwrap()).expect("roundtrip light");
    assert_eq!(decoded, light);
    assert_eq!(decoded.theme, Theme::Light);

    // Missing `theme` falls back to the Dark default (serde(default)).
    let decoded: Settings = serde_json::from_str("{\"extra\":[]}").expect("missing theme");
    assert_eq!(decoded.theme, Theme::Dark);
    // Unknown fields are tolerated (forward compatibility).
    let decoded: Settings =
        serde_json::from_str("{\"theme\":\"light\",\"unknown\":1}").expect("unknown field");
    assert_eq!(decoded.theme, Theme::Light);
}

#[test]
fn theme_ui_wiring_and_app_theme_tests() {
    let root = workspace_root();
    let app_source =
        std::fs::read_to_string(root.join("crates/vpaint-app/src/app.rs")).expect("read app.rs");
    let panels_source = std::fs::read_to_string(root.join("crates/vpaint-app/src/panels.rs"))
        .expect("read panels.rs");
    // The Settings combo box iterates over Theme::ALL and shows its labels.
    assert!(panels_source.contains("vpaint_theme"), "missing combo id");
    assert!(panels_source.contains("Theme::ALL"), "missing ALL loop");
    assert!(
        panels_source.contains("selectable_value"),
        "missing combo entries"
    );
    assert!(
        panels_source.contains("theme.label()"),
        "missing label text"
    );
    // Applying the theme selects egui Dark/Light visuals.
    assert!(app_source.contains("egui::Visuals::dark()"));
    assert!(app_source.contains("egui::Visuals::light()"));
    assert!(app_source.contains("fn apply_theme"));
    // Theme tests: default Dark, Light visuals, no doc/history mutation, Light
    // from loaded settings; settings default/roundtrip include the theme.
    for filter in [
        "theme_defaults_visuals_toggle_and_settings_roundtrip",
        "default_is_versioned_and_neutral",
        "roundtrip_save_load_preserves_values",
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

//! QA for the F5–F8 panel toggles (`task-288/289`).
//!
//! The toggle state machine (`PanelKind`, `toggle_panel`, `show_panel`) and the
//! persisted settings live in the bin-only `vpaint-app` crate. This suite
//! mirrors the documented contract (four panels, defaults all visible,
//! F5–F8 toggle, Ctrl+Shift+F5–F8 show, status text, settings roundtrip) and
//! runs the app's panel/settings unit tests as an authoritative step.

mod common;

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

/// Mirrors `PanelKind` from the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum PanelKind {
    Tools,
    History,
    Layers,
    Colors,
}

impl PanelKind {
    const ALL: [Self; 4] = [Self::Tools, Self::History, Self::Layers, Self::Colors];

    const fn label(self) -> &'static str {
        match self {
            Self::Tools => "Werkzeugleiste",
            Self::History => "Verlauf",
            Self::Layers => "Ebenen",
            Self::Colors => "Farben",
        }
    }

    /// F5–F8; `Ctrl+Shift+<key>` shows the panel safely.
    const fn function_key(self) -> &'static str {
        match self {
            Self::Tools => "F5",
            Self::History => "F6",
            Self::Layers => "F7",
            Self::Colors => "F8",
        }
    }

    const fn show_shortcut(self) -> &'static str {
        match self {
            Self::Tools => "Ctrl+Shift+F5",
            Self::History => "Ctrl+Shift+F6",
            Self::Layers => "Ctrl+Shift+F7",
            Self::Colors => "Ctrl+Shift+F8",
        }
    }
}

/// Mirrors the panel visibility flags + behaviour of `EditorApp`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PanelState {
    tools: bool,
    history: bool,
    layers: bool,
    colors: bool,
    status: String,
}

impl Default for PanelState {
    fn default() -> Self {
        // App defaults: all four panels visible.
        Self {
            tools: true,
            history: true,
            layers: true,
            colors: true,
            status: String::new(),
        }
    }
}

impl PanelState {
    fn visible(&self, panel: PanelKind) -> bool {
        match panel {
            PanelKind::Tools => self.tools,
            PanelKind::History => self.history,
            PanelKind::Layers => self.layers,
            PanelKind::Colors => self.colors,
        }
    }

    fn set_visible(&mut self, panel: PanelKind, visible: bool) {
        match panel {
            PanelKind::Tools => self.tools = visible,
            PanelKind::History => self.history = visible,
            PanelKind::Layers => self.layers = visible,
            PanelKind::Colors => self.colors = visible,
        }
        self.status = format!(
            "{}: {}",
            panel.label(),
            if visible { "sichtbar" } else { "ausgeblendet" }
        );
    }

    fn toggle(&mut self, panel: PanelKind) {
        let visible = !self.visible(panel);
        self.set_visible(panel, visible);
    }

    fn show(&mut self, panel: PanelKind) {
        self.set_visible(panel, true);
    }
}

/// Mirror of the persisted settings fields relevant to panel visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PanelSettings {
    show_tools_panel: bool,
    show_history_panel: bool,
    show_layers_panel: bool,
    show_colors_panel: bool,
}

impl Default for PanelSettings {
    fn default() -> Self {
        // Settings defaults: every panel enabled.
        Self {
            show_tools_panel: true,
            show_history_panel: true,
            show_layers_panel: true,
            show_colors_panel: true,
        }
    }
}

impl PanelSettings {
    fn get(self, panel: PanelKind) -> bool {
        match panel {
            PanelKind::Tools => self.show_tools_panel,
            PanelKind::History => self.show_history_panel,
            PanelKind::Layers => self.show_layers_panel,
            PanelKind::Colors => self.show_colors_panel,
        }
    }

    fn set(&mut self, panel: PanelKind, visible: bool) {
        match panel {
            PanelKind::Tools => self.show_tools_panel = visible,
            PanelKind::History => self.show_history_panel = visible,
            PanelKind::Layers => self.show_layers_panel = visible,
            PanelKind::Colors => self.show_colors_panel = visible,
        }
    }
}

#[test]
fn function_key_mapping_labels_and_defaults() {
    assert_eq!(PanelKind::ALL.len(), 4);
    let labels: Vec<&str> = PanelKind::ALL.iter().map(|panel| panel.label()).collect();
    assert_eq!(
        labels,
        vec!["Werkzeugleiste", "Verlauf", "Ebenen", "Farben"]
    );
    for (panel, toggle_key, show_key) in [
        (PanelKind::Tools, "F5", "Ctrl+Shift+F5"),
        (PanelKind::History, "F6", "Ctrl+Shift+F6"),
        (PanelKind::Layers, "F7", "Ctrl+Shift+F7"),
        (PanelKind::Colors, "F8", "Ctrl+Shift+F8"),
    ] {
        assert_eq!(panel.function_key(), toggle_key, "{panel:?}");
        assert_eq!(panel.show_shortcut(), show_key, "{panel:?}");
    }
    // No duplicate keys; all four F5–F8 and all four Ctrl+Shift variants exist.
    let toggle_keys: std::collections::BTreeSet<_> = PanelKind::ALL
        .iter()
        .map(|panel| panel.function_key())
        .collect();
    assert_eq!(toggle_keys, ["F5", "F6", "F7", "F8"].into_iter().collect());
    let show_keys: std::collections::BTreeSet<_> = PanelKind::ALL
        .iter()
        .map(|panel| panel.show_shortcut())
        .collect();
    assert_eq!(
        show_keys,
        [
            "Ctrl+Shift+F5",
            "Ctrl+Shift+F6",
            "Ctrl+Shift+F7",
            "Ctrl+Shift+F8"
        ]
        .into_iter()
        .collect()
    );
    // Defaults: all panels visible, matching the persisted settings default.
    let state = PanelState::default();
    for panel in PanelKind::ALL {
        assert!(state.visible(panel), "{panel:?} default visible");
    }
    assert!(PanelSettings::default().show_tools_panel);
    assert!(PanelSettings::default().show_history_panel);
    assert!(PanelSettings::default().show_layers_panel);
    assert!(PanelSettings::default().show_colors_panel);
}

#[test]
fn toggle_show_all_off_all_on_and_status_text() {
    let mut state = PanelState::default();
    // Toggle each panel off: status mentions the panel and "ausgeblendet".
    for panel in PanelKind::ALL {
        state.toggle(panel);
        assert!(!state.visible(panel), "{panel:?} must be hidden");
        assert!(state.status.contains(panel.label()), "{}", state.status);
        assert!(state.status.contains("ausgeblendet"), "{}", state.status);
    }
    assert!(!state.tools && !state.history && !state.layers && !state.colors);
    // Toggling again brings it back; Ctrl+Shift+<key> shows idempotently.
    for panel in PanelKind::ALL {
        state.toggle(panel);
        assert!(state.visible(panel), "{panel:?} must be visible");
        assert!(state.status.contains("sichtbar"), "{}", state.status);
        state.show(panel);
        assert!(state.visible(panel));
    }
    // Show on an already-visible panel is a no-op (does not flip it).
    state.set_visible(PanelKind::History, false);
    state.show(PanelKind::History);
    state.show(PanelKind::History);
    assert!(state.history);
    // Every subset of the four panels can be reached by toggles.
    for bits in 0u8..16 {
        let mut state = PanelState::default();
        for (index, panel) in PanelKind::ALL.iter().enumerate() {
            if bits & (1 << index) != 0 {
                state.toggle(*panel);
            }
            assert_eq!(state.visible(*panel), bits & (1 << index) == 0);
        }
        // Showing all panels recovers the default (visible) state.
        for panel in PanelKind::ALL {
            state.show(panel);
            assert!(state.visible(panel), "{panel:?} visible again");
        }
    }
}

#[test]
fn settings_roundtrip_preserves_every_panel_combination() {
    for bits in 0u8..16 {
        let mut settings = PanelSettings::default();
        for (index, panel) in PanelKind::ALL.iter().enumerate() {
            settings.set(*panel, bits & (1 << index) == 0);
        }
        if bits == 0 {
            // Sample a sensible mixed state too.
            settings.set(PanelKind::History, false);
            settings.set(PanelKind::Colors, false);
        }
        let json = serde_json::to_string(&settings).expect("serialize");
        let loaded: PanelSettings = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(loaded, settings, "roundtrip for bits {bits:04b}");
        for panel in PanelKind::ALL {
            assert_eq!(loaded.get(panel), settings.get(panel), "{panel:?}");
        }
        // JSON uses the documented field names.
        for key in [
            "show_tools_panel",
            "show_history_panel",
            "show_layers_panel",
            "show_colors_panel",
        ] {
            assert!(json.contains(key), "missing {key}: {json}");
        }
    }
    // Unknown extra fields are ignored by the settings schema.
    let with_extra = r#"{
        "show_tools_panel": false,
        "show_history_panel": true,
        "show_layers_panel": false,
        "show_colors_panel": true,
        "future_field": 42
    }"#;
    let loaded: PanelSettings = serde_json::from_str(with_extra).expect("extra fields ignored");
    assert!(!loaded.show_tools_panel);
    assert!(loaded.show_history_panel);
    assert!(!loaded.show_layers_panel);
    assert!(loaded.show_colors_panel);
}

#[test]
fn app_panel_toggle_and_settings_tests_pass() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    for filter in ["panel_toggles", "roundtrip_save_load_preserves_values"] {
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

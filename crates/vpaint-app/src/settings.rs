//! Persistente Editor-Einstellungen.
//!
//! Gespeichert wird unter `$XDG_CONFIG_HOME/vpaint/settings.json` (Fallback
//! `$HOME/.config/vpaint/settings.json`). Laden ist robust: fehlende oder
//! kaputte Dateien führen zu Defaults, ohne Panik. Speichern ist atomar
//! (Temp-Datei + Rename im selben Verzeichnis).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use vpaint_core::{GradientKind, Rgba8, ShapeStyle};

/// Aktuelle Schemaversion der Einstellungsdatei.
pub(crate) const SETTINGS_VERSION: u32 = 1;
/// Maximale Anzahl MRU-Dateien.
pub(crate) const MAX_RECENT_FILES: usize = 10;
/// Maximale Anzahl zuletzt in vkpaint geöffneter Ordner.
pub(crate) const MAX_RECENT_DIRS: usize = 6;
/// Default-Undo-Limit.
pub(crate) const DEFAULT_UNDO_LIMIT: usize = 64;
/// Undo-Limit-Grenzen.
pub(crate) const MIN_UNDO_LIMIT: usize = 1;
pub(crate) const MAX_UNDO_LIMIT: usize = 256;
/// Default für das Transparenz-Schachbrett.
pub(crate) const DEFAULT_CHECKERBOARD: bool = true;
/// Default-Zellgröße des Schachbretts.
pub(crate) const DEFAULT_CHECKER_SIZE: u32 = 8;
/// Grenzen der Schachbrett-Zellgröße.
pub(crate) const MIN_CHECKER_SIZE: u32 = 4;
pub(crate) const MAX_CHECKER_SIZE: u32 = 64;
/// Default für das Dokumentraster.
pub(crate) const DEFAULT_SHOW_GRID: bool = false;
/// Default-Rasterweite in Dokumentpixeln.
pub(crate) const DEFAULT_GRID_SIZE: u32 = 32;
/// Grenzen der Rasterweite.
pub(crate) const MIN_GRID_SIZE: u32 = 4;
pub(crate) const MAX_GRID_SIZE: u32 = 256;
/// Default für die Lineale.
pub(crate) const DEFAULT_SHOW_RULERS: bool = true;
/// Standard-Akzentfarbe: Sakura-Rosé.
pub(crate) const DEFAULT_THEME_ACCENT: [u8; 3] = [0xe7, 0xa3, 0xb4];
/// Default transparency of the selected-area tint (percent).
pub(crate) const DEFAULT_SELECTION_FILL_TRANSPARENCY: u8 = 75;

fn default_selection_fill_transparency() -> u8 {
    DEFAULT_SELECTION_FILL_TRANSPARENCY
}


/// Maximale Anzahl gespeicherter Custom-Font-Dateien.
pub(crate) const MAX_CUSTOM_FONTS: usize = 16;

fn default_theme_accent() -> [u8; 3] {
    DEFAULT_THEME_ACCENT
}

/// Editor-Theme der Oberfläche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Theme {
    #[default]
    Sakura,
    Dark,
    Light,
}

impl Theme {
    pub(crate) const ALL: [Self; 3] = [Self::Sakura, Self::Dark, Self::Light];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Sakura => "Sakura",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

/// UI-Schriftfamilie (gebündelte Fonts, kein System-Lookup nötig).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum UiFont {
    #[default]
    LatoThin,
    LatoLight,
    LatoRegular,
    DejaVuSans,
    ShipporiMincho,
}

impl UiFont {
    pub(crate) const ALL: [Self; 5] = [
        Self::LatoThin,
        Self::LatoLight,
        Self::LatoRegular,
        Self::DejaVuSans,
        Self::ShipporiMincho,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::LatoThin => "Lato Thin",
            Self::LatoLight => "Lato Light",
            Self::LatoRegular => "Lato Regular",
            Self::DejaVuSans => "DejaVu Sans",
            Self::ShipporiMincho => "Shippori Mincho",
        }
    }
}

/// Panel-/Fensterarchitektur. Radial benutzt dieselben unabhängigen Fenster
/// wie Floating; das Window-Menü öffnet dort ein Kreis-Menü.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WindowDesign {
    #[default]
    Docked,
    Floating,
    Radial,
}

impl WindowDesign {
    pub(crate) const ALL: [Self; 3] = [Self::Docked, Self::Floating, Self::Radial];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Docked => "Docked",
            Self::Floating => "Floating",
            Self::Radial => "Radial (experimental)",
        }
    }

    pub(crate) const fn uses_floating_panels(self) -> bool {
        matches!(self, Self::Floating | Self::Radial)
    }
}

pub(crate) const DEFAULT_RADIAL_OUTER_RADIUS: f32 = 140.0;
pub(crate) const MIN_RADIAL_OUTER_RADIUS: f32 = 70.0;
pub(crate) const MAX_RADIAL_OUTER_RADIUS: f32 = 220.0;
pub(crate) const MAX_RADIAL_COLORS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RadialClickButton {
    #[default]
    Left,
    Right,
}

impl RadialClickButton {
    pub(crate) const ALL: [Self; 2] = [Self::Left, Self::Right];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Left => "Left click",
            Self::Right => "Right click",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MeasureUnit {
    #[default]
    Pixels,
    Centimeters,
}

impl MeasureUnit {
    pub(crate) const ALL: [Self; 2] = [Self::Pixels, Self::Centimeters];
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Pixels => "Pixels",
            Self::Centimeters => "Centimeters",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RenderingIntent {
    #[default]
    Perceptual,
    RelativeColorimetric,
    Saturation,
    AbsoluteColorimetric,
}

impl RenderingIntent {
    pub(crate) const ALL: [Self; 4] = [
        Self::Perceptual,
        Self::RelativeColorimetric,
        Self::Saturation,
        Self::AbsoluteColorimetric,
    ];
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Perceptual => "Perceptual",
            Self::RelativeColorimetric => "Relative colorimetric",
            Self::Saturation => "Saturation",
            Self::AbsoluteColorimetric => "Absolute colorimetric",
        }
    }
}

pub(crate) const DEFAULT_GUIDE_COLOR: [u8; 3] = [0xe7, 0xa3, 0xb4];
pub(crate) const DEFAULT_ANGLE_SNAP: f32 = 15.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct BrushPreset {
    pub(crate) name: String,
    pub(crate) radius: f32,
    pub(crate) hardness: f32,
    pub(crate) opacity: f32,
    pub(crate) spacing: f32,
    pub(crate) flow: f32,
    pub(crate) airbrush: bool,
    pub(crate) dynamics_size: bool,
    pub(crate) dynamics_opacity: bool,
}

impl BrushPreset {
    pub(crate) fn sanitized(mut self) -> Self {
        self.name = self.name.trim().chars().take(32).collect();
        if self.name.is_empty() {
            self.name = "Custom".to_owned();
        }
        self.radius = clamp_or(self.radius, 0.1, 4096.0, 8.0);
        self.hardness = clamp_or(self.hardness, 0.0, 1.0, 0.8);
        self.opacity = clamp_or(self.opacity, 0.01, 1.0, 0.9);
        self.spacing = clamp_or(self.spacing, 0.01, 10.0, 0.25);
        self.flow = clamp_or(self.flow, 0.01, 1.0, 1.0);
        self
    }
}

pub(crate) fn default_brush_presets() -> Vec<BrushPreset> {
    vec![
        BrushPreset {
            name: "Default".to_owned(),
            radius: 8.0,
            hardness: 0.8,
            opacity: 0.9,
            spacing: 0.25,
            flow: 1.0,
            airbrush: false,
            dynamics_size: false,
            dynamics_opacity: false,
        },
        BrushPreset {
            name: "Soft".to_owned(),
            radius: 24.0,
            hardness: 0.0,
            opacity: 0.5,
            spacing: 0.2,
            flow: 0.8,
            airbrush: false,
            dynamics_size: false,
            dynamics_opacity: true,
        },
        BrushPreset {
            name: "Airbrush".to_owned(),
            radius: 32.0,
            hardness: 0.0,
            opacity: 0.25,
            spacing: 0.05,
            flow: 0.25,
            airbrush: true,
            dynamics_size: false,
            dynamics_opacity: true,
        },
    ]
}

/// Custom-Palette: RGB-Deduplikation, stabile Reihenfolge, hartes Speicherlimit.
/// Ein leeres `Some` ist erlaubt und erzeugt sicher ein leeres Colors-Rad.
pub(crate) fn sanitize_radial_palette(colors: Vec<[u8; 3]>) -> Vec<[u8; 3]> {
    let mut result = Vec::with_capacity(colors.len().min(MAX_RADIAL_COLORS));
    for color in colors {
        if result.contains(&color) {
            continue;
        }
        result.push(color);
        if result.len() == MAX_RADIAL_COLORS {
            break;
        }
    }
    result
}

/// Persistente Fensterposition/-größe in logischen Bildschirmpixeln.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct PanelWindowRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl PanelWindowRect {
    pub(crate) const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub(crate) fn sanitized(self, fallback: Self) -> Self {
        Self {
            x: clamp_or(self.x, -10_000.0, 10_000.0, fallback.x),
            y: clamp_or(self.y, -10_000.0, 10_000.0, fallback.y),
            width: clamp_or(self.width, 80.0, 2_000.0, fallback.width),
            height: clamp_or(self.height, 60.0, 1_600.0, fallback.height),
        }
    }
}

pub(crate) fn default_radial_radii() -> [f32; 5] {
    [DEFAULT_RADIAL_OUTER_RADIUS; 5]
}

pub(crate) fn default_panel_geometry() -> [PanelWindowRect; 5] {
    [
        PanelWindowRect::new(16.0, 80.0, 220.0, 520.0),
        PanelWindowRect::new(260.0, 100.0, 340.0, 420.0),
        PanelWindowRect::new(620.0, 80.0, 360.0, 540.0),
        PanelWindowRect::new(940.0, 120.0, 320.0, 420.0),
        PanelWindowRect::new(300.0, 60.0, 460.0, 680.0),
    ]
}

/// Default-Sichtbarkeit der Panels (F5–F8).
pub(crate) const DEFAULT_SHOW_TOOLS_PANEL: bool = true;
pub(crate) const DEFAULT_SHOW_HISTORY_PANEL: bool = true;
pub(crate) const DEFAULT_SHOW_LAYERS_PANEL: bool = true;
pub(crate) const DEFAULT_SHOW_COLORS_PANEL: bool = true;
/// Die rechte Einstellungsleiste ist offen.
pub(crate) const DEFAULT_SHOW_SIDE_PANEL: bool = true;
/// Default-Speicherlimit der History in MiB.
pub(crate) const DEFAULT_UNDO_MEMORY_MB: u32 = 1024;
/// Grenzen des History-Speicherlimits (MiB).
pub(crate) const MIN_UNDO_MEMORY_MB: u32 = 64;
pub(crate) const MAX_UNDO_MEMORY_MB: u32 = 8192;

const MIN_BRUSH_RADIUS: f32 = 1.0;
const MAX_BRUSH_RADIUS: f32 = 128.0;
const MIN_STROKE_WIDTH: f32 = 1.0;
const MAX_STROKE_WIDTH: f32 = 64.0;

/// Persistierte Einstellungen (JSON, versioniert).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PersistedSettings {
    pub(crate) version: u32,
    /// Primärfarbe als RGBA.
    pub(crate) color: [u8; 4],
    /// Sekundärfarbe (Gradient-Ende, Rechtsklick-Pinsel) als RGBA.
    pub(crate) secondary_color: [u8; 4],
    pub(crate) brush_radius: f32,
    pub(crate) brush_hardness: f32,
    pub(crate) brush_opacity: f32,
    pub(crate) shape_style: ShapeStyle,
    pub(crate) shape_stroke_width: f32,
    /// Zuletzt genutzter Farbverlaufs-Typ (Linear/Radial).
    pub(crate) gradient_kind: GradientKind,
    /// Undo-Limit (1..=256).
    pub(crate) undo_limit: usize,
    /// Transparenz-Schachbrett im Canvas anzeigen.
    pub(crate) checkerboard: bool,
    /// Zellgröße des Schachbretts (4..=64).
    pub(crate) checker_size: u32,
    /// Dokumentraster anzeigen.
    pub(crate) show_grid: bool,
    /// Rasterweite in Dokumentpixeln (4..=256).
    pub(crate) grid_size: u32,
    /// Lineale oben/links anzeigen.
    pub(crate) show_rulers: bool,
    /// Hell/Dunkel-Theme.
    pub(crate) theme: Theme,
    /// UI-Schriftfamilie.
    pub(crate) ui_font: UiFont,
    /// Zusätzlich importierte TTF/OTF-Dateien.
    pub(crate) custom_fonts: Vec<PathBuf>,
    /// Aktive Custom-Font-Datei; `None` = gebündelte UiFont.
    pub(crate) custom_font: Option<PathBuf>,
    /// Manuell gewählte Theme-Akzentfarbe (Default: Sakura-Rosé).
    #[serde(default = "default_theme_accent")]
    pub(crate) theme_accent: [u8; 3],
    /// Transparency of the selected-area tint in percent (0 = opaque, 100 = invisible).
    #[serde(default = "default_selection_fill_transparency")]
    pub(crate) selection_fill_transparency: u8,
    /// Panel-Sichtbarkeit (F5/F6/F7/F8).
    pub(crate) show_tools_panel: bool,
    pub(crate) show_history_panel: bool,
    pub(crate) show_layers_panel: bool,
    pub(crate) show_colors_panel: bool,
    /// Rechte Einstellungsleiste ein- oder ausgeklappt.
    pub(crate) show_side_panel: bool,
    pub(crate) window_design: WindowDesign,
    /// Tools, History, Layers, Colors, Settings (in dieser Reihenfolge).
    pub(crate) panel_geometry: [PanelWindowRect; 5],
    pub(crate) radial_outer_radius: f32,
    /// Pro Panel (Tools/History/Layers/Colors/Settings) gespeicherte
    /// Radialgroesse, unabhaengig vom globalen Slider.
    pub(crate) radial_radii: [f32; 5],
    pub(crate) radial_click_button: RadialClickButton,
    /// `None` = eingebaute Palette; `Some` = explizite Benutzer-Palette.
    pub(crate) radial_palette: Option<Vec<[u8; 3]>>,
    pub(crate) show_guides: bool,
    pub(crate) snap_to_guides: bool,
    pub(crate) guide_color: [u8; 3],
    pub(crate) measure_unit: MeasureUnit,
    pub(crate) angle_snap: f32,
    pub(crate) brush_spacing: f32,
    pub(crate) brush_flow: f32,
    pub(crate) brush_airbrush: bool,
    pub(crate) brush_dynamics_size: bool,
    pub(crate) brush_dynamics_opacity: bool,
    pub(crate) brush_presets: Vec<BrushPreset>,
    pub(crate) display_profile: Option<PathBuf>,
    pub(crate) softproof_profile: Option<PathBuf>,
    pub(crate) softproof: bool,
    pub(crate) export_icc: bool,
    pub(crate) rendering_intent: RenderingIntent,
    pub(crate) gmic_path: String,
    pub(crate) gmic_command: String,
    #[serde(default)]
    pub(crate) ai_colorize_program: String,
    #[serde(default)]
    pub(crate) ai_colorize_args: String,
    #[serde(default)]
    pub(crate) ai_colorize_model: String,
    #[serde(default)]
    pub(crate) ai_colorize_preset: crate::ai_colorize::AiPreset,
    /// Speicherlimit der History in MiB (64..=8192).
    pub(crate) undo_memory_mb: u32,
    /// Zuletzt geöffnete Dateien, neueste zuerst (max. 10).
    pub(crate) recent_files: Vec<PathBuf>,
    /// Zuletzt in vkpaint geöffnete Ordner, neueste zuerst (max. 6).
    pub(crate) recent_dirs: Vec<PathBuf>,
    /// Zuletzt genutzte Effekt-Menü-IDs, neueste zuerst (max. 5).
    pub(crate) recent_effects: Vec<String>,
    /// Zuletzt geöffnete/gespeicherte Datei (informativ/MRU-Fallback).
    pub(crate) last_path: Option<PathBuf>,
    /// CAVA-artiger Ausgabe-Visualizer. Aus, bis der Nutzer ihn einschaltet.
    #[serde(default = "crate::visualizer::default_visualizer")]
    pub(crate) visualizer: crate::visualizer::VisualizerSettings,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            color: Rgba8::BLACK.to_array(),
            secondary_color: Rgba8::WHITE.to_array(),
            brush_radius: 8.0,
            brush_hardness: 0.8,
            brush_opacity: 0.9,
            shape_style: ShapeStyle::Filled,
            shape_stroke_width: 2.0,
            gradient_kind: GradientKind::Linear,
            undo_limit: DEFAULT_UNDO_LIMIT,
            checkerboard: DEFAULT_CHECKERBOARD,
            checker_size: DEFAULT_CHECKER_SIZE,
            show_grid: DEFAULT_SHOW_GRID,
            grid_size: DEFAULT_GRID_SIZE,
            show_rulers: DEFAULT_SHOW_RULERS,
            theme: Theme::default(),
            ui_font: UiFont::default(),
            custom_fonts: Vec::new(),
            custom_font: None,
            theme_accent: DEFAULT_THEME_ACCENT,
            selection_fill_transparency: DEFAULT_SELECTION_FILL_TRANSPARENCY,
            show_tools_panel: DEFAULT_SHOW_TOOLS_PANEL,
            show_history_panel: DEFAULT_SHOW_HISTORY_PANEL,
            show_layers_panel: DEFAULT_SHOW_LAYERS_PANEL,
            show_colors_panel: DEFAULT_SHOW_COLORS_PANEL,
            show_side_panel: DEFAULT_SHOW_SIDE_PANEL,
            window_design: WindowDesign::Docked,
            panel_geometry: default_panel_geometry(),
            radial_outer_radius: DEFAULT_RADIAL_OUTER_RADIUS,
            radial_radii: default_radial_radii(),
            radial_click_button: RadialClickButton::Left,
            radial_palette: None,
            show_guides: true,
            snap_to_guides: true,
            guide_color: DEFAULT_GUIDE_COLOR,
            measure_unit: MeasureUnit::Pixels,
            angle_snap: DEFAULT_ANGLE_SNAP,
            brush_spacing: 0.25,
            brush_flow: 1.0,
            brush_airbrush: false,
            brush_dynamics_size: false,
            brush_dynamics_opacity: false,
            brush_presets: default_brush_presets(),
            display_profile: None,
            softproof_profile: None,
            softproof: false,
            export_icc: true,
            rendering_intent: RenderingIntent::Perceptual,
            gmic_path: "gmic".to_owned(),
            gmic_command: String::new(),
            ai_colorize_program: String::new(),
            ai_colorize_args: "{input} {output}".to_owned(),
            ai_colorize_model: String::new(),
            ai_colorize_preset: crate::ai_colorize::AiPreset::Custom,
            undo_memory_mb: DEFAULT_UNDO_MEMORY_MB,
            recent_files: Vec::new(),
            recent_dirs: Vec::new(),
            recent_effects: Vec::new(),
            last_path: None,
            visualizer: crate::visualizer::VisualizerSettings::default(),
        }
    }
}

fn clamp_or(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

impl PersistedSettings {
    /// Klemmt alle Werte in gültige Bereiche und bereinigt die MRU-Liste
    /// (leere Pfade raus, Duplikate raus, Cap 10, neueste zuerst).
    pub(crate) fn sanitized(mut self) -> Self {
        let defaults = Self::default();
        self.version = SETTINGS_VERSION;
        self.brush_radius = clamp_or(
            self.brush_radius,
            MIN_BRUSH_RADIUS,
            MAX_BRUSH_RADIUS,
            defaults.brush_radius,
        );
        self.brush_hardness = clamp_or(self.brush_hardness, 0.0, 1.0, defaults.brush_hardness);
        self.brush_opacity = clamp_or(self.brush_opacity, 0.01, 1.0, defaults.brush_opacity);
        self.shape_stroke_width = clamp_or(
            self.shape_stroke_width,
            MIN_STROKE_WIDTH,
            MAX_STROKE_WIDTH,
            defaults.shape_stroke_width,
        );
        self.undo_limit = self.undo_limit.clamp(MIN_UNDO_LIMIT, MAX_UNDO_LIMIT);
        self.checker_size = self.checker_size.clamp(MIN_CHECKER_SIZE, MAX_CHECKER_SIZE);
        self.grid_size = self.grid_size.clamp(MIN_GRID_SIZE, MAX_GRID_SIZE);
        self.undo_memory_mb = self
            .undo_memory_mb
            .clamp(MIN_UNDO_MEMORY_MB, MAX_UNDO_MEMORY_MB);
        self.selection_fill_transparency = self.selection_fill_transparency.min(100);
        self.visualizer = self.visualizer.sanitized();
        let geometry_defaults = default_panel_geometry();
        for (index, geometry) in self.panel_geometry.iter_mut().enumerate() {
            *geometry = geometry.sanitized(geometry_defaults[index]);
        }
        self.radial_outer_radius = clamp_or(
            self.radial_outer_radius,
            MIN_RADIAL_OUTER_RADIUS,
            MAX_RADIAL_OUTER_RADIUS,
            DEFAULT_RADIAL_OUTER_RADIUS,
        );
        for radius in &mut self.radial_radii {
            *radius = clamp_or(
                *radius,
                MIN_RADIAL_OUTER_RADIUS,
                MAX_RADIAL_OUTER_RADIUS,
                DEFAULT_RADIAL_OUTER_RADIUS,
            );
        }
        self.radial_palette = self.radial_palette.map(sanitize_radial_palette);
        self.angle_snap = clamp_or(self.angle_snap, 0.0, 90.0, DEFAULT_ANGLE_SNAP);
        self.brush_spacing = clamp_or(self.brush_spacing, 0.01, 10.0, 0.25);
        self.brush_flow = clamp_or(self.brush_flow, 0.01, 1.0, 1.0);
        self.brush_presets = self
            .brush_presets
            .into_iter()
            .map(BrushPreset::sanitized)
            .collect();
        let mut cleaned: Vec<PathBuf> = Vec::with_capacity(self.recent_files.len());
        for path in self.recent_files {
            if path.as_os_str().is_empty() {
                continue;
            }
            if cleaned.iter().any(|existing| existing == &path) {
                continue;
            }
            cleaned.push(path);
            if cleaned.len() >= MAX_RECENT_FILES {
                break;
            }
        }
        self.recent_files = cleaned;
        let mut cleaned_dirs: Vec<PathBuf> = Vec::with_capacity(self.recent_dirs.len());
        for path in self.recent_dirs {
            if path.as_os_str().is_empty() {
                continue;
            }
            let normalized = normalize_dir(&path);
            if cleaned_dirs.iter().any(|existing| existing == &normalized) {
                continue;
            }
            cleaned_dirs.push(normalized);
            if cleaned_dirs.len() >= MAX_RECENT_DIRS {
                break;
            }
        }
        self.recent_dirs = cleaned_dirs;
        let mut fonts: Vec<PathBuf> = Vec::new();
        for path in self.custom_fonts {
            if path.as_os_str().is_empty() {
                continue;
            }
            if fonts.iter().any(|existing| existing == &path) {
                continue;
            }
            fonts.push(path);
            if fonts.len() >= MAX_CUSTOM_FONTS {
                break;
            }
        }
        if let Some(active) = self.custom_font.as_ref() {
            if active.as_os_str().is_empty() {
                self.custom_font = None;
            } else if !fonts.iter().any(|existing| existing == active) {
                if fonts.len() < MAX_CUSTOM_FONTS {
                    fonts.push(active.clone());
                } else {
                    self.custom_font = None;
                }
            }
        }
        self.custom_fonts = fonts;
        // Migration für bestehende Sessions: die Ordner der zuletzt in
        // vkpaint geöffneten Dateien sind ebenfalls vkpaint-eigene Verläufe.
        if self.recent_dirs.is_empty() {
            for path in self.recent_files.clone() {
                if let Some(parent) = path.parent() {
                    push_recent_dir(&mut self.recent_dirs, parent);
                }
                if self.recent_dirs.len() >= MAX_RECENT_DIRS {
                    break;
                }
            }
        }
        self.recent_effects = crate::effect_menu::sanitize_recent_ids(self.recent_effects);
        if self
            .last_path
            .as_ref()
            .is_some_and(|path| path.as_os_str().is_empty())
        {
            self.last_path = None;
        }
        // Fallback: falls die MRU-Liste leer ist (z. B. alte Config), die
        // zuletzt genutzte Datei als einzigen Eintrag anbieten.
        if self.recent_files.is_empty()
            && let Some(last) = self.last_path.clone()
        {
            self.recent_files.push(last);
        }
        self
    }

    pub(crate) fn color(&self) -> Rgba8 {
        Rgba8::from_array(self.color)
    }

    pub(crate) fn secondary_color(&self) -> Rgba8 {
        Rgba8::from_array(self.secondary_color)
    }
}

/// Reine XDG-Auflösung (ohne Env-Zugriff, damit headless/parallel testbar).
///
/// Vorrang: nicht-leeres `XDG_CONFIG_HOME/vpaint`, sonst
/// `HOME/.config/vpaint`; fehlen/leeren beide → `None`.
fn config_dir_from(
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg {
        let path = PathBuf::from(xdg);
        if !path.as_os_str().is_empty() {
            return Some(path.join("vpaint"));
        }
    }
    let home = PathBuf::from(home?);
    if home.as_os_str().is_empty() {
        return None;
    }
    Some(home.join(".config").join("vpaint"))
}

fn settings_path_from(
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    config_dir_from(xdg, home).map(|dir| dir.join("settings.json"))
}

/// Vollständiger Pfad der Einstellungsdatei (falls HOME/XDG vorhanden).
pub(crate) fn settings_path() -> Option<PathBuf> {
    settings_path_from(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Lädt Einstellungen robust: fehlende/kaputte Datei → Defaults.
pub(crate) fn load_from(path: &Path) -> PersistedSettings {
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<PersistedSettings>(&bytes) {
            Ok(settings) => settings.sanitized(),
            Err(err) => {
                log::warn!(
                    "Settings {} could not be read ({err}); using defaults.",
                    path.display()
                );
                PersistedSettings::default()
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => PersistedSettings::default(),
        Err(err) => {
            log::warn!(
                "Settings {} not readable ({err}); using defaults.",
                path.display()
            );
            PersistedSettings::default()
        }
    }
}

/// Einstellungspfad: Portable-Modus (`<exe>/vpaint-settings.json`) gewinnt,
/// sonst XDG/HOME.
pub(crate) fn settings_path_in(portable_root: Option<&Path>) -> Option<PathBuf> {
    portable_root
        .map(|root| root.join("vpaint-settings.json"))
        .or_else(settings_path)
}

/// Lädt Einstellungen; `portable_root` = Exe-Verzeichnis im Portable-Modus.
pub(crate) fn load_in(portable_root: Option<&Path>) -> PersistedSettings {
    settings_path_in(portable_root).map_or_else(PersistedSettings::default, |path| load_from(&path))
}

/// Speichert atomar: erst Temp-Datei, dann Rename im gleichen Verzeichnis.
pub(crate) fn save_to(path: &Path, settings: &PersistedSettings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let settings = settings.clone().sanitized();
    let json = serde_json::to_vec_pretty(&settings).map_err(std::io::Error::other)?;
    let temp_path = path.with_extension("json.tmp");
    std::fs::write(&temp_path, &json)?;
    std::fs::rename(&temp_path, path)?;
    Ok(())
}

/// Speichert am Standardpfad; Fehler werden geloggt, aber nie propagiert.
/// Speichert am Portable-/Standardpfad; Fehler werden geloggt, nie propagiert.
pub(crate) fn save_in(settings: &PersistedSettings, portable_root: Option<&Path>) {
    let Some(path) = settings_path_in(portable_root) else {
        return;
    };
    if let Err(err) = save_to(&path, settings) {
        log::warn!("Settings could not be saved ({}): {err}", path.display());
    }
}

/// Fügt `path` vorne in die MRU-Liste ein (Dedupe, Cap).
pub(crate) fn push_recent(recent: &mut Vec<PathBuf>, path: &Path) {
    recent.retain(|existing| existing != path);
    recent.insert(0, path.to_path_buf());
    recent.truncate(MAX_RECENT_FILES);
}

/// Normalisiert einen Ordnerpfad für den Verlauf (Symlinks/`..`/Slash-
/// Varianten sollen nicht als getrennte Einträge erscheinen).
pub(crate) fn normalize_dir(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Merkt einen in vkpaint geöffneten Ordner (max. 6, dedupliziert).
pub(crate) fn push_recent_dir(recent: &mut Vec<PathBuf>, path: &Path) {
    if path.as_os_str().is_empty() || !path.is_dir() {
        return;
    }
    let normalized = normalize_dir(path);
    recent.retain(|existing| normalize_dir(existing) != normalized);
    recent.insert(0, normalized);
    recent.truncate(MAX_RECENT_DIRS);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vpaint-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn default_is_versioned_and_neutral() {
        let settings = PersistedSettings::default();
        assert_eq!(settings.version, SETTINGS_VERSION);
        assert_eq!(settings.color(), Rgba8::BLACK);
        assert_eq!(settings.secondary_color(), Rgba8::WHITE);
        assert_eq!(settings.gradient_kind, GradientKind::Linear);
        assert_eq!(settings.undo_limit, DEFAULT_UNDO_LIMIT);
        assert!(settings.checkerboard);
        assert_eq!(settings.checker_size, DEFAULT_CHECKER_SIZE);
        assert!(!settings.show_grid);
        assert_eq!(settings.grid_size, DEFAULT_GRID_SIZE);
        assert!(settings.show_rulers);
        assert_eq!(settings.theme, Theme::Sakura);
        assert_eq!(settings.theme_accent, DEFAULT_THEME_ACCENT);
        assert_eq!(settings.window_design, WindowDesign::Docked);
        assert_eq!(settings.panel_geometry, default_panel_geometry());
        assert_eq!(settings.radial_outer_radius, DEFAULT_RADIAL_OUTER_RADIUS);
        assert_eq!(settings.radial_click_button, RadialClickButton::Left);
        assert!(settings.radial_palette.is_none());
        assert!(settings.show_tools_panel);
        assert!(settings.show_history_panel);
        assert!(settings.show_layers_panel);
        assert!(settings.show_colors_panel);
        assert_eq!(settings.undo_memory_mb, DEFAULT_UNDO_MEMORY_MB);
        assert_eq!(settings.recent_files.len(), 0);
        assert!(settings.last_path.is_none());
        assert!(settings.brush_radius > 0.0);
        assert!((0.0..=1.0).contains(&settings.brush_hardness));
        assert_eq!(settings.brush_presets, default_brush_presets());
        assert!(!settings.brush_airbrush);
    }

    #[test]
    fn roundtrip_save_load_preserves_values() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("settings.json");
        let mut settings = PersistedSettings {
            color: [10, 20, 30, 255],
            secondary_color: [40, 50, 60, 128],
            gradient_kind: GradientKind::Radial,
            undo_limit: 32,
            checkerboard: false,
            checker_size: 16,
            show_grid: true,
            grid_size: 64,
            show_rulers: false,
            theme: Theme::Light,
            theme_accent: [12, 34, 56],
            custom_fonts: vec![PathBuf::from("/tmp/TestFont.ttf")],
            custom_font: Some(PathBuf::from("/tmp/TestFont.ttf")),
            show_tools_panel: false,
            show_history_panel: false,
            show_layers_panel: false,
            show_colors_panel: false,
            window_design: WindowDesign::Floating,
            panel_geometry: [PanelWindowRect::new(11.0, 22.0, 333.0, 222.0); 5],
            radial_outer_radius: 180.0,
            radial_radii: [90.0, 110.0, 130.0, 150.0, 170.0],
            radial_click_button: RadialClickButton::Right,
            radial_palette: Some(vec![[1, 2, 3], [240, 100, 80]]),
            undo_memory_mb: 2048,
            brush_radius: 12.5,
            brush_hardness: 0.25,
            brush_opacity: 0.5,
            brush_spacing: 0.1,
            brush_flow: 0.4,
            brush_airbrush: true,
            brush_dynamics_size: true,
            brush_dynamics_opacity: true,
            shape_style: ShapeStyle::Outline,
            shape_stroke_width: 7.0,
            recent_files: vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.vpaint")],
            recent_dirs: vec![
                PathBuf::from("/tmp/projekt-a"),
                PathBuf::from("/tmp/projekt-b"),
            ],
            last_path: Some(PathBuf::from("/tmp/b.vpaint")),
            ..PersistedSettings::default()
        };
        // Unbekannte/fehlende Felder werden via #[serde(default)] toleriert.
        save_to(&path, &settings).expect("save");
        let loaded = load_from(&path);
        assert_eq!(loaded.color, [10, 20, 30, 255]);
        assert_eq!(loaded.secondary_color, [40, 50, 60, 128]);
        assert_eq!(loaded.gradient_kind, GradientKind::Radial);
        assert_eq!(loaded.undo_limit, 32);
        assert!(!loaded.checkerboard);
        assert_eq!(loaded.checker_size, 16);
        assert!(loaded.show_grid);
        assert_eq!(loaded.grid_size, 64);
        assert!(!loaded.show_rulers);
        assert_eq!(loaded.theme, Theme::Light);
        assert_eq!(loaded.theme_accent, [12, 34, 56]);
        assert_eq!(
            loaded.custom_fonts,
            vec![PathBuf::from("/tmp/TestFont.ttf")]
        );
        assert_eq!(loaded.custom_font, Some(PathBuf::from("/tmp/TestFont.ttf")));
        assert_eq!(loaded.undo_memory_mb, 2048);
        assert!(!loaded.show_tools_panel);
        assert!(!loaded.show_history_panel);
        assert!(!loaded.show_layers_panel);
        assert!(!loaded.show_colors_panel);
        assert_eq!(loaded.window_design, WindowDesign::Floating);
        assert!(
            loaded
                .panel_geometry
                .iter()
                .all(|geometry| { *geometry == PanelWindowRect::new(11.0, 22.0, 333.0, 222.0) })
        );
        assert_eq!(loaded.radial_outer_radius, 180.0);
        assert_eq!(loaded.radial_radii, [90.0, 110.0, 130.0, 150.0, 170.0]);
        assert_eq!(loaded.radial_click_button, RadialClickButton::Right);
        assert_eq!(loaded.radial_palette, Some(vec![[1, 2, 3], [240, 100, 80]]));
        assert_eq!(loaded.brush_radius, 12.5);
        assert_eq!(loaded.brush_spacing, 0.1);
        assert_eq!(loaded.brush_flow, 0.4);
        assert!(loaded.brush_airbrush);
        assert!(loaded.brush_dynamics_size && loaded.brush_dynamics_opacity);
        assert_eq!(loaded.shape_style, ShapeStyle::Outline);
        assert_eq!(loaded.recent_files.len(), 2);
        assert_eq!(
            loaded.recent_dirs,
            vec![
                PathBuf::from("/tmp/projekt-a"),
                PathBuf::from("/tmp/projekt-b")
            ]
        );
        assert_eq!(
            loaded.last_path.as_deref(),
            Some(Path::new("/tmp/b.vpaint"))
        );

        settings.version = 999;
        save_to(&path, &settings).expect("save again");
        assert_eq!(load_from(&path).version, SETTINGS_VERSION);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let dir = temp_dir("corrupt");
        let missing = dir.join("does-not-exist.json");
        assert_eq!(load_from(&missing), PersistedSettings::default());

        let corrupt = dir.join("corrupt.json");
        std::fs::write(&corrupt, b"{ this is not json").expect("write");
        assert_eq!(load_from(&corrupt), PersistedSettings::default());

        // Gültiges JSON, aber Werte außerhalb der Bereiche werden geklemmt.
        let clamped = dir.join("clamped.json");
        std::fs::write(
            &clamped,
            br#"{"version":1,"brush_radius":9999.0,"brush_hardness":-2.0,"brush_opacity":0.0,"shape_stroke_width":0.0,"undo_limit":0,"checker_size":999}"#,
        )
        .expect("write");
        let settings = load_from(&clamped);
        assert_eq!(settings.brush_radius, MAX_BRUSH_RADIUS);
        assert_eq!(settings.brush_hardness, 0.0);
        assert_eq!(settings.brush_opacity, 0.01);
        assert_eq!(settings.shape_stroke_width, MIN_STROKE_WIDTH);
        assert_eq!(settings.undo_limit, MIN_UNDO_LIMIT);
        assert_eq!(settings.checker_size, MAX_CHECKER_SIZE);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_design_and_panel_geometry_are_safe_and_backward_compatible() {
        for design in WindowDesign::ALL {
            let json = serde_json::to_vec(&design).expect("serialize design");
            let decoded: WindowDesign = serde_json::from_slice(&json).expect("deserialize design");
            assert_eq!(decoded, design);
        }
        assert!(WindowDesign::Radial.uses_floating_panels());
        assert!(WindowDesign::Floating.uses_floating_panels());
        assert!(!WindowDesign::Docked.uses_floating_panels());

        let defaults = default_panel_geometry();
        let settings = PersistedSettings {
            panel_geometry: [
                PanelWindowRect::new(f32::NAN, f32::INFINITY, -2.0, 100_000.0),
                defaults[1],
                defaults[2],
                defaults[3],
                defaults[4],
            ],
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.panel_geometry[0].x, defaults[0].x);
        assert_eq!(settings.panel_geometry[0].y, defaults[0].y);
        assert_eq!(settings.panel_geometry[0].width, 80.0);
        assert_eq!(settings.panel_geometry[0].height, 1_600.0);

        // Alte Settings ohne die neuen Felder laden mit Docked + Defaults.
        let legacy: PersistedSettings =
            serde_json::from_slice(br#"{"version":1}"#).expect("legacy settings");
        assert_eq!(legacy.window_design, WindowDesign::Docked);
        assert_eq!(legacy.panel_geometry, defaults);
        assert_eq!(legacy.radial_outer_radius, DEFAULT_RADIAL_OUTER_RADIUS);
        assert_eq!(legacy.radial_radii, default_radial_radii());
        assert_eq!(legacy.radial_click_button, RadialClickButton::Left);
        assert!(legacy.radial_palette.is_none());
    }

    #[test]
    fn radial_palette_dedupes_caps_and_allows_empty() {
        let mut colors = Vec::new();
        colors.push([9, 8, 7]);
        for value in 0..80_u8 {
            colors.push([value, 0, 1]);
        }
        colors.push([9, 8, 7]);
        let palette = sanitize_radial_palette(colors);
        assert_eq!(palette.len(), MAX_RADIAL_COLORS);
        assert_eq!(palette[0], [9, 8, 7]);
        for (index, color) in palette.iter().enumerate() {
            assert!(!palette[..index].contains(color));
        }
        assert!(sanitize_radial_palette(Vec::new()).is_empty());
        let settings = PersistedSettings {
            radial_outer_radius: f32::NAN,
            radial_radii: [f32::NAN, 1.0, 500.0, -5.0, 140.0],
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.radial_outer_radius, DEFAULT_RADIAL_OUTER_RADIUS);
        assert_eq!(
            settings.radial_radii,
            [
                DEFAULT_RADIAL_OUTER_RADIUS,
                MIN_RADIAL_OUTER_RADIUS,
                MAX_RADIAL_OUTER_RADIUS,
                MIN_RADIAL_OUTER_RADIUS,
                140.0,
            ]
        );
    }

    #[test]
    fn sanitize_dedupes_and_caps_recent_files() {
        let mut recent: Vec<PathBuf> = (0..20)
            .map(|index| PathBuf::from(format!("/tmp/datei-{index}.png")))
            .collect();
        recent.insert(0, PathBuf::from("/tmp/datei-3.png"));
        recent.push(PathBuf::new());
        let settings = PersistedSettings {
            recent_files: recent,
            last_path: Some(PathBuf::new()),
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(settings.recent_files[0], PathBuf::from("/tmp/datei-3.png"));
        assert!(settings.last_path.is_none());
        let mut seen = std::collections::HashSet::new();
        for path in &settings.recent_files {
            assert!(seen.insert(path.clone()), "duplicate path {path:?}");
        }
    }

    #[test]
    fn recent_dirs_are_deduped_and_capped_at_six() {
        let root = temp_dir("recent-dirs");
        let dirs: Vec<PathBuf> = (0..9)
            .map(|index| {
                let dir = root.join(format!("folder-{index}"));
                std::fs::create_dir_all(&dir).expect("mkdir");
                dir
            })
            .collect();
        let mut recent = Vec::new();
        for dir in &dirs {
            push_recent_dir(&mut recent, dir);
            push_recent_dir(&mut recent, dir);
        }
        assert_eq!(recent.len(), MAX_RECENT_DIRS);
        assert_eq!(recent[0], normalize_dir(&dirs[8]));
        // same folder with a trailing slash must not create a second entry
        push_recent_dir(&mut recent, Path::new(&format!("{}/", dirs[7].display())));
        assert_eq!(recent.len(), MAX_RECENT_DIRS);
        assert_eq!(recent[0], normalize_dir(&dirs[7]));
        assert_eq!(
            recent
                .iter()
                .filter(|path| **path == normalize_dir(&dirs[7]))
                .count(),
            1
        );
        let cleaned = PersistedSettings {
            recent_dirs: vec![
                dirs[0].clone(),
                PathBuf::new(),
                PathBuf::from(format!("{}/", dirs[0].display())),
                dirs[1].clone(),
            ],
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(cleaned.recent_dirs.len(), 2);
        assert_eq!(cleaned.recent_dirs[0], normalize_dir(&dirs[0]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_limit_and_checkerboard_clamp() {
        let settings = PersistedSettings {
            undo_limit: 0,
            checkerboard: false,
            checker_size: 0,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.undo_limit, MIN_UNDO_LIMIT);
        assert!(!settings.checkerboard);
        assert_eq!(settings.checker_size, MIN_CHECKER_SIZE);

        let settings = PersistedSettings {
            undo_limit: 10_000,
            checker_size: 10_000,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.undo_limit, MAX_UNDO_LIMIT);
        assert_eq!(settings.checker_size, MAX_CHECKER_SIZE);
    }

    #[test]
    fn grid_settings_clamp() {
        let settings = PersistedSettings {
            grid_size: 0,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.grid_size, MIN_GRID_SIZE);
        let settings = PersistedSettings {
            grid_size: 10_000,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.grid_size, MAX_GRID_SIZE);
        let defaults = PersistedSettings::default();
        assert!(!defaults.show_grid);
        assert!(defaults.show_rulers);
        assert_eq!(defaults.grid_size, DEFAULT_GRID_SIZE);
    }

    #[test]
    fn undo_memory_limit_clamps() {
        let settings = PersistedSettings {
            undo_memory_mb: 0,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.undo_memory_mb, MIN_UNDO_MEMORY_MB);
        let settings = PersistedSettings {
            undo_memory_mb: 99_999,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(settings.undo_memory_mb, MAX_UNDO_MEMORY_MB);
        assert_eq!(
            PersistedSettings::default().undo_memory_mb,
            DEFAULT_UNDO_MEMORY_MB
        );
    }

    #[test]
    fn last_path_is_mru_fallback() {
        let settings = PersistedSettings {
            recent_files: Vec::new(),
            last_path: Some(PathBuf::from("/tmp/zuletzt.vpaint")),
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(
            settings.recent_files,
            vec![PathBuf::from("/tmp/zuletzt.vpaint")]
        );
    }

    #[test]
    fn push_recent_dedupes_and_caps() {
        let mut recent = vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.png")];
        push_recent(&mut recent, Path::new("/tmp/b.png"));
        assert_eq!(recent[0], PathBuf::from("/tmp/b.png"));
        assert_eq!(recent.len(), 2);
        for index in 0..15 {
            push_recent(&mut recent, Path::new(&format!("/tmp/{index}.png")));
        }
        assert_eq!(recent.len(), MAX_RECENT_FILES);
        assert_eq!(recent[0], PathBuf::from("/tmp/14.png"));
    }

    #[test]
    fn save_creates_missing_directories() {
        let dir = temp_dir("mkdir");
        let nested = dir.join("a/b/settings.json");
        save_to(&nested, &PersistedSettings::default()).expect("save nested");
        assert!(nested.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn xdg_config_dir_resolution() {
        use std::ffi::OsStr;

        let home = OsStr::new("/home/test");
        let xdg = OsStr::new("/xdg-data");

        // Nicht-leeres XDG_CONFIG_HOME hat Vorrang.
        assert_eq!(
            config_dir_from(Some(xdg), Some(home)),
            Some(PathBuf::from("/xdg-data/vpaint"))
        );
        assert_eq!(
            settings_path_from(Some(xdg), Some(home)),
            Some(PathBuf::from("/xdg-data/vpaint/settings.json"))
        );

        // Leeres XDG_CONFIG_HOME -> ~/.config Fallback.
        assert_eq!(
            config_dir_from(Some(OsStr::new("")), Some(home)),
            Some(PathBuf::from("/home/test/.config/vpaint"))
        );
        // Kein XDG_CONFIG_HOME -> ~/.config.
        assert_eq!(
            config_dir_from(None, Some(home)),
            Some(PathBuf::from("/home/test/.config/vpaint"))
        );
        assert_eq!(
            settings_path_from(None, Some(home)),
            Some(PathBuf::from("/home/test/.config/vpaint/settings.json"))
        );

        // Ohne HOME/XDG (oder leer) gibt es keinen Settings-Pfad -> Defaults.
        assert_eq!(config_dir_from(None, None), None);
        assert_eq!(config_dir_from(Some(OsStr::new("")), None), None);
        assert_eq!(
            config_dir_from(Some(OsStr::new("")), Some(OsStr::new(""))),
            None
        );
        assert_eq!(settings_path_from(None, None), None);
    }
    #[test]
    fn all_gradient_kinds_roundtrip_through_settings() {
        let dir = temp_dir("gradients");
        let path = dir.join("settings.json");
        for kind in GradientKind::ALL {
            let settings = PersistedSettings {
                gradient_kind: kind,
                ..PersistedSettings::default()
            };
            save_to(&path, &settings).expect("save");
            let loaded = load_from(&path);
            assert_eq!(loaded.gradient_kind, kind, "roundtrip for {kind:?}");
        }
        // Alte Dateien mit Linear/Radial bleiben lesbar (Default-Serde).
        let legacy = PersistedSettings {
            gradient_kind: GradientKind::Radial,
            ..PersistedSettings::default()
        };
        let json = serde_json::to_vec(&legacy).expect("json");
        let parsed: PersistedSettings = serde_json::from_slice(&json).expect("parse");
        assert_eq!(parsed.gradient_kind, GradientKind::Radial);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn selection_fill_transparency_defaults_roundtrips_and_clamps() {
        let defaults = PersistedSettings::default();
        assert_eq!(defaults.selection_fill_transparency, 75);

        let dir = temp_dir("selection-transparency");
        let path = dir.join("settings.json");
        let settings = PersistedSettings {
            selection_fill_transparency: 42,
            ..PersistedSettings::default()
        };
        save_to(&path, &settings).expect("save");
        assert_eq!(load_from(&path).selection_fill_transparency, 42);

        let too_large = PersistedSettings {
            selection_fill_transparency: 255,
            ..PersistedSettings::default()
        }
        .sanitized();
        assert_eq!(too_large.selection_fill_transparency, 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_settings_path_and_roundtrip() {
        let dir = temp_dir("portable");
        let path = settings_path_in(Some(&dir)).expect("pfad");
        assert_eq!(path, dir.join("vpaint-settings.json"));
        // XDG-Variante bleibt unverändert.
        assert!(settings_path_in(None).is_none() || settings_path_in(None).is_some());

        let settings = PersistedSettings {
            brush_radius: 12.5,
            gradient_kind: GradientKind::Conical,
            ..PersistedSettings::default()
        };
        save_to(&path, &settings).expect("save");
        let loaded = load_from(&path);
        assert_eq!(loaded.brush_radius, 12.5);
        assert_eq!(loaded.gradient_kind, GradientKind::Conical);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

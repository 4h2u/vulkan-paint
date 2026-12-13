//! Vulkan Paint — native Paint.NET-Alternative auf Rust, egui/eframe und
//! Vulkan/wgpu.
//!
//! Start: `vpaint [PFAD]` öffnet ein Bild oder `.vpaint`-Projekt. Ohne Pfad
//! startet ein leeres Dokument; Dateien können per Drag&Drop oder über das
//! Datei-Menü (Pfad-Textfeld, kein natives `rfd`) geöffnet werden.

mod acquire;
mod actions;
mod app;
mod canvas;
mod clipboard;
mod color_ui;
mod crash;
mod effects;
mod gpu;
mod instance;
mod ops;
mod panels;
mod plugins;
mod preview;
mod selection_ui;
mod settings;
mod text;
mod thumbs;

use std::path::PathBuf;
use std::process::ExitCode;

use eframe::Renderer;
use eframe::egui;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use wgpu::Backends;

const APP_NAME: &str = "Vulkan Paint";

#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    Help,
    Version,
    Open(Vec<PathBuf>),
}

fn main() -> ExitCode {
    crash::install_hook();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,vpaint=info"))
        .init();

    let initial = match parse_args(std::env::args().skip(1)) {
        Ok(Some(CliAction::Help)) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Ok(Some(CliAction::Version)) => {
            println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Some(CliAction::Open(paths))) => paths,
        Ok(None) => Vec::new(),
        Err(message) => {
            eprintln!("vpaint: {message}");
            eprintln!("Nutze `vpaint --help` für Hilfe.");
            return ExitCode::from(2);
        }
    };

    let instance_rx = match instance::acquire(&initial) {
        instance::InstanceAcquire::Secondary => {
            // Argumente wurden an die laufende Instanz übergeben.
            return ExitCode::SUCCESS;
        }
        instance::InstanceAcquire::Primary(listener) => {
            log::info!(
                "Single-Instance-Socket: {}",
                listener.socket_path().display()
            );
            let (receiver, _socket) = listener.into_parts();
            Some(receiver)
        }
        instance::InstanceAcquire::Unavailable => None,
    };

    if let Err(err) = run(initial, instance_rx) {
        eprintln!("vpaint: {err}");
        eprintln!(
            "Hinweis: Vulkan Paint fordert explizit den Vulkan-Backend von wgpu an. \
             Prüfe `vulkaninfo --summary` und installiere ggf. einen Vulkan-Treiber \
             (AMD: RADV/Mesa, NVIDIA: proprietärer Treiber)."
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(
    initial: Vec<PathBuf>,
    instance_rx: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
) -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([960.0, 600.0]);

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: Renderer::Wgpu,
        wgpu_options: vulkan_wgpu_config(),
        ..Default::default()
    };

    let creator: eframe::AppCreator<'_> = Box::new(move |cc| {
        Ok(Box::new(app::EditorApp::new(cc, initial, instance_rx)) as Box<dyn eframe::App>)
    });

    eframe::run_native(APP_NAME, native_options, creator)
}

/// wgpu-Konfiguration, die hart den Vulkan-Backend fordert.
///
/// `WgpuSetupCreateNew::default()` übernimmt normalerweise `WGPU_BACKEND`; hier
/// wird stattdessen explizit `Backends::VULKAN` gesetzt. Fehlt ein
/// Vulkan-Treiber, schlägt der Start mit einer klaren Fehlermeldung fehl statt
/// still auf OpenGL auszuweichen.
fn vulkan_wgpu_config() -> WgpuConfiguration {
    let mut setup = WgpuSetupCreateNew::default();
    setup.instance_descriptor.backends = Backends::VULKAN;
    setup.device_descriptor = std::sync::Arc::new(|adapter: &wgpu::Adapter| {
        let limits = adapter.limits();
        wgpu::DeviceDescriptor {
            label: Some("vulkan-paint device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits {
                // Dokumente dürfen bis 16384 px breit/hoch sein; eframe
                // fordert sonst nur 8192 an.
                max_texture_dimension_2d: limits.max_texture_dimension_2d.min(16384),
                ..wgpu::Limits::default()
            },
            memory_hints: wgpu::MemoryHints::Performance,
        }
    });
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

fn parse_args<I>(args: I) -> Result<Option<CliAction>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut open: Vec<PathBuf> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Some(CliAction::Help)),
            "-V" | "--version" => return Ok(Some(CliAction::Version)),
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("Unbekannte Option `{flag}`"));
            }
            path => open.push(PathBuf::from(path)),
        }
    }
    Ok((!open.is_empty()).then_some(CliAction::Open(open)))
}

fn print_help() {
    println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Aufruf: vpaint [OPTIONEN] [PFAD …]");
    println!();
    println!("  PFAD …                Bild (.png/.jpg/.jpeg/.webp/.bmp/.gif)");
    println!("                        oder Projekt (.vpaint) öffnen");
    println!("  -h, --help            Diese Hilfe anzeigen");
    println!("  -V, --version         Version anzeigen");
    println!();
    println!("Im Editor: Datei-Menü, Drag&Drop, B/E/M/F/I, Ctrl+Z/Ctrl+Shift+Z,");
    println!("Ctrl+S, Entf; Mausrad = Pan, Ctrl+Mausrad = Zoom.");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_single_path() {
        assert_eq!(
            parse_args(args(&["bild.png"])).unwrap(),
            Some(CliAction::Open(vec![PathBuf::from("bild.png")]))
        );
        // Mehrere Pfade werden als Tabs geöffnet.
        assert_eq!(
            parse_args(args(&["a.png", "b.png"])).unwrap(),
            Some(CliAction::Open(vec![
                PathBuf::from("a.png"),
                PathBuf::from("b.png")
            ]))
        );
        assert_eq!(parse_args(args(&[])).unwrap(), None);
    }

    #[test]
    fn help_and_version_win() {
        assert_eq!(
            parse_args(args(&["--help"])).unwrap(),
            Some(CliAction::Help)
        );
        assert_eq!(
            parse_args(args(&["bild.png", "-V"])).unwrap(),
            Some(CliAction::Version)
        );
    }

    #[test]
    fn rejects_unknown_option_only() {
        assert!(parse_args(args(&["--wat"])).is_err());
        assert!(parse_args(args(&["a.png", "b.png"])).is_ok());
    }
}

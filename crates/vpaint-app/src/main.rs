//! Vulkan Paint — native Paint.NET-Alternative auf Rust, egui/eframe und
//! Vulkan/wgpu.
//!
//! Start: `vpaint [PFAD]` öffnet ein Bild oder `.vpaint`-Projekt. Ohne Pfad
//! startet ein leeres Dokument; Dateien können per Drag&Drop oder über das
//! Datei-Menü geöffnet werden. „Öffnen“ ist ein Bildwähler mit Kacheln,
//! Vorschau und Autovervollständigung (kein natives `rfd`).

mod acquire;
mod ai_colorize;
mod actions;
mod app;
mod canvas;
mod clipboard;
mod color_ui;
mod crash;
mod effect_menu;
mod effects;
mod glitch_ui;
mod gpu;
mod instance;
mod lineart_ui;
mod ops;
mod panels;
mod picker;
mod plugins;
mod portable;
mod radial;
mod preview;
mod scribble_ui;
mod selection_fill;
mod selection_ui;
mod settings;
mod text;
mod theme;
mod tool_icon;
mod thumbnail;
mod thumbs;
mod visualizer;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use eframe::Renderer;
use eframe::egui;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use wgpu::Backends;

const APP_NAME: &str = "Vulkan Paint";
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/vpaint.png");

fn window_icon() -> Option<Arc<egui::IconData>> {
    let image = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }))
}

#[derive(Debug, PartialEq, Eq)]
struct Cli {
    action: Option<CliAction>,
    portable: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    Help,
    Version,
    Open(Vec<PathBuf>),
    Thumbnail {
        input: PathBuf,
        output: PathBuf,
        size: u32,
    },
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,vpaint=info"))
        .init();

    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("vpaint: {message}");
            eprintln!("Use `vpaint --help` for help.");
            return ExitCode::from(2);
        }
    };
    let portable = portable::current(cli.portable);
    crash::install_hook_in(portable.as_ref().map(|paths| paths.crashes.clone()));

    let initial: Vec<PathBuf> = match cli.action {
        Some(CliAction::Help) => {
            print_help();
            return ExitCode::SUCCESS;
        }
        Some(CliAction::Version) => {
            println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(CliAction::Open(paths)) => paths,
        Some(CliAction::Thumbnail {
            input,
            output,
            size,
        }) => {
            // Thumbnailer-Modus: kein GUI, kein Single-Instance-Socket.
            return match thumbnail::render_thumbnail(&input, &output, size) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => {
                    eprintln!("vpaint: {message}");
                    ExitCode::FAILURE
                }
            };
        }
        None => Vec::new(),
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

    if let Err(err) = run(initial, instance_rx, portable) {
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
    portable: Option<portable::PortablePaths>,
) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_decorations(false)
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([960.0, 600.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let mut native_options = eframe::NativeOptions {
        viewport,
        renderer: Renderer::Wgpu,
        wgpu_options: vulkan_wgpu_config(),
        ..Default::default()
    };
    // winit 0.30 has no file drag & drop on Wayland. Under KDE we run through
    // XWayland instead, where XDND delivers dropped files to the app.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some()
        && (std::env::var_os("XAUTHORITY").is_some()
            || std::path::Path::new(&std::env::var("HOME").unwrap_or_default())
                .join(".Xauthority")
                .exists())
    {
        use winit::platform::x11::EventLoopBuilderExtX11 as _;
        native_options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }

    let creator: eframe::AppCreator<'_> = Box::new(move |cc| {
        Ok(
            Box::new(app::EditorApp::new(cc, initial, instance_rx, portable))
                as Box<dyn eframe::App>,
        )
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

fn parse_args<I>(args: I) -> Result<Cli, String>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    let mut open: Vec<PathBuf> = Vec::new();
    let mut portable = false;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "-h" | "--help" => {
                return Ok(Cli {
                    action: Some(CliAction::Help),
                    portable,
                });
            }
            "-V" | "--version" => {
                return Ok(Cli {
                    action: Some(CliAction::Version),
                    portable,
                });
            }
            "--portable" => portable = true,
            "--thumbnail" => {
                if index + 3 >= args.len() {
                    return Err(
                        "--thumbnail expects: <input> <output.png> <size 16..=1024>"
                            .to_owned(),
                    );
                }
                let input = PathBuf::from(&args[index + 1]);
                let output = PathBuf::from(&args[index + 2]);
                let size = args[index + 3].parse::<u32>().map_err(|_| {
                    "--thumbnail: size must be an integer between 16 and 1024.".to_owned()
                })?;
                if !(thumbnail::MIN_THUMBNAIL_SIZE..=thumbnail::MAX_THUMBNAIL_SIZE).contains(&size)
                {
                    return Err(format!(
                        "--thumbnail: size must be between {} and {}.",
                        thumbnail::MIN_THUMBNAIL_SIZE,
                        thumbnail::MAX_THUMBNAIL_SIZE
                    ));
                }
                if index + 4 != args.len() {
                    return Err(
                        "--thumbnail cannot be combined with other arguments."
                            .to_owned(),
                    );
                }
                return Ok(Cli {
                    action: Some(CliAction::Thumbnail {
                        input,
                        output,
                        size,
                    }),
                    portable,
                });
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("Unbekannte Option `{flag}`"));
            }
            path => open.push(PathBuf::from(path)),
        }
        index += 1;
    }
    Ok(Cli {
        action: (!open.is_empty()).then_some(CliAction::Open(open)),
        portable,
    })
}

fn print_help() {
    println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Aufruf: vpaint [OPTIONEN] [PFAD …]");
    println!();
    println!("  PATH …                image (.png/.jpg/.jpeg/.webp/.bmp/.gif)");
    println!("                        or project (.vpaint) to open");
    println!("  -h, --help            show this help");
    println!("  -V, --version         show version");
    println!("  --portable            settings/plugins/crashes next to the binary");
    println!("  --thumbnail <in> <out.png> <size>");
    println!("                        render preview (max. side length 16..=1024, PNG)");
    println!();
    println!("In the editor: File menu, drag & drop, B/E/M/F/I, Ctrl+Z/Ctrl+Shift+Z,");
    println!("Ctrl+S, Del; mouse wheel = pan, Ctrl+mouse wheel = zoom.");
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
            parse_args(args(&["bild.png"])).unwrap().action,
            Some(CliAction::Open(vec![PathBuf::from("bild.png")]))
        );
        // Mehrere Pfade werden als Tabs geöffnet.
        assert_eq!(
            parse_args(args(&["a.png", "b.png"])).unwrap().action,
            Some(CliAction::Open(vec![
                PathBuf::from("a.png"),
                PathBuf::from("b.png")
            ]))
        );
        assert_eq!(parse_args(args(&[])).unwrap().action, None);
        assert!(!parse_args(args(&[])).unwrap().portable);
    }

    #[test]
    fn help_and_version_win() {
        assert_eq!(
            parse_args(args(&["--help"])).unwrap().action,
            Some(CliAction::Help)
        );
        assert_eq!(
            parse_args(args(&["bild.png", "-V"])).unwrap().action,
            Some(CliAction::Version)
        );
    }

    #[test]
    fn portable_flag_combines_with_paths_and_help() {
        let cli = parse_args(args(&["--portable", "bild.png"])).unwrap();
        assert!(cli.portable);
        assert_eq!(
            cli.action,
            Some(CliAction::Open(vec![PathBuf::from("bild.png")]))
        );
        assert!(parse_args(args(&["--portable"])).unwrap().portable);
        assert!(
            parse_args(args(&["--portable", "--help"]))
                .unwrap()
                .portable
        );
        assert!(!parse_args(args(&["bild.png"])).unwrap().portable);
    }

    #[test]
    fn parses_thumbnail_mode_and_errors() {
        let parsed = parse_args(args(&["--thumbnail", "in.png", "out.png", "256"]))
            .expect("parse")
            .action;
        match parsed {
            Some(CliAction::Thumbnail {
                input,
                output,
                size,
            }) => {
                assert_eq!(input, PathBuf::from("in.png"));
                assert_eq!(output, PathBuf::from("out.png"));
                assert_eq!(size, 256);
            }
            other => panic!("expected Thumbnail, got {other:?}"),
        }
        assert!(parse_args(args(&["--thumbnail", "in.png", "out.png"])).is_err());
        assert!(parse_args(args(&["--thumbnail", "in.png", "out.png", "abc"])).is_err());
        assert!(parse_args(args(&["--thumbnail", "in.png", "out.png", "4096"])).is_err());
        assert!(parse_args(args(&["--thumbnail", "in.png", "out.png", "64", "extra"])).is_err());
    }

    #[test]
    fn rejects_unknown_option_only() {
        assert!(parse_args(args(&["--wat"])).is_err());
        assert!(parse_args(args(&["a.png", "b.png"])).is_ok());
    }
}

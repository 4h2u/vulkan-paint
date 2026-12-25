//! Vulkan Paint — a native Paint.NET alternative on Rust, egui/eframe and
//! Vulkan/wgpu.
//!
//! Start: `vpaint [PATH]` opens an image or a `.vpaint` project. Without a path
//! an empty document starts; files can be opened by drag and drop or the
//! File menu. “Open” is an image picker with tiles,
//! preview and completion (no native `rfd`).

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
mod image_zoom;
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
    no_detach: bool,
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

    let no_detach = cli.no_detach;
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
            // Thumbnailer mode: no GUI, no single-instance socket.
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

    // A GUI launch from a terminal must not keep the shell blocked. Detach by
    // re-executing ourselves in a new session with no inherited stdio. Desktop
    // launchers (no TTY) and --no-detach/VPAINT_NO_DETACH stay foreground.
    #[cfg(unix)]
    if let Some(code) = detach_if_terminal(no_detach) {
        return code;
    }

    let instance_rx = match instance::acquire(&initial) {
        instance::InstanceAcquire::Secondary => {
            // Arguments were handed to the running instance.
            return ExitCode::SUCCESS;
        }
        instance::InstanceAcquire::Primary(listener) => {
            log::info!(
                "Single-instance socket: {}",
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
            "Note: Vulkan Paint explicitly requests wgpu's Vulkan backend. \
             Check `vulkaninfo --summary` and install a Vulkan driver if needed \
             (AMD: RADV/Mesa, NVIDIA: proprietary driver)."
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Returns Some(success) when this process spawned a detached GUI child and
/// should exit. Errors fall back to running in the foreground so a broken
/// detach cannot prevent the editor from starting.
#[cfg(unix)]
fn detach_if_terminal(no_detach: bool) -> Option<ExitCode> {
    use std::io::IsTerminal;
    if no_detach
        || std::env::var_os("VPAINT_NO_DETACH").is_some()
        || std::env::var_os("VPAINT_DETACHED").is_some()
    {
        return None;
    }
    if !(std::io::stdin().is_terminal()
        || std::io::stdout().is_terminal()
        || std::io::stderr().is_terminal())
    {
        return None;
    }
    match spawn_detached() {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(err) => {
            eprintln!("vpaint: could not detach from the terminal: {err}");
            eprintln!("vpaint: continuing in the foreground; use --no-detach to silence this.");
            None
        }
    }
}

#[cfg(unix)]
fn spawn_detached() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe()?;
    let mut command = Command::new(exe);
    command
        .args(std::env::args_os().skip(1))
        .env("VPAINT_DETACHED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe and this closure runs in the child
    // after fork and before exec; it only calls libc::setsid and reads errno.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    drop(child);
    Ok(())
}

#[cfg(target_os = "linux")]
fn x11_authority_file_available() -> bool {
    x11_authority_path_exists(
        std::env::var_os("XAUTHORITY").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

#[cfg(target_os = "linux")]
fn x11_authority_path_exists(
    xauthority: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> bool {
    if let Some(path) = xauthority {
        let path = std::path::Path::new(path);
        if !path.as_os_str().is_empty() && path.is_file() {
            return true;
        }
    }
    home.is_some_and(|home| {
        let path = std::path::Path::new(home);
        !path.as_os_str().is_empty() && path.join(".Xauthority").is_file()
    })
}

/// KDE service menus can inherit an old XAUTHORITY path after XWayland
/// recreated its auth file. Recover the current path from the systemd user
/// session so we can keep using X11 consistently (matching the normal launch
/// scale and retaining XDND drag & drop). If recovery fails, Wayland remains
/// available and is selected by the backend check below.
#[cfg(target_os = "linux")]
fn recover_session_x11_authority() {
    if std::env::var_os("DISPLAY").is_none_or(|value| value.is_empty())
        || x11_authority_file_available()
    {
        return;
    }
    let Ok(output) = std::process::Command::new("systemctl")
        .args(["--user", "show-environment"])
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    if let Some(path) = text.lines().find_map(|line| {
        let value = line.strip_prefix("XAUTHORITY=")?;
        let path = std::path::PathBuf::from(value);
        path.is_file().then_some(path)
    }) {
        // SAFETY: called once on the main thread before any worker threads and
        // before winit starts reading the environment.
        unsafe { std::env::set_var("XAUTHORITY", path) };
    }
}

fn run(
    initial: Vec<PathBuf>,
    instance_rx: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
    portable: Option<portable::PortablePaths>,
) -> eframe::Result {
    #[cfg(target_os = "linux")]
    recover_session_x11_authority();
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
    // XWayland instead, where XDND delivers dropped files to the app. Only
    // force X11 when an actual authority file exists: KDE launchers can inherit
    // a stale XAUTHORITY path after the X socket was recreated; forcing a dead
    // X11 connection would hide a perfectly usable Wayland session.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
        && x11_authority_file_available()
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

/// wgpu configuration that hard-requires the Vulkan backend.
///
/// `WgpuSetupCreateNew::default()` normally honors `WGPU_BACKEND`; here
/// `Backends::VULKAN` is set explicitly instead. If a Vulkan driver is
/// missing, startup fails with a clear error instead of silently
/// falling back to OpenGL.
fn vulkan_wgpu_config() -> WgpuConfiguration {
    let mut setup = WgpuSetupCreateNew::default();
    setup.instance_descriptor.backends = Backends::VULKAN;
    setup.device_descriptor = std::sync::Arc::new(|adapter: &wgpu::Adapter| {
        let limits = adapter.limits();
        wgpu::DeviceDescriptor {
            label: Some("vulkan-paint device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits {
                // Documents may be up to 16384 px wide/tall; otherwise eframe
                // only requests 8192.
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

/// Convert a local path or a file:// URI (KDE `%U`, desktop metadata) into a
/// filesystem path. Other arguments stay untouched.
fn argument_path(argument: &str) -> PathBuf {
    if argument.starts_with("file://") {
        if let Some(path) = clipboard::local_path_from_text(argument) {
            return path;
        }
    }
    PathBuf::from(argument)
}

fn parse_args<I>(args: I) -> Result<Cli, String>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    let mut open: Vec<PathBuf> = Vec::new();
    let mut portable = false;
    let mut no_detach = false;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "-h" | "--help" => {
                return Ok(Cli {
                    action: Some(CliAction::Help),
                    portable,
                    no_detach,
                });
            }
            "-V" | "--version" => {
                return Ok(Cli {
                    action: Some(CliAction::Version),
                    portable,
                    no_detach,
                });
            }
            "--portable" => portable = true,
            "--no-detach" => no_detach = true,
            "--thumbnail" => {
                if index + 3 >= args.len() {
                    return Err(
                        "--thumbnail expects: <input> <output.png> <size 16..=1024>"
                            .to_owned(),
                    );
                }
                let input = argument_path(&args[index + 1]);
                let output = argument_path(&args[index + 2]);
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
                    no_detach,
                });
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("Unknown option `{flag}`"));
            }
            path => open.push(argument_path(path)),
        }
        index += 1;
    }
    Ok(Cli {
        action: (!open.is_empty()).then_some(CliAction::Open(open)),
        portable,
        no_detach,
    })
}

fn print_help() {
    println!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Usage: vpaint [OPTIONS] [PATH …]");
    println!();
    println!("  PATH …                image (.png/.jpg/.jpeg/.webp/.bmp/.gif)");
    println!("                        or project (.vpaint) to open");
    println!("  -h, --help            show this help");
    println!("  -V, --version         show version");
    println!("  --portable            settings/plugins/crashes next to the binary");
    println!("  --no-detach           stay attached to the terminal (default: detach from a TTY)");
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
            parse_args(args(&["image.png"])).unwrap().action,
            Some(CliAction::Open(vec![PathBuf::from("image.png")]))
        );
        // Multiple paths are opened as tabs.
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
            parse_args(args(&["image.png", "-V"])).unwrap().action,
            Some(CliAction::Version)
        );
    }

    #[test]
    fn no_detach_flag_is_parsed_and_combines_with_paths() {
        let cli = parse_args(args(&["--no-detach", "image.png"])).unwrap();
        assert!(cli.no_detach);
        assert_eq!(
            cli.action,
            Some(CliAction::Open(vec![PathBuf::from("image.png")]))
        );
        assert!(!parse_args(args(&["image.png"])).unwrap().no_detach);
    }

    #[test]
    fn portable_flag_combines_with_paths_and_help() {
        let cli = parse_args(args(&["--portable", "image.png"])).unwrap();
        assert!(cli.portable);
        assert_eq!(
            cli.action,
            Some(CliAction::Open(vec![PathBuf::from("image.png")]))
        );
        assert!(parse_args(args(&["--portable"])).unwrap().portable);
        assert!(
            parse_args(args(&["--portable", "--help"]))
                .unwrap()
                .portable
        );
        assert!(!parse_args(args(&["image.png"])).unwrap().portable);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn x11_is_only_forced_when_authority_file_exists() {
        use std::ffi::OsStr;
        assert!(!x11_authority_path_exists(None, None));
        let dir = std::env::temp_dir().join(format!("vpaint-xauth-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join("xauth");
        std::fs::write(&file, b"test").expect("temp xauth");
        assert!(x11_authority_path_exists(Some(file.as_os_str()), None));
        assert!(x11_authority_path_exists(
            Some(OsStr::new("/nonexistent/vpaint-xauth")),
            Some(dir.as_os_str())
        ) == false);
        std::fs::write(dir.join(".Xauthority"), b"test").expect("home xauth");
        assert!(x11_authority_path_exists(
            Some(OsStr::new("/nonexistent/vpaint-xauth")),
            Some(dir.as_os_str())
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_url_arguments_are_converted_to_local_paths() {
        let cli = parse_args(args(&["file:///tmp/a%20picture.png"])).unwrap();
        assert_eq!(
            cli.action,
            Some(CliAction::Open(vec![PathBuf::from("/tmp/a picture.png")]))
        );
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

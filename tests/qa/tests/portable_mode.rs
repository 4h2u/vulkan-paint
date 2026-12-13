//! QA for the portable mode (`task-314/315`): `--portable`/`VPAINT_PORTABLE`,
//! settings/plugins/crashes next to the executable, XDG paths untouched,
//! combination with file paths/help/thumbnail and fallbacks.
//!
//! The real path resolution lives bin-only in `vpaint-app::{portable,settings,
//! plugins,crash}`; this suite mirrors the documented contract, runs the real
//! binary for the CLI surface (help/usage/thumbnail, GUI-less) and the app's
//! portable unit tests.

mod common;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use vpaint_core::{Document, Rgba8, Surface};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn binary() -> PathBuf {
    if let Some(path) = std::env::var_os("VPAINT_BIN") {
        return PathBuf::from(path);
    }
    let candidate = workspace_root().join("target").join("debug").join("vpaint");
    if candidate.is_file() {
        return candidate;
    }
    let status = Command::new("cargo")
        .args(["build", "-p", "vpaint-app"])
        .current_dir(workspace_root())
        .status()
        .expect("cargo build -p vpaint-app");
    assert!(status.success(), "vpaint binary must build");
    candidate
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vpaint-qa-portable-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

// ---------------------------------------------------------------------------
// Mirrors
// ---------------------------------------------------------------------------

fn portable_paths(exe: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let root = match exe.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    (
        root.join("vpaint-settings.json"),
        root.join("plugins"),
        root.join("crashes"),
        root,
    )
}

fn env_enabled(value: Option<&OsStr>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let text = value.to_string_lossy();
    let text = text.trim();
    !text.is_empty() && text != "0" && !text.eq_ignore_ascii_case("false")
}

fn enabled(cli_flag: bool, env: Option<&OsStr>) -> bool {
    cli_flag || env_enabled(env)
}

fn config_dir_from(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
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

fn settings_path_in(
    portable_root: Option<&Path>,
    xdg: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    portable_root
        .map(|root| root.join("vpaint-settings.json"))
        .or_else(|| config_dir_from(xdg, home).map(|dir| dir.join("settings.json")))
}

fn plugin_dir_in(portable_root: Option<&Path>) -> PathBuf {
    portable_root
        .map(|root| root.join("plugins"))
        .unwrap_or_else(|| {
            let data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    std::env::var_os("HOME")
                        .map(|home| PathBuf::from(home).join(".local").join("share"))
                        .unwrap_or_default()
                });
            data.join("vpaint").join("plugins")
        })
}

fn crash_state_dir_in(portable_root: Option<&Path>) -> PathBuf {
    portable_root
        .map(|root| root.join("crashes"))
        .unwrap_or_else(|| {
            std::env::var_os("XDG_STATE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    std::env::var_os("HOME")
                        .map(|home| PathBuf::from(home).join(".local").join("state"))
                        .unwrap_or_else(std::env::temp_dir)
                })
                .join("vpaint")
        })
}

fn run(args: &[&str], env: Option<(&str, &str)>) -> Output {
    let mut command = Command::new(binary());
    command.args(args);
    if let Some((key, value)) = env {
        command.env(key, value);
    }
    command.output().expect("run vpaint")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn portable_paths_and_env_activation() {
    let (settings, plugins, crashes, root) = portable_paths(Path::new("/opt/vpaint/vpaint"));
    assert_eq!(root, PathBuf::from("/opt/vpaint"));
    assert_eq!(settings, PathBuf::from("/opt/vpaint/vpaint-settings.json"));
    assert_eq!(plugins, PathBuf::from("/opt/vpaint/plugins"));
    assert_eq!(crashes, PathBuf::from("/opt/vpaint/crashes"));
    // Relative exe name without parent -> current directory.
    let (_, _, _, fallback_root) = portable_paths(Path::new("vpaint"));
    assert_eq!(fallback_root, PathBuf::from("."));
    // Env activation: truthy values only; CLI flag always wins.
    assert!(env_enabled(Some(OsStr::new("1"))));
    assert!(env_enabled(Some(OsStr::new("true"))));
    assert!(env_enabled(Some(OsStr::new("yes"))));
    assert!(env_enabled(Some(OsStr::new(" TRUE "))));
    assert!(!env_enabled(None));
    assert!(!env_enabled(Some(OsStr::new(""))));
    assert!(!env_enabled(Some(OsStr::new("0"))));
    assert!(!env_enabled(Some(OsStr::new("false"))));
    assert!(!env_enabled(Some(OsStr::new("  "))));
    assert!(enabled(true, Some(OsStr::new("0"))));
    assert!(enabled(false, Some(OsStr::new("1"))));
    assert!(!enabled(false, None));
}

#[test]
fn portable_paths_leave_xdg_and_home_untouched() {
    let root = Path::new("/opt/vpaint");
    let xdg = OsStr::new("/run/user/1000/config");
    let home = OsStr::new("/home/user");
    // Portable overrides the XDG/HOME settings path.
    assert_eq!(
        settings_path_in(Some(root), Some(xdg), Some(home)),
        Some(PathBuf::from("/opt/vpaint/vpaint-settings.json"))
    );
    // Without portable, the standard XDG/HOME paths are used unchanged.
    assert_eq!(
        settings_path_in(None, Some(xdg), Some(home)),
        Some(PathBuf::from("/run/user/1000/config/vpaint/settings.json"))
    );
    assert_eq!(
        settings_path_in(None, None, Some(home)),
        Some(PathBuf::from("/home/user/.config/vpaint/settings.json"))
    );
    assert_eq!(settings_path_in(None, None, None), None);
    // Plugins/crashes next to the exe, not in the XDG data/state dirs.
    assert_eq!(
        plugin_dir_in(Some(root)),
        PathBuf::from("/opt/vpaint/plugins")
    );
    assert_eq!(
        crash_state_dir_in(Some(root)),
        PathBuf::from("/opt/vpaint/crashes")
    );
    for path in [
        plugin_dir_in(Some(root)),
        crash_state_dir_in(Some(root)),
        settings_path_in(Some(root), Some(xdg), Some(home)).unwrap(),
    ] {
        assert!(path.starts_with(root));
        assert!(!path.starts_with("/run/user/1000"));
        assert!(!path.starts_with("/home/user"));
    }
}

#[test]
fn cli_portable_help_thumbnail_and_fallbacks() {
    // Help documents --portable and combines with help/version.
    let plain_help = run(&["--help"], None);
    assert!(plain_help.status.success());
    assert!(String::from_utf8_lossy(&plain_help.stdout).contains("--portable"));
    for args in [
        vec!["--portable", "--help"],
        vec!["--help", "--portable"],
        vec!["--portable", "-V"],
    ] {
        let output = run(&args, None);
        assert!(output.status.success(), "args {args:?}");
        assert_eq!(output.status.code(), Some(0));
    }
    // Env activation is accepted both truthy and "0"; help never creates files.
    let exe_dir = binary().parent().unwrap().to_path_buf();
    let settings_file = exe_dir.join("vpaint-settings.json");
    let before = settings_file.exists();
    for value in ["1", "true", "0", "false", ""] {
        let output = run(&["--help"], Some(("VPAINT_PORTABLE", value)));
        assert!(
            output.status.success(),
            "VPAINT_PORTABLE={value}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(
        settings_file.exists(),
        before,
        "--help must not create portable settings"
    );
    // GUI-less thumbnail in portable mode still renders the PNG (exit 0).
    let dir = temp_dir("thumbnail");
    let input = dir.join("in.png");
    let mut doc = Document::new(8, 4);
    doc.active_layer_mut().surface = Surface::new(8, 4, Rgba8::opaque(10, 20, 30));
    vpaint_io::save_image(&doc, &input).expect("save fixture");
    let output_png = dir.join("out.png");
    let result = Command::new(binary())
        .args(["--portable", "--thumbnail"])
        .arg(&input)
        .arg(&output_png)
        .arg("16")
        .env("VPAINT_PORTABLE", "1")
        .output()
        .expect("portable thumbnail");
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output_png.is_file());
    let loaded = vpaint_io::load_image(&output_png).expect("load thumbnail");
    assert_eq!((loaded.width(), loaded.height()), (16, 8));
    // Usage errors keep exit code 2 in portable mode.
    let error = run(&["--portable", "--definitely-unknown"], None);
    assert_eq!(error.status.code(), Some(2));
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn app_portable_unit_tests_pass() {
    let root = workspace_root();
    let output = Command::new("cargo")
        .args([
            "test",
            "-p",
            "vpaint-app",
            "--target-dir",
            "target",
            "portable",
        ])
        .current_dir(&root)
        .output()
        .expect("cargo test -p vpaint-app portable");
    assert!(
        output.status.success(),
        "app portable tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("test result: ok"), "{stdout}");
    assert!(
        !stdout.contains("0 passed"),
        "expected portable tests:\n{stdout}"
    );
}

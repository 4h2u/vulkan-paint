//! Packaging contract tests for the Linux desktop integration
//! (`packaging/`, `assets/`, `scripts/install-local.sh`,
//! `scripts/uninstall-local.sh`, README).
//!
//! Validates the desktop entry (keys + `desktop-file-validate`), the MIME XML and
//! SVG well-formedness (`xmllint`), shell syntax (`bash -n`), CLI contract
//! (`--help` exit 0, unknown argument exit 2) and a full install/uninstall cycle
//! in a temporary `PREFIX` (binary copy + symlink, foreign files preserved,
//! idempotent uninstall). External validators are skipped with a reason when not
//! installed.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::TempDir;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn repo_file(relative: &str) -> PathBuf {
    repo_root().join(relative)
}

fn read_repo_file(relative: &str) -> String {
    let path = repo_file(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("missing {relative}: {error}"))
}

fn tool_available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn run_script(script: &Path, args: &[&str], envs: &[(&str, &Path)]) -> Output {
    let mut command = Command::new("bash");
    command.arg(script).args(args).current_dir(repo_root());
    for (key, value) in envs {
        command.env(key, value);
    }
    command
        .output()
        .unwrap_or_else(|error| panic!("cannot run {script:?}: {error}"))
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Parse simple `Key=Value` lines from a desktop entry.
fn desktop_keys(contents: &str) -> std::collections::HashMap<&str, &str> {
    contents
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
        .collect()
}

// ---------------------------------------------------------------------------
// Static packaging files
// ---------------------------------------------------------------------------

#[test]
fn desktop_entry_declares_the_expected_integration() {
    let path = repo_file("packaging/vpaint.desktop");
    let contents = read_repo_file("packaging/vpaint.desktop");
    assert!(contents.contains("[Desktop Entry]"), "group header missing");
    let keys = desktop_keys(&contents);
    assert_eq!(keys.get("Type"), Some(&"Application"));
    assert_eq!(keys.get("Name"), Some(&"Vulkan Paint"));
    assert_eq!(
        keys.get("Exec"),
        Some(&"vpaint %F"),
        "Exec must launch vpaint with a file"
    );
    assert_eq!(keys.get("TryExec"), Some(&"vpaint"));
    assert_eq!(keys.get("Icon"), Some(&"vpaint"));
    assert_eq!(keys.get("Terminal"), Some(&"false"));
    let categories = keys.get("Categories").expect("Categories");
    assert!(
        categories.contains("Graphics"),
        "Graphics category required"
    );
    let mime = keys.get("MimeType").expect("MimeType");
    for expected in ["application/x-vpaint", "image/png", "image/jpeg"] {
        assert!(
            mime.contains(expected),
            "MimeType missing {expected}: {mime}"
        );
    }
    // Icons/SVG installed under this name; the entry may not reference another.
    assert!(repo_file("assets/vpaint.svg").is_file());

    // Official validator (skip with a reason when not installed).
    if tool_available("desktop-file-validate") {
        let output = Command::new("desktop-file-validate")
            .arg(&path)
            .output()
            .expect("run desktop-file-validate");
        assert!(
            output.status.success(),
            "desktop-file-validate failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    } else {
        eprintln!("[packaging] skipping desktop-file-validate: tool not installed");
    }
}

#[test]
fn kde_service_menu_opens_images_and_projects_with_vpaint() {
    let path = repo_file("packaging/vpaint-context.desktop");
    assert!(path.is_file());
    let contents = read_repo_file("packaging/vpaint-context.desktop");
    let keys = desktop_keys(&contents);
    assert_eq!(keys.get("Type"), Some(&"Service"));
    assert_eq!(
        keys.get("X-KDE-ServiceTypes"),
        Some(&"KonqPopupMenu/Plugin")
    );
    assert_eq!(keys.get("X-KDE-Priority"), Some(&"TopLevel"));
    assert_eq!(keys.get("Actions"), Some(&"EditWithVpaint;"));
    assert_eq!(keys.get("Exec"), Some(&"vpaint %F"));
    assert_eq!(keys.get("Icon"), Some(&"vpaint"));
    let mime = keys.get("MimeType").expect("MimeType");
    for expected in [
        "application/x-vpaint",
        "image/png",
        "image/jpeg",
        "image/webp",
    ] {
        assert!(mime.contains(expected), "context menu missing {expected}");
    }
    assert!(contents.contains("[Desktop Action EditWithVpaint]"));
    assert!(contents.contains("Name[de]=Mit Vulkan Paint bearbeiten"));
    // KDE service menus intentionally use keys outside the Application subset
    // accepted by desktop-file-validate; the install cycle below tests them.
}

#[test]
fn mime_and_svg_files_are_well_formed_xml() {
    let mime = repo_file("packaging/vpaint-mime.xml");
    let svg = repo_file("assets/vpaint.svg");
    let mime_text = read_repo_file("packaging/vpaint-mime.xml");
    assert!(mime_text.contains("<mime-type type=\"application/x-vpaint\">"));
    assert!(mime_text.contains("<glob pattern=\"*.vpaint\""));
    assert!(mime_text.contains("case-sensitive=\"false\""));
    assert!(mime_text.contains("sub-class-of"));

    let svg_text = read_repo_file("assets/vpaint.svg");
    assert!(svg_text.contains("<svg"), "SVG root missing");
    assert!(
        svg_text.contains("viewBox="),
        "viewBox required for scalable icon"
    );
    assert!(
        !svg_text.contains("xlink:href=\"http"),
        "no external image refs"
    );
    assert!(svg_text.contains("<title>Vulkan Paint</title>"));

    if tool_available("xmllint") {
        for file in [&mime, &svg] {
            let output = Command::new("xmllint")
                .arg("--noout")
                .arg(file)
                .output()
                .expect("run xmllint");
            assert!(
                output.status.success(),
                "xmllint failed for {file:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    } else {
        eprintln!("[packaging] skipping xmllint: tool not installed");
    }
}

#[test]
fn scripts_are_syntactically_valid_shell_scripts() {
    for script in [
        "scripts/install-local.sh",
        "scripts/uninstall-local.sh",
        "update.sh",
    ] {
        let path = repo_file(script);
        assert!(path.is_file(), "{script} missing");
        assert!(is_executable(&path), "{script} must be executable");
        let output = Command::new("bash")
            .arg("-n")
            .arg(&path)
            .output()
            .expect("run bash -n");
        assert!(
            output.status.success(),
            "bash -n failed for {script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// ---------------------------------------------------------------------------
// CLI contract
// ---------------------------------------------------------------------------

#[test]
fn installer_help_and_unknown_arguments_use_the_documented_exit_codes() {
    let install = repo_file("scripts/install-local.sh");
    let uninstall = repo_file("scripts/uninstall-local.sh");

    let help = run_script(&install, &["--help"], &[]);
    assert!(help.status.success(), "--help must exit 0");
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("Usage:"), "usage header missing");
    assert!(text.contains("--uninstall") && text.contains("PREFIX"));

    let unknown = run_script(&install, &["--definitely-unknown"], &[]);
    assert_eq!(
        unknown.status.code(),
        Some(2),
        "unknown argument must exit 2"
    );
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("unknown argument"));

    let uninstall_help = run_script(&uninstall, &["--help"], &[]);
    assert!(uninstall_help.status.success());
    assert!(String::from_utf8_lossy(&uninstall_help.stdout).contains("Usage:"));

    let uninstall_unknown = run_script(&uninstall, &["--bogus"], &[]);
    assert_eq!(uninstall_unknown.status.code(), Some(2));
}

#[test]
fn updater_help_and_unknown_arguments_do_not_fetch_or_build() {
    let updater = repo_file("update.sh");
    assert!(updater.is_file(), "update.sh missing");
    assert!(is_executable(&updater), "update.sh must be executable");
    let help = run_script(&updater, &["--help"], &[]);
    assert!(help.status.success(), "--help must exit 0");
    let text = String::from_utf8_lossy(&help.stdout);
    for expected in [
        "Usage:",
        "--check",
        "--no-pull",
        "--rollback",
        "--force",
        "git",
        "release",
    ] {
        assert!(text.contains(expected), "updater help missing {expected}");
    }
    let unknown = run_script(&updater, &["--definitely-unknown"], &[]);
    assert_eq!(
        unknown.status.code(),
        Some(2),
        "unknown updater argument must exit 2"
    );
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("unknown argument"));
}

// ---------------------------------------------------------------------------
// Install / uninstall in a temporary PREFIX
// ---------------------------------------------------------------------------

#[test]
fn install_and_uninstall_in_a_temporary_prefix_preserves_foreign_files() {
    // The installer needs a release binary; otherwise it would run a full release
    // build. Skip with a reason instead of doing that inside the QA suite.
    if !is_executable(&repo_file("target/release/vpaint")) {
        eprintln!(
            "[packaging] skipping install cycle: target/release/vpaint missing \
             (run `cargo build --release -p vpaint-app` first)"
        );
        return;
    }

    let dir = TempDir::new("packaging-install");
    let prefix = dir.path().join("prefix");
    let home = dir.path().join("home");
    fs::create_dir_all(&home).expect("home");
    // Pre-create foreign content inside the target directories.
    let applications = prefix.join("share/applications");
    let icons = prefix.join("share/icons/hicolor/scalable/apps");
    let lib = prefix.join("lib/vpaint");
    fs::create_dir_all(&applications).expect("applications");
    fs::create_dir_all(&icons).expect("icons");
    fs::create_dir_all(&lib).expect("lib");
    fs::write(applications.join("foreign.desktop"), b"foreign desktop").expect("foreign desktop");
    fs::write(icons.join("foreign.svg"), b"<svg/>").expect("foreign svg");
    fs::write(lib.join("foreign.txt"), b"foreign lib").expect("foreign lib");

    let envs = [("PREFIX", prefix.as_path()), ("HOME", home.as_path())];
    let install = run_script(&repo_file("scripts/install-local.sh"), &[], &envs);
    assert!(
        install.status.success(),
        "installer failed: {}",
        String::from_utf8_lossy(&install.stderr)
    );

    // Own files at the documented locations.
    let binary = prefix.join("lib/vpaint/vpaint");
    let symlink = prefix.join("bin/vpaint");
    assert!(
        is_executable(&binary),
        "installed binary missing/not executable"
    );
    assert!(
        fs::metadata(&binary).unwrap().len() > 1_000_000,
        "binary looks truncated"
    );
    let link_meta = fs::symlink_metadata(&symlink).expect("bin/vpaint symlink");
    assert!(
        link_meta.file_type().is_symlink(),
        "bin/vpaint must be a symlink"
    );
    assert_eq!(
        fs::read_link(&symlink).expect("read symlink"),
        Path::new("../lib/vpaint/vpaint")
    );
    assert!(symlink.canonicalize().expect("resolve symlink").is_file());
    let ascii_wake = prefix.join("share/vpaint/plugins/libvpaint_plugin_ascii_wake.so");
    assert!(
        is_executable(&ascii_wake),
        "installed ASCII Wake plugin missing"
    );
    if repo_root().join(".git").exists() && tool_available("git") {
        let marker = fs::read_to_string(prefix.join("lib/vpaint/installed.marker"))
            .expect("install marker for updater/startup check");
        assert!(marker.contains("marker_version=1"));
        assert!(marker.contains("commit="));
        assert!(marker.contains("binary_sha256="));
        let head = Command::new("git")
            .args(["-C", repo_root().to_str().unwrap(), "rev-parse", "HEAD"])
            .output()
            .expect("git rev-parse");
        let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
        assert!(
            marker.contains(&format!("commit={head}")),
            "marker commit matches HEAD"
        );
        let installed_sha = Command::new("sha256sum")
            .arg(&binary)
            .output()
            .expect("sha256sum");
        let installed_sha = String::from_utf8_lossy(&installed_sha.stdout)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        assert!(
            marker.contains(&format!("binary_sha256={installed_sha}")),
            "marker hash matches installed binary"
        );
        assert_eq!(
            fs::read_to_string(prefix.join("lib/vpaint/source-checkout"))
                .expect("source checkout path")
                .trim(),
            repo_root()
                .canonicalize()
                .expect("repo root")
                .to_string_lossy()
        );
        assert!(prefix.join("lib/vpaint/update.sh").is_file());
    }
    assert_eq!(
        fs::read(prefix.join("share/applications/vpaint.desktop")).expect("desktop"),
        fs::read(repo_file("packaging/vpaint.desktop")).expect("source desktop")
    );
    assert!(
        prefix
            .join("share/icons/hicolor/scalable/apps/vpaint.svg")
            .is_file()
    );
    assert_eq!(
        fs::read(prefix.join("share/mime/packages/vpaint.xml")).expect("mime"),
        fs::read(repo_file("packaging/vpaint-mime.xml")).expect("source mime")
    );
    assert_eq!(
        fs::read(prefix.join("share/kio/servicemenus/vpaint-context.desktop"))
            .expect("KDE context menu"),
        fs::read(repo_file("packaging/vpaint-context.desktop")).expect("source context menu")
    );
    assert!(
        is_executable(&prefix.join("share/kio/servicemenus/vpaint-context.desktop")),
        "KDE service menu must be executable for user-local installs"
    );

    // Foreign files survived the installation.
    assert!(applications.join("foreign.desktop").is_file());
    assert!(icons.join("foreign.svg").is_file());
    assert!(lib.join("foreign.txt").is_file());

    // Uninstall removes only the installed files.
    let uninstall = run_script(&repo_file("scripts/uninstall-local.sh"), &[], &envs);
    assert!(
        uninstall.status.success(),
        "uninstaller failed: {}",
        String::from_utf8_lossy(&uninstall.stderr)
    );
    assert!(
        !symlink.exists() && !binary.exists(),
        "own files must be removed"
    );
    assert!(!prefix.join("lib/vpaint/installed.marker").exists());
    assert!(!prefix.join("lib/vpaint/source-checkout").exists());
    assert!(!prefix.join("lib/vpaint/update.sh").exists());
    assert!(!ascii_wake.exists());
    assert!(!prefix.join("share/applications/vpaint.desktop").exists());
    assert!(
        !prefix
            .join("share/icons/hicolor/scalable/apps/vpaint.svg")
            .exists()
    );
    assert!(!prefix.join("share/mime/packages/vpaint.xml").exists());
    assert!(
        !prefix
            .join("share/kio/servicemenus/vpaint-context.desktop")
            .exists()
    );
    assert!(
        applications.join("foreign.desktop").is_file(),
        "foreign desktop removed"
    );
    assert!(icons.join("foreign.svg").is_file(), "foreign icon removed");
    assert!(
        lib.join("foreign.txt").is_file(),
        "foreign lib file removed"
    );
    assert!(applications.is_dir(), "non-empty foreign dir must remain");

    // Second uninstall is idempotent (exit 0).
    let again = run_script(&repo_file("scripts/uninstall-local.sh"), &[], &envs);
    assert!(again.status.success(), "repeated uninstall must be a no-op");
}

#[test]
fn install_uninstall_via_the_installer_flag_works() {
    if !is_executable(&repo_file("target/release/vpaint")) {
        eprintln!("[packaging] skipping --uninstall flag: release binary missing");
        return;
    }
    let dir = TempDir::new("packaging-uninstall-flag");
    let prefix = dir.path().join("prefix");
    let home = dir.path().join("home");
    fs::create_dir_all(&home).expect("home");
    let envs = [("PREFIX", prefix.as_path()), ("HOME", home.as_path())];
    let install = repo_file("scripts/install-local.sh");

    assert!(run_script(&install, &[], &envs).status.success());
    assert!(prefix.join("bin/vpaint").is_symlink());
    // `install-local.sh --uninstall` delegates to the uninstaller.
    let removed = run_script(&install, &["--uninstall"], &envs);
    assert!(
        removed.status.success(),
        "installer --uninstall must succeed"
    );
    assert!(!prefix.join("bin/vpaint").exists());
    assert!(!prefix.join("lib/vpaint/vpaint").exists());
}

// ---------------------------------------------------------------------------
// README
// ---------------------------------------------------------------------------

#[test]
fn readme_documents_the_linux_installation() {
    let readme = read_repo_file("README.md");
    for expected in [
        "## Linux-Installation",
        "scripts/install-local.sh",
        "PREFIX",
        "lib/vpaint/vpaint",
        "share/applications/vpaint.desktop",
        "share/mime/packages/vpaint.xml",
        "application/x-vpaint",
        "--uninstall",
        "$PREFIX/bin",
    ] {
        assert!(
            readme.contains(expected),
            "README must document {expected:?}"
        );
    }
    // The documented default prefix is ~/.local.
    assert!(readme.contains("~/.local"));
    // The desktop Exec/Icon names match the installed binary/icon names.
    assert!(readme.contains("Exec=vpaint %F"));
}

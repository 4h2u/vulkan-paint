//! QA for the AppImage packaging (`task-318/319`): desktop/MIME entries, AppRun
//! argument/environment forwarding, build script syntax/help/tool checks and
//! the no-download/no-shell-injection contract.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vpaint-qa-appimage-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn make_executable(path: &Path) {
    std::fs::write(path, b"#!/bin/sh\nexit 0\n").expect("write fake tool");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}

fn desktop_values(content: &str) -> std::collections::BTreeMap<String, String> {
    content
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn desktop_and_mime_entries_are_consistent() {
    let root = workspace_root();
    let top = std::fs::read_to_string(root.join("packaging/vpaint.desktop")).expect("top desktop");
    let appimage = std::fs::read_to_string(root.join("packaging/appimage/vpaint.desktop"))
        .expect("appimage desktop");
    assert_eq!(top, appimage, "AppImage uses the same desktop entry");
    let values = desktop_values(&appimage);
    assert_eq!(values.get("Type").map(String::as_str), Some("Application"));
    assert_eq!(values.get("Name").map(String::as_str), Some("Vulkan Paint"));
    assert_eq!(values.get("Exec").map(String::as_str), Some("vpaint %F"));
    assert_eq!(values.get("TryExec").map(String::as_str), Some("vpaint"));
    assert_eq!(values.get("Icon").map(String::as_str), Some("vpaint"));
    assert_eq!(values.get("Terminal").map(String::as_str), Some("false"));
    assert!(
        values
            .get("Categories")
            .is_some_and(|v| v.contains("Graphics"))
    );
    let mime = values.get("MimeType").expect("MimeType");
    for expected in [
        "application/x-vpaint",
        "image/x-paintdotnet",
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/bmp",
        "image/gif",
        "image/tiff",
        "image/x-tga",
        "image/x-qoi",
        "image/vnd-ms.dds",
        "image/avif",
        "image/jxl",
    ] {
        assert!(
            mime.split(';').any(|entry| entry == expected),
            "desktop missing {expected}"
        );
    }
    // Icon + MIME XML exist; MIME XML declares the custom formats.
    assert!(root.join("assets/vpaint.svg").is_file());
    let mime_xml =
        std::fs::read_to_string(root.join("packaging/vpaint-mime.xml")).expect("mime xml");
    for expected in [
        "application/x-vpaint",
        "image/x-paintdotnet",
        "image/x-tga",
        "image/x-qoi",
        "image/vnd-ms.dds",
        "image/avif",
        "image/jxl",
    ] {
        assert!(mime_xml.contains(expected), "mime xml missing {expected}");
    }
    for glob in [
        "*.vpaint", "*.pdn", "*.tga", "*.qoi", "*.dds", "*.avif", "*.jxl",
    ] {
        assert!(mime_xml.contains(glob), "mime xml missing glob {glob}");
    }
    // Optional validators when installed (same contract as packaging_linux).
    if Command::new("desktop-file-validate")
        .arg("--version")
        .output()
        .is_ok()
    {
        for file in [
            "packaging/vpaint.desktop",
            "packaging/appimage/vpaint.desktop",
        ] {
            let status = Command::new("desktop-file-validate")
                .arg(root.join(file))
                .status()
                .expect("desktop-file-validate");
            assert!(status.success(), "desktop-file-validate {file}");
        }
    }
    if Command::new("xmllint").arg("--version").output().is_ok() {
        let status = Command::new("xmllint")
            .args(["--noout"])
            .arg(root.join("packaging/vpaint-mime.xml"))
            .status()
            .expect("xmllint");
        assert!(status.success(), "xmllint mime xml");
    }
}

#[test]
fn apprun_forwards_arguments_paths_and_is_executable() {
    use std::os::unix::fs::PermissionsExt;
    let root = workspace_root();
    let apprun = root.join("packaging/appimage/AppRun");
    assert!(root.join("packaging/appimage/AppRun").is_file());
    let mode = std::fs::metadata(&apprun)
        .expect("metadata")
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0, "AppRun must be executable");
    // POSIX shell syntax check.
    let status = Command::new("sh")
        .args(["-n"])
        .arg(&apprun)
        .status()
        .expect("sh -n AppRun");
    assert!(status.success(), "AppRun shell syntax");

    // Fake AppDir: AppRun + a vpaint stub that records argv/env.
    let dir = temp_dir("apprun");
    let apprun_copy = dir.join("AppRun");
    std::fs::copy(&apprun, &apprun_copy).expect("copy AppRun");
    std::fs::set_permissions(&apprun_copy, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::create_dir_all(dir.join("usr/bin")).expect("bindir");
    std::fs::create_dir_all(dir.join("usr/lib")).expect("libdir");
    let stub = dir.join("usr/bin/vpaint");
    let record = dir.join("record.txt");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\n{{ printf 'PATH=%s\\n' \"$PATH\"; printf 'LD=%s\\n' \"$LD_LIBRARY_PATH\"; for arg in \"$@\"; do printf 'ARG=%s\\n' \"$arg\"; done; }} > '{}'\n",
            record.display()
        ),
    )
    .expect("write stub");
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
    let args = [
        "a b.png",
        "--portable",
        "--thumbnail",
        "in.png",
        "out.png",
        "64",
    ];
    let output = Command::new(&apprun_copy)
        .args(args)
        .env("LD_LIBRARY_PATH", "/pre/existing")
        .output()
        .expect("run AppRun");
    assert!(
        output.status.success(),
        "AppRun failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let recorded = std::fs::read_to_string(&record).expect("record");
    for arg in args {
        assert!(
            recorded.lines().any(|line| line == format!("ARG={arg}")),
            "argument {arg:?} not forwarded: {recorded}"
        );
    }
    let path_line = recorded
        .lines()
        .find(|line| line.starts_with("PATH="))
        .expect("PATH line");
    let here = dir.display().to_string();
    assert!(
        path_line.starts_with(&format!("PATH={here}/usr/bin:")),
        "{path_line}"
    );
    let ld_line = recorded
        .lines()
        .find(|line| line.starts_with("LD="))
        .expect("LD line");
    assert_eq!(ld_line, format!("LD={here}/usr/lib:/pre/existing"));
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn build_script_help_syntax_and_missing_tool_errors() {
    let root = workspace_root();
    let script = root.join("scripts/build-appimage.sh");
    // Syntax and executable bit.
    let status = Command::new("/bin/bash")
        .args(["-n"])
        .arg(&script)
        .status()
        .expect("bash -n");
    assert!(status.success());
    let mode = std::fs::metadata(&script)
        .expect("metadata")
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0, "build script must be executable");
    // Help exits 0 and documents the no-download/tool contract.
    let help = Command::new("/bin/bash")
        .arg(&script)
        .arg("--help")
        .output()
        .expect("help");
    assert_eq!(help.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&help.stdout);
    for expected in [
        "LINUXDEPLOY",
        "APPIMAGETOOL",
        "DIST",
        "APPDIR",
        "ARCH",
        "keine Werkzeuge heruntergeladen",
    ] {
        assert!(stdout.contains(expected), "help missing {expected}");
    }
    // Unknown argument -> exit 2.
    let unknown = Command::new("/bin/bash")
        .arg(&script)
        .arg("--nope")
        .output()
        .expect("unknown");
    assert_eq!(unknown.status.code(), Some(2));
    // Isolated PATH with only a shell: cargo resolves, linuxdeploy is missing.
    let bin = temp_dir("bin-sh");
    std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).expect("symlink sh");
    // The build script uses `dirname` for path resolution.
    if let Ok(dirname) =
        std::fs::read_link("/usr/bin/dirname").or_else(|_| std::fs::read_link("/bin/dirname"))
    {
        std::os::unix::fs::symlink(dirname, bin.join("dirname")).expect("symlink dirname");
    } else {
        std::os::unix::fs::symlink("/usr/bin/dirname", bin.join("dirname"))
            .expect("symlink dirname");
    }
    let bin_path = bin.display().to_string();
    let missing_linuxdeploy = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "sh")
        .output()
        .expect("missing linuxdeploy");
    assert_eq!(missing_linuxdeploy.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&missing_linuxdeploy.stderr);
    assert!(stderr.contains("linuxdeploy nicht gefunden"), "{stderr}");
    assert!(stderr.contains("kein Auto-Download"), "{stderr}");
    // Missing appimagetool: fake linuxdeploy present.
    let fake_linuxdeploy = bin.join("linuxdeploy");
    make_executable(&fake_linuxdeploy);
    let missing_appimagetool = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "sh")
        .output()
        .expect("missing appimagetool");
    assert_eq!(missing_appimagetool.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&missing_appimagetool.stderr);
    assert!(stderr.contains("appimagetool nicht gefunden"), "{stderr}");
    assert!(stderr.contains("kein Auto-Download"), "{stderr}");
    // Non-executable LINUXDEPLOY -> clear error.
    let not_exec = bin.join("not-executable");
    std::fs::write(&not_exec, b"#!/bin/sh\n").expect("write");
    let non_executable = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "sh")
        .arg("--")
        .output()
        .expect("non-executable");
    // The script rejects extra args first; test via env only.
    let _ = non_executable;
    let non_executable = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "sh")
        .env("LINUXDEPLOY", &not_exec)
        .output()
        .expect("non-executable linuxdeploy");
    assert_eq!(non_executable.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&non_executable.stderr).contains("nicht ausführbar"),
        "{}",
        String::from_utf8_lossy(&non_executable.stderr)
    );
    std::fs::remove_dir_all(&bin).expect("cleanup");
}

#[test]
fn build_script_has_no_downloads_or_shell_injection() {
    let root = workspace_root();
    let script = std::fs::read_to_string(root.join("scripts/build-appimage.sh")).expect("script");
    for forbidden in [
        "curl",
        "wget",
        "git clone",
        "git fetch",
        "pip install",
        "npm install",
        "apt-get",
        "dnf install",
        "pacman -S",
        "cargo install",
        "eval ",
    ] {
        assert!(
            !script.to_lowercase().contains(forbidden),
            "forbidden {forbidden}"
        );
    }
    assert!(script.contains("keine Werkzeuge heruntergeladen"));
    assert!(script.contains("kein Auto-Download"));
    // Dist path / arch / AppDir and installed files.
    assert!(script.contains("DIST=${DIST:-\"$REPO_ROOT/dist\"}"));
    assert!(script.contains("APPDIR=${APPDIR:-\"$REPO_ROOT/build/AppDir\"}"));
    assert!(script.contains("VulkanPaint-$ARCH.AppImage"));
    assert!(script.contains("--no-appstream"));
    assert!(script.contains("usr/share/applications"));
    assert!(script.contains("usr/share/icons/hicolor/scalable/apps"));
    assert!(script.contains("usr/share/thumbnailers"));
    assert!(script.contains("packaging/appimage/AppRun"));
    assert!(script.contains("packaging/appimage/vpaint.desktop"));
    for required in [
        "assets/vpaint.svg",
        "packaging/appimage/vpaint.desktop",
        "packaging/appimage/AppRun",
        "packaging/vpaint.thumbnailer",
    ] {
        assert!(root.join(required).is_file(), "missing {required}");
        assert!(script.contains(required), "script must install {required}");
    }
    // No user input is interpolated into a shell command.
    assert!(!script.contains("sh -c"));
    // The only use of `$1` is inside a quoted error message.
    for line in script.lines().filter(|line| line.contains("$1")) {
        assert!(line.contains('"'), "unquoted $1: {line}");
    }
}

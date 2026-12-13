//! QA for Flatpak + AppStream packaging (`task-324/325`): manifest fields,
//! finish-args, Rust SDK extension, build/install commands, metainfo
//! id/launchable/categories/releases and the build script's tool/no-download
//! contract.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const APP_ID: &str = "org.vpaint.VulkanPaint";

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
        "vpaint-qa-flatpak-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn make_executable(path: &Path, content: &str) {
    std::fs::write(path, content).expect("write fake tool");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn flatpak_manifest_fields_and_install_commands() {
    let root = workspace_root();
    let manifest_path = root
        .join("packaging/flatpak")
        .join(format!("{APP_ID}.json"));
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).expect("read manifest"))
            .expect("valid JSON manifest");
    assert_eq!(manifest["app-id"], APP_ID);
    assert_eq!(manifest["runtime"], "org.freedesktop.Platform");
    assert_eq!(manifest["runtime-version"], "24.08");
    assert_eq!(manifest["sdk"], "org.freedesktop.Sdk");
    assert_eq!(manifest["command"], "vpaint");
    let extensions = manifest["sdk-extensions"]
        .as_array()
        .expect("sdk-extensions array");
    assert!(
        extensions
            .iter()
            .any(|value| value == "org.freedesktop.Sdk.Extension.rust-stable")
    );
    assert_eq!(
        manifest["build-options"]["append-path"],
        "/usr/lib/sdk/rust-stable/bin"
    );
    assert_eq!(
        manifest["build-options"]["env"]["CARGO_HOME"],
        "/run/build/vpaint/cargo"
    );
    assert_eq!(manifest["build-options"]["env"]["RUST_BACKTRACE"], "1");
    // finish-args: display, GPU, files, portal, Vulkan backend.
    let finish: Vec<&str> = manifest["finish-args"]
        .as_array()
        .expect("finish-args")
        .iter()
        .map(|value| value.as_str().expect("string"))
        .collect();
    for expected in [
        "--share=ipc",
        "--socket=x11",
        "--socket=wayland",
        "--device=dri",
        "--filesystem=home",
        "--filesystem=/run/media",
        "--talk-name=org.freedesktop.portal.Desktop",
        "--env=WGPU_BACKEND=vulkan",
    ] {
        assert!(finish.contains(&expected), "missing finish-arg {expected}");
    }
    // Module + build commands and installed destinations.
    let module = &manifest["modules"][0];
    assert_eq!(module["name"], "vpaint");
    assert_eq!(module["buildsystem"], "simple");
    let commands: Vec<&str> = module["build-commands"]
        .as_array()
        .expect("build-commands")
        .iter()
        .map(|value| value.as_str().expect("string"))
        .collect();
    let joined = commands.join("\n");
    for (needle, why) in [
        ("cargo build --release -p vpaint-app", "release build"),
        (
            "install -Dm755 target/release/vpaint /app/bin/vpaint",
            "binary",
        ),
        (
            "install -Dm644 packaging/flatpak/org.vpaint.VulkanPaint.desktop /app/share/applications/org.vpaint.VulkanPaint.desktop",
            "desktop file",
        ),
        (
            "install -Dm644 assets/vpaint.svg /app/share/icons/hicolor/scalable/apps/org.vpaint.VulkanPaint.svg",
            "icon",
        ),
        (
            "install -Dm644 packaging/vpaint-mime.xml /app/share/mime/packages/org.vpaint.VulkanPaint.xml",
            "MIME XML",
        ),
        (
            "install -Dm644 packaging/vpaint.thumbnailer /app/share/thumbnailers/vpaint.thumbnailer",
            "thumbnailer",
        ),
        (
            "install -Dm644 packaging/flatpak/org.vpaint.VulkanPaint.metainfo.xml /app/share/metainfo/org.vpaint.VulkanPaint.metainfo.xml",
            "metainfo",
        ),
    ] {
        assert!(joined.contains(needle), "manifest missing {why}: {needle}");
    }
    // Sources point at the repository root relative to the manifest.
    let source = &module["sources"][0];
    assert_eq!(source["type"], "dir");
    let source_path = manifest_path
        .parent()
        .unwrap()
        .join(source["path"].as_str().expect("source path"));
    assert_eq!(
        source_path.canonicalize().expect("canonical source"),
        root,
        "source dir must resolve to the repository root"
    );
    // All referenced files exist.
    for relative in [
        "assets/vpaint.svg",
        "packaging/vpaint-mime.xml",
        "packaging/vpaint.thumbnailer",
        "packaging/flatpak/org.vpaint.VulkanPaint.desktop",
        "packaging/flatpak/org.vpaint.VulkanPaint.metainfo.xml",
    ] {
        assert!(root.join(relative).is_file(), "missing {relative}");
    }
}

#[test]
fn appstream_metainfo_and_flatpak_desktop_are_consistent() {
    let root = workspace_root();
    let metainfo = std::fs::read_to_string(
        root.join("packaging/flatpak")
            .join(format!("{APP_ID}.metainfo.xml")),
    )
    .expect("read metainfo");
    let desktop = std::fs::read_to_string(
        root.join("packaging/flatpak")
            .join(format!("{APP_ID}.desktop")),
    )
    .expect("read flatpak desktop");
    // Identity/launchable/categories/releases.
    assert!(metainfo.contains("<component type=\"desktop-application\">"));
    assert!(metainfo.contains(&format!("<id>{APP_ID}</id>")));
    assert!(metainfo.contains("<name>Vulkan Paint</name>"));
    assert!(metainfo.contains("<summary>Linux-native image editor"));
    assert!(metainfo.contains("<summary xml:lang=\"de\">"));
    assert!(metainfo.contains("<metadata_license>CC0-1.0</metadata_license>"));
    assert!(metainfo.contains("<project_license>MIT OR Apache-2.0</project_license>"));
    assert!(metainfo.contains("<developer id=\"org.vpaint\">"));
    assert!(metainfo.contains(&format!(
        "<launchable type=\"desktop-id\">{APP_ID}.desktop</launchable>"
    )));
    assert!(metainfo.contains("<binary>vpaint</binary>"));
    for mediatype in [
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
            metainfo.contains(&format!("<mediatype>{mediatype}</mediatype>")),
            "missing mediatype {mediatype}"
        );
    }
    for category in ["Graphics", "2DGraphics"] {
        assert!(
            metainfo.contains(&format!("<category>{category}</category>")),
            "missing category {category}"
        );
    }
    assert!(metainfo.contains("<content_rating type=\"oars-1.1\"/>"));
    assert!(metainfo.contains("<releases>"));
    assert!(metainfo.contains("<release version=\"0.1.0\" date=\"2026-12-13\">"));
    // Desktop file: Exec/TryExec/Icon/StartupWMClass bound to the app id.
    assert!(desktop.contains("[Desktop Entry]"));
    assert!(desktop.contains("Type=Application"));
    assert!(desktop.contains("Name=Vulkan Paint"));
    assert!(desktop.contains("Exec=vpaint %F"));
    assert!(desktop.contains("TryExec=vpaint"));
    assert!(desktop.contains(&format!("Icon={APP_ID}")));
    assert!(desktop.contains("Terminal=false"));
    assert!(desktop.contains(&format!("StartupWMClass={APP_ID}")));
    let desktop_mime = desktop
        .lines()
        .find_map(|line| line.strip_prefix("MimeType="))
        .expect("desktop MimeType");
    for expected in [
        "application/x-vpaint",
        "image/x-paintdotnet",
        "image/png",
        "image/jxl",
    ] {
        assert!(
            desktop_mime.split(';').any(|entry| entry == expected),
            "desktop missing {expected}"
        );
    }
    // The launchable desktop file is the one the manifest installs.
    assert!(
        root.join("packaging/flatpak")
            .join(format!("{APP_ID}.desktop"))
            .is_file()
    );
    // Optional validators.
    if Command::new("appstreamcli")
        .arg("--version")
        .output()
        .is_ok()
    {
        let output = Command::new("appstreamcli")
            .args(["validate", "--no-net"])
            .arg(
                root.join("packaging/flatpak")
                    .join(format!("{APP_ID}.metainfo.xml")),
            )
            .output()
            .expect("appstreamcli");
        let text = String::from_utf8_lossy(&output.stderr);
        // `appstreamcli` exits 3 for warnings-only results (e.g. missing
        // homepage URL). Only hard errors fail this QA check.
        assert!(
            output.status.success() || output.status.code() == Some(3),
            "appstreamcli validate failed: {text}"
        );
        assert!(
            !text.lines().any(|line| line.trim_start().starts_with("E:")),
            "appstreamcli errors: {text}"
        );
    }
    if Command::new("desktop-file-validate")
        .arg("--version")
        .output()
        .is_ok()
    {
        let status = Command::new("desktop-file-validate")
            .arg(
                root.join("packaging/flatpak")
                    .join(format!("{APP_ID}.desktop")),
            )
            .status()
            .expect("desktop-file-validate");
        assert!(status.success(), "desktop-file-validate failed");
    }
}

#[test]
fn build_script_syntax_help_and_missing_tool_errors() {
    let root = workspace_root();
    let script = root.join("scripts/build-flatpak.sh");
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
    // Help exits 0 with the no-download/environment contract.
    let help = Command::new("/bin/bash")
        .arg(&script)
        .arg("--help")
        .output()
        .expect("help");
    assert_eq!(help.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&help.stdout);
    for expected in [
        "DIST",
        "MANIFEST",
        "FLATPAK_BUILDER",
        "dist/flatpak",
        "keine Werkzeuge",
    ] {
        assert!(stdout.contains(expected), "help missing {expected}");
    }
    // Unknown argument -> 2.
    let unknown = Command::new("/bin/bash")
        .arg(&script)
        .arg("--nope")
        .output()
        .expect("unknown");
    assert_eq!(unknown.status.code(), Some(2));
    // Isolated PATH: flatpak-builder missing.
    let bin = temp_dir("bin-sh");
    std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).expect("symlink sh");
    if let Ok(dirname) =
        std::fs::read_link("/usr/bin/dirname").or_else(|_| std::fs::read_link("/bin/dirname"))
    {
        std::os::unix::fs::symlink(dirname, bin.join("dirname")).expect("symlink dirname");
    } else {
        std::os::unix::fs::symlink("/usr/bin/dirname", bin.join("dirname"))
            .expect("symlink dirname");
    }
    let bin_path = bin.display().to_string();
    let missing_builder = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("FLATPAK_BUILDER", "vpaint-qa-missing-builder")
        .output()
        .expect("missing builder");
    assert_eq!(missing_builder.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&missing_builder.stderr);
    assert!(
        stderr.contains("flatpak-builder nicht gefunden"),
        "{stderr}"
    );
    assert!(stderr.contains("kein Auto-Download"), "{stderr}");
    // flatpak-builder present but flatpak missing.
    make_executable(&bin.join("vpaint-qa-builder"), "#!/bin/sh\nexit 0\n");
    let missing_flatpak = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("FLATPAK_BUILDER", bin.join("vpaint-qa-builder"))
        .output()
        .expect("missing flatpak");
    assert_eq!(missing_flatpak.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing_flatpak.stderr).contains("flatpak nicht gefunden"),
        "{}",
        String::from_utf8_lossy(&missing_flatpak.stderr)
    );
    // Runtime/SDK/Rust-extension missing: flatpak info fails -> clear error.
    make_executable(&bin.join("flatpak"), "#!/bin/sh\nexit 1\n");
    let missing_runtime = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("FLATPAK_BUILDER", bin.join("vpaint-qa-builder"))
        .output()
        .expect("missing runtime");
    assert_eq!(missing_runtime.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&missing_runtime.stderr);
    assert!(
        stderr.contains("Runtime org.freedesktop.Platform//24.08 fehlt"),
        "{stderr}"
    );
    // Missing Rust SDK extension only (Platform/Sdk "present").
    make_executable(
        &bin.join("flatpak"),
        "#!/bin/sh\ncase \"$*\" in\n  *rust-stable*) exit 1 ;;\n  *) exit 0 ;;\nesac\n",
    );
    let missing_extension = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("FLATPAK_BUILDER", bin.join("vpaint-qa-builder"))
        .output()
        .expect("missing extension");
    assert_eq!(missing_extension.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&missing_extension.stderr);
    assert!(stderr.contains("rust-stable//24.08 fehlt"), "{stderr}");
    std::fs::remove_dir_all(&bin).expect("cleanup");
}

#[test]
fn build_script_has_no_downloads_and_uses_dist_repo() {
    let root = workspace_root();
    let script = std::fs::read_to_string(root.join("scripts/build-flatpak.sh")).expect("script");
    for forbidden in [
        "curl",
        "wget",
        "git clone",
        "git fetch",
        "pip install",
        "cargo install",
        "apt-get",
        "dnf install",
        "pacman -S",
        "remote-add",
        "flatpak install --noninteractive",
    ] {
        assert!(
            !script.to_lowercase().contains(forbidden),
            "forbidden {forbidden}"
        );
    }
    assert!(script.contains("keine Werkzeuge oder Runtimes heruntergeladen"));
    assert!(script.contains("kein Auto-Download"));
    assert!(script.contains("DIST=${DIST:-\"$REPO_ROOT/dist/flatpak\"}"));
    assert!(script.contains(
        "MANIFEST=${MANIFEST:-\"$REPO_ROOT/packaging/flatpak/org.vpaint.VulkanPaint.json\"}"
    ));
    assert!(script.contains("--repo=\"$DIST/repo\""));
    assert!(script.contains("--state-dir=\"$DIST/state\""));
    assert!(script.contains("--force-clean"));
    assert!(script.contains("--share=network"));
    assert!(script.contains("flatpak-builder"));
    // The only "flatpak install" occurrence is an echo hint, not execution.
    for line in script
        .lines()
        .filter(|line| line.contains("flatpak install"))
    {
        assert!(
            line.trim_start().starts_with("echo "),
            "unexpected execution: {line}"
        );
    }
    // Manifest sources are local (no git/url/archive sources with downloads).
    let manifest =
        std::fs::read_to_string(root.join("packaging/flatpak/org.vpaint.VulkanPaint.json"))
            .expect("manifest");
    assert!(manifest.contains("\"type\": \"dir\""));
    assert!(!manifest.contains("\"type\": \"git\""));
    assert!(!manifest.contains("\"type\": \"archive\""));
    assert!(!manifest.contains("\"url\":"));
}

//! QA for release packaging + CI (`task-337/338`): `package-release.sh`
//! syntax/help/missing-tool errors, tarball layout/content/SHA256, no
//! downloads/shell-injection, and the CI workflow's jobs/steps/cargo commands
//! without secrets.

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
        "vpaint-qa-release-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn make_executable(path: &Path, content: &str) {
    std::fs::write(path, content).expect("write executable");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}

fn cargo_version(root: &Path) -> String {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml");
    manifest
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("version = ")
                .map(|value| value.trim_matches('"').to_owned())
        })
        .expect("workspace version")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn script_syntax_help_and_missing_tools() {
    let root = workspace_root();
    let script = root.join("scripts/package-release.sh");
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
    assert_ne!(mode & 0o111, 0, "release script must be executable");
    // Help exits 0 and documents the environment/no-download contract.
    let help = Command::new("/bin/bash")
        .arg(&script)
        .arg("--help")
        .output()
        .expect("help");
    assert_eq!(help.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&help.stdout);
    for expected in [
        "DIST",
        "CARGO",
        "SKIP_BUILD",
        "VERSION",
        "dist/",
        "keine Dateien heruntergeladen",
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
    // Isolated PATH: cargo missing.
    let bin = temp_dir("bin");
    std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).expect("symlink sh");
    if let Ok(dirname) =
        std::fs::read_link("/usr/bin/dirname").or_else(|_| std::fs::read_link("/bin/dirname"))
    {
        std::os::unix::fs::symlink(dirname, bin.join("dirname")).expect("symlink dirname");
    } else {
        std::os::unix::fs::symlink("/usr/bin/dirname", bin.join("dirname")).expect("dirname");
    }
    let bin_path = bin.display().to_string();
    let missing_cargo = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "vpaint-qa-missing-cargo")
        .output()
        .expect("missing cargo");
    assert_eq!(missing_cargo.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing_cargo.stderr).contains("cargo nicht gefunden"),
        "{}",
        String::from_utf8_lossy(&missing_cargo.stderr)
    );
    // cargo present (sh), tar missing.
    let missing_tar = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "sh")
        .output()
        .expect("missing tar");
    assert_eq!(missing_tar.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing_tar.stderr).contains("tar nicht gefunden"),
        "{}",
        String::from_utf8_lossy(&missing_tar.stderr)
    );
    // tar present, sha256sum missing.
    if let Ok(tar) = std::fs::read_link("/usr/bin/tar").or_else(|_| std::fs::read_link("/bin/tar"))
    {
        std::os::unix::fs::symlink(tar, bin.join("tar")).expect("symlink tar");
    } else {
        std::os::unix::fs::symlink("/usr/bin/tar", bin.join("tar")).expect("tar");
    }
    let missing_sha = Command::new("/bin/bash")
        .arg(&script)
        .env_clear()
        .env("PATH", &bin_path)
        .env("CARGO", "sh")
        .output()
        .expect("missing sha");
    assert_eq!(missing_sha.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing_sha.stderr).contains("sha256sum nicht gefunden"),
        "{}",
        String::from_utf8_lossy(&missing_sha.stderr)
    );
    std::fs::remove_dir_all(&bin).expect("cleanup");
}

#[test]
fn tarball_layout_content_and_sha256() {
    let root = workspace_root();
    let script = root.join("scripts/package-release.sh");
    let version = cargo_version(&root);
    let release_bin = root.join("target/release/vpaint");
    // Build a fake release binary if the real one is absent; restore afterwards.
    let release_dir = release_bin.parent().unwrap().to_path_buf();
    let created = !release_bin.is_file();
    if created {
        std::fs::create_dir_all(&release_dir).expect("release dir");
        make_executable(&release_bin, "#!/bin/sh\nexit 0\n");
    }
    let dist = temp_dir("dist");
    let output = Command::new("/bin/bash")
        .arg(&script)
        .env("SKIP_BUILD", "1")
        .env("DIST", &dist)
        .env("VERSION", "9.9.9")
        .output()
        .expect("run package-release");
    assert!(
        output.status.success(),
        "package-release failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stage = dist.join("vpaint-9.9.9-x86_64-linux");
    let archive = dist.join("vpaint-9.9.9-x86_64-linux.tar.gz");
    let checksum = dist.join("vpaint-9.9.9-x86_64-linux.tar.gz.sha256");
    assert!(stage.is_dir());
    assert!(archive.is_file());
    assert!(checksum.is_file());
    // Layout: binary (executable), README, LICENSE, VERSION, share entries, docs.
    for relative in [
        "bin/vpaint",
        "README.md",
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "THIRD-PARTY.md",
        "LICENSES-thirdparty.txt",
        "VERSION",
        "share/applications/vpaint.desktop",
        "share/icons/hicolor/scalable/apps/vpaint.svg",
        "share/mime/packages/vpaint.xml",
        "share/metainfo/org.vpaint.VulkanPaint.metainfo.xml",
        "share/thumbnailers/vpaint.thumbnailer",
        "share/doc/vpaint/HOTKEYS.md",
        "share/doc/vpaint/PACKAGING.md",
        "share/doc/vpaint/API-CONTRACT.md",
    ] {
        assert!(stage.join(relative).is_file(), "missing {relative}");
    }
    let binary_mode = std::fs::metadata(stage.join("bin/vpaint"))
        .expect("binary metadata")
        .permissions()
        .mode();
    assert_ne!(binary_mode & 0o111, 0, "binary must be executable");
    let version_file = std::fs::read_to_string(stage.join("VERSION")).expect("VERSION");
    for line in [
        "name=vpaint",
        "version=9.9.9",
        "target=x86_64-linux",
        "built=",
        "commit=",
    ] {
        assert!(
            version_file.contains(line),
            "VERSION missing {line}: {version_file}"
        );
    }
    // Tarball contains the same top-level directory and files.
    let listing = Command::new("tar")
        .args(["-tzf"])
        .arg(&archive)
        .output()
        .expect("tar list");
    assert!(listing.status.success());
    let listing = String::from_utf8_lossy(&listing.stdout);
    for expected in [
        "vpaint-9.9.9-x86_64-linux/bin/vpaint",
        "vpaint-9.9.9-x86_64-linux/VERSION",
        "vpaint-9.9.9-x86_64-linux/share/applications/vpaint.desktop",
        "vpaint-9.9.9-x86_64-linux/share/doc/vpaint/EFFECTS.md",
    ] {
        assert!(listing.contains(expected), "tarball missing {expected}");
    }
    // SHA256 file contains the archive basename + hash and verifies.
    let checksum_text = std::fs::read_to_string(&checksum).expect("checksum");
    assert!(
        checksum_text.contains("vpaint-9.9.9-x86_64-linux.tar.gz"),
        "{checksum_text}"
    );
    let verify = Command::new("sha256sum")
        .args(["-c"])
        .arg(&checksum)
        .current_dir(&dist)
        .output()
        .expect("sha256sum -c");
    assert!(
        verify.status.success(),
        "checksum verification failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let actual = Command::new("sha256sum")
        .arg(&archive)
        .output()
        .expect("sha256sum");
    let actual = String::from_utf8_lossy(&actual.stdout);
    assert_eq!(
        actual.split_whitespace().next(),
        checksum_text.split_whitespace().next(),
        "hash mismatch"
    );
    // Invalid version is rejected before writing anything.
    let invalid_dist = temp_dir("invalid");
    let invalid = Command::new("/bin/bash")
        .arg(&script)
        .env("SKIP_BUILD", "1")
        .env("DIST", &invalid_dist)
        .env("VERSION", "bad version;rm")
        .output()
        .expect("invalid version");
    assert_eq!(invalid.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("Ungültige Version"),
        "{}",
        String::from_utf8_lossy(&invalid.stderr)
    );
    assert_eq!(std::fs::read_dir(&invalid_dist).expect("dir").count(), 0);
    // `version` from Cargo.toml is used when VERSION is unset (help only shows
    // the workflow; check parsed value matches the manifest representation).
    assert!(!version.is_empty());
    std::fs::remove_dir_all(&dist).expect("cleanup dist");
    std::fs::remove_dir_all(&invalid_dist).expect("cleanup invalid");
    if created {
        let _ = std::fs::remove_file(&release_bin);
    }
}

#[test]
fn script_has_no_downloads_or_shell_injection_and_ci_is_safe() {
    let root = workspace_root();
    let script = std::fs::read_to_string(root.join("scripts/package-release.sh")).expect("script");
    for forbidden in [
        "curl",
        "wget",
        "git clone",
        "git fetch",
        "pip install",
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
    assert!(script.contains("keine Dateien heruntergeladen"));
    assert!(script.contains("Alle Pfade werden gequotet"));
    // Paths are quoted; version validated against a safe charset.
    assert!(script.contains("\"$STAGE\""));
    assert!(script.contains("\"$ARCHIVE\""));
    assert!(script.contains("Ungültige Version"));
    assert!(script.contains("SKIP_BUILD"));
    assert!(script.contains("sha256sum"));
    assert!(script.contains("tar -C"));
    // No unsafe eval / sh -c.
    assert!(!script.contains("eval "));
    assert!(!script.contains("sh -c"));

    // CI workflow: jobs, steps, local-consistent cargo commands, no secrets.
    let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("ci.yml");
    for job in ["test:", "headless-gpu:"] {
        assert!(ci.contains(job), "missing job {job}");
    }
    assert!(ci.contains("runs-on: ubuntu-latest"));
    assert!(ci.contains("actions/checkout@v4"));
    assert!(ci.contains("dtolnay/rust-toolchain@stable"));
    assert!(ci.contains("Swatinem/rust-cache@v2"));
    assert!(ci.contains("cargo fmt --all -- --check"));
    assert!(ci.contains("cargo check --workspace --all-targets"));
    assert!(ci.contains("cargo test --workspace --no-fail-fast"));
    assert!(ci.contains("cargo clippy --workspace --all-targets -- -D warnings"));
    assert!(ci.contains("cargo build -p vpaint-plugin-sepia"));
    assert!(ci.contains("cargo test --manifest-path tests/qa/Cargo.toml --no-fail-fast"));
    assert!(ci.contains("scripts/headless-gpu-check.sh"));
    assert!(ci.contains("mesa-vulkan-drivers"));
    // No secrets and no privileged trigger.
    assert!(!ci.contains("secrets."), "CI must not use secrets");
    assert!(
        !ci.contains("pull_request_target"),
        "CI must not use pull_request_target"
    );
    assert!(!ci.contains("${{ secrets"), "CI must not reference secrets");
    assert!(ci.contains("continue-on-error: true"), "GPU job optional");
    // Optional actionlint validation when installed.
    if Command::new("actionlint").arg("--version").output().is_ok() {
        let status = Command::new("actionlint")
            .arg(root.join(".github/workflows/ci.yml"))
            .status()
            .expect("actionlint");
        assert!(status.success(), "actionlint failed");
    }
}

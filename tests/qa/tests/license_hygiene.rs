//! QA for license and release hygiene: GPL-2.0-or-later text, THIRD-PARTY.md,
//! README links, Cargo manifest license and the release tarball packaging.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn gpl_license_text_is_complete() {
    let root = workspace_root();
    let license = std::fs::read_to_string(root.join("LICENSE")).expect("LICENSE");
    assert!(license.contains("GNU GENERAL PUBLIC LICENSE"));
    assert!(license.contains("Version 2, June 1991"));
    assert!(license.contains("Preamble"));
    assert!(license.contains("TERMS AND CONDITIONS"));
    assert!(license.contains("NO WARRANTY"));
    assert!(license.contains("END OF TERMS AND CONDITIONS"));
    assert!(
        license.len() > 15_000,
        "GPL text looks truncated: {} bytes",
        license.len()
    );
    assert!(!root.join("LICENSE-MIT").exists());
    assert!(!root.join("LICENSE-APACHE").exists());
}

#[test]
fn third_party_readme_and_cargo_license_are_consistent() {
    let root = workspace_root();
    let third = std::fs::read_to_string(root.join("THIRD-PARTY.md")).expect("THIRD-PARTY.md");
    assert!(third.starts_with("# Third-Party Components"));
    assert!(third.contains("GPL-2.0-or-later"));
    assert!(third.contains("LICENSE"));
    for dependency in ["egui", "wgpu", "fontdue", "DejaVu", "jflib"] {
        assert!(
            third.to_lowercase().contains(&dependency.to_lowercase()),
            "THIRD-PARTY.md missing {dependency}"
        );
    }
    // README links to the GPL text and the third-party overview.
    let readme = std::fs::read_to_string(root.join("README.md")).expect("README.md");
    assert!(readme.contains("GPL-2.0-or-later"));
    assert!(readme.contains("LICENSE"));
    assert!(readme.contains("THIRD-PARTY.md"));
    // Cargo manifest declares the same SPDX expression.
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        manifest
            .lines()
            .any(|line| line.trim() == "license = \"GPL-2.0-or-later\""),
        "Cargo.toml license field missing/wrong"
    );
    assert!(root.join("assets/LICENSES.txt").is_file());
}

#[test]
fn release_script_bundles_gpl_and_third_party() {
    let root = workspace_root();
    let script = std::fs::read_to_string(root.join("scripts/package-release.sh")).expect("script");
    assert!(script.contains("if [ -f \"$REPO_ROOT/LICENSE\" ]"));
    assert!(script.contains("install -m 0644 \"$REPO_ROOT/LICENSE\" \"$STAGE/LICENSE\""));
    assert!(script.contains("if [ -f \"$REPO_ROOT/THIRD-PARTY.md\" ]"));
    assert!(script.contains("\"$STAGE/THIRD-PARTY.md\""));
    assert!(!script.contains("LICENSE-MIT"));
    assert!(!script.contains("LICENSE-APACHE"));
    assert!(script.contains("assets/LICENSES.txt"));

    let release_bin = root.join("target/release/vpaint");
    let created = !release_bin.is_file();
    if created {
        std::fs::create_dir_all(release_bin.parent().unwrap()).expect("release dir");
        std::fs::write(&release_bin, b"#!/bin/sh\nexit 0\n").expect("fake binary");
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&release_bin)
            .expect("metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&release_bin, permissions).expect("chmod");
    }
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dist =
        std::env::temp_dir().join(format!("vpaint-qa-license-{}-{unique}", std::process::id()));
    let output = Command::new("/bin/bash")
        .arg(root.join("scripts/package-release.sh"))
        .env("SKIP_BUILD", "1")
        .env("DIST", &dist)
        .env("VERSION", "9.9.9")
        .output()
        .expect("package-release");
    assert!(
        output.status.success(),
        "package-release failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stage = dist.join("vpaint-9.9.9-x86_64-linux");
    for file in ["LICENSE", "THIRD-PARTY.md"] {
        let path = stage.join(file);
        assert!(path.is_file(), "stage missing {file}");
        let reference = std::fs::read(root.join(file)).expect("source license");
        assert_eq!(
            std::fs::read(&path).expect("staged license"),
            reference,
            "staged {file} differs from source"
        );
    }
    let archive = dist.join("vpaint-9.9.9-x86_64-linux.tar.gz");
    let listing = Command::new("tar")
        .args(["-tzf"])
        .arg(&archive)
        .output()
        .expect("tar list");
    assert!(listing.status.success());
    let listing = String::from_utf8_lossy(&listing.stdout);
    for file in ["LICENSE", "THIRD-PARTY.md"] {
        assert!(
            listing.contains(&format!("vpaint-9.9.9-x86_64-linux/{file}")),
            "tarball missing {file}"
        );
    }
    std::fs::remove_dir_all(&dist).expect("cleanup");
    if created {
        let _ = std::fs::remove_file(&release_bin);
    }
}

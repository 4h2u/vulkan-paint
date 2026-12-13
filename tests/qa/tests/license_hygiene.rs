//! QA for license and release hygiene (`task-339`): MIT/Apache texts,
//! THIRD-PARTY.md, README links, Cargo manifest license and the release
//! tarball containing both license files plus THIRD-PARTY.md.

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
fn mit_and_apache_texts_are_complete_license_files() {
    let root = workspace_root();
    let mit = std::fs::read_to_string(root.join("LICENSE-MIT")).expect("LICENSE-MIT");
    assert!(mit.starts_with("MIT License"), "{mit:.200}");
    assert!(mit.contains("Copyright (c) 2026 Vulkan Paint contributors"));
    assert!(mit.contains("Permission is hereby granted, free of charge"));
    assert!(mit.contains("THE SOFTWARE IS PROVIDED \"AS IS\""));
    assert!(mit.contains("WITHOUT WARRANTY OF ANY KIND"));
    assert!(
        mit.len() > 900,
        "MIT text looks truncated: {} bytes",
        mit.len()
    );

    let apache = std::fs::read_to_string(root.join("LICENSE-APACHE")).expect("LICENSE-APACHE");
    assert!(apache.contains("Apache License"));
    assert!(apache.contains("Version 2.0, January 2004"));
    assert!(apache.contains("http://www.apache.org/licenses/"));
    for section in [
        "1. Definitions",
        "2. Grant of Copyright License",
        "3. Grant of Patent License",
        "4. Redistribution",
        "5. Submission of Contributions",
        "7. Disclaimer of Warranty",
        "8. Limitation of Liability",
        "9. Accepting Warranty or Additional Liability",
        "END OF TERMS AND CONDITIONS",
    ] {
        assert!(apache.contains(section), "Apache text missing {section}");
    }
    assert!(
        apache.len() > 10_000,
        "Apache text looks truncated: {} bytes",
        apache.len()
    );
}

#[test]
fn third_party_readme_and_cargo_license_are_consistent() {
    let root = workspace_root();
    let third = std::fs::read_to_string(root.join("THIRD-PARTY.md")).expect("THIRD-PARTY.md");
    assert!(third.starts_with("# Third-Party Components"));
    assert!(third.contains("MIT OR Apache-2.0"));
    assert!(third.contains("LICENSE-MIT"));
    assert!(third.contains("LICENSE-APACHE"));
    for dependency in ["egui", "wgpu", "fontdue", "DejaVu", "jflib"] {
        assert!(
            third.to_lowercase().contains(&dependency.to_lowercase()),
            "THIRD-PARTY.md missing {dependency}"
        );
    }
    // README links to both license texts and the third-party overview.
    let readme = std::fs::read_to_string(root.join("README.md")).expect("README.md");
    assert!(readme.contains("MIT OR Apache-2.0"));
    assert!(readme.contains("LICENSE-MIT"));
    assert!(readme.contains("LICENSE-APACHE"));
    assert!(readme.contains("THIRD-PARTY.md"));
    // Cargo manifest declares the same SPDX expression.
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml");
    assert!(
        manifest
            .lines()
            .any(|line| line.trim() == "license = \"MIT OR Apache-2.0\""),
        "Cargo.toml license field missing/wrong"
    );
    // The legacy per-asset list is still present for the release layout.
    assert!(root.join("assets/LICENSES.txt").is_file());
}

#[test]
fn release_script_bundles_both_license_texts_and_third_party() {
    let root = workspace_root();
    let script = std::fs::read_to_string(root.join("scripts/package-release.sh")).expect("script");
    // Both license texts are copied explicitly (no single LICENSE fallback in
    // the normal path), and THIRD-PARTY.md is copied when present.
    assert!(script.contains("for license in LICENSE-MIT LICENSE-APACHE"));
    assert!(script.contains("install -m 0644 \"$REPO_ROOT/$license\" \"$STAGE/$license\""));
    assert!(script.contains("if [ -f \"$REPO_ROOT/THIRD-PARTY.md\" ]"));
    assert!(script.contains("\"$STAGE/THIRD-PARTY.md\""));
    // The old per-asset list is still installed for third-party details.
    assert!(script.contains("assets/LICENSES.txt"));
    // Run the real script (SKIP_BUILD) and check the produced tarball member
    // list contains the license files.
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
    for file in ["LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY.md"] {
        let path = stage.join(file);
        assert!(path.is_file(), "stage missing {file}");
        let reference = std::fs::read(root.join(file)).expect("source license");
        assert_eq!(
            std::fs::read(&path).expect("staged license"),
            reference,
            "staged {file} differs from source"
        );
    }
    // No synthesized single-LICENSE fallback when both texts exist.
    assert!(
        !stage.join("LICENSE").exists(),
        "unexpected LICENSE fallback"
    );
    // Tarball listing includes all three files.
    let archive = dist.join("vpaint-9.9.9-x86_64-linux.tar.gz");
    let listing = Command::new("tar")
        .args(["-tzf"])
        .arg(&archive)
        .output()
        .expect("tar list");
    assert!(listing.status.success());
    let listing = String::from_utf8_lossy(&listing.stdout);
    for file in ["LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY.md"] {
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

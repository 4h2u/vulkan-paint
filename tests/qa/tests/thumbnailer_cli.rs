//! QA for the `--thumbnail` CLI and the thumbnailer manifest (`task-312/313`).
//!
//! Builds the real `vpaint` binary, renders thumbnails from PNG/project/PDN
//! fixtures, checks size/aspect/alpha and the exit codes (0 success, 1 render
//! error, 2 usage error), and validates `packaging/vpaint.thumbnailer` plus the
//! install/uninstall paths in `scripts/install-local.sh`.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use vpaint_core::{Document, Point, Rgba8, Surface};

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
    assert!(candidate.is_file(), "expected {}", candidate.display());
    candidate
}

fn temp_dir(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "vpaint-qa-thumb-{tag}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// 40x20 document, RGB (10,20,30), left half alpha 255, right half alpha 0.
fn sample_document() -> Document {
    let mut doc = Document::new(40, 20);
    let mut surface = Surface::transparent(40, 20);
    for y in 0..20 {
        for x in 0..40 {
            let alpha = if x < 20 { 255 } else { 0 };
            surface.set(Point::new(x, y), Rgba8::new(10, 20, 30, alpha));
        }
    }
    doc.active_layer_mut().surface = surface;
    doc
}

fn run_thumbnail(input: &Path, output: &Path, size: &str) -> Output {
    Command::new(binary())
        .args(["--thumbnail"])
        .arg(input)
        .arg(output)
        .arg(size)
        .output()
        .expect("run vpaint --thumbnail")
}

fn load_size_and_alpha(path: &Path) -> (u32, u32, u8, u8) {
    let doc = vpaint_io::load_image(path).expect("load thumbnail");
    let composite = doc.composite();
    let left = composite.get(Point::new(2, 2)).map_or(0, |p| p.a);
    let right = composite
        .get(Point::new(composite.width() as i32 - 3, 2))
        .map_or(0, |p| p.a);
    (composite.width(), composite.height(), left, right)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn cli_renders_png_project_and_pdn_thumbnails() {
    let dir = temp_dir("formats");
    let png_in = dir.join("image.png");
    let project_in = dir.join("projekt.vpaint");
    let pdn_in = dir.join("image.pdn");
    vpaint_io::save_image(&sample_document(), &png_in).expect("save png");
    vpaint_io::save_project(&sample_document(), &project_in).expect("save project");
    vpaint_io::save_pdn(&sample_document(), &pdn_in).expect("save pdn");

    for (tag, input) in [("png", &png_in), ("project", &project_in), ("pdn", &pdn_in)] {
        let output = dir.join(format!("out-{tag}.png"));
        let result = run_thumbnail(input, &output, "32");
        assert!(
            result.status.success(),
            "{tag}: {:?}\nstderr: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(result.status.code(), Some(0));
        assert!(output.is_file(), "{tag}: output missing");
        let bytes = std::fs::read(&output).expect("read output");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{tag}: PNG header");
        // Aspect 2:1 preserved, longest side 32; alpha of the composite kept.
        let (width, height, left, right) = load_size_and_alpha(&output);
        assert_eq!((width, height), (32, 16), "{tag}: dimensions");
        assert_eq!(left, 255, "{tag}: left alpha");
        assert_eq!(right, 0, "{tag}: right alpha");
        // Inputs stay untouched.
        assert!(input.is_file(), "{tag}: input preserved");
    }
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn size_aspect_and_usage_errors() {
    let dir = temp_dir("errors");
    let input = dir.join("in.png");
    vpaint_io::save_image(&sample_document(), &input).expect("save png");
    // Allowed sizes and aspect preservation.
    for (size, expected) in [
        ("16", (16u32, 8u32)),
        ("64", (64, 32)),
        ("1024", (1024, 512)),
    ] {
        let output = dir.join(format!("out-{size}.png"));
        let result = run_thumbnail(&input, &output, size);
        assert!(result.status.success(), "size {size}");
        let (width, height, _, _) = load_size_and_alpha(&output);
        assert_eq!((width, height), expected, "size {size}");
    }
    // Usage errors exit code 2.
    for args in [
        vec!["--thumbnail", "in.png"],
        vec!["--thumbnail", "in.png", "out.png"],
        vec!["--thumbnail", "in.png", "out.png", "abc"],
        vec!["--thumbnail", "in.png", "out.png", "15"],
        vec!["--thumbnail", "in.png", "out.png", "1025"],
        vec!["--thumbnail", "in.png", "out.png", "64", "extra"],
        vec!["--thumbnail", "in.png", "out.png", "-1"],
        vec!["--thumbnail", "in.png", "out.png", "64", "--help"],
    ] {
        let result = Command::new(binary())
            .args(&args)
            .current_dir(&dir)
            .output()
            .expect("run usage error");
        assert_eq!(result.status.code(), Some(2), "args {args:?}");
        assert!(!result.stderr.is_empty(), "args {args:?}: stderr");
    }
    // Unknown option -> 2.
    let result = Command::new(binary())
        .args(["--definitely-unknown"])
        .output()
        .expect("unknown option");
    assert_eq!(result.status.code(), Some(2));
    // Render errors -> 1 (missing input, corrupt input, non-png output).
    let missing_out = dir.join("missing.png");
    let result = run_thumbnail(&dir.join("does-not-exist.png"), &missing_out, "32");
    assert_eq!(result.status.code(), Some(1));
    assert!(!missing_out.exists());
    let corrupt = dir.join("kaputt.png");
    std::fs::write(&corrupt, b"not a png").expect("write corrupt");
    let result = run_thumbnail(&corrupt, &dir.join("corrupt-out.png"), "32");
    assert_eq!(result.status.code(), Some(1));
    let result = run_thumbnail(&input, &dir.join("out.jpg"), "32");
    assert_eq!(result.status.code(), Some(1), "non-png output must fail");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("png"),
        "error mentions png"
    );
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn thumbnailer_manifest_and_install_paths() {
    let root = workspace_root();
    let manifest = std::fs::read_to_string(root.join("packaging/vpaint.thumbnailer"))
        .expect("read vpaint.thumbnailer");
    assert!(manifest.contains("[Thumbnailer Entry]"));
    assert!(manifest.contains("TryExec=vpaint"));
    assert!(manifest.contains("Exec=vpaint --thumbnail %i %o %s"));
    let mime = manifest
        .lines()
        .find_map(|line| line.strip_prefix("MimeType="))
        .expect("MimeType line");
    for expected in [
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
        "application/x-vpaint",
        "image/x-paintnet",
        "image/x-pdn",
    ] {
        assert!(
            mime.split(';').any(|entry| entry == expected),
            "missing {expected}"
        );
    }
    // `%i`/`%o`/`%s` placeholders and separate arguments, no shell string.
    assert!(!manifest.contains("sh -c"));
    assert!(!manifest.contains("; "));
    // Install path: $PREFIX/share/thumbnailers with mode 0644; uninstall removes it.
    let install = std::fs::read_to_string(root.join("scripts/install-local.sh")).expect("install");
    assert!(install.contains("packaging/vpaint.thumbnailer"));
    assert!(install.contains("share/thumbnailers"));
    assert!(install.contains("install -m 0644"));
    let uninstall =
        std::fs::read_to_string(root.join("scripts/uninstall-local.sh")).expect("uninstall");
    assert!(uninstall.contains("share/thumbnailers/vpaint.thumbnailer"));
    // Help lists the thumbnailer mode.
    let help = Command::new(binary())
        .arg("--help")
        .output()
        .expect("vpaint --help");
    assert!(help.status.success());
    assert!(
        String::from_utf8_lossy(&help.stdout).contains("--thumbnail <in> <out.png> <size>"),
        "help must document --thumbnail"
    );
}

#[test]
fn app_thumbnail_unit_tests_pass() {
    let root = workspace_root();
    let output = Command::new("cargo")
        .args([
            "test",
            "-p",
            "vpaint-app",
            "--target-dir",
            "target",
            "thumbnail",
        ])
        .current_dir(&root)
        .output()
        .expect("cargo test -p vpaint-app thumbnail");
    assert!(
        output.status.success(),
        "app thumbnail tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("test result: ok"), "{stdout}");
    assert!(
        !stdout.contains("0 passed"),
        "expected thumbnail tests:\n{stdout}"
    );
    // The parser rejects bad sizes (app unit test).
    assert!(stdout.contains("test result: ok"));
}

//! Optional JPEG XL support through the libjxl command line tools.
//!
//! JPEG XL is not part of the `image` crate feature set used here, so `.jxl`
//! files are converted with the external `djxl`/`cjxl` programs from
//! libjxl-tools:
//!
//! * Import: `djxl input.jxl <temp>.png`, then the regular PNG loader runs on the
//!   temporary file (so all dimension/byte limits and the RGBA8 conversion are
//!   shared). The document is named after the `.jxl` file stem.
//! * Export: the composite is written as a temporary PNG, encoded with
//!   `cjxl <png> <temp>.jxl -q 90`, then atomically renamed onto the target path.
//!
//! Temporary files live in the source (import) or target (export) directory so
//! they are on the same filesystem as the final file. They are removed on
//! success and on every error. Commands are spawned with argument vectors (no
//! shell), and a missing tool or a non-zero exit status becomes a structured
//! [`IoError`] instead of a panic.
//!
//! The format is optional: if the tools are not installed, only `.jxl` fails;
//! every other format keeps working unchanged.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use vpaint_core::Document;

use crate::error::IoError;
use crate::limits::validate_dimensions;

/// Program used to decode `.jxl` files.
const DJXL: &str = "djxl";
/// Program used to encode `.jxl` files.
const CJXL: &str = "cjxl";
/// JPEG XL quality for export (distance-based lossy VarDCT).
const JXL_QUALITY: u8 = 90;
/// Upper bound for a temporary file produced by a converter tool (1 GiB).
const MAX_TEMP_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// Longest stderr/stdout excerpt embedded in an error message.
const MAX_TOOL_MESSAGE_CHARS: usize = 400;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Converter programs (injectable for tests; production looks them up on PATH).
#[derive(Clone, Debug)]
struct JxlTools {
    djxl: String,
    cjxl: String,
}

impl Default for JxlTools {
    fn default() -> Self {
        Self {
            djxl: DJXL.to_owned(),
            cjxl: CJXL.to_owned(),
        }
    }
}

/// Whether `path` is a `.jxl` file (extension match, case-insensitive).
pub(crate) fn is_jxl_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("jxl"))
}

/// Load a `.jxl` file by converting it to a temporary PNG with `djxl`.
pub(crate) fn load_jxl(path: &Path) -> anyhow::Result<Document> {
    load_jxl_with(path, &JxlTools::default())
}

/// Save the document composite as `.jxl` via a temporary PNG and `cjxl`.
pub(crate) fn save_jxl(doc: &Document, path: &Path) -> anyhow::Result<()> {
    save_jxl_with(doc, path, &JxlTools::default())
}

fn load_jxl_with(path: &Path, tools: &JxlTools) -> anyhow::Result<Document> {
    // Same directory as the source so the temp file shares permissions/disk.
    let temp_png = TempPath::reserve(target_directory(path), "load", "png");
    let _ = fs::remove_file(temp_png.path());

    run_tool(
        &tools.djxl,
        &[path.as_os_str(), temp_png.path().as_os_str()],
        path,
    )?;

    let metadata =
        fs::metadata(temp_png.path()).map_err(|source| IoError::ExternalToolOutputMissing {
            tool: tools.djxl.clone(),
            path: temp_png.path().to_path_buf(),
            source,
        })?;
    if metadata.len() > MAX_TEMP_FILE_BYTES {
        return Err(IoError::ExternalToolOutputTooLarge {
            path: temp_png.path().to_path_buf(),
            bytes: metadata.len(),
            max: MAX_TEMP_FILE_BYTES,
        }
        .into());
    }

    // The existing PNG path enforces dimensions/byte budget and converts to RGBA8.
    let mut document = crate::image_io::load_image(temp_png.path())?;
    document.name = crate::image_io::document_name(path);
    Ok(document)
}

fn save_jxl_with(doc: &Document, path: &Path, tools: &JxlTools) -> anyhow::Result<()> {
    validate_dimensions(doc.width(), doc.height())?;

    let composite = doc.composite();
    let png = crate::image_io::encode_png(&composite).map_err(|source| IoError::EncodeImage {
        path: path.to_path_buf(),
        source,
    })?;

    let parent = target_directory(path);
    let temp_png = TempPath::reserve(parent, "save", "png");
    fs::write(temp_png.path(), &png).map_err(|source| IoError::WriteFile {
        path: temp_png.path().to_path_buf(),
        source,
    })?;

    // Keep the encoded JXL next to the target so the final rename stays atomic.
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("output");
    let temp_jxl = TempPath::reserve(parent, stem, "jxl");
    let _ = fs::remove_file(temp_jxl.path());

    let quality = JXL_QUALITY.to_string();
    run_tool(
        &tools.cjxl,
        &[
            temp_png.path().as_os_str(),
            temp_jxl.path().as_os_str(),
            OsStr::new("-q"),
            OsStr::new(&quality),
        ],
        path,
    )?;

    let metadata =
        fs::metadata(temp_jxl.path()).map_err(|source| IoError::ExternalToolOutputMissing {
            tool: tools.cjxl.clone(),
            path: temp_jxl.path().to_path_buf(),
            source,
        })?;
    if metadata.len() == 0 {
        return Err(IoError::ExternalToolFailed {
            tool: tools.cjxl.clone(),
            path: path.to_path_buf(),
            status: "exit 0".to_owned(),
            stderr: "encoder produced an empty file".to_owned(),
        }
        .into());
    }

    fs::rename(temp_jxl.path(), path).map_err(|source| IoError::WriteFile {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn target_directory(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

fn run_tool(program: &str, args: &[&OsStr], path: &Path) -> Result<(), IoError> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                IoError::ExternalToolNotFound {
                    tool: program.to_owned(),
                    source,
                }
            } else {
                IoError::ExternalToolFailed {
                    tool: program.to_owned(),
                    path: path.to_path_buf(),
                    status: "could not be started".to_owned(),
                    stderr: source.to_string(),
                }
            }
        })?;

    if output.status.success() {
        return Ok(());
    }

    let status = output
        .status
        .code()
        .map(|code| format!("exit code {code}"))
        .unwrap_or_else(|| "terminated by signal".to_owned());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    Err(IoError::ExternalToolFailed {
        tool: program.to_owned(),
        path: path.to_path_buf(),
        status,
        stderr: short_message(&detail),
    })
}

fn short_message(text: &str) -> String {
    let cleaned = text.trim();
    if cleaned.chars().count() <= MAX_TOOL_MESSAGE_CHARS {
        return cleaned.to_owned();
    }
    let mut shortened: String = cleaned.chars().take(MAX_TOOL_MESSAGE_CHARS).collect();
    shortened.push('…');
    shortened
}

/// A temporary file that is removed when dropped (on success and on every error
/// path). The path is reserved up front; the file itself is created by us or by
/// the converter tool.
struct TempPath {
    path: PathBuf,
}

impl TempPath {
    fn reserve(dir: &Path, tag: &str, extension: &str) -> Self {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(
            ".vpaint-jxl-{tag}.{}.{unique}.{extension}",
            std::process::id()
        ));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use vpaint_core::{Point, Rgba8, Surface};

    use super::*;
    use crate::testutil::{TestDir, pixel_document, png_bytes};

    fn tools_available() -> bool {
        let available = |tool: &str| {
            Command::new(tool)
                .arg("--version")
                .output()
                .map(|output| output.status.success())
                .unwrap_or(false)
        };
        available(DJXL) && available(CJXL)
    }

    fn injected_tools(djxl: &str, cjxl: &str) -> JxlTools {
        JxlTools {
            djxl: djxl.to_owned(),
            cjxl: cjxl.to_owned(),
        }
    }

    /// Assert the work directory contains exactly `expected` entries; this also
    /// proves that no temporary file was left behind.
    fn assert_dir_entries(work: &TestDir, expected: &[&str]) {
        let mut entries: Vec<String> = fs::read_dir(work.path())
            .expect("read work dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        entries.sort();
        let mut expected: Vec<String> = expected.iter().map(|name| (*name).to_owned()).collect();
        expected.sort();
        assert_eq!(entries, expected, "unexpected directory contents");
    }

    fn io_error(error: anyhow::Error) -> IoError {
        match error.downcast::<IoError>() {
            Ok(io) => io,
            Err(other) => panic!("expected IoError, got: {other:?}"),
        }
    }

    /// Write an executable shell script used as a fake converter tool.
    #[cfg(unix)]
    fn tool_script(dir: &TestDir, name: &str, body: &str) -> String {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt;

        let path = dir.file(name);
        // Write and fsync with an explicit handle, then drop it before chmod/exec:
        // a write handle that is still open makes execve fail with ETXTBSY.
        {
            let mut file = fs::File::create(&path).expect("create tool script");
            file.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
                .expect("write tool script");
            file.sync_all().expect("sync tool script");
        }
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
        // Best effort: touch the file once more so the kernel has fully released
        // the write-open before the first exec attempt.
        drop(fs::File::open(&path).expect("reopen tool script"));
        path.display().to_string()
    }

    fn jxl_magic(bytes: &[u8]) -> bool {
        // Bare codestream (FF 0A) or ISO-BMFF container (length + "JXL " + 0D 0A 87 0A).
        bytes.starts_with(&[0xff, 0x0a])
            || (bytes.len() >= 12
                && bytes[4..8] == *b"JXL "
                && bytes[8..12] == [0x0d, 0x0a, 0x87, 0x0a])
    }

    /// Whether an error is the transient `ETXTBSY`/`ExecutableFileBusy` spawn
    /// failure that can occur right after writing an executable file.
    #[cfg(unix)]
    fn is_etxtbsy(error: &anyhow::Error) -> bool {
        matches!(
            error.downcast_ref::<IoError>(),
            Some(IoError::ExternalToolFailed { status, stderr, .. })
                if status == "could not be started"
                    && (stderr.contains("Text file busy") || stderr.contains("os error 26"))
        )
    }

    /// Retry a test operation while a freshly written fake tool is still briefly
    /// reported as busy (`ETXTBSY`). Only tests retry; the production path stays a
    /// single spawn.
    #[cfg(unix)]
    fn retry_busy<T>(mut operation: impl FnMut() -> anyhow::Result<T>) -> anyhow::Result<T> {
        const MAX_ATTEMPTS: u32 = 10;
        let mut attempt = 0;
        loop {
            attempt += 1;
            match operation() {
                Ok(value) => return Ok(value),
                Err(error) if is_etxtbsy(&error) && attempt < MAX_ATTEMPTS => {
                    std::thread::sleep(std::time::Duration::from_millis(5 * u64::from(attempt)));
                }
                Err(error) => return Err(error),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn busy_error_detection() {
        let busy = std::io::Error::from_raw_os_error(26);
        assert_eq!(
            busy.kind(),
            std::io::ErrorKind::ExecutableFileBusy,
            "ETXTBSY maps to ExecutableFileBusy"
        );
        let error = anyhow::Error::from(IoError::ExternalToolFailed {
            tool: "tool".to_owned(),
            path: PathBuf::from("out.jxl"),
            status: "could not be started".to_owned(),
            stderr: busy.to_string(),
        });
        assert!(is_etxtbsy(&error), "stderr: {error}");

        let other = anyhow::Error::from(IoError::ExternalToolNotFound {
            tool: "tool".to_owned(),
            source: std::io::Error::from(std::io::ErrorKind::NotFound),
        });
        assert!(!is_etxtbsy(&other));
    }

    /// Regression test for the QA flake: an executable that is still open for
    /// writing fails with `ETXTBSY` on the first spawn attempts; the test helper
    /// must retry until it succeeds.
    #[cfg(unix)]
    #[test]
    fn test_retry_helper_recovers_from_etxtbsy() {
        let dir = TestDir::new("jxl-etxtbsy");
        let script = tool_script(&dir, "busy.sh", "echo ok");

        // Hold a write handle while the command starts; execve reports ETXTBSY
        // until the handle is closed.
        let writer = fs::OpenOptions::new()
            .write(true)
            .open(&script)
            .expect("open script for writing");
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(writer);
        });

        retry_busy(|| run_tool(&script, &[], Path::new("busy.sh")).map_err(anyhow::Error::from))
            .expect("retry helper must recover from ETXTBSY");
        releaser.join().expect("join releaser");
    }

    #[test]
    fn jxl_extension_detection() {
        assert!(is_jxl_path(Path::new("image.jxl")));
        assert!(is_jxl_path(Path::new("IMAGE.JXL")));
        assert!(is_jxl_path(Path::new("/tmp/a.b.jxl")));
        assert!(!is_jxl_path(Path::new("image.png")));
        assert!(!is_jxl_path(Path::new("image.jxlx")));
        assert!(!is_jxl_path(Path::new("jxl")));
    }

    #[test]
    fn missing_djxl_is_reported_and_temp_is_cleaned() {
        let work = TestDir::new("jxl-missing-djxl");
        let source = work.file("broken.jxl");
        fs::write(&source, b"not a jxl").expect("write");
        let tools = injected_tools("vpaint-djxl-does-not-exist-xyz", CJXL);

        let error = load_jxl_with(&source, &tools).expect_err("must fail");
        match io_error(error) {
            IoError::ExternalToolNotFound { tool, .. } => {
                assert_eq!(tool, "vpaint-djxl-does-not-exist-xyz");
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert_dir_entries(&work, &["broken.jxl"]);
    }

    #[test]
    fn missing_cjxl_is_reported_and_temp_is_cleaned() {
        let work = TestDir::new("jxl-missing-cjxl");
        let target = work.file("out.jxl");
        let tools = injected_tools(DJXL, "vpaint-cjxl-does-not-exist-xyz");

        let error = save_jxl_with(&pixel_document("x"), &target, &tools).expect_err("must fail");
        match io_error(error) {
            IoError::ExternalToolNotFound { tool, .. } => {
                assert_eq!(tool, "vpaint-cjxl-does-not-exist-xyz");
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!target.exists(), "no target file on error");
        assert_dir_entries(&work, &[]);
    }

    #[cfg(unix)]
    #[test]
    fn failed_tool_reports_status_and_stderr() {
        let work = TestDir::new("jxl-failed-tool");
        let scripts = TestDir::new("jxl-failed-tool-scripts");
        let cjxl = tool_script(&scripts, "fail.sh", "echo boom >&2\nexit 3");
        let target = work.file("out.jxl");
        let tools = injected_tools(DJXL, &cjxl);

        let error = retry_busy(|| save_jxl_with(&pixel_document("x"), &target, &tools))
            .expect_err("must fail");
        match io_error(error) {
            IoError::ExternalToolFailed {
                tool,
                status,
                stderr,
                ..
            } => {
                assert!(tool.ends_with("fail.sh"), "tool: {tool}");
                assert!(status.contains('3'), "status: {status}");
                assert!(stderr.contains("boom"), "stderr: {stderr}");
            }
            other => panic!("unexpected error: {other:?}"),
        }
        assert!(!target.exists());
        assert_dir_entries(&work, &[]);
    }

    #[cfg(unix)]
    #[test]
    fn tool_without_output_is_reported() {
        let work = TestDir::new("jxl-no-output");
        let scripts = TestDir::new("jxl-no-output-scripts");
        let cjxl = tool_script(&scripts, "noop.sh", "exit 0");
        let target = work.file("out.jxl");
        let tools = injected_tools(DJXL, &cjxl);

        let error = retry_busy(|| save_jxl_with(&pixel_document("x"), &target, &tools))
            .expect_err("must fail");
        assert!(
            matches!(io_error(error), IoError::ExternalToolOutputMissing { .. }),
            "expected missing output error"
        );
        assert!(!target.exists());
        assert_dir_entries(&work, &[]);
    }

    #[cfg(unix)]
    #[test]
    fn successful_export_uses_temp_files_and_atomic_rename() {
        let work = TestDir::new("jxl-export-ok");
        let scripts = TestDir::new("jxl-export-ok-scripts");
        let cjxl = tool_script(&scripts, "copy.sh", "cp \"$1\" \"$2\"");
        let target = work.file("out.jxl");
        let tools = injected_tools(DJXL, &cjxl);
        let doc = pixel_document("export");

        retry_busy(|| save_jxl_with(&doc, &target, &tools)).expect("export");
        let encoded = fs::read(&target).expect("read target");
        // The fake encoder copies the temporary PNG, so the payload must be the
        // exact PNG the crate encoded for the composite.
        let expected = crate::image_io::encode_png(&doc.composite()).expect("encode png");
        assert_eq!(encoded, expected);
        assert_dir_entries(&work, &["out.jxl"]);

        // Overwrite works and leaves a single target file behind.
        retry_busy(|| save_jxl_with(&doc, &target, &tools)).expect("overwrite");
        assert_dir_entries(&work, &["out.jxl"]);
    }

    #[cfg(unix)]
    #[test]
    fn successful_import_uses_the_png_loader_and_cleans_up() {
        let work = TestDir::new("jxl-import-ok");
        let scripts = TestDir::new("jxl-import-ok-scripts");
        let djxl = tool_script(&scripts, "copy.sh", "cp \"$1\" \"$2\"");
        let source = work.file("source.jxl");
        let expected = pixel_document("source");
        fs::write(&source, png_bytes(&expected.composite())).expect("write fake jxl");
        let tools = injected_tools(&djxl, CJXL);

        let loaded = retry_busy(|| load_jxl_with(&source, &tools)).expect("import");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_eq!(loaded.name, "source");
        assert_eq!(loaded.layers()[0].surface, expected.layers()[0].surface);
        assert_dir_entries(&work, &["source.jxl"]);
    }

    #[test]
    fn public_load_image_reports_jxl_failure_without_panic() {
        let work = TestDir::new("jxl-public");
        let path = work.file("broken.jxl");
        fs::write(&path, b"definitely not a jxl file").expect("write");

        let error = crate::load_image(&path).expect_err("must fail");
        let io = io_error(error);
        assert!(
            matches!(
                io,
                IoError::ExternalToolNotFound { .. } | IoError::ExternalToolFailed { .. }
            ),
            "unexpected error: {io:?}"
        );
    }

    #[test]
    fn jxl_roundtrip_with_installed_tools() {
        if !tools_available() {
            eprintln!("skipping JXL roundtrip: djxl/cjxl not installed (libjxl-tools)");
            return;
        }

        let dir = TestDir::new("jxl-roundtrip");
        let path = dir.file("roundtrip.jxl");
        // Smooth gradients keep q90 ringing low; sharp 4x3 checkerboards are a
        // worst case for VarDCT chroma and not representative for pixel tests.
        let width = 64usize;
        let height = 64usize;
        let pixels = (0..width * height)
            .map(|index| {
                let x = index % width;
                let y = index / width;
                Rgba8::opaque((x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8)
            })
            .collect::<Vec<_>>();
        let surface = Surface::from_pixels(width as u32, height as u32, pixels).expect("surface");
        let doc = Document::from_surface(surface.clone(), "roundtrip");

        crate::save_image(&doc, &path).expect("save jxl");
        let bytes = fs::read(&path).expect("read jxl");
        assert!(bytes.len() > 8);
        assert!(
            jxl_magic(&bytes),
            "unexpected JXL magic: {:02x?}",
            &bytes[..12]
        );

        let loaded = crate::load_image(&path).expect("load jxl");
        assert_eq!((loaded.width(), loaded.height()), (64, 64));
        assert_eq!(loaded.name, "roundtrip");

        let decoded = &loaded.layers()[0].surface;
        let mut total_delta = 0u64;
        let mut max_delta = 0u8;
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let point = Point::new(x, y);
                let actual = decoded.get(point).expect("pixel");
                let expected = surface.get(point).expect("pixel");
                assert_eq!(actual.a, 255, "opaque JXL alpha at {point:?}");
                for (actual, expected) in [
                    (actual.r, expected.r),
                    (actual.g, expected.g),
                    (actual.b, expected.b),
                ] {
                    let delta = actual.abs_diff(expected);
                    max_delta = max_delta.max(delta);
                    total_delta += u64::from(delta);
                }
            }
        }
        // q90 VarDCT is lossy: allow small per-pixel ringing at the image border
        // but require an overall faithful gradient.
        assert!(max_delta <= 32, "q90 max channel delta {max_delta}");
        let mean_delta = total_delta as f64 / (width * height * 3) as f64;
        assert!(mean_delta <= 6.0, "q90 mean channel delta {mean_delta:.3}");

        // Temporary files lived next to the target; none may remain.
        assert_dir_entries(&dir, &["roundtrip.jxl"]);
    }

    #[test]
    fn transparent_document_roundtrip_keeps_alpha() {
        if !tools_available() {
            eprintln!("skipping JXL alpha roundtrip: djxl/cjxl not installed");
            return;
        }

        let dir = TestDir::new("jxl-alpha");
        let path = dir.file("alpha.jxl");
        let surface = Surface::from_pixels(
            2,
            2,
            vec![
                Rgba8::TRANSPARENT,
                Rgba8::opaque(200, 60, 30),
                Rgba8::new(10, 20, 30, 128),
                Rgba8::new(0, 0, 0, 1),
            ],
        )
        .expect("surface");
        let doc = Document::from_surface(surface, "alpha");
        crate::save_image(&doc, &path).expect("save jxl");
        let loaded = crate::load_image(&path).expect("load jxl");

        let decoded = &loaded.layers()[0].surface;
        for (index, expected_alpha) in [0u8, 255, 128, 1].iter().enumerate() {
            let point = Point::new((index % 2) as i32, (index / 2) as i32);
            assert_eq!(
                decoded.get(point).expect("pixel").a,
                *expected_alpha,
                "alpha at {point:?}"
            );
        }
    }
}

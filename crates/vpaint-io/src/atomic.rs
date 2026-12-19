//! Durable, atomic file replacement: write a sibling temp file, flush it to
//! disk and rename it over the destination.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `path` atomically.
///
/// The temp file lives in the destination directory so the final `rename` stays
/// on one filesystem. On any error the temp file is removed again.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "target path has no file name component",
        )
    })?;
    let target_permissions = fs::metadata(path)
        .ok()
        .map(|metadata| metadata.permissions());

    let mut last_collision = None;
    for _ in 0..16 {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_name = format!(
            ".{}.{}.{}.tmp",
            file_name.to_string_lossy(),
            std::process::id(),
            unique
        );
        let temp_path = parent.join(temp_name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temp_path) {
            Ok(file) => return finish(temp_path, path, file, bytes, target_permissions),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_collision = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_collision.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create a unique temp file",
        )
    }))
}

fn finish(
    temp_path: PathBuf,
    target: &Path,
    mut file: File,
    bytes: &[u8],
    target_permissions: Option<fs::Permissions>,
) -> io::Result<()> {
    let result = (|| {
        file.write_all(bytes)?;
        if let Some(permissions) = target_permissions {
            fs::set_permissions(&temp_path, permissions)?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
        return result;
    }
    // Best effort: persist the directory entry across a crash too.
    if let Some(parent) = target.parent() {
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TestDir;

    #[test]
    fn writes_and_replaces_files() {
        let dir = TestDir::new("atomic");
        let path = dir.file("data.bin");

        write_atomic(&path, b"first").expect("first write");
        assert_eq!(fs::read(&path).expect("read first"), b"first");

        write_atomic(&path, b"second").expect("second write");
        assert_eq!(fs::read(&path).expect("read second"), b"second");

        let names: Vec<_> = fs::read_dir(dir.path())
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(names.len(), 1, "no temp file may be left behind: {names:?}");
    }

    #[test]
    fn missing_parent_directory_reports_error() {
        let dir = TestDir::new("atomic-missing");
        let path = dir.path().join("nope").join("data.bin");
        let error = write_atomic(&path, b"x").expect_err("must fail");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn preserves_restrictive_permissions_and_creates_private_temp_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new("atomic-permissions");
        let path = dir.file("private.bin");
        write_atomic(&path, b"first").expect("first");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
        write_atomic(&path, b"second").expect("second");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

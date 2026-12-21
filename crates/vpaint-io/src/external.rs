//! Shared plumbing for optional external converter tools (`djxl`/`cjxl`,
//! `avifenc`).
//!
//! These formats are not covered by the `image` crate features enabled here, so
//! they are converted by command line programs:
//!
//! * Commands are always spawned with an argument vector ([`std::process::Command`]),
//!   never through a shell, so file names cannot be interpreted as shell syntax.
//! * Temporary files live in the source (import) or target (export) directory so
//!   they are on the same filesystem as the final file, and they are removed on
//!   success and on every error ([`TempPath`]).
//! * A missing tool, a non-zero exit status or a missing/implausible output file
//!   becomes a structured [`IoError`] instead of a panic.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::IoError;

/// Upper bound for a temporary file produced by a converter tool (1 GiB).
pub(crate) const MAX_TEMP_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// Longest stderr/stdout excerpt embedded in an error message.
const MAX_TOOL_MESSAGE_CHARS: usize = 400;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The directory a file lives in (`"."` for bare relative paths).
pub(crate) fn target_directory(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// Run a converter program and wait for it to finish.
///
/// `path` is the user-visible file being imported/exported and is only used for
/// error context.
pub(crate) fn run_tool(program: &str, args: &[&OsStr], path: &Path) -> Result<(), IoError> {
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

/// Verify that a tool produced a usable, non-empty output file and return its
/// size in bytes.
pub(crate) fn require_tool_output(tool: &str, temp_path: &Path) -> Result<u64, IoError> {
    let metadata =
        fs::symlink_metadata(temp_path).map_err(|source| IoError::ExternalToolOutputMissing {
            tool: tool.to_owned(),
            path: temp_path.to_path_buf(),
            source,
        })?;
    if metadata.len() > MAX_TEMP_FILE_BYTES {
        return Err(IoError::ExternalToolOutputTooLarge {
            path: temp_path.to_path_buf(),
            bytes: metadata.len(),
            max: MAX_TEMP_FILE_BYTES,
        });
    }
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(IoError::ExternalToolFailed {
            tool: tool.to_owned(),
            path: temp_path.to_path_buf(),
            status: "invalid output".to_owned(),
            stderr: "converter output is not a regular file".to_owned(),
        });
    }
    if metadata.len() == 0 {
        return Err(IoError::ExternalToolFailed {
            tool: tool.to_owned(),
            path: temp_path.to_path_buf(),
            status: "exit 0".to_owned(),
            stderr: "converter produced an empty file".to_owned(),
        });
    }
    Ok(metadata.len())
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
/// path). The path is reserved up front; the file itself is created by the
/// caller or by the converter tool.
pub(crate) struct TempPath {
    path: PathBuf,
    directory: PathBuf,
}

impl TempPath {
    pub(crate) fn reserve(dir: &Path, tag: &str, extension: &str) -> std::io::Result<Self> {
        for _ in 0..16 {
            let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let directory = dir.join(format!(
                ".vpaint-tool-{tag}.{}.{unique}.d",
                std::process::id()
            ));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        path: directory.join(format!("output.{extension}")),
                        directory,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not create a private tool directory",
        ))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    #[cfg(test)]
    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn private_tool_directory_and_symlink_output_are_safe() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = crate::testutil::TestDir::new("secure-tool-output");
        let temp = TempPath::reserve(dir.path(), "test", "png").expect("temp");
        assert_eq!(
            fs::symlink_metadata(temp.directory())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let victim = dir.file("victim");
        fs::write(&victim, b"keep").unwrap();
        symlink(&victim, temp.path()).unwrap();
        assert!(require_tool_output("test", temp.path()).is_err());
        assert_eq!(fs::read(victim).unwrap(), b"keep");
    }
}

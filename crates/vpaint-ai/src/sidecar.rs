//! External neural sidecar. Argument vector only — never a shell.
//!
//! The process may open its own Vulkan device (ncnn, a future ONNX runner).
//! It is not given the eframe `wgpu::Device`, a URL, or a download command.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::EffectKind;

const MAX_ARGS: usize = 64;
const MAX_ARG_CHARS: usize = 4096;
const MAX_OUTPUT_BYTES: u64 = 256 * 1024 * 1024;

const DOWNLOADERS: &[&str] = &[
    "curl", "wget", "cargo", "pip", "pip3", "uv", "git", "aria2c",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarRequest {
    pub program: String,
    pub args: Vec<String>,
    pub timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidecarOutput {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SidecarError {
    #[error("neural backend is off; no process was started")]
    Disabled,
    #[error("sidecar program does not match the configured backend")]
    ProgramMismatch,
    #[error("{0}")]
    Rejected(String),
    #[error("could not start {program}: {detail}")]
    Start { program: String, detail: String },
    #[error("{program} failed ({status}): {detail}")]
    Failed {
        program: String,
        status: String,
        detail: String,
    },
    #[error("{program} timed out after {seconds}s")]
    Timeout { program: String, seconds: u64 },
    #[error("sidecar cancelled")]
    Cancelled,
    #[error("sidecar output is missing or unusable: {0}")]
    Output(String),
}

pub fn validate_program(program: &str) -> Result<(), SidecarError> {
    let program = program.trim();
    if program.is_empty() {
        return Err(SidecarError::Rejected(
            "set a local sidecar program; nothing is downloaded".to_owned(),
        ));
    }
    if program.contains('\0')
        || program.chars().any(|c| {
            c.is_whitespace() || matches!(c, ';' | '|' | '&' | '$' | '`' | '>' | '<' | '\n')
        })
    {
        return Err(SidecarError::Rejected(
            "program must be an executable name or path, not a shell command".to_owned(),
        ));
    }
    let file_name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    if DOWNLOADERS.iter().any(|denied| *denied == file_name) {
        return Err(SidecarError::Rejected(format!(
            "{file_name} is not a sidecar; weights are never downloaded"
        )));
    }
    Ok(())
}

fn reject_remote(value: &str) -> Result<(), SidecarError> {
    let lower = value.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file://")
    {
        return Err(SidecarError::Rejected(
            "model and image paths must be local files, not URLs".to_owned(),
        ));
    }
    if value.contains('\0') {
        return Err(SidecarError::Rejected("argument contains NUL".to_owned()));
    }
    if value.chars().count() > MAX_ARG_CHARS {
        return Err(SidecarError::Rejected("argument is too long".to_owned()));
    }
    Ok(())
}

/// argv for a future effect wrapper. The wrapper is not shipped.
pub fn effect_sidecar_args(
    effect: EffectKind,
    input: &Path,
    output: &Path,
    model: &Path,
    mask: Option<&Path>,
) -> Result<Vec<String>, SidecarError> {
    for path in [input, output, model] {
        reject_remote(&path.display().to_string())?;
    }
    if let Some(mask) = mask {
        reject_remote(&mask.display().to_string())?;
    }
    if input.as_os_str().is_empty() || output.as_os_str().is_empty() || model.as_os_str().is_empty()
    {
        return Err(SidecarError::Rejected(
            "input, output and a local model path are required".to_owned(),
        ));
    }
    if input == output {
        return Err(SidecarError::Rejected(
            "output path must differ from the input".to_owned(),
        ));
    }
    let mut args = vec![
        "--effect".to_owned(),
        effect.as_str().to_owned(),
        "--input".to_owned(),
        input.display().to_string(),
        "--output".to_owned(),
        output.display().to_string(),
        "--model".to_owned(),
        model.display().to_string(),
    ];
    if let Some(mask) = mask {
        args.push("--mask".to_owned());
        args.push(mask.display().to_string());
    }
    Ok(args)
}

/// Documented argv for the optional Real-ESRGAN ncnn Vulkan binary.
/// Scale is only 2, 3 or 4, matching upstream. This does not launch it.
pub fn realesrgan_ncnn_argv(
    input: &Path,
    output: &Path,
    model_name: &str,
    scale: u8,
) -> Result<Vec<String>, SidecarError> {
    reject_remote(&input.display().to_string())?;
    reject_remote(&output.display().to_string())?;
    reject_remote(model_name)?;
    if !matches!(scale, 2 | 3 | 4) {
        return Err(SidecarError::Rejected(
            "ncnn upscale scale must be 2, 3 or 4".to_owned(),
        ));
    }
    if model_name.is_empty() || model_name.chars().any(|c| c.is_whitespace()) {
        return Err(SidecarError::Rejected(
            "model name must be a local ncnn model id, not a URL or a sentence".to_owned(),
        ));
    }
    Ok(vec![
        "-i".to_owned(),
        input.display().to_string(),
        "-o".to_owned(),
        output.display().to_string(),
        "-n".to_owned(),
        model_name.to_owned(),
        "-s".to_owned(),
        scale.to_string(),
    ])
}

pub fn run_sidecar(request: &SidecarRequest) -> Result<SidecarOutput, SidecarError> {
    run_sidecar_cancel(request, None)
}

pub fn run_sidecar_cancel(
    request: &SidecarRequest,
    cancel: Option<&AtomicBool>,
) -> Result<SidecarOutput, SidecarError> {
    validate_program(&request.program)?;
    if request.args.len() > MAX_ARGS {
        return Err(SidecarError::Rejected("too many arguments".to_owned()));
    }
    for arg in &request.args {
        reject_remote(arg)?;
    }
    if request.timeout.is_zero() {
        return Err(SidecarError::Rejected(
            "timeout must be non-zero".to_owned(),
        ));
    }
    let output_path = output_path_from_args(&request.args)?;

    let mut child = Command::new(request.program.trim())
        .args(&request.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| SidecarError::Start {
            program: request.program.clone(),
            detail: error.to_string(),
        })?;
    let stderr = child.stderr.take();
    let stderr_log = thread::spawn(move || drain(stderr));
    let started = Instant::now();
    let status = loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SidecarError::Cancelled);
        }
        if started.elapsed() > request.timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SidecarError::Timeout {
                program: request.program.clone(),
                seconds: request.timeout.as_secs(),
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                let _ = child.kill();
                return Err(SidecarError::Failed {
                    program: request.program.clone(),
                    status: "wait failed".to_owned(),
                    detail: error.to_string(),
                });
            }
        }
    };
    let detail = stderr_log.join().unwrap_or_default();
    if !status.success() {
        let code = status
            .code()
            .map(|code| format!("exit {code}"))
            .unwrap_or_else(|| "signal".to_owned());
        return Err(SidecarError::Failed {
            program: request.program.clone(),
            status: code,
            detail,
        });
    }
    inspect_output(&output_path)
}

fn output_path_from_args(args: &[String]) -> Result<PathBuf, SidecarError> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--output" || arg == "-o" {
            let path = iter.next().ok_or_else(|| {
                SidecarError::Rejected("output flag is missing its path".to_owned())
            })?;
            return Ok(PathBuf::from(path));
        }
    }
    Err(SidecarError::Rejected(
        "sidecar args must include --output or -o".to_owned(),
    ))
}

fn inspect_output(path: &Path) -> Result<SidecarOutput, SidecarError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| SidecarError::Output(format!("{} ({error})", path.display())))?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(SidecarError::Output(
            "output is not a regular file".to_owned(),
        ));
    }
    if metadata.len() == 0 {
        return Err(SidecarError::Output("output is empty".to_owned()));
    }
    if metadata.len() > MAX_OUTPUT_BYTES {
        return Err(SidecarError::Output(format!(
            "output is {} bytes, over the {} byte cap",
            metadata.len(),
            MAX_OUTPUT_BYTES
        )));
    }
    Ok(SidecarOutput {
        path: path.to_path_buf(),
        bytes: metadata.len(),
    })
}

fn drain(pipe: Option<std::process::ChildStderr>) -> String {
    let Some(pipe) = pipe else {
        return String::new();
    };
    let mut text = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::BufReader::new(pipe), &mut text);
    if text.chars().count() > 400 {
        text.chars().take(400).collect()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vpaint-ai-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rejects_shell_strings_urls_and_downloaders() {
        assert!(validate_program("").is_err());
        assert!(validate_program("sh -c echo").is_err());
        assert!(validate_program("curl").is_err());
        assert!(validate_program("/usr/bin/wget").is_err());
        assert!(validate_program("realesrgan-ncnn-vulkan").is_ok());
        assert!(
            effect_sidecar_args(
                EffectKind::Inpaint,
                Path::new("https://example.invalid/in.png"),
                Path::new("out.png"),
                Path::new("model.onnx"),
                None,
            )
            .is_err()
        );
        assert!(realesrgan_ncnn_argv(Path::new("in.png"), Path::new("out.png"), "m", 8).is_err());
    }

    #[test]
    fn effect_argv_is_a_vector_not_a_shell_line() {
        let args = effect_sidecar_args(
            EffectKind::Matte,
            Path::new("in.png"),
            Path::new("out.png"),
            Path::new("model.onnx"),
            Some(Path::new("mask.png")),
        )
        .unwrap();
        assert_eq!(
            args,
            [
                "--effect",
                "matte",
                "--input",
                "in.png",
                "--output",
                "out.png",
                "--model",
                "model.onnx",
                "--mask",
                "mask.png",
            ]
        );
        assert!(args.iter().all(|arg| !arg.contains(';')));
    }

    #[test]
    fn ncnn_argv_matches_upstream_flags_and_does_not_fetch() {
        let args = realesrgan_ncnn_argv(
            Path::new("in.png"),
            Path::new("out.png"),
            "realesrgan-x4plus-anime",
            4,
        )
        .unwrap();
        assert_eq!(
            args,
            [
                "-i",
                "in.png",
                "-o",
                "out.png",
                "-n",
                "realesrgan-x4plus-anime",
                "-s",
                "4"
            ]
        );
        assert!(args.iter().all(|arg| !arg.contains("http")));
    }

    #[test]
    fn missing_program_is_an_error_not_a_panic() {
        let dir = temp_dir();
        let output = dir.join("out.bin");
        let request = SidecarRequest {
            program: dir.join("missing-sidecar").display().to_string(),
            args: vec!["--output".to_owned(), output.display().to_string()],
            timeout: Duration::from_secs(2),
        };
        let error = run_sidecar(&request).unwrap_err();
        assert!(matches!(error, SidecarError::Start { .. }), "{error}");
        let _ = fs::remove_dir_all(dir);
    }

    fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions).unwrap();
        }
        path
    }

    #[test]
    fn timeout_kills_a_sleeping_process() {
        let dir = temp_dir();
        let output = dir.join("out.bin");
        let script = write_script(&dir, "sleep-sidecar", "#!/bin/sh\nsleep 30\n");
        let request = SidecarRequest {
            program: script.display().to_string(),
            args: vec!["--output".to_owned(), output.display().to_string()],
            timeout: Duration::from_millis(200),
        };
        let started = Instant::now();
        let error = run_sidecar(&request).unwrap_err();
        assert!(matches!(error, SidecarError::Timeout { .. }), "{error}");
        assert!(started.elapsed() < Duration::from_secs(3));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn copy_sidecar_writes_the_output_and_cancel_stops_sleep() {
        let dir = temp_dir();
        let input = dir.join("in.bin");
        let output = dir.join("out.bin");
        fs::write(&input, b"rgba").unwrap();
        let script = write_script(
            &dir,
            "copy-sidecar",
            "#!/bin/sh\ninput=\noutput=\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --input) input=$2; shift 2;;\n    --output) output=$2; shift 2;;\n    *) shift;;\n  esac\ndone\ncp \"$input\" \"$output\"\n",
        );
        let args = effect_sidecar_args(
            EffectKind::Denoise,
            &input,
            &output,
            &dir.join("local-model.onnx"),
            None,
        )
        .unwrap();
        let request = SidecarRequest {
            program: script.display().to_string(),
            args,
            timeout: Duration::from_secs(5),
        };
        let written = run_sidecar(&request).unwrap();
        assert_eq!(written.bytes, 4);
        assert_eq!(fs::read(&output).unwrap(), b"rgba");

        let cancel = AtomicBool::new(true);
        let sleeper = write_script(&dir, "cancel-sidecar", "#!/bin/sh\nsleep 30\n");
        let sleep = SidecarRequest {
            program: sleeper.display().to_string(),
            args: vec!["-o".to_owned(), output.display().to_string()],
            timeout: Duration::from_secs(5),
        };
        assert!(matches!(
            run_sidecar_cancel(&sleep, Some(&cancel)),
            Err(SidecarError::Cancelled)
        ));
        let _ = fs::remove_dir_all(dir);
    }
}

//! Neural-effect backends for object erase, matting, denoise and colorize.
//!
//! This crate is not a dependency of `vpaint-app`. The editor binary therefore
//! does not link it, and nothing here runs unless a caller constructs a
//! [`SidecarBackend`]. No weights are bundled or downloaded.
//!
//! # Why this is not an in-process GPU runtime
//!
//! Measured against published crates and this machine on 2026-12-26 (see
//! `docs/GPU-AI-RESEARCH.md`). These are observations, not a live query:
//!
//! - `ort` 2.0.0-rc.15 wraps ONNX Runtime 1.31. Its **default** features include
//!   `download-binaries` and `copy-dylibs`. There is no Vulkan execution-provider
//!   feature. `webgpu` on `ort-sys` adds the `glob` crate only; the GPU stack is
//!   Dawn inside a separately downloaded ONNX Runtime build (`DawnBackendType::Vulkan`
//!   in `ort::ep::webgpu`). That is a second Vulkan user, not `wgpu` 24.0.5.
//! - `rocm` exists as a feature flag (`ROCMExecutionProvider`) but requires an
//!   ONNX Runtime built with ROCm. It does not attach to the eframe device.
//! - This machine's `/usr/lib/libonnxruntime.so.1.32.0` (29 MiB) exports
//!   `OrtSessionOptionsAppendExecutionProvider_CPU` and does **not** export
//!   ROCm, WebGPU, CUDA or Vulkan provider symbols. Linking it would still be
//!   CPU inference, and the crate expects API 31 while the distro library is 1.32.
//! - `realesrgan-ncnn-vulkan` was not on `PATH`. The sidecar contract is still
//!   the GPU path, because ncnn-vulkan is a separate process and cannot replace
//!   the app's `wgpu::Device`.
//!
//! The `ort-cpu` feature is deliberately empty so `--features ort-cpu` cannot
//! silently download ONNX Runtime.

#![forbid(unsafe_code)]

mod fixture;
mod sidecar;

pub use fixture::{IdentityFixture, identity_onnx_fixture, parse_identity_fixture};
pub use sidecar::{
    SidecarError, SidecarOutput, SidecarRequest, effect_sidecar_args, realesrgan_ncnn_argv,
    run_sidecar, validate_program,
};

use std::path::Path;
use std::time::Duration;

/// Effects that need a neural model. The shader upscaler is not one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Inpaint,
    Matte,
    Denoise,
    Colorize,
}

impl EffectKind {
    pub const ALL: [Self; 4] = [Self::Inpaint, Self::Matte, Self::Denoise, Self::Colorize];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inpaint => "inpaint",
            Self::Matte => "matte",
            Self::Denoise => "denoise",
            Self::Colorize => "colorize",
        }
    }
}

/// How a backend uses the GPU, if at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuPath {
    /// No neural runtime is linked. Shader tools keep using the app device.
    None,
    /// A separate process may open its own Vulkan device. It never receives
    /// the eframe `wgpu::Device`.
    ExternalProcess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendId {
    /// Compiled in, but runs nothing until a program path is supplied.
    Unconfigured,
    ExternalSidecar,
}

/// Static decision for the ONNX Runtime crate. Not a runtime probe of crates.io.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrtLinkDecision {
    /// `ort` is not a dependency. Default features would download binaries, and
    /// no official EP shares this app's wgpu 24 device.
    NotLinked,
}

impl OrtLinkDecision {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NotLinked => {
                "ort 2.0.0-rc.15 is not linked: default features download ONNX Runtime, \
                 there is no Vulkan EP, WebGPU EP is Dawn in a foreign library, and ROCm \
                 EP needs a different ORT build. The app wgpu device is not shared."
            }
        }
    }
}

pub const fn ort_link_decision() -> OrtLinkDecision {
    OrtLinkDecision::NotLinked
}

/// What the neural stack can do in this build. All fields are honest negatives
/// unless a sidecar program is later configured by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackProbe {
    pub app_wgpu_pinned: &'static str,
    pub shares_app_wgpu_device: bool,
    pub ort_linked: bool,
    pub ort_decision: OrtLinkDecision,
    pub webgpu_ep_is_second_vulkan_stack: bool,
    pub rocm_ep_linked: bool,
    pub recommended: BackendId,
    pub gpu_path: GpuPath,
    pub system_onnxruntime: Option<String>,
    pub ncnn_vulkan_on_path: bool,
}

/// Read-only description of a distro ONNX Runtime shared library, if one is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemOnnxRuntime {
    pub soname: String,
    pub version: String,
}

pub fn version_from_soname(file_name: &str) -> Option<&str> {
    let rest = file_name.strip_prefix("libonnxruntime.so.")?;
    if rest.is_empty() || !rest.chars().next()?.is_ascii_digit() {
        return None;
    }
    if rest.chars().all(|c| c.is_ascii_digit() || c == '.') {
        Some(rest)
    } else {
        None
    }
}

/// Best-effort look at the Linux distro library. Absence is normal.
/// This does not `dlopen` the library and does not make it a link dependency.
pub fn detect_system_onnxruntime() -> Option<SystemOnnxRuntime> {
    let link = Path::new("/usr/lib/libonnxruntime.so.1");
    let target = std::fs::read_link(link).ok()?;
    let name = target.file_name()?.to_str()?;
    let version = version_from_soname(name)?.to_owned();
    Some(SystemOnnxRuntime {
        soname: name.to_owned(),
        version,
    })
}

pub fn ncnn_vulkan_visible() -> bool {
    // PATH lookup only. Do not spawn the binary and do not download it.
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join("realesrgan-ncnn-vulkan").is_file())
}

/// Capability report for this build. Does not load a model or open a GPU device.
pub fn probe() -> StackProbe {
    let system = detect_system_onnxruntime();
    StackProbe {
        app_wgpu_pinned: "24.0.5",
        shares_app_wgpu_device: false,
        ort_linked: false,
        ort_decision: ort_link_decision(),
        webgpu_ep_is_second_vulkan_stack: true,
        rocm_ep_linked: false,
        recommended: BackendId::ExternalSidecar,
        gpu_path: GpuPath::ExternalProcess,
        system_onnxruntime: system.map(|lib| lib.version),
        ncnn_vulkan_on_path: ncnn_vulkan_visible(),
    }
}

/// Backend that refuses to run. This is the default until a caller opts in.
#[derive(Clone, Copy, Debug, Default)]
pub struct DisabledBackend;

impl DisabledBackend {
    pub fn run(&self, _request: &SidecarRequest) -> Result<SidecarOutput, SidecarError> {
        Err(SidecarError::Disabled)
    }
}

/// User-configured external process. Owns no GPU device.
#[derive(Clone, Debug)]
pub struct SidecarBackend {
    pub program: String,
    pub timeout: Duration,
}

impl SidecarBackend {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            timeout: Duration::from_secs(120),
        }
    }

    pub fn run(&self, request: &SidecarRequest) -> Result<SidecarOutput, SidecarError> {
        if self.program != request.program {
            return Err(SidecarError::ProgramMismatch);
        }
        run_sidecar(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_does_not_claim_the_app_gpu_or_a_linked_runtime() {
        let probe = probe();
        assert!(!probe.shares_app_wgpu_device);
        assert!(!probe.ort_linked);
        assert!(!probe.rocm_ep_linked);
        assert!(probe.webgpu_ep_is_second_vulkan_stack);
        assert_eq!(probe.recommended, BackendId::ExternalSidecar);
        assert_eq!(probe.gpu_path, GpuPath::ExternalProcess);
        assert_eq!(probe.app_wgpu_pinned, "24.0.5");
        assert_eq!(ort_link_decision(), OrtLinkDecision::NotLinked);
        assert!(!ort_link_decision().reason().is_empty());
    }

    #[test]
    fn disabled_backend_never_spawns() {
        let request = SidecarRequest {
            program: "realesrgan-ncnn-vulkan".to_owned(),
            args: Vec::new(),
            timeout: Duration::from_secs(1),
        };
        assert!(matches!(
            DisabledBackend.run(&request),
            Err(SidecarError::Disabled)
        ));
    }

    #[test]
    fn soname_parser_reads_the_distro_version_shape() {
        assert_eq!(
            version_from_soname("libonnxruntime.so.1.32.0"),
            Some("1.32.0")
        );
        assert_eq!(version_from_soname("libonnxruntime.so.1"), Some("1"));
        assert_eq!(version_from_soname("libonnxruntime.so"), None);
        assert_eq!(version_from_soname("libother.so.1.0"), None);
    }

    #[test]
    fn effect_names_cover_the_neural_tools() {
        let names: Vec<_> = EffectKind::ALL.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(names, ["inpaint", "matte", "denoise", "colorize"]);
    }
}

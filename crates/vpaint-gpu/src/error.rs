use thiserror::Error;

/// Errors that can occur while building or driving the GPU compositor.
///
/// `vpaint-gpu` has no CPU fallback: if the shader/pipeline cannot be created,
/// [`crate::GpuEngine::new`] returns one of these errors and the UI is expected
/// to display it.
#[derive(Debug, Error)]
pub enum GpuError {
    /// The WGSL compositor shader could not be compiled by `wgpu`/`naga`.
    #[error("WGSL compositor shader could not be compiled: {0}")]
    Shader(String),

    /// The compute pipeline or one of its layouts could not be created.
    #[error("Compute compositor pipeline could not be created: {0}")]
    Pipeline(String),

    /// A GPU resource could not be obtained for an otherwise valid document.
    #[error("GPU resource for the compositor is not available: {0}")]
    Resource(String),

    /// Reading an effect result back from the GPU into a `Surface` failed.
    #[error("GPU effect readback failed: {0}")]
    Readback(String),

    /// The document size is not usable as a GPU texture size.
    #[error("Invalid image size {width}x{height}: {reason}")]
    InvalidSize {
        width: u32,
        height: u32,
        reason: String,
    },
}

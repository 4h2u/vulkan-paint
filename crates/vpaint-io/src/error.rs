//! Error type for image and project IO.
//!
//! The public API returns [`anyhow::Result`], but every failure produced by this
//! crate is an [`IoError`], so callers (and tests) can downcast to get structured
//! information instead of matching on message strings.

use std::io;
use std::path::PathBuf;

use image::ImageError;
use thiserror::Error;

/// All failures that can occur while importing/exporting images or projects.
#[derive(Debug, Error)]
pub enum IoError {
    /// A file could not be opened or read.
    #[error("cannot read `{path:?}`: {source}")]
    ReadFile {
        /// Offending path.
        path: PathBuf,
        /// Underlying IO error.
        #[source]
        source: io::Error,
    },

    /// A file could not be written.
    #[error("cannot write `{path:?}`: {source}")]
    WriteFile {
        /// Offending path.
        path: PathBuf,
        /// Underlying IO error.
        #[source]
        source: io::Error,
    },

    /// The image content is not a supported import format (or the decoder
    /// feature is disabled, see [`crate`] for the format matrix).
    #[error("unsupported or disabled image format in `{path:?}`")]
    UnsupportedFormat {
        /// Offending path.
        path: PathBuf,
    },

    /// `save_image` could not derive a writable format from the file extension.
    #[error(
        "unsupported image extension in `{path:?}` (writable: .png, .jpg, .jpeg, .webp, .bmp, .tga, .tif, .tiff, .qoi, .dds, .jxl, .avif)"
    )]
    UnsupportedExtension {
        /// Offending path.
        path: PathBuf,
    },

    /// Width or height is zero.
    #[error("invalid dimensions {width}x{height}: width and height must be at least 1")]
    InvalidDimensions {
        /// Claimed width in pixels.
        width: u32,
        /// Claimed height in pixels.
        height: u32,
    },

    /// A single dimension exceeds [`crate::MAX_IMAGE_DIMENSION`].
    #[error("dimensions {width}x{height} exceed the limit of {max}x{max} pixels")]
    DimensionTooLarge {
        /// Claimed width in pixels.
        width: u32,
        /// Claimed height in pixels.
        height: u32,
        /// Configured maximum for both dimensions.
        max: u32,
    },

    /// Decoded pixel data would exceed [`crate::MAX_DECODED_BYTES`].
    #[error("decoded pixels need {bytes} bytes, the budget is {max} bytes")]
    ByteBudgetExceeded {
        /// Required (or projected) number of bytes.
        bytes: u64,
        /// Configured budget in bytes.
        max: u64,
    },

    /// The image decoder rejected the file.
    #[error("cannot decode image `{path:?}`: {source}")]
    DecodeImage {
        /// Offending path.
        path: PathBuf,
        /// Decoder error.
        #[source]
        source: ImageError,
    },

    /// The image encoder rejected the surface.
    #[error("cannot encode image for `{path:?}`: {source}")]
    EncodeImage {
        /// Target path.
        path: PathBuf,
        /// Encoder error.
        #[source]
        source: ImageError,
    },

    /// A `.vpaint` file is larger than [`crate::MAX_PROJECT_FILE_BYTES`].
    #[error("project file `{path:?}` is {bytes} bytes, the limit is {max} bytes")]
    ProjectTooLarge {
        /// Offending path.
        path: PathBuf,
        /// File size in bytes.
        bytes: u64,
        /// Configured limit in bytes.
        max: u64,
    },

    /// The `.vpaint` file is not valid JSON for the expected schema.
    #[error("project file `{path:?}` is not valid `.vpaint` JSON: {source}")]
    ProjectJson {
        /// Offending path.
        path: PathBuf,
        /// JSON parser error.
        #[source]
        source: serde_json::Error,
    },

    /// The project declares a schema version this build does not understand.
    #[error("unsupported project version {found} (this build supports versions 1 and {supported})")]
    UnsupportedProjectVersion {
        /// Version found in the file.
        found: u32,
        /// Latest version supported (and written) by this build.
        supported: u32,
    },

    /// A project contains no layers.
    #[error("project contains no layers")]
    EmptyProject,

    /// A layer's `png_base64` payload is not valid Base64.
    #[error("layer `{path}` has invalid base64 data: {source}")]
    InvalidBase64 {
        /// Position of the layer in the project (`layers[1].children[0]`).
        path: String,
        /// Base64 decoder error.
        #[source]
        source: base64::DecodeError,
    },

    /// A layer's `png_base64` payload could not be decoded as PNG.
    #[error("layer `{path}` is not a valid PNG: {source}")]
    LayerDecode {
        /// Position of the layer in the project (`layers[1].children[0]`).
        path: String,
        /// Decoder error.
        #[source]
        source: ImageError,
    },

    /// A layer's decoded PNG does not match the document dimensions.
    #[error(
        "layer `{path}` is {found_width}x{found_height}, expected {expected_width}x{expected_height}"
    )]
    LayerSizeMismatch {
        /// Position of the layer in the project (`layers[1].children[0]`).
        path: String,
        /// Document width.
        expected_width: u32,
        /// Document height.
        expected_height: u32,
        /// Width of the decoded layer.
        found_width: u32,
        /// Height of the decoded layer.
        found_height: u32,
    },

    /// A layer declares a non-finite opacity.
    #[error("layer `{path}` has a non-finite opacity {value}")]
    InvalidOpacity {
        /// Position of the layer in the project (`layers[1].children[0]`).
        path: String,
        /// Offending value.
        value: f32,
    },

    /// A group contains a nested group; the format supports one nesting level.
    #[error("group `{path}` contains nested groups; only one nesting level is supported")]
    NestedGroup {
        /// Position of the offending child (`layers[1].children[0]`).
        path: String,
    },

    /// A PDF page would exceed the PDF 1.4 coordinate limit.
    #[error("PDF page is {width}pt x {height}pt, the limit is {max}pt per side")]
    PdfPageTooLarge {
        /// Page width in points.
        width: f32,
        /// Page height in points.
        height: f32,
        /// Configured maximum per side, in points.
        max: f32,
    },

    /// PDF options are invalid (e.g. a margin that leaves no content area).
    #[error("invalid PDF options: {reason}")]
    InvalidPdfOptions {
        /// Human readable explanation.
        reason: &'static str,
    },

    /// Building or writing the PDF byte stream failed.
    #[error("cannot build PDF for `{path:?}`: {source}")]
    PdfWrite {
        /// Target path.
        path: PathBuf,
        /// Underlying IO/compression error.
        #[source]
        source: std::io::Error,
    },

    /// An external converter tool (e.g. `djxl`/`cjxl`) is not installed.
    #[error("external tool `{tool}` is not available (install libjxl-tools?): {source}")]
    ExternalToolNotFound {
        /// Tool program name that was not found.
        tool: String,
        /// Underlying spawn error.
        #[source]
        source: std::io::Error,
    },

    /// An external converter tool exited with a failure status or could not run.
    #[error("external tool `{tool}` failed for `{path:?}` ({status}): {stderr}")]
    ExternalToolFailed {
        /// Tool program name.
        tool: String,
        /// Input file the tool was working on.
        path: PathBuf,
        /// Exit status description ("exit code 3", "terminated by signal", ...).
        status: String,
        /// Shortened stderr/stdout excerpt.
        stderr: String,
    },

    /// An external converter tool reported success but wrote no output file.
    #[error("external tool `{tool}` produced no output at `{path:?}`: {source}")]
    ExternalToolOutputMissing {
        /// Tool program name.
        tool: String,
        /// Expected output path.
        path: PathBuf,
        /// Metadata error.
        #[source]
        source: std::io::Error,
    },

    /// An external converter tool wrote an implausibly large temporary file.
    #[error("external tool output `{path:?}` is {bytes} bytes, the limit is {max} bytes")]
    ExternalToolOutputTooLarge {
        /// Offending temporary file.
        path: PathBuf,
        /// File size in bytes.
        bytes: u64,
        /// Configured limit in bytes.
        max: u64,
    },

    /// A PDN file is larger than the import limit.
    #[error("PDN file `{path:?}` is {bytes} bytes, the limit is {max} bytes")]
    PdnTooLarge {
        /// Offending path.
        path: PathBuf,
        /// File size in bytes.
        bytes: u64,
        /// Configured limit in bytes.
        max: u64,
    },

    /// `jflib-img-pdn` rejected the file while decoding.
    #[error("PDN decoder failed (jflib-img-pdn error {code})")]
    PdnDecode {
        /// Negative jflib error code (`ERR_HDR`, `ERR_LIMIT`, ...).
        code: i32,
    },

    /// `jflib-img-pdn` failed while encoding the document.
    #[error("PDN encoder failed (jflib-img-pdn error {code})")]
    PdnEncode {
        /// Negative jflib error code (`ERR_DIMS`, `ERR_NOMEM`, ...).
        code: i32,
    },

    /// The PDN container is malformed (pre-jflib parser; kept for API
    /// compatibility, no longer produced by the jflib-based importer).
    #[error("invalid PDN file: {detail}")]
    PdnFormat {
        /// What exactly is wrong.
        detail: String,
    },

    /// The gzip-compressed PDN pixel data is corrupt, truncated or incomplete.
    #[error("PDN pixel data cannot be decoded: {detail}")]
    PdnPixels {
        /// Gzip/decompression diagnostics.
        detail: String,
    },

    /// A PDN file declares more layers than the importer supports.
    #[error("PDN has {layers} layers, the limit is {max}")]
    PdnTooManyLayers {
        /// Number of layers declared by the PDN XML header.
        layers: u32,
        /// Maximum supported layer count.
        max: u32,
    },

    /// The decompressed PDN pixel data does not match the declared layer stack.
    #[error(
        "PDN pixel data is {actual} bytes, expected exactly {expected} for the declared layers"
    )]
    PdnLengthMismatch {
        /// Required bytes (`layers × width × height × 4`).
        expected: usize,
        /// Decompressed bytes actually available (a lower bound when a gzip
        /// stream was cut off at the expected size).
        actual: usize,
    },

    /// Multi-layer PDN files used to be rejected. Kept for API compatibility; the
    /// importer now supports up to 64 layers and no longer returns this variant.
    #[error("layered PDN files are not supported ({layers} layers)")]
    PdnLayeredUnsupported {
        /// Number of layers declared by the PDN XML header.
        layers: u32,
    },

    /// The decoded data does not form a valid document.
    #[error("invalid document: {reason}")]
    InvalidDocument {
        /// Human readable explanation.
        reason: &'static str,
    },
}

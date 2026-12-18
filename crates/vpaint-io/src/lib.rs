//! Image import/export and `.vpaint` project serialization for Vulkan Paint.
//!
//! The crate is the only place that touches image files; `vpaint-core` stays
//! free of IO. Public API:
//!
//! - [`load_image`] / [`save_image`]: flat raster images. Import reads PNG,
//!   JPEG, WebP, BMP, TGA, TIFF, QOI, DDS and (default `avif` feature) AVIF;
//!   export writes PNG, JPEG, WebP, BMP, TGA, TIFF, QOI and uncompressed DDS.
//!   AVIF is import-only (no enabled encoder) and is rejected by `save_image`.
//! - [`load_pdn`] / [`save_pdn`]: Paint.NET (`.pdn`) import and export through
//!   the `jflib-img-pdn` codec, including layer metadata, DPI and ICC profiles.
//!   `.pdn` is also routed by [`load_image`], [`load_project`] and
//!   [`save_project`].
//! - [`save_pdf`]: single-page PDF 1.4 export of the composite (A4, Letter or
//!   image-sized page, RGB over white, `FlateDecode` image XObject).
//! - JPEG XL (`.jxl`) is optional and uses the external `djxl`/`cjxl` programs
//!   from libjxl-tools; missing tools produce a structured [`IoError`] and never
//!   affect the other formats.
//! - AVIF export is optional and uses the external `avifenc` program (RGB quality
//!   90, lossless alpha); AVIF import goes through `image`/`avif-native` and is
//!   unaffected.
//! - [`load_project`] / [`save_project`]: the native JSON project format with one
//!   Base64 PNG per bitmap layer. [`PROJECT_FILE_VERSION_V1`] is the flat schema;
//!   [`PROJECT_FILE_VERSION`] (2) adds one level of layer groups. Loading accepts
//!   both, saving uses v2 only when the document contains groups and otherwise
//!   stays v1-compatible.
//!
//! # Image formats
//!
//! | Format | Import | Export |
//! |--------|--------|--------|
//! | PNG, JPEG, WebP, BMP | yes | yes |
//! | TGA | yes (requires the `.tga` extension, the format has no magic bytes) | yes |
//! | TIFF | yes | yes |
//! | QOI | yes | yes |
//! | DDS | yes (DXT via `image`; uncompressed BGRA via built-in fallback) | yes (uncompressed 32-bit BGRA) |
//! | AVIF | yes via `image`/avif-native if the default `avif` feature is enabled (system libdav1d) | yes via external `avifenc` at q90 (alpha q100) |
//! | JXL | yes via external `djxl` (optional, libjxl-tools) | yes via external `cjxl` at quality 90 |
//! | PDN (Paint.NET) | yes via [`load_pdn`] (all layers with name/opacity/visibility/blend/DPI/ICC) | yes via [`save_pdn`] (jflib-img-pdn, atomic) |
//!
//! PNG files with an embedded `iCCP` ICC profile are converted to sRGB on import
//! through the optional system liblcms2 (`vpaint_color`). If the library or the
//! profile is unusable, the decoded pixels are kept unchanged (best effort).
//!
//! Building with `--no-default-features` disables AVIF decoding and drops the
//! libdav1d build dependency.
//!
//! # Safety limits
//!
//! Every entry point enforces the same hard limits from [`MAX_IMAGE_DIMENSION`],
//! [`MAX_DECODED_BYTES`] and [`MAX_PROJECT_FILE_BYTES`]. Dimensions are read from
//! the file header *before* pixel buffers are allocated, so malformed or hostile
//! files cannot trigger unbounded allocations.
//!
//! # Example
//!
//! ```no_run
//! use std::path::Path;
//!
//! let doc = vpaint_io::load_image(Path::new("/tmp/input.png"))?;
//! vpaint_io::save_project(&doc, Path::new("/tmp/output.vpaint"))?;
//! # Ok::<(), anyhow::Error>(())
//! ```

mod animation;
mod atomic;
mod avif;
mod error;
mod external;
mod image_io;
mod jxl;
mod limits;
mod ora;
mod pdf;
mod pdn;
mod png_icc;
mod project;
mod psd;
#[cfg(test)]
mod testutil;

pub use animation::{save_gif_animation, save_webp_animation};
pub use error::IoError;
pub use image_io::{load_image, save_image, save_image_with_icc};
pub use limits::{MAX_DECODED_BYTES, MAX_IMAGE_DIMENSION, MAX_PROJECT_FILE_BYTES};
pub use ora::load_ora;
pub use pdf::{MAX_PDF_PAGE_POINTS, PdfOptions, PdfPageSize, save_pdf};
pub use pdn::{MAX_PDN_LAYERS, load_pdn, save_pdn};
pub use project::{PROJECT_FILE_VERSION, PROJECT_FILE_VERSION_V1, load_project, save_project};
pub use psd::load_psd;

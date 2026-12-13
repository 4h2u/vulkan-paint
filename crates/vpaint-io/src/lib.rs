//! Image import/export and `.vpaint` project serialization for Vulkan Paint.
//!
//! The crate is the only place that touches image files; `vpaint-core` stays
//! free of IO. Public API:
//!
//! - [`load_image`] / [`save_image`]: PNG, JPEG, WebP and BMP (flat images).
//! - [`load_project`] / [`save_project`]: the native JSON project format with one
//!   Base64 PNG per bitmap layer. [`PROJECT_FILE_VERSION_V1`] is the flat schema;
//!   [`PROJECT_FILE_VERSION`] (2) adds one level of layer groups. Loading accepts
//!   both, saving uses v2 only when the document contains groups and otherwise
//!   stays v1-compatible.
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

mod atomic;
mod error;
mod image_io;
mod limits;
mod project;
#[cfg(test)]
mod testutil;

pub use error::IoError;
pub use image_io::{load_image, save_image};
pub use limits::{MAX_DECODED_BYTES, MAX_IMAGE_DIMENSION, MAX_PROJECT_FILE_BYTES};
pub use project::{PROJECT_FILE_VERSION, PROJECT_FILE_VERSION_V1, load_project, save_project};

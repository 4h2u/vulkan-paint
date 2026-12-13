//! Hard limits enforced by every entry point of this crate.
//!
//! The limits protect the editor from hostile or accidentally huge files: they
//! are checked from file headers *before* pixel buffers are allocated.

use crate::error::IoError;

/// Maximum width and height of a single surface, in pixels.
pub const MAX_IMAGE_DIMENSION: u32 = 16_384;

/// Maximum decoded pixel data per document, in bytes (RGBA8, straight alpha).
///
/// This is both an image and a project limit. For projects every layer is
/// decoded at once, so the sum over all layers is checked.
pub const MAX_DECODED_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum on-disk size of a `.vpaint` file, in bytes.
///
/// A document at the full [`MAX_DECODED_BYTES`] budget needs roughly 683 MiB of
/// Base64 encoded PNG data (4/3 overhead, before compression helps or hurts), so
/// 1 GiB leaves headroom while preventing an unbounded `fs::read`.
pub const MAX_PROJECT_FILE_BYTES: u64 = 1024 * 1024 * 1024;

/// Bytes needed by an RGBA8 surface of the given size.
#[inline]
pub(crate) fn surface_bytes(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height) * 4
}

/// Validate a single surface against the dimension and byte budget limits.
pub(crate) fn validate_dimensions(width: u32, height: u32) -> Result<(), IoError> {
    if width == 0 || height == 0 {
        return Err(IoError::InvalidDimensions { width, height });
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(IoError::DimensionTooLarge {
            width,
            height,
            max: MAX_IMAGE_DIMENSION,
        });
    }
    let bytes = surface_bytes(width, height);
    if bytes > MAX_DECODED_BYTES {
        return Err(IoError::ByteBudgetExceeded {
            bytes,
            max: MAX_DECODED_BYTES,
        });
    }
    Ok(())
}

/// Validate a whole document: per-surface limits plus the total decoded budget
/// over all surfaces in the layer tree.
///
/// Groups own a transparent placeholder surface, so a group counts as a surface
/// here just like a bitmap layer and its children do.
pub(crate) fn validate_document(width: u32, height: u32, surfaces: usize) -> Result<(), IoError> {
    validate_dimensions(width, height)?;
    let total = surface_bytes(width, height).saturating_mul(surfaces as u64);
    if total > MAX_DECODED_BYTES {
        return Err(IoError::ByteBudgetExceeded {
            bytes: total,
            max: MAX_DECODED_BYTES,
        });
    }
    Ok(())
}

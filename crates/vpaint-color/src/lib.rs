//! ICC color management for Vulkan Paint.
//!
//! The implementation talks to the system **liblcms2** (Little CMS 2) through
//! [`libloading`], i.e. the library is loaded at runtime and there is no build-
//! or link-time dependency on it. If liblcms2 is not installed, color
//! management is simply unavailable: every entry point returns a
//! [`ColorError::LibraryMissing`] and callers keep their original pixels.
//!
//! # Pixel contract
//!
//! * Pixel buffers are straight-alpha **RGBA8** (`R,G,B,A` bytes), exactly the
//!   layout of the editor's `Rgba8` type.
//! * [`convert_to_srgb`] converts **in place**; the buffer length must be a
//!   multiple of 4 (only whole pixels), otherwise [ `ColorError::Size` ] is
//!   returned. An empty buffer is a no-op.
//! * Alpha is an extra channel in lcms2 terms and is copied through unchanged.
//!
//! # Threading
//!
//! The library handle and function pointers are initialized once in a
//! [`OnceLock`]; transforms are created and destroyed per call, so concurrent
//! conversions from multiple threads are independent and safe.

use std::ffi::c_void;
use std::sync::OnceLock;

use libloading::{Library, Symbol};

/// Library file names tried in order when loading liblcms2.
pub const LIBRARY_NAMES: [&str; 2] = ["liblcms2.so.2", "liblcms2.so"];

/// lcms2 pixel format `TYPE_RGBA_8`: 3 color channels + 1 extra (alpha) sample,
/// 8 bits per sample, chunky layout (`0x00040099` from lcms2.h).
const TYPE_RGBA_8: u32 = 0x0004_0099;
/// `INTENT_PERCEPTUAL` (0), the default rendering intent.
const INTENT_PERCEPTUAL: u32 = 0;

type CmsProfile = *mut c_void;
type CmsTransform = *mut c_void;

type OpenProfileFromMem = unsafe extern "C" fn(*const c_void, u32) -> CmsProfile;
type CreateSrgbProfile = unsafe extern "C" fn() -> CmsProfile;
type CreateTransform =
    unsafe extern "C" fn(CmsProfile, u32, CmsProfile, u32, u32, u32) -> CmsTransform;
type DoTransform = unsafe extern "C" fn(CmsTransform, *const c_void, *mut c_void, u32);
type DeleteTransform = unsafe extern "C" fn(CmsTransform);
type CloseProfile = unsafe extern "C" fn(CmsProfile) -> i32;
type SaveProfileToMem = unsafe extern "C" fn(CmsProfile, *mut c_void, *mut u32) -> i32;

/// Errors from ICC color management.
///
/// Callers that only want best-effort color management (e.g. image import) can
/// ignore these and keep the original pixels.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ColorError {
    /// No candidate liblcms2 shared library could be opened.
    #[error("liblcms2 is not available: {detail}")]
    LibraryMissing {
        /// Loader diagnostics (tried library names and errors).
        detail: String,
    },

    /// The library was found but a required symbol could not be loaded.
    #[error("liblcms2 could not be loaded: {detail}")]
    LibraryLoad {
        /// Symbol/diagnostic description.
        detail: String,
    },

    /// The provided bytes are not a usable ICC profile.
    #[error("invalid ICC profile: {detail}")]
    Profile {
        /// lcms2 / caller diagnostic.
        detail: String,
    },

    /// lcms2 could not create a color transform for the profile.
    #[error("ICC transform failed: {detail}")]
    Transform {
        /// lcms2 diagnostic.
        detail: String,
    },

    /// The pixel buffer does not contain whole RGBA8 pixels.
    #[error("RGBA buffer length {len} is not a multiple of 4")]
    Size {
        /// Offending buffer length in bytes.
        len: usize,
    },
}

/// Dynamically resolved liblcms2 entry points.
///
/// The [`Library`] is kept alive for as long as this struct exists, which keeps
/// the copied function pointers valid.
struct Lcms {
    _library: Library,
    open_profile_from_mem: OpenProfileFromMem,
    create_srgb_profile: CreateSrgbProfile,
    create_transform: CreateTransform,
    do_transform: DoTransform,
    delete_transform: DeleteTransform,
    close_profile: CloseProfile,
    save_profile_to_mem: SaveProfileToMem,
}

static LCMS: OnceLock<Result<Lcms, ColorError>> = OnceLock::new();

impl Lcms {
    fn load() -> Result<Self, ColorError> {
        let mut last_error = String::from("no candidate library names");
        for name in LIBRARY_NAMES {
            // SAFETY: loading a system shared library only runs the loader's
            // initialization hooks; we never call arbitrary code before the
            // symbols are checked.
            match unsafe { Library::new(name) } {
                Ok(library) => {
                    let functions = load_symbols(&library)?;
                    return Ok(Self {
                        _library: library,
                        open_profile_from_mem: functions.open_profile_from_mem,
                        create_srgb_profile: functions.create_srgb_profile,
                        create_transform: functions.create_transform,
                        do_transform: functions.do_transform,
                        delete_transform: functions.delete_transform,
                        close_profile: functions.close_profile,
                        save_profile_to_mem: functions.save_profile_to_mem,
                    });
                }
                Err(error) => last_error = format!("{name}: {error}"),
            }
        }
        Err(ColorError::LibraryMissing { detail: last_error })
    }
}

/// The function pointer set extracted from one library handle.
struct FunctionTable {
    open_profile_from_mem: OpenProfileFromMem,
    create_srgb_profile: CreateSrgbProfile,
    create_transform: CreateTransform,
    do_transform: DoTransform,
    delete_transform: DeleteTransform,
    close_profile: CloseProfile,
    save_profile_to_mem: SaveProfileToMem,
}

fn load_symbols(library: &Library) -> Result<FunctionTable, ColorError> {
    Ok(FunctionTable {
        open_profile_from_mem: symbol(library, b"cmsOpenProfileFromMem\0")?,
        create_srgb_profile: symbol(library, b"cmsCreate_sRGBProfile\0")?,
        create_transform: symbol(library, b"cmsCreateTransform\0")?,
        do_transform: symbol(library, b"cmsDoTransform\0")?,
        delete_transform: symbol(library, b"cmsDeleteTransform\0")?,
        close_profile: symbol(library, b"cmsCloseProfile\0")?,
        save_profile_to_mem: symbol(library, b"cmsSaveProfileToMem\0")?,
    })
}

/// Resolve one symbol and copy the function pointer out of the library.
///
/// The pointer is valid because the owning [`Library`] outlives all uses: it is
/// stored in [`Lcms`], which never outlives the process.
fn symbol<T: Copy>(library: &Library, name: &'static [u8]) -> Result<T, ColorError> {
    let printable = String::from_utf8_lossy(&name[..name.len().saturating_sub(1)]).into_owned();
    // SAFETY: the caller of this function knows that `T` matches the C signature
    // declared by liblcms2 for `name` (all call sites use the fixed signature
    // aliases above).
    let loaded: Symbol<'_, T> =
        unsafe { library.get(name) }.map_err(|error| ColorError::LibraryLoad {
            detail: format!("{printable}: {error}"),
        })?;
    Ok(*loaded)
}

fn lcms() -> Result<&'static Lcms, ColorError> {
    LCMS.get_or_init(Lcms::load)
        .as_ref()
        .map_err(|error| error.clone())
}

/// Whether a usable liblcms2 is present on this system.
pub fn available() -> bool {
    lcms().is_ok()
}

/// Convert straight-alpha RGBA8 pixels described by `profile` to sRGB in place.
///
/// Returns [`ColorError::Size`] if `rgba.len()` is not a multiple of 4, and a
/// profile/transform error if lcms2 cannot handle the profile. Empty buffers are
/// a no-op. Alpha bytes are preserved.
pub fn convert_to_srgb(profile: &[u8], rgba: &mut [u8]) -> Result<(), ColorError> {
    if !rgba.len().is_multiple_of(4) {
        return Err(ColorError::Size { len: rgba.len() });
    }
    if rgba.is_empty() {
        return Ok(());
    }
    if profile.is_empty() {
        return Err(ColorError::Profile {
            detail: "empty ICC profile".to_owned(),
        });
    }
    let profile_size = u32::try_from(profile.len()).map_err(|_| ColorError::Profile {
        detail: "ICC profile is larger than 4 GiB".to_owned(),
    })?;
    let pixel_count =
        u32::try_from(rgba.len() / 4).map_err(|_| ColorError::Size { len: rgba.len() })?;
    let lcms = lcms()?;

    // SAFETY: all pointers come from lcms2 itself or from live Rust buffers; the
    // format constant matches the RGBA8 layout; handles are closed exactly once
    // on every path below.
    unsafe {
        let input_profile = (lcms.open_profile_from_mem)(profile.as_ptr().cast(), profile_size);
        if input_profile.is_null() {
            return Err(ColorError::Profile {
                detail: "lcms2 rejected the profile bytes".to_owned(),
            });
        }

        let output_profile = (lcms.create_srgb_profile)();
        if output_profile.is_null() {
            (lcms.close_profile)(input_profile);
            return Err(ColorError::Profile {
                detail: "lcms2 could not create an sRGB profile".to_owned(),
            });
        }

        let transform = (lcms.create_transform)(
            input_profile,
            TYPE_RGBA_8,
            output_profile,
            TYPE_RGBA_8,
            INTENT_PERCEPTUAL,
            0,
        );
        if transform.is_null() {
            (lcms.close_profile)(input_profile);
            (lcms.close_profile)(output_profile);
            return Err(ColorError::Transform {
                detail: "lcms2 could not create an ICC transform for this profile".to_owned(),
            });
        }

        // Convert from an immutable copy; lcms2 makes no promise about in-place
        // operation with overlapping buffers.
        let source = rgba.to_vec();
        (lcms.do_transform)(
            transform,
            source.as_ptr().cast(),
            rgba.as_mut_ptr().cast(),
            pixel_count,
        );

        (lcms.delete_transform)(transform);
        (lcms.close_profile)(input_profile);
        (lcms.close_profile)(output_profile);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderingIntent {
    #[default]
    Perceptual,
    RelativeColorimetric,
    Saturation,
    AbsoluteColorimetric,
}

impl RenderingIntent {
    pub const ALL: [Self; 4] = [
        Self::Perceptual,
        Self::RelativeColorimetric,
        Self::Saturation,
        Self::AbsoluteColorimetric,
    ];
    pub const fn code(self) -> u32 {
        match self {
            Self::Perceptual => 0,
            Self::RelativeColorimetric => 1,
            Self::Saturation => 2,
            Self::AbsoluteColorimetric => 3,
        }
    }
}

/// Convert straight-alpha RGBA8 between two ICC profiles using lcms2.
pub fn convert_between_profiles(
    input: &[u8],
    output: &[u8],
    intent: RenderingIntent,
    rgba: &mut [u8],
) -> Result<(), ColorError> {
    if !rgba.len().is_multiple_of(4) {
        return Err(ColorError::Size { len: rgba.len() });
    }
    if rgba.is_empty() {
        return Ok(());
    }
    if input.is_empty() || output.is_empty() {
        return Err(ColorError::Profile {
            detail: "empty ICC profile".to_owned(),
        });
    }
    let input_size = u32::try_from(input.len()).map_err(|_| ColorError::Profile {
        detail: "input ICC too large".to_owned(),
    })?;
    let output_size = u32::try_from(output.len()).map_err(|_| ColorError::Profile {
        detail: "output ICC too large".to_owned(),
    })?;
    let pixel_count =
        u32::try_from(rgba.len() / 4).map_err(|_| ColorError::Size { len: rgba.len() })?;
    let lcms = lcms()?;
    unsafe {
        let input_profile = (lcms.open_profile_from_mem)(input.as_ptr().cast(), input_size);
        let output_profile = (lcms.open_profile_from_mem)(output.as_ptr().cast(), output_size);
        if input_profile.is_null() || output_profile.is_null() {
            if !input_profile.is_null() {
                (lcms.close_profile)(input_profile);
            }
            if !output_profile.is_null() {
                (lcms.close_profile)(output_profile);
            }
            return Err(ColorError::Profile {
                detail: "lcms2 rejected profile bytes".to_owned(),
            });
        }
        let transform = (lcms.create_transform)(
            input_profile,
            TYPE_RGBA_8,
            output_profile,
            TYPE_RGBA_8,
            intent.code(),
            0,
        );
        if transform.is_null() {
            (lcms.close_profile)(input_profile);
            (lcms.close_profile)(output_profile);
            return Err(ColorError::Transform {
                detail: "lcms2 could not create transform".to_owned(),
            });
        }
        let source = rgba.to_vec();
        (lcms.do_transform)(
            transform,
            source.as_ptr().cast(),
            rgba.as_mut_ptr().cast(),
            pixel_count,
        );
        (lcms.delete_transform)(transform);
        (lcms.close_profile)(input_profile);
        (lcms.close_profile)(output_profile);
    }
    Ok(())
}

/// Serialize lcms2's built-in sRGB profile to ICC bytes.
///
/// Returns `None` if liblcms2 is missing or cannot serialize the profile. Useful
/// for tests and for embedding an sRGB profile in export formats.
pub fn srgb_profile_bytes() -> Option<Vec<u8>> {
    let lcms = lcms().ok()?;
    // SAFETY: profile handle is created and closed here; the buffer is allocated
    // with exactly the size lcms2 reported.
    unsafe {
        let profile = (lcms.create_srgb_profile)();
        if profile.is_null() {
            return None;
        }
        let result = save_profile(lcms, profile);
        (lcms.close_profile)(profile);
        result
    }
}

/// # Safety
///
/// `profile` must be a valid lcms2 profile handle.
unsafe fn save_profile(lcms: &Lcms, profile: CmsProfile) -> Option<Vec<u8>> {
    let mut size: u32 = 0;
    // SAFETY: passing a null buffer queries the required size, as documented.
    if unsafe { (lcms.save_profile_to_mem)(profile, std::ptr::null_mut(), &mut size) } == 0
        || size == 0
    {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    let mut written = size;
    // SAFETY: `bytes` has exactly `size` bytes, as reported above.
    if unsafe { (lcms.save_profile_to_mem)(profile, bytes.as_mut_ptr().cast(), &mut written) } == 0
    {
        return None;
    }
    if written == 0 || written > size {
        return None;
    }
    bytes.truncate(written as usize);
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn srgb_profile() -> Option<Vec<u8>> {
        if !available() {
            eprintln!("skipping ICC test: liblcms2 is not available");
            return None;
        }
        let profile = srgb_profile_bytes().expect("lcms2 must serialize its sRGB profile");
        Some(profile)
    }

    #[test]
    fn available_probe_does_not_panic() {
        let _ = available();
    }

    #[test]
    fn srgb_profile_is_valid_icc() {
        let Some(profile) = srgb_profile() else {
            return;
        };
        assert!(profile.len() >= 132, "ICC header + tag table");
        let declared_size = u32::from_be_bytes([profile[0], profile[1], profile[2], profile[3]]);
        assert_eq!(declared_size as usize, profile.len(), "ICC size field");
        assert_eq!(&profile[36..40], b"acsp", "ICC signature");
    }

    #[test]
    fn srgb_to_srgb_is_identity_within_tolerance() {
        let Some(profile) = srgb_profile() else {
            return;
        };
        let original = vec![
            255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 128, 128, 128, 255, 10, 20, 30, 40,
            255, 255, 255, 0, 1, 2, 3, 4,
        ];
        let mut converted = original.clone();
        convert_to_srgb(&profile, &mut converted).expect("sRGB -> sRGB transform");

        let original_pixels = original.as_chunks::<4>().0;
        let converted_pixels = converted.as_chunks::<4>().0;
        for (index, (before, after)) in original_pixels.iter().zip(converted_pixels).enumerate() {
            assert_eq!(before[3], after[3], "alpha preserved at pixel {index}");
            for channel in 0..3 {
                assert!(
                    before[channel].abs_diff(after[channel]) <= 1,
                    "pixel {index} channel {channel}: {} vs {}",
                    before[channel],
                    after[channel]
                );
            }
        }
    }

    #[test]
    fn empty_buffer_is_a_noop_even_with_invalid_profile() {
        let mut rgba = Vec::new();
        assert!(convert_to_srgb(b"not an ICC profile", &mut rgba).is_ok());
    }

    #[test]
    fn odd_length_is_rejected_before_loading_the_library() {
        let mut rgba = [0u8; 7];
        match convert_to_srgb(b"whatever", &mut rgba) {
            Err(ColorError::Size { len: 7 }) => {}
            other => panic!("expected Size error, got {other:?}"),
        }
    }

    #[test]
    fn profile_to_profile_supports_every_rendering_intent() {
        let Some(profile) = srgb_profile() else {
            return;
        };
        for intent in RenderingIntent::ALL {
            let original = vec![10u8, 20, 30, 40, 255, 0, 128, 255];
            let mut converted = original.clone();
            convert_between_profiles(&profile, &profile, intent, &mut converted)
                .expect("sRGB to sRGB");
            for (before, after) in original.chunks_exact(4).zip(converted.chunks_exact(4)) {
                assert_eq!(before[3], after[3]);
                for channel in 0..3 {
                    assert!(before[channel].abs_diff(after[channel]) <= 1);
                }
            }
        }
    }

    #[test]
    fn empty_profile_is_rejected() {
        if !available() {
            eprintln!("skipping ICC test: liblcms2 is not available");
            return;
        }
        let mut rgba = [0u8; 4];
        match convert_to_srgb(&[], &mut rgba) {
            Err(ColorError::Profile { .. }) => {}
            other => panic!("expected Profile error, got {other:?}"),
        }
    }

    #[test]
    fn invalid_profile_is_rejected() {
        if !available() {
            eprintln!("skipping ICC test: liblcms2 is not available");
            return;
        }
        let mut rgba = [1u8, 2, 3, 4];
        match convert_to_srgb(b"this is not a color profile", &mut rgba) {
            Err(ColorError::Profile { .. }) => {}
            other => panic!("expected Profile error, got {other:?}"),
        }
    }

    #[test]
    fn concurrent_conversions_are_independent() {
        let Some(profile) = srgb_profile() else {
            return;
        };
        let original: Vec<u8> = (0..1024)
            .flat_map(|index| {
                let value = (index % 256) as u8;
                [value, value.wrapping_mul(3), value.wrapping_mul(7), 255]
            })
            .collect();

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let profile = profile.clone();
                let original = original.clone();
                std::thread::spawn(move || {
                    let mut buffer = original.clone();
                    convert_to_srgb(&profile, &mut buffer).expect("concurrent convert");
                    let original_pixels = original.as_chunks::<4>().0;
                    let converted_pixels = buffer.as_chunks::<4>().0;
                    for (before, after) in original_pixels.iter().zip(converted_pixels) {
                        assert_eq!(before[3], after[3]);
                        for channel in 0..3 {
                            assert!(before[channel].abs_diff(after[channel]) <= 1);
                        }
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("conversion thread");
        }
    }
}

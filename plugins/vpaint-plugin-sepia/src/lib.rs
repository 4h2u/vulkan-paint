//! Sepia sample effect plugin for Vulkan Paint (ABI v1).
//!
//! Build with `cargo build -p vpaint-plugin-sepia`; the resulting
//! `libvpaint_plugin_sepia.so` exports [`vpaint_plugin_entry`], which returns a
//! pointer to the static [`PluginDesc`] describing one effect:
//!
//! | Effect | Parameters |
//! |---|---|
//! | `Sepia` | `Amount` (0..1, default 1, step 0.05) |
//!
//! The effect uses the classic sepia matrix and mixes it with the original
//! pixel by `Amount`; alpha is copied unchanged and pixels are straight-alpha
//! RGBA8. `apply` accepts in-place operation (`input == output`) and never
//! unwinds across the C boundary.

#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;

use vpaint_plugin::{
    ABI_VERSION, APPLY_INTERNAL, APPLY_INVALID, APPLY_OK, ApplyFn, EffectDesc, MAX_PARAMS,
    ParamDesc, PluginDesc,
};

const PLUGIN_NAME: &[u8] = b"Sepia Sample\0";
const EFFECT_NAME: &[u8] = b"Sepia\0";
const AMOUNT_NAME: &[u8] = b"Amount\0";

const EMPTY_PARAM: ParamDesc = ParamDesc {
    name: std::ptr::null(),
    min: 0.0,
    max: 0.0,
    default_value: 0.0,
    step: 0.0,
};

const AMOUNT_PARAM: ParamDesc = ParamDesc {
    name: AMOUNT_NAME.as_ptr().cast::<c_char>(),
    min: 0.0,
    max: 1.0,
    default_value: 1.0,
    step: 0.05,
};

// The ABI descriptors contain raw pointers and are therefore not `Sync` by
// default. These statics are immutable for the whole process lifetime and only
// point at other immutable static data, so sharing them is sound.
struct SyncEffects([EffectDesc; 1]);
// SAFETY: `SyncEffects` is never mutated after static initialization.
unsafe impl Sync for SyncEffects {}

struct SyncPlugin(PluginDesc);
// SAFETY: `SyncPlugin` is never mutated after static initialization.
unsafe impl Sync for SyncPlugin {}

static EFFECTS: SyncEffects = SyncEffects([EffectDesc {
    name: EFFECT_NAME.as_ptr().cast::<c_char>(),
    param_count: 1,
    params: [AMOUNT_PARAM, EMPTY_PARAM, EMPTY_PARAM, EMPTY_PARAM],
    apply: Some(apply_sepia as ApplyFn),
}]);

static PLUGIN: SyncPlugin = SyncPlugin(PluginDesc {
    abi_version: ABI_VERSION,
    name: PLUGIN_NAME.as_ptr().cast::<c_char>(),
    effect_count: EFFECTS.0.len() as u32,
    effects: EFFECTS.0.as_ptr(),
});

/// Plugin entry point of ABI v1.
///
/// The returned descriptor lives in this plugin's static data and is valid for
/// the lifetime of the loaded library.
#[unsafe(no_mangle)]
pub extern "C" fn vpaint_plugin_entry() -> *const PluginDesc {
    &PLUGIN.0
}

/// ABI wrapper: turns panics into [`APPLY_INTERNAL`] instead of unwinding into
/// the host, then validates the arguments.
unsafe extern "C" fn apply_sepia(
    input: *const u8,
    width: u32,
    height: u32,
    params: *const f32,
    param_count: u32,
    output: *mut u8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| unsafe {
        apply_sepia_impl(input, width, height, params, param_count, output)
    }))
    .unwrap_or(APPLY_INTERNAL)
}

/// # Safety
///
/// The host guarantees that `input` and `output` point to `width * height * 4`
/// valid bytes (they may alias) and that `params` is valid for `param_count`
/// floats or null when `param_count == 0`.
unsafe fn apply_sepia_impl(
    input: *const u8,
    width: u32,
    height: u32,
    params: *const f32,
    param_count: u32,
    output: *mut u8,
) -> i32 {
    if input.is_null() || output.is_null() || width == 0 || height == 0 {
        return APPLY_INVALID;
    }
    if param_count > MAX_PARAMS as u32 || (param_count > 0 && params.is_null()) {
        return APPLY_INVALID;
    }
    let Some(len) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return APPLY_INVALID;
    };

    // `Amount` is already sanitized by the host; sanitize again so a direct
    // caller cannot produce NaNs. Missing parameters mean "full effect".
    let amount = if param_count == 0 {
        1.0
    } else {
        // SAFETY: `params` is non-null and valid for at least `param_count` floats.
        unsafe { *params }
    };

    // Copy the source so that `input == output` (and any overlap) cannot create
    // aliasing `&`/`&mut` references to the same bytes.
    // SAFETY: `input`/`output` are valid for `len` bytes per the ABI contract.
    let source = unsafe { slice::from_raw_parts(input, len) }.to_vec();
    // SAFETY: `output` is valid and writable for `len` bytes per the ABI contract.
    let target = unsafe { slice::from_raw_parts_mut(output, len) };
    sepia_into(&source, target, amount);
    APPLY_OK
}

/// Apply the sepia matrix mixed by `amount` (clamped to 0..=1); alpha untouched.
fn sepia_into(input: &[u8], output: &mut [u8], amount: f32) {
    let amount = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        1.0
    };
    for (source, target) in input
        .as_chunks::<4>()
        .0
        .iter()
        .zip(output.as_chunks_mut::<4>().0.iter_mut())
    {
        let (r, g, b) = (
            f32::from(source[0]),
            f32::from(source[1]),
            f32::from(source[2]),
        );
        let sepia = [
            0.393 * r + 0.769 * g + 0.189 * b,
            0.349 * r + 0.686 * g + 0.168 * b,
            0.272 * r + 0.534 * g + 0.131 * b,
        ];
        let original = [r, g, b];
        let mut out = [0u8; 4];
        for channel in 0..3 {
            let mixed = original[channel] + (sepia[channel] - original[channel]) * amount;
            out[channel] = mixed.round().clamp(0.0, 255.0) as u8;
        }
        out[3] = source[3];
        *target = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call_apply(input: &[u8], output: &mut [u8], amount: f32) -> i32 {
        assert_eq!(input.len(), output.len());
        // SAFETY: both slices are valid for their lengths and the dimensions
        // describe exactly those buffers.
        unsafe {
            apply_sepia(
                input.as_ptr(),
                1,
                (input.len() / 4) as u32,
                &amount,
                1,
                output.as_mut_ptr(),
            )
        }
    }

    #[test]
    fn descriptor_is_valid_abi_v1() {
        // SAFETY: the entry point returns a static descriptor with a valid layout.
        let desc = unsafe { &*vpaint_plugin_entry() };
        assert_eq!(desc.abi_version, ABI_VERSION);
        assert_eq!(desc.effect_count, 1);
        assert!(!desc.effects.is_null());
        assert!(!desc.name.is_null());

        // SAFETY: `effects` points to `effect_count` static EffectDesc values.
        let effect = unsafe { &*desc.effects };
        assert_eq!(effect.param_count, 1);
        assert!(effect.param_count as usize <= MAX_PARAMS);
        assert!(effect.apply.is_some());
        assert!(!effect.name.is_null());

        // SAFETY: the descriptor contract requires NUL-terminated strings.
        let plugin_name = unsafe { std::ffi::CStr::from_ptr(desc.name) };
        assert_eq!(plugin_name.to_bytes(), b"Sepia Sample");
        // SAFETY: same for the effect and parameter names.
        let effect_name = unsafe { std::ffi::CStr::from_ptr(effect.name) };
        assert_eq!(effect_name.to_bytes(), b"Sepia");
        let param = &effect.params[0];
        // SAFETY: first parameter name is NUL-terminated.
        let param_name = unsafe { std::ffi::CStr::from_ptr(param.name) };
        assert_eq!(param_name.to_bytes(), b"Amount");
        assert!(param.min.is_finite() && param.max.is_finite());
        assert!(param.min < param.max);
        assert!((param.min..=param.max).contains(&param.default_value));
        assert!(param.step > 0.0);
        for unused in &effect.params[1..] {
            assert!(unused.name.is_null(), "unused params are zeroed");
        }
    }

    #[test]
    fn sepia_full_amount_uses_the_classic_matrix() {
        let input = [200u8, 100, 50, 128];
        let mut output = [0u8; 4];
        assert_eq!(call_apply(&input, &mut output, 1.0), APPLY_OK);
        assert_eq!(output, [165, 147, 114, 128]);
    }

    #[test]
    fn zero_amount_is_identity() {
        let input = [10u8, 200, 30, 77];
        let mut output = [0u8; 4];
        assert_eq!(call_apply(&input, &mut output, 0.0), APPLY_OK);
        assert_eq!(output, input);
    }

    #[test]
    fn amount_mixes_between_original_and_sepia() {
        let input = [200u8, 100, 50, 255];
        let mut output = [0u8; 4];
        assert_eq!(call_apply(&input, &mut output, 0.5), APPLY_OK);
        assert_eq!(output, [182, 123, 82, 255]);
    }

    #[test]
    fn alpha_is_preserved_and_amount_is_sanitized() {
        let input = [100u8, 150, 200, 0];
        let mut output = [0u8; 4];
        assert_eq!(call_apply(&input, &mut output, f32::NAN), APPLY_OK);
        assert_eq!(output[3], 0);
        let mut clamped = [0u8; 4];
        assert_eq!(call_apply(&input, &mut clamped, 5.0), APPLY_OK);
        assert_eq!(clamped, output, "NaN defaults to 1 and 5 clamps to 1");
    }

    #[test]
    fn in_place_application_matches_out_of_place() {
        let input = [12u8, 34, 56, 78, 200, 100, 50, 128];
        let mut separate = vec![0u8; input.len()];
        assert_eq!(call_apply(&input, &mut separate, 0.7), APPLY_OK);

        let mut in_place = input.to_vec();
        // SAFETY: input and output are the same valid buffer; the ABI allows it.
        let status = unsafe {
            apply_sepia(
                in_place.as_ptr(),
                2,
                1,
                [0.7f32].as_ptr(),
                1,
                in_place.as_mut_ptr(),
            )
        };
        assert_eq!(status, APPLY_OK);
        assert_eq!(in_place, separate);
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        let mut buffer = [0u8; 4];
        let amount = 1.0f32;
        // SAFETY: all calls below are intentionally invalid; the wrapper must
        // validate before dereferencing and must not crash.
        unsafe {
            assert_eq!(
                apply_sepia(std::ptr::null(), 1, 1, &amount, 1, buffer.as_mut_ptr()),
                APPLY_INVALID
            );
            assert_eq!(
                apply_sepia(buffer.as_ptr(), 0, 1, &amount, 1, buffer.as_mut_ptr()),
                APPLY_INVALID
            );
            assert_eq!(
                apply_sepia(
                    buffer.as_ptr(),
                    1,
                    1,
                    std::ptr::null(),
                    1,
                    buffer.as_mut_ptr()
                ),
                APPLY_INVALID
            );
            assert_eq!(
                apply_sepia(
                    buffer.as_ptr(),
                    1,
                    1,
                    &amount,
                    (MAX_PARAMS + 1) as u32,
                    buffer.as_mut_ptr()
                ),
                APPLY_INVALID
            );
            assert_eq!(
                apply_sepia(
                    buffer.as_ptr(),
                    u32::MAX,
                    u32::MAX,
                    &amount,
                    1,
                    buffer.as_mut_ptr()
                ),
                APPLY_INVALID,
                "size overflow is rejected"
            );
        }
    }

    #[test]
    fn no_params_means_full_sepia() {
        let input = [200u8, 100, 50, 255];
        let mut output = [0u8; 4];
        // SAFETY: valid 1x1 buffer, no parameters (null params with count 0).
        let status = unsafe {
            apply_sepia(
                input.as_ptr(),
                1,
                1,
                std::ptr::null(),
                0,
                output.as_mut_ptr(),
            )
        };
        assert_eq!(status, APPLY_OK);
        assert_eq!(output, [165, 147, 114, 255]);
    }
}

//! Native effect plugin ABI v1/v2 for Vulkan Paint.
//!
//! ABI v1 remains supported; ABI v2 adds typed parameters (up to 64),
//! preview flags and a live-preview contract. This crate only defines the
//! **stable C ABI** between the editor (host) and
//! native effect plugins. It contains no code, no `unsafe`, and no host logic:
//! the host loads a plugin `.so` with `libloading`, checks the descriptor and
//! copies it, and the plugin exposes a `vpaint_plugin_entry` function that
//! returns a pointer to a static [`PluginDesc`].
//!
//! # ABI v1 (C layout)
//!
//! ```c
//! typedef int32_t (*vpaint_apply_fn)(const uint8_t* in, uint32_t w, uint32_t h,
//!                                    const float* params, uint32_t nparams,
//!                                    uint8_t* out);
//! struct VpaintParam { const char* name; float min, max, default_value, step; };
//! struct VpaintEffect { const char* name; uint32_t param_count;
//!                       VpaintParam params[4]; vpaint_apply_fn apply; };
//! struct VpaintPlugin { uint32_t abi_version; const char* name;
//!                       uint32_t effect_count; const VpaintEffect* effects; };
//! const VpaintPlugin* vpaint_plugin_entry(void);
//! ```
//!
//! All strings are NUL-terminated UTF-8. Up to [`MAX_PARAMS`] parameters per
//! effect. [`ApplyFn`] receives a straight-alpha RGBA8 buffer (`w * h * 4`
//! bytes) and writes the result into `out` (which may alias `in`: a plugin must
//! accept in-place application). A return value of [`APPLY_OK`] means success;
//! every other value is reported as a plugin error by the host. The host
//! sanitizes parameters to `[min, max]` (NaN → `default_value`) and never passes
//! more than `param_count` values.

#![forbid(unsafe_code)]
#![forbid(missing_docs)]

use core::ffi::c_char;

/// Version of this ABI; a host only loads plugins with exactly this value.
pub const ABI_VERSION: u32 = 1;

/// Maximum number of parameters per effect (`params[4]` in the C layout).
pub const MAX_PARAMS: usize = 4;

/// `apply` returned successfully.
pub const APPLY_OK: i32 = 0;

/// `apply` rejected its arguments (null pointers, zero size, bad parameter count).
pub const APPLY_INVALID: i32 = 1;

/// `apply` failed internally (e.g. caught panic).
pub const APPLY_INTERNAL: i32 = 2;

/// A plugin's pixel processing function.
///
/// * `input` / `output`: straight-alpha RGBA8, exactly `width * height * 4` bytes.
/// * `params`: `param_count` values already sanitized by the host.
/// * Returns [`APPLY_OK`] on success, any other value on error.
///
/// # Safety
///
/// The host guarantees that `input` and `output` are valid for
/// `width * height * 4` bytes (they may be the same pointer) and that `params`
/// is valid for `param_count` floats (or null when `param_count == 0`).
pub type ApplyFn = unsafe extern "C" fn(
    input: *const u8,
    width: u32,
    height: u32,
    params: *const f32,
    param_count: u32,
    output: *mut u8,
) -> i32;

/// One slider parameter of an effect.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParamDesc {
    /// NUL-terminated parameter name (UTF-8).
    pub name: *const c_char,
    /// Inclusive minimum value.
    pub min: f32,
    /// Inclusive maximum value.
    pub max: f32,
    /// Value used for reset and for NaN sanitizing.
    pub default_value: f32,
    /// UI slider step.
    pub step: f32,
}

/// One effect provided by a plugin.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EffectDesc {
    /// NUL-terminated effect name (UTF-8).
    pub name: *const c_char,
    /// Number of used entries in `params` (0..=[`MAX_PARAMS`]).
    pub param_count: u32,
    /// Fixed-size parameter array; unused slots are zeroed.
    pub params: [ParamDesc; MAX_PARAMS],
    /// Pixel processing function (`None` marks a broken descriptor).
    pub apply: Option<ApplyFn>,
}

/// The root descriptor returned by `vpaint_plugin_entry`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PluginDesc {
    /// Must equal [`ABI_VERSION`].
    pub abi_version: u32,
    /// NUL-terminated plugin name (UTF-8).
    pub name: *const c_char,
    /// Number of effects in `effects`.
    pub effect_count: u32,
    /// Pointer to `effect_count` [`EffectDesc`] values (static storage).
    pub effects: *const EffectDesc,
}

/// C name of [`ParamDesc`] (`VpaintParam` in the ABI documentation).
pub type VpaintParam = ParamDesc;
/// C name of [`EffectDesc`] (`VpaintEffect` in the ABI documentation).
pub type VpaintEffect = EffectDesc;
/// C name of [`PluginDesc`] (`VpaintPlugin` in the ABI documentation).
pub type VpaintPlugin = PluginDesc;

/// Returns the ABI version this crate defines.
///
/// Convenience for hosts and samples; equals [`ABI_VERSION`].
pub const fn abi_version() -> u32 {
    ABI_VERSION
}

/// Legacy ABI v1; still accepted by the host for binary compatibility.
pub const ABI_VERSION_V1: u32 = 1;
/// ABI v2 adds typed parameters, up to 64 parameters, and preview flags.
pub const ABI_VERSION_V2: u32 = 2;

/// Parameter kinds for [`ParamDescV2`].
pub const PARAM_KIND_FLOAT: u32 = 0;
/// Integer parameter (stored as an integral f32 value).
pub const PARAM_KIND_INT: u32 = 1;
/// Boolean parameter (`0.0` or `1.0`).
pub const PARAM_KIND_BOOL: u32 = 2;
/// Choice/enum parameter (integer index into `choices`).
pub const PARAM_KIND_CHOICE: u32 = 3;
/// Packed sRGB color (`0xRRGGBB` stored exactly in an f32).
pub const PARAM_KIND_COLOR: u32 = 4;

/// Effect flag: the host previews the full composited document instead of the
/// active layer. Apply still targets the active bitmap layer.
pub const EFFECT_FLAG_PREVIEW_COMPOSITE: u32 = 1;
/// Effect flag: offer preview-only effects (the Apply button is hidden).
pub const EFFECT_FLAG_PREVIEW_ONLY: u32 = 2;
/// Also expose the plugin through a generic top-level application menu.
pub const EFFECT_FLAG_TOP_LEVEL_MENU: u32 = 4;

/// Maximum number of parameters per v2 effect.
pub const MAX_PARAMS_V2: usize = 64;

/// Typed parameter descriptor for ABI v2.
///
/// `min`/`max`/`default_value`/`step` use the same float encoding as v1.
/// For `PARAM_KIND_CHOICE`, `choice_count` labels are read from `choices` and
/// the value is an index in `0..choice_count`. For `PARAM_KIND_COLOR` the
/// value is the packed value `0xRRGGBB` (exactly representable in f32).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParamDescV2 {
    /// NUL-terminated parameter name (UTF-8).
    pub name: *const c_char,
    /// One of `PARAM_KIND_*`.
    pub kind: u32,
    /// Inclusive minimum value.
    pub min: f32,
    /// Inclusive maximum value.
    pub max: f32,
    /// Value used for reset and for NaN sanitizing.
    pub default_value: f32,
    /// UI slider step.
    pub step: f32,
    /// Number of labels in `choices` (only for `PARAM_KIND_CHOICE`).
    pub choice_count: u32,
    /// NUL-terminated choice labels (only for `PARAM_KIND_CHOICE`).
    pub choices: *const *const c_char,
}

/// Effect descriptor for ABI v2.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EffectDescV2 {
    /// NUL-terminated effect name (UTF-8).
    pub name: *const c_char,
    /// Number of parameters in `params`.
    pub param_count: u32,
    /// Parameter descriptors (may be null when `param_count == 0`).
    pub params: *const ParamDescV2,
    /// Pixel processing function; the host uses it for live preview and Apply.
    pub apply: Option<ApplyFn>,
    /// `EFFECT_FLAG_*` bits.
    pub flags: u32,
}

/// Root descriptor for ABI v2, returned by the same
/// `vpaint_plugin_entry` symbol. The host reads the leading `abi_version`
/// field first and dispatches between the v1 and v2 layouts.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PluginDescV2 {
    /// Must equal [`ABI_VERSION_V2`].
    pub abi_version: u32,
    /// NUL-terminated plugin name (UTF-8).
    pub name: *const c_char,
    /// Number of effects in `effects`.
    pub effect_count: u32,
    /// Pointer to `effect_count` [`EffectDescV2`] values.
    pub effects: *const EffectDescV2,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn abi_v2_constants_are_stable() {
        assert_eq!(ABI_VERSION_V2, 2);
        assert_eq!(MAX_PARAMS_V2, 64);
        assert_eq!(PARAM_KIND_FLOAT, 0);
        assert_eq!(PARAM_KIND_COLOR, 4);
        assert_eq!(EFFECT_FLAG_PREVIEW_COMPOSITE, 1);
        assert_eq!(EFFECT_FLAG_PREVIEW_ONLY, 2);
        assert_eq!(EFFECT_FLAG_TOP_LEVEL_MENU, 4);
        assert_eq!(size_of::<PluginDescV2>(), size_of::<PluginDesc>());
    }

    #[test]
    fn abi_constants_are_stable() {
        assert_eq!(ABI_VERSION, 1);
        assert_eq!(abi_version(), 1);
        assert_eq!(MAX_PARAMS, 4);
        assert_eq!(APPLY_OK, 0);
        assert_ne!(APPLY_INVALID, APPLY_OK);
        assert_ne!(APPLY_INTERNAL, APPLY_OK);
    }

    #[test]
    fn option_apply_fn_is_nullable_pointer_sized() {
        assert_eq!(size_of::<Option<ApplyFn>>(), size_of::<ApplyFn>());
        assert!(Option::<ApplyFn>::None.is_none());
    }

    #[test]
    fn descriptors_are_constructible_without_unsafe() {
        let param = ParamDesc {
            name: core::ptr::null(),
            min: 0.0,
            max: 1.0,
            default_value: 0.5,
            step: 0.05,
        };
        let effect = EffectDesc {
            name: core::ptr::null(),
            param_count: 1,
            params: [param, param, param, param],
            apply: None,
        };
        let plugin = PluginDesc {
            abi_version: ABI_VERSION,
            name: core::ptr::null(),
            effect_count: 1,
            effects: &effect,
        };
        assert_eq!(plugin.abi_version, ABI_VERSION);
        assert_eq!(plugin.effect_count, 1);
        assert_eq!(effect.param_count, 1);
        assert_eq!(effect.params[0].max, 1.0);
        assert!(effect.apply.is_none());
    }

    #[test]
    fn safe_extern_fn_coerces_to_apply_fn() {
        extern "C" fn identity(
            _input: *const u8,
            _width: u32,
            _height: u32,
            _params: *const f32,
            _param_count: u32,
            _output: *mut u8,
        ) -> i32 {
            APPLY_OK
        }

        let apply: ApplyFn = identity;
        assert!(Some(apply).is_some());
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn c_layout_matches_the_documented_abi() {
        // VpaintParam: pointer + 4 floats = 8 + 16 bytes.
        assert_eq!(size_of::<ParamDesc>(), 24);
        assert_eq!(offset_of!(ParamDesc, name), 0);
        assert_eq!(offset_of!(ParamDesc, min), 8);
        assert_eq!(offset_of!(ParamDesc, max), 12);
        assert_eq!(offset_of!(ParamDesc, default_value), 16);
        assert_eq!(offset_of!(ParamDesc, step), 20);

        // VpaintEffect: name ptr, count (+pad), params[4], apply fn ptr.
        assert_eq!(size_of::<EffectDesc>(), 120);
        assert_eq!(offset_of!(EffectDesc, name), 0);
        assert_eq!(offset_of!(EffectDesc, param_count), 8);
        assert_eq!(offset_of!(EffectDesc, params), 16);
        assert_eq!(offset_of!(EffectDesc, apply), 112);

        // VpaintPlugin: version (+pad), name ptr, effect_count (+pad), effects ptr.
        assert_eq!(size_of::<PluginDesc>(), 32);
        assert_eq!(offset_of!(PluginDesc, abi_version), 0);
        assert_eq!(offset_of!(PluginDesc, name), 8);
        assert_eq!(offset_of!(PluginDesc, effect_count), 16);
        assert_eq!(offset_of!(PluginDesc, effects), 24);
    }
}

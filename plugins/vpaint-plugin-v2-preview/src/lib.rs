//! ABI v2 sample plugin demonstrating typed parameters and a composite,
//! preview-only live preview. Build with
//! `cargo build -p vpaint-plugin-v2-preview`.

#![deny(unsafe_op_in_unsafe_fn)]

use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;

use vpaint_plugin::{
    ABI_VERSION_V2, APPLY_INTERNAL, APPLY_INVALID, APPLY_OK, ApplyFn,
    EFFECT_FLAG_PREVIEW_COMPOSITE, EFFECT_FLAG_PREVIEW_ONLY, EffectDescV2, MAX_PARAMS_V2,
    PARAM_KIND_BOOL, PARAM_KIND_CHOICE, PARAM_KIND_COLOR, PARAM_KIND_FLOAT, ParamDescV2,
    PluginDescV2,
};

const PLUGIN_NAME: &[u8] = b"Preview Sample\0";
const EFFECT_NAME: &[u8] = b"Preview Tint\0";
const NAMES: [&[u8]; 4] = [b"Amount\0", b"Invert\0", b"Mode\0", b"Tint\0"];
const CHOICES: [&[u8]; 2] = [b"Normal\0", b"Bright\0"];

const fn param(
    name: &'static [u8],
    kind: u32,
    min: f32,
    max: f32,
    default_value: f32,
    step: f32,
) -> ParamDescV2 {
    ParamDescV2 {
        name: name.as_ptr().cast::<c_char>(),
        kind,
        min,
        max,
        default_value,
        step,
        choice_count: 0,
        choices: std::ptr::null(),
    }
}

const PARAMS: [ParamDescV2; 4] = [
    param(NAMES[0], PARAM_KIND_FLOAT, 0.0, 1.0, 0.6, 0.05),
    param(NAMES[1], PARAM_KIND_BOOL, 0.0, 1.0, 0.0, 1.0),
    ParamDescV2 {
        name: NAMES[2].as_ptr().cast::<c_char>(),
        kind: PARAM_KIND_CHOICE,
        min: 0.0,
        max: 1.0,
        default_value: 0.0,
        step: 1.0,
        choice_count: 2,
        choices: [
            CHOICES[0].as_ptr().cast::<c_char>(),
            CHOICES[1].as_ptr().cast::<c_char>(),
        ]
        .as_ptr(),
    },
    param(
        NAMES[3],
        PARAM_KIND_COLOR,
        0.0,
        0x00ff_ffff as f32,
        0x336699 as f32,
        1.0,
    ),
];

struct SyncEffects([EffectDescV2; 1]);
// SAFETY: immutable static descriptor data.
unsafe impl Sync for SyncEffects {}
struct SyncPlugin(PluginDescV2);
// SAFETY: immutable static descriptor data.
unsafe impl Sync for SyncPlugin {}

static EFFECTS: SyncEffects = SyncEffects([EffectDescV2 {
    name: EFFECT_NAME.as_ptr().cast::<c_char>(),
    param_count: PARAMS.len() as u32,
    params: PARAMS.as_ptr(),
    apply: Some(apply_preview as ApplyFn),
    flags: EFFECT_FLAG_PREVIEW_COMPOSITE | EFFECT_FLAG_PREVIEW_ONLY,
}]);

static PLUGIN: SyncPlugin = SyncPlugin(PluginDescV2 {
    abi_version: ABI_VERSION_V2,
    name: PLUGIN_NAME.as_ptr().cast::<c_char>(),
    effect_count: EFFECTS.0.len() as u32,
    effects: EFFECTS.0.as_ptr(),
});

/// ABI v2 entry point; the leading field lets the host dispatch the layout.
#[unsafe(no_mangle)]
pub extern "C" fn vpaint_plugin_entry() -> *const PluginDescV2 {
    &PLUGIN.0
}

unsafe extern "C" fn apply_preview(
    input: *const u8,
    width: u32,
    height: u32,
    params: *const f32,
    param_count: u32,
    output: *mut u8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| unsafe {
        if input.is_null() || output.is_null() || width == 0 || height == 0 {
            return APPLY_INVALID;
        }
        if param_count > MAX_PARAMS_V2 as u32 || (param_count > 0 && params.is_null()) {
            return APPLY_INVALID;
        }
        let Some(len) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return APPLY_INVALID;
        };
        let values = if param_count == 0 {
            [0.6, 0.0, 0.0, 0x336699 as f32]
        } else {
            let p = unsafe { slice::from_raw_parts(params, param_count as usize) };
            [
                p.first().copied().unwrap_or(0.6),
                p.get(1).copied().unwrap_or(0.0),
                p.get(2).copied().unwrap_or(0.0),
                p.get(3).copied().unwrap_or(0x336699 as f32),
            ]
        };
        let amount = if values[0].is_finite() {
            values[0].clamp(0.0, 1.0)
        } else {
            0.6
        };
        let invert = values[1] >= 0.5;
        let bright = values[2].round() >= 1.0;
        let tint = values[3].round().max(0.0) as u32;
        let tint = [
            ((tint >> 16) & 0xff) as f32,
            ((tint >> 8) & 0xff) as f32,
            (tint & 0xff) as f32,
        ];
        let source = unsafe { slice::from_raw_parts(input, len) };
        let target = unsafe { slice::from_raw_parts_mut(output, len) };
        for (src, dst) in source.chunks_exact(4).zip(target.chunks_exact_mut(4)) {
            for channel in 0..3 {
                let mut value =
                    f32::from(src[channel]) + (tint[channel] - f32::from(src[channel])) * amount;
                if invert {
                    value = 255.0 - value;
                }
                if bright {
                    value = (value * 1.25).min(255.0);
                }
                dst[channel] = value.round().clamp(0.0, 255.0) as u8;
            }
            dst[3] = src[3];
        }
        APPLY_OK
    }))
    .unwrap_or(APPLY_INTERNAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_descriptor_has_typed_params_and_flags() {
        let desc = unsafe { &*vpaint_plugin_entry() };
        assert_eq!(desc.abi_version, ABI_VERSION_V2);
        let effect = unsafe { &*desc.effects };
        assert_eq!(effect.param_count, 4);
        assert_eq!((effect.flags & EFFECT_FLAG_PREVIEW_COMPOSITE) != 0, true);
        assert_eq!((effect.flags & EFFECT_FLAG_PREVIEW_ONLY) != 0, true);
        let params = unsafe { slice::from_raw_parts(effect.params, effect.param_count as usize) };
        assert_eq!(params[1].kind, PARAM_KIND_BOOL);
        assert_eq!(params[2].kind, PARAM_KIND_CHOICE);
        assert_eq!(params[3].kind, PARAM_KIND_COLOR);
        assert_eq!(params[0].kind, PARAM_KIND_FLOAT);
    }
}

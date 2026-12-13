// Screen-combine pass for `EffectSpec::Glow`.
//
// The glow effect is two-stage: the existing separable Gaussian (`blur.wgsl`)
// blurs the RGB channels, then this pass combines the original `base_tex` with
// the blurred `glow_tex`:
//
//     c' = clamp(1 - (1 - c) * (1 - glow * intensity), 0, 1)
//
// exactly like `vpaint_core::effects::glow`. Alpha is carried over from the
// original pixel byte-identically. All math runs on the stored sRGB-encoded
// values (no linear <-> sRGB conversion).

struct GlowParams {
    // Already sanitized by the CPU side: intensity in [0, 4].
    intensity: f32,
    _p0: f32,
    _p1: f32,
    _p2: f32,
};

@group(0) @binding(0) var<uniform> params: GlowParams;
@group(0) @binding(1) var base_tex: texture_2d<f32>;
@group(0) @binding(2) var glow_tex: texture_2d<f32>;
@group(0) @binding(3) var dst_tex: texture_storage_2d<rgba8unorm, write>;

// The CPU normalizes 8-bit channels as `byte as f32 / 255.0`; recovering the
// byte first keeps the GPU arithmetic identical to the CPU reference.
fn exact_channel(channel: f32) -> f32 {
    let byte = clamp(round(clamp(channel, 0.0, 1.0) * 255.0), 0.0, 255.0);
    return byte / 255.0;
}

// `Rgba8::from_f32` rounds half away from zero; do that explicitly instead of
// relying on the backend's unorm-store tie handling.
fn cpu_round(value: f32) -> f32 {
    let scaled = clamp(value, 0.0, 1.0) * 255.0;
    return floor(scaled + 0.5) / 255.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(dst_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let base_raw = textureLoad(base_tex, coord, 0);
    let glow_raw = textureLoad(glow_tex, coord, 0);

    let c = vec3<f32>(
        exact_channel(base_raw.r),
        exact_channel(base_raw.g),
        exact_channel(base_raw.b),
    );
    // `glow_raw` is the f32 blur accumulator (blur32.wgsl, no intermediate
    // rounding). The CPU glow uses `gaussian_blur`'s u8 result, so quantize the
    // accumulator exactly like `Rgba8::from_f32` before the screen blend.
    let glow = vec3<f32>(
        cpu_round(glow_raw.r),
        cpu_round(glow_raw.g),
        cpu_round(glow_raw.b),
    );

    // The CPU clamps `blur * intensity` into [0, 1] before the screen blend.
    let screen_source = clamp(
        glow * params.intensity,
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let combined = vec3<f32>(1.0)
        - (vec3<f32>(1.0) - c) * (vec3<f32>(1.0) - screen_source);
    let rgb = vec3<f32>(
        cpu_round(combined.r),
        cpu_round(combined.g),
        cpu_round(combined.b),
    );
    textureStore(dst_tex, coord, vec4<f32>(rgb, base_raw.a));
}

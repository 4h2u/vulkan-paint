// Anime4K CNN-S convolution, adapted to WGSL for wgpu 24.
//
// Weights are the MIT-licensed kernels from bloc97/Anime4K
// (Copyright (c) 2019-2021 bloc97):
//   glsl/Restore/Anime4K_Restore_CNN_S.glsl
//   glsl/Upscale/Anime4K_Upscale_CNN_x2_S.glsl
// https://github.com/bloc97/Anime4K
//
// `mat` columns match the GLSL `mat4(...) * sample` product. Border samples
// clamp to the edge, which is what `texOff` does at integer offsets from a
// texel center.

struct ConvParams {
    width: u32,
    height: u32,
    tap_count: u32,
    flags: u32,
    bias: vec4<f32>,
}

struct Tap {
    dx: i32,
    dy: i32,
    group: u32,
    _pad: u32,
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: ConvParams;
@group(0) @binding(1) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> taps: array<Tap>;
@group(0) @binding(3) var<storage, read_write> dst: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> add_image: array<vec4<f32>>;

const FLAT_RESIDUAL_RANGE: f32 = 12.0 / 255.0;

fn add_luma(px: vec4<f32>) -> f32 {
    return dot(px.rgb, vec3<f32>(0.299, 0.587, 0.114));
}

fn source_range(x: i32, y: i32) -> f32 {
    var lo = 1.0;
    var hi = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let sx = clamp(x + dx, 0, i32(params.width) - 1);
            let sy = clamp(y + dy, 0, i32(params.height) - 1);
            let value = add_luma(add_image[u32(sy) * params.width + u32(sx)]);
            lo = min(lo, value);
            hi = max(hi, value);
        }
    }
    return hi - lo;
}

fn sample_at(x: i32, y: i32) -> vec4<f32> {
    let xx = clamp(x, 0, i32(params.width) - 1);
    let yy = clamp(y, 0, i32(params.height) - 1);
    return src[u32(yy) * params.width + u32(xx)];
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.width || gid.y >= params.height) {
        return;
    }
    let relu_split = (params.flags & 1u) != 0u;
    let add_source = (params.flags & 2u) != 0u;
    var acc = params.bias;
    for (var i = 0u; i < params.tap_count; i = i + 1u) {
        let tap = taps[i];
        var sample = sample_at(i32(gid.x) + tap.dx, i32(gid.y) + tap.dy);
        if (relu_split) {
            if (tap.group == 0u) {
                sample = max(sample, vec4<f32>(0.0));
            } else {
                sample = max(-sample, vec4<f32>(0.0));
            }
        }
        acc.x = acc.x + dot(tap.c0, sample);
        acc.y = acc.y + dot(tap.c1, sample);
        acc.z = acc.z + dot(tap.c2, sample);
        acc.w = acc.w + dot(tap.c3, sample);
    }
    let index = gid.y * params.width + gid.x;
    if (add_source) {
        // `acc` is the pre-add residual. On a flat neighborhood keep the
        // source. Otherwise project the residual to luma so a neutral edge
        // cannot grow a one-channel overshoot. Matches `restore()` in
        // vpaint-core.
        let base = add_image[index];
        if (source_range(i32(gid.x), i32(gid.y)) < FLAT_RESIDUAL_RANGE) {
            acc = base;
        } else {
            let y = dot(acc.rgb, vec3<f32>(0.299, 0.587, 0.114));
            acc = vec4<f32>(base.rgb + vec3<f32>(y), base.a);
        }
    }
    dst[index] = acc;
}

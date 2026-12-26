// Anime4K x2 depth-to-space, adapted from Anime4K_Upscale_CNN_x2_S.glsl.
//
// Copyright (c) 2019-2021 bloc97, MIT License.
// https://github.com/bloc97/Anime4K
//
// Output pixel (x, y) reads feature (x/2, y/2), channel (y % 2) * 2 + (x % 2),
// and adds that luma residual to the bilinear sample of the pre-upscale image.
// The bilinear mapping is the pixel-center formula used by the CPU reference:
// texel = (out + 0.5) / out_size * src_size - 0.5, clamp-to-edge.
//
// CNN-S depth-to-space residuals are unequal on flat fields and draw a 2 px
// grid (about 14/255 at 2×, 28/255 at 4× on white). If the source 3×3 luma
// range is below FLAT_RESIDUAL_RANGE, the residual is dropped. Must match
// `vpaint_core::ai_upscale::FLAT_RESIDUAL_RANGE`.

struct DtsParams {
    src_w: u32,
    src_h: u32,
    _pad0: u32,
    _pad1: u32,
}

@group(0) @binding(0) var<uniform> params: DtsParams;
@group(0) @binding(1) var<storage, read> features: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> image: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> dst: array<vec4<f32>>;

const FLAT_RESIDUAL_RANGE: f32 = 12.0 / 255.0;

fn luma_of(px: vec4<f32>) -> f32 {
    return dot(px.rgb, vec3<f32>(0.299, 0.587, 0.114));
}

fn local_range(sx: i32, sy: i32) -> f32 {
    var lo = 1.0;
    var hi = 0.0;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let x = clamp(sx + dx, 0, i32(params.src_w) - 1);
            let y = clamp(sy + dy, 0, i32(params.src_h) - 1);
            let value = luma_of(image[u32(y) * params.src_w + u32(x)]);
            lo = min(lo, value);
            hi = max(hi, value);
        }
    }
    return hi - lo;
}

fn fit_residual(base: vec4<f32>, residual: f32) -> f32 {
    if (residual == 0.0) {
        return 0.0;
    }
    var scale = 1.0;
    for (var c = 0u; c < 3u; c = c + 1u) {
        let next = base[c] + residual;
        if (next > 1.0 && residual > 0.0) {
            scale = min(scale, (1.0 - base[c]) / residual);
        } else if (next < 0.0 && residual < 0.0) {
            scale = min(scale, (0.0 - base[c]) / residual);
        }
    }
    return residual * max(scale, 0.0);
}

fn axis(coord: f32, size: u32) -> vec3<f32> {
    let base = floor(coord);
    let max_i = f32(size) - 1.0;
    return vec3<f32>(clamp(base, 0.0, max_i), clamp(base + 1.0, 0.0, max_i), coord - base);
}

fn bilinear(out_x: u32, out_y: u32, out_w: u32, out_h: u32) -> vec4<f32> {
    let tx = (f32(out_x) + 0.5) / f32(out_w) * f32(params.src_w) - 0.5;
    let ty = (f32(out_y) + 0.5) / f32(out_h) * f32(params.src_h) - 0.5;
    let ax = axis(tx, params.src_w);
    let ay = axis(ty, params.src_h);
    let x0 = u32(ax.x);
    let x1 = u32(ax.y);
    let y0 = u32(ay.x);
    let y1 = u32(ay.y);
    let p00 = image[y0 * params.src_w + x0];
    let p10 = image[y0 * params.src_w + x1];
    let p01 = image[y1 * params.src_w + x0];
    let p11 = image[y1 * params.src_w + x1];
    let top = mix(p00, p10, ax.z);
    let bottom = mix(p01, p11, ax.z);
    return mix(top, bottom, ay.z);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let out_w = params.src_w * 2u;
    let out_h = params.src_h * 2u;
    if (gid.x >= out_w || gid.y >= out_h) {
        return;
    }
    let sx = gid.x / 2u;
    let sy = gid.y / 2u;
    let channel = (gid.y % 2u) * 2u + (gid.x % 2u);
    var residual = features[sy * params.src_w + sx][channel];
    if (local_range(i32(sx), i32(sy)) < FLAT_RESIDUAL_RANGE) {
        residual = 0.0;
    }
    let base = bilinear(gid.x, gid.y, out_w, out_h);
    residual = fit_residual(base, residual);
    dst[gid.y * out_w + gid.x] = base + vec4<f32>(residual);
}

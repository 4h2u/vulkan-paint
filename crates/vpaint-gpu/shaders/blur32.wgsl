// Gaussian blur pass with an `Rgba32Float` accumulator target, used by the
// Glow effect.
//
// The regular `blur.wgsl` writes `Rgba8Unorm` ping-pong textures, which is
// perfect for the GaussianBlur effect but loses precision between the
// horizontal and vertical pass. Glow multiplies the blurred result by an
// intensity of up to 4, so it needs the CPU reference's f32 intermediate:
// this shader mirrors `vpaint_core::effects::gaussian_blur` and stores the raw
// f32 accumulator (both passes), while the combine pass quantizes it exactly
// like `Rgba8::from_f32`.
//
// The taps are the normalized CPU kernel taps, uploaded unchanged. Sampling is
// edge-repeat and alpha is copied (never filtered).

struct BlurParams {
    // (1, 0) for the horizontal pass, (0, 1) for the vertical pass.
    direction: vec2<i32>,
    // Integer kernel radius; the taps array has radius + 1 entries.
    radius: i32,
    _padding: i32,
};

@group(0) @binding(0) var<uniform> params: BlurParams;
@group(0) @binding(1) var<storage, read> taps: array<f32>;
@group(0) @binding(2) var src_tex: texture_2d<f32>;
@group(0) @binding(3) var dst_tex: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dims = textureDimensions(dst_tex);
    if (gid.x >= dst_dims.x || gid.y >= dst_dims.y) {
        return;
    }
    let src_dims = vec2<i32>(textureDimensions(src_tex));
    let max_coord = src_dims - vec2<i32>(1);
    let center = vec2<i32>(i32(gid.x), i32(gid.y));

    var acc = vec3<f32>(0.0);
    let radius = u32(params.radius);
    for (var k: u32 = 0u; k <= radius; k = k + 1u) {
        let weight = taps[k];
        let offset = params.direction * i32(k);
        let left = clamp(center - offset, vec2<i32>(0), max_coord);
        acc = acc + textureLoad(src_tex, left, 0).rgb * weight;
        if (k > 0u) {
            let right = clamp(center + offset, vec2<i32>(0), max_coord);
            acc = acc + textureLoad(src_tex, right, 0).rgb * weight;
        }
    }

    // No clamp/rounding: the combine pass quantizes exactly like the CPU.
    let alpha = textureLoad(src_tex, center, 0).a;
    textureStore(dst_tex, center, vec4<f32>(acc, alpha));
}

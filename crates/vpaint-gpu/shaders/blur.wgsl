// Separable Gaussian blur pass for Vulkan Paint (`EffectSpec::GaussianBlur`).
//
// The blur runs as two dispatches of this shader (ping-pong textures):
//   1. horizontal pass: direction = (1, 0)
//   2. vertical pass:   direction = (0, 1)
//
// It mirrors `vpaint_core::effects::gaussian_blur` exactly:
//   * RGB is convolved on the stored sRGB-encoded values (normalized to [0, 1],
//     no linearization) and clamped to [0, 1] before the unorm store,
//   * the taps are the *same* normalized 1-D kernel computed by the CPU reference
//     (`vpaint_core::effects::gaussian_kernel`) and uploaded as a read-only
//     storage buffer, so there is no `exp()` mismatch between CPU and GPU,
//   * sampling is edge-repeat: out-of-range coordinates are clamped to the
//     surface border,
//   * alpha is copied byte-identically from the source pixel (the CPU reference
//     never filters alpha).

struct BlurParams {
    // (1, 0) for the horizontal pass, (0, 1) for the vertical pass.
    direction: vec2<i32>,
    // Integer kernel radius; the taps array has radius + 1 entries.
    radius: i32,
    _padding: i32,
};

@group(0) @binding(0) var<uniform> params: BlurParams;
// Normalized symmetric taps: taps[k] is the weight for distance k.
@group(0) @binding(1) var<storage, read> taps: array<f32>;
@group(0) @binding(2) var src_tex: texture_2d<f32>;
@group(0) @binding(3) var dst_tex: texture_storage_2d<rgba8unorm, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dims = textureDimensions(dst_tex);
    if (gid.x >= dst_dims.x || gid.y >= dst_dims.y) {
        return;
    }

    let src_dims = vec2<i32>(textureDimensions(src_tex));
    let max_coord = src_dims - vec2<i32>(1);
    let center = vec2<i32>(i32(gid.x), i32(gid.y));

    // Accumulate in f32 in the same left/right-then-symmetric-tap order as the
    // CPU reference. Only RGB is filtered.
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

    // Alpha is not filtered: it is carried over byte-identically.
    let alpha = textureLoad(src_tex, center, 0).a;
    let rgb = clamp(acc, vec3<f32>(0.0), vec3<f32>(1.0));
    textureStore(dst_tex, center, vec4<f32>(rgb, alpha));
}

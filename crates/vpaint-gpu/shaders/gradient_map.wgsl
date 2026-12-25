// GPU GradientMap pass for Vulkan Paint (mode 77).
//
// Kept in its own shader module/pipeline so the large pointwise effect shader
// stays small enough for debug builds and Naga's compile stack. The CPU
// reference is vpaint_core::recolor_effects::gradient_map.
//
// The 256-entry luminance LUT is precomputed on the CPU (including OkLab
// interpolation and gamut mapping) and uploaded as a storage buffer. The GPU
// only evaluates the Rec.601 luma and indexes the LUT, which keeps the result
// bit-exact with the CPU reference.

struct EffectParams {
    mode: u32,
    p0: f32,
    p1: f32,
    p2: f32,
    p3: f32,
    m0: f32,
    m1: f32,
    seed: u32,
};

@group(0) @binding(0) var<uniform> params: EffectParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var dst_tex: texture_storage_2d<rgba8unorm, write>;
// 256 entries, each the mapped RGBA8 value for that luma index.
@group(0) @binding(3) var<storage, read> lut: array<u32>;
@group(0) @binding(4) var<storage, read> aux: array<f32>;

fn exact_channel(channel: f32) -> f32 {
    let byte = clamp(round(clamp(channel, 0.0, 1.0) * 255.0), 0.0, 255.0);
    return byte / 255.0;
}

fn cpu_round(value: f32) -> f32 {
    let scaled = clamp(value, 0.0, 1.0) * 255.0;
    return floor(scaled + 0.5) / 255.0;
}

fn blend_byte(src: u32, other: u32, amount: u32) -> u32 {
    return (src * (255u - amount) + other * amount) / 255u;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(dst_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let src = textureLoad(src_tex, coord, 0);

    // Rec.601 luma, same integer arithmetic as vpaint_core::effects::luma_byte.
    let r = u32(round(exact_channel(src.r) * 255.0));
    let g = u32(round(exact_channel(src.g) * 255.0));
    let b = u32(round(exact_channel(src.b) * 255.0));
    let luma = (299u * r + 587u * g + 114u * b) / 1000u;

    // The LUT stores packed RGBA8 (r | g<<8 | b<<16 | a<<24).
    let packed = lut[luma];
    let mapped_r = packed & 0xFFu;
    let mapped_g = (packed >> 8u) & 0xFFu;
    let mapped_b = (packed >> 16u) & 0xFFu;

    let amount = u32(params.p0);
    var out: vec3<f32>;
    if (amount == 255u) {
        out = vec3<f32>(
            f32(mapped_r) / 255.0,
            f32(mapped_g) / 255.0,
            f32(mapped_b) / 255.0,
        );
    } else {
        out = vec3<f32>(
            f32(blend_byte(r, mapped_r, amount)) / 255.0,
            f32(blend_byte(g, mapped_g, amount)) / 255.0,
            f32(blend_byte(b, mapped_b, amount)) / 255.0,
        );
    }

    let rgb = vec3<f32>(cpu_round(out.r), cpu_round(out.g), cpu_round(out.b));
    textureStore(dst_tex, coord, vec4<f32>(rgb, cpu_round(src.a)));
}

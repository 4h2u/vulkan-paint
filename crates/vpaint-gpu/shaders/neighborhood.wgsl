// Neighborhood effects for Vulkan Paint: Pixelate (mode 7) and EdgeDetect
// (mode 8).
//
// Unlike the pointwise effects (effect.wgsl) these need to read neighbouring
// pixels, so they run as their own compute pass with an input texture. Both
// mirror `vpaint_core::effects` exactly:
//
// * Pixelate: replace the RGB of every pixel with the mean RGB of its clipped
//   `block_size` x `block_size` block (blocks are aligned to the canvas origin
//   and right/bottom blocks are clipped at the border). The mean is the
//   unweighted f32 average of the stored sRGB-encoded RGB channels, accumulated
//   row-major; alpha is copied byte-identically from the source pixel.
// * EdgeDetect: 3x3 Sobel on the Rec. 601 luma of the sRGB-encoded channels,
//   sampled with edge-repeat clamping at the borders. The RGB result is
//   `clamp(clamp(sqrt(gx^2 + gy^2) / 4, 0, 1) * strength, 0, 1)` and alpha is
//   copied byte-identically. The accumulation order matches the CPU reference.

struct NeighborhoodParams {
    // 7 = Pixelate, 8 = EdgeDetect.
    mode: u32,
    // Pixelate block size; already sanitized by the CPU side (1 = identity,
    // otherwise 2..=64).
    block_size: u32,
    // EdgeDetect strength; already sanitized by the CPU side (0..=4).
    strength: f32,
    _padding: u32,
};

@group(0) @binding(0) var<uniform> params: NeighborhoodParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var dst_tex: texture_storage_2d<rgba8unorm, write>;

fn luma(c: vec3<f32>) -> f32 {
    return 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
}

// The CPU reference normalizes 8-bit channels as `byte as f32 / 255.0`.
// Recovering the byte first makes the GPU use the *same* f32 values regardless
// of the backend's unorm -> float conversion (which may differ by one ulp and
// would otherwise shift a block mean across a rounding boundary).
fn exact_channel(channel: f32) -> f32 {
    let byte = clamp(round(clamp(channel, 0.0, 1.0) * 255.0), 0.0, 255.0);
    return byte / 255.0;
}

fn load_rgb(coord: vec2<i32>) -> vec3<f32> {
    let raw = textureLoad(src_tex, coord, 0).rgb;
    return vec3<f32>(exact_channel(raw.r), exact_channel(raw.g), exact_channel(raw.b));
}

// The CPU stores through `Rgba8::from_f32` = `round(clamp(v, 0, 1) * 255)`
// (round half away from zero). Doing the same explicit rounding here avoids the
// backend's unorm-store tie handling at exact `.5` values.
fn cpu_round(value: f32) -> f32 {
    let scaled = clamp(value, 0.0, 1.0) * 255.0;
    return floor(scaled + 0.5) / 255.0;
}

// Rec. 601 luma at an edge-repeat clamped offset (kx, ky) from `center`.
fn sample_luma(center: vec2<i32>, kx: i32, ky: i32, max_coord: vec2<i32>) -> f32 {
    let p = clamp(center + vec2<i32>(kx, ky), vec2<i32>(0), max_coord);
    return luma(load_rgb(p));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dims = textureDimensions(dst_tex);
    if (gid.x >= dst_dims.x || gid.y >= dst_dims.y) {
        return;
    }
    let src_dims = vec2<i32>(textureDimensions(src_tex));
    let max_coord = src_dims - vec2<i32>(1);
    let center = vec2<i32>(i32(gid.x), i32(gid.y));
    let source = textureLoad(src_tex, center, 0);

    var out: vec3<f32>;
    if (params.mode == 7u) {
        // Pixelate: unweighted mean RGB of the clipped block containing the
        // pixel, accumulated row-major exactly like `vpaint_core::pixelate`.
        let block = max(i32(params.block_size), 1);
        let origin = vec2<i32>((center.x / block) * block, (center.y / block) * block);
        var sum = vec3<f32>(0.0);
        var count = 0.0;
        for (var y: i32 = 0; y < block; y = y + 1) {
            let py = origin.y + y;
            if (py >= src_dims.y) {
                break;
            }
            for (var x: i32 = 0; x < block; x = x + 1) {
                let px = origin.x + x;
                if (px >= src_dims.x) {
                    break;
                }
                sum = sum + load_rgb(vec2<i32>(px, py));
                count = count + 1.0;
            }
        }
        out = sum / max(count, 1.0);
    } else if (params.mode == 8u) {
        // EdgeDetect: Sobel gx/gy with the exact CPU expression order.
        let gx = -sample_luma(center, -1, -1, max_coord)
            + sample_luma(center, 1, -1, max_coord)
            - 2.0 * sample_luma(center, -1, 0, max_coord)
            + 2.0 * sample_luma(center, 1, 0, max_coord)
            - sample_luma(center, -1, 1, max_coord)
            + sample_luma(center, 1, 1, max_coord);
        let gy = -sample_luma(center, -1, -1, max_coord)
            - 2.0 * sample_luma(center, 0, -1, max_coord)
            - sample_luma(center, 1, -1, max_coord)
            + sample_luma(center, -1, 1, max_coord)
            + 2.0 * sample_luma(center, 0, 1, max_coord)
            + sample_luma(center, 1, 1, max_coord);
        // `sqrt(gx^2 + gy^2) / 4` normalizes a unit step to 1.0.
        let magnitude = clamp(sqrt(gx * gx + gy * gy) / 4.0, 0.0, 1.0);
        let edge = clamp(magnitude * params.strength, 0.0, 1.0);
        out = vec3<f32>(edge, edge, edge);
    } else if (params.mode == 11u) {
        // Sharpen: 3x3 kernel [0,-1,0; -1,5,-1; 0,-1,0] per RGB channel with
        // edge-repeat; `sharp` is clamped before blending with the original.
        let centre = load_rgb(center);
        let up = load_rgb(clamp(center + vec2<i32>(0, -1), vec2<i32>(0), max_coord));
        let down = load_rgb(clamp(center + vec2<i32>(0, 1), vec2<i32>(0), max_coord));
        let left = load_rgb(clamp(center + vec2<i32>(-1, 0), vec2<i32>(0), max_coord));
        let right = load_rgb(clamp(center + vec2<i32>(1, 0), vec2<i32>(0), max_coord));
        let amount = clamp(params.strength, 0.0, 2.0);
        let sharp = clamp(
            5.0 * centre - left - right - up - down,
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
        out = clamp(centre + (sharp - centre) * amount, vec3<f32>(0.0), vec3<f32>(1.0));
    } else {
        // Emboss: kernel [-2,-1,0; -1,1,1; 0,1,2] on the Rec.601 luma plane,
        // centred at 0.5, mixed towards grey by `amount`.
        let l00 = luma(load_rgb(clamp(center + vec2<i32>(-1, -1), vec2<i32>(0), max_coord)));
        let l01 = luma(load_rgb(clamp(center + vec2<i32>(0, -1), vec2<i32>(0), max_coord)));
        let l10 = luma(load_rgb(clamp(center + vec2<i32>(-1, 0), vec2<i32>(0), max_coord)));
        let l11 = luma(load_rgb(center));
        let l12 = luma(load_rgb(clamp(center + vec2<i32>(1, 0), vec2<i32>(0), max_coord)));
        let l21 = luma(load_rgb(clamp(center + vec2<i32>(0, 1), vec2<i32>(0), max_coord)));
        let l22 = luma(load_rgb(clamp(center + vec2<i32>(1, 1), vec2<i32>(0), max_coord)));
        let convolution = -2.0 * l00 - l01 - l10 + l11 + l12 + l21 + 2.0 * l22;
        let grey = clamp(convolution + 0.5, 0.0, 1.0);
        let amount = clamp(params.strength, 0.0, 2.0);
        let centre = load_rgb(center);
        out = clamp(
            centre + (vec3<f32>(grey) - centre) * amount,
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
    }

    let rgb = vec3<f32>(cpu_round(out.r), cpu_round(out.g), cpu_round(out.b));
    textureStore(dst_tex, center, vec4<f32>(rgb, source.a));
}

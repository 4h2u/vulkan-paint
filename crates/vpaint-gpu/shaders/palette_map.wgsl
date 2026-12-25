// GPU PaletteMap pass for Vulkan Paint (mode 79).
//
// Kept in its own shader module/pipeline so the large pointwise effect shader
// stays small enough for debug builds and Naga's compile stack. The CPU
// reference is vpaint_core::recolor_effects::palette_map.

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

// --- OkLab conversion helpers for PaletteMap (mode 79) ---
// These mirror vpaint_core::recolor_effects exactly.

fn srgb_to_linear(v: f32) -> f32 {
    if (v <= 0.04045) {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn linear_to_srgb(v: f32) -> f32 {
    let c = clamp(v, 0.0, 1.0);
    if (c <= 0.0031308) {
        return c * 12.92;
    }
    return 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

fn rgb_to_oklab(rgb: vec3<f32>) -> vec3<f32> {
    let r = srgb_to_linear(clamp(rgb.r, 0.0, 1.0));
    let g = srgb_to_linear(clamp(rgb.g, 0.0, 1.0));
    let b = srgb_to_linear(clamp(rgb.b, 0.0, 1.0));
    let l = pow(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b, 1.0 / 3.0);
    let m = pow(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b, 1.0 / 3.0);
    let s = pow(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b, 1.0 / 3.0);
    return vec3<f32>(
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    );
}

fn oklab_to_linear_rgb(lab: vec3<f32>) -> vec3<f32> {
    let l = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l3 = l * l * l;
    let m3 = m * m * m;
    let s3 = s * s * s;
    return vec3<f32>(
        4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
        -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
        -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3,
    );
}

fn inside_gamut(rgb: vec3<f32>) -> bool {
    return all(rgb >= vec3<f32>(-0.00001)) && all(rgb <= vec3<f32>(1.00001));
}

fn oklab_to_srgb(lab: vec3<f32>) -> vec3<f32> {
    var scale = 1.0;
    var rgb = oklab_to_linear_rgb(lab);
    for (var i = 0; i < 24; i++) {
        if (inside_gamut(rgb)) {
            break;
        }
        scale *= 0.9;
        rgb = oklab_to_linear_rgb(vec3<f32>(lab.x, lab.y * scale, lab.z * scale));
    }
    return vec3<f32>(
        linear_to_srgb(rgb.r),
        linear_to_srgb(rgb.g),
        linear_to_srgb(rgb.b),
    );
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(dst_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let src = textureLoad(src_tex, coord, 0);
    let c = src.rgb;

    // PaletteMap: soft nearest-palette assignment in OkLab.
    // aux layout: [0..18] = 6 palette colors as (L,a,b) f32 triples,
    // [18] = softness, [19] = strength, [20] = preserve_luminance (0/1).
    let softness = aux[18];
    let strength = aux[19];
    let preserve_lum = aux[20] > 0.5;
    let src_rgb = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
    let lab = rgb_to_oklab(src_rgb);
    let neutral = lab.y * lab.y + lab.z * lab.z <= 0.02 * 0.02;
    let inv_neutral = 1.0 / 0.18;
    let inv_chroma_l = 1.0 / 0.30;
    let inv_chroma_ab = 1.0 / 0.02;
    let inv_softness = 1.0 / (0.002 + softness * 0.20);
    var distances: array<f32, 6>;
    for (var i = 0u; i < 6u; i++) {
        let cand = vec3<f32>(aux[i * 3u], aux[i * 3u + 1u], aux[i * 3u + 2u]);
        let dl = lab.x - cand.x;
        if (neutral) {
            let t = dl * inv_neutral;
            distances[i] = t * t;
        } else {
            let tl = dl * inv_chroma_l;
            let da = lab.y - cand.y;
            let db = lab.z - cand.z;
            distances[i] = tl * tl + (da * da + db * db) * inv_chroma_ab;
        }
    }
    var minimum = distances[0];
    for (var i = 1u; i < 6u; i++) {
        minimum = min(minimum, distances[i]);
    }
    var weights: array<f32, 6>;
    var total = 0.0;
    for (var i = 0u; i < 6u; i++) {
        let w = exp(-(distances[i] - minimum) * inv_softness);
        weights[i] = w;
        total += w;
    }
    if (total <= 1e-7) {
        var nearest = 0u;
        var best = distances[0];
        for (var i = 1u; i < 6u; i++) {
            if (distances[i] < best) {
                best = distances[i];
                nearest = i;
            }
        }
        for (var i = 0u; i < 6u; i++) {
            weights[i] = select(0.0, 1.0, i == nearest);
        }
        total = 1.0;
    }
    let inv_total = 1.0 / total;
    var mapped = vec3<f32>(0.0);
    for (var i = 0u; i < 6u; i++) {
        let cand = vec3<f32>(aux[i * 3u], aux[i * 3u + 1u], aux[i * 3u + 2u]);
        let w = weights[i] * inv_total;
        mapped += cand * w;
    }
    if (preserve_lum) {
        mapped.x = lab.x;
    }
    let mapped_rgb = oklab_to_srgb(mapped);
    let out = vec3<f32>(
        src_rgb.r + (mapped_rgb.r - src_rgb.r) * strength,
        src_rgb.g + (mapped_rgb.g - src_rgb.g) * strength,
        src_rgb.b + (mapped_rgb.b - src_rgb.b) * strength,
    );
    let rgb = vec3<f32>(cpu_round(out.r), cpu_round(out.g), cpu_round(out.b));
    textureStore(dst_tex, coord, vec4<f32>(rgb, cpu_round(src.a)));
}

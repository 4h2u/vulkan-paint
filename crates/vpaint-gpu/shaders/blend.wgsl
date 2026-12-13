// GPU compositor for Vulkan Paint.
//
// One dispatch composites exactly one layer onto the ping-pong accumulator:
//
//   dst = blend_over(base, layer, mode, opacity)
//
// `base_tex` and `src_tex` are `Rgba8Unorm` textures. `textureLoad` therefore
// returns the stored 8-bit sRGB-encoded channel values as unorm floats
// (value / 255). The blend math below intentionally operates on those encoded
// values and mirrors `vpaint_core::blend::blend_over` exactly (the CPU reference
// does the same). No linear <-> sRGB conversion happens in this pass, which
// keeps GPU and CPU results bit-comparable within unorm rounding.
//
// `params.first != 0` means "treat the accumulator as transparent". It is set
// for the first visible layer (the CPU reference starts from a transparent
// surface as well) and for the empty-document clear pass.
//
// `params.has_layer == 0` is the clear pass used when a document has no visible
// layers: every output pixel is fully transparent.

struct LayerParams {
    mode: u32,
    first: u32,
    has_layer: u32,
    opacity: f32,
};

@group(0) @binding(0) var<uniform> params: LayerParams;
@group(0) @binding(1) var base_tex: texture_2d<f32>;
@group(0) @binding(2) var dst_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var src_tex: texture_2d<f32>;

// Blend modes, matching `vpaint_core::BlendMode::shader_id()`:
// 0 Normal, 1 Multiply, 2 Screen, 3 Overlay, 4 Darken, 5 Lighten,
// 6 Difference, 7 Add, 8 ColorBurn, 9 ColorDodge, 10 Reflect, 11 Glow,
// 12 Negation, 13 Xor.
//
// Mirrors `vpaint_core::blend::blend_channel`: inputs and the result are
// clamped into [0, 1] (`unit()` in the core reference).
fn blend_channel(mode: u32, base: f32, src: f32) -> f32 {
    let b = clamp(base, 0.0, 1.0);
    let s = clamp(src, 0.0, 1.0);
    var out: f32;
    if (mode == 0u) {
        out = s;
    } else if (mode == 1u) {
        out = b * s;
    } else if (mode == 2u) {
        out = 1.0 - (1.0 - b) * (1.0 - s);
    } else if (mode == 3u) {
        if (b < 0.5) {
            out = 2.0 * b * s;
        } else {
            out = 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
        }
    } else if (mode == 4u) {
        out = min(b, s);
    } else if (mode == 5u) {
        out = max(b, s);
    } else if (mode == 6u) {
        out = abs(b - s);
    } else if (mode == 7u) {
        out = min(b + s, 1.0);
    } else if (mode == 8u) {
        // ColorBurn: a zero source gives black.
        if (s <= 0.0) {
            out = 0.0;
        } else {
            out = 1.0 - min((1.0 - b) / s, 1.0);
        }
    } else if (mode == 9u) {
        // ColorDodge: a full source gives white.
        if (s >= 1.0) {
            out = 1.0;
        } else {
            out = min(b / (1.0 - s), 1.0);
        }
    } else if (mode == 10u) {
        // Reflect: s == 1 saturates to white.
        if (s >= 1.0) {
            out = 1.0;
        } else {
            out = min((b * b) / (1.0 - s), 1.0);
        }
    } else if (mode == 11u) {
        // Glow: b == 1 saturates to white.
        if (b >= 1.0) {
            out = 1.0;
        } else {
            out = min((s * s) / (1.0 - b), 1.0);
        }
    } else if (mode == 12u) {
        // Negation: 1 - |1 - b - s|.
        out = 1.0 - abs(1.0 - b - s);
    } else if (mode == 13u) {
        // Xor: b + s - 2*b*s.
        out = b + s - 2.0 * b * s;
    } else {
        out = s;
    }
    return clamp(out, 0.0, 1.0);
}

fn blend_rgb(mode: u32, base: vec3<f32>, src: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        blend_channel(mode, base.x, src.x),
        blend_channel(mode, base.y, src.y),
        blend_channel(mode, base.z, src.z),
    );
}

// The CPU stores every compositing step through `Rgba8::from_f32`, which is
// `round(clamp(v, 0, 1) * 255)` with half away from zero. Doing the same
// explicit rounding here (comparison-based, so `x + 0.5` cannot round up in
// f32) makes the per-layer unorm rounding match the CPU exactly.
fn cpu_round(value: f32) -> f32 {
    let scaled = clamp(value, 0.0, 1.0) * 255.0;
    let base = floor(scaled);
    if (scaled - base >= 0.5) {
        return (base + 1.0) / 255.0;
    }
    return base / 255.0;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(dst_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));

    if (params.has_layer == 0u) {
        // No visible layers: the document is fully transparent.
        textureStore(dst_tex, coord, vec4<f32>(0.0, 0.0, 0.0, 0.0));
        return;
    }

    let src = textureLoad(src_tex, coord, 0);
    var base = textureLoad(base_tex, coord, 0);
    if (params.first != 0u) {
        // The CPU reference starts compositing on a transparent surface.
        base = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let sa = clamp(src.a * params.opacity, 0.0, 1.0);
    if (sa <= 0.0) {
        // Transparent source: the CPU reference returns the base untouched.
        textureStore(dst_tex, coord, base);
        return;
    }

    let ba = base.a;
    let out_a = min(sa + ba * (1.0 - sa), 1.0);
    if (out_a <= 0.0) {
        textureStore(dst_tex, coord, vec4<f32>(0.0, 0.0, 0.0, 0.0));
        return;
    }

    // Straight-alpha source-over with the backdrop-aware blend term, exactly
    // like `vpaint_core::blend::blend_over_f32`:
    //
    //   cs'   = (1 - ba) * src.rgb + ba * B(base.rgb, src.rgb)
    //   out   = (sa * cs' + (1 - sa) * ba * base.rgb) / out.a
    //
    // The `(1 - ba)` term keeps the plain source color wherever the backdrop is
    // transparent (nothing to blend the source against).
    let blended = blend_rgb(params.mode, base.rgb, src.rgb);
    let effective = (1.0 - ba) * src.rgb + ba * blended;
    let out_rgb = (sa * effective + (1.0 - sa) * ba * base.rgb) / out_a;
    textureStore(
        dst_tex,
        coord,
        vec4<f32>(
            cpu_round(out_rgb.r),
            cpu_round(out_rgb.g),
            cpu_round(out_rgb.b),
            cpu_round(out_a),
        ),
    );
}

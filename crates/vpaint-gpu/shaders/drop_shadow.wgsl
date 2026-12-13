// DropShadow combine pass.
//
// The CPU reference (`vpaint_core::effects::drop_shadow`) blurs the source alpha
// mask with the existing Gaussian kernel, shifts the blurred mask by
// `(offset_x, offset_y)`, tints it with `color.rgb` and composes the source
// Normal over that shadow. The blur is done by `blur32.wgsl` (f32 accumulators,
// exactly like the CPU's `gaussian_blur`); this pass quantizes the blurred mask
// exactly like `Rgba8::from_f32` and mirrors `blend_over_f32(shadow, source,
// Normal, 1.0)`.

struct DropShadowParams {
    offset: vec2<i32>,
    opacity: f32,
    _padding: f32,
    color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: DropShadowParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var blur_tex: texture_2d<f32>;
@group(0) @binding(3) var dst_tex: texture_storage_2d<rgba8unorm, write>;

// Matches `Rgba8::from_f32`: round(clamp(v, 0, 1) * 255) with half away from
// zero, implemented via a fractional comparison so `x + 0.5` cannot round up.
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
    let source = textureLoad(src_tex, coord, 0);

    // Shadow mask sample: shifted blurred alpha, transparent outside.
    let sample_coord = coord - params.offset;
    var shadow_alpha = 0.0;
    if (sample_coord.x >= 0 && sample_coord.y >= 0
        && sample_coord.x < i32(dims.x) && sample_coord.y < i32(dims.y)) {
        // The CPU quantizes the blurred f32 accumulator to a u8 surface first.
        let blurred_alpha = cpu_round(textureLoad(blur_tex, sample_coord, 0).r);
        shadow_alpha = clamp(blurred_alpha * params.opacity * params.color.a, 0.0, 1.0);
    }

    if (shadow_alpha <= 0.0) {
        // CPU: no shadow here -> copy the source pixel byte-exactly.
        textureStore(
            dst_tex,
            coord,
            vec4<f32>(
                cpu_round(source.r),
                cpu_round(source.g),
                cpu_round(source.b),
                cpu_round(source.a),
            ),
        );
        return;
    }

    // `blend_over_f32(shadow, source, Normal, 1.0)`: base = shadow, top = source.
    let sa = source.a;
    if (sa <= 0.0) {
        // Returns the base (shadow) unchanged.
        textureStore(
            dst_tex,
            coord,
            vec4<f32>(
                cpu_round(params.color.r),
                cpu_round(params.color.g),
                cpu_round(params.color.b),
                cpu_round(shadow_alpha),
            ),
        );
        return;
    }
    let ba = shadow_alpha;
    let out_a = min(sa + ba * (1.0 - sa), 1.0);
    if (out_a <= 0.0) {
        textureStore(dst_tex, coord, vec4<f32>(0.0));
        return;
    }
    let cs = source.rgb;
    let cb = params.color.rgb;
    // Normal blend: `blend_channel` returns the source channel.
    let effective = (1.0 - ba) * cs + ba * cs;
    let out_rgb = (sa * effective + (1.0 - sa) * ba * cb) / out_a;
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

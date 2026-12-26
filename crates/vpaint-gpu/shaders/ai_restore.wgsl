// Integer AI Denoise / AI Sharpen. Must match vpaint-core `ai_restore`.
// Anime4K-inspired, MIT idea, no weights. Copyright remains with the shader
// author of the idea (bloc97); this integer recipe is original to vpaint.

struct Params {
    width: u32,
    height: u32,
    mode: u32,
    gate: u32,
    amount_q: i32,
    radius: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read_write> dst: array<u32>;

fn luma(px: u32) -> i32 {
    let r = i32(px & 0xFFu);
    let g = i32((px >> 8u) & 0xFFu);
    let b = i32((px >> 16u) & 0xFFu);
    return (r * 77 + g * 150 + b * 29) >> 8;
}

fn sample_at(x: i32, y: i32) -> u32 {
    let cx = clamp(x, 0, i32(params.width) - 1);
    let cy = clamp(y, 0, i32(params.height) - 1);
    return src[u32(cy) * params.width + u32(cx)];
}

fn channel(px: u32, shift: u32) -> i32 {
    return i32((px >> shift) & 0xFFu);
}

fn median9(values_in: array<i32, 9>) -> i32 {
    var values = values_in;
    for (var i = 1; i < 9; i = i + 1) {
        let key = values[i];
        var j = i - 1;
        while (j >= 0 && values[j] > key) {
            values[j + 1] = values[j];
            j = j - 1;
        }
        values[j + 1] = key;
    }
    return values[4];
}

fn pack(r: i32, g: i32, b: i32, a: u32) -> u32 {
    return (u32(clamp(r, 0, 255)) & 0xFFu)
        | ((u32(clamp(g, 0, 255)) & 0xFFu) << 8u)
        | ((u32(clamp(b, 0, 255)) & 0xFFu) << 16u)
        | (a << 24u);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.width || gid.y >= params.height) {
        return;
    }
    let x = i32(gid.x);
    let y = i32(gid.y);
    let center = sample_at(x, y);
    let alpha = center & 0xFF000000u;
    if (params.mode == 0u) {
        var red: array<i32, 9>;
        var green: array<i32, 9>;
        var blue: array<i32, 9>;
        var index = 0;
        for (var dy = -1; dy <= 1; dy = dy + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                let px = sample_at(x + dx, y + dy);
                red[index] = channel(px, 0u);
                green[index] = channel(px, 8u);
                blue[index] = channel(px, 16u);
                index = index + 1;
            }
        }
        let amount = params.amount_q;
        let src_r = channel(center, 0u);
        let src_g = channel(center, 8u);
        let src_b = channel(center, 16u);
        let med_r = median9(red);
        let med_g = median9(green);
        let med_b = median9(blue);
        dst[gid.y * params.width + gid.x] = pack(
            src_r + (med_r - src_r) * amount / 256,
            src_g + (med_g - src_g) * amount / 256,
            src_b + (med_b - src_b) * amount / 256,
            alpha >> 24u,
        );
    } else {
        var acc_r = 0;
        var acc_g = 0;
        var acc_b = 0;
        for (var dy = -1; dy <= 1; dy = dy + 1) {
            for (var dx = -1; dx <= 1; dx = dx + 1) {
                let px = sample_at(x + dx, y + dy);
                acc_r = acc_r + channel(px, 0u);
                acc_g = acc_g + channel(px, 8u);
                acc_b = acc_b + channel(px, 16u);
            }
        }
        let src_r = channel(center, 0u);
        let src_g = channel(center, 8u);
        let src_b = channel(center, 16u);
        let amount = params.amount_q;
        dst[gid.y * params.width + gid.x] = pack(
            src_r + amount * (src_r - acc_r / 9) / 256,
            src_g + amount * (src_g - acc_g / 9) / 256,
            src_b + amount * (src_b - acc_b / 9) / 256,
            alpha >> 24u,
        );
    }
}

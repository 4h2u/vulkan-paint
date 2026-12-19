//! Standard `.cube` 3D LUT import (size 2–4) and trilinear application.

use crate::{Rgba8, Surface};

pub const CUBE_LUT_MAX_SIZE: usize = 4;
pub const CUBE_LUT_TABLE_LEN: usize = CUBE_LUT_MAX_SIZE * CUBE_LUT_MAX_SIZE * CUBE_LUT_MAX_SIZE;
pub const MAX_CUBE_INPUT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParsedCubeLut {
    pub size: u8,
    pub table: [Rgba8; CUBE_LUT_TABLE_LEN],
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
}

fn parse_vec3(line: &str, prefix: &str) -> Option<Result<[f32; 3], String>> {
    let rest = line.strip_prefix(prefix)?;
    let values: Vec<&str> = rest.split_whitespace().collect();
    if values.len() != 3 {
        return Some(Err(format!("{prefix} needs three values")));
    }
    let mut result = [0.0; 3];
    for (index, value) in values.into_iter().enumerate() {
        match value.parse::<f32>() {
            Ok(value) if value.is_finite() => result[index] = value,
            _ => return Some(Err(format!("{prefix} contains an invalid number"))),
        }
    }
    Some(Ok(result))
}

pub fn parse_cube_lut(text: &str) -> Result<ParsedCubeLut, String> {
    if text.len() > MAX_CUBE_INPUT_BYTES {
        return Err(format!(
            "cube LUT exceeds the {} byte input limit",
            MAX_CUBE_INPUT_BYTES
        ));
    }
    let mut size = None;
    let mut domain_min = [0.0; 3];
    let mut domain_max = [1.0; 3];
    let mut values = Vec::new();
    for (line_index, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("LUT_3D_SIZE") {
            size = Some(
                rest.trim()
                    .parse::<usize>()
                    .map_err(|_| format!("line {}: invalid LUT_3D_SIZE", line_index + 1))?,
            );
            continue;
        }
        if line.starts_with("LUT_1D_SIZE") {
            return Err(format!(
                "line {}: only LUT_3D_SIZE is supported",
                line_index + 1
            ));
        }
        if let Some(result) = parse_vec3(line, "DOMAIN_MIN") {
            domain_min = result?;
            continue;
        }
        if let Some(result) = parse_vec3(line, "DOMAIN_MAX") {
            domain_max = result?;
            continue;
        }
        if line.starts_with("TITLE") || line.starts_with("COMMENT") {
            continue;
        }
        let channels: Vec<&str> = line.split_whitespace().collect();
        if channels.len() != 3 {
            return Err(format!(
                "line {}: expected three LUT color values",
                line_index + 1
            ));
        }
        let mut rgb = [0.0_f32; 3];
        for (index, channel) in channels.into_iter().enumerate() {
            let value = channel
                .parse::<f32>()
                .map_err(|_| format!("line {}: invalid LUT number", line_index + 1))?;
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(format!(
                    "line {}: LUT values must be finite and within 0..1",
                    line_index + 1
                ));
            }
            rgb[index] = value;
        }
        values.push(rgb);
        let row_limit = size.map_or(CUBE_LUT_TABLE_LEN, |size| {
            size.checked_mul(size)
                .and_then(|n| n.checked_mul(size))
                .unwrap_or(CUBE_LUT_TABLE_LEN + 1)
        });
        if values.len() > row_limit || values.len() > CUBE_LUT_TABLE_LEN {
            return Err(format!(
                "line {}: too many LUT rows for the declared/maximum size",
                line_index + 1
            ));
        }
    }
    let size = size.ok_or_else(|| "missing LUT_3D_SIZE".to_owned())?;
    if !(2..=CUBE_LUT_MAX_SIZE).contains(&size) {
        return Err(format!(
            "LUT_3D_SIZE {size} is unsupported; this build accepts 2..={CUBE_LUT_MAX_SIZE}"
        ));
    }
    let expected = size * size * size;
    for channel in 0..3 {
        if !domain_min[channel].is_finite()
            || !domain_max[channel].is_finite()
            || domain_max[channel] <= domain_min[channel]
        {
            return Err("DOMAIN_MAX must be greater than DOMAIN_MIN in every channel".to_owned());
        }
    }
    if values.len() != expected {
        return Err(format!(
            "LUT size {size} requires {expected} rows, found {}",
            values.len()
        ));
    }
    let mut table = [Rgba8::BLACK; CUBE_LUT_TABLE_LEN];
    for (index, rgb) in values.into_iter().enumerate() {
        table[index] = Rgba8::opaque(
            (rgb[0] * 255.0).round() as u8,
            (rgb[1] * 255.0).round() as u8,
            (rgb[2] * 255.0).round() as u8,
        );
    }
    Ok(ParsedCubeLut {
        size: size as u8,
        table,
        domain_min,
        domain_max,
    })
}

pub fn identity_cube_lut(size: u8) -> ParsedCubeLut {
    let size = size.clamp(2, CUBE_LUT_MAX_SIZE as u8);
    let mut table = [Rgba8::BLACK; CUBE_LUT_TABLE_LEN];
    for b in 0..size as usize {
        for g in 0..size as usize {
            for r in 0..size as usize {
                let scale = 255.0 / (size as f32 - 1.0);
                table[r + size as usize * (g + size as usize * b)] = Rgba8::opaque(
                    (r as f32 * scale).round() as u8,
                    (g as f32 * scale).round() as u8,
                    (b as f32 * scale).round() as u8,
                );
            }
        }
    }
    ParsedCubeLut {
        size,
        table,
        domain_min: [0.0; 3],
        domain_max: [1.0; 3],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn apply_cube_lut(
    input: &Surface,
    size: u8,
    table: &[Rgba8; CUBE_LUT_TABLE_LEN],
    domain_min: [f32; 3],
    domain_max: [f32; 3],
    strength: f32,
) -> Surface {
    let strength = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() || !(2..=CUBE_LUT_MAX_SIZE as u8).contains(&size) {
        return out;
    }
    let n = size as usize;
    let sample = |r: usize, g: usize, b: usize| table[r + n * (g + n * b)];
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let input_rgb = [original.r, original.g, original.b].map(|value| value as f32 / 255.0);
        let mut coords = [0.0_f32; 3];
        let mut low = [0usize; 3];
        let mut high = [0usize; 3];
        let mut frac = [0.0_f32; 3];
        for channel in 0..3 {
            let span = domain_max[channel] - domain_min[channel];
            coords[channel] = if span.is_finite() && span > 0.0 {
                ((input_rgb[channel] - domain_min[channel]) / span).clamp(0.0, 1.0) * (n - 1) as f32
            } else {
                0.0
            };
            low[channel] = coords[channel].floor() as usize;
            high[channel] = (low[channel] + 1).min(n - 1);
            frac[channel] = coords[channel] - low[channel] as f32;
        }
        let mut rgb = [0.0_f32; 3];
        for db in 0..2 {
            for dg in 0..2 {
                for dr in 0..2 {
                    let r = if dr == 0 { low[0] } else { high[0] };
                    let g = if dg == 0 { low[1] } else { high[1] };
                    let b = if db == 0 { low[2] } else { high[2] };
                    let weight = (if dr == 0 { 1.0 - frac[0] } else { frac[0] })
                        * (if dg == 0 { 1.0 - frac[1] } else { frac[1] })
                        * (if db == 0 { 1.0 - frac[2] } else { frac[2] });
                    let color = sample(r, g, b);
                    rgb[0] += color.r as f32 * weight;
                    rgb[1] += color.g as f32 * weight;
                    rgb[2] += color.b as f32 * weight;
                }
            }
        }
        let mix = |old: u8, value: f32| {
            (old as f32 + (value - old as f32) * strength)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        *pixel = Rgba8::new(
            mix(original.r, rgb[0]),
            mix(original.g, rgb[1]),
            mix(original.b, rgb[2]),
            original.a,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;

    #[test]
    fn identity_and_known_cube_transforms_interpolate_and_preserve_alpha() {
        let identity =
            parse_cube_lut("LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1")
                .expect("identity cube");
        let mut surface = Surface::transparent(3, 1);
        surface.set(Point::new(0, 0), Rgba8::new(0, 0, 0, 10));
        surface.set(Point::new(1, 0), Rgba8::new(128, 64, 200, 20));
        surface.set(Point::new(2, 0), Rgba8::new(255, 255, 255, 30));
        let result = apply_cube_lut(
            &surface,
            identity.size,
            &identity.table,
            identity.domain_min,
            identity.domain_max,
            1.0,
        );
        for (before, after) in surface.pixels().iter().zip(result.pixels()) {
            assert_eq!(before.a, after.a);
            assert!(
                before.r.abs_diff(after.r) <= 1
                    && before.g.abs_diff(after.g) <= 1
                    && before.b.abs_diff(after.b) <= 1
            );
        }
        let mut inverse = identity;
        for color in &mut inverse.table[..8] {
            *color = Rgba8::opaque(255 - color.r, 255 - color.g, 255 - color.b);
        }
        let inverted = apply_cube_lut(
            &surface,
            inverse.size,
            &inverse.table,
            inverse.domain_min,
            inverse.domain_max,
            1.0,
        );
        assert_eq!(inverted.pixels()[0], Rgba8::new(255, 255, 255, 10));
        assert_eq!(inverted.pixels()[2], Rgba8::new(0, 0, 0, 30));
        assert_eq!(
            apply_cube_lut(
                &surface,
                identity.size,
                &identity.table,
                identity.domain_min,
                identity.domain_max,
                0.0
            ),
            surface
        );
    }

    #[test]
    fn cube_parser_rejects_bad_sizes_lengths_and_domains() {
        assert!(
            parse_cube_lut("LUT_3D_SIZE 9")
                .expect_err("size")
                .contains("2..=4")
        );
        assert!(
            parse_cube_lut("LUT_3D_SIZE 2\n0 0 0")
                .expect_err("length")
                .contains("requires 8")
        );
        assert!(
            parse_cube_lut("DOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 0 1\nLUT_3D_SIZE 2")
                .expect_err("domain")
                .contains("DOMAIN_MAX")
        );
        assert!(parse_cube_lut("LUT_3D_SIZE 2\nnan 0 0").is_err());
        let too_many = format!("LUT_3D_SIZE 2\n{}", "0 0 0\n".repeat(9));
        assert!(
            parse_cube_lut(&too_many)
                .expect_err("row cap")
                .contains("too many")
        );
        let huge = "0".repeat(MAX_CUBE_INPUT_BYTES + 1);
        assert!(
            parse_cube_lut(&huge)
                .expect_err("input cap")
                .contains("input limit")
        );
    }
}

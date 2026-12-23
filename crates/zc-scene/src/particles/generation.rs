use super::*;

fn normalize_sprite_name(name: &str) -> String {
    let mut s = name.trim();
    if let Some((before_q, _)) = s.split_once('?') {
        s = before_q;
    }
    if let Some((_, tail)) = s.rsplit_once(['/', '\\']) {
        s = tail;
    }
    let mut lower = s.to_ascii_lowercase();
    if let Some(stripped) = lower.strip_suffix(".png") {
        lower = stripped.to_owned();
    }
    if let Some(stripped) = lower.strip_prefix("sprite-") {
        lower = stripped.to_owned();
    }
    lower.replace(['-', ' '], "_")
}

/// Generates a crisp, 4x4 supersampled straight-alpha RGBA8 monochrome texture (`RGB = 255`,
/// tone carried solely in alpha) for any of the 54 Zoidium `particles-plus` sprite names.
///
/// Accepts canonical IDs (`"star_5"`, `"flare_halo"`), filenames (`"star_5.png"`), manifest IDs
/// (`"sprite-star_5"`), or relative URLs (`"./plugins/particles-plus/sprites/star_5.png?v=10"`),
/// case-insensitively. Returns `None` for unrecognized names.
#[must_use]
pub fn generate_particle_sprite_by_name(name: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let canonical = normalize_sprite_name(name);
    let (field, optical) = SpriteField::from_canonical(&canonical)?;

    let dim = size.max(4);
    let dim_usize = dim as usize;
    let inv_dim = 1.0 / dim as f32;
    let mut out = vec![0_u8; dim_usize * dim_usize * 4];

    const SS: usize = 4;
    const INV_SS: f32 = 1.0 / SS as f32;
    const INV_SAMPLES: f32 = 1.0 / (SS * SS) as f32;
    let fade_start = if optical { 0.86_f32 } else { 0.875_f32 };

    for y in 0..dim_usize {
        for x in 0..dim_usize {
            let idx = (y * dim_usize + x) * 4;
            out[idx] = 255;
            out[idx + 1] = 255;
            out[idx + 2] = 255;

            if x == 0 || y == 0 || x + 1 == dim_usize || y + 1 == dim_usize {
                out[idx + 3] = 0;
                continue;
            }

            let mut alpha_sum = 0.0_f32;
            for sy in 0..SS {
                let ny = ((y as f32 + (sy as f32 + 0.5) * INV_SS) * inv_dim) * 2.0 - 1.0;
                for sx in 0..SS {
                    let nx = ((x as f32 + (sx as f32 + 0.5) * INV_SS) * inv_dim) * 2.0 - 1.0;
                    let edge = nx.abs().max(ny.abs());
                    let safety_fade = 1.0 - pp_smoothstep(fade_start, 0.94, edge);
                    let coverage = field.eval(nx, ny).clamp(0.0, 1.0) * safety_fade;
                    alpha_sum += coverage;
                }
            }
            let alpha = (alpha_sum * INV_SAMPLES).clamp(0.0, 1.0);
            out[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }

    Some((dim, dim, out))
}

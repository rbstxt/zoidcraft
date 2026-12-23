use super::*;

/// Clean-room procedural monochrome sprite presets covering CM3 and Particles+ families.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParticleSpriteKind {
    SoftCircle,
    HardCircle,
    Ring,
    DoubleRing,
    Star,
    Spark,
    Flare,
    Polygon,
    SmokeBlob,
    Diamond,
    Cross,
    Dots,
    Square,
    Triangle,
    Hexagon,
    Streak,
}

/// Generates a clean-room monochrome RGBA8 sprite (`size * size * 4` bytes).
///
/// RGB channels are pure white `(255, 255, 255)` with 2x2 supersampled procedural coverage
/// stored solely in alpha, plus a 1px transparent safety border to prevent bilinear edge bleed.
#[must_use]
pub fn generate_particle_sprite(kind: ParticleSpriteKind, size: u32) -> Vec<u8> {
    let dim = size.max(4) as usize;
    let mut out = vec![0_u8; dim * dim * 4];
    let inv_dim = 1.0 / dim as f32;

    const SUB_OFFSETS: [(f32, f32); 4] = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];

    for y in 0..dim {
        for x in 0..dim {
            let idx = (y * dim + x) * 4;
            out[idx] = 255;
            out[idx + 1] = 255;
            out[idx + 2] = 255;

            // Enforce 1px transparent safety border (Spec 04 §5.3.7)
            if x == 0 || y == 0 || x + 1 == dim || y + 1 == dim {
                out[idx + 3] = 0;
                continue;
            }

            let mut alpha_sum = 0.0_f32;
            for &(ox, oy) in &SUB_OFFSETS {
                // Normalized coordinates in [-1, 1] inset slightly inside border
                let nx = ((x as f32 + ox) * inv_dim * 2.0 - 1.0) * 1.04;
                let ny = ((y as f32 + oy) * inv_dim * 2.0 - 1.0) * 1.04;
                alpha_sum += eval_sprite_alpha(kind, nx, ny).clamp(0.0, 1.0);
            }
            let alpha = (alpha_sum * 0.25).clamp(0.0, 1.0);
            out[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }

    out
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn regular_polygon_sdf(x: f32, y: f32, sides: f32, radius: f32) -> f32 {
    let angle = y.atan2(x);
    let sector = TAU / sides;
    let local = ((angle + PI) % sector) - 0.5 * sector;
    let r = (x * x + y * y).sqrt();
    r * local.cos() - radius * (0.5 * sector).cos()
}

fn value_noise_2d(x: f32, y: f32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = x - ix;
    let fy = y - iy;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let a = particle_hash(ix, iy);
    let b = particle_hash(ix + 1.0, iy);
    let c = particle_hash(ix, iy + 1.0);
    let d = particle_hash(ix + 1.0, iy + 1.0);

    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

fn eval_sprite_alpha(kind: ParticleSpriteKind, x: f32, y: f32) -> f32 {
    let r = (x * x + y * y).sqrt();
    let edge = 0.045;

    match kind {
        ParticleSpriteKind::SoftCircle => {
            let falloff = (1.0 - r).clamp(0.0, 1.0);
            falloff * falloff * (3.0 - 2.0 * falloff)
        }
        ParticleSpriteKind::HardCircle => 1.0 - smoothstep(0.86 - edge, 0.86 + edge, r),
        ParticleSpriteKind::Ring => {
            let d = (r - 0.72).abs();
            1.0 - smoothstep(0.08 - edge * 0.5, 0.08 + edge * 0.5, d)
        }
        ParticleSpriteKind::DoubleRing => {
            let d1 = (r - 0.78).abs();
            let d2 = (r - 0.44).abs();
            let a1 = 1.0 - smoothstep(0.055 - edge * 0.4, 0.055 + edge * 0.4, d1);
            let a2 = 1.0 - smoothstep(0.05 - edge * 0.4, 0.05 + edge * 0.4, d2);
            a1.max(a2)
        }
        ParticleSpriteKind::Star => {
            let angle = y.atan2(x) + std::f32::consts::FRAC_PI_2;
            let wave = (angle * 5.0).cos();
            let boundary = 0.58 + 0.30 * wave;
            1.0 - smoothstep(boundary - edge, boundary + edge, r)
        }
        ParticleSpriteKind::Spark => {
            let core = (-r * r * 14.0).exp();
            let h_ray = (-y.abs() * 14.0).exp() * (1.0 - x.abs()).clamp(0.0, 1.0);
            let v_ray = (-x.abs() * 14.0).exp() * (1.0 - y.abs()).clamp(0.0, 1.0);
            let radial_fade = 1.0 - smoothstep(0.82, 1.0, r);
            ((core + 0.85 * (h_ray + v_ray)) * radial_fade).clamp(0.0, 1.0)
        }
        ParticleSpriteKind::Flare => {
            let core = (-r * r * 18.0).exp();
            let halo = (-r * 3.8).exp() * 0.65;
            let angle = y.atan2(x);
            let rays = (angle * 4.0).cos().abs().powf(8.0) * (-r * 3.0).exp() * 0.7;
            let ring = (-((r - 0.55) * 14.0).powi(2)).exp() * 0.25;
            let fade = 1.0 - smoothstep(0.84, 1.0, r);
            ((core + halo + rays + ring) * fade).clamp(0.0, 1.0)
        }
        ParticleSpriteKind::Polygon => {
            let d = regular_polygon_sdf(x, y, 5.0, 0.86);
            1.0 - smoothstep(-edge * 0.5, edge * 0.5, d)
        }
        ParticleSpriteKind::SmokeBlob => {
            let n1 = value_noise_2d(x * 2.5 + 3.1, y * 2.5 + 1.7);
            let n2 = value_noise_2d(x * 5.0 + 7.4, y * 5.0 + 4.2);
            let fbm = 0.65 * n1 + 0.35 * n2;
            let base = (1.0 - r * 1.05).clamp(0.0, 1.0);
            let radial = base * base;
            (radial * (0.45 + 0.95 * fbm)).clamp(0.0, 1.0)
        }
        ParticleSpriteKind::Diamond => {
            let d = x.abs() + y.abs() - 0.84;
            1.0 - smoothstep(-edge, edge, d)
        }
        ParticleSpriteKind::Cross => {
            let bar_h = (y.abs() - 0.16).max(x.abs() - 0.82);
            let bar_v = (x.abs() - 0.16).max(y.abs() - 0.82);
            let d = bar_h.min(bar_v);
            1.0 - smoothstep(-edge * 0.6, edge * 0.6, d)
        }
        ParticleSpriteKind::Dots => {
            let ix = (x / 0.52).round().clamp(-1.0, 1.0);
            let iy = (y / 0.52).round().clamp(-1.0, 1.0);
            let dx = x - ix * 0.52;
            let dy = y - iy * 0.52;
            let dist = (dx * dx + dy * dy).sqrt();
            1.0 - smoothstep(0.14 - edge * 0.5, 0.14 + edge * 0.5, dist)
        }
        ParticleSpriteKind::Square => {
            let d = x.abs().max(y.abs()) - 0.78;
            1.0 - smoothstep(-edge * 0.6, edge * 0.6, d)
        }
        ParticleSpriteKind::Triangle => {
            let d = regular_polygon_sdf(x, -y, 3.0, 0.86);
            1.0 - smoothstep(-edge * 0.6, edge * 0.6, d)
        }
        ParticleSpriteKind::Hexagon => {
            let d = regular_polygon_sdf(x, y, 6.0, 0.86);
            1.0 - smoothstep(-edge * 0.6, edge * 0.6, d)
        }
        ParticleSpriteKind::Streak => {
            let gx = (1.0 - x.abs()).clamp(0.0, 1.0);
            let gy = (-y * y * 48.0).exp();
            (gx * gx * gy).clamp(0.0, 1.0)
        }
    }
}

/* ------------------------------------------- Particles+ 54-sprite catalog */

/// All 54 canonical sprite IDs from Zoidium `plugins/particles-plus/manifest.json`.
pub const ALL_PARTICLE_SPRITE_NAMES: [&str; 54] = [
    "circle",
    "square",
    "triangle",
    "pentagon",
    "hexagon",
    "octagon",
    "diamond",
    "ring_outline",
    "ring_double",
    "triangle_outline",
    "square_outline",
    "rounded_square",
    "rounded_square_outline",
    "hexagon_outline",
    "plus",
    "plus_cut_square",
    "cross",
    "cross_outline",
    "line_horizontal",
    "line_vertical",
    "grid",
    "dot_grid",
    "radial_lines",
    "spiral",
    "snowflake",
    "lattice",
    "concentric_rings",
    "broken_ring",
    "star_5",
    "star_6",
    "star_8",
    "flare_glow_ring",
    "flare_halo",
    "flare_double_halo",
    "flare_blob",
    "flare_orb_soft",
    "flare_burst",
    "flare_burst_soft",
    "flare_needles",
    "flare_starburst_fine",
    "flare_starburst_dust",
    "flare_eight_ray",
    "flare_streak_thin",
    "flare_streak_wide",
    "flare_streak_glow",
    "flare_vertical_streak",
    "flare_crossbeam",
    "flare_fourdot",
    "flare_fourdot_soft",
    "flare_sixdot",
    "flare_ring_streak",
    "flare_ripple",
    "flare_spectral",
    "flare_glint",
];

/// Returns all 54 canonical Zoidium `particles-plus` sprite IDs.
#[must_use]
pub fn all_particle_sprite_names() -> &'static [&'static str] {
    &ALL_PARTICLE_SPRITE_NAMES
}

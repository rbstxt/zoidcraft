use super::*;

#[inline]
pub(crate) fn pp_smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if (edge0 - edge1).abs() <= f32::EPSILON {
        return if value < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(crate) fn pp_gaussian(value: f32, sigma: f32) -> f32 {
    (-((value * value) / (2.0 * sigma * sigma))).exp()
}

#[inline]
pub(crate) fn pp_power_glow(radius: f32, limit: f32, strength: f32, exponent: f32) -> f32 {
    let rem = (1.0 - radius / limit.max(0.001)).clamp(0.0, 1.0);
    rem.powf(exponent) * strength
}

#[inline]
pub(crate) fn pp_ring(radius: f32, ring_r: f32, width: f32, intensity: f32) -> f32 {
    intensity * pp_gaussian(radius - ring_r, width)
}

#[inline]
pub(crate) fn pp_dist_box(x: f32, y: f32, hw: f32, hh: f32) -> f32 {
    let dx = x.abs() - hw;
    let dy = y.abs() - hh;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)
}

#[inline]
pub(crate) fn pp_sd_rounded_box(x: f32, y: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = x.abs() - hw + r;
    let qy = y.abs() - hh + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
pub(crate) fn pp_coverage(dist: f32, feather: f32) -> f32 {
    1.0 - pp_smoothstep(-feather, feather, dist)
}

#[inline]
pub(crate) fn pp_periodic_dist(val: f32, spacing: f32) -> f32 {
    let wrapped = (((val + spacing * 0.5) % spacing) + spacing) % spacing - spacing * 0.5;
    wrapped.abs()
}

#[inline]
pub(crate) fn pp_gaussian_sq(dist_sq: f32, sigma: f32) -> f32 {
    (-(dist_sq / (2.0 * sigma * sigma))).exp()
}

#[inline]
pub(crate) fn pp_segment_dist_sq(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((x - ax) * dx + (y - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    let rx = x - (ax + dx * t);
    let ry = y - (ay + dy * t);
    rx * rx + ry * ry
}

pub(crate) fn pp_regular_polygon_verts(sides: usize, radius: f32, rotation: f32) -> Vec<[f32; 2]> {
    (0..sides)
        .map(|i| {
            let a = rotation + (TAU * i as f32) / sides as f32;
            let (s, c) = a.sin_cos();
            [c * radius, s * radius]
        })
        .collect()
}

pub(crate) fn pp_star_verts(
    points: usize,
    outer_r: f32,
    inner_r: f32,
    rotation: f32,
) -> Vec<[f32; 2]> {
    let total = points * 2;
    (0..total)
        .map(|i| {
            let r = if i % 2 == 0 { outer_r } else { inner_r };
            let a = rotation + (TAU * i as f32) / total as f32;
            let (s, c) = a.sin_cos();
            [c * r, s * r]
        })
        .collect()
}

pub(crate) fn pp_polygon_signed_dist(x: f32, y: f32, verts: &[[f32; 2]]) -> f32 {
    let mut min_d2 = f32::INFINITY;
    let mut inside = false;
    let n = verts.len();
    for i in 0..n {
        let [ax, ay] = verts[i];
        let [bx, by] = verts[(i + 1) % n];
        min_d2 = min_d2.min(pp_segment_dist_sq(x, y, ax, ay, bx, by));
        if (ay > y) != (by > y) && x < ((bx - ax) * (y - ay)) / (by - ay) + ax {
            inside = !inside;
        }
    }
    let min_d = min_d2.sqrt();
    if inside { -min_d } else { min_d }
}

#[inline]
pub(crate) fn pp_angle_dist(a: f32, b: f32) -> f32 {
    let mut d = (a - b).abs() % TAU;
    if d > PI {
        d = TAU - d;
    }
    d
}

#[inline]
pub(crate) fn pp_longitudinal_decay(
    pos: f32,
    near_s: f32,
    near_k: f32,
    far_s: f32,
    far_k: f32,
) -> f32 {
    (pp_gaussian(pos, near_s) * near_k + pp_gaussian(pos, far_s) * far_k).clamp(0.0, 1.0)
}

#[inline]
pub(crate) fn pp_horiz_band(
    x: f32,
    y: f32,
    width: f32,
    near_s: f32,
    near_k: f32,
    far_s: f32,
    far_k: f32,
) -> f32 {
    pp_gaussian(y, width) * pp_longitudinal_decay(x, near_s, near_k, far_s, far_k)
}

#[derive(Copy, Clone)]
pub(crate) struct PpRay {
    ux: f32,
    uy: f32,
    length: f32,
    width: f32,
    intensity: f32,
    start: f32,
    spread: f32,
    fade_start: f32,
    fade_end: f32,
}

impl PpRay {
    pub(crate) fn from_deg(
        deg: f32,
        length: f32,
        width: f32,
        intensity: f32,
        spread: f32,
        fade_start: f32,
        fade_end: f32,
    ) -> Self {
        let rad = deg.to_radians();
        Self {
            ux: rad.cos(),
            uy: rad.sin(),
            length,
            width,
            intensity,
            start: 0.018,
            spread,
            fade_start,
            fade_end,
        }
    }

    #[inline]
    pub(crate) fn eval(&self, x: f32, y: f32) -> f32 {
        let along = x * self.ux + y * self.uy;
        let fade_end_dist = self.length * self.fade_end;
        if along < self.start || along >= fade_end_dist {
            return 0.0;
        }
        let progress = (along / self.length.max(0.001)).clamp(0.0, 1.0);
        let tapered = self.width * (0.98 + 0.48 * self.spread * (1.0 - progress));
        let perp = (x * self.uy - y * self.ux).abs();
        if perp > tapered * 6.0 {
            return 0.0;
        }
        let len_fade = 1.0 - pp_smoothstep(self.length * self.fade_start, fade_end_dist, along);
        let start_fade = pp_smoothstep(self.start, self.start + 0.05, along);
        pp_gaussian(perp, tapered) * len_fade * start_fade * self.intensity
    }
}

pub(crate) fn pp_deterministic_rays(
    count: usize,
    seed: u32,
    len_range: (f32, f32),
    width_range: (f32, f32),
    scale_intensity: f32,
    spread_override: Option<f32>,
) -> Vec<PpRay> {
    let (min_len, max_len) = len_range;
    let (min_w, max_w) = width_range;
    let mut state = seed;
    let mut next = || -> f32 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state as f64 / 4_294_967_296.0) as f32
    };
    (0..count)
        .map(|i| {
            let angle =
                (TAU * i as f32) / count as f32 + (next() - 0.5) * (TAU / count as f32) * 0.22;
            let length = min_len + next() * (max_len - min_len);
            let intensity = (0.35 + next() * 0.48) * scale_intensity;
            let width = min_w + next() * (max_w - min_w);
            let spread = spread_override.unwrap_or_else(|| 1.35 + next() * 0.85);
            PpRay {
                ux: angle.cos(),
                uy: angle.sin(),
                length,
                width,
                intensity,
                start: 0.018,
                spread,
                fade_start: 0.16,
                fade_end: 0.88,
            }
        })
        .collect()
}

pub(crate) fn pp_eval_rays_max(rays: &[PpRay], x: f32, y: f32) -> f32 {
    let mut best = 0.0_f32;
    for r in rays {
        best = best.max(r.eval(x, y));
    }
    best
}

pub(crate) fn pp_eval_rays_screen(rays: &[PpRay], x: f32, y: f32) -> f32 {
    let mut transp = 1.0_f32;
    for r in rays {
        transp *= 1.0 - r.eval(x, y).clamp(0.0, 1.0);
    }
    1.0 - transp
}

#[inline]
pub(crate) fn pp_flare_core(
    r: f32,
    core: f32,
    core_k: f32,
    middle: Option<(f32, f32)>,
    halo: f32,
    halo_k: f32,
) -> f32 {
    let c = (pp_gaussian(r, core) * core_k).clamp(0.0, 1.0);
    let m = middle.map_or(0.0, |(ms, mk)| (pp_gaussian(r, ms) * mk).clamp(0.0, 1.0));
    let h = (pp_gaussian(r, halo) * halo_k).clamp(0.0, 1.0);
    c.max(m).max(h)
}

#[inline]
pub(crate) fn pp_satellites(x: f32, y: f32, pts: &[[f32; 3]], sigma: f32, mult: f32) -> f32 {
    let inv_2s2 = -0.5 / (sigma * sigma);
    let mut best = 0.0_f32;
    for &[px, py, s] in pts {
        let dx = x - px;
        let dy = y - py;
        let d2 = dx * dx + dy * dy;
        best = best.max((d2 * inv_2s2).exp() * s * mult);
    }
    best
}

#[inline]
pub(crate) fn pp_centered_thin_streak(x: f32, y: f32) -> f32 {
    let a = pp_gaussian((x * 0.52).hypot(y * 5.0), 0.11) * 0.46;
    let b = pp_horiz_band(x, y, 0.014, 0.13, 0.26, 0.52, 0.23);
    let c =
        pp_gaussian(y, 0.014) * pp_gaussian(x, 0.60) * 0.10 * pp_smoothstep(0.04, 0.13, x.abs());
    let d = pp_gaussian(y, 0.048) * pp_gaussian(x, 0.50) * 0.10;
    let e = pp_gaussian(x, 0.050) * pp_gaussian(y, 0.024) * 0.17;
    a.max(b).max(c).max(d).max(e).clamp(0.0, 1.0)
}

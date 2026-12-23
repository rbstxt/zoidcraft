use super::*;

/// Exact CM3 deterministic 2D hash PRNG:
/// `R(a, b) = fract(sin(12.9898 * a + 4.1414 * b) * 43758.5453) in [0, 1)`.
#[must_use]
#[allow(clippy::excessive_precision)]
pub fn particle_hash(a: f32, b: f32) -> f32 {
    let raw = (12.9898_f32 * a + 4.1414_f32 * b).sin() * 43758.5453_f32;
    let f = raw - raw.floor();
    if f >= 1.0 { 0.0 } else { f.max(0.0) }
}

/// Particle spawn position distribution (`pdist`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum PositionDistribution {
    #[default]
    Box = 0,
    Sphere = 1,
    Disk = 2,
}

/// Particle initial velocity distribution (`vdist`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum VelocityDistribution {
    #[default]
    Box = 0,
    Sphere = 1,
    Radial = 2,
}

/// Particle blending mode (`blending`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum ParticleBlending {
    #[default]
    Normal = 0,
    Add = 1,
    Subtractive = 2,
    Multiply = 3,
}

/// A single RGBA stop in a 1D particle color or size gradient.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GradientStop {
    pub position: f32,
    pub color: [f32; 4],
}

/// CM3 particle gradient texture width (`DataTexture(Uint8Array(128), 32, 1)`).
pub const CM3_GRADIENT_LUT_SIZE: usize = 32;

fn sample_sorted_gradient(stops: &[GradientStop], t: f32) -> [f32; 4] {
    if stops.is_empty() {
        return [1.0, 1.0, 1.0, 1.0];
    }
    let u = t.clamp(0.0, 1.0);
    if stops.len() == 1 || u <= stops[0].position {
        return stops[0].color;
    }
    let last = stops[stops.len() - 1];
    if u >= last.position {
        return last.color;
    }

    for pair in stops.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if u <= b.position {
            let span = (b.position - a.position).max(1e-6);
            let frac = ((u - a.position) / span).clamp(0.0, 1.0);
            return [
                a.color[0] + (b.color[0] - a.color[0]) * frac,
                a.color[1] + (b.color[1] - a.color[1]) * frac,
                a.color[2] + (b.color[2] - a.color[2]) * frac,
                a.color[3] + (b.color[3] - a.color[3]) * frac,
            ];
        }
    }
    last.color
}

fn ensure_sorted_stops(stops: &[GradientStop]) -> Cow<'_, [GradientStop]> {
    if stops.len() > 1 && !stops.windows(2).all(|w| w[0].position <= w[1].position) {
        let mut sorted = stops.to_vec();
        sorted.sort_by(|a, b| a.position.total_cmp(&b.position));
        Cow::Owned(sorted)
    } else {
        Cow::Borrowed(stops)
    }
}

/// Samples a slice of gradient stops (sorted or unsorted) at `t in [0, 1]`.
#[must_use]
pub fn sample_gradient(stops: &[GradientStop], t: f32) -> [f32; 4] {
    let sorted = ensure_sorted_stops(stops);
    sample_sorted_gradient(&sorted, t)
}

/// Bakes gradient stops into a fixed-length 1D RGBA LUT (default 256 samples).
#[must_use]
pub fn bake_gradient_lut(stops: &[GradientStop], resolution: usize) -> Vec<[f32; 4]> {
    let n = resolution.max(2);
    let sorted = ensure_sorted_stops(stops);
    let mut lut = Vec::with_capacity(n);
    let denom = (n - 1) as f32;
    for i in 0..n {
        lut.push(sample_sorted_gradient(&sorted, i as f32 / denom));
    }
    lut
}

/// Exact CM3 `PZ.object3d.particles.redrawGradient` 32-texel RGBA8 LUT baker.
///
/// Evaluates `stops` at `t = i / 32.0` (`i = 0..32`), quantizing each channel with `floor`
/// (`floor(r * 255 * a)` when `premultiply == true`, matching CM3's `Math.floor(r.r * r.a)`).
#[must_use]
pub fn bake_cm3_gradient_lut_rgba8(
    stops: &[GradientStop],
    premultiply: bool,
) -> [[u8; 4]; CM3_GRADIENT_LUT_SIZE] {
    let mut lut = [[0_u8; 4]; CM3_GRADIENT_LUT_SIZE];
    if stops.is_empty() {
        return [[255, 255, 255, 255]; CM3_GRADIENT_LUT_SIZE];
    }
    let sorted = ensure_sorted_stops(stops);
    for (i, slot) in lut.iter_mut().enumerate() {
        let t = (i as f32) / (CM3_GRADIENT_LUT_SIZE as f32);
        let c = sample_sorted_gradient(&sorted, t);
        let a = c[3].clamp(0.0, 1.0);
        let scale = if premultiply { 255.0 * a } else { 255.0 };
        *slot = [
            (c[0].clamp(0.0, 1.0) * scale).floor().clamp(0.0, 255.0) as u8,
            (c[1].clamp(0.0, 1.0) * scale).floor().clamp(0.0, 255.0) as u8,
            (c[2].clamp(0.0, 1.0) * scale).floor().clamp(0.0, 255.0) as u8,
            (255.0 * a).floor().clamp(0.0, 255.0) as u8,
        ];
    }
    lut
}

/// Samples a 32-texel CM3 RGBA8 gradient LUT using WebGL `LinearFilter` + `ClampToEdge`
/// texel-center addressing (`pos = clamp(u * 32 - 0.5, 0, 31)`).
#[must_use]
pub fn sample_cm3_gradient_lut(lut: &[[u8; 4]; CM3_GRADIENT_LUT_SIZE], u: f32) -> [f32; 4] {
    let pos = (u.clamp(0.0, 1.0) * (CM3_GRADIENT_LUT_SIZE as f32) - 0.5)
        .clamp(0.0, (CM3_GRADIENT_LUT_SIZE - 1) as f32);
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(CM3_GRADIENT_LUT_SIZE - 1);
    let frac = pos - (i0 as f32);
    let inv255 = 1.0 / 255.0;
    let a = lut[i0];
    let b = lut[i1];
    [
        (f32::from(a[0]) + (f32::from(b[0]) - f32::from(a[0])) * frac) * inv255,
        (f32::from(a[1]) + (f32::from(b[1]) - f32::from(a[1])) * frac) * inv255,
        (f32::from(a[2]) + (f32::from(b[2]) - f32::from(a[2])) * frac) * inv255,
        (f32::from(a[3]) + (f32::from(b[3]) - f32::from(a[3])) * frac) * inv255,
    ]
}

/// Converts CM3 vertex shader `vAngle` (radians) to billboard quad vertex rotation (radians).
///
/// CM3's fragment shader rotates UVs by `-vAngle` (`c = cos(-vAngle), s = sin(-vAngle)`),
/// producing a visual **clockwise** rotation for `+vAngle`. Rotating billboard quad vertices
/// requires `-vAngle` to produce the same visual direction.
#[must_use]
pub fn cm3_quad_rotation_rad(v_angle_rad: f32) -> f32 {
    -v_angle_rad
}

/// Exact CM3 particle fragment shader UV rotation (`core-1.0.102.js` `PZ.object3d.particles.fragmentShader`).
///
/// Input `point_coord` is `gl_PointCoord` in `[0, 1]^2` (top-left origin).
#[must_use]
pub fn cm3_rotate_point_sprite_uv(point_coord: [f32; 2], v_angle_rad: f32) -> [f32; 2] {
    let x = point_coord[0] - 0.5;
    let y = 1.0 - point_coord[1] - 0.5;
    let (s, c) = (-v_angle_rad).sin_cos();
    [c * x + s * y + 0.5, c * y - s * x + 0.5]
}

/// Composes a straight-alpha particle sprite sample with a premultiplied gradient color without
/// double-premultiplying (`gl_FragColor = tcolor * vColor` in CM3).
///
/// When `sprite_is_premultiplied` is `true`, `sprite_rgba` already has RGB multiplied by `sprite_a`,
/// so multiplying directly by `v_color_premul` (`[r*a, g*a, b*a, a]`) yields exact single premultiplication.
/// When `sprite_is_premultiplied` is `false` (straight sprite), `sprite_rgba.rgb` is multiplied by
/// `sprite_rgba.a` once before multiplying by `v_color_premul`.
#[must_use]
pub fn compose_particle_fragment_premul(
    sprite_rgba: [f32; 4],
    v_color_premul: [f32; 4],
    sprite_is_premultiplied: bool,
) -> [f32; 4] {
    let s_rgb = if sprite_is_premultiplied {
        [sprite_rgba[0], sprite_rgba[1], sprite_rgba[2]]
    } else {
        let sa = sprite_rgba[3].clamp(0.0, 1.0);
        [
            sprite_rgba[0] * sa,
            sprite_rgba[1] * sa,
            sprite_rgba[2] * sa,
        ]
    };
    [
        s_rgb[0] * v_color_premul[0],
        s_rgb[1] * v_color_premul[1],
        s_rgb[2] * v_color_premul[2],
        sprite_rgba[3] * v_color_premul[3],
    ]
}

/// Stateless deterministic CM3 particle system parameters (Spec 03 §3.8).
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleSystemParams {
    pub count: u32,
    pub rate: f32,
    pub lifetime: f32,
    pub position_dist: PositionDistribution,
    pub origin: Vec3,
    pub position_spread: Vec3,
    pub radius: f32,
    pub radius_spread: f32,
    pub velocity_dist: VelocityDistribution,
    pub velocity: Vec3,
    pub velocity_spread: Vec3,
    pub radial_velocity: f32,
    pub radial_velocity_spread: f32,
    pub gravity: Vec3,
    pub initial_angle_deg: f32,
    pub angle_spread_deg: f32,
    pub angular_velocity_deg: f32,
    pub angular_velocity_spread_deg: f32,
    pub blending: ParticleBlending,
    pub color_gradient: Vec<GradientStop>,
    pub size_gradient: Vec<GradientStop>,
}

impl Default for ParticleSystemParams {
    fn default() -> Self {
        let white = vec![GradientStop {
            position: 0.0,
            color: [1.0, 1.0, 1.0, 1.0],
        }];
        Self {
            count: 0,
            rate: 10.0,
            lifetime: 2.0,
            position_dist: PositionDistribution::Box,
            origin: Vec3::ZERO,
            position_spread: Vec3::ONE,
            radius: 0.0,
            radius_spread: 0.0,
            velocity_dist: VelocityDistribution::Box,
            velocity: Vec3::ZERO,
            velocity_spread: Vec3::ZERO,
            radial_velocity: 0.0,
            radial_velocity_spread: 0.0,
            gravity: Vec3::ZERO,
            initial_angle_deg: 0.0,
            angle_spread_deg: 0.0,
            angular_velocity_deg: 0.0,
            angular_velocity_spread_deg: 0.0,
            blending: ParticleBlending::Normal,
            color_gradient: white.clone(),
            size_gradient: white,
        }
    }
}

impl ParticleSystemParams {
    /// Zoidium's deterministic default particle system (`plugins/core/particle-defaults.js:60-72`).
    #[must_use]
    pub fn zoidium_default() -> Self {
        let size_val = 38.0 / 255.0;
        Self {
            count: 400,
            rate: 200.0,
            lifetime: 3.0,
            position_dist: PositionDistribution::Box,
            origin: Vec3::ZERO,
            position_spread: Vec3::splat(20.0),
            radius: 0.0,
            radius_spread: 0.0,
            velocity_dist: VelocityDistribution::Box,
            velocity: Vec3::ZERO,
            velocity_spread: Vec3::splat(100.0),
            radial_velocity: 0.0,
            radial_velocity_spread: 0.0,
            gravity: Vec3::ZERO,
            initial_angle_deg: 0.0,
            angle_spread_deg: 0.0,
            angular_velocity_deg: 0.0,
            angular_velocity_spread_deg: 0.0,
            blending: ParticleBlending::Normal,
            color_gradient: vec![
                GradientStop {
                    position: 0.0,
                    color: [1.0, 1.0, 1.0, 1.0],
                },
                GradientStop {
                    position: 1.0,
                    color: [1.0, 1.0, 1.0, 0.0],
                },
            ],
            size_gradient: vec![GradientStop {
                position: 0.0,
                color: [size_val, size_val, size_val, 1.0],
            }],
        }
    }
}

/// Evaluated per-particle instance data at a specific simulation timestamp.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ParticleInstance {
    pub position: [f32; 3],
    pub size: f32,
    pub color: [f32; 4],
    pub angle: f32,
    pub alive: bool,
}

#[derive(Copy, Clone)]
struct PreparedParticleParams {
    inv_lifetime: f32,
    half_gravity: Vec3,
    init_angle_rad: f32,
    angle_spread_rad: f32,
    ang_vel_rad: f32,
    ang_vel_spread_rad: f32,
    valid: bool,
}

impl PreparedParticleParams {
    #[inline]
    fn new(params: &ParticleSystemParams) -> Self {
        let valid = params.rate > 0.0 && params.lifetime > 0.0;
        Self {
            inv_lifetime: if valid { 1.0 / params.lifetime } else { 0.0 },
            half_gravity: 0.5 * params.gravity,
            init_angle_rad: params.initial_angle_deg.to_radians(),
            angle_spread_rad: params.angle_spread_deg.to_radians(),
            ang_vel_rad: params.angular_velocity_deg.to_radians(),
            ang_vel_spread_rad: params.angular_velocity_spread_deg.to_radians(),
            valid,
        }
    }
}

#[inline]
fn evaluate_particle_kinematics_prepared(
    pid: u32,
    time: f32,
    params: &ParticleSystemParams,
    prep: &PreparedParticleParams,
) -> Option<(Vec3, f32, f32, bool)> {
    if !prep.valid {
        return None;
    }

    let seed = pid as f32;
    let delay = seed / params.rate;
    if time < delay {
        return Some((params.origin, 0.0, 0.0, false));
    }

    let elapsed = time - delay;
    let cycles_floor = (elapsed * prep.inv_lifetime).floor();
    let tau = elapsed - cycles_floor * params.lifetime;
    let cycle = cycles_floor + 1.0;
    // Exact CM3 `pid` indexing (`0..number-1`): same `pid` drives delay AND every rand() call.
    let k = seed * cycle;
    let u = (tau * prep.inv_lifetime).clamp(0.0, 1.0);

    let r1 = particle_hash(k, seed);
    let r2 = particle_hash(k, 2.0 * seed);
    let r3 = particle_hash(k, 3.0 * seed);

    let spawn_offset = match params.position_dist {
        PositionDistribution::Box => {
            Vec3::new(r1 - 0.5, r2 - 0.5, r3 - 0.5) * params.position_spread
        }
        PositionDistribution::Sphere => {
            let (sin_phi, cos_phi) = (TAU * r1).sin_cos();
            let (sin_theta, cos_theta) = (PI * r2).sin_cos();
            let rho = params.radius + (r3 - 0.5) * params.radius_spread;
            Vec3::new(sin_phi * cos_theta, sin_phi * sin_theta, cos_phi) * rho
        }
        PositionDistribution::Disk => {
            let (sin_phi, cos_phi) = (TAU * r1).sin_cos();
            let rho = params.radius + (r3 - 0.5) * params.radius_spread;
            Vec3::new(sin_phi, 0.0, cos_phi) * rho
        }
    };

    let init_vel = match params.velocity_dist {
        VelocityDistribution::Box => {
            params.velocity + Vec3::new(r3 - 0.5, r2 - 0.5, r1 - 0.5) * params.velocity_spread
        }
        VelocityDistribution::Sphere => {
            let speed = params.radial_velocity + (r3 - 0.5) * params.radial_velocity_spread;
            let dir = if spawn_offset.length_squared() > 1e-8 {
                spawn_offset.normalize()
            } else {
                let (sin_phi, cos_phi) = (TAU * r1).sin_cos();
                let cos_theta = 1.0 - 2.0 * r2;
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                Vec3::new(sin_theta * cos_phi, sin_theta * sin_phi, cos_theta)
            };
            dir * speed
        }
        VelocityDistribution::Radial => {
            let speed = params.radial_velocity + (r3 - 0.5) * params.radial_velocity_spread;
            let dir = if spawn_offset.length_squared() > 1e-8 {
                spawn_offset.normalize()
            } else {
                let (sin_phi, cos_phi) = (TAU * r1).sin_cos();
                Vec3::new(cos_phi, 0.0, sin_phi)
            };
            params.velocity + dir * speed
        }
    };

    let pos = prep.half_gravity * (tau * tau) + init_vel * tau + spawn_offset + params.origin;

    let a0 = prep.init_angle_rad + (r1 - 0.5) * prep.angle_spread_rad;
    let omega = if prep.ang_vel_spread_rad == 0.0 {
        prep.ang_vel_rad
    } else {
        let r_av = particle_hash(k, 10.0);
        prep.ang_vel_rad + (r_av - 0.5) * prep.ang_vel_spread_rad
    };
    let angle = a0 + omega * tau;

    Some((pos, angle, u, true))
}

#[inline]
fn evaluate_particle_with_sorted_gradients(
    pid: u32,
    time: f32,
    params: &ParticleSystemParams,
    prep: &PreparedParticleParams,
    color_stops: &[GradientStop],
    size_stops: &[GradientStop],
) -> ParticleInstance {
    let Some((pos, angle, u, alive)) =
        evaluate_particle_kinematics_prepared(pid, time, params, prep)
    else {
        return ParticleInstance {
            position: params.origin.to_array(),
            size: 0.0,
            color: [0.0, 0.0, 0.0, 0.0],
            angle: 0.0,
            alive: false,
        };
    };

    let (size, color) = if alive {
        (
            sample_sorted_gradient(size_stops, u)[0],
            sample_sorted_gradient(color_stops, u),
        )
    } else {
        (0.0, [0.0, 0.0, 0.0, 0.0])
    };

    ParticleInstance {
        position: pos.to_array(),
        size,
        color,
        angle,
        alive,
    }
}

/// Evaluates a single particle `pid` (`0..count-1`) at simulation clock `time` (seconds).
///
/// Returns straight (unpremultiplied) RGBA in `color` and CM3 vertex-shader `vAngle` (radians)
/// in `angle` (use [`cm3_quad_rotation_rad`] when rotating billboard quad vertices).
#[must_use]
pub fn evaluate_particle(pid: u32, time: f32, params: &ParticleSystemParams) -> ParticleInstance {
    let prep = PreparedParticleParams::new(params);
    let color_stops = ensure_sorted_stops(&params.color_gradient);
    let size_stops = ensure_sorted_stops(&params.size_gradient);
    evaluate_particle_with_sorted_gradients(pid, time, params, &prep, &color_stops, &size_stops)
}

#[inline]
fn sample_cm3_lut_f32_rgba(lut: &[[f32; 4]; CM3_GRADIENT_LUT_SIZE], u: f32) -> [f32; 4] {
    let pos = (u.clamp(0.0, 1.0) * (CM3_GRADIENT_LUT_SIZE as f32) - 0.5)
        .clamp(0.0, (CM3_GRADIENT_LUT_SIZE - 1) as f32);
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(CM3_GRADIENT_LUT_SIZE - 1);
    let frac = pos - (i0 as f32);
    let a = lut[i0];
    let b = lut[i1];
    [
        a[0] + (b[0] - a[0]) * frac,
        a[1] + (b[1] - a[1]) * frac,
        a[2] + (b[2] - a[2]) * frac,
        a[3] + (b[3] - a[3]) * frac,
    ]
}

#[inline]
fn sample_cm3_lut_f32_scalar(lut: &[f32; CM3_GRADIENT_LUT_SIZE], u: f32) -> f32 {
    let pos = (u.clamp(0.0, 1.0) * (CM3_GRADIENT_LUT_SIZE as f32) - 0.5)
        .clamp(0.0, (CM3_GRADIENT_LUT_SIZE - 1) as f32);
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(CM3_GRADIENT_LUT_SIZE - 1);
    let frac = pos - (i0 as f32);
    let a = lut[i0];
    a + (lut[i1] - a) * frac
}

/// Evaluates a single particle `pid` using exact CM3 32-texel RGBA8 `DataTexture` gradient LUT
/// sampling (`redrawGradient` with `LinearFilter` + `ClampToEdge`).
///
/// When `premultiplied_color` is `true`, `color` matches CM3's `vColor` (premultiplied RGB by alpha)
/// directly; when `false`, RGB is unpremultiplied while still preserving 32-texel LUT quantization.
#[must_use]
pub fn evaluate_particle_cm3_lut(
    pid: u32,
    time: f32,
    params: &ParticleSystemParams,
    color_lut: &[[u8; 4]; CM3_GRADIENT_LUT_SIZE],
    size_lut: &[[u8; 4]; CM3_GRADIENT_LUT_SIZE],
) -> ParticleInstance {
    let prep = PreparedParticleParams::new(params);
    let Some((pos, angle, u, alive)) =
        evaluate_particle_kinematics_prepared(pid, time, params, &prep)
    else {
        return ParticleInstance {
            position: params.origin.to_array(),
            size: 0.0,
            color: [0.0, 0.0, 0.0, 0.0],
            angle: 0.0,
            alive: false,
        };
    };

    let (size, color) = if alive {
        (
            sample_cm3_gradient_lut(size_lut, u)[0],
            sample_cm3_gradient_lut(color_lut, u),
        )
    } else {
        (0.0, [0.0, 0.0, 0.0, 0.0])
    };

    ParticleInstance {
        position: pos.to_array(),
        size,
        color,
        angle,
        alive,
    }
}

/// Evaluates all `params.count` particles deterministically at `time` (seconds) using exact CM3
/// 32-texel RGBA8 gradient LUTs (`premultiply_color = true` yields CM3 `vColor` premultiplied RGBA).
#[must_use]
pub fn evaluate_particles_cm3_lut(
    time: f32,
    params: &ParticleSystemParams,
    premultiply_color: bool,
) -> Vec<ParticleInstance> {
    let prep = PreparedParticleParams::new(params);
    let color_lut_u8 = bake_cm3_gradient_lut_rgba8(&params.color_gradient, premultiply_color);
    let size_lut_u8 = bake_cm3_gradient_lut_rgba8(&params.size_gradient, false);
    const INV255: f32 = 1.0 / 255.0;
    let color_lut: [[f32; 4]; CM3_GRADIENT_LUT_SIZE] = color_lut_u8.map(|c| {
        [
            f32::from(c[0]) * INV255,
            f32::from(c[1]) * INV255,
            f32::from(c[2]) * INV255,
            f32::from(c[3]) * INV255,
        ]
    });
    let size_lut: [f32; CM3_GRADIENT_LUT_SIZE] = size_lut_u8.map(|c| f32::from(c[0]) * INV255);

    let mut out = Vec::with_capacity(params.count as usize);
    for pid in 0..params.count {
        let Some((pos, angle, u, alive)) =
            evaluate_particle_kinematics_prepared(pid, time, params, &prep)
        else {
            out.push(ParticleInstance {
                position: params.origin.to_array(),
                size: 0.0,
                color: [0.0, 0.0, 0.0, 0.0],
                angle: 0.0,
                alive: false,
            });
            continue;
        };
        let (size, color) = if alive {
            (
                sample_cm3_lut_f32_scalar(&size_lut, u),
                sample_cm3_lut_f32_rgba(&color_lut, u),
            )
        } else {
            (0.0, [0.0, 0.0, 0.0, 0.0])
        };
        out.push(ParticleInstance {
            position: pos.to_array(),
            size,
            color,
            angle,
            alive,
        });
    }
    out
}

/// Evaluates all `params.count` particles deterministically at `time` (seconds).
#[must_use]
pub fn evaluate_particles(time: f32, params: &ParticleSystemParams) -> Vec<ParticleInstance> {
    let prep = PreparedParticleParams::new(params);
    let color_stops = ensure_sorted_stops(&params.color_gradient);
    let size_stops = ensure_sorted_stops(&params.size_gradient);
    let mut out = Vec::with_capacity(params.count as usize);
    for pid in 0..params.count {
        out.push(evaluate_particle_with_sorted_gradients(
            pid,
            time,
            params,
            &prep,
            &color_stops,
            &size_stops,
        ));
    }
    out
}

/// Computes CM3 view-space perspective point-sprite size in pixels (Spec 03 §3.8).
#[must_use]
pub fn perspective_point_size(size_multiplier: f32, resolution_x: f32, view_distance: f32) -> f32 {
    (size_multiplier * resolution_x * 50.0) / view_distance.max(1e-4)
}

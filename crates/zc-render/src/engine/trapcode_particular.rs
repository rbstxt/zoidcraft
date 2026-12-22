use super::*;

/// Returns the local emitter-space birth offset for a Particular particle.
///
/// Zoidium indexes emitter types as `0 = point`, `1 = box`, `2 = sphere`.
/// The sphere is the reference ellipsoidal shell rather than a filled volume.
pub(super) fn particular_spawn_offset(
    emitter_shape: u32,
    jitter: Vec3,
    _volume_random: f32,
    emitter_size: Vec3,
) -> Vec3 {
    match emitter_shape {
        1 => jitter * emitter_size * 0.5,
        2 => {
            let len = jitter.length();
            if len <= 1e-6 {
                Vec3::ZERO
            } else {
                (jitter / len) * emitter_size * 0.5
            }
        }
        _ => Vec3::ZERO,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ParticularEmissionEvent {
    pub key: i32,
    pub birth: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ParticularEmissionConfig {
    pub behavior: u32,
    pub rate: f32,
    pub burst_count: u32,
    pub burst_interval: f32,
    pub life: f32,
    pub life_random: f32,
}

pub(super) fn particular_emission_events(
    cfg: ParticularEmissionConfig,
    time: f32,
    max_events: usize,
) -> Vec<ParticularEmissionEvent> {
    if max_events == 0 || time < 0.0 || cfg.life <= 0.0 {
        return Vec::new();
    }
    let life_bound = (cfg.life * (1.0 + cfg.life_random.abs() * 0.5)).max(0.0001);
    let flow = if cfg.rate > 0.0 {
        cfg.rate
    } else if cfg.burst_count > 0 {
        cfg.burst_count as f32 / cfg.life.max(0.0001)
    } else {
        0.0
    };
    let base_count = if cfg.burst_count > 0 {
        cfg.burst_count
    } else {
        (flow * cfg.life).round().max(1.0) as u32
    };
    let mut events = Vec::new();
    match cfg.behavior {
        1 => {
            if time >= life_bound {
                return events;
            }
            for idx in 0..base_count.min(max_events as u32) {
                events.push(ParticularEmissionEvent {
                    key: idx as i32,
                    birth: 0.0,
                });
            }
        }
        2 => {
            if base_count == 0 {
                return events;
            }
            let interval = cfg.burst_interval.max(0.05);
            let emit_rate = if cfg.rate <= 0.0 {
                base_count.max(1) as f32
            } else {
                cfg.rate.max(1.0)
            };
            let newest_cycle = (time / interval).floor() as i64;
            let oldest_cycle = ((time - life_bound) / interval).floor().max(0.0) as i64;
            'cycles: for cycle in oldest_cycle..=newest_cycle.max(oldest_cycle) {
                let start = cycle as f32 * interval;
                for idx in 0..base_count {
                    let birth = start + idx as f32 / emit_rate;
                    if birth <= time && time - birth < life_bound {
                        events.push(ParticularEmissionEvent {
                            key: (cycle as i32)
                                .wrapping_mul(131_072)
                                .wrapping_add(idx as i32),
                            birth,
                        });
                        if events.len() >= max_events {
                            break 'cycles;
                        }
                    }
                }
            }
        }
        _ => {
            if flow <= 0.0 {
                return events;
            }
            let newest = (time * flow).floor() as i64;
            let oldest_by_life = ((time - life_bound) * flow).floor() as i64 - 2;
            let oldest_by_cap = newest - max_events as i64 + 1;
            let oldest = oldest_by_life.max(oldest_by_cap).max(0);
            for key in oldest..=newest.max(oldest) {
                let birth = (key + 1) as f32 / flow;
                if birth <= time && time - birth < life_bound {
                    events.push(ParticularEmissionEvent {
                        key: key as i32,
                        birth,
                    });
                }
            }
        }
    }
    if events.len() > max_events {
        let excess = events.len() - max_events;
        events.drain(..excess).for_each(drop);
    }
    events
}

pub(super) fn particular_sim_noise(p: Vec3, time: f32) -> Vec3 {
    let t = time * 0.1;
    Vec3::new(
        (p.x + t).sin() * (p.y * 1.3 - t).cos() + (p.z * 0.7 + t * 0.5).sin(),
        (p.y + t * 1.1).cos() * (p.z * 1.1 + t).sin() + (p.x * 0.9 - t).cos(),
        (p.z + t * 0.9).sin() * (p.x * 1.2 + t).cos() + (p.y * 0.8 - t * 0.7).sin(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ParticularFluidConfig {
    pub force_type: u32,
    pub swirl_enabled: bool,
    pub swirl_scale: f32,
    pub swirl_strength: f32,
    pub seed: f32,
    pub vortex_strength: f32,
    pub vortex_core_size: f32,
    pub vortex_tilt: f32,
    pub vortex_rotate: f32,
    pub center: Vec3,
    pub radius: f32,
    pub time_scale: f32,
}

pub(super) fn particular_apply_fluid_forces(
    pos: Vec3,
    vel: &mut Vec3,
    cfg: &ParticularFluidConfig,
    time: f32,
    dt: f32,
) {
    if cfg.force_type == 0 && cfg.vortex_strength != 0.0 {
        let fd = pos - cfg.center;
        let tilt = cfg.vortex_tilt.to_radians();
        let ct = tilt.cos();
        let st = tilt.sin();
        let tx = fd.x;
        let _ty = fd.y * ct - fd.z * st;
        let tz = fd.y * st + fd.z * ct;
        let vdist = (tx * tx + tz * tz).sqrt().max(1.0);
        let vrad = (cfg.radius * (cfg.vortex_core_size.max(0.0) / 50.0)).max(0.0001);
        if vdist < vrad {
            let swirl = (cfg.vortex_strength / 100.0) * (1.0 - vdist / vrad) * dt * cfg.time_scale;
            let tgvx = (-tz / vdist) * swirl * 100.0;
            let tgvz = (tx / vdist) * swirl * 100.0;
            let tgvy = (vdist * 0.01 + time).sin() * swirl * 10.0;
            let rotate = cfg.vortex_rotate.to_radians();
            let ca = rotate.cos();
            let sa = rotate.sin();
            let fvx = tgvx * ca - tgvz * sa;
            let fvz = tgvx * sa + tgvz * ca;
            vel.x += fvx;
            vel.y += tgvy * ct + fvz * st;
            vel.z += -tgvy * st + fvz * ct;
        }
    }
    if cfg.swirl_enabled && cfg.swirl_strength != 0.0 {
        let n = particular_sim_noise(pos / cfg.swirl_scale.max(0.0001), time + cfg.seed);
        *vel += n * (cfg.swirl_strength * cfg.time_scale * dt);
    }
}

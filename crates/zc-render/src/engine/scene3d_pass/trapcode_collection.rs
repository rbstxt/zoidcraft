use super::*;

impl ProjectRenderEngine {
    pub(super) fn collect_trapcode_object(
        &mut self,
        obj: &Object3D,
        tc_kind: TrapcodeExtendedKind,
        world: Mat4,
        env: &EvalEnv<'_>,
        out: &mut CollectedScene3D,
    ) {
        let world_scale = (world.x_axis.truncate().length()
            + world.y_axis.truncate().length()
            + world.z_axis.truncate().length())
            / 3.0;
        if world_scale <= 1e-6 {
            return;
        }
        let (cast_sh, recv_sh) = object_shadow_flags(obj);
        let color = eval_obj_color_rgb(
            obj,
            &["color", "particleColor", "lineColor", "beamColor"],
            [0.85, 0.92, 1.0],
            env,
        );
        let opacity = eval_obj_percent_or_fraction(obj, &["opacity"], 1.0, env)
            .max(0.0)
            .clamp(0.0, 1.0);
        let seed = eval_obj_i32(obj, &["seed", "randomSeed"], 1, env);
        let t = env.clock_time() as f32;

        match tc_kind {
            TrapcodeExtendedKind::Particular => {
                // Deterministic emission events feed a stepped Euler simulation with wind, mass,
                // drag, turbulence, optional fluid forces, floor bounce, life curves, and sprites.
                let rate = eval_obj_f32(obj, &["particlesPerSec", "rate"], 60.0, env).max(0.0);
                let emitter_behavior =
                    eval_obj_u32(obj, &["emitterBehavior", "behavior"], 0, env).min(2);
                let burst_count = eval_obj_u32(obj, &["burstCount", "burst"], 0, env).min(8192);
                let burst_interval = eval_obj_f32(obj, &["burstInterval"], 1.0, env).max(0.05);
                let lifetime = eval_obj_f32(obj, &["lifetime", "life", "particleLife"], 3.0, env)
                    .clamp(0.05, 60.0);
                let life_random =
                    eval_obj_percent_or_fraction(obj, &["lifeRandom", "lifetimeRandom"], 0.15, env)
                        .clamp(0.0, 0.9);
                let max_particles = if lookup_obj_prop_value(obj, &["count", "number"]).is_some() {
                    eval_obj_u32(obj, &["count", "number"], 64, env).clamp(1, 8192) as usize
                } else {
                    8192usize
                };

                let base_size =
                    eval_obj_f32(obj, &["size", "particleSize"], 3.0, env).clamp(0.05, 100.0);
                let size_random =
                    eval_obj_percent_or_fraction(obj, &["sizeRandom"], 0.2, env).clamp(0.0, 0.95);
                let speed = eval_obj_f32(obj, &["velocity", "speed"], 12.0, env);
                let vel_random_raw =
                    eval_obj_f32(obj, &["velocityRandom", "velocitySpread"], 35.0, env);
                let vel_random = if vel_random_raw > 2.0 {
                    vel_random_raw / 100.0
                } else {
                    vel_random_raw
                }
                .clamp(0.0, 2.0);
                let direction_spread_raw =
                    eval_obj_f32(obj, &["directionSpread", "spreadAngle"], 20.0, env);
                let direction_spread = if direction_spread_raw > 2.0 {
                    direction_spread_raw / 360.0
                } else {
                    direction_spread_raw
                }
                .clamp(0.0, 1.0);
                let velocity_distribution =
                    eval_obj_f32(obj, &["velocityDistribution"], 0.5, env).clamp(0.0, 1.0);
                let emitter_dir = eval_obj_vec3(
                    obj,
                    &["direction", "velocityDirection"],
                    Vec3::new(0.0, 0.25, 0.0),
                    env,
                );
                let emitter_size_scalar = eval_obj_f32(obj, &["emitterSize"], 0.0, env);
                let spread = if emitter_size_scalar > 0.0 {
                    Vec3::splat(emitter_size_scalar)
                } else {
                    eval_obj_vec3(obj, &["emitterSize", "spread"], Vec3::splat(6.0), env)
                };
                let emitter_shape = parse_particular_emitter_shape(obj, env);

                let gravity_direction =
                    eval_obj_vec3(obj, &["gravityDirection"], Vec3::new(0.0, 1.0, 0.0), env)
                        .normalize_or_zero();
                let gravity_direction = if gravity_direction.length_squared() > 1e-8 {
                    gravity_direction
                } else {
                    Vec3::new(0.0, 1.0, 0.0)
                };
                let gravity =
                    if lookup_obj_prop_value(obj, &["gravityVec", "acceleration"]).is_some() {
                        eval_obj_vec3(
                            obj,
                            &["gravityVec", "acceleration"],
                            Vec3::new(0.0, -4.0, 0.0),
                            env,
                        )
                    } else {
                        gravity_direction * eval_obj_f32(obj, &["gravity"], -4.0, env)
                    };
                let wind = eval_obj_vec3(
                    obj,
                    &["wind", "windVec"],
                    Vec3::new(
                        eval_obj_f32(obj, &["windX"], 0.0, env),
                        eval_obj_f32(obj, &["windY"], 0.0, env),
                        eval_obj_f32(obj, &["windZ"], 0.0, env),
                    ),
                    env,
                );
                let mass_base =
                    (eval_obj_f32(obj, &["mass"], 10.0, env).max(0.01) / 10.0).clamp(0.01, 100.0);
                let mass_random =
                    eval_obj_percent_or_fraction(obj, &["massRandom"], 0.0, env).clamp(0.0, 1.0);
                let air_random =
                    eval_obj_percent_or_fraction(obj, &["airResistanceRandom"], 0.0, env)
                        .clamp(0.0, 1.0);
                let air_density = eval_obj_f32(obj, &["airDensity"], 1.0, env).max(0.0);
                let drag = eval_obj_f32(
                    obj,
                    &["drag", "airResistance", "airDrag", "friction"],
                    0.0,
                    env,
                )
                .clamp(0.0, 20.0);
                let turb_amp_raw = eval_obj_f32(
                    obj,
                    &[
                        "turbulence",
                        "turbulenceField",
                        "turbulenceAmplitude",
                        "turbulenceStrength",
                        "turbulenceAffectPosition",
                        "affectPosition",
                        "curlStrength",
                    ],
                    0.0,
                    env,
                )
                .clamp(0.0, 200.0);
                let turb_amp = if lookup_obj_prop_value(obj, &["turbulenceEnabled"]).is_some()
                    && !eval_obj_bool(obj, &["turbulenceEnabled"], false, env)
                {
                    0.0
                } else {
                    turb_amp_raw
                };
                let turb_scale = eval_obj_f32(
                    obj,
                    &["turbulenceScale", "turbulenceFrequency", "curlFrequency"],
                    10.0,
                    env,
                )
                .clamp(0.01, 10000.0);
                let turb_speed =
                    eval_obj_f32(obj, &["turbulenceSpeed", "evolutionSpeed"], 1.0, env)
                        .clamp(0.0, 20.0);

                let fluid_enabled = eval_obj_bool(obj, &["fluidEnabled"], false, env);
                let fluid_force_type = eval_obj_u32(obj, &["fluidForceType"], 0, env).min(1);
                let buoyancy = eval_obj_f32(obj, &["buoyancy"], 5.0, env);
                let fluid_time_scale = eval_obj_f32(obj, &["fluidTimeScale"], 100.0, env) / 100.0;
                let fluid_viscosity = eval_obj_f32(obj, &["fluidViscosity"], 0.0, env).max(0.0);
                let fluid_offset = eval_obj_vec3(obj, &["fluidOffset"], Vec3::ZERO, env);
                let fluid_center = eval_obj_vec3(
                    obj,
                    &["fluidCenter", "spherePosition", "sphericalPosition"],
                    Vec3::ZERO,
                    env,
                ) + fluid_offset;
                let fluid_radius = eval_obj_f32(
                    obj,
                    &["fluidRadius", "sphereRadius", "sphericalRadius"],
                    100.0,
                    env,
                )
                .max(0.0001);
                let fluid_cfg = ParticularFluidConfig {
                    force_type: fluid_force_type,
                    swirl_enabled: eval_obj_bool(obj, &["fluidSwirlEnabled"], false, env),
                    swirl_scale: eval_obj_f32(obj, &["fluidSwirlScale"], 100.0, env).max(0.0001),
                    swirl_strength: eval_obj_f32(obj, &["fluidSwirlStrength"], 100.0, env),
                    seed: eval_obj_f32(obj, &["fluidSeed"], 0.0, env),
                    vortex_strength: eval_obj_f32(obj, &["vortexStrength"], 100.0, env),
                    vortex_core_size: eval_obj_f32(obj, &["vortexCoreSize"], 50.0, env),
                    vortex_tilt: eval_obj_f32(obj, &["fluidVortexTilt"], 0.0, env),
                    vortex_rotate: eval_obj_f32(obj, &["fluidVortexRotate"], 0.0, env),
                    center: fluid_center,
                    radius: fluid_radius,
                    time_scale: fluid_time_scale,
                };

                let has_floor_prop = lookup_obj_prop_value(
                    obj,
                    &[
                        "floorEnabled",
                        "bounceEnabled",
                        "bounceFloor",
                        "floorBounce",
                        "floorY",
                        "floorLevel",
                    ],
                )
                .is_some();
                let floor_enabled = if has_floor_prop {
                    eval_obj_bool(
                        obj,
                        &[
                            "floorEnabled",
                            "bounceEnabled",
                            "bounceFloor",
                            "floorBounce",
                        ],
                        lookup_obj_prop_value(obj, &["floorY", "floorLevel"]).is_some(),
                        env,
                    )
                } else {
                    false
                };
                let reference_bounce = lookup_obj_prop_value(obj, &["bounceEnabled"]).is_some();
                let floor_y = eval_obj_f32(
                    obj,
                    &["floorY", "floorLevel"],
                    if reference_bounce { 0.0 } else { -15.0 },
                    env,
                );
                let restitution = eval_obj_percent_or_fraction(
                    obj,
                    &[
                        "bounceRestitution",
                        "bounceStrength",
                        "restitution",
                        "bounce",
                        "bounciness",
                    ],
                    0.6,
                    env,
                )
                .clamp(0.0, 1.0);

                let init_rot_rad =
                    eval_obj_f32(obj, &["rotation", "initialRotation"], 0.0, env).to_radians();
                let spin_rad =
                    eval_obj_f32(obj, &["rotationSpeed", "spin", "angularVelocity"], 0.0, env)
                        .to_radians();

                let color_stops = parse_particular_color_over_life(obj, color, opacity, env);
                let size_curve = parse_particular_size_over_life(obj, env);
                let blend = parse_particular_blend_mode(obj, env);
                let prewarm = eval_obj_f32(obj, &["preRun", "prewarm"], lifetime * 0.6, env)
                    .clamp(0.0, lifetime * 4.0);
                let sim_t = t + prewarm;

                let max_steps: u32 = if turb_amp > 1e-4 || fluid_enabled {
                    if max_particles > 2048 { 16 } else { 24 }
                } else if floor_enabled {
                    24
                } else {
                    16
                };

                let size_factor = (base_size * 0.025).clamp(0.004, 0.35);
                let alpha_scale = if matches!(blend, ParticleBlend::Additive) {
                    0.65
                } else {
                    1.0
                };
                let seed_f64 = f64::from(seed) + 1.0;
                let emitter_origin = eval_obj_vec3(obj, &["emitterPosition"], Vec3::ZERO, env);
                let mut acceleration = gravity + wind;
                if fluid_enabled && fluid_force_type == 1 {
                    acceleration.y += gravity_direction.y * buoyancy * 10.0;
                }
                let emission_events = particular_emission_events(
                    ParticularEmissionConfig {
                        behavior: emitter_behavior,
                        rate,
                        burst_count,
                        burst_interval,
                        life: lifetime,
                        life_random,
                    },
                    sim_t,
                    max_particles,
                );

                let mut instances = Vec::with_capacity(emission_events.len());
                for event in emission_events {
                    let key = event.key;
                    let age = sim_t - event.birth;
                    if age < 0.0 {
                        continue;
                    }
                    let u_life = text_seeded_random(seed_f64, key, 4) as f32;
                    let life_scale = 1.0 + (u_life - 0.5) * life_random;
                    let p_life = (lifetime * life_scale).max(0.05);
                    if age >= p_life {
                        continue;
                    }
                    let life_t = (age / p_life).clamp(0.0, 1.0);

                    let jx = (text_seeded_random(seed_f64, key, 1) as f32 - 0.5) * 2.0;
                    let jy = (text_seeded_random(seed_f64, key, 2) as f32 - 0.5) * 2.0;
                    let jz = (text_seeded_random(seed_f64, key, 3) as f32 - 0.5) * 2.0;
                    let r4 = text_seeded_random(seed_f64, key, 5) as f32;
                    let jitter = Vec3::new(jx, jy, jz);
                    let mut pos =
                        emitter_origin + particular_spawn_offset(emitter_shape, jitter, r4, spread);

                    let mut vel = if emitter_dir.length_squared() > 1e-8 {
                        emitter_dir.normalize() * speed
                    } else {
                        jitter.normalize_or_zero() * speed
                    };
                    if (velocity_distribution - 0.5).abs() > 1e-6 && vel_random != 0.0 {
                        let rv = text_seeded_random(seed_f64, key, 31) as f32;
                        vel *= 1.0
                            + 2.0
                                * vel_random
                                * (rv.powf(((0.5 - velocity_distribution) * 4.0).exp()) - rv);
                    }
                    let spread_amount = speed.abs() * (vel_random + direction_spread);
                    vel += Vec3::new(
                        text_seeded_random(seed_f64, key, 11) as f32 - 0.5,
                        text_seeded_random(seed_f64, key, 12) as f32 - 0.5,
                        text_seeded_random(seed_f64, key, 13) as f32 - 0.5,
                    ) * spread_amount;

                    let steps = ((age * 16.0).ceil() as u32).clamp(1, max_steps);
                    let dt = age / (steps as f32);
                    let birth_t = event.birth;
                    let mass_var = 1.0
                        + (text_seeded_random(seed_f64, key, 17) as f32 - 0.5) * 2.0 * mass_random;
                    let drag_var = 1.0
                        + (text_seeded_random(seed_f64, key, 23) as f32 - 0.5) * 2.0 * air_random;
                    let mass_div = (mass_base * mass_var).max(0.01);
                    let viscosity = if fluid_enabled { fluid_viscosity } else { 0.0 };

                    for s_idx in 0..steps {
                        let cur_t = birth_t + (s_idx as f32 + 0.5) * dt;
                        if turb_amp != 0.0 {
                            let n = particular_sim_noise(
                                pos / turb_scale.max(0.0001),
                                cur_t * turb_speed,
                            );
                            vel += n * (turb_amp * dt);
                        }
                        if fluid_enabled {
                            particular_apply_fluid_forces(pos, &mut vel, &fluid_cfg, cur_t, dt);
                        }
                        vel += (acceleration / mass_div) * dt;
                        let visc = drag * air_density * drag_var + viscosity;
                        if visc > 0.0 {
                            let damp = (1.0 - (visc / mass_div) * dt * 10.0).max(0.0);
                            vel *= damp;
                        }
                        pos += vel * dt;

                        if floor_enabled && pos.y < floor_y {
                            let pen = floor_y - pos.y;
                            pos.y = floor_y + pen * restitution;
                            if vel.y < 0.0 {
                                vel.y = -vel.y * restitution;
                                vel.x *= 0.88;
                                vel.z *= 0.88;
                            }
                        }
                    }

                    let life_size = eval_particular_size_over_life(&size_curve, life_t);
                    let rand_size_mul =
                        1.0 - size_random * (text_seeded_random(seed_f64, key, 9) as f32);
                    let final_size =
                        (life_size * rand_size_mul * size_factor * world_scale).max(1e-4);
                    if life_size <= 1e-4 {
                        continue;
                    }

                    let rgba = eval_particular_color_over_life(&color_stops, life_t);
                    let a = (rgba[3].clamp(0.0, 1.0) * alpha_scale).clamp(0.0, 1.0);
                    if a <= 1e-4 {
                        continue;
                    }

                    let wp = world.transform_point3(pos);
                    let rot = init_rot_rad
                        + (text_seeded_random(seed_f64, key, 10) as f32 * TAU)
                        + spin_rad * age;
                    instances.push(RenderParticleInstance {
                        position: wp.to_array(),
                        size: final_size,
                        rotation: rot,
                        color: [rgba[0] * a, rgba[1] * a, rgba[2] * a, a],
                        end_position: [0.0; 3],
                        params: [0.0; 4],
                    });
                }

                if !instances.is_empty() {
                    let sprite_asset = eval_obj_str(
                        obj,
                        &["spriteAsset", "texture", "particleTexture", "customSprite"],
                        env,
                    );
                    let sprite_name = eval_obj_str(obj, &["spritePreset", "sprite"], env)
                        .unwrap_or_else(|| "circle_soft".to_owned());
                    let sprite = sprite_asset
                        .as_deref()
                        .and_then(|id| self.ensure_image_asset_texture(env.project, id, false))
                        .or_else(|| self.ensure_particle_sprite_preset_texture(&sprite_name))
                        .or_else(|| self.ensure_particle_sprite_preset_texture("circle_soft"));
                    out.particles.push(PreparedParticlesSpec {
                        instances,
                        sprite,
                        blend,
                    });
                }
            }
            TrapcodeExtendedKind::Form => {
                let raw_nx = eval_obj_u32(obj, &["particlesX", "countX"], 70, env).max(1);
                let raw_ny = eval_obj_u32(obj, &["particlesY", "countY"], 70, env).max(1);
                let raw_nz = eval_obj_u32(obj, &["particlesZ", "countZ"], 3, env).max(1);
                let counts = form_grid_counts(raw_nx, raw_ny, raw_nz);
                let legacy_size = Vec3::new(
                    eval_obj_f32(obj, &["sizeX"], 500.0, env).max(1.0),
                    eval_obj_f32(obj, &["sizeY"], 500.0, env).max(1.0),
                    eval_obj_f32(obj, &["sizeZ"], 500.0, env).max(1.0),
                );
                let base_size = eval_obj_vec3(obj, &["baseFormSize"], legacy_size, env);
                let size = base_size.to_array();
                let base_shape = parse_form_base_shape(obj, env);
                let per_axis = eval_obj_u32(obj, &["baseSizeMode"], 0, env) == 0;
                let model_asset = eval_obj_str(obj, &["modelAsset", "model", "geometryAsset"], env);
                let mask_asset =
                    eval_obj_str(obj, &["maskAsset", "textMaskAsset", "imageLayer"], env);
                let model_scale = eval_obj_f32(obj, &["modelScale"], 100.0, env);
                let displace = eval_obj_f32(
                    obj,
                    &["displace", "fractalDisplace", "fractalAmplitude"],
                    0.0,
                    env,
                );
                let disperse = eval_obj_f32(obj, &["disperse", "dispersion"], 0.0, env);
                let twist_deg =
                    eval_obj_f32(obj, &["twist", "twistDeg", "disperseTwist"], 0.0, env);
                let fractal_scale =
                    eval_obj_f32(obj, &["fScale", "fractalScale", "noiseScale"], 10.0, env)
                        .clamp(0.05, 100.0);
                let fractal_octaves =
                    eval_obj_u32(obj, &["complexity", "fractalOctaves", "octaves"], 3, env)
                        .clamp(1, 8);
                let sphere_strength = eval_obj_f32(
                    obj,
                    &["strength", "sphereStrength", "sphericalFieldStrength"],
                    0.0,
                    env,
                );
                let sphere_radius = eval_obj_f32(
                    obj,
                    &["radius", "sphereRadius", "sphericalFieldRadius"],
                    100.0,
                    env,
                )
                .max(0.0);
                let strings_enabled = eval_obj_bool(
                    obj,
                    &[
                        "stringEnabled",
                        "strings",
                        "stringsEnabled",
                        "enableStrings",
                    ],
                    false,
                    env,
                );
                let particle_size =
                    eval_obj_f32(obj, &["particleSize", "size"], 2.0, env).clamp(0.0, 100.0);

                let mut base_h = fnv1a_hash64(b"trapcode_form_base_v1");
                base_h = hash_u64(
                    base_h,
                    u64::from(counts[0])
                        ^ (u64::from(counts[1]) << 21)
                        ^ (u64::from(counts[2]) << 42)
                        ^ (u64::from(base_shape) << 56)
                        ^ (u64::from(per_axis as u8) << 60),
                );
                for component in size {
                    base_h = hash_u64(base_h, u64::from(component.to_bits()));
                }
                if base_shape == 6 {
                    base_h = hash_u64(base_h, u64::from(model_scale.to_bits()));
                    if let Some(id) = model_asset.as_deref().filter(|id| !id.is_empty()) {
                        base_h = hash_u64(base_h, fnv1a_hash64(id.as_bytes()));
                        base_h = hash_u64(
                            base_h,
                            env.project.assets.get(id).map_or(0, hash_asset_record),
                        );
                    }
                } else if base_shape == 7
                    && let Some(id) = mask_asset.as_deref().filter(|id| !id.is_empty())
                {
                    base_h = hash_u64(base_h, fnv1a_hash64(id.as_bytes()));
                    base_h = hash_u64(
                        base_h,
                        env.project.assets.get(id).map_or(0, hash_asset_record),
                    );
                }

                let params = FormDeformParams {
                    size,
                    displace,
                    disperse,
                    twist_deg,
                    fractal_scale,
                    fractal_octaves,
                    sphere_strength,
                    sphere_radius,
                    time: t,
                    seed,
                };
                let strings_key = strings_enabled.then(|| {
                    let mut h = fnv1a_hash64(b"trapcode_form_strings_v1");
                    h = hash_u64(h, base_h);
                    h = hash_u64(h, u64::from(displace.to_bits()));
                    h = hash_u64(h, u64::from(disperse.to_bits()));
                    h = hash_u64(h, u64::from(twist_deg.to_bits()));
                    h = hash_u64(h, u64::from(fractal_scale.to_bits()));
                    h = hash_u64(h, u64::from(fractal_octaves));
                    h = hash_u64(h, u64::from(sphere_strength.to_bits()));
                    h = hash_u64(h, u64::from(sphere_radius.to_bits()));
                    h = hash_u64(h, u64::from(particle_size.to_bits()));
                    if displace.abs() > 1e-5 {
                        h = hash_f64(h, f64::from(t));
                    }
                    h = hash_u64(h, seed as u64);
                    MeshCacheKey {
                        object_id: obj.id,
                        content_hash: h,
                    }
                });
                let cached_strings = strings_key.and_then(|key| self.touch_cached_mesh(key));
                if !self.form_workspaces.contains_key(&obj.id)
                    && self.form_workspaces.len() >= MAX_FORM_WORKSPACES
                    && let Some((oldest_id, _)) = self
                        .form_workspaces
                        .iter()
                        .min_by_key(|(_, workspace)| workspace.last_used)
                        .map(|(id, workspace)| (*id, workspace.last_used))
                {
                    self.form_workspaces.remove(&oldest_id);
                }
                self.cache_tick = self.cache_tick.wrapping_add(1);
                let form_tick = self.cache_tick;
                let (instances, strings_mesh) = {
                    let workspace = self.form_workspaces.entry(obj.id).or_default();
                    workspace.last_used = form_tick;
                    workspace.ensure_base_with_assets(
                        base_h,
                        counts,
                        size,
                        per_axis,
                        base_shape,
                        FormAssetSource {
                            project: Some(env.project),
                            model_asset: model_asset.as_deref(),
                            model_scale,
                            mask_asset: mask_asset.as_deref(),
                        },
                    );
                    workspace.evaluate_positions(counts, params);

                    let alpha = opacity.clamp(0.0, 1.0);
                    let sprite_size = (particle_size * world_scale).max(0.0);
                    let mut instances = Vec::new();
                    if alpha > 1e-4 && sprite_size > 1e-5 {
                        instances.reserve(workspace.positions.len());
                        for (&pos, &lum) in
                            workspace.positions.iter().zip(workspace.intensities.iter())
                        {
                            let rgb = [
                                (color[0] * lum).clamp(0.0, 1.0),
                                (color[1] * lum).clamp(0.0, 1.0),
                                (color[2] * lum).clamp(0.0, 1.0),
                            ];
                            instances.push(RenderParticleInstance {
                                position: world.transform_point3(pos).to_array(),
                                size: sprite_size,
                                rotation: 0.0,
                                color: [rgb[0] * alpha, rgb[1] * alpha, rgb[2] * alpha, alpha],
                                end_position: [0.0; 3],
                                params: [0.0; 4],
                            });
                        }
                    }
                    let strings_mesh = if strings_enabled && cached_strings.is_none() {
                        build_form_strings_mesh(
                            &workspace.positions,
                            &workspace.intensities,
                            counts,
                            particle_size,
                        )
                    } else {
                        MeshData::empty()
                    };
                    (instances, strings_mesh)
                };

                if !instances.is_empty() {
                    let sprite_asset = eval_obj_str(obj, &["texture", "spriteAsset"], env);
                    let sprite = sprite_asset
                        .as_deref()
                        .and_then(|id| self.ensure_image_asset_texture(env.project, id, false))
                        .or_else(|| self.ensure_particle_sprite_preset_texture("circle_soft"));
                    let blend = if eval_obj_u32(obj, &["blending", "blendMode"], 0, env) == 1 {
                        ParticleBlend::Additive
                    } else {
                        ParticleBlend::Normal
                    };
                    out.particles.push(PreparedParticlesSpec {
                        instances,
                        sprite,
                        blend,
                    });
                }

                if strings_enabled {
                    let cached = if let Some(hit) = cached_strings {
                        Some(hit)
                    } else if strings_mesh.indices.is_empty() {
                        None
                    } else {
                        strings_key.map(|key| {
                            self.insert_cached_mesh(key, &strings_mesh, "zc-trapcode-form-strings")
                        })
                    };
                    if let Some(cached) = cached {
                        let mat_eval = obj
                            .material
                            .as_ref()
                            .map(|m| self.evaluate_material(Some(m), env))
                            .unwrap_or_else(|| EvaluatedMaterial {
                                params: MaterialParams {
                                    shading: ShadingModel::Basic,
                                    base_color: color,
                                    opacity,
                                    blend: if opacity < 0.999 {
                                        MaterialBlend::Normal
                                    } else {
                                        MaterialBlend::Opaque
                                    },
                                    ..Default::default()
                                },
                                ..Default::default()
                            });
                        push_prepared_mesh_3d(
                            out,
                            obj.id,
                            &cached,
                            world,
                            &mat_eval,
                            &HashMap::new(),
                            cast_sh,
                            recv_sh,
                            false,
                        );
                    }
                }
            }
            TrapcodeExtendedKind::Plexus => {
                let count = eval_obj_u32(
                    obj,
                    &["primitiveCount", "count", "points", "vertices"],
                    24,
                    env,
                )
                .min(PLEXUS_MAX_POINTS);
                let radius = eval_obj_f32(obj, &["radius", "size"], 18.0, env).max(1.0);
                let primitive_size =
                    eval_obj_vec3(obj, &["primitiveSize"], Vec3::splat(radius * 2.0), env);
                let primitive_shape = parse_plexus_primitive_shape(obj, env);
                let geometry_type = parse_plexus_geometry_type(obj, env);
                let path_turns = eval_obj_f32(obj, &["pathTurns"], 3.0, env).max(0.0);
                let geometry_offset = eval_obj_vec3(
                    obj,
                    &["geometryPosition", "plexusPosition", "position"],
                    Vec3::ZERO,
                    env,
                );
                let image_asset =
                    eval_obj_str(obj, &["imageLayer", "layerImage", "imageAsset"], env);
                let obj_asset = eval_obj_str(obj, &["objFile", "objAsset", "geometryAsset"], env);
                let max_distance =
                    eval_obj_f32(obj, &["maxDistance", "distance"], radius * 0.85, env).max(0.0);
                let max_connections = eval_obj_u32(obj, &["maxConnections", "connections"], 5, env)
                    .min(PLEXUS_MAX_CONNECTIONS);
                let line_width =
                    eval_obj_f32(obj, &["lineWidth", "beamThickness", "thickness"], 0.25, env)
                        .clamp(0.05, 4.0);
                let point_size = eval_obj_f32(
                    obj,
                    &["pointSize", "vertexSize", "size"],
                    (line_width * 2.2).clamp(0.25, 3.0),
                    env,
                )
                .clamp(0.08, 6.0);
                let noise_amplitude =
                    eval_obj_f32(obj, &["noiseAmplitude", "noise"], radius * 0.14, env);
                let noise_frequency =
                    eval_obj_f32(obj, &["noiseFrequency", "noiseScale"], 0.08, env)
                        .clamp(0.005, 10.0);

                if count > 0 {
                    let cfg = TrapcodePlexusConfig {
                        count,
                        radius,
                        size: primitive_size.to_array(),
                        primitive_shape,
                        max_distance,
                        max_connections,
                        noise_amplitude,
                        noise_frequency,
                        point_size,
                        line_width,
                        time: t,
                        seed,
                    };
                    let geometry = PlexusGeometrySpec {
                        count,
                        geometry_type,
                        primitive_shape,
                        size: primitive_size.to_array(),
                        path_turns,
                        offset: geometry_offset.to_array(),
                        project: Some(env.project),
                        image_asset: image_asset.as_deref(),
                        obj_asset: obj_asset.as_deref(),
                    };
                    let mut instances = build_trapcode_plexus_instances_with_geometry(
                        &cfg,
                        &mut self.plexus_workspace,
                        geometry,
                    );
                    let alpha = opacity.clamp(0.0, 1.0);
                    if alpha > 1e-4 && !instances.is_empty() {
                        let instance_size_scale = world_scale * 0.02;
                        for inst in &mut instances {
                            inst.position = world
                                .transform_point3(Vec3::from_array(inst.position))
                                .to_array();
                            if inst.params[0] > 0.5 {
                                inst.end_position = world
                                    .transform_point3(Vec3::from_array(inst.end_position))
                                    .to_array();
                            }
                            inst.size *= instance_size_scale;
                            if inst.params[0] > 0.5 {
                                inst.size = inst.size.max(0.008 * world_scale);
                            }
                            let rgb = [
                                (inst.color[0] * color[0]).clamp(0.0, 1.0),
                                (inst.color[1] * color[1]).clamp(0.0, 1.0),
                                (inst.color[2] * color[2]).clamp(0.0, 1.0),
                            ];
                            let a = (inst.color[3] * alpha).clamp(0.0, 1.0);
                            inst.color = [rgb[0] * a, rgb[1] * a, rgb[2] * a, a];
                        }
                        instances.retain(|inst| inst.color[3] > 1e-4 && inst.size > 1e-6);
                    } else {
                        instances.clear();
                    }
                    if !instances.is_empty() {
                        let sprite = self.ensure_particle_sprite_preset_texture("circle_soft");
                        out.particles.push(PreparedParticlesSpec {
                            instances,
                            sprite,
                            blend: ParticleBlend::Normal,
                        });
                    }
                }
            }
            TrapcodeExtendedKind::Stroke => {
                let segments = eval_obj_u32(obj, &["segments", "steps", "pathSegments"], 64, env)
                    .clamp(8, 192);
                let radial_segments =
                    eval_obj_u32(obj, &["radialSegments", "tubeSegments"], 10, env).clamp(4, 24);
                let radius =
                    eval_obj_f32(obj, &["radius", "pathRadius", "size"], 16.0, env).max(0.5);
                let thickness =
                    eval_obj_f32(obj, &["thickness", "brushSize", "lineWidth"], 0.75, env)
                        .clamp(0.05, 8.0);
                let turns = eval_obj_f32(obj, &["turns", "loops", "twist"], 2.0, env).max(0.25);
                let start_frac =
                    eval_obj_percent_or_fraction(obj, &["start", "startPercent"], 0.0, env)
                        .clamp(0.0, 0.99);
                let end_frac = eval_obj_percent_or_fraction(obj, &["end", "endPercent"], 1.0, env)
                    .clamp(start_frac + 0.01, 1.0);
                let taper = eval_obj_bool(obj, &["taper", "taperEnabled"], true, env);
                let mut h = fnv1a_hash64(b"trapcode_stroke_v1");
                h = hash_u64(
                    h,
                    u64::from(segments)
                        ^ (u64::from(radial_segments) << 16)
                        ^ (u64::from(taper) << 32),
                );
                h = hash_u64(h, u64::from(radius.to_bits()));
                h = hash_u64(h, u64::from(thickness.to_bits()));
                h = hash_u64(h, u64::from(turns.to_bits()));
                h = hash_u64(h, u64::from(start_frac.to_bits()));
                h = hash_u64(h, u64::from(end_frac.to_bits()));
                h = hash_f64(h, f64::from(t));
                let key = MeshCacheKey {
                    object_id: obj.id,
                    content_hash: h,
                };
                let cached = if let Some(hit) = self.touch_cached_mesh(key) {
                    Some(hit)
                } else {
                    let mesh = build_trapcode_stroke_mesh(
                        segments,
                        radial_segments,
                        radius,
                        thickness,
                        turns,
                        start_frac,
                        end_frac,
                        taper,
                        t,
                    );
                    if mesh.indices.is_empty() {
                        None
                    } else {
                        Some(self.insert_cached_mesh(key, &mesh, "zc-trapcode-stroke"))
                    }
                };
                if let Some(cached) = cached {
                    let mat_eval = obj
                        .material
                        .as_ref()
                        .map(|m| self.evaluate_material(Some(m), env))
                        .unwrap_or_else(|| EvaluatedMaterial {
                            params: MaterialParams {
                                shading: ShadingModel::Basic,
                                base_color: color,
                                opacity,
                                blend: if opacity < 0.999 {
                                    MaterialBlend::Normal
                                } else {
                                    MaterialBlend::Opaque
                                },
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                    push_prepared_mesh_3d(
                        out,
                        obj.id,
                        &cached,
                        world,
                        &mat_eval,
                        &HashMap::new(),
                        cast_sh,
                        recv_sh,
                        false,
                    );
                }
            }
            TrapcodeExtendedKind::Lux => {
                let length = eval_obj_f32(
                    obj,
                    &["length", "beamLength", "reach", "distance"],
                    40.0,
                    env,
                )
                .max(1.0);
                let cone_angle = eval_obj_f32(obj, &["coneAngle", "angle", "spread"], 32.0, env)
                    .clamp(4.0, 82.0);
                let radial_segments =
                    eval_obj_u32(obj, &["radialSegments", "segments"], 24, env).clamp(12, 48);
                let core_radius =
                    eval_obj_f32(obj, &["coreRadius", "radius", "sourceRadius"], 1.2, env)
                        .clamp(0.05, 20.0);
                let intensity =
                    eval_obj_f32(obj, &["intensity", "brightness"], 1.0, env).clamp(0.0, 10.0);
                let mut h = fnv1a_hash64(b"trapcode_lux_v1");
                h = hash_u64(h, u64::from(radial_segments));
                h = hash_u64(h, u64::from(length.to_bits()));
                h = hash_u64(h, u64::from(cone_angle.to_bits()));
                h = hash_u64(h, u64::from(core_radius.to_bits()));
                let key = MeshCacheKey {
                    object_id: obj.id,
                    content_hash: h,
                };
                let cached = if let Some(hit) = self.touch_cached_mesh(key) {
                    Some(hit)
                } else {
                    let mesh =
                        build_trapcode_lux_mesh(length, cone_angle, radial_segments, core_radius);
                    if mesh.indices.is_empty() {
                        None
                    } else {
                        Some(self.insert_cached_mesh(key, &mesh, "zc-trapcode-lux"))
                    }
                };
                if let Some(cached) = cached {
                    let mut mat_eval = obj
                        .material
                        .as_ref()
                        .map(|m| self.evaluate_material(Some(m), env))
                        .unwrap_or_else(|| EvaluatedMaterial {
                            params: MaterialParams {
                                shading: ShadingModel::Basic,
                                base_color: [
                                    color[0] * intensity,
                                    color[1] * intensity,
                                    color[2] * intensity,
                                ],
                                opacity,
                                blend: MaterialBlend::Additive,
                                side: CullSide::Both,
                                receive_shadow: false,
                                ..Default::default()
                            },
                            ..Default::default()
                        });
                    // Lux volumetric light cones always render with additive double-sided blending.
                    mat_eval.params.blend = MaterialBlend::Additive;
                    mat_eval.params.side = CullSide::Both;
                    mat_eval.params.receive_shadow = false;
                    push_prepared_mesh_3d(
                        out,
                        obj.id,
                        &cached,
                        world,
                        &mat_eval,
                        &HashMap::new(),
                        false,
                        false,
                        false,
                    );
                }
            }
        }
    }
}

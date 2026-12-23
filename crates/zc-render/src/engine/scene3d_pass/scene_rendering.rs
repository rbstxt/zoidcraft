use super::*;

impl ProjectRenderEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_scene_3d(
        &mut self,
        objects: &[Object3D],
        shadow_mode: ProjectCompatMode,
        shadows_enabled: bool,
        scene_bg: Option<[f32; 4]>,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
        shared_camera: Option<CameraParams>,
        scene_override: Option<&Scene3DOverride<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        // Check Camera+ per-camera `motion_blur` (`enabled`, `samples`, `shutter`) — including
        // active `CameraLayer` cameras — when not in editing camera mode and sequence-level motion
        // blur is not already supersampling.
        let active_cam_mb = if scene_override.is_none()
            && !env.sequence.motion_blur.enabled
            && env.plugins.is_enabled("camera-plus")
        {
            if shared_camera.is_some() {
                evaluate_active_camera_layer_motion_blur(env)
                    .or_else(|| find_active_camera_motion_blur(objects, env))
            } else {
                find_active_camera_motion_blur(objects, env)
            }
        } else {
            None
        };
        if let Some(mb) = active_cam_mb
            && mb.enabled
        {
            let samples = mb.samples.clamp(1, 32);
            let shutter = eval_f64(&mb.shutter, env).clamp(0.0, 2.0);
            if samples > 1 && shutter > 1e-4 {
                let res_f = [width as f32, height as f32];
                let inv_total = 1.0 / (samples as f32);
                let mut acc_in = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba16Float,
                )?;
                let mut acc_out = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba16Float,
                )?;
                let final_dst = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                for i in 0..samples {
                    let frac = ((f64::from(i) + 0.5) / f64::from(samples)) - 0.5;
                    let sub_env = env_at_frame(env, env.frame + frac * shutter);
                    let sub_shared_cam = if shared_camera.is_some() {
                        evaluate_active_camera_layer(
                            env.project,
                            env.sequence,
                            env.plugins,
                            env.abs_frame,
                            sub_env.abs_frame,
                            env.fps,
                            width,
                            height,
                            env.controls,
                            env.expr_stack,
                        )
                        .or(shared_camera)
                    } else {
                        None
                    };
                    let sample_target = match self.render_scene_3d_single(
                        objects,
                        shadow_mode,
                        shadows_enabled,
                        scene_bg,
                        &sub_env,
                        width,
                        height,
                        sub_shared_cam,
                        None,
                    ) {
                        Ok(t) => t,
                        Err(err) => {
                            self.targets.release(acc_in);
                            self.targets.release(acc_out);
                            self.targets.release(final_dst);
                            return Err(err);
                        }
                    };
                    let is_first = i == 0;
                    let is_last = i + 1 == samples;
                    let target_fmt = if is_last {
                        wgpu::TextureFormat::Rgba8Unorm
                    } else {
                        wgpu::TextureFormat::Rgba16Float
                    };
                    let out_view = if is_last {
                        &final_dst.view
                    } else {
                        &acc_out.view
                    };
                    let mut encoder = self.ctx.encoder();
                    let res = self.effects.run_shutter_accumulate(
                        &self.ctx.device,
                        &mut encoder,
                        &acc_in.view,
                        &sample_target.view,
                        out_view,
                        res_f,
                        1.0,
                        inv_total,
                        is_first,
                        is_last,
                        target_fmt,
                    );
                    if let Err(err) = res {
                        self.targets.release(sample_target);
                        self.targets.release(acc_in);
                        self.targets.release(acc_out);
                        self.targets.release(final_dst);
                        return Err(RenderError::Effect(err.to_string()));
                    }
                    drop(encoder);
                    self.targets.release(sample_target);
                    if !is_last {
                        std::mem::swap(&mut acc_in, &mut acc_out);
                    }
                }
                self.targets.release(acc_in);
                self.targets.release(acc_out);
                return Ok(final_dst);
            }
        }

        self.render_scene_3d_single(
            objects,
            shadow_mode,
            shadows_enabled,
            scene_bg,
            env,
            width,
            height,
            shared_camera,
            scene_override,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_scene_3d_single(
        &mut self,
        objects: &[Object3D],
        shadow_mode: ProjectCompatMode,
        shadows_enabled: bool,
        scene_bg: Option<[f32; 4]>,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
        shared_camera: Option<CameraParams>,
        scene_override: Option<&Scene3DOverride<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        let mut collected = CollectedScene3D {
            viewport_dims: [width.max(1) as f32, height.max(1) as f32],
            ..CollectedScene3D::default()
        };
        self.collect_scene_objects(objects, Mat4::IDENTITY, env, &mut collected);

        if !shadows_enabled {
            for light in &mut collected.lights {
                light.cast_shadow = false;
            }
            for spec in &mut collected.meshes {
                spec.cast_shadow = false;
                spec.receive_shadow = false;
                spec.material.receive_shadow = false;
            }
        }

        let camera = match scene_override {
            Some(ov) => ov.editing_camera,
            None => match shared_camera {
                Some(cam) => cam,
                None => match collected.camera {
                    Some(cam) => cam,
                    None => default_scene_camera(width, height),
                },
            },
        };

        let mut selection_aabb: Option<([f32; 3], [f32; 3])> = None;
        let mut extra_wireframe_lines: Vec<LineVertex> = Vec::new();
        if let Some(ov) = scene_override
            && !ov.selected_object_ids.is_empty()
        {
            for spec in &collected.meshes {
                if ov.selected_object_ids.contains(&spec.object_id) {
                    let (bmin, bmax) = spec.world_aabb;
                    selection_aabb = Some(match selection_aabb {
                        None => (bmin, bmax),
                        Some((cmin, cmax)) => (
                            [
                                cmin[0].min(bmin[0]),
                                cmin[1].min(bmin[1]),
                                cmin[2].min(bmin[2]),
                            ],
                            [
                                cmax[0].max(bmax[0]),
                                cmax[1].max(bmax[1]),
                                cmax[2].max(bmax[2]),
                            ],
                        ),
                    });
                }
            }

            for ch in &collected.camera_helpers {
                if ov.selected_object_ids.contains(&ch.object_id) {
                    extra_wireframe_lines.extend(build_camera_helper_lines(
                        ch.fov_deg, ch.aspect, ch.near, ch.far, ch.world,
                    ));
                }
            }

            for lh in &collected.light_helpers {
                if ov.selected_object_ids.contains(&lh.object_id) {
                    extra_wireframe_lines.extend(build_light_helper_lines(
                        lh.kind,
                        lh.position,
                        lh.target,
                        lh.angle_deg,
                        lh.color,
                        lh.ground_color,
                    ));
                }
            }
        }

        // Partition collected 3D objects by CM3/Zoidium `reflectionVisibility`:
        //   0 = normal (main camera only)
        //   1 = reflection only (reflection env cubemap only; hidden from main camera)
        //   2 = both (main camera + reflection env cubemap)
        let main_mesh_indices: Vec<usize> = (0..collected.meshes.len())
            .filter(|&i| {
                collected
                    .mesh_reflection_visibility
                    .get(i)
                    .copied()
                    .unwrap_or(0)
                    != 1
            })
            .collect();
        let refl_mesh_indices: Vec<usize> = (0..collected.meshes.len())
            .filter(|&i| {
                matches!(
                    collected
                        .mesh_reflection_visibility
                        .get(i)
                        .copied()
                        .unwrap_or(0),
                    1 | 2
                )
            })
            .collect();
        let main_custom_indices: Vec<usize> = (0..collected.custom_material_meshes.len())
            .filter(|&i| {
                collected
                    .custom_mesh_reflection_visibility
                    .get(i)
                    .copied()
                    .unwrap_or(0)
                    != 1
            })
            .collect();
        let refl_custom_indices: Vec<usize> = (0..collected.custom_material_meshes.len())
            .filter(|&i| {
                matches!(
                    collected
                        .custom_mesh_reflection_visibility
                        .get(i)
                        .copied()
                        .unwrap_or(0),
                    1 | 2
                )
            })
            .collect();
        let main_particle_indices: Vec<usize> = (0..collected.particles.len())
            .filter(|&i| {
                collected
                    .particle_reflection_visibility
                    .get(i)
                    .copied()
                    .unwrap_or(0)
                    != 1
            })
            .collect();

        let has_refl_objects = !refl_mesh_indices.is_empty() || !refl_custom_indices.is_empty();
        let has_refl_only = refl_mesh_indices.iter().any(|&i| {
            collected
                .mesh_reflection_visibility
                .get(i)
                .copied()
                .unwrap_or(0)
                == 1
        }) || refl_custom_indices.iter().any(|&i| {
            collected
                .custom_mesh_reflection_visibility
                .get(i)
                .copied()
                .unwrap_or(0)
                == 1
        });
        let needs_reflection_env = has_refl_objects
            && main_mesh_indices.iter().any(|&i| {
                let spec = &collected.meshes[i];
                spec.env_map.is_none()
                    && spec.material.shading == ShadingModel::StandardPbr
                    && (spec.material.reflection_enabled
                        || (has_refl_only && spec.material.metalness > 0.01))
            });

        let compat_mode = match shadow_mode {
            ProjectCompatMode::Current => RenderCompatMode::Current,
            ProjectCompatMode::Legacy => RenderCompatMode::Legacy,
        };

        let reflection_env = if needs_reflection_env {
            Some(self.render_reflection_env_map(
                &collected,
                &refl_mesh_indices,
                &refl_custom_indices,
                compat_mode,
                env,
            )?)
        } else {
            None
        };

        let color =
            match self
                .targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)
            {
                Ok(t) => t,
                Err(err) => {
                    if let Some(env_t) = reflection_env {
                        self.targets.release(env_t);
                    }
                    return Err(err);
                }
            };
        let depth =
            match self
                .targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Depth32Float)
            {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(color);
                    if let Some(env_t) = reflection_env {
                        self.targets.release(env_t);
                    }
                    return Err(err);
                }
            };

        // Project Optical Flares into screen NDC + depth `[0, 1]`, honoring `positioning.sourceType`:
        // `0 = Screen 2D`, `1 = World 3D` (default), `2 = Track Light` (`collected.lights[lightIndex]`).
        let vp_mat = Mat4::from_cols_array_2d(&camera.view_proj);
        let mut optical_flares_draw: Vec<OpticalFlareDrawCall> =
            Vec::with_capacity(collected.optical_flares.len());
        let make_draw_call = |flare: &CollectedOpticalFlare,
                              screen_pos_ndc: [f32; 2],
                              depth_ndc: f32,
                              occlusion_enabled: bool| {
            OpticalFlareDrawCall {
                screen_pos_ndc,
                depth_ndc,
                color: flare.color,
                brightness: flare.brightness,
                scale: flare.scale,
                anamorphic: flare.anamorphic,
                ghosts: flare.ghosts,
                starburst_rays: flare.starburst_rays,
                ring_intensity: flare.ring_intensity,
                occlusion_enabled,
                rotation_rad: flare.rotation_rad,
                center_layout: flare.center_layout,
                global_aspect_ratio: flare.global_aspect_ratio,
                evolution_rad: flare.evolution_rad,
                time_seconds: flare.time_seconds,
                flicker_amount: flare.flicker_amount,
                flicker_speed: flare.flicker_speed,
                gpu_quality: flare.gpu_quality,
                color_mode: flare.color_mode,
                element_count: flare.element_count,
                elements: flare.elements,
            }
        };
        for (idx, flare) in collected.optical_flares.iter().enumerate() {
            let mode = collected
                .optical_flare_modes
                .get(idx)
                .copied()
                .unwrap_or(OpticalFlareSourceMode::World3D);
            let (screen_pos_ndc, depth_ndc, occlusion_enabled) = match mode {
                OpticalFlareSourceMode::Screen2D { uv } => {
                    let ndc_x = uv[0] * 2.0 - 1.0;
                    let ndc_y = 1.0 - uv[1] * 2.0;
                    if !ndc_x.is_finite() || !ndc_y.is_finite() {
                        continue;
                    }
                    ([ndc_x, ndc_y], 0.0, false)
                }
                OpticalFlareSourceMode::TrackLight { light_index } => {
                    let light_opt = collected.lights.get(light_index).or_else(|| {
                        collected.lights.iter().find(|l| {
                            !matches!(
                                l.kind,
                                RenderLightKind::Ambient | RenderLightKind::Hemisphere
                            )
                        })
                    });
                    let world_pos = light_opt
                        .map(|l| Vec3::from_array(l.position))
                        .unwrap_or(flare.world_pos);
                    let clip = vp_mat * Vec4::new(world_pos.x, world_pos.y, world_pos.z, 1.0);
                    if clip.w <= 1e-5 || !clip.w.is_finite() {
                        continue;
                    }
                    let ndc_x = clip.x / clip.w;
                    let ndc_y = clip.y / clip.w;
                    let ndc_z = (clip.z / clip.w).clamp(0.0, 1.0);
                    if !ndc_x.is_finite() || !ndc_y.is_finite() {
                        continue;
                    }
                    ([ndc_x, ndc_y], ndc_z, flare.occlusion_enabled)
                }
                OpticalFlareSourceMode::World3D => {
                    let clip = vp_mat
                        * Vec4::new(flare.world_pos.x, flare.world_pos.y, flare.world_pos.z, 1.0);
                    if clip.w <= 1e-5 || !clip.w.is_finite() {
                        continue;
                    }
                    let ndc_x = clip.x / clip.w;
                    let ndc_y = clip.y / clip.w;
                    let ndc_z = (clip.z / clip.w).clamp(0.0, 1.0);
                    if !ndc_x.is_finite() || !ndc_y.is_finite() {
                        continue;
                    }
                    ([ndc_x, ndc_y], ndc_z, flare.occlusion_enabled)
                }
            };
            optical_flares_draw.push(make_draw_call(
                flare,
                screen_pos_ndc,
                depth_ndc,
                occlusion_enabled,
            ));
        }

        let is_editing_view = scene_override.is_some_and(|ov| ov.show_editor_overlays);
        let effective_dof = if is_editing_view {
            None
        } else if shared_camera.is_some() {
            evaluate_active_camera_layer_dof(env).or(collected.dof)
        } else {
            collected.dof
        };
        let preserve_depth = !main_custom_indices.is_empty() || !optical_flares_draw.is_empty();
        let mut render_res = {
            let meshes_draw: Vec<MeshDrawCall<'_>> = main_mesh_indices
                .iter()
                .map(|&i| {
                    let spec = &collected.meshes[i];
                    MeshDrawCall {
                        mesh: spec.mesh.as_ref(),
                        model: spec.model,
                        normal_matrix: spec.normal_matrix,
                        material: spec.material,
                        albedo_view: spec.albedo.as_deref().map(|t| &t.view),
                        normal_view: spec.normal.as_deref().map(|t| &t.view),
                        matcap_view: spec.matcap.as_deref().map(|t| &t.view),
                        cast_shadow: spec.cast_shadow,
                        receive_shadow: spec.receive_shadow,
                    }
                })
                .collect();

            let mesh_world_aabbs: Vec<([f32; 3], [f32; 3])> = main_mesh_indices
                .iter()
                .map(|&i| collected.meshes[i].world_aabb)
                .collect();

            let mesh_extra_maps: Vec<MeshExtraMaps<'_>> = main_mesh_indices
                .iter()
                .map(|&i| {
                    let spec = &collected.meshes[i];
                    let use_scene_env = spec.env_map.is_none()
                        && spec.material.shading == ShadingModel::StandardPbr
                        && (spec.material.reflection_enabled
                            || (has_refl_only && spec.material.metalness > 0.01));
                    MeshExtraMaps {
                        emissive_view: spec.emissive_map.as_deref().map(|t| &t.view),
                        roughness_view: spec.roughness_map.as_deref().map(|t| &t.view),
                        metalness_view: spec.metalness_map.as_deref().map(|t| &t.view),
                        alpha_view: spec.alpha_map.as_deref().map(|t| &t.view),
                        env_view: spec.env_map.as_deref().map(|t| &t.view).or_else(|| {
                            if use_scene_env {
                                reflection_env.as_ref().map(|t| &t.view)
                            } else {
                                None
                            }
                        }),
                    }
                })
                .collect();

            let mesh_ao_views: Vec<Option<&wgpu::TextureView>> = main_mesh_indices
                .iter()
                .map(|&i| collected.meshes[i].ao_map.as_deref().map(|t| &t.view))
                .collect();

            let particle_draws: Vec<ParticleDrawCall<'_>> = main_particle_indices
                .iter()
                .map(|&i| {
                    let p = &collected.particles[i];
                    ParticleDrawCall {
                        instances: &p.instances,
                        sprite_view: p.sprite.as_deref().map(|t| &t.view),
                        blend: p.blend,
                    }
                })
                .collect();

            self.scene3d.render_scene_with_aabbs(
                &self.ctx,
                &color,
                &depth,
                &Scene3DPassInput {
                    camera,
                    lights: &collected.lights,
                    meshes: &meshes_draw,
                    particles: &particle_draws,
                    compat_mode,
                    editing_camera: is_editing_view,
                    selection_aabb,
                },
                &Scene3DExtendedOptions {
                    base: Scene3DRenderOptions {
                        extra_lines: &extra_wireframe_lines,
                        mesh_extra_maps: &mesh_extra_maps,
                        dof: effective_dof,
                        linear_lighting: false,
                        particle_sprites_straight_alpha: true,
                    },
                    mesh_ao_views: &mesh_ao_views,
                    shadow_map_size: collected.max_shadow_map_size,
                    optical_flares: &[],
                },
                &mesh_world_aabbs,
                preserve_depth,
            )
        };
        if let Some(env_t) = reflection_env {
            self.targets.release(env_t);
        }

        // Render 3D CustomShader material meshes into `(color, depth)` while depth buffer is live.
        if render_res.is_ok() {
            for &cm_idx in &main_custom_indices {
                let cm = &collected.custom_material_meshes[cm_idx];
                if cm.is_glsl {
                    let mut uniforms = cm.glsl_uniforms.clone();
                    let t = env.time as f32;
                    uniforms
                        .entry("time".to_owned())
                        .or_insert(UniformValue::Float(t));
                    uniforms
                        .entry("uTime".to_owned())
                        .or_insert(UniformValue::Float(t));
                    uniforms
                        .entry("iTime".to_owned())
                        .or_insert(UniformValue::Float(t));
                    let res = [width as f32, height as f32];
                    uniforms
                        .entry("resolution".to_owned())
                        .or_insert(UniformValue::Vec2(res));
                    uniforms
                        .entry("uResolution".to_owned())
                        .or_insert(UniformValue::Vec2(res));
                    uniforms
                        .entry("iResolution".to_owned())
                        .or_insert(UniformValue::Vec2(res));
                    uniforms
                        .entry("cameraPosition".to_owned())
                        .or_insert(UniformValue::Vec3(camera.eye_position));
                    uniforms
                        .entry("uCameraPos".to_owned())
                        .or_insert(UniformValue::Vec3(camera.eye_position));
                    let tex_views: BTreeMap<String, &wgpu::TextureView> = collected
                        .custom_mesh_textures
                        .get(cm_idx)
                        .map(|m| m.iter().map(|(k, v)| (k.clone(), &v.view)).collect())
                        .unwrap_or_default();
                    let draw = GlslCustomMaterial3DDrawCall {
                        mesh: cm.mesh.as_ref(),
                        model: cm.model,
                        normal_matrix: cm.normal_matrix,
                        side: cm.side,
                        blend: cm.blend,
                        uniform_values: &uniforms,
                    };
                    if let Err(err) = self.scene3d.render_glsl_custom_material_mesh_with_textures(
                        &self.ctx,
                        &color,
                        &depth,
                        &camera,
                        &cm.shader_key,
                        &draw,
                        &tex_views,
                    ) {
                        warn!(shader_key = %cm.shader_key, error = %err, "GLSL custom 3D material draw failed");
                    }
                } else {
                    let draw = CustomMaterial3DDrawCall {
                        mesh: cm.mesh.as_ref(),
                        model: cm.model,
                        normal_matrix: cm.normal_matrix,
                        side: cm.side,
                        blend: cm.blend,
                        time: env.time as f32,
                        params_a: cm.params_a,
                        params_b: cm.params_b,
                    };
                    if let Err(err) = self.scene3d.render_custom_material_mesh(
                        &self.ctx,
                        &color,
                        &depth,
                        &camera,
                        &cm.shader_key,
                        &draw,
                    ) {
                        warn!(shader_key = %cm.shader_key, error = %err, "custom 3D material draw failed");
                    }
                }
            }
        }

        // Composite depth-occluded Optical Flares additively over the completed 3D scene + depth.
        if render_res.is_ok() && !optical_flares_draw.is_empty() {
            render_res =
                self.scene3d
                    .render_optical_flares(&self.ctx, &color, &depth, &optical_flares_draw);
        }

        self.targets.release(depth);

        match render_res {
            Ok(()) => {
                if let Some([r, g, b, a]) = scene_bg
                    && a > 1e-6
                {
                    let bg_target = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    let a_f64 = f64::from(a.clamp(0.0, 1.0));
                    self.compositor.clear_target(
                        &self.ctx,
                        &bg_target,
                        wgpu::Color {
                            r: f64::from(r.clamp(0.0, 1.0)) * a_f64,
                            g: f64::from(g.clamp(0.0, 1.0)) * a_f64,
                            b: f64::from(b.clamp(0.0, 1.0)) * a_f64,
                            a: a_f64,
                        },
                    );
                    let composited = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    self.compositor.composite_layer(
                        &self.ctx,
                        &bg_target,
                        &color,
                        &composited,
                        LayerTransform2D::default(),
                        1.0,
                        BlendMode::SrcOver,
                    );
                    self.targets.release(bg_target);
                    self.targets.release(color);
                    Ok(composited)
                } else {
                    Ok(color)
                }
            }
            Err(err) => {
                self.targets.release(color);
                Err(err)
            }
        }
    }
}

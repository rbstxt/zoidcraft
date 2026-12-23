use super::*;

impl ProjectRenderEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_and_composite_layer(
        &mut self,
        backdrop: RenderTarget,
        layer: &Layer,
        time_curve: Option<&PropertyTrack>,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
        track_idx: Option<usize>,
        track_is_3d: bool,
        transparent_background: bool,
        shared_camera: Option<CameraParams>,
        temporal_depth: usize,
        scene_override: Option<&Scene3DOverride<'_>>,
        track_matte: Option<(&RenderTarget, TrackMatteMode)>,
    ) -> Result<RenderTarget, RenderError> {
        let layer_env = env.with_layer(layer.id);
        let opacity = eval_f32(
            &layer.opacity,
            &layer_env.with_property(format!("prop:layer:{}:opacity", layer.id)),
        )
        .clamp(0.0, 1.0);
        let blend_mode = BlendMode::from_token(&layer.blending).unwrap_or(BlendMode::SrcOver);
        if opacity <= 0.0 && blend_mode == BlendMode::SrcOver {
            return Ok(backdrop);
        }

        let Some(mut layer_target) = self.render_layer_content(
            &backdrop,
            layer,
            &layer_env,
            width,
            height,
            visited_comps,
            visited_tracks,
            comp_depth,
            if track_is_3d { shared_camera } else { None },
            scene_override,
        )?
        else {
            return Ok(backdrop);
        };

        if !layer.effects.is_empty() {
            let mut temporal_ctx = TemporalEffectContext {
                backdrop: &backdrop,
                layer,
                track_idx,
                track_is_3d,
                transparent_background,
                shared_camera,
                time_curve,
                prefix_effects: &[],
                visited_comps,
                visited_tracks,
                comp_depth,
                depth: temporal_depth,
                scene_override,
            };
            layer_target = self.apply_project_effect_stack_depth(
                layer_target,
                &layer.effects,
                &layer_env,
                0,
                if temporal_depth < MAX_TEMPORAL_DEPTH {
                    Some(&mut temporal_ctx)
                } else {
                    None
                },
            )?;
        }

        // P6 P0: Apply Zoidium Layer Masks (`sequence.layer_masks` or `layer.preserved["zoidiumMasks"]`)
        // right after layer effects, multiplying premultiplied RGBA by mask coverage via `BlendMode::DstIn`.
        if let Some(typed_masks) = layer_env.sequence.layer_masks.get(&layer.id)
            && !typed_masks.is_empty()
        {
            layer_target =
                self.apply_typed_layer_masks(layer_target, layer.id, typed_masks, &layer_env)?;
        } else if let Some(masks_val) = layer.preserved.get("zoidiumMasks") {
            layer_target =
                self.apply_zoidium_layer_masks(layer_target, layer.id, masks_val, &layer_env)?;
        }

        let seq_w = layer_env.sequence_resolution[0].max(1) as f32;
        let seq_h = layer_env.sequence_resolution[1].max(1) as f32;
        let scale_x = (width as f32) / seq_w;
        let scale_y = (height as f32) / seq_h;

        let raw_pos = eval_vec2(
            &layer.position,
            &layer_env.with_property(format!("prop:layer:{}:position", layer.id)),
        );
        let pos = [raw_pos[0] * scale_x, raw_pos[1] * scale_y];
        let scale = eval_vec2(
            &layer.scale,
            &layer_env.with_property(format!("prop:layer:{}:scale", layer.id)),
        );
        let rotation = eval_f32(
            &layer.rotation,
            &layer_env.with_property(format!("prop:layer:{}:rotation", layer.id)),
        );
        let raw_anchor = eval_vec2(
            &layer.anchor,
            &layer_env.with_property(format!("prop:layer:{}:anchor", layer.id)),
        );
        let anchor = [raw_anchor[0] * scale_x, raw_anchor[1] * scale_y];

        // Camera+ 3D-tracked 2D layer perspective projection (`VideoTrack.is_3d` + `layer_3d_props`).
        let props_3d = layer_env.sequence.layer_3d_props.get(&layer.id);
        let is_2d_layer = !matches!(
            layer.kind,
            LayerKind::Scene3D { .. } | LayerKind::CameraLayer { .. }
        );
        let (final_layer_target, transform) = if is_2d_layer && (track_is_3d || props_3d.is_some())
        {
            let depth_val = props_3d.map_or(0.0, |p| eval_f32(&p.depth, &layer_env));
            let rot_x = props_3d.map_or(0.0, |p| eval_f32(&p.rotation_x, &layer_env));
            let rot_y = props_3d.map_or(0.0, |p| eval_f32(&p.rotation_y, &layer_env));
            let needs_3d = (track_is_3d && shared_camera.is_some())
                || depth_val.abs() > 1e-4
                || rot_x.abs() > 1e-4
                || rot_y.abs() > 1e-4;
            if needs_3d {
                let projected = self.render_3d_projected_2d_layer(
                    &layer_target,
                    width,
                    height,
                    seq_w,
                    seq_h,
                    raw_pos,
                    raw_anchor,
                    scale,
                    [rot_x, rot_y, rotation],
                    depth_val,
                    shared_camera,
                )?;
                self.targets.release(layer_target);
                (projected, LayerTransform2D::default())
            } else {
                (
                    layer_target,
                    LayerTransform2D {
                        position: pos,
                        scale,
                        rotation,
                        anchor,
                    },
                )
            }
        } else {
            (
                layer_target,
                LayerTransform2D {
                    position: pos,
                    scale,
                    rotation,
                    anchor,
                },
            )
        };

        // P6 P0: Adjustment layers MUST always composite through `compositor.composite_layer`
        // (never bypassing `SrcOver`), so masked/keyed adjustment pixels with alpha < 1 reveal
        // the unmodified `backdrop` underneath.
        let composited =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        if let Some((matte_target, matte_mode)) = track_matte {
            let clear_bg = match self.targets.acquire(
                &self.ctx,
                width,
                height,
                wgpu::TextureFormat::Rgba8Unorm,
            ) {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(composited);
                    self.targets.release(final_layer_target);
                    self.targets.release(backdrop);
                    return Err(err);
                }
            };
            self.compositor
                .clear_target(&self.ctx, &clear_bg, wgpu::Color::TRANSPARENT);
            let fill_comp = match self.targets.acquire(
                &self.ctx,
                width,
                height,
                wgpu::TextureFormat::Rgba8Unorm,
            ) {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(clear_bg);
                    self.targets.release(composited);
                    self.targets.release(final_layer_target);
                    self.targets.release(backdrop);
                    return Err(err);
                }
            };
            self.compositor.composite_layer(
                &self.ctx,
                &clear_bg,
                &final_layer_target,
                &fill_comp,
                transform,
                opacity,
                BlendMode::SrcOver,
            );
            self.targets.release(clear_bg);
            self.targets.release(final_layer_target);

            let matted = match self.apply_track_matte_gpu(&fill_comp, matte_target, matte_mode) {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(fill_comp);
                    self.targets.release(composited);
                    self.targets.release(backdrop);
                    return Err(err);
                }
            };
            self.targets.release(fill_comp);
            self.compositor.composite_layer(
                &self.ctx,
                &backdrop,
                &matted,
                &composited,
                LayerTransform2D::default(),
                1.0,
                blend_mode,
            );
            self.targets.release(matted);
            self.targets.release(backdrop);
            return Ok(composited);
        }

        self.compositor.composite_layer(
            &self.ctx,
            &backdrop,
            &final_layer_target,
            &composited,
            transform,
            opacity,
            blend_mode,
        );
        self.targets.release(backdrop);
        self.targets.release(final_layer_target);
        Ok(composited)
    }

    /// Projects a 2D layer target through a 3D perspective camera using Camera+ `layer_3d_props`
    /// (`depth`, `rotation_x`, `rotation_y`) and optional shared `CameraLayer` camera.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_3d_projected_2d_layer(
        &mut self,
        src: &RenderTarget,
        width: u32,
        height: u32,
        seq_w: f32,
        seq_h: f32,
        raw_pos: [f32; 2],
        raw_anchor: [f32; 2],
        scale: [f32; 2],
        rot_xyz: [f32; 3],
        depth_val: f32,
        shared_camera: Option<CameraParams>,
    ) -> Result<RenderTarget, RenderError> {
        // Map sequence pixels to world units matching default camera (z=80, fov=60deg -> visible height ~92.38).
        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let default_fov_deg = 60.0_f32;
        let default_cam_z = 80.0_f32;
        let visible_h = 2.0 * default_cam_z * (default_fov_deg.to_radians() * 0.5).tan();
        let unit_per_px = visible_h / seq_h.max(1.0);
        let quad_w = (src.width as f32 / width.max(1) as f32) * seq_w * unit_per_px;
        let quad_h = (src.height as f32 / height.max(1) as f32) * seq_h * unit_per_px;

        let quad_mesh = self
            .unit_quad_mesh
            .get_or_insert_with(|| {
                let unit_quad_cpu = build_rectangle(1.0, 1.0);
                Arc::new(GpuMesh::from_mesh_data(
                    &self.ctx,
                    &unit_quad_cpu,
                    Some("zc-layer-3d-unit-quad"),
                ))
            })
            .clone();

        let anchor_offset = Vec3::new(
            -raw_anchor[0] * unit_per_px,
            -raw_anchor[1] * unit_per_px,
            0.0,
        );
        let world_pos = Vec3::new(
            raw_pos[0] * unit_per_px,
            raw_pos[1] * unit_per_px,
            -depth_val,
        );
        let rot_q = euler_to_quat(Vec3::from_array(rot_xyz), GeomEulerOrder::XYZ);
        let model = Mat4::from_translation(world_pos)
            * Mat4::from_quat(rot_q)
            * Mat4::from_scale(Vec3::new(scale[0], scale[1], 1.0))
            * Mat4::from_translation(anchor_offset)
            * Mat4::from_scale(Vec3::new(quad_w.max(1e-3), quad_h.max(1e-3), 1.0));

        let camera = shared_camera.unwrap_or_else(|| {
            CameraParams::perspective_look_at(
                [0.0, 0.0, default_cam_z],
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                default_fov_deg,
                aspect,
                0.1,
                5000.0,
            )
        });

        let color =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let depth =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Depth32Float)?;

        let draw = [MeshDrawCall {
            mesh: quad_mesh.as_ref(),
            model: model.to_cols_array_2d(),
            normal_matrix: compute_normal_matrix(model),
            material: MaterialParams {
                shading: ShadingModel::Basic,
                base_color: [1.0, 1.0, 1.0],
                opacity: 1.0,
                side: CullSide::Both,
                blend: MaterialBlend::Normal,
                albedo_premultiplied: true,
                receive_shadow: false,
                ..Default::default()
            },
            albedo_view: Some(&src.view),
            normal_view: None,
            matcap_view: None,
            cast_shadow: false,
            receive_shadow: false,
        }];

        let res = self.scene3d.render(
            &self.ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera,
                lights: &[],
                meshes: &draw,
                particles: &[],
                compat_mode: RenderCompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        );
        self.targets.release(depth);
        match res {
            Ok(()) => Ok(color),
            Err(err) => {
                self.targets.release(color);
                Err(err)
            }
        }
    }

    /// Captures a single video track's active clip for `LayerInput` (`"source"`, `"masks"`,
    /// or `"effects-masks"` stages), supporting hidden tracks and guarding against recursion.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_track_source(
        &mut self,
        track_ref: &str,
        stage: &str,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
    ) -> Result<Option<RenderTarget>, RenderError> {
        if comp_depth >= MAX_COMPOSITION_DEPTH || visited_tracks.len() >= MAX_COMPOSITION_DEPTH {
            return Ok(None);
        }
        let trimmed_ref = track_ref.trim();
        if trimmed_ref.is_empty() {
            return Ok(None);
        }
        let legacy_track_idx: Option<usize> = trimmed_ref
            .strip_prefix("track:[")
            .and_then(|_| trimmed_ref.strip_prefix("track:"))
            .and_then(|json_str| serde_json::from_str::<serde_json::Value>(json_str).ok())
            .and_then(|v| {
                v.as_array()
                    .and_then(|a| a.last())
                    .and_then(serde_json::Value::as_u64)
            })
            .map(|idx| idx as usize);

        let target_key = trimmed_ref
            .strip_prefix("track:id:")
            .or_else(|| trimmed_ref.strip_prefix("layer:id:"))
            .or_else(|| trimmed_ref.strip_prefix("layer:"))
            .or_else(|| trimmed_ref.strip_prefix("clip:id:"))
            .or_else(|| trimmed_ref.strip_prefix("clip:"))
            .unwrap_or(trimmed_ref)
            .trim();
        if target_key.is_empty() && legacy_track_idx.is_none() {
            return Ok(None);
        }

        let track_opt = legacy_track_idx
            .and_then(|idx| env.sequence.video_tracks.get(idx))
            .or_else(|| {
                env.sequence.video_tracks.iter().find(|t| {
                    t.id.to_string() == target_key
                        || t.name == target_key
                        || env
                            .sequence
                            .track_layer_input_ids
                            .get(&t.id)
                            .is_some_and(|s| s == target_key)
                        || t.preserved
                            .get("zoidiumId")
                            .or_else(|| t.preserved.get("_zoidiumLayerInputId"))
                            .or_else(|| t.preserved.get("id"))
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|s| s == target_key)
                })
            })
            .or_else(|| {
                // Match by active clip/layer UUID or clip/layer name first, then any clip/layer match.
                env.sequence
                    .video_tracks
                    .iter()
                    .find(|t| {
                        t.clips.iter().any(|c| {
                            c.length > 0.0
                                && env.abs_frame >= c.start
                                && env.abs_frame < c.start + c.length
                                && (c.id.to_string() == target_key
                                    || c.layer.id.to_string() == target_key
                                    || c.layer.name == target_key)
                        })
                    })
                    .or_else(|| {
                        env.sequence.video_tracks.iter().find(|t| {
                            t.clips.iter().any(|c| {
                                c.id.to_string() == target_key
                                    || c.layer.id.to_string() == target_key
                                    || c.layer.name == target_key
                            })
                        })
                    })
            });
        let Some(track) = track_opt else {
            return Ok(None);
        };
        if visited_tracks.contains(&track.id) {
            return Ok(None);
        }
        let Some(clip) = track.clips.iter().find(|c| {
            c.length > 0.0 && env.abs_frame >= c.start && env.abs_frame < c.start + c.length
        }) else {
            return Ok(None);
        };

        visited_tracks.push(track.id);
        let local_frame = env.abs_frame - clip.start;
        let fps = env.fps.max(1.0);
        let empty_props = BTreeMap::new();
        let raw_time = eval_clip_time_curve_raw(&clip.time_curve, local_frame, fps, clip.cut());
        let time_env = EvalEnv {
            frame: local_frame,
            abs_frame: env.abs_frame,
            time: raw_time,
            fps,
            sequence_resolution: env.sequence_resolution,
            project: env.project,
            sequence: env.sequence,
            plugins: env.plugins,
            controls: env.controls,
            parent_props: &empty_props,
            active_clip_id: Some(clip.id),
            cut: clip.cut(),
            active_layer_id: Some(clip.layer.id),
            active_object_id: None,
            active_effect_id: None,
            active_property_id: Some(format!("prop:clip:{}:time", clip.id)),
            expr_stack: env.expr_stack,
        };
        let clip_time = eval_clip_time_with_env(&clip.time_curve, &time_env);
        let clip_env = EvalEnv {
            frame: local_frame,
            abs_frame: env.abs_frame,
            time: clip_time,
            fps,
            sequence_resolution: env.sequence_resolution,
            project: env.project,
            sequence: env.sequence,
            plugins: env.plugins,
            controls: env.controls,
            parent_props: &empty_props,
            active_clip_id: Some(clip.id),
            cut: clip.cut(),
            active_layer_id: Some(clip.layer.id),
            active_object_id: None,
            active_effect_id: None,
            active_property_id: None,
            expr_stack: env.expr_stack,
        };

        let clear_bg =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.compositor
            .clear_target(&self.ctx, &clear_bg, wgpu::Color::TRANSPARENT);

        let content_res = self.render_layer_content(
            &clear_bg,
            &clip.layer,
            &clip_env,
            width,
            height,
            visited_comps,
            visited_tracks,
            comp_depth + 1,
            None,
            None,
        );
        self.targets.release(clear_bg);

        let mut target = match content_res {
            Ok(Some(t)) => t,
            Ok(None) => {
                visited_tracks.pop();
                return Ok(None);
            }
            Err(err) => {
                visited_tracks.pop();
                return Err(err);
            }
        };

        // Zoidium `layer-input/README.md` stage policy:
        // - `"source"`: raw layer content only.
        // - `"masks"`: run ONLY native CM3 `mask` effects and SKIP `zoidiumMasks`.
        // - `"effects"`: run all effects, skip `zoidiumMasks`.
        // - `"effects-masks"` (default / `""`): run all effects AND `zoidiumMasks`.
        let stage_norm = stage.trim().to_ascii_lowercase();
        let run_all_effects = matches!(
            stage_norm.as_str(),
            "effects-masks" | "effects_masks" | "effects & masks" | "effects" | "final" | ""
        );
        let run_native_masks_only = stage_norm == "masks";
        let run_zoidium_masks = matches!(
            stage_norm.as_str(),
            "effects-masks" | "effects_masks" | "effects & masks" | "final" | ""
        );

        if (run_all_effects || run_native_masks_only) && !clip.layer.effects.is_empty() {
            let filtered_masks: Vec<EffectInstance>;
            let effects_slice: &[EffectInstance] = if run_native_masks_only {
                filtered_masks = filter_native_cm3_mask_effects(&clip.layer.effects);
                &filtered_masks
            } else {
                &clip.layer.effects
            };
            if !effects_slice.is_empty() {
                let empty_bg = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                self.compositor
                    .clear_target(&self.ctx, &empty_bg, wgpu::Color::TRANSPARENT);
                let mut tctx = TemporalEffectContext {
                    backdrop: &empty_bg,
                    layer: &clip.layer,
                    track_idx: None,
                    track_is_3d: track.is_3d,
                    transparent_background: true,
                    shared_camera: None,
                    time_curve: Some(&clip.time_curve),
                    prefix_effects: &[],
                    visited_comps,
                    visited_tracks,
                    comp_depth: comp_depth + 1,
                    depth: 0,
                    scene_override: None,
                };
                let fx_res = self.apply_project_effect_stack_depth(
                    target,
                    effects_slice,
                    &clip_env,
                    0,
                    Some(&mut tctx),
                );
                self.targets.release(empty_bg);
                target = match fx_res {
                    Ok(t) => t,
                    Err(err) => {
                        visited_tracks.pop();
                        return Err(err);
                    }
                };
            }
        }

        if run_zoidium_masks {
            let mask_res = if let Some(typed_masks) =
                clip_env.sequence.layer_masks.get(&clip.layer.id)
                && !typed_masks.is_empty()
            {
                self.apply_typed_layer_masks(target, clip.layer.id, typed_masks, &clip_env)
            } else if let Some(masks_val) = clip.layer.preserved.get("zoidiumMasks") {
                self.apply_zoidium_layer_masks(target, clip.layer.id, masks_val, &clip_env)
            } else {
                Ok(target)
            };
            match mask_res {
                Ok(t) => target = t,
                Err(err) => {
                    visited_tracks.pop();
                    return Err(err);
                }
            }
        }

        visited_tracks.pop();
        Ok(Some(target))
    }
}

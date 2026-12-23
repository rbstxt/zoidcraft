use super::*;

/// Texture bound to a Shader+ Feedback property for one shader evaluation.
#[derive(Clone)]
pub(crate) enum ShaderFeedbackBinding {
    /// A transparent 1x1 input (the normal fallback texture).
    Empty,
    /// The input entering the effect at the first history frame (`tDiffuse`).
    Input,
    /// The effect's own output at an earlier frame.
    Texture(Arc<RenderTarget>),
}

/// Returns the first clip-local frame that participates in Shader+ feedback.
///
/// Zoidium keeps source frames trimmed off the start of a clip in feedback history. ZoidCraft
/// stores that trim as a linear offset in the clip time curve rather than as a separate `head`
/// field, so recover the offset only when the curve is linear time with unit slope. Nonlinear
/// time remaps conservatively start at the visible clip boundary.
pub(crate) fn shader_feedback_first_frame(
    tctx: &TemporalEffectContext<'_>,
    env: &EvalEnv<'_>,
) -> i64 {
    let Some(time_curve) = tctx.time_curve else {
        return 0;
    };
    let fps = env.fps.max(1.0);
    let t0 = eval_clip_time_curve_raw(time_curve, 0.0, fps, env.cut);
    let t1 = eval_clip_time_curve_raw(time_curve, 1.0, fps, env.cut);
    if t0.is_finite() && t1.is_finite() && t0 > 1e-9 && ((t1 - t0) * fps - 1.0).abs() < 1e-4 {
        -(t0 * fps).ceil() as i64
    } else {
        0
    }
}

/// Hashes the complete serialized project plus the shader/evaluation scope. Any edit restarts
/// feedback, including edits in layers that expressions or layer inputs can read indirectly.
pub(crate) fn shader_feedback_input_key(
    env: &EvalEnv<'_>,
    frag_shader: &str,
    width: u32,
    height: u32,
) -> u64 {
    let project_json = serde_json::to_vec(env.project).unwrap_or_default();
    let mut key = fnv1a_hash64(&project_json);
    key = hash_u64(key, u64::from(width));
    key = hash_u64(key, u64::from(height));
    key = hash_u64(key, fnv1a_hash64(frag_shader.as_bytes()));
    key = hash_u64(key, fnv1a_hash64(env.sequence.id.as_bytes()));
    if let Some(clip_id) = env.active_clip_id {
        key = hash_u64(key, fnv1a_hash64(clip_id.as_bytes()));
    }
    if let Some(layer_id) = env.active_layer_id {
        key = hash_u64(key, fnv1a_hash64(layer_id.as_bytes()));
    }
    if let Some(effect_id) = env.active_effect_id {
        key = hash_u64(key, fnv1a_hash64(effect_id.as_bytes()));
    }
    key
}

/// Maximum simultaneously retained RGBA8 feedback frames, following Zoidium's 128 MiB budget
/// and 2..=12 output count rule.
pub(crate) fn shader_feedback_output_capacity(width: u32, height: u32) -> usize {
    let bytes_per_frame = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    if bytes_per_frame == 0 {
        return 2;
    }
    ((128 * 1024 * 1024_u64) / bytes_per_frame).clamp(2, 12) as usize
}

impl ProjectRenderEngine {
    /// Reconstructs and binds the output-history texture for a Shader+ Feedback property.
    ///
    /// The history is a pure function of the project: missing frames are drawn synchronously
    /// from the first frame of the source clip (or from the last frame where Enabled was off),
    /// and cached outputs make sequential playback and nearest-frame seeks incremental.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_shader_feedback(
        &mut self,
        tctx: &mut TemporalEffectContext<'_>,
        env: &EvalEnv<'_>,
        frag_shader: &str,
        custom_properties: &[CustomProperty],
        enabled_track: Option<&PropertyTrack>,
        feedback_cp: &CustomProperty,
        width: u32,
        height: u32,
    ) -> Result<ShaderFeedbackBinding, RenderError> {
        if tctx.depth >= MAX_TEMPORAL_DEPTH {
            return Ok(ShaderFeedbackBinding::Empty);
        }

        let control_frame = env.frame;
        let last = (control_frame - 1e-9).ceil() as i64 - 1;
        let mut first = shader_feedback_first_frame(tctx, env);

        if let Some(enabled) = enabled_track {
            for frame in (first..=last).rev() {
                let sample_env = temporal_sample_env(tctx, env, frame as f64 - control_frame);
                if !eval_bool(enabled, &sample_env, true) {
                    first = frame + 1;
                    break;
                }
            }
        }

        let initial = if eval_property_track(&feedback_cp.track, env)
            .as_f64()
            .is_some_and(|v| (v - 1.0).abs() < 1e-9)
        {
            ShaderFeedbackBinding::Input
        } else {
            ShaderFeedbackBinding::Empty
        };
        if last < first {
            return Ok(initial);
        }

        let effect_id = env.active_effect_id.unwrap_or_else(Uuid::nil);
        let input_key = shader_feedback_input_key(env, frag_shader, width, height);
        self.cache_tick = self.cache_tick.wrapping_add(1);
        let tick = self.cache_tick;
        {
            let history =
                self.feedback_histories
                    .entry(effect_id)
                    .or_insert_with(|| ShaderFeedbackHistory {
                        input_key,
                        width,
                        height,
                        outputs: BTreeMap::new(),
                        last_used: tick,
                    });
            if history.input_key != input_key || history.width != width || history.height != height
            {
                history.outputs.clear();
                history.input_key = input_key;
                history.width = width;
                history.height = height;
            }
            history.last_used = tick;
        }

        if let Some(texture) = self
            .feedback_histories
            .get(&effect_id)
            .and_then(|history| history.outputs.get(&last).cloned())
        {
            return Ok(ShaderFeedbackBinding::Texture(texture));
        }

        let resume_frame = self
            .feedback_histories
            .get(&effect_id)
            .and_then(|history| {
                history
                    .outputs
                    .keys()
                    .copied()
                    .filter(|frame| *frame >= first && *frame <= last)
                    .max()
            })
            .unwrap_or(first - 1);
        let mut previous = if resume_frame >= first {
            let texture = self
                .feedback_histories
                .get(&effect_id)
                .and_then(|history| history.outputs.get(&resume_frame).cloned());
            match texture {
                Some(texture) => ShaderFeedbackBinding::Texture(texture),
                None => initial.clone(),
            }
        } else {
            initial.clone()
        };

        for frame in (resume_frame + 1)..=last {
            let frame_offset = frame as f64 - control_frame;
            let Some(input) =
                self.render_temporal_layer_sample(tctx, env, frame_offset, width, height)?
            else {
                return Err(RenderError::Shader(
                    "Shader+ Feedback could not sample the input entering its effect".to_owned(),
                ));
            };
            let sample_env = temporal_sample_env(tctx, env, frame_offset);
            let output = {
                let mut child_ctx = TemporalEffectContext {
                    backdrop: tctx.backdrop,
                    layer: tctx.layer,
                    track_idx: tctx.track_idx,
                    track_is_3d: tctx.track_is_3d,
                    transparent_background: tctx.transparent_background,
                    shared_camera: tctx.shared_camera,
                    time_curve: tctx.time_curve,
                    prefix_effects: tctx.prefix_effects,
                    visited_comps: tctx.visited_comps,
                    visited_tracks: tctx.visited_tracks,
                    comp_depth: tctx.comp_depth,
                    depth: tctx.depth + 1,
                    scene_override: tctx.scene_override,
                };
                self.apply_custom_glsl_shader_impl(
                    input,
                    frag_shader,
                    custom_properties,
                    &sample_env,
                    Some(&mut child_ctx),
                    enabled_track,
                    Some(previous.clone()),
                )?
            };
            let output = Arc::new(output);
            let capacity = shader_feedback_output_capacity(width, height);
            if let Some(history) = self.feedback_histories.get_mut(&effect_id) {
                history.outputs.insert(frame, output.clone());
                while history.outputs.len() > capacity {
                    let victim = history.outputs.keys().copied().find(|key| *key != frame);
                    let Some(victim) = victim else { break };
                    history.outputs.remove(&victim);
                }
            }
            previous = ShaderFeedbackBinding::Texture(output);
        }

        Ok(previous)
    }

    /// Rasterizes a Shader+ `Text` custom property (Layout or Atlas mode, Coverage or SDF)
    /// into a top-down white-RGB RGBA8 texture (`alpha` = coverage or SDF with 0.5 edge),
    /// returning `(target, size_px, grid, count)` matching Zoidium `plugins/shader-plus/text-raster.js`.
    pub(crate) fn rasterize_shader_plus_text(
        &mut self,
        opts: &ShaderPlusTextOptions,
        env: &EvalEnv<'_>,
    ) -> Result<(RenderTarget, [f32; 2], [f32; 2], f32), RenderError> {
        let max_side = self
            .ctx
            .device
            .limits()
            .max_texture_dimension_2d
            .clamp(16, 2048);
        let resolved_font = resolve_font_bytes(env.project, env.plugins, opts.font.as_deref());
        let font_bytes = resolved_font
            .as_ref()
            .map_or(DEFAULT_TTF_FONT_BYTES, ResolvedFont::as_slice);
        let cjk_fallback = if font_has_missing_glyphs(font_bytes, &opts.text) {
            resolve_system_cjk_fallback_font()
        } else {
            None
        };
        let fallback_slice = cjk_fallback.as_deref();

        let build_glyph_mesh = |text: &str,
                                height: f32,
                                align: TextAlignMode,
                                letter_spacing: f32,
                                line_height: f32|
         -> MeshData {
            let curve_segments = (height / 8.0).clamp(6.0, 16.0).round() as u32;
            let params = Text3DParams {
                text: text.to_owned(),
                height,
                thickness: 0.0,
                curve_segments,
                bevel_enabled: false,
                bevel_thickness: 0.0,
                bevel_size: 0.0,
                bevel_segments: 1,
                align,
                uv_mode: UvMode::Current,
                letter_spacing,
                line_height,
            };
            let ext_opts = Text3DExtendedOptions::default();
            build_text3d_mesh_with_fallback(font_bytes, fallback_slice, &params, &ext_opts)
                .ok()
                .filter(|m| !m.indices.is_empty())
                .or_else(|| {
                    build_text3d_mesh_with_fallback(
                        DEFAULT_TTF_FONT_BYTES,
                        fallback_slice,
                        &params,
                        &ext_opts,
                    )
                    .ok()
                    .filter(|m| !m.indices.is_empty())
                })
                .unwrap_or_else(|| build_fallback_text_mesh(&params))
        };

        let (mesh, width, height, pad, grid, count) = if opts.atlas {
            let mut chars: Vec<char> = Vec::new();
            let mut seen: HashSet<char> = HashSet::new();
            for ch in opts.text.chars() {
                if ch == '\n' || ch == '\r' {
                    continue;
                }
                if seen.insert(ch) {
                    chars.push(ch);
                    if chars.len() >= 256 {
                        break;
                    }
                }
            }
            let count_u32 = chars.len().max(1) as u32;
            let cols = (count_u32 as f32).sqrt().ceil().max(1.0) as u32;
            let rows = count_u32.div_ceil(cols).max(1);
            let mut size = opts.size;
            let mut pad = (size * 0.25).ceil().max(2.0);
            let mut cell = (size * 1.25 + pad * 2.0).ceil().max(4.0);
            let max_cells = cols.max(rows) as f32;
            if max_cells * cell > max_side as f32 {
                let scale = ((max_side as f32 - 2.0) / (max_cells * cell)).clamp(0.01, 1.0);
                size = (size * scale).max(2.0);
                pad = (size * 0.25).ceil().max(1.0);
                cell = (size * 1.25 + pad * 2.0)
                    .ceil()
                    .min((max_side as f32 / max_cells).floor())
                    .max(2.0);
            }
            let width = ((cols as f32) * cell).round().clamp(1.0, max_side as f32) as u32;
            let height = ((rows as f32) * cell).round().clamp(1.0, max_side as f32) as u32;

            let mut vertices: Vec<Vertex3D> = Vec::new();
            let mut indices: Vec<u32> = Vec::new();
            let inner_limit = (cell - pad * 1.5).max(1.0);
            for (index, ch) in chars.iter().enumerate() {
                let s = ch.to_string();
                let char_mesh = build_glyph_mesh(&s, size, TextAlignMode::Center, 0.0, 1.2);
                if char_mesh.indices.is_empty() {
                    continue;
                }
                let (mut min_x, mut max_x, mut min_y, mut max_y) = (
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                );
                for v in &char_mesh.vertices {
                    min_x = min_x.min(v.position[0]);
                    max_x = max_x.max(v.position[0]);
                    min_y = min_y.min(v.position[1]);
                    max_y = max_y.max(v.position[1]);
                }
                let cx = 0.5 * (min_x + max_x);
                let cy = 0.5 * (min_y + max_y);
                let span = (max_x - min_x).max(max_y - min_y).max(1e-3);
                let fit_scale = if span > inner_limit {
                    inner_limit / span
                } else {
                    1.0
                };
                let col = (index as u32) % cols;
                let row = (index as u32) / cols;
                let tx = -(width as f32) * 0.5 + (col as f32 + 0.5) * cell;
                let ty = (height as f32) * 0.5 - (row as f32 + 0.5) * cell;
                let base_idx = vertices.len() as u32;
                for v in &char_mesh.vertices {
                    vertices.push(Vertex3D {
                        position: [
                            (v.position[0] - cx) * fit_scale + tx,
                            (v.position[1] - cy) * fit_scale + ty,
                            0.0,
                        ],
                        normal: v.normal,
                        uv: v.uv,
                        material_slot: 0,
                    });
                }
                for &idx in &char_mesh.indices {
                    indices.push(base_idx + idx);
                }
            }
            let combined = MeshData {
                vertices,
                indices,
                colors: Vec::new(),
                bounds: Aabb3::new(
                    Vec3::new(-(width as f32) * 0.5, -(height as f32) * 0.5, -1.0),
                    Vec3::new((width as f32) * 0.5, (height as f32) * 0.5, 1.0),
                ),
            };
            (
                combined,
                width,
                height,
                pad,
                [cols as f32, rows as f32],
                count_u32 as f32,
            )
        } else {
            if opts.text.is_empty() {
                let tex = self.ctx.create_rgba8_texture(
                    "zc-shader-plus-text-empty",
                    1,
                    1,
                    &[255, 255, 255, 0],
                )?;
                return Ok((tex, [1.0, 1.0], [1.0, 1.0], 1.0));
            }
            let mut mesh = build_glyph_mesh(
                &opts.text,
                opts.size,
                opts.align,
                opts.letter_spacing * opts.size,
                opts.line_height,
            );
            if mesh.indices.is_empty() {
                let tex = self.ctx.create_rgba8_texture(
                    "zc-shader-plus-text-empty",
                    1,
                    1,
                    &[255, 255, 255, 0],
                )?;
                return Ok((tex, [1.0, 1.0], [1.0, 1.0], 1.0));
            }
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for v in &mesh.vertices {
                min_x = min_x.min(v.position[0]);
                max_x = max_x.max(v.position[0]);
                min_y = min_y.min(v.position[1]);
                max_y = max_y.max(v.position[1]);
            }
            let mut pad = (opts.size * 0.25).ceil().max(2.0);
            let raw_w = (max_x - min_x).max(1.0) + pad * 2.0;
            let raw_h = (max_y - min_y).max(1.0) + pad * 2.0;
            let fit_scale = if raw_w.max(raw_h) > max_side as f32 {
                ((max_side as f32 - 2.0) / raw_w.max(raw_h)).clamp(0.01, 1.0)
            } else {
                1.0
            };
            pad *= fit_scale;
            let width = (raw_w * fit_scale).ceil().clamp(1.0, max_side as f32) as u32;
            let height = (raw_h * fit_scale).ceil().clamp(1.0, max_side as f32) as u32;
            let cx = 0.5 * (min_x + max_x);
            let cy = 0.5 * (min_y + max_y);
            for v in &mut mesh.vertices {
                v.position[0] = (v.position[0] - cx) * fit_scale;
                v.position[1] = (v.position[1] - cy) * fit_scale;
                v.position[2] = 0.0;
            }
            (mesh, width, height, pad, [1.0, 1.0], 1.0)
        };

        if mesh.indices.is_empty() {
            let raw = [255u8, 255, 255, 0].repeat((width * height) as usize);
            let tex = self
                .ctx
                .create_rgba8_texture("zc-shader-plus-text", width, height, &raw)?;
            return Ok((tex, [width as f32, height as f32], grid, count));
        }

        let gpu_verts: Vec<MeshVertex> = mesh
            .vertices
            .iter()
            .map(|v| MeshVertex {
                position: v.position,
                normal: v.normal,
                uv: v.uv,
                material_slot: v.material_slot,
            })
            .collect();
        let gpu_mesh = GpuMesh::from_slices(
            &self.ctx,
            &gpu_verts,
            &mesh.indices,
            Some("zc-shader-plus-text-mesh"),
        );

        let raw_target =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let depth =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Depth32Float)?;
        let half_w = (width as f32) * 0.5;
        let half_h = (height as f32) * 0.5;
        let view = Mat4::from_translation(Vec3::new(0.0, 0.0, -10.0)).to_cols_array_2d();
        let proj = mat4_orthographic_rh(-half_w, half_w, -half_h, half_h, 0.1, 100.0);
        let camera = CameraParams {
            view,
            proj,
            view_proj: mat4_mul(proj, view),
            eye_position: [0.0, 0.0, 10.0],
        };
        let draw = [MeshDrawCall {
            mesh: &gpu_mesh,
            model: mat4_identity(),
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Basic,
                base_color: [1.0, 1.0, 1.0],
                opacity: 1.0,
                side: CullSide::Both,
                blend: MaterialBlend::Opaque,
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: false,
            receive_shadow: false,
        }];
        let render_res = self.scene3d.render(
            &self.ctx,
            &raw_target,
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
        if let Err(err) = render_res {
            self.targets.release(raw_target);
            return Err(err);
        }

        let mut silhouette_rgba = Vec::new();
        let rb_res = readback_rgba8(&self.ctx, &raw_target, &mut silhouette_rgba);
        self.targets.release(raw_target);
        rb_res?;

        let pixel_count = (width as usize) * (height as usize);
        let mut out_rgba = vec![255u8; pixel_count * 4];
        if opts.sdf {
            let inside: Vec<bool> = silhouette_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| px[3] >= 128)
                .collect();
            let outside: Vec<bool> = inside.iter().map(|&b| !b).collect();
            let dist_to_inside = compute_edt_2d(&inside, width as usize, height as usize);
            let dist_to_outside = compute_edt_2d(&outside, width as usize, height as usize);
            let spread = (pad * 0.8).max(2.0);
            for i in 0..pixel_count {
                let distance = dist_to_inside[i] - dist_to_outside[i];
                let a = ((0.5 - distance / (2.0 * spread)).clamp(0.0, 1.0) * 255.0).round() as u8;
                out_rgba[i * 4 + 3] = a;
            }
        } else {
            for (i, px) in silhouette_rgba.as_chunks::<4>().0.iter().enumerate() {
                out_rgba[i * 4 + 3] = px[3];
            }
        }

        let tex = self
            .ctx
            .create_rgba8_texture("zc-shader-plus-text", width, height, &out_rgba)?;
        Ok((tex, [width as f32, height as f32], grid, count))
    }
}

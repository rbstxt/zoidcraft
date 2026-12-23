use super::*;

impl ProjectRenderEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_text_2d(
        &mut self,
        layer_id: Uuid,
        text: &str,
        font: Option<&str>,
        size: u32,
        shapes: &[Shape2DNode],
        text_align: TextAlignMode,
        text_plus_2d: Option<&serde_json::Value>,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
    ) -> Result<RenderTarget, RenderError> {
        let seq_w = env.sequence_resolution[0].max(1) as f32;
        let seq_h = env.sequence_resolution[1].max(1) as f32;
        let scale_x = (width as f32) / seq_w;
        let scale_y = (height as f32) / seq_h;
        let preview_scale = scale_y;
        // P6 P1: Remove the `.max(8)` and `.min(height as f32)` clamps that broke small
        // text (`size < 8`) and large kinetic typography (`size > seq_h`).
        let px_size = ((size.max(1) as f32) * preview_scale).max(0.5);
        let curve_segments = (px_size / 8.0).clamp(8.0, 24.0).round() as u32;

        // P6 P0: Evaluate ordered paint operations (Fill & Stroke) and node transforms from `shapes`.
        let mut paint_ops = collect_ordered_shape_ops(shapes, env);
        if paint_ops.is_empty() {
            paint_ops.push(EvalPaintOp::Fill([1.0, 1.0, 1.0, 1.0]));
        }
        let has_stroke = paint_ops
            .iter()
            .any(|op| matches!(op, EvalPaintOp::Stroke(_, w) if *w > 0.0));
        let text_transform = extract_primary_shape_transform(shapes, env);
        let resolved_font = resolve_font_bytes(env.project, env.plugins, font);
        let primary_bytes = resolved_font
            .as_ref()
            .map_or(DEFAULT_TTF_FONT_BYTES, ResolvedFont::as_slice);
        let cjk_fallback = if font_has_missing_glyphs(primary_bytes, text) {
            resolve_system_cjk_fallback_font()
        } else {
            None
        };
        let fallback_slice = cjk_fallback.as_deref();

        // Text+ 2D (`zoidiumTextPlus2D`) per-character transform path!
        if let Some(tp_json) = text_plus_2d {
            let params = Text3DParams {
                text: text.to_owned(),
                height: px_size,
                thickness: 0.0,
                curve_segments,
                bevel_enabled: false,
                bevel_thickness: 0.0,
                bevel_size: 0.0,
                bevel_segments: 1,
                align: text_align,
                uv_mode: UvMode::Current,
                letter_spacing: 0.0,
                line_height: 1.2,
            };
            let ext_opts = Text3DExtendedOptions::default();
            let char_meshes = self.get_or_build_text_character_meshes(
                env.project,
                env.plugins,
                font,
                &params,
                &ext_opts,
                Vec3::ONE,
            );
            if !char_meshes.is_empty() {
                let expr_cb = |expr_src: &str, f: f64| -> Option<f64> {
                    eval_scalar_expr_at_frame(expr_src, env, f)
                };
                let char_tfs = evaluate_text_plus_2d_chars(
                    tp_json,
                    char_meshes.len(),
                    env.frame,
                    env.cut[0],
                    env.fps,
                    Some(&expr_cb),
                );
                let any_active = char_tfs.iter().any(|ct| !ct.is_neutral());
                if any_active {
                    let base_model = Mat4::from_translation(Vec3::new(
                        text_transform.position[0] * scale_x,
                        text_transform.position[1] * scale_y,
                        0.0,
                    )) * Mat4::from_rotation_z(text_transform.rotation)
                        * Mat4::from_scale(Vec3::new(
                            text_transform.scale[0],
                            text_transform.scale[1],
                            1.0,
                        ));

                    if has_stroke {
                        // Preserves ordered stroke outlines, multi-fill styles, per-character
                        // opacity, and 2x2 subpixel SSAA on both native and wasm32 (no GPU readback).
                        let mut tp_h = fnv1a_hash64(b"text2d_tp_stroked_v1");
                        tp_h = hash_u64(tp_h, u64::from(width));
                        tp_h = hash_u64(tp_h, u64::from(height));
                        tp_h = hash_u64(tp_h, fnv1a_hash64(text.as_bytes()));
                        if let Some(f) = font {
                            tp_h = hash_u64(tp_h, fnv1a_hash64(f.as_bytes()));
                            if let Some(rec) = env.project.assets.get(f) {
                                tp_h = hash_u64(tp_h, hash_asset_record(rec));
                            }
                        }
                        tp_h = hash_u64(tp_h, u64::from(px_size.to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(curve_segments));
                        tp_h = hash_u64(tp_h, u64::from(text_align as u32));
                        tp_h = hash_u64(tp_h, u64::from(scale_x.to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(scale_y.to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(preview_scale.to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(text_transform.position[0].to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(text_transform.position[1].to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(text_transform.rotation.to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(text_transform.scale[0].to_bits()));
                        tp_h = hash_u64(tp_h, u64::from(text_transform.scale[1].to_bits()));
                        tp_h = hash_paint_ops(tp_h, &paint_ops);
                        tp_h = hash_u64(tp_h, char_tfs.len() as u64);
                        for ct in &char_tfs {
                            tp_h = hash_u64(tp_h, u64::from(ct.offset[0].to_bits()));
                            tp_h = hash_u64(tp_h, u64::from(ct.offset[1].to_bits()));
                            tp_h = hash_u64(tp_h, u64::from(ct.scale[0].to_bits()));
                            tp_h = hash_u64(tp_h, u64::from(ct.scale[1].to_bits()));
                            tp_h = hash_u64(tp_h, u64::from(ct.rotation_rad.to_bits()));
                            tp_h = hash_u64(tp_h, u64::from(ct.opacity.to_bits()));
                        }

                        let color = self.targets.acquire(
                            &self.ctx,
                            width,
                            height,
                            wgpu::TextureFormat::Rgba8Unorm,
                        )?;
                        let tp_key = TextureCacheKey {
                            asset_key: format!("text2d_tp_stroked:{layer_id}"),
                            content_hash: tp_h,
                            premultiply: true,
                        };
                        if let Some(cached) = self.touch_cached_texture(&tp_key) {
                            self.compositor.blit(&self.ctx, &cached.view, &color);
                            return Ok(color);
                        }

                        let max_stroke_w = paint_ops
                            .iter()
                            .filter_map(|op| match op {
                                EvalPaintOp::Stroke(_, w) => Some(*w),
                                EvalPaintOp::Fill(_) => None,
                            })
                            .fold(0.0_f32, f32::max);
                        let stroke_pad = (max_stroke_w * preview_scale * 0.5).ceil() + 2.0;
                        let canvas_w = width as usize;
                        let canvas_h = height as usize;
                        let mut fb = vec![[0.0_f32; 4]; canvas_w * canvas_h];

                        for (ci, ch) in char_meshes.iter().enumerate() {
                            if ch.mesh.indices.is_empty() {
                                continue;
                            }
                            let ct = char_tfs.get(ci).copied().unwrap_or_default();
                            let char_op = ct.opacity.clamp(0.0, 1.0);
                            if char_op <= 1e-4 {
                                continue;
                            }
                            let ch_pos = ch.anchor_pos
                                + Vec3::new(ct.offset[0] * scale_x, ct.offset[1] * scale_y, 0.0);
                            let ch_mat = base_model
                                * Mat4::from_translation(ch_pos)
                                * Mat4::from_rotation_z(ct.rotation_rad)
                                * Mat4::from_scale(Vec3::new(ct.scale[0], ct.scale[1], 1.0))
                                * Mat4::from_translation(ch.mesh_offset)
                                * Mat4::from_scale(ch.mesh_scale);
                            if let Some((bx0, by0, bw, bh, local_sil)) =
                                rasterize_mesh_silhouette_2x2_boxed(
                                    &ch.mesh, ch_mat, width, height, stroke_pad,
                                )
                            {
                                let shaded_box = shade_silhouette_with_paint_ops(
                                    &local_sil,
                                    bw,
                                    bh,
                                    &paint_ops,
                                    preview_scale,
                                );
                                for ly in 0..bh {
                                    let dst_row = (by0 + ly) * canvas_w + bx0;
                                    let src_row = ly * bw * 4;
                                    for lx in 0..bw {
                                        let so = src_row + lx * 4;
                                        let sa_raw = f32::from(shaded_box[so + 3]) / 255.0;
                                        let sa = sa_raw * char_op;
                                        if sa <= 1e-6 {
                                            continue;
                                        }
                                        let sr = (f32::from(shaded_box[so]) / 255.0) * char_op;
                                        let sg = (f32::from(shaded_box[so + 1]) / 255.0) * char_op;
                                        let sb = (f32::from(shaded_box[so + 2]) / 255.0) * char_op;
                                        let dst = &mut fb[dst_row + lx];
                                        let inv = 1.0 - sa;
                                        dst[0] = sr + dst[0] * inv;
                                        dst[1] = sg + dst[1] * inv;
                                        dst[2] = sb + dst[2] * inv;
                                        dst[3] = sa + dst[3] * inv;
                                    }
                                }
                            }
                        }

                        let shaded = fb_to_rgba8(&fb);
                        let tex = match self.ctx.create_rgba8_texture(
                            "zc-text2d-tp-stroked",
                            width,
                            height,
                            &shaded,
                        ) {
                            Ok(t) => t,
                            Err(err) => {
                                self.targets.release(color);
                                return Err(err);
                            }
                        };
                        let cached = self.insert_cached_texture(tp_key, tex);
                        self.compositor.blit(&self.ctx, &cached.view, &color);
                        return Ok(color);
                    }

                    // Fill-only Text+ 2D path: preserves all stacked Fill paint ops and 2x SSAA.
                    let mut fill_ops: Vec<[f32; 4]> = paint_ops
                        .iter()
                        .filter_map(|op| match op {
                            EvalPaintOp::Fill(c) => Some(*c),
                            EvalPaintOp::Stroke(_, _) => None,
                        })
                        .collect();
                    if fill_ops.is_empty() {
                        fill_ops.push([1.0, 1.0, 1.0, 1.0]);
                    }
                    let mut gpu_chars: Vec<(Arc<GpuMesh>, Mat4, f32)> =
                        Vec::with_capacity(char_meshes.len());
                    for (ci, ch) in char_meshes.iter().enumerate() {
                        if ch.mesh.indices.is_empty() {
                            continue;
                        }
                        let ct = char_tfs.get(ci).copied().unwrap_or_default();
                        let char_op = ct.opacity.clamp(0.0, 1.0);
                        if char_op <= 1e-4 {
                            continue;
                        }
                        let ch_pos = ch.anchor_pos
                            + Vec3::new(ct.offset[0] * scale_x, ct.offset[1] * scale_y, 0.0);
                        let ch_mat = base_model
                            * Mat4::from_translation(ch_pos)
                            * Mat4::from_rotation_z(ct.rotation_rad)
                            * Mat4::from_scale(Vec3::new(ct.scale[0], ct.scale[1], 1.0))
                            * Mat4::from_translation(ch.mesh_offset)
                            * Mat4::from_scale(ch.mesh_scale);
                        let mut mh = fnv1a_hash64(b"text2d_tp_char_v2");
                        mh = hash_u64(mh, fnv1a_hash64(text.as_bytes()));
                        if let Some(f) = font {
                            mh = hash_u64(mh, fnv1a_hash64(f.as_bytes()));
                            if let Some(rec) = env.project.assets.get(f) {
                                mh = hash_u64(mh, hash_asset_record(rec));
                            }
                        }
                        mh = hash_u64(mh, u64::from(px_size.to_bits()));
                        mh = hash_u64(mh, ci as u64);
                        let key = MeshCacheKey {
                            object_id: layer_id,
                            content_hash: mh,
                        };
                        let handle = self.touch_cached_mesh(key).unwrap_or_else(|| {
                            self.insert_cached_mesh(key, &ch.mesh, "zc-text2d-tp-char")
                        });
                        gpu_chars.push((handle.mesh, ch_mat, char_op));
                    }

                    let color = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    if gpu_chars.is_empty() {
                        self.compositor
                            .clear_target(&self.ctx, &color, wgpu::Color::TRANSPARENT);
                        return Ok(color);
                    }
                    let half_w = (width as f32) * 0.5;
                    let half_h = (height as f32) * 0.5;
                    let view =
                        Mat4::from_translation(Vec3::new(0.0, 0.0, -10.0)).to_cols_array_2d();
                    let proj = mat4_orthographic_rh(-half_w, half_w, -half_h, half_h, 0.1, 100.0);
                    let camera = CameraParams {
                        view,
                        proj,
                        view_proj: mat4_mul(proj, view),
                        eye_position: [0.0, 0.0, 10.0],
                    };
                    return self.render_text_meshes_gpu_fills(
                        color,
                        &gpu_chars,
                        &fill_ops,
                        camera,
                        CullSide::Both,
                    );
                }
            }
        }

        let mut h = fnv1a_hash64(b"text_2d_v3");
        h = hash_u64(h, fnv1a_hash64(text.as_bytes()));
        if let Some(f) = font {
            h = hash_u64(h, fnv1a_hash64(f.as_bytes()));
            if let Some(rec) = env.project.assets.get(f) {
                h = hash_u64(h, hash_asset_record(rec));
            }
        }
        h = hash_u64(h, u64::from(px_size.to_bits()));
        h = hash_u64(h, u64::from(curve_segments));
        h = hash_u64(h, u64::from(text_align as u32));

        // Compose `shapes[0]` (and ancestor group) 2D transform into the 3D ortho model matrix.
        let model_mat = Mat4::from_translation(Vec3::new(
            text_transform.position[0] * scale_x,
            text_transform.position[1] * scale_y,
            0.0,
        )) * Mat4::from_rotation_z(text_transform.rotation)
            * Mat4::from_scale(Vec3::new(
                text_transform.scale[0],
                text_transform.scale[1],
                1.0,
            ));

        let build_text_cpu_mesh = || {
            let params = Text3DParams {
                text: text.to_owned(),
                height: px_size,
                thickness: 0.0,
                curve_segments,
                bevel_enabled: false,
                bevel_thickness: 0.0,
                bevel_size: 0.0,
                bevel_segments: 1,
                align: text_align,
                uv_mode: UvMode::Current,
                letter_spacing: 0.0,
                line_height: 1.2,
            };
            let ext_opts = Text3DExtendedOptions::default();
            build_text3d_mesh_with_fallback(primary_bytes, fallback_slice, &params, &ext_opts)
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

        if !has_stroke {
            let mesh_key = MeshCacheKey {
                object_id: layer_id,
                content_hash: h,
            };
            let mesh_opt = if let Some(cached) = self.touch_cached_mesh(mesh_key) {
                Some(cached)
            } else {
                let mesh = build_text_cpu_mesh();
                if mesh.indices.is_empty() {
                    None
                } else {
                    Some(self.insert_cached_mesh(mesh_key, &mesh, "zc-text2d-mesh"))
                }
            };

            let color =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            let Some(cached_mesh) = mesh_opt else {
                self.compositor
                    .clear_target(&self.ctx, &color, wgpu::Color::TRANSPARENT);
                return Ok(color);
            };

            let mut fill_ops: Vec<[f32; 4]> = paint_ops
                .iter()
                .filter_map(|op| match op {
                    EvalPaintOp::Fill(c) => Some(*c),
                    EvalPaintOp::Stroke(_, _) => None,
                })
                .collect();
            if fill_ops.is_empty() {
                fill_ops.push([1.0, 1.0, 1.0, 1.0]);
            }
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
            let items = [(cached_mesh.mesh, model_mat, 1.0_f32)];
            return self.render_text_meshes_gpu_fills(
                color,
                &items,
                &fill_ops,
                camera,
                CullSide::Front,
            );
        }

        // Stroke + Fill ordered path: rasterize glyph triangles directly on CPU with 2x2 SSAA
        // and shade via 2D EDT before uploading to RGBA8 texture (avoids synchronous GPU readback
        // so Stroked Text2D works identically on wasm32 and Desktop).
        let color =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let mut stroke_h = fnv1a_hash64(b"text2d_stroked_v2");
        stroke_h = hash_u64(stroke_h, u64::from(width));
        stroke_h = hash_u64(stroke_h, u64::from(height));
        stroke_h = hash_u64(stroke_h, h);
        stroke_h = hash_u64(stroke_h, u64::from(scale_x.to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(scale_y.to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(preview_scale.to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(text_transform.position[0].to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(text_transform.position[1].to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(text_transform.rotation.to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(text_transform.scale[0].to_bits()));
        stroke_h = hash_u64(stroke_h, u64::from(text_transform.scale[1].to_bits()));
        stroke_h = hash_paint_ops(stroke_h, &paint_ops);
        let stroke_key = TextureCacheKey {
            asset_key: format!("text2d_stroked:{layer_id}"),
            content_hash: stroke_h,
            premultiply: true,
        };
        if let Some(cached) = self.touch_cached_texture(&stroke_key) {
            self.compositor.blit(&self.ctx, &cached.view, &color);
            return Ok(color);
        }

        let cpu_mesh = build_text_cpu_mesh();
        if cpu_mesh.indices.is_empty() {
            self.compositor
                .clear_target(&self.ctx, &color, wgpu::Color::TRANSPARENT);
            return Ok(color);
        }

        let max_stroke_w = paint_ops
            .iter()
            .filter_map(|op| match op {
                EvalPaintOp::Stroke(_, w) => Some(*w),
                EvalPaintOp::Fill(_) => None,
            })
            .fold(0.0_f32, f32::max);
        let stroke_pad = (max_stroke_w * preview_scale * 0.5).ceil() + 2.0;

        let mut full_rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        if let Some((bx0, by0, bw, bh, local_sil)) =
            rasterize_mesh_silhouette_2x2_boxed(&cpu_mesh, model_mat, width, height, stroke_pad)
        {
            let shaded_box =
                shade_silhouette_with_paint_ops(&local_sil, bw, bh, &paint_ops, preview_scale);
            let row_bytes = bw * 4;
            let canvas_stride = (width as usize) * 4;
            for ly in 0..bh {
                let dst_off = (by0 + ly) * canvas_stride + bx0 * 4;
                let src_off = ly * row_bytes;
                full_rgba[dst_off..dst_off + row_bytes]
                    .copy_from_slice(&shaded_box[src_off..src_off + row_bytes]);
            }
        }

        let tex =
            match self
                .ctx
                .create_rgba8_texture("zc-text2d-stroked", width, height, &full_rgba)
            {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(color);
                    return Err(err);
                }
            };
        let cached = self.insert_cached_texture(stroke_key, tex);
        self.compositor.blit(&self.ctx, &cached.view, &color);
        Ok(color)
    }

    /// Renders one or more ordered `Fill` paint passes for 2D text meshes on GPU with 2x SSAA.
    pub(crate) fn render_text_meshes_gpu_fills(
        &mut self,
        color: RenderTarget,
        items: &[(Arc<GpuMesh>, Mat4, f32)],
        fill_ops: &[[f32; 4]],
        camera: CameraParams,
        side: CullSide,
    ) -> Result<RenderTarget, RenderError> {
        let width = color.width;
        let height = color.height;
        let max_dim = self.ctx.device.limits().max_texture_dimension_2d;
        let ss = if width * 2 <= max_dim && height * 2 <= max_dim && width * height <= 2_073_600 {
            2u32
        } else {
            1u32
        };
        let rw = width * ss;
        let rh = height * ss;

        let depth = match self
            .targets
            .acquire(&self.ctx, rw, rh, wgpu::TextureFormat::Depth32Float)
        {
            Ok(d) => d,
            Err(err) => {
                self.targets.release(color);
                return Err(err);
            }
        };

        if fill_ops.len() == 1 {
            let draws = build_text_fill_draws(items, fill_ops[0], side);
            if draws.is_empty() {
                self.targets.release(depth);
                self.compositor
                    .clear_target(&self.ctx, &color, wgpu::Color::TRANSPARENT);
                return Ok(color);
            }
            if ss > 1 {
                let ss_target =
                    match self
                        .targets
                        .acquire(&self.ctx, rw, rh, wgpu::TextureFormat::Rgba8Unorm)
                    {
                        Ok(t) => t,
                        Err(err) => {
                            self.targets.release(depth);
                            self.targets.release(color);
                            return Err(err);
                        }
                    };
                let res = self.scene3d.render(
                    &self.ctx,
                    &ss_target,
                    &depth,
                    &Scene3DPassInput {
                        camera,
                        lights: &[],
                        meshes: &draws,
                        particles: &[],
                        compat_mode: RenderCompatMode::Current,
                        editing_camera: false,
                        selection_aabb: None,
                    },
                );
                self.targets.release(depth);
                return match res {
                    Ok(()) => {
                        self.compositor.blit(&self.ctx, &ss_target.view, &color);
                        self.targets.release(ss_target);
                        Ok(color)
                    }
                    Err(err) => {
                        self.targets.release(ss_target);
                        self.targets.release(color);
                        Err(err)
                    }
                };
            }
            let res = self.scene3d.render(
                &self.ctx,
                &color,
                &depth,
                &Scene3DPassInput {
                    camera,
                    lights: &[],
                    meshes: &draws,
                    particles: &[],
                    compat_mode: RenderCompatMode::Current,
                    editing_camera: false,
                    selection_aabb: None,
                },
            );
            self.targets.release(depth);
            return match res {
                Ok(()) => Ok(color),
                Err(err) => {
                    self.targets.release(color);
                    Err(err)
                }
            };
        }

        // Multiple ordered Fill paint ops: render each fill pass at SSAA resolution and
        // composite sequentially with premultiplied SrcOver before downsampling into `color`.
        let mut accum =
            match self
                .targets
                .acquire(&self.ctx, rw, rh, wgpu::TextureFormat::Rgba8Unorm)
            {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(depth);
                    self.targets.release(color);
                    return Err(err);
                }
            };
        self.compositor
            .clear_target(&self.ctx, &accum, wgpu::Color::TRANSPARENT);
        let pass_target =
            match self
                .targets
                .acquire(&self.ctx, rw, rh, wgpu::TextureFormat::Rgba8Unorm)
            {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(accum);
                    self.targets.release(depth);
                    self.targets.release(color);
                    return Err(err);
                }
            };

        for &fill in fill_ops {
            let draws = build_text_fill_draws(items, fill, side);
            if draws.is_empty() {
                continue;
            }
            if let Err(err) = self.scene3d.render(
                &self.ctx,
                &pass_target,
                &depth,
                &Scene3DPassInput {
                    camera,
                    lights: &[],
                    meshes: &draws,
                    particles: &[],
                    compat_mode: RenderCompatMode::Current,
                    editing_camera: false,
                    selection_aabb: None,
                },
            ) {
                self.targets.release(pass_target);
                self.targets.release(accum);
                self.targets.release(depth);
                self.targets.release(color);
                return Err(err);
            }
            let next_accum =
                match self
                    .targets
                    .acquire(&self.ctx, rw, rh, wgpu::TextureFormat::Rgba8Unorm)
                {
                    Ok(t) => t,
                    Err(err) => {
                        self.targets.release(pass_target);
                        self.targets.release(accum);
                        self.targets.release(depth);
                        self.targets.release(color);
                        return Err(err);
                    }
                };
            self.compositor.composite_layer(
                &self.ctx,
                &accum,
                &pass_target,
                &next_accum,
                LayerTransform2D::default(),
                1.0,
                BlendMode::SrcOver,
            );
            self.targets.release(accum);
            accum = next_accum;
        }

        self.targets.release(pass_target);
        self.targets.release(depth);
        self.compositor.blit(&self.ctx, &accum.view, &color);
        self.targets.release(accum);
        Ok(color)
    }
}

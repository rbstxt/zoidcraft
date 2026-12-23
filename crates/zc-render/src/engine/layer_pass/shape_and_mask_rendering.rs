use super::*;

impl ProjectRenderEngine {
    pub(crate) fn render_preset_shape_2d(
        &mut self,
        layer_id: Uuid,
        preset: PresetShapeKind,
        shapes: &[Shape2DNode],
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
    ) -> Result<RenderTarget, RenderError> {
        let mut h = fnv1a_hash64(b"preset_shape_2d_v2");
        h = hash_u64(h, u64::from(width));
        h = hash_u64(h, u64::from(height));
        h = hash_u64(h, u64::from(env.sequence_resolution[0]));
        h = hash_u64(h, u64::from(env.sequence_resolution[1]));
        h = hash_u64(
            h,
            match preset {
                PresetShapeKind::Ellipse => 1,
                PresetShapeKind::Rectangle => 2,
            },
        );
        h = hash_shape_nodes(h, shapes, env);

        let key = TextureCacheKey {
            asset_key: format!("layer:{layer_id}"),
            content_hash: h,
            premultiply: true,
        };
        let tex = if let Some(cached) = self.touch_cached_texture(&key) {
            cached
        } else {
            let rgba = rasterize_preset_shape_nodes(preset, shapes, env, width, height);
            let created =
                self.ctx
                    .create_rgba8_texture("zc-preset-shape-2d", width, height, &rgba)?;
            self.insert_cached_texture(key, created)
        };

        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.compositor.blit(&self.ctx, &tex.view, &dst);
        Ok(dst)
    }

    pub(crate) fn render_shape_2d(
        &mut self,
        layer_id: Uuid,
        shapes: &[Shape2DNode],
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
    ) -> Result<RenderTarget, RenderError> {
        let mut h = fnv1a_hash64(b"shape_2d_v2");
        h = hash_u64(h, u64::from(width));
        h = hash_u64(h, u64::from(height));
        h = hash_u64(h, u64::from(env.sequence_resolution[0]));
        h = hash_u64(h, u64::from(env.sequence_resolution[1]));
        h = hash_shape_nodes(h, shapes, env);

        let key = TextureCacheKey {
            asset_key: format!("shape2d:{layer_id}"),
            content_hash: h,
            premultiply: true,
        };
        let tex = if let Some(cached) = self.touch_cached_texture(&key) {
            cached
        } else {
            let rgba = rasterize_shape_nodes(shapes, env, width, height);
            let created = self
                .ctx
                .create_rgba8_texture("zc-shape-2d", width, height, &rgba)?;
            self.insert_cached_texture(key, created)
        };

        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.compositor.blit(&self.ctx, &tex.view, &dst);
        Ok(dst)
    }

    pub(crate) fn render_shape_plus_2d(
        &mut self,
        layer_id: Uuid,
        payload: &serde_json::Value,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
    ) -> Result<RenderTarget, RenderError> {
        let mut text_info = ShapePlusTextFontInfo::default();
        collect_shape_plus_text_font_info(payload, &mut text_info, 0);

        let resolved_primary = if text_info.has_text {
            resolve_font_bytes(env.project, env.plugins, text_info.font.as_deref())
        } else {
            None
        };
        let primary_bytes = resolved_primary
            .as_ref()
            .map_or(DEFAULT_TTF_FONT_BYTES, ResolvedFont::as_slice);
        let resolved_explicit_fallback = if text_info.has_text {
            resolve_font_bytes(env.project, env.plugins, text_info.fallback_font.as_deref())
        } else {
            None
        };
        let system_cjk_fallback = if text_info.has_text
            && resolved_explicit_fallback.is_none()
            && (text_info.combined_text.is_empty()
                || font_has_missing_glyphs(primary_bytes, &text_info.combined_text))
        {
            resolve_system_cjk_fallback_font()
        } else {
            None
        };
        let fallback_slice: Option<&[u8]> = resolved_explicit_fallback
            .as_ref()
            .map(ResolvedFont::as_slice)
            .or(system_cjk_fallback.as_deref());

        let mut h = fnv1a_hash64(b"shape_plus_2d_v4");
        h = hash_u64(h, u64::from(width));
        h = hash_u64(h, u64::from(height));
        h = hash_u64(h, u64::from(env.sequence_resolution[0]));
        h = hash_u64(h, u64::from(env.sequence_resolution[1]));
        if shape_plus_is_time_dependent(payload) {
            h = hash_f64(h, env.frame);
            h = hash_f64(h, env.fps);
        }
        h = hash_json_value(h, payload);
        h = hash_u64(h, u64::from(text_info.has_text));
        if text_info.has_text {
            if let Some(ref f) = text_info.font {
                h = hash_u64(h, fnv1a_hash64(f.as_bytes()));
                if let Some(ah) = find_font_asset_hash(env.project, f) {
                    h = hash_u64(h, ah);
                }
            }
            h = hash_u64(h, u64::from(resolved_primary.is_some()));
            h = hash_u64(h, primary_bytes.len() as u64);
            if let Some(ref fb) = text_info.fallback_font {
                h = hash_u64(h, fnv1a_hash64(fb.as_bytes()));
                if let Some(ah) = find_font_asset_hash(env.project, fb) {
                    h = hash_u64(h, ah);
                }
            }
            h = hash_u64(h, u64::from(fallback_slice.is_some()));
            h = hash_u64(h, fallback_slice.map_or(0, |b| b.len() as u64));
        }

        let key = TextureCacheKey {
            asset_key: format!("shapeplus:{layer_id}"),
            content_hash: h,
            premultiply: true,
        };
        let tex = if let Some(cached) = self.touch_cached_texture(&key) {
            cached
        } else {
            let expr_cb = |expr_src: &str, f: f64| -> Option<f64> {
                eval_scalar_expr_at_frame(expr_src, env, f)
            };
            let rgba = if text_info.has_text {
                crate::shape_plus::rasterize_shape_plus_ex(
                    payload,
                    width,
                    height,
                    env.sequence_resolution,
                    env.frame,
                    env.fps,
                    Some(&expr_cb),
                    Some(primary_bytes),
                    fallback_slice,
                )
            } else {
                rasterize_shape_plus(
                    payload,
                    width,
                    height,
                    env.sequence_resolution,
                    env.frame,
                    env.fps,
                    Some(&expr_cb),
                )
            };
            let created =
                self.ctx
                    .create_rgba8_texture("zc-shape-plus-2d", width, height, &rgba)?;
            self.insert_cached_texture(key, created)
        };
        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.compositor.blit(&self.ctx, &tex.view, &dst);
        Ok(dst)
    }

    pub(crate) fn apply_typed_layer_masks(
        &mut self,
        layer_target: RenderTarget,
        layer_id: Uuid,
        typed_masks: &[zc_project::LayerMask],
        env: &EvalEnv<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let mut masks = Vec::new();
        for m in typed_masks.iter().take(32) {
            if !m.enabled {
                continue;
            }
            let flat: Vec<f32> = if !m.path.channels.is_empty() {
                m.path.channels.iter().map(|ch| eval_f32(ch, env)).collect()
            } else if !m.path.keyframes.is_empty() {
                eval_property_track_f32_array(&m.path, env)
            } else {
                match eval_property_track(&m.path, env) {
                    PropertyValue::Json(v) => eval_json_anim_f32_array_aa(Some(&v), env),
                    _ => Vec::new(),
                }
            };
            let vcount = if m.vertex_ids.is_empty() {
                flat.len() / 6
            } else {
                m.vertex_ids.len()
            }
            .min(256);
            let mut vertices = Vec::with_capacity(vcount);
            for i in 0..vcount {
                let b = i * 6;
                if b + 5 < flat.len() {
                    vertices.push(BezierVertex2D {
                        point: [flat[b], flat[b + 1]],
                        in_h: [flat[b + 2], flat[b + 3]],
                        out_h: [flat[b + 4], flat[b + 5]],
                    });
                }
            }
            let mode = match m.mode {
                zc_project::MaskMode::Add => "add",
                zc_project::MaskMode::Subtract => "subtract",
                zc_project::MaskMode::Intersect => "intersect",
            }
            .to_owned();
            masks.push(EvaluatedZoidiumMask {
                vertices,
                closed: m.closed,
                mode,
                feather: (m.feather as f32).clamp(0.0, 500.0),
                expansion: (m.expansion as f32).clamp(-128.0, 128.0),
                opacity: (m.opacity as f32).clamp(0.0, 1.0),
                invert: m.invert,
            });
        }
        self.apply_evaluated_masks(layer_target, layer_id, &masks, env)
    }

    pub(crate) fn apply_zoidium_layer_masks(
        &mut self,
        layer_target: RenderTarget,
        layer_id: Uuid,
        masks_val: &serde_json::Value,
        env: &EvalEnv<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let Some(arr) = masks_val.as_array() else {
            return Ok(layer_target);
        };
        if arr.is_empty() {
            return Ok(layer_target);
        }
        let masks = evaluate_zoidium_masks(arr, env);
        self.apply_evaluated_masks(layer_target, layer_id, &masks, env)
    }

    pub(crate) fn apply_evaluated_masks(
        &mut self,
        layer_target: RenderTarget,
        layer_id: Uuid,
        masks: &[EvaluatedZoidiumMask],
        env: &EvalEnv<'_>,
    ) -> Result<RenderTarget, RenderError> {
        if masks.is_empty() {
            return Ok(layer_target);
        }
        let w = layer_target.width;
        let h = layer_target.height;
        let mut hash = fnv1a_hash64(b"zoidium_masks_aa_v2");
        hash = hash_u64(hash, u64::from(w));
        hash = hash_u64(hash, u64::from(h));
        hash = hash_u64(hash, u64::from(env.sequence_resolution[0]));
        hash = hash_u64(hash, u64::from(env.sequence_resolution[1]));
        for m in masks {
            hash = hash_u64(hash, u64::from(m.closed));
            hash = hash_u64(hash, u64::from(m.invert));
            hash = hash_u64(hash, fnv1a_hash64(m.mode.as_bytes()));
            hash = hash_u64(hash, u64::from(m.feather.to_bits()));
            hash = hash_u64(hash, u64::from(m.expansion.to_bits()));
            hash = hash_u64(hash, u64::from(m.opacity.to_bits()));
            hash = hash_u64(hash, m.vertices.len() as u64);
            for v in &m.vertices {
                for &c in &[
                    v.point[0], v.point[1], v.in_h[0], v.in_h[1], v.out_h[0], v.out_h[1],
                ] {
                    hash = hash_u64(hash, u64::from(c.to_bits()));
                }
            }
        }
        let key = TextureCacheKey {
            asset_key: format!("zmask:{layer_id}"),
            content_hash: hash,
            premultiply: false,
        };
        let mask_tex = if let Some(cached) = self.touch_cached_texture(&key) {
            cached
        } else {
            let sx = (w as f32) / (env.sequence_resolution[0].max(1) as f32);
            let sy = (h as f32) / (env.sequence_resolution[1].max(1) as f32);
            let scale = (sx + sy) * 0.5;
            let aa_masks: Vec<ShapePlusMask> = masks
                .iter()
                .map(|m| ShapePlusMask {
                    vertices: m
                        .vertices
                        .iter()
                        .map(|v| {
                            [
                                v.point[0] * sx,
                                v.point[1] * sy,
                                v.in_h[0] * sx,
                                v.in_h[1] * sy,
                                v.out_h[0] * sx,
                                v.out_h[1] * sy,
                            ]
                        })
                        .collect(),
                    closed: m.closed,
                    mode: m.mode.clone(),
                    feather: (m.feather * scale).clamp(0.0, 500.0),
                    expansion: (m.expansion * scale).clamp(-128.0, 128.0),
                    opacity: m.opacity.clamp(0.0, 1.0),
                    invert: m.invert,
                    enabled: true,
                })
                .collect();
            let cov_u8 = rasterize_masks_aa(&aa_masks, w, h);
            let mut cov_rgba = Vec::with_capacity(cov_u8.len() * 4);
            for b in cov_u8 {
                cov_rgba.extend_from_slice(&[b, b, b, b]);
            }
            let created = self
                .ctx
                .create_rgba8_texture("zc-zoidium-mask", w, h, &cov_rgba)?;
            self.insert_cached_texture(key, created)
        };
        let masked = self
            .targets
            .acquire(&self.ctx, w, h, wgpu::TextureFormat::Rgba8Unorm)?;
        // Premultiplied DstIn: outputs `layer_target * mask_tex.a` on all 4 channels.
        self.compositor.composite_layer(
            &self.ctx,
            &layer_target,
            &mask_tex,
            &masked,
            LayerTransform2D::default(),
            1.0,
            BlendMode::DstIn,
        );
        self.targets.release(layer_target);
        Ok(masked)
    }
}

use super::*;

impl ProjectRenderEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_layer_content(
        &mut self,
        backdrop: &RenderTarget,
        layer: &Layer,
        env: &EvalEnv<'_>,
        width: u32,
        height: u32,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
        shared_camera: Option<CameraParams>,
        scene_override: Option<&Scene3DOverride<'_>>,
    ) -> Result<Option<RenderTarget>, RenderError> {
        let seq_w = env.sequence_resolution[0].max(1) as f32;
        let seq_h = env.sequence_resolution[1].max(1) as f32;
        let scale_x = (width as f32) / seq_w;
        let scale_y = (height as f32) / seq_h;

        match &layer.kind {
            LayerKind::Scene3D {
                objects,
                shadow_mode,
            } => {
                let shadows_enabled = parse_preserved_shadows(layer.preserved.get("shadows"));
                let scene_bg = match env.sequence.scene_backdrops.get(&layer.id) {
                    Some(bd) => {
                        if bd.mode == 0 {
                            None
                        } else {
                            let opacity = eval_f32(&bd.opacity, env).clamp(0.0, 1.0);
                            let scale =
                                if bd.color[0] > 1.0 || bd.color[1] > 1.0 || bd.color[2] > 1.0 {
                                    1.0 / 255.0
                                } else {
                                    1.0
                                };
                            Some([
                                (bd.color[0] as f32 * scale).clamp(0.0, 1.0),
                                (bd.color[1] as f32 * scale).clamp(0.0, 1.0),
                                (bd.color[2] as f32 * scale).clamp(0.0, 1.0),
                                opacity,
                            ])
                        }
                    }
                    None => layer
                        .preserved
                        .get("backgroundColor")
                        .and_then(parse_json_rgba),
                };
                let target = self.render_scene_3d(
                    objects,
                    *shadow_mode,
                    shadows_enabled,
                    scene_bg,
                    env,
                    width,
                    height,
                    shared_camera,
                    scene_override,
                )?;
                Ok(Some(target))
            }
            LayerKind::Adjustment => {
                let dst = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                self.compositor.blit(&self.ctx, &backdrop.view, &dst);
                Ok(Some(dst))
            }
            LayerKind::Generator => {
                let dst = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                let fill_color = eval_generator_layer_color(layer, env);
                self.compositor.clear_target(&self.ctx, &dst, fill_color);
                Ok(Some(dst))
            }
            LayerKind::Image { image } => {
                // P6 P0 + Animated GIF support (`gif-support`): preserve natural image aspect
                // ratio (contain/fit cleanly within scaled `layer.resolution`) so square/16:9
                // images never stretch anisotropically on vertical (9:16) or odd-aspect outputs.
                let gif_enabled = env.plugins.is_enabled("gif-support");
                let tex_opt = image.as_deref().and_then(|asset_id| {
                    if gif_enabled
                        && let Some(gif_tex) = self.ensure_animated_image_frame_texture(
                            env.project,
                            asset_id,
                            env.time.max(0.0),
                            true,
                        )
                    {
                        return Some(gif_tex);
                    }
                    self.ensure_image_asset_texture(env.project, asset_id, true)
                });
                if let Some(tex) = tex_opt {
                    let natural_w = if layer.resolution[0] > 0 {
                        layer.resolution[0]
                    } else {
                        tex.width
                    };
                    let natural_h = if layer.resolution[1] > 0 {
                        layer.resolution[1]
                    } else {
                        tex.height
                    };
                    let box_w = (natural_w as f32) * scale_x;
                    let box_h = (natural_h as f32) * scale_y;
                    let tex_w = tex.width.max(1) as f32;
                    let tex_h = tex.height.max(1) as f32;
                    let fit = (box_w / tex_w).min(box_h / tex_h);
                    let max_dim = self.ctx.device.limits().max_texture_dimension_2d as f32;
                    let target_w = (tex_w * fit).round().max(1.0).min(max_dim) as u32;
                    let target_h = (tex_h * fit).round().max(1.0).min(max_dim) as u32;
                    let dst = self.targets.acquire(
                        &self.ctx,
                        target_w,
                        target_h,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    self.compositor.blit(&self.ctx, &tex.view, &dst);
                    Ok(Some(dst))
                } else {
                    let dst = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    self.compositor
                        .clear_target(&self.ctx, &dst, wgpu::Color::TRANSPARENT);
                    Ok(Some(dst))
                }
            }
            LayerKind::Video { media } => {
                // P6 P0 + P7 P0: Honor `layer.resolution`, preserve natural aspect ratio,
                // AND sample video at `env.time`!
                let sample_time = env.time.max(0.0);
                let gif_enabled = env.plugins.is_enabled("gif-support");
                let video_hint = if layer.resolution[0] > 0 && layer.resolution[1] > 0 {
                    let hint_w = ((layer.resolution[0] as f32) * scale_x).round().max(2.0) as u32;
                    let hint_h = ((layer.resolution[1] as f32) * scale_y).round().max(2.0) as u32;
                    Some((hint_w, hint_h))
                } else {
                    Some((width.max(2), height.max(2)))
                };
                let (tex_opt, native_video_dims) = match media.as_deref() {
                    Some(asset_id) => {
                        if gif_enabled
                            && let Some(gif_tex) = self.ensure_animated_image_frame_texture(
                                env.project,
                                asset_id,
                                sample_time,
                                true,
                            )
                        {
                            (Some(gif_tex), None)
                        } else if let Some(vid_tex) = self.ensure_video_frame_texture(
                            env.project,
                            asset_id,
                            sample_time,
                            true,
                            video_hint,
                        ) {
                            let native = env.project.assets.get(asset_id).and_then(|rec| {
                                let h = hash_asset_record(rec);
                                self.video_pool
                                    .probe_asset(
                                        h,
                                        rec.url.as_deref(),
                                        &rec.filename,
                                        rec.bytes.as_deref(),
                                    )
                                    .map(|m| (m.width, m.height))
                            });
                            (Some(vid_tex), native)
                        } else {
                            (
                                self.ensure_image_asset_texture(env.project, asset_id, true),
                                None,
                            )
                        }
                    }
                    None => (None, None),
                };
                if let Some(tex) = tex_opt {
                    let natural_w = if layer.resolution[0] > 0 {
                        layer.resolution[0]
                    } else if let Some((nw, _)) = native_video_dims {
                        nw
                    } else {
                        tex.width
                    };
                    let natural_h = if layer.resolution[1] > 0 {
                        layer.resolution[1]
                    } else if let Some((_, nh)) = native_video_dims {
                        nh
                    } else {
                        tex.height
                    };
                    let box_w = (natural_w as f32) * scale_x;
                    let box_h = (natural_h as f32) * scale_y;
                    let tex_w = tex.width.max(1) as f32;
                    let tex_h = tex.height.max(1) as f32;
                    let fit = (box_w / tex_w).min(box_h / tex_h);
                    let max_dim = self.ctx.device.limits().max_texture_dimension_2d as f32;
                    let target_w = (tex_w * fit).round().max(1.0).min(max_dim) as u32;
                    let target_h = (tex_h * fit).round().max(1.0).min(max_dim) as u32;
                    let dst = self.targets.acquire(
                        &self.ctx,
                        target_w,
                        target_h,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    self.compositor.blit(&self.ctx, &tex.view, &dst);
                    Ok(Some(dst))
                } else {
                    let dst = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    self.compositor
                        .clear_target(&self.ctx, &dst, wgpu::Color::TRANSPARENT);
                    Ok(Some(dst))
                }
            }
            LayerKind::Composite { layers } => {
                if comp_depth >= MAX_COMPOSITION_DEPTH {
                    warn!(
                        depth = comp_depth,
                        "skipping Composite layer exceeding max composition depth"
                    );
                    return Ok(None);
                }
                let mut nested = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                self.compositor
                    .clear_target(&self.ctx, &nested, wgpu::Color::TRANSPARENT);
                // Spec 03 §2.5: Composite child layers are stored bottom-to-top (0 -> M - 1).
                for child in layers {
                    nested = self.render_and_composite_layer(
                        nested,
                        child,
                        None,
                        env,
                        width,
                        height,
                        visited_comps,
                        visited_tracks,
                        comp_depth + 1,
                        None,
                        false,
                        true,
                        shared_camera,
                        0,
                        scene_override,
                        None,
                    )?;
                }
                Ok(Some(nested))
            }
            LayerKind::PrecompRef { composition_id } => {
                if !env.plugins.is_enabled("precomp-plus") {
                    return Ok(None);
                }
                if comp_depth >= MAX_COMPOSITION_DEPTH
                    || visited_comps.len() >= MAX_COMPOSITION_DEPTH
                    || visited_comps.contains(composition_id)
                {
                    warn!(
                        comp_id = %composition_id,
                        depth = comp_depth,
                        "skipping recursive PrecompRef composition"
                    );
                    return Ok(None);
                }
                let Some(comp_seq) = env.project.compositions.get(composition_id) else {
                    return Ok(None);
                };
                visited_comps.push(*composition_id);
                // P6 P1 + P7 P0: Apply Precomp+ `offset` (in frames) and honor clip `time_curve`
                // without wrongly re-scaling linear frame indices when parent/child fps match.
                let offset = env
                    .sequence
                    .precomp_offsets
                    .get(&layer.id)
                    .copied()
                    .or_else(|| {
                        layer.preserved.get("offset").and_then(|v| {
                            v.as_f64()
                                .or_else(|| v.get("value").and_then(serde_json::Value::as_f64))
                        })
                    })
                    .unwrap_or(0.0);
                let comp_fps = comp_seq
                    .exact_fps
                    .filter(|f| f.is_finite() && *f > 0.0)
                    .unwrap_or_else(|| f64::from(comp_seq.fps.max(1)));
                let comp_frame = if (env.time * env.fps - env.clock_frame()).abs() < 1e-6
                    && (comp_fps - env.fps).abs() < 1e-6
                {
                    env.clock_frame() + offset
                } else {
                    env.time * comp_fps + offset
                };
                let result = self.render_sequence(
                    env.project,
                    comp_seq,
                    env.plugins,
                    comp_frame,
                    width,
                    height,
                    visited_comps,
                    visited_tracks,
                    comp_depth + 1,
                    None,
                    true,
                );
                visited_comps.pop();
                result.map(Some)
            }
            LayerKind::PresetShape2D { preset, shapes } => {
                let target =
                    self.render_preset_shape_2d(layer.id, *preset, shapes, env, width, height)?;
                Ok(Some(target))
            }
            LayerKind::Shape2D { shapes } => {
                let target = self.render_shape_2d(layer.id, shapes, env, width, height)?;
                Ok(Some(target))
            }
            LayerKind::Text2D {
                text,
                font,
                size,
                shapes,
            } => {
                let text_plus_2d = env
                    .plugins
                    .is_enabled("text-plus")
                    .then(|| layer.preserved.get("zoidiumTextPlus2D"))
                    .flatten();
                let text_align = parse_text2d_align(&layer.preserved);
                let target = self.render_text_2d(
                    layer.id,
                    text,
                    font.as_deref(),
                    *size,
                    shapes,
                    text_align,
                    text_plus_2d,
                    env,
                    width,
                    height,
                )?;
                Ok(Some(target))
            }
            LayerKind::Plugin {
                plugin_type,
                payload,
            } => {
                if plugin_type == "zoidium:shape-plus/shape-layer" {
                    let target =
                        self.render_shape_plus_2d(layer.id, payload, env, width, height)?;
                    Ok(Some(target))
                } else {
                    Ok(None)
                }
            }
            LayerKind::CameraLayer { .. } => Ok(None),
        }
    }
}

use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_time_displacement_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        source_image_asset: &Option<String>,
        aux_tex: &Option<Arc<RenderTarget>>,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let max_disp = f64::from(if reg_params.values.contains_key("maxTime") {
            reg_params.float_or("maxTime", 1.0)
        } else {
            reg_params.float_or("maxDisplacement", 1.0)
        });
        let num_slices = if reg_params.values.contains_key("resolution") {
            reg_params.int_or("resolution", 16)
        } else {
            reg_params.int_or("timeResolution", 30)
        }
        .clamp(2, 64) as u32;
        if !max_disp.is_finite() || max_disp.abs() < 1e-6 {
            return Ok(source);
        }
        let track_ref = match reg_params
            .values
            .get("source")
            .or_else(|| reg_params.values.get("layer"))
            .or_else(|| reg_params.values.get("timeDisplacementLayer"))
        {
            Some(RegParamValue::String(s)) => s.clone(),
            _ => String::new(),
        };
        let stage = match reg_params.values.get("stage") {
            Some(RegParamValue::String(s)) => s.as_str(),
            _ => "effects-masks",
        };
        let mut owned_map_target: Option<RenderTarget> = None;
        let mut shared_map_tex: Option<Arc<RenderTarget>> = None;
        if track_ref.eq_ignore_ascii_case("image")
            || (track_ref.is_empty() && source_image_asset.is_some())
        {
            shared_map_tex = source_image_asset
                .as_deref()
                .and_then(|id| self.ensure_image_asset_texture(env.project, id, false))
                .or_else(|| aux_tex.clone());
        } else if !track_ref.is_empty() {
            owned_map_target = self.render_track_source(
                &track_ref,
                stage,
                env,
                width,
                height,
                tctx.visited_comps,
                tctx.visited_tracks,
                tctx.comp_depth,
            )?;
        } else {
            shared_map_tex = aux_tex.clone();
        }

        let mut acc_in =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.compositor.blit(&self.ctx, &source.view, &acc_in);
        let mut acc_out =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;

        let fps = env.fps.max(1.0);
        for slice_idx in 0..num_slices {
            let t = f64::from(slice_idx) / f64::from((num_slices - 1).max(1));
            let frame_off = (t - 0.5) * 2.0 * max_disp * fps;
            let sampled_opt = if frame_off.abs() < 1e-4 {
                None
            } else {
                match self.render_temporal_layer_sample(tctx, env, frame_off, width, height) {
                    Ok(opt) => opt,
                    Err(err) => {
                        if let Some(mt) = owned_map_target {
                            self.targets.release(mt);
                        }
                        self.targets.release(acc_in);
                        self.targets.release(acc_out);
                        self.targets.release(source);
                        return Err(err);
                    }
                }
            };
            let slice_view = sampled_opt.as_ref().map_or(&source.view, |t| &t.view);
            let map_view = owned_map_target
                .as_ref()
                .map(|t| &t.view)
                .or_else(|| shared_map_tex.as_deref().map(|t| &t.view));
            let mut encoder = self.ctx.encoder();
            let res = self.effects.run_time_displacement_slice(
                &self.ctx.device,
                &mut encoder,
                &acc_in.view,
                slice_view,
                map_view,
                &acc_out.view,
                reg_params,
                slice_idx,
                num_slices,
            );
            if let Err(err) = res {
                if let Some(st) = sampled_opt {
                    self.targets.release(st);
                }
                if let Some(mt) = owned_map_target {
                    self.targets.release(mt);
                }
                self.targets.release(acc_in);
                self.targets.release(acc_out);
                self.targets.release(source);
                return Err(RenderError::Effect(err.to_string()));
            }
            drop(encoder);
            if let Some(st) = sampled_opt {
                self.targets.release(st);
            }
            std::mem::swap(&mut acc_in, &mut acc_out);
        }
        if let Some(mt) = owned_map_target {
            self.targets.release(mt);
        }
        self.targets.release(acc_out);
        self.targets.release(source);
        Ok(acc_in)
    }

    pub(super) fn apply_cc_wide_time_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let fwd = reg_params.int_or("forwardSteps", 2).clamp(0, 45);
        let bwd = reg_params.int_or("backwardSteps", 2).clamp(0, 45);
        let _native_mb = reg_params.bool_or("nativeMotionBlur", false);
        let total = 1 + fwd + bwd;
        if total <= 1 {
            return Ok(source);
        }
        let res_f = [width as f32, height as f32];
        let inv_total = 1.0 / (total as f32);
        let mut acc_in =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba16Float)?;
        let mut acc_out =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba16Float)?;
        let final_dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        for (idx, step) in (-bwd..=fwd).enumerate() {
            let sampled_opt = if step == 0 {
                None
            } else {
                match self.render_temporal_layer_sample(tctx, env, f64::from(step), width, height) {
                    Ok(opt) => opt,
                    Err(err) => {
                        self.targets.release(acc_in);
                        self.targets.release(acc_out);
                        self.targets.release(final_dst);
                        self.targets.release(source);
                        return Err(err);
                    }
                }
            };
            let tap_view = sampled_opt.as_ref().map_or(&source.view, |t| &t.view);
            let is_first = idx == 0;
            let is_last = (idx as i32) + 1 == total;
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
                tap_view,
                out_view,
                res_f,
                1.0,
                inv_total,
                is_first,
                is_last,
                target_fmt,
            );
            if let Err(err) = res {
                if let Some(st) = sampled_opt {
                    self.targets.release(st);
                }
                self.targets.release(acc_in);
                self.targets.release(acc_out);
                self.targets.release(final_dst);
                self.targets.release(source);
                return Err(RenderError::Effect(err.to_string()));
            }
            drop(encoder);
            if let Some(st) = sampled_opt {
                self.targets.release(st);
            }
            if !is_last {
                std::mem::swap(&mut acc_in, &mut acc_out);
            }
        }
        self.targets.release(acc_in);
        self.targets.release(acc_out);
        self.targets.release(source);
        Ok(final_dst)
    }

    pub(super) fn apply_time_difference_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let offset_sec = f64::from(reg_params.float_or("offset", 0.04));
        let offset_frames = offset_sec * env.fps.max(1.0);
        let offset_target = if offset_frames.is_finite() && offset_frames.abs() > 1e-6 {
            self.render_temporal_layer_sample(tctx, env, offset_frames, width, height)?
        } else {
            None
        };
        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let mut encoder = self.ctx.encoder();
        let targets = EffectTargets {
            input: &source.view,
            output: &dst.view,
            aux: offset_target.as_ref().map(|t| &t.view),
            aux2: None,
        };
        let run_res = self.effects.run_effect(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            "timedifference",
            reg_params,
            &targets,
        );
        if let Some(ot) = offset_target {
            self.targets.release(ot);
        }
        match run_res {
            Ok(true) => {
                drop(encoder);
                self.targets.release(source);
                Ok(dst)
            }
            Ok(false) => {
                self.targets.release(dst);
                Ok(source)
            }
            Err(err) => {
                self.targets.release(dst);
                self.targets.release(source);
                Err(RenderError::Effect(err.to_string()))
            }
        }
    }
}

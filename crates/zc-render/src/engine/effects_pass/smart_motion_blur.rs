use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_smart_motion_blur_effect(
        &mut self,
        source: RenderTarget,
        effect_id: &str,
        canonical_id: &str,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        if crate::effects::should_bypass(canonical_id, reg_params) {
            return Ok(source);
        }
        // Zoidium `smart-motion-blur/math.js:38`: 0=Automatic (Shutter on Scene3D, Flow otherwise),
        // 1=Optical Flow, 2=Shutter Samples.
        let recon_code = reg_params.int_or("reconstruction", 0);
        let is_lite =
            effect_id == "smart-motion-blur-lite" || reg_params.values.contains_key("trackFrame");
        let use_shutter_samples = !is_lite
            && (recon_code == 2
                || (recon_code == 0 && tctx.track_is_3d)
                || reg_params.string("reconstruction").is_some_and(|s| {
                    let low = s.to_ascii_lowercase();
                    low.contains("shutter") || low.contains("sample")
                }));
        if use_shutter_samples {
            let samples = reg_params.int_or("samples", 8).clamp(2, 32) as u32;
            let shutter_angle =
                f64::from(reg_params.float_or("shutterAngle", 180.0).clamp(0.0, 720.0));
            let shutter_phase = f64::from(
                reg_params
                    .float_or("shutterPhase", -90.0)
                    .clamp(-360.0, 360.0),
            );
            let span = (shutter_angle / 360.0).max(0.0);
            let start = shutter_phase / 360.0;
            if span > 1e-4 {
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
                    let frac = (f64::from(i) + 0.5) / f64::from(samples);
                    let frame_off = start + frac * span;
                    let sampled_opt = if frame_off.abs() < 1e-4 {
                        None
                    } else {
                        match self.render_temporal_layer_sample(tctx, env, frame_off, width, height)
                        {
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
                    let sample_view = sampled_opt.as_ref().map_or(&source.view, |t| &t.view);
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
                        sample_view,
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
                return Ok(final_dst);
            }
        }

        // Optical Flow mode: honor `trackFrame` (SMB Lite: 0=Previous, 1=Next) OR `analysis` (0=Both, 1=Prev, 2=Next).
        // Zoidium `smart-motion-blur-lite/effect.js:194-195`: Previous uses Next at original
        // frame 0 only; after a cut, `past = env.clock_frame() > 0` still reads `-step`.
        let step = f64::from(reg_params.float_or("analysisFrames", 1.0).clamp(1.0, 4.0));
        let past = env.clock_frame();
        let (want_prev, want_next) = if is_lite && reg_params.values.contains_key("trackFrame") {
            let tf = reg_params.int_or("trackFrame", 0);
            if tf == 1 || past <= 0.0 {
                (false, true)
            } else {
                (true, false)
            }
        } else {
            let analysis = reg_params.int_or("analysis", 0);
            (analysis != 2, analysis != 1)
        };
        let prev_target = if want_prev && past >= step {
            match self.render_temporal_layer_sample(tctx, env, -step, width, height) {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(source);
                    return Err(err);
                }
            }
        } else {
            None
        };
        let next_target = if want_next {
            match self.render_temporal_layer_sample(tctx, env, step, width, height) {
                Ok(t) => t,
                Err(err) => {
                    if let Some(prev) = prev_target {
                        self.targets.release(prev);
                    }
                    self.targets.release(source);
                    return Err(err);
                }
            }
        } else {
            None
        };
        let dst =
            match self
                .targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)
            {
                Ok(t) => t,
                Err(err) => {
                    if let Some(prev) = prev_target {
                        self.targets.release(prev);
                    }
                    if let Some(next) = next_target {
                        self.targets.release(next);
                    }
                    self.targets.release(source);
                    return Err(err);
                }
            };
        let mut encoder = self.ctx.encoder();
        let targets = EffectTargets {
            input: &source.view,
            output: &dst.view,
            aux: prev_target.as_ref().map(|t| &t.view),
            aux2: next_target.as_ref().map(|t| &t.view),
        };
        let run_res = self.effects.run_effect(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            effect_id,
            reg_params,
            &targets,
        );
        match run_res {
            Ok(true) => {
                drop(encoder);
                if let Some(prev) = prev_target {
                    self.targets.release(prev);
                }
                if let Some(next) = next_target {
                    self.targets.release(next);
                }
                self.targets.release(source);
                Ok(dst)
            }
            Ok(false) => {
                if let Some(prev) = prev_target {
                    self.targets.release(prev);
                }
                if let Some(next) = next_target {
                    self.targets.release(next);
                }
                self.targets.release(dst);
                Ok(source)
            }
            Err(err) => {
                if let Some(prev) = prev_target {
                    self.targets.release(prev);
                }
                if let Some(next) = next_target {
                    self.targets.release(next);
                }
                self.targets.release(dst);
                self.targets.release(source);
                Err(RenderError::Effect(err.to_string()))
            }
        }
    }
}

use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_vhs_effect(
        &mut self,
        source: RenderTarget,
        effect_id: &str,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let pers = reg_params.float_or("persistence", 0.35).clamp(0.0, 1.0);
        let max_taps = ((2.0 + (pers * 8.0).round()) as u32)
            .clamp(1, 10)
            .min(env.clock_frame().floor() as u32);
        let mut trail_opt = self.render_temporal_layer_sample(tctx, env, -1.0, width, height)?;
        if max_taps > 1
            && let Some(mut trail_acc) = trail_opt.take()
        {
            let mut acc_w = 1.0_f32;
            let mut tap_w = 0.6_f32;
            for k in 2..=max_taps {
                let Some(older) =
                    self.render_temporal_layer_sample(tctx, env, -f64::from(k), width, height)?
                else {
                    break;
                };
                let mix_frac = tap_w / (acc_w + tap_w);
                let blended = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                let mut enc = self.ctx.encoder();
                let mix_res = self.effects.run_frame_mix(
                    &self.ctx.device,
                    &mut enc,
                    &trail_acc.view,
                    &older.view,
                    &blended.view,
                    [width as f32, height as f32],
                    mix_frac,
                    0,
                );
                self.targets.release(older);
                match mix_res {
                    Ok(()) => {
                        drop(enc);
                        self.targets.release(trail_acc);
                        trail_acc = blended;
                        acc_w += tap_w;
                        tap_w *= 0.6;
                    }
                    Err(_) => {
                        self.targets.release(blended);
                        break;
                    }
                }
            }
            trail_opt = Some(trail_acc);
        }
        let prev_target = trail_opt;
        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let mut encoder = self.ctx.encoder();
        let targets = EffectTargets {
            input: &source.view,
            output: &dst.view,
            aux: prev_target.as_ref().map(|t| &t.view),
            aux2: None,
        };
        let run_res = self.effects.run_effect(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            effect_id,
            reg_params,
            &targets,
        );
        if let Some(pt) = prev_target {
            self.targets.release(pt);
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

    pub(super) fn apply_datamosh_effect(
        &mut self,
        source: RenderTarget,
        effect_id: &str,
        reg_params: &RegEffectParams,
        aux_tex: &Option<Arc<RenderTarget>>,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let clock = env.clock_frame().floor().max(0.0);
        let (steps, stride) = datamosh_sample_plan(
            clock,
            f64::from(reg_params.float_or("interval", 30.0)),
            reg_params.int_or("samples", 4),
            reg_params.float_or("algorithm", 0.0),
            reg_params.float_or("amount", 1.0),
            reg_params.bool_or("enabled", true),
        );
        if steps == 0 {
            return Ok(source);
        }

        let mut sample_targets = Vec::new();
        let mut render_err = None;
        for step in 1..=steps {
            let raw_delta = -(stride as f64) * step as f64;
            let delta = (env.frame + raw_delta).max(env.history_min_frame()) - env.frame;
            if delta.abs() <= 1e-4 {
                continue;
            }
            match self.render_temporal_layer_sample(tctx, env, delta, width, height) {
                Ok(Some(target)) => sample_targets.push(target),
                Ok(None) => {}
                Err(err) => {
                    render_err = Some(err);
                    break;
                }
            }
        }
        if let Some(err) = render_err {
            for target in sample_targets {
                self.targets.release(target);
            }
            self.targets.release(source);
            return Err(err);
        }

        if !sample_targets.is_empty() {
            let dst =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            let mut encoder = self.ctx.encoder();
            let targets = EffectTargets {
                input: &source.view,
                output: &dst.view,
                aux: None,
                aux2: None,
            };
            let sample_views: Vec<&wgpu::TextureView> =
                sample_targets.iter().map(|target| &target.view).collect();
            let run_res = self.effects.run_datamosh_with_samples(
                &self.ctx.device,
                &mut encoder,
                reg_params,
                &targets,
                width,
                height,
                &sample_views,
            );
            for target in sample_targets {
                self.targets.release(target);
            }
            return match run_res {
                Ok(()) => {
                    drop(encoder);
                    self.targets.release(source);
                    Ok(dst)
                }
                Err(err) => {
                    self.targets.release(dst);
                    self.targets.release(source);
                    Err(RenderError::Effect(err.to_string()))
                }
            };
        }

        // Adjustment-layer fallback: use the explicitly supplied auxiliary input
        // as a one-step anchor when temporal sampling is unavailable.
        if let Some(aux) = aux_tex.as_deref() {
            let dst =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            let mut encoder = self.ctx.encoder();
            let targets = EffectTargets {
                input: &source.view,
                output: &dst.view,
                aux: Some(&aux.view),
                aux2: None,
            };
            let run_res = self.effects.run_effect(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                effect_id,
                reg_params,
                &targets,
            );
            return match run_res {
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
            };
        }
        Ok(source)
    }
}

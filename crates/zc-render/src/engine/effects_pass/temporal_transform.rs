use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_time_offset_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let raw_offset = f64::from(reg_params.float_or("offset", 0.0));
        let is_seconds = reg_params.int_or("units", 0) == 1
            || reg_params.string("units").is_some_and(|s| {
                s.eq_ignore_ascii_case("seconds") || s.eq_ignore_ascii_case("sec")
            });
        let offset_frames = if is_seconds {
            raw_offset * env.fps.max(1.0)
        } else {
            raw_offset
        };
        if offset_frames.abs() < 1e-6 || !offset_frames.is_finite() {
            return Ok(source);
        }
        match self.render_temporal_layer_sample(tctx, env, offset_frames, width, height) {
            Ok(Some(t)) => {
                self.targets.release(source);
                Ok(t)
            }
            Ok(None) => Ok(source),
            Err(err) => {
                self.targets.release(source);
                Err(err)
            }
        }
    }

    pub(super) fn apply_posterize_time_effect(
        &mut self,
        source: RenderTarget,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let target_fps = f64::from(if reg_params.values.contains_key("fps") {
            reg_params.float_or("fps", 12.0)
        } else {
            reg_params.float_or("frameRate", 8.0)
        });
        if !target_fps.is_finite() || target_fps <= 0.0 || target_fps >= env.fps {
            return Ok(source);
        }
        let step = env.fps / target_fps;
        let clock = env.clock_frame();
        let quantized = (clock / step).floor() * step;
        let delta = quantized - clock;
        if delta.abs() < 1e-6 {
            return Ok(source);
        }
        match self.render_temporal_layer_sample(tctx, env, delta, width, height) {
            Ok(Some(t)) => {
                self.targets.release(source);
                Ok(t)
            }
            Ok(None) => Ok(source),
            Err(err) => {
                self.targets.release(source);
                Err(err)
            }
        }
    }

    pub(super) fn apply_time_remap_effect(
        &mut self,
        source: RenderTarget,
        param_tracks: &BTreeMap<String, PropertyTrack>,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        let fps = env.fps.max(1.0);
        let mode = reg_params.int_or("mode", 0);
        let remap_is_float = matches!(
            reg_params.values.get("remap"),
            Some(RegParamValue::Float(_))
        );
        let has_direct_time = mode == 1
            || remap_is_float
            || (!reg_params.values.contains_key("mode")
                && (reg_params.values.contains_key("sourceTime")
                    || reg_params.values.contains_key("time")));
        // Zoidium `timeremap.js:218-285`: `remap: 0` ONLY disables Remap mode (`mode == 1`),
        // never Speed mode (`mode == 0`)!
        if has_direct_time
            && matches!(
                reg_params.values.get("remap"),
                Some(RegParamValue::Int(0) | RegParamValue::Bool(false))
            )
        {
            return Ok(source);
        }
        let norm_speed = |s: f64| -> f64 {
            // Support both Zoidium percentage speeds (`100` = 1x, `50` = 0.5x) and normalized `1.0`.
            if s.abs() > 10.0 { s / 100.0 } else { s }
        };
        // Both modes count from where the clip started before any split or trim.
        let head = env.cut[0];
        let target_frame = if has_direct_time {
            let src_time = if remap_is_float {
                f64::from(reg_params.float_or("remap", env.time as f32))
            } else if reg_params.values.contains_key("sourceTime") {
                f64::from(reg_params.float_or("sourceTime", env.time as f32))
            } else {
                f64::from(reg_params.float_or("time", env.time as f32))
            };
            src_time * fps - head
        } else if let Some(speed_track) = param_tracks.get("speed")
            && (speed_track.animated
                || speed_track.expression.is_some()
                || !speed_track.keyframes.is_empty())
        {
            // Trapezoidal integration of animated `speed(f)` from the old clip start.
            let span = env.clock_frame().max(0.0);
            let steps = (span.ceil() as usize).clamp(1, 2000);
            let df = span / (steps as f64);
            let mut acc = 0.0_f64;
            let eval_sp = |f: f64| -> f64 {
                let e = env_at_frame(env, f);
                norm_speed(eval_f64(speed_track, &e))
            };
            let mut prev_s = eval_sp(-head);
            for i in 1..=steps {
                let cur_s = eval_sp(df * (i as f64) - head);
                acc += 0.5 * (prev_s + cur_s) * df;
                prev_s = cur_s;
            }
            acc - head
        } else {
            let speed = norm_speed(f64::from(reg_params.float_or("speed", 1.0)));
            env.clock_frame() * speed - head
        };
        if !target_frame.is_finite() {
            return Ok(source);
        }
        let delta = target_frame - env.frame;
        if delta.abs() < 1e-6 {
            return Ok(source);
        }
        let blend_mode_i = if reg_params.values.contains_key("blend") {
            reg_params.int_or("blend", 0)
        } else if reg_params.bool_or("frameBlending", false) {
            1
        } else {
            0
        };
        if blend_mode_i > 0 && (target_frame.fract().abs() > 1e-4) {
            let f0 = target_frame.floor();
            let frac = (target_frame - f0).clamp(0.0, 1.0) as f32;
            let t0 = self.render_temporal_layer_sample(tctx, env, f0 - env.frame, width, height)?;
            let t1 =
                self.render_temporal_layer_sample(tctx, env, f0 + 1.0 - env.frame, width, height)?;
            match (t0, t1) {
                (Some(a), Some(b)) => {
                    let dst = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    let mix_mode = match blend_mode_i {
                        2 => 2u32, // optical-flow warp
                        _ => 0u32, // linear premul mix
                    };
                    let mut encoder = self.ctx.encoder();
                    let mix_res = self.effects.run_frame_mix(
                        &self.ctx.device,
                        &mut encoder,
                        &a.view,
                        &b.view,
                        &dst.view,
                        [width as f32, height as f32],
                        frac,
                        mix_mode,
                    );
                    self.targets.release(a);
                    self.targets.release(b);
                    return match mix_res {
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
                (opt_a, opt_b) => {
                    if let Some(a) = opt_a {
                        self.targets.release(a);
                    }
                    if let Some(b) = opt_b {
                        self.targets.release(b);
                    }
                    return Ok(source);
                }
            }
        }
        match self.render_temporal_layer_sample(tctx, env, delta, width, height) {
            Ok(Some(t)) => {
                self.targets.release(source);
                Ok(t)
            }
            Ok(None) => Ok(source),
            Err(err) => {
                self.targets.release(source);
                Err(err)
            }
        }
    }
}

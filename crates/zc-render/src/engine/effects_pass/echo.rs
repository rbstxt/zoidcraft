use super::*;

impl ProjectRenderEngine {
    pub(super) fn apply_echo_effect(
        &mut self,
        source: RenderTarget,
        effect_id: &str,
        reg_params: &RegEffectParams,
        env: &EvalEnv<'_>,
        tctx: &mut TemporalEffectContext<'_>,
    ) -> Result<RenderTarget, RenderError> {
        let width = source.width;
        let height = source.height;
        const MAX_ECHO_TAPS: u32 = 32;
        let is_legacy = effect_id == "echo-legacy"
            || reg_params.bool_or("legacyMode", false)
            || (reg_params.values.contains_key("strength")
                && !reg_params.values.contains_key("composite")
                && !reg_params.values.contains_key("operator"));
        let is_zoidium_schema =
            reg_params.values.contains_key("echoes") || reg_params.values.contains_key("delay");
        let raw_echoes = if is_zoidium_schema {
            reg_params.float_or("echoes", 4.0)
        } else {
            reg_params.float_or("numberOfEchoes", 4.0)
        };
        let num_echoes = if raw_echoes.is_finite() {
            (raw_echoes.round() as i32).clamp(0, MAX_ECHO_TAPS as i32) as u32
        } else {
            0
        };
        if num_echoes == 0 {
            return Ok(source);
        }
        let frame_step = if is_zoidium_schema {
            let d = f64::from(reg_params.float_or("delay", 3.0));
            if d.is_finite() { -d } else { -3.0 }
        } else {
            let raw_echo_time = reg_params.float_or("echoTime", -0.033);
            let echo_time_sec = if raw_echo_time.is_finite() {
                f64::from(raw_echo_time)
            } else {
                -0.033
            };
            echo_time_sec * env.fps.max(1.0)
        };
        let starting_intensity = if reg_params.values.contains_key("startingIntensity") {
            reg_params.float_or("startingIntensity", 1.0)
        } else if reg_params.values.contains_key("opacity") {
            reg_params.float_or("opacity", 0.75)
        } else {
            reg_params.float_or("weight", 1.0)
        };
        let decay = reg_params.float_or("decay", if is_zoidium_schema { 0.75 } else { 0.5 });

        let op_code = if is_legacy {
            -1
        } else if reg_params.values.contains_key("composite") {
            match reg_params.int_or("composite", 0) {
                0 => 4, // CompositeInFront / over
                1 => 5, // CompositeInBack / behind
                2 => 0, // Add
                3 => 3, // Screen
                4 => 1, // Maximum
                _ => 4,
            }
        } else {
            reg_params.int_or("operator", 0).clamp(0, 6)
        };

        // For `CompositeInFront` / `over` (`op_code == 4`): loop oldest -> newest (`num_echoes..=1`)
        // and composite `source` on top with `newestOnTop = true` so newest always sits on top!
        if !is_legacy && op_code == 4 {
            let mut accum =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            self.compositor
                .clear_target(&self.ctx, &accum, wgpu::Color::TRANSPARENT);
            for k in (1..=num_echoes).rev() {
                let frame_offset = f64::from(k) * frame_step;
                let tap_target =
                    match self.render_temporal_layer_sample(tctx, env, frame_offset, width, height)
                    {
                        Ok(Some(t)) => t,
                        Ok(None) => continue,
                        Err(err) => {
                            self.targets.release(accum);
                            self.targets.release(source);
                            return Err(err);
                        }
                    };
                let tap_weight = if starting_intensity.is_finite() && decay.is_finite() {
                    (starting_intensity * decay.powi((k - 1) as i32)).max(0.0)
                } else {
                    0.0
                };
                let mut tap_params = reg_params.clone();
                tap_params.set("startingIntensity", RegParamValue::Float(tap_weight));
                tap_params.set("weight", RegParamValue::Float(tap_weight));
                tap_params.set("operator", RegParamValue::Int(4));
                tap_params.set("newestOnTop", RegParamValue::Bool(false));
                let dst = match self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                ) {
                    Ok(t) => t,
                    Err(err) => {
                        self.targets.release(tap_target);
                        self.targets.release(accum);
                        self.targets.release(source);
                        return Err(err);
                    }
                };
                let mut encoder = self.ctx.encoder();
                let targets = EffectTargets {
                    input: &accum.view,
                    output: &dst.view,
                    aux: Some(&tap_target.view),
                    aux2: None,
                };
                let run_res = self.effects.run_effect(
                    &self.ctx.device,
                    &self.ctx.queue,
                    &mut encoder,
                    effect_id,
                    &tap_params,
                    &targets,
                );
                match run_res {
                    Ok(true) => {
                        drop(encoder);
                        self.targets.release(tap_target);
                        self.targets.release(accum);
                        accum = dst;
                    }
                    Ok(false) => {
                        self.targets.release(tap_target);
                        self.targets.release(dst);
                    }
                    Err(err) => {
                        self.targets.release(tap_target);
                        self.targets.release(dst);
                        self.targets.release(accum);
                        self.targets.release(source);
                        return Err(RenderError::Effect(err.to_string()));
                    }
                }
            }
            // Place newest current `source` on top of accumulated echoes (`newestOnTop = true`).
            let mut final_params = reg_params.clone();
            final_params.set("startingIntensity", RegParamValue::Float(1.0));
            final_params.set("weight", RegParamValue::Float(1.0));
            final_params.set("operator", RegParamValue::Int(4));
            final_params.set("newestOnTop", RegParamValue::Bool(true));
            let dst =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            let mut encoder = self.ctx.encoder();
            let targets = EffectTargets {
                input: &source.view,
                output: &dst.view,
                aux: Some(&accum.view),
                aux2: None,
            };
            let run_res = self.effects.run_effect(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                effect_id,
                &final_params,
                &targets,
            );
            self.targets.release(accum);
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

        // HDR `Rgba16Float` accumulation path for `echo-legacy`: eliminates 8-bit quantization
        // and intermediate `[0, 1]` clamp-darkening in smear mode while honoring `mode`,
        // `threshold`, and wet/dry `strength` against the original `source` frame.
        if is_legacy {
            let legacy_mode = reg_params.int_or("mode", 0).clamp(0, 3);
            let strength = reg_params.float_or("strength", 1.0).clamp(0.0, 1.0);
            let threshold = reg_params.float_or("threshold", 0.0).clamp(0.0, 1.0);
            let res_f = [width as f32, height as f32];

            let mut tap_weights = Vec::with_capacity(num_echoes as usize);
            let mut expected_wsum = 1.0_f32;
            for k in 1..=num_echoes {
                let w = if starting_intensity.is_finite() && decay.is_finite() {
                    (starting_intensity * decay.powi((k - 1) as i32)).max(0.0)
                } else {
                    0.0
                };
                tap_weights.push(w);
                expected_wsum += w;
            }

            // Fast exact HDR smear path when no luminance gate threshold is active.
            if legacy_mode == 0 && threshold <= 1e-3 {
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
                let wet_dst = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                // Seed accumulator with `source` at weight 1.0.
                {
                    let mut enc = self.ctx.encoder();
                    if let Err(err) = self.effects.run_shutter_accumulate(
                        &self.ctx.device,
                        &mut enc,
                        &acc_in.view,
                        &source.view,
                        &acc_out.view,
                        res_f,
                        1.0,
                        1.0,
                        true,
                        false,
                        wgpu::TextureFormat::Rgba16Float,
                    ) {
                        self.targets.release(acc_in);
                        self.targets.release(acc_out);
                        self.targets.release(wet_dst);
                        self.targets.release(source);
                        return Err(RenderError::Effect(err.to_string()));
                    }
                    drop(enc);
                    std::mem::swap(&mut acc_in, &mut acc_out);
                }

                let mut actual_wsum = 1.0_f32;
                for (idx, &tap_weight) in tap_weights.iter().enumerate() {
                    let k = (idx as u32) + 1;
                    let is_last = k == num_echoes;
                    let frame_offset = f64::from(k) * frame_step;
                    let tap_opt = match self.render_temporal_layer_sample(
                        tctx,
                        env,
                        frame_offset,
                        width,
                        height,
                    ) {
                        Ok(opt) => opt,
                        Err(err) => {
                            self.targets.release(acc_in);
                            self.targets.release(acc_out);
                            self.targets.release(wet_dst);
                            self.targets.release(source);
                            return Err(err);
                        }
                    };
                    let eff_w = if tap_opt.is_some() { tap_weight } else { 0.0 };
                    actual_wsum += eff_w;
                    let tap_view = tap_opt.as_ref().map_or(&source.view, |t| &t.view);
                    let target_fmt = if is_last {
                        wgpu::TextureFormat::Rgba8Unorm
                    } else {
                        wgpu::TextureFormat::Rgba16Float
                    };
                    let out_view = if is_last {
                        &wet_dst.view
                    } else {
                        &acc_out.view
                    };
                    let mut enc = self.ctx.encoder();
                    let res = self.effects.run_shutter_accumulate(
                        &self.ctx.device,
                        &mut enc,
                        &acc_in.view,
                        tap_view,
                        out_view,
                        res_f,
                        eff_w,
                        1.0 / actual_wsum.max(1e-4),
                        false,
                        is_last,
                        target_fmt,
                    );
                    if let Some(tt) = tap_opt {
                        self.targets.release(tt);
                    }
                    if let Err(err) = res {
                        self.targets.release(acc_in);
                        self.targets.release(acc_out);
                        self.targets.release(wet_dst);
                        self.targets.release(source);
                        return Err(RenderError::Effect(err.to_string()));
                    }
                    drop(enc);
                    if !is_last {
                        std::mem::swap(&mut acc_in, &mut acc_out);
                    }
                }
                self.targets.release(acc_in);
                self.targets.release(acc_out);

                if strength < 0.999 {
                    let mixed = self.targets.acquire(
                        &self.ctx,
                        width,
                        height,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )?;
                    let mut enc = self.ctx.encoder();
                    let mix_res = self.effects.run_frame_mix(
                        &self.ctx.device,
                        &mut enc,
                        &source.view,
                        &wet_dst.view,
                        &mixed.view,
                        res_f,
                        strength,
                        0,
                    );
                    self.targets.release(wet_dst);
                    self.targets.release(source);
                    return match mix_res {
                        Ok(()) => {
                            drop(enc);
                            Ok(mixed)
                        }
                        Err(err) => {
                            self.targets.release(mixed);
                            Err(RenderError::Effect(err.to_string()))
                        }
                    };
                }
                self.targets.release(source);
                return Ok(wet_dst);
            }

            // General HDR `Rgba16Float` path for `echo-legacy` (modes 1/2/3 or threshold-gated smear):
            // for mode 0 smear, pre-normalize `source` and each tap by `1 / expected_wsum` so
            // intermediate sums remain strictly inside `[0, 1]` without clamp-darkening.
            let inv_norm = if legacy_mode == 0 {
                1.0 / expected_wsum.max(1e-4)
            } else {
                1.0
            };
            let hdr_canonical = match self.effects.ensure_pipeline_for_format(
                &self.ctx.device,
                "echo",
                false,
                wgpu::TextureFormat::Rgba16Float,
            ) {
                Ok(c) => c,
                Err(e) => {
                    self.targets.release(source);
                    return Err(RenderError::Effect(e.to_string()));
                }
            };
            let ldr_canonical = match self.effects.ensure_pipeline_for_format(
                &self.ctx.device,
                "echo",
                false,
                wgpu::TextureFormat::Rgba8Unorm,
            ) {
                Ok(c) => c,
                Err(e) => {
                    self.targets.release(source);
                    return Err(RenderError::Effect(e.to_string()));
                }
            };

            let mut acc_in =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba16Float)?;
            let mut acc_out =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba16Float)?;
            let wet_dst =
                self.targets
                    .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
            {
                let mut enc = self.ctx.encoder();
                if let Err(err) = self.effects.run_shutter_accumulate(
                    &self.ctx.device,
                    &mut enc,
                    &acc_in.view,
                    &source.view,
                    &acc_out.view,
                    res_f,
                    inv_norm,
                    1.0,
                    true,
                    false,
                    wgpu::TextureFormat::Rgba16Float,
                ) {
                    self.targets.release(acc_in);
                    self.targets.release(acc_out);
                    self.targets.release(wet_dst);
                    self.targets.release(source);
                    return Err(RenderError::Effect(err.to_string()));
                }
                drop(enc);
                std::mem::swap(&mut acc_in, &mut acc_out);
            }

            for (idx, &tap_weight) in tap_weights.iter().enumerate() {
                let k = (idx as u32) + 1;
                let is_last = k == num_echoes;
                let frame_offset = f64::from(k) * frame_step;
                let tap_opt =
                    match self.render_temporal_layer_sample(tctx, env, frame_offset, width, height)
                    {
                        Ok(opt) => opt,
                        Err(err) => {
                            self.targets.release(acc_in);
                            self.targets.release(acc_out);
                            self.targets.release(wet_dst);
                            self.targets.release(source);
                            return Err(err);
                        }
                    };
                let eff_w = if tap_opt.is_some() {
                    tap_weight * inv_norm
                } else {
                    0.0
                };
                let mut tap_params = reg_params.clone();
                tap_params.set("legacyMode", RegParamValue::Bool(true));
                tap_params.set("mode", RegParamValue::Int(legacy_mode));
                tap_params.set("startingIntensity", RegParamValue::Float(eff_w));
                tap_params.set("weight", RegParamValue::Float(eff_w));
                tap_params.set("strength", RegParamValue::Float(1.0));
                tap_params.set("threshold", RegParamValue::Float(threshold));
                tap_params.set("wsum", RegParamValue::Float(1.0));
                tap_params.set("finalize", RegParamValue::Bool(false));

                let target_fmt = if is_last {
                    wgpu::TextureFormat::Rgba8Unorm
                } else {
                    wgpu::TextureFormat::Rgba16Float
                };
                let canonical = if is_last {
                    ldr_canonical
                } else {
                    hdr_canonical
                };
                let out_view = if is_last {
                    &wet_dst.view
                } else {
                    &acc_out.view
                };
                let tap_view = tap_opt.as_ref().map_or(&source.view, |t| &t.view);
                let uniforms =
                    crate::effects::pack_effect_uniforms("echo-legacy", &tap_params, true, false);
                let mut enc = self.ctx.encoder();
                self.effects.encode_pass(
                    &self.ctx.device,
                    &mut enc,
                    (canonical, false, target_fmt),
                    &uniforms,
                    &acc_in.view,
                    out_view,
                    Some(tap_view),
                    None,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
                drop(enc);
                if let Some(tt) = tap_opt {
                    self.targets.release(tt);
                }
                if !is_last {
                    std::mem::swap(&mut acc_in, &mut acc_out);
                }
            }
            self.targets.release(acc_in);
            self.targets.release(acc_out);

            if strength < 0.999 {
                let mixed = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                let mut enc = self.ctx.encoder();
                let mix_res = self.effects.run_frame_mix(
                    &self.ctx.device,
                    &mut enc,
                    &source.view,
                    &wet_dst.view,
                    &mixed.view,
                    res_f,
                    strength,
                    0,
                );
                self.targets.release(wet_dst);
                self.targets.release(source);
                return match mix_res {
                    Ok(()) => {
                        drop(enc);
                        Ok(mixed)
                    }
                    Err(err) => {
                        self.targets.release(mixed);
                        Err(RenderError::Effect(err.to_string()))
                    }
                };
            }
            self.targets.release(source);
            return Ok(wet_dst);
        }

        let mut accum = source;
        for k in 1..=num_echoes {
            let frame_offset = f64::from(k) * frame_step;
            let tap_target =
                match self.render_temporal_layer_sample(tctx, env, frame_offset, width, height) {
                    Ok(Some(t)) => t,
                    Ok(None) => continue,
                    Err(err) => {
                        self.targets.release(accum);
                        return Err(err);
                    }
                };
            let tap_weight = if starting_intensity.is_finite() && decay.is_finite() {
                (starting_intensity * decay.powi((k - 1) as i32)).max(0.0)
            } else {
                0.0
            };
            let mut tap_params = reg_params.clone();
            tap_params.set("startingIntensity", RegParamValue::Float(tap_weight));
            tap_params.set("weight", RegParamValue::Float(tap_weight));
            if !tap_params.values.contains_key("operator") {
                tap_params.set("operator", RegParamValue::Int(op_code));
            }
            let dst = match self.targets.acquire(
                &self.ctx,
                width,
                height,
                wgpu::TextureFormat::Rgba8Unorm,
            ) {
                Ok(t) => t,
                Err(err) => {
                    self.targets.release(tap_target);
                    self.targets.release(accum);
                    return Err(err);
                }
            };
            let mut encoder = self.ctx.encoder();
            let targets = EffectTargets {
                input: &accum.view,
                output: &dst.view,
                aux: Some(&tap_target.view),
                aux2: None,
            };
            let run_res = self.effects.run_effect(
                &self.ctx.device,
                &self.ctx.queue,
                &mut encoder,
                effect_id,
                &tap_params,
                &targets,
            );
            match run_res {
                Ok(true) => {
                    drop(encoder);
                    self.targets.release(tap_target);
                    self.targets.release(accum);
                    accum = dst;
                }
                Ok(false) => {
                    self.targets.release(tap_target);
                    self.targets.release(dst);
                }
                Err(err) => {
                    self.targets.release(tap_target);
                    self.targets.release(dst);
                    self.targets.release(accum);
                    return Err(RenderError::Effect(err.to_string()));
                }
            }
        }
        Ok(accum)
    }
}

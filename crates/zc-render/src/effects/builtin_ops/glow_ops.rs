use super::*;

impl EffectRegistry {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_glow_pyramid(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        effect_id: &str,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
        anamorphic: bool,
    ) -> Result<(), EffectError> {
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let canonical = self.ensure_pipeline(device, effect_id, false)?;
        let _ = self.ensure_pipeline_for_format(device, effect_id, false, hdr_fmt)?;
        let _ = self.ensure_pipeline_for_format(device, effect_id, true, hdr_fmt)?;

        let amount = params.float_or("amount", 1.0).max(0.0);
        let inner = params.vec3_or(
            "inner",
            if anamorphic {
                [1.0, 0.0, 0.0]
            } else {
                [1.0, 1.0, 1.0]
            },
        );
        let outer = params.vec3_or(
            "outer",
            if anamorphic {
                [1.0, 0.0, 0.0]
            } else {
                [1.0, 1.0, 1.0]
            },
        );
        let strength = params.float_or("strength", 0.75).max(0.0);
        let radius = params.float_or("radius", 0.8).clamp(0.0, 1.0);
        let threshold = params.float_or("threshold", 0.4);
        let soften = params.float_or("soften", 0.01);
        let blend_threshold = params.float_or("blendThreshold", 0.4);
        let blend_soften = params.float_or("blendSoften", 0.5);

        let mw0 = ((width as f32) * 0.5).round().max(1.0) as u32;
        let mh0 = if anamorphic {
            height
        } else {
            ((height as f32) * 0.5).round().max(1.0) as u32
        };

        // Pass 0: High-pass extraction into mip-0 HDR seed texture.
        let bright_tex =
            self.create_temp_target_with_format(device, mw0, mh0, hdr_fmt, "zc-glow-bright");
        let mut u_hp = EffectUniforms::from_params(params);
        u_hp.pass = 0;
        u_hp.p0 = [threshold, soften, 0.0, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, hdr_fmt),
            &u_hp,
            targets.input,
            &bright_tex.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // HDR Rgba16Float accumulator prevents 8-bit highlight clipping before `amount` & highlight protection.
        let accum_tex =
            self.create_temp_target_with_format(device, mw0, mh0, hdr_fmt, "zc-glow-accum");

        let kernels = [3.0_f32, 5.0, 7.0, 9.0, 11.0];
        let base_factors = [1.0_f32, 0.8, 0.6, 0.4, 0.2];
        let mut prev_tex: Option<ScratchTarget> = None;
        let mut scratch_used: Vec<ScratchTarget> = Vec::with_capacity(10);

        for (m, (&k_m, &f_m)) in kernels.iter().zip(base_factors.iter()).enumerate() {
            let div = 2.0_f32.powi((m + 1) as i32);
            let mw = ((width as f32) / div).round().max(1.0) as u32;
            let mh = if anamorphic {
                height
            } else {
                ((height as f32) / div).round().max(1.0) as u32
            };

            let mip_h =
                self.create_temp_target_with_format(device, mw, mh, hdr_fmt, "zc-glow-mip-h");
            let mip_v =
                self.create_temp_target_with_format(device, mw, mh, hdr_fmt, "zc-glow-mip-v");

            let src_view = prev_tex.as_ref().map_or(&bright_tex.view, |t| &t.view);

            // Horizontal Gaussian pass on mip m
            let mut u_bh = EffectUniforms::from_params(params);
            u_bh.resolution = [mw as f32, mh as f32];
            u_bh.pass = 1;
            u_bh.p0 = [1.0 / (mw as f32), 0.0, k_m, 0.0];
            self.encode_pass(
                device,
                encoder,
                (canonical, false, hdr_fmt),
                &u_bh,
                src_view,
                &mip_h.view,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );

            // Vertical Gaussian pass on mip m (matches CM3 ALFPass & UnrealBloomPass: both run H + V)
            let mut u_bv = EffectUniforms::from_params(params);
            u_bv.resolution = [mw as f32, mh as f32];
            u_bv.pass = 1;
            u_bv.p0 = [0.0, 1.0 / (mh as f32), k_m, 0.0];
            self.encode_pass(
                device,
                encoder,
                (canonical, false, hdr_fmt),
                &u_bv,
                &mip_h.view,
                &mip_v.view,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );

            // Weighted tinted additive HDR accumulation into `accum_tex`
            let w_m = (f_m + ((1.2 - f_m) - f_m) * radius).max(0.0);
            let tint = if m < 3 { inner } else { outer };
            let mut u_acc = EffectUniforms::from_params(params);
            u_acc.pass = 2;
            u_acc.p0 = [strength * w_m, 0.0, 0.0, 0.0];
            u_acc.c0 = [tint[0], tint[1], tint[2], 1.0];
            let load_op = if m == 0 {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            self.encode_pass(
                device,
                encoder,
                (canonical, true, hdr_fmt),
                &u_acc,
                &mip_v.view,
                &accum_tex.view,
                None,
                None,
                load_op,
            );

            scratch_used.push(mip_h);
            if let Some(old_prev) = prev_tex.replace(mip_v) {
                scratch_used.push(old_prev);
            }
        }
        if let Some(last_prev) = prev_tex {
            scratch_used.push(last_prev);
        }

        // Final composite onto unmodified input -> output
        // For CM3 `bloom`, pass `bright_tex.view` in `aux2` (`flags = 1`) so `blendThreshold`/`blendSoften`
        // gate on `brightTexture` luma exactly matching CM3 `bloom.js`.
        let mut u_fin = EffectUniforms::from_params(params);
        u_fin.pass = 3;
        u_fin.flags = u32::from(!anamorphic);
        u_fin.p0 = [amount, blend_threshold, blend_soften, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_fin,
            targets.input,
            targets.output,
            Some(&accum_tex.view),
            if anamorphic {
                None
            } else {
                Some(&bright_tex.view)
            },
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.release_temp_target(bright_tex);
        self.release_temp_target(accum_tex);
        self.release_temp_targets(scratch_used);
        Ok(())
    }

    pub(crate) fn run_pixel_sort(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "pixelsort", false)?;
        let map_tex = self.create_temp_target(device, width, height, "zc-pixelsort-map");

        let mut u_sort = pack_effect_uniforms("pixelsort", params, false, false);
        u_sort.pass = 0;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_sort,
            targets.input,
            &map_tex.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        let mut u_draw = u_sort;
        u_draw.pass = 1;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_draw,
            targets.input,
            targets.output,
            Some(&map_tex.view),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.release_temp_target(map_tex);
        Ok(())
    }

    pub(crate) fn run_drop_shadow(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "dropshadow", false)?;
        let temp_a = self.create_temp_target(device, width, height, "zc-dropshadow-a");
        let temp_b = self.create_temp_target(device, width, height, "zc-dropshadow-b");

        let col = if params.values.contains_key("color") {
            params.vec3_or("color", [0.0, 0.0, 0.0])
        } else {
            params.vec3_or("shadowColor", [0.0, 0.0, 0.0])
        };
        let use_polar = params.values.contains_key("angle")
            || params.values.contains_key("distance")
            || !params.values.contains_key("offset");
        let offset = if use_polar {
            let angle_rad = params.float_or("angle", 135.0).to_radians();
            let dist = params.float_or("distance", 10.0);
            [angle_rad.cos() * dist, -angle_rad.sin() * dist]
        } else {
            params.vec2_or("offset", [8.0, -8.0])
        };
        let opacity = if params.values.contains_key("opacity") {
            params.float_or("opacity", 0.5)
        } else {
            params.float_or("shadowOpacity", 0.5)
        };
        let blur = if params.values.contains_key("blur") {
            params.float_or("blur", 10.0)
        } else if params.values.contains_key("softness") {
            params.float_or("softness", 10.0)
        } else {
            params.float_or("radius", 10.0)
        };
        let shadow_only =
            u32::from(params.bool_or("shadowOnly", params.bool_or("knockout", false)));

        // Pass 0: Extract & colorize offset alpha
        let mut u0 = EffectUniforms::from_params(params);
        u0.pass = 0;
        u0.c0 = [col[0], col[1], col[2], 1.0];
        u0.p0 = [offset[0], offset[1], opacity, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u0,
            targets.input,
            &temp_a.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // 3x H+V CM3 21-tap box blur (`delta = blur / 10.0`), matching dropshadow.js:208-224
        if blur > 1e-4 {
            let blur_delta = blur / 10.0;
            let inv_w = 1.0 / (width as f32);
            let inv_h = 1.0 / (height as f32);
            for _ in 0..3 {
                let mut u1h = EffectUniforms::from_params(params);
                u1h.pass = 1;
                u1h.p0 = [inv_w, 0.0, blur_delta, 0.0];
                self.encode_pass(
                    device,
                    encoder,
                    (canonical, false, self.format),
                    &u1h,
                    &temp_a.view,
                    &temp_b.view,
                    None,
                    None,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );

                let mut u1v = EffectUniforms::from_params(params);
                u1v.pass = 1;
                u1v.p0 = [0.0, inv_h, blur_delta, 0.0];
                self.encode_pass(
                    device,
                    encoder,
                    (canonical, false, self.format),
                    &u1v,
                    &temp_b.view,
                    &temp_a.view,
                    None,
                    None,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
            }
        }

        // Pass 2: Composite shadow behind source
        let mut u2 = EffectUniforms::from_params(params);
        u2.pass = 2;
        u2.flags = shadow_only;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u2,
            targets.input,
            targets.output,
            Some(&temp_a.view),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.release_temp_target(temp_a);
        self.release_temp_target(temp_b);
        Ok(())
    }
}

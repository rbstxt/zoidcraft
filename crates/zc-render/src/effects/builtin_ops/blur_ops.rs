use super::*;

impl EffectRegistry {
    pub(crate) fn run_box_blur(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "boxblur", false)?;
        let raw_delta = params.float_or("delta", 1.0).abs();

        // For large blur radii (`delta > 2.0`), build a 2x2 anti-aliased pyramid until the
        // effective tap stride is <= 2 texels so 21-tap box blur stays buttery smooth with
        // zero discrete ghost clones.
        let mut owned_mips: Vec<ScratchTarget> = Vec::new();
        let mut work_w = width;
        let mut work_h = height;
        let mut eff_delta = raw_delta;
        while eff_delta > 2.0 && work_w > 16 && work_h > 16 {
            let nw = (work_w / 2).max(1);
            let nh = (work_h / 2).max(1);
            let mip_tex = self.create_temp_target(device, nw, nh, "zc-boxblur-mip");
            let mut u_dn = EffectUniforms::from_params(params);
            u_dn.resolution = [nw as f32, nh as f32];
            u_dn.pass = 99;
            u_dn.p0 = [0.5 / (work_w as f32), 0.5 / (work_h as f32), 0.0, 0.0];
            let src_v = owned_mips.last().map_or(targets.input, |m| &m.view);
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u_dn,
                src_v,
                &mip_tex.view,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            owned_mips.push(mip_tex);
            work_w = nw;
            work_h = nh;
            eff_delta *= 0.5;
        }
        let eff_delta = eff_delta.min(2.0);
        let temp = self.create_temp_target(device, work_w, work_h, "zc-boxblur-temp");
        let blur_src = owned_mips.last().map_or(targets.input, |m| &m.view);

        // Pass 0: Vertical (blur_src -> temp at work_w x work_h)
        let mut u_v = EffectUniforms::from_params(params);
        u_v.resolution = [work_w as f32, work_h as f32];
        u_v.pass = 0;
        u_v.p0 = [0.0, 1.0 / (work_h as f32), eff_delta, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_v,
            blur_src,
            &temp.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // Pass 1: Horizontal (temp -> full-res output via hardware bilinear filtering)
        let mut u_h = EffectUniforms::from_params(params);
        u_h.pass = 1;
        u_h.p0 = [1.0 / (work_w as f32), 0.0, eff_delta, 0.0];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_h,
            &temp.view,
            targets.output,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.release_temp_target(temp);
        self.release_temp_targets(owned_mips);
        Ok(())
    }

    pub(crate) fn run_gaussian_blur(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "gaussianblur", false)?;
        let raw_delta = params.float_or("delta", 1.0).abs();

        // Downsample smoothly when `delta > 2.0` so large Gaussian radii never scatter ghost clones.
        let mut owned_mips: Vec<ScratchTarget> = Vec::new();
        let mut work_w = width;
        let mut work_h = height;
        let mut eff_delta = raw_delta;
        while eff_delta > 2.0 && work_w > 16 && work_h > 16 {
            let nw = (work_w / 2).max(1);
            let nh = (work_h / 2).max(1);
            let mip_tex = self.create_temp_target(device, nw, nh, "zc-gauss-mip");
            let mut u_dn = EffectUniforms::from_params(params);
            u_dn.resolution = [nw as f32, nh as f32];
            u_dn.pass = 99;
            u_dn.p0 = [0.5 / (work_w as f32), 0.5 / (work_h as f32), 0.0, 0.0];
            let src_v = owned_mips.last().map_or(targets.input, |m| &m.view);
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u_dn,
                src_v,
                &mip_tex.view,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            owned_mips.push(mip_tex);
            work_w = nw;
            work_h = nh;
            eff_delta *= 0.5;
        }
        let eff_delta = eff_delta.min(2.0);
        let temp_a = self.create_temp_target(device, work_w, work_h, "zc-gauss-temp-a");
        let temp_b = self.create_temp_target(device, work_w, work_h, "zc-gauss-temp-b");
        let blur_src = owned_mips.last().map_or(targets.input, |m| &m.view);
        let inv_w = 1.0 / (work_w as f32);
        let inv_h = 1.0 / (work_h as f32);

        // 3 consecutive iterations of H -> V = 6 passes total.
        for iter in 0..3u32 {
            let src_h = if iter == 0 { blur_src } else { &temp_b.view };
            let mut u_h = EffectUniforms::from_params(params);
            u_h.resolution = [work_w as f32, work_h as f32];
            u_h.pass = iter * 2;
            u_h.p0 = [inv_w, 0.0, eff_delta, 0.0];
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u_h,
                src_h,
                &temp_a.view,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );

            let dst_v = if iter == 2 {
                targets.output
            } else {
                &temp_b.view
            };
            let mut u_v = EffectUniforms::from_params(params);
            if iter < 2 {
                u_v.resolution = [work_w as f32, work_h as f32];
            }
            u_v.pass = iter * 2 + 1;
            u_v.p0 = [0.0, inv_h, eff_delta, 0.0];
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u_v,
                &temp_a.view,
                dst_v,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
        }
        self.release_temp_target(temp_a);
        self.release_temp_target(temp_b);
        self.release_temp_targets(owned_mips);
        Ok(())
    }

    pub(crate) fn run_directional_blur(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "directionalblur", false)?;
        let raw_delta = params.float_or("delta", 1.0).abs();
        let direction = params.float_or("direction", 0.0);

        // Exact single-pass CM3 kernel for small deltas (step <= 2px).
        if raw_delta <= 2.0 {
            let mut u = EffectUniforms::from_params(params);
            u.p0 = [raw_delta, direction, 0.0, 0.0];
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u,
                targets.input,
                targets.output,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            return Ok(());
        }

        // Multi-scale overlapping directional box passes so large deltas (e.g. delta = 200)
        // build a continuous smooth motion streak with zero discrete ghost clones.
        let max_delta = (width.max(height) as f32) * 0.1;
        let capped_delta = raw_delta.min(max_delta.max(2.0));
        let steps: Vec<f32> = if capped_delta <= 20.0 {
            vec![1.5, capped_delta]
        } else {
            let mid = (capped_delta * 1.5).sqrt().clamp(2.0, 20.0);
            vec![1.5, mid, capped_delta]
        };

        let temp_a = self.create_temp_target(device, width, height, "zc-dirblur-a");
        let temp_b = self.create_temp_target(device, width, height, "zc-dirblur-b");

        let last_idx = steps.len() - 1;
        for (idx, &step_px) in steps.iter().enumerate() {
            let src_v = if idx == 0 {
                targets.input
            } else if idx % 2 == 1 {
                &temp_a.view
            } else {
                &temp_b.view
            };
            let dst_v = if idx == last_idx {
                targets.output
            } else if idx % 2 == 0 {
                &temp_a.view
            } else {
                &temp_b.view
            };
            let mut u = EffectUniforms::from_params(params);
            u.pass = idx as u32;
            u.p0 = [step_px, direction, 0.0, 0.0];
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u,
                src_v,
                dst_v,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
        }
        self.release_temp_target(temp_a);
        self.release_temp_target(temp_b);
        Ok(())
    }
}

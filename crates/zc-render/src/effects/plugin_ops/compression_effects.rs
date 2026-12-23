use super::*;

/// Zoidium Datamosh temporal sampling plan. Samples lie at `-d, -2d, ...`;
/// `steps` is the count and `stride` is `d` in whole frames.
pub(crate) fn datamosh_sample_plan(
    frame: f64,
    interval: f64,
    samples: i32,
    algorithm: f32,
    amount: f32,
    enabled: bool,
) -> (usize, i64) {
    if !enabled || amount <= 0.001 {
        return (0, 1);
    }
    let interval_i = interval.round().clamp(2.0, 240.0) as i64;
    let frame_i = frame.floor().max(0.0) as i64;
    let age = frame_i - (frame_i.div_euclid(interval_i) * interval_i);
    let wanted = samples.clamp(1, 15) as i64;
    let cap = if algorithm > 0.0 { 1 } else { wanted };
    let steps = cap.min(age);
    if steps < 1 {
        return (0, 1);
    }
    (steps as usize, (age / steps).max(1))
}

impl EffectRegistry {
    /// Multi-pass 4-stage 8x8 DCT/IDCT pipeline for `jpegdamage`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_jpeg_damage(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let canonical = self.ensure_pipeline(device, "jpegdamage", false)?;
        let _ = self.ensure_pipeline_for_format(device, "jpegdamage", false, hdr_fmt)?;

        let base_u = pack_effect_uniforms("jpegdamage", params, false, false);
        let low_w = (base_u.p5[1].round() as u32).clamp(8, width.max(8));
        let low_h = (base_u.p5[2].round() as u32).clamp(8, height.max(8));
        let dct_w = low_w.div_ceil(8) * 8;
        let dct_h = low_h.div_ceil(8) * 8;

        let stage0 = self.create_temp_target_with_format(device, dct_w, dct_h, hdr_fmt, "zc-jd-s0");
        let stage1 = self.create_temp_target_with_format(device, dct_w, dct_h, hdr_fmt, "zc-jd-s1");
        let stage2 = self.create_temp_target_with_format(device, dct_w, dct_h, hdr_fmt, "zc-jd-s2");

        // Pass 0: Row forward DCT (input -> stage0)
        let mut u0 = base_u;
        u0.pass = 0;
        u0.resolution = [dct_w as f32, dct_h as f32];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, hdr_fmt),
            &u0,
            targets.input,
            &stage0.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // Pass 1: Col forward DCT + freq scaling + JPEG Q50 quant + bitstream errors (stage0 -> stage1)
        let mut u1 = base_u;
        u1.pass = 1;
        u1.resolution = [dct_w as f32, dct_h as f32];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, hdr_fmt),
            &u1,
            &stage0.view,
            &stage1.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // Pass 2: Col inverse DCT (stage1 -> stage2)
        let mut u2 = base_u;
        u2.pass = 2;
        u2.resolution = [dct_w as f32, dct_h as f32];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, hdr_fmt),
            &u2,
            &stage1.view,
            &stage2.view,
            None,
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // Pass 3: Row inverse DCT + YCbCr->RGB + tone + blend onto unmodified input -> output
        let mut u3 = base_u;
        u3.pass = 3;
        u3.resolution = [width as f32, height as f32];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u3,
            targets.input,
            targets.output,
            Some(&stage2.view),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.release_temp_target(stage0);
        self.release_temp_target(stage1);
        self.release_temp_target(stage2);
        Ok(())
    }

    /// Multi-pass macroblock SAD motion accumulation and warp pipeline for `datamosh`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_datamosh(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        self.run_datamosh_with_samples(device, encoder, params, targets, width, height, &[])
    }

    /// Runs Datamosh with ordered temporal samples, nearest first and anchor last.
    /// Motion matching accumulates each consecutive pairwise displacement, while the
    /// analytic looks use the anchor directly and deliberately skip motion search.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_datamosh_with_samples(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
        samples: &[&wgpu::TextureView],
    ) -> Result<(), EffectError> {
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let canonical = self.ensure_pipeline(device, "datamosh", false)?;
        let _ = self.ensure_pipeline_for_format(device, "datamosh", false, hdr_fmt)?;

        let mut u_warp = pack_effect_uniforms("datamosh", params, targets.aux.is_some(), false);
        let algorithm = u_warp.p1[0];
        let search = algorithm < 0.5;
        let bs = u_warp.p0[2].max(2.0);
        let mv_bs = bs
            .max((width as f32 / 64.0).ceil())
            .max((height as f32 / 36.0).ceil())
            .max(2.0);
        let gw = ((width as f32) / mv_bs).ceil().clamp(1.0, 1024.0) as u32;
        let gh = ((height as f32) / mv_bs).ceil().clamp(1.0, 1024.0) as u32;

        if !samples.is_empty() {
            let anchor_view = samples.last().copied().expect("nonempty samples");
            let mut motion_a: Option<ScratchTarget> = None;
            let mut motion_b: Option<ScratchTarget> = None;
            if search {
                motion_a = Some(self.create_temp_target_with_format(
                    device,
                    gw,
                    gh,
                    hdr_fmt,
                    "zc-dm-motion-a",
                ));
                motion_b = Some(self.create_temp_target_with_format(
                    device,
                    gw,
                    gh,
                    hdr_fmt,
                    "zc-dm-motion-b",
                ));
                for (k, earlier_view) in samples.iter().enumerate() {
                    let current_view = if k == 0 {
                        targets.input
                    } else {
                        samples[k - 1]
                    };
                    let (write_view, read_view) = if k % 2 == 0 {
                        (
                            &motion_a.as_ref().expect("motion target a").view,
                            (k > 0).then(|| &motion_b.as_ref().expect("motion target b").view),
                        )
                    } else {
                        (
                            &motion_b.as_ref().expect("motion target b").view,
                            Some(&motion_a.as_ref().expect("motion target a").view),
                        )
                    };
                    let mut u0 = u_warp;
                    u0.pass = 0;
                    u0.extra = u32::from(k > 0);
                    u0.p3[0] = gw as f32;
                    u0.p3[1] = gh as f32;
                    u0.p3[2] = mv_bs;
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &u0,
                        current_view,
                        write_view,
                        Some(*earlier_view),
                        read_view,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                }
            }

            let final_motion = if search {
                if (samples.len() - 1).is_multiple_of(2) {
                    motion_a.as_ref().map(|t| &t.view)
                } else {
                    motion_b.as_ref().map(|t| &t.view)
                }
            } else {
                None
            };
            u_warp.flags = 1 | (u32::from(search) << 1);
            u_warp.pass = 1;
            u_warp.p3[0] = mv_bs;
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u_warp,
                targets.input,
                targets.output,
                Some(anchor_view),
                final_motion,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            if let Some(t) = motion_a {
                self.release_temp_target(t);
            }
            if let Some(t) = motion_b {
                self.release_temp_target(t);
            }
            return Ok(());
        }

        let mut owned_mv: Option<ScratchTarget> = None;
        if targets.aux.is_some() && search {
            let mv_tex = self.create_temp_target_with_format(device, gw, gh, hdr_fmt, "zc-dm-mv");
            let mut u0 = u_warp;
            u0.pass = 0;
            u0.extra = 0;
            u0.p3[0] = gw as f32;
            u0.p3[1] = gh as f32;
            u0.p3[2] = mv_bs;
            self.encode_pass(
                device,
                encoder,
                (canonical, false, hdr_fmt),
                &u0,
                targets.input,
                &mv_tex.view,
                targets.aux,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            u_warp.p3[0] = mv_bs;
            u_warp.flags |= 1u32 << 1;
            owned_mv = Some(mv_tex);
        }

        u_warp.pass = 1;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_warp,
            targets.input,
            targets.output,
            targets.aux,
            owned_mv.as_ref().map(|t| &t.view).or(targets.aux2),
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        if let Some(mv) = owned_mv {
            self.release_temp_target(mv);
        }
        Ok(())
    }
}

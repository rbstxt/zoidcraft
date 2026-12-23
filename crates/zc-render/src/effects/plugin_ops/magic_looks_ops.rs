use super::*;

impl EffectRegistry {
    /// Multi-pass tool-chain executor for Zoidium Magic Looks (`magiclooks` / `looks`).
    /// Parses `looksInstances` JSON (or `chainOrder` / legacy `ml_*` flags) and executes every
    /// active tool among all 29 Magic Looks tool types in order on HDR `Rgba16Float` targets,
    /// including multi-pass separable Gaussian glow (`diffusion`), dual-axis streaks
    /// (`star-filter`), horizontal streaks (`anamorphic-flare`), 1D LUT baking (`curves`,
    /// `s-curve`), and 3D `.cube` LUT (`lut`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_magic_looks_chain(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let tools = parse_magic_looks_chain(params);
        if tools.is_empty() {
            let uniforms = pack_effect_uniforms(
                "magiclooks",
                params,
                targets.aux.is_some(),
                targets.aux2.is_some(),
            );
            let canonical = self.ensure_pipeline(device, "magiclooks", false)?;
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &uniforms,
                targets.input,
                targets.output,
                targets.aux,
                targets.aux2,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            return Ok(());
        }

        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let canonical = self.ensure_pipeline(device, "magiclooks_tool", false)?;
        let _ = self.ensure_pipeline_for_format(device, "magiclooks_tool", false, hdr_fmt)?;

        let ping =
            self.create_temp_target_with_format(device, width, height, hdr_fmt, "zc-ml-ping");
        let pong =
            self.create_temp_target_with_format(device, width, height, hdr_fmt, "zc-ml-pong");
        let mut owned_luts: Vec<wgpu::Texture> = Vec::new();

        let uploaded_3d_lut = if let Some(EffectParamValue::Lut3D { size, data }) =
            params.values.get("lut")
        {
            let n = *size;
            let expected = (n as usize) * (n as usize) * (n as usize) * 4;
            if n >= 2 && data.len() >= expected {
                Some((
                    n as f32,
                    upload_rgba8_texture(device, queue, "zc-ml-lut3d", n * n, n, &data[..expected]),
                ))
            } else {
                None
            }
        } else {
            None
        };
        let lut3d_view = uploaded_3d_lut
            .as_ref()
            .map(|(sz, t)| (*sz, t.create_view(&wgpu::TextureViewDescriptor::default())));

        let total = tools.len();
        let mut read_ping = false;
        let mut first_pass = true;

        for (idx, tool) in tools.iter().enumerate() {
            let is_last = idx + 1 == total;
            let src_view: &wgpu::TextureView = if first_pass {
                targets.input
            } else if read_ping {
                &ping.view
            } else {
                &pong.view
            };
            let in_straight = !first_pass;

            let mut u = EffectUniforms::from_params(params);
            u.mode = tool.mode;
            u.pass = 0;
            u.p0 = tool.p0;
            u.p1 = tool.p1;
            u.p2 = tool.p2;
            u.p3 = tool.p3;
            u.c0 = tool.c0;
            u.c1 = tool.c1;
            u.c2 = tool.c2;
            u.c3 = tool.c3;

            let mut aux_lut_v: Option<wgpu::TextureView> = None;
            let mut aux_scratch: Option<ScratchTarget> = None;
            let mut aux2_scratch: Option<ScratchTarget> = None;
            let mut tool_scratch: Vec<ScratchTarget> = Vec::new();

            match tool.mode {
                // curves (13): 1D RGBA LUT
                13 => {
                    if let Some(ref json_str) = tool.aux_json {
                        let lut = bake_curves_json_rgba8(json_str);
                        let t = upload_rgba8_texture(device, queue, "zc-ml-curves", 256, 1, &lut);
                        aux_lut_v = Some(t.create_view(&wgpu::TextureViewDescriptor::default()));
                        owned_luts.push(t);
                    }
                }
                // s-curve (14): 1D luminance LUT
                14 => {
                    if let Some(ref json_str) = tool.aux_json {
                        let lut = bake_scurve_json_rgba8(json_str);
                        let t = upload_rgba8_texture(device, queue, "zc-ml-scurve", 256, 1, &lut);
                        aux_lut_v = Some(t.create_view(&wgpu::TextureViewDescriptor::default()));
                        owned_luts.push(t);
                    }
                }
                // lut (15): optional 3D LUT
                15 => {
                    if let Some((sz, ref view)) = lut3d_view {
                        u.p0[3] = sz;
                        // Passed directly below via explicit borrow
                        let _ = view;
                    }
                }
                // diffusion (21): 2-pass separable Gaussian glow into temp Rgba16Float
                21 if u.p0[2].abs() > 1e-5 => {
                    let dr = (1.0 + u.p0[0] * 10.0) * (0.5 + u.p0[1] * 0.15);
                    let sigma = (dr * 0.6).clamp(0.75, 16.0);
                    let blur_h = self.create_temp_target_with_format(
                        device,
                        width,
                        height,
                        hdr_fmt,
                        "zc-ml-diff-h",
                    );
                    let blur_v = self.create_temp_target_with_format(
                        device,
                        width,
                        height,
                        hdr_fmt,
                        "zc-ml-diff-v",
                    );

                    let mut u_bh = EffectUniforms::from_params(params);
                    u_bh.pass = 1;
                    u_bh.flags = u32::from(in_straight) | (1u32 << 1);
                    u_bh.p0 = [1.0 / (width as f32), 0.0, sigma, 0.0];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &u_bh,
                        src_view,
                        &blur_h.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );

                    let mut u_bv = EffectUniforms::from_params(params);
                    u_bv.pass = 1;
                    u_bv.flags = 1u32 | (1u32 << 1);
                    u_bv.p0 = [0.0, 1.0 / (height as f32), sigma, 0.0];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &u_bv,
                        &blur_h.view,
                        &blur_v.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                    tool_scratch.push(blur_h);
                    aux_scratch = Some(blur_v);
                }
                // star-filter (22): dual-axis directional streak passes
                22 if u.p0[1].abs() > 1e-5 => {
                    let ang = u.p1[0].to_radians();
                    let rad = 4.0 + u.p0[0] * 48.0;
                    let thresh = u.p0[2];
                    let s1_t = self.create_temp_target_with_format(
                        device,
                        width,
                        height,
                        hdr_fmt,
                        "zc-ml-star-1",
                    );
                    let s2_t = self.create_temp_target_with_format(
                        device,
                        width,
                        height,
                        hdr_fmt,
                        "zc-ml-star-2",
                    );

                    let mut us1 = EffectUniforms::from_params(params);
                    us1.pass = 2;
                    us1.flags = u32::from(in_straight) | (1u32 << 1);
                    us1.p0 = [ang.cos(), ang.sin(), rad, thresh];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &us1,
                        src_view,
                        &s1_t.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );

                    let mut us2 = us1;
                    us2.p0 = [-ang.sin(), ang.cos(), rad, thresh];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &us2,
                        src_view,
                        &s2_t.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                    aux_scratch = Some(s1_t);
                    aux2_scratch = Some(s2_t);
                }
                // anamorphic-flare (23): horizontal streak pass
                23 if u.p0[1].abs() > 1e-5 => {
                    let rad = (u.p0[0] * 40.0).max(4.0);
                    let thresh = u.p0[2];
                    let af_t = self
                        .create_temp_target_with_format(device, width, height, hdr_fmt, "zc-ml-af");
                    let mut uaf = EffectUniforms::from_params(params);
                    uaf.pass = 2;
                    uaf.flags = u32::from(in_straight) | (1u32 << 1);
                    uaf.p0 = [1.0, 0.0, rad, thresh];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &uaf,
                        src_view,
                        &af_t.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                    aux_scratch = Some(af_t);
                }
                _ => {}
            }

            let effective_aux: Option<&wgpu::TextureView> = if tool.mode == 15 {
                lut3d_view.as_ref().map(|(_, v)| v).or(targets.aux)
            } else {
                aux_scratch.as_ref().map(|t| &t.view).or(aux_lut_v.as_ref())
            };
            let effective_aux2: Option<&wgpu::TextureView> = aux2_scratch.as_ref().map(|t| &t.view);

            let out_straight = !is_last;
            u.flags = u32::from(in_straight)
                | (u32::from(out_straight) << 1)
                | (u32::from(effective_aux.is_some()) << 2);

            let (dst_view, dst_fmt) = if is_last {
                (targets.output, self.format)
            } else if read_ping {
                (&pong.view, hdr_fmt)
            } else {
                (&ping.view, hdr_fmt)
            };

            self.encode_pass(
                device,
                encoder,
                (canonical, false, dst_fmt),
                &u,
                src_view,
                dst_view,
                effective_aux,
                effective_aux2,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );

            // Release per-tool scratch targets immediately so subsequent tools can reuse them.
            if let Some(t) = aux_scratch {
                self.release_temp_target(t);
            }
            if let Some(t) = aux2_scratch {
                self.release_temp_target(t);
            }
            self.release_temp_targets(tool_scratch);

            if !is_last {
                read_ping = !read_ping;
                first_pass = false;
            }
        }
        self.release_temp_target(ping);
        self.release_temp_target(pong);
        let _ = owned_luts;
        Ok(())
    }
}

use super::*;

impl EffectRegistry {
    pub(crate) fn run_sglow(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let canonical = self.ensure_pipeline(device, "sglow", false)?;
        let _ = self.ensure_pipeline_for_format(device, "sglow", false, hdr_fmt)?;
        let _ = self.ensure_pipeline_for_format(device, "sglow", true, hdr_fmt)?;

        let color = params.vec3_or("color", [1.0, 1.0, 1.0]);
        let thresh_add = params.vec3_or("thresholdAddColor", [0.0, 0.0, 0.0]);
        let threshold = params.float_or("threshold", 0.5);
        let brightness = params.float_or("brightness", 2.0).max(0.0);
        let preview_match = params.int_or("previewMatch", 1) != 0;
        let height_scale = if preview_match {
            ((height as f32) / 1080.0).max(0.01)
        } else {
            1.0
        };
        let glow_width = params.float_or("glowWidth", 96.0).max(0.0) * height_scale;
        let width_x = params.float_or("widthX", 1.0).max(0.0);
        let width_y = params.float_or("widthY", 1.0).max(0.0);
        let width_rgb = [
            params.float_or("widthRed", 1.0).max(0.0),
            params.float_or("widthGreen", 1.2).max(0.0),
            params.float_or("widthBlue", 1.4).max(0.0),
        ];
        let show = params.int_or("show", 0) != 0;
        let combine = params.int_or("combine", 2).clamp(0, 4) as u32;
        let expand_borders = params.float_or("expandBorders", 0.0);
        let edge_mode = if expand_borders > 0.5 && !params.values.contains_key("edgeMode") {
            0.0
        } else {
            params.int_or("edgeMode", 1).clamp(0, 1) as f32
        };
        let opacity_mode = params.int_or("opacity", 1).clamp(0, 2) as f32;
        let subpixel_off = params.int_or("subpixel", 1) == 0;
        let quality = params.int_or("quality", 2).clamp(0, 3);
        let engine = if params.values.contains_key("engine") {
            params.int_or("engine", 1)
        } else if params.values.contains_key("blurEngine") {
            params.int_or("blurEngine", 1)
        } else {
            1
        };
        let from_alpha = params.float_or("glowFromAlpha", 0.0);
        let glow_under = params.float_or("glowUnderSource", 0.0);
        let light_bg = params.float_or("lightBackground", 0.0);
        let source_opacity = params.float_or("sourceOpacity", 1.0);
        let affect_alpha = params.float_or("affectAlpha", 1.0);
        let deband = params.int_or("deband", 1) != 0 && brightness > 0.0;

        let atmo_t = if params.int_or("timeMode", 0) == 0 {
            params.time
        } else {
            params.float_or("time", params.time)
        };
        let atmo_amp = params.float_or("atmosphereAmp", 0.0) * 0.5;
        let atmo_freq = params.float_or("atmosphereFreq", 1.0);
        let atmo_detail = params.float_or("atmosphereDetail", 0.6);
        let atmo_seed = params.float_or("atmosphereSeed", 0.123);
        let atmo_speed = params.float_or("atmosphereSpeed", 1.0);
        let atmo_model = params.int_or("atmosphereModel", 0).clamp(0, 2) as f32;

        let wf = width as f32;
        let hf = height as f32;

        // Track pooled HDR scratch targets alive until Pass 5 finishes encoding.
        let mut scratch_used: Vec<ScratchTarget> = Vec::new();
        let mut fine_result: Option<ScratchTarget> = None;
        let mut coarse_result: Option<ScratchTarget> = None;
        let mut ae_mix: f32 = 0.0;
        let mut no_blur = false;
        let mut use_ae_blend = false;

        if !show && brightness > 0.0 && engine == 1 {
            // AE Match 3-box engine (sglow-hq-v2-preview.js:660-794)
            let cap_x = 3.0 * ((wf * 0.5).floor() - 1.0).max(0.0);
            let cap_y = 3.0 * ((hf * 0.5).floor() - 1.0).max(0.0);
            let widths_x = width_rgb.map(|c| {
                let nat = (glow_width * width_x * c).min(cap_x);
                if subpixel_off {
                    (nat + 0.5).floor()
                } else {
                    nat
                }
            });
            let widths_y = width_rgb.map(|c| {
                let nat = (glow_width * width_y * c).min(cap_y);
                if subpixel_off {
                    (nat + 0.5).floor()
                } else {
                    nat
                }
            });
            let max_width = widths_x.into_iter().chain(widths_y).fold(0.0_f32, f32::max);

            if max_width <= 1e-6 {
                no_blur = true;
            } else {
                let max_per_box = match quality {
                    0 => 5.0_f32,
                    1 => 8.0_f32,
                    2 => 12.0_f32,
                    _ => 16.0_f32,
                };
                let lod = (((max_width / 3.0) + 1.0) / max_per_box)
                    .log2()
                    .clamp(0.0, 10.0);
                let fine_level = (lod.floor() as i32) - 1;
                let mix_frac = lod - lod.floor();
                let need_coarse = mix_frac > 1e-6;

                let split_box = |r: f32| -> [f32; 3] {
                    let n = (r / 3.0).floor();
                    let rem = r - 3.0 * n;
                    [
                        n,
                        n + if rem >= 2.0 { 1.0 } else { 0.0 },
                        n + if rem >= 1.0 { 1.0 } else { 0.0 },
                    ]
                };

                // Build downsample pyramid ONCE up to `fine_level`, then reuse `fine_mip`
                // directly as input to `fine_level + 1` when blending two LOD levels.
                let fine_mip = if fine_level < 0 {
                    let t = self.create_temp_target_with_format(
                        device,
                        width,
                        height,
                        hdr_fmt,
                        "zc-sglow-extract-full",
                    );
                    let mut u_ex = EffectUniforms::from_params(params);
                    u_ex.pass = 0;
                    u_ex.p0 = [threshold, from_alpha, opacity_mode, edge_mode];
                    u_ex.p1 = [0.0, 0.0, 1.0, 0.0];
                    u_ex.c1 = [thresh_add[0], thresh_add[1], thresh_add[2], 1.0];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &u_ex,
                        targets.input,
                        &t.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                    t
                } else {
                    let mut old_w = width;
                    let mut old_h = height;
                    let mut prev_t: Option<ScratchTarget> = None;
                    for lvl in 0..=fine_level {
                        let nw = ((old_w as f32) * 0.5).round().max(1.0) as u32;
                        let nh = ((old_h as f32) * 0.5).round().max(1.0) as u32;
                        let t = self.create_temp_target_with_format(
                            device,
                            nw,
                            nh,
                            hdr_fmt,
                            "zc-sglow-down",
                        );
                        if lvl == 0 {
                            let mut u_ex = EffectUniforms::from_params(params);
                            u_ex.resolution = [nw as f32, nh as f32];
                            u_ex.pass = 0;
                            u_ex.p0 = [threshold, from_alpha, opacity_mode, edge_mode];
                            u_ex.p1 = [1.0 / wf, 1.0 / hf, 0.0, 0.0];
                            u_ex.c1 = [thresh_add[0], thresh_add[1], thresh_add[2], 1.0];
                            self.encode_pass(
                                device,
                                encoder,
                                (canonical, false, hdr_fmt),
                                &u_ex,
                                targets.input,
                                &t.view,
                                None,
                                None,
                                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            );
                        } else {
                            let mut u_dn = EffectUniforms::from_params(params);
                            u_dn.resolution = [nw as f32, nh as f32];
                            u_dn.pass = 1;
                            u_dn.p0 = [1.0 / (old_w as f32), 1.0 / (old_h as f32), edge_mode, 0.0];
                            self.encode_pass(
                                device,
                                encoder,
                                (canonical, false, hdr_fmt),
                                &u_dn,
                                &prev_t.as_ref().expect("previous mip").view,
                                &t.view,
                                None,
                                None,
                                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            );
                        }
                        if let Some(old_t) = prev_t.replace(t) {
                            scratch_used.push(old_t);
                        }
                        old_w = nw;
                        old_h = nh;
                    }
                    prev_t.expect("fine mip target")
                };

                let coarse_mip = if need_coarse {
                    let nw = ((fine_mip.width as f32) * 0.5).round().max(1.0) as u32;
                    let nh = ((fine_mip.height as f32) * 0.5).round().max(1.0) as u32;
                    let t = self.create_temp_target_with_format(
                        device,
                        nw,
                        nh,
                        hdr_fmt,
                        "zc-sglow-down-coarse",
                    );
                    if fine_level < 0 {
                        // `fine_level + 1 == 0`: extract + half-res downsample from `targets.input`.
                        let mut u_ex = EffectUniforms::from_params(params);
                        u_ex.resolution = [nw as f32, nh as f32];
                        u_ex.pass = 0;
                        u_ex.p0 = [threshold, from_alpha, opacity_mode, edge_mode];
                        u_ex.p1 = [1.0 / wf, 1.0 / hf, 0.0, 0.0];
                        u_ex.c1 = [thresh_add[0], thresh_add[1], thresh_add[2], 1.0];
                        self.encode_pass(
                            device,
                            encoder,
                            (canonical, false, hdr_fmt),
                            &u_ex,
                            targets.input,
                            &t.view,
                            None,
                            None,
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        );
                    } else {
                        // Reuse `fine_mip` directly as input to `fine_level + 1`.
                        let mut u_dn = EffectUniforms::from_params(params);
                        u_dn.resolution = [nw as f32, nh as f32];
                        u_dn.pass = 1;
                        u_dn.p0 = [
                            1.0 / (fine_mip.width as f32),
                            1.0 / (fine_mip.height as f32),
                            edge_mode,
                            0.0,
                        ];
                        self.encode_pass(
                            device,
                            encoder,
                            (canonical, false, hdr_fmt),
                            &u_dn,
                            &fine_mip.view,
                            &t.view,
                            None,
                            None,
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        );
                    }
                    Some(t)
                } else {
                    None
                };

                // Run 6-pass separable 3-box blur on `fine_mip` (and `coarse_mip` when blending),
                // reusing `&ping.view` and `&pong.view` without recreating TextureViews per pass.
                for (is_coarse, mip) in std::iter::once((false, fine_mip))
                    .chain(coarse_mip.into_iter().map(|c| (true, c)))
                {
                    let work_w = mip.width;
                    let work_h = mip.height;
                    let ping = self.create_temp_target_with_format(
                        device,
                        work_w,
                        work_h,
                        hdr_fmt,
                        "zc-sglow-ae-ping",
                    );
                    let pong = self.create_temp_target_with_format(
                        device,
                        work_w,
                        work_h,
                        hdr_fmt,
                        "zc-sglow-ae-pong",
                    );

                    let scale_x = wf / (work_w as f32);
                    let scale_y = hf / (work_h as f32);

                    for pass_index in 0..6usize {
                        let is_x = pass_index < 3;
                        let stage = pass_index % 3;
                        let px_widths = if is_x { widths_x } else { widths_y };
                        let sc = if is_x { scale_x } else { scale_y };
                        let mut r0 = [0.0_f32; 3];
                        let mut r1 = [0.0_f32; 3];
                        let mut fracs = [0.0_f32; 3];
                        let mut max_r = 0.0_f32;
                        for ch in 0..3 {
                            let low = px_widths[ch].floor();
                            let fr = if subpixel_off {
                                0.0
                            } else {
                                px_widths[ch] - low
                            };
                            r0[ch] = split_box(low)[stage] / sc;
                            r1[ch] = split_box(low + 1.0)[stage] / sc;
                            fracs[ch] = fr;
                            max_r = max_r.max(r0[ch]).max(r1[ch]);
                        }
                        let mut u_box = EffectUniforms::from_params(params);
                        u_box.resolution = [work_w as f32, work_h as f32];
                        u_box.pass = 2;
                        u_box.p0 = [
                            if is_x { 1.0 / (work_w as f32) } else { 0.0 },
                            if is_x { 0.0 } else { 1.0 / (work_h as f32) },
                            edge_mode,
                            max_r.ceil().min(32.0),
                        ];
                        u_box.p1 = [r0[0], r0[1], r0[2], 0.0];
                        u_box.p2 = [r1[0], r1[1], r1[2], 0.0];
                        u_box.p3 = [fracs[0], fracs[1], fracs[2], 0.0];
                        let src_v = if pass_index == 0 {
                            &mip.view
                        } else if pass_index % 2 == 1 {
                            &ping.view
                        } else {
                            &pong.view
                        };
                        let dst_v = if pass_index % 2 == 0 {
                            &ping.view
                        } else {
                            &pong.view
                        };
                        self.encode_pass(
                            device,
                            encoder,
                            (canonical, false, hdr_fmt),
                            &u_box,
                            src_v,
                            dst_v,
                            None,
                            None,
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        );
                    }
                    scratch_used.push(mip);
                    scratch_used.push(ping);
                    if is_coarse {
                        coarse_result = Some(pong);
                        ae_mix = mix_frac;
                        use_ae_blend = true;
                    } else {
                        fine_result = Some(pong);
                    }
                }
            }
        } else if !show && brightness > 0.0 && glow_width > 0.0 {
            // Legacy 5-mip Gaussian pyramid (sglow-hq-v2-preview.js:801-871)
            let mip_count = match quality {
                0 => 3usize,
                1 => 4usize,
                _ => 5usize,
            };
            let x_scale = if width_x < 1e-4 {
                0.0
            } else {
                (width_x / width_y.max(1e-4)).sqrt().min(3.0)
            };
            let y_scale = if width_y < 1e-4 {
                0.0
            } else {
                (width_y / width_x.max(1e-4)).sqrt().min(3.0)
            };
            let target_sigma =
                width_rgb.map(|c| (glow_width * c * (width_x * width_y).sqrt() / 3.0).max(0.01));
            let sigma_mip = [6.0_f32, 12.0, 24.0, 48.0, 96.0];
            let mut weights = [[0.0_f32; 3]; 5];
            for ch in 0..3 {
                let mut sum = 0.0_f32;
                for m in 0..mip_count {
                    let ratio = (target_sigma[ch] / sigma_mip[m]).ln();
                    let w = (-0.5 * ratio * ratio / (0.78 * 0.78)).exp();
                    weights[m][ch] = w;
                    sum += w;
                }
                for w in weights.iter_mut().take(mip_count) {
                    w[ch] /= sum.max(1e-12);
                }
            }

            let mw0 = (wf * 0.5).round().max(1.0) as u32;
            let mh0 = (hf * 0.5).round().max(1.0) as u32;
            let accum_t =
                self.create_temp_target_with_format(device, mw0, mh0, hdr_fmt, "zc-sglow-accum");

            let mut old_w = width;
            let mut old_h = height;
            let mut prev_blur_t: Option<ScratchTarget> = None;

            for (m, mip_weights) in weights.iter().enumerate().take(mip_count) {
                let nw = ((old_w as f32) * 0.5).round().max(1.0) as u32;
                let nh = ((old_h as f32) * 0.5).round().max(1.0) as u32;
                let down_t =
                    self.create_temp_target_with_format(device, nw, nh, hdr_fmt, "zc-sglow-l-dn");
                let temp_t =
                    self.create_temp_target_with_format(device, nw, nh, hdr_fmt, "zc-sglow-l-tmp");
                let blur_t =
                    self.create_temp_target_with_format(device, nw, nh, hdr_fmt, "zc-sglow-l-blr");

                if m == 0 {
                    let mut u_ex = EffectUniforms::from_params(params);
                    u_ex.resolution = [nw as f32, nh as f32];
                    u_ex.pass = 0;
                    u_ex.p0 = [threshold, from_alpha, opacity_mode, edge_mode];
                    u_ex.p1 = [1.0 / wf, 1.0 / hf, 0.0, 0.0];
                    u_ex.c1 = [thresh_add[0], thresh_add[1], thresh_add[2], 1.0];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &u_ex,
                        targets.input,
                        &down_t.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                } else {
                    let mut u_dn = EffectUniforms::from_params(params);
                    u_dn.resolution = [nw as f32, nh as f32];
                    u_dn.pass = 1;
                    u_dn.p0 = [1.0 / (old_w as f32), 1.0 / (old_h as f32), edge_mode, 0.0];
                    self.encode_pass(
                        device,
                        encoder,
                        (canonical, false, hdr_fmt),
                        &u_dn,
                        &prev_blur_t.as_ref().expect("prev blur mip").view,
                        &down_t.view,
                        None,
                        None,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    );
                }

                let mut u_h = EffectUniforms::from_params(params);
                u_h.resolution = [nw as f32, nh as f32];
                u_h.pass = 3;
                u_h.p0 = [1.0 / (nw as f32), 0.0, x_scale, edge_mode];
                self.encode_pass(
                    device,
                    encoder,
                    (canonical, false, hdr_fmt),
                    &u_h,
                    &down_t.view,
                    &temp_t.view,
                    None,
                    None,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );

                let mut u_v = EffectUniforms::from_params(params);
                u_v.resolution = [nw as f32, nh as f32];
                u_v.pass = 3;
                u_v.p0 = [0.0, 1.0 / (nh as f32), y_scale, edge_mode];
                self.encode_pass(
                    device,
                    encoder,
                    (canonical, false, hdr_fmt),
                    &u_v,
                    &temp_t.view,
                    &blur_t.view,
                    None,
                    None,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );

                let mut u_acc = EffectUniforms::from_params(params);
                u_acc.resolution = [mw0 as f32, mh0 as f32];
                u_acc.pass = 4;
                u_acc.p0 = [mip_weights[0], mip_weights[1], mip_weights[2], 0.0];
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
                    &blur_t.view,
                    &accum_t.view,
                    None,
                    None,
                    load_op,
                );

                scratch_used.push(down_t);
                scratch_used.push(temp_t);
                if let Some(old_blur) = prev_blur_t.replace(blur_t) {
                    scratch_used.push(old_blur);
                }
                old_w = nw;
                old_h = nh;
            }
            if let Some(last_blur) = prev_blur_t {
                scratch_used.push(last_blur);
            }
            fine_result = Some(accum_t);
        }

        // Pass 5: Final composite onto unmodified input -> output
        let mut u_fin = EffectUniforms::from_params(params);
        u_fin.pass = 5;
        u_fin.mode = combine;
        u_fin.flags = u32::from(show)
            | (u32::from(no_blur) << 1)
            | (u32::from(use_ae_blend) << 2)
            | (u32::from(deband) << 3);
        u_fin.c0 = [color[0], color[1], color[2], 1.0];
        u_fin.c1 = [thresh_add[0], thresh_add[1], thresh_add[2], 1.0];
        u_fin.p0 = [brightness, source_opacity, glow_under, affect_alpha];
        u_fin.p1 = [atmo_amp, atmo_freq, atmo_seed, atmo_t];
        u_fin.p2 = [threshold, from_alpha, opacity_mode, light_bg];
        u_fin.p3 = [atmo_detail, atmo_speed, ae_mix, atmo_model];
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u_fin,
            targets.input,
            targets.output,
            fine_result.as_ref().map(|t| &t.view),
            coarse_result.as_ref().map(|t| &t.view),
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        if let Some(t) = fine_result {
            self.release_temp_target(t);
        }
        if let Some(t) = coarse_result {
            self.release_temp_target(t);
        }
        self.release_temp_targets(scratch_used);
        Ok(())
    }
}

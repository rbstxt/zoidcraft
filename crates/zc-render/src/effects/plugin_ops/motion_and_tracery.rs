use super::*;

impl EffectRegistry {
    /// 2-pass optical-flow motion estimation + bilateral spatial flow smoothing & blur gather
    /// for `smartmotionblur` / `smart-motion-blur-lite`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_smart_motion_blur(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        effect_id: &str,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "smartmotionblur", false)?;
        let base_u = pack_effect_uniforms(
            effect_id,
            params,
            targets.aux.is_some(),
            targets.aux2.is_some(),
        );

        // Single-frame fast path when neither previous nor next frame is bound.
        if targets.aux.is_none() && targets.aux2.is_none() {
            let mut u1 = base_u;
            u1.pass = 1;
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u1,
                targets.input,
                targets.output,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            return Ok(());
        }

        let hdr_fmt = wgpu::TextureFormat::Rgba16Float;
        let _ = self.ensure_pipeline_for_format(device, "smartmotionblur", false, hdr_fmt)?;
        let (flow_w, flow_h) =
            smart_motion_blur_analysis_size(width, height, base_u.p1[2].round().max(0.0) as u32);
        let flow_tex =
            self.create_temp_target_with_format(device, flow_w, flow_h, hdr_fmt, "zc-smb-flow");

        // Pass 0: Dynamic multi-scale optical flow estimation -> Rgba16Float (vel_x, vel_y, conf, 1)
        let mut u0 = base_u;
        u0.pass = 0;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, hdr_fmt),
            &u0,
            targets.input,
            &flow_tex.view,
            targets.aux,
            targets.aux2,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );

        // Pass 1: Bilateral spatial flow smoothing (honoring `smoothness`) + directional blur gather
        let mut u1 = base_u;
        u1.pass = 1;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u1,
            targets.input,
            targets.output,
            Some(&flow_tex.view),
            None,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        self.release_temp_target(flow_tex);
        Ok(())
    }

    /// Quality-sized Zoidium key-match detection plus feature-overlay pipeline for
    /// `tracery`. Native builds synchronously flush the frame batch after the tiny
    /// detection copy and wait for exactly that submission before labelling regions, so
    /// one project at one frame always produces identical pixels. Browser WebGPU cannot
    /// block; there alone the per-instance asynchronous path remains a documented
    /// best-effort preview fallback.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_tracery(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
        instance_key: u128,
    ) -> Result<(), EffectError> {
        let canonical = self.ensure_pipeline(device, "tracery", false)?;
        let detect_format = wgpu::TextureFormat::Rgba8Unorm;
        let quality = tracery_option(params, "detectionQuality", 2).clamp(0, 3);
        let (detect_w, detect_h) = tracery_detection_size(quality);
        let detect_enabled = params.bool_or("detectEnable", true);

        let u0 = pack_effect_uniforms("tracery", params, false, false);
        let mut ud = u0;
        ud.pass = 0;
        ud.p6[2] = params.float_or("blurStrength", 5.0).clamp(0.0, 6.0);
        ud.p7 = [detect_w as f32, detect_h as f32, 1.0, 0.0];

        let mut detection_rgba: Option<Vec<u8>> = None;
        let mut detection_view: Option<wgpu::TextureView> = None;

        #[cfg(not(target_arch = "wasm32"))]
        if detect_enabled {
            let _ = self.ensure_pipeline_for_format(device, "tracery", false, detect_format)?;
            let (view, texture, buffer) = {
                let state = self.tracery_detection.entry(instance_key).or_default();
                state.ensure(device, detect_w, detect_h);
                let view = state.view.clone().expect("tracery detection view");
                let (texture, buffer) = state.copy_parts().expect("tracery detection copy");
                (view, texture, buffer)
            };

            self.encode_pass(
                device,
                encoder,
                (canonical, false, detect_format),
                &ud,
                targets.input,
                &view,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(detect_w * 4),
                        rows_per_image: Some(detect_h),
                    },
                },
                wgpu::Extent3d {
                    width: detect_w,
                    height: detect_h,
                    depth_or_array_layers: 1,
                },
            );

            // Finish everything recorded so far, including this detection pass and copy,
            // while leaving a fresh encoder in place for the overlay and following effects.
            // When frame batching is active this goes through the batch so deferred uniform
            // writes are flushed in the same queue submission.
            let submission = if let Some(ctx) = self.batch_ctx.clone() {
                ctx.submit_checked_out_encoder(encoder)
            } else {
                let fresh = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("zc-tracery post-detection encoder"),
                });
                let finished = std::mem::replace(encoder, fresh);
                queue.submit([finished.finish()])
            };
            let data = {
                let state = self
                    .tracery_detection
                    .get_mut(&instance_key)
                    .expect("tracery detection state");
                state.read_blocking(device, submission)?.to_vec()
            };
            detection_rgba = Some(data);
            detection_view = Some(view);
        }

        #[cfg(target_arch = "wasm32")]
        if detect_enabled {
            let _ = self.ensure_pipeline_for_format(device, "tracery", false, detect_format)?;
            let mut copy_parts = None;
            let mut post_map = None;
            {
                let state = self.tracery_detection.entry(instance_key).or_default();
                state.ensure(device, detect_w, detect_h);
                detection_view = state.view.clone();
                detection_rgba = state.poll_latest(device).map(<[u8]>::to_vec);
                if !state.busy()
                    && let Some(ctx) = self.batch_ctx.clone()
                    && let Some(arm) = state.prepare_map_after_submit()
                {
                    copy_parts = state.copy_parts();
                    post_map = Some((ctx, arm));
                }
            }
            if let Some(view) = detection_view.as_ref() {
                self.encode_pass(
                    device,
                    encoder,
                    (canonical, false, detect_format),
                    &ud,
                    targets.input,
                    view,
                    None,
                    None,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
                if let (Some((texture, buffer)), Some((ctx, arm_map))) =
                    (copy_parts.as_ref(), post_map)
                {
                    encoder.copy_texture_to_buffer(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyBufferInfo {
                            buffer,
                            layout: wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(detect_w * 4),
                                rows_per_image: Some(detect_h),
                            },
                        },
                        wgpu::Extent3d {
                            width: detect_w,
                            height: detect_h,
                            depth_or_array_layers: 1,
                        },
                    );
                    // WebGPU rejects a submission using a buffer whose map is already
                    // pending, so the request is armed only after the copy submission.
                    ctx.after_next_submit(arm_map);
                }
            }
        }

        let mut overlay_points = collect_manual_tracery_points(params, width, height);
        if detect_enabled && let Some(data) = detection_rgba.as_deref() {
            let threshold_raw = params.float_or("threshold", 50.0);
            let threshold01 = if threshold_raw > 1.0 {
                threshold_raw / 100.0
            } else {
                threshold_raw
            }
            .clamp(0.0, 1.0);
            let strength: Vec<u8> = data.as_chunks::<4>().0.iter().map(|px| px[0]).collect();
            let regions = tracery_detect_regions(
                &strength,
                detect_w as usize,
                detect_h as usize,
                threshold01,
                tracery_min_area(detect_w, detect_h),
                24,
            );
            let label_mode = tracery_option(params, "labelMode", 0);
            let first_index = overlay_points.len();
            overlay_points.extend(tracery_points_from_regions(
                &regions,
                detect_w,
                detect_h,
                width,
                height,
                label_mode,
                first_index,
            ));
        }
        overlay_points.truncate(TRACERY_MAX_POINTS);

        // Point and label data are queue-written before the batched submit. A shared
        // texture would therefore let a later Tracery run overwrite an earlier overlay in
        // the same frame, so every run owns its data texture until its pass is encoded.
        let mut data_texture = TraceryDataTexture::new(device);
        data_texture.write(queue, params, &overlay_points);
        let data_view = data_texture.view.clone();

        let mut u1 = u0;
        u1.pass = 1;
        self.encode_pass(
            device,
            encoder,
            (canonical, false, self.format),
            &u1,
            targets.input,
            targets.output,
            detection_view.as_ref(),
            Some(&data_view),
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        Ok(())
    }
}

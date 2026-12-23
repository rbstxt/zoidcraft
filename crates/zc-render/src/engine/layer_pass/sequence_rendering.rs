use super::*;

/// Zoidium `camera-plus/shared-camera.js:3-15`: shutter sample offset for shared-camera
/// motion blur (`direction`: `0 = auto/centered`, `1 = previous`, `2 = next`).
pub(super) fn shared_shutter_offset(sample: u32, count: u32, shutter: f64, direction: i32) -> f64 {
    if count <= 1 || !shutter.is_finite() {
        return 0.0;
    }
    let start = match direction {
        1 => -shutter,
        2 => 0.0,
        _ => -0.5 * shutter,
    };
    start + (f64::from(sample) / f64::from(count)) * shutter
}

impl ProjectRenderEngine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_sequence(
        &mut self,
        project: &Project,
        sequence: &Sequence,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
        overrides: Option<&RenderOverrides>,
        transparent_background: bool,
    ) -> Result<RenderTarget, RenderError> {
        let fps = sequence
            .exact_fps
            .filter(|f| f.is_finite() && *f > 0.0)
            .unwrap_or_else(|| f64::from(sequence.fps.max(1)));
        let empty_props = BTreeMap::new();
        let controls_cache = RefCell::new(BTreeMap::new());
        let expr_stack = RefCell::new(HashSet::new());
        let base_env = EvalEnv {
            frame,
            abs_frame: frame,
            time: frame / fps,
            fps,
            sequence_resolution: sequence.resolution,
            project,
            sequence,
            plugins,
            controls: &controls_cache,
            parent_props: &empty_props,
            active_clip_id: None,
            active_layer_id: None,
            active_object_id: None,
            active_effect_id: None,
            active_property_id: None,
            expr_stack: &expr_stack,
            cut: [0.0; 2],
        };

        let editing_active = overrides
            .is_some_and(|o| o.editing_camera.is_some() && o.editing_camera_clip_id.is_some());
        if sequence.motion_blur.enabled && !editing_active {
            let camera_plus_enabled = plugins.is_enabled("camera-plus");
            let has_shared_camera = camera_plus_enabled
                && sequence.video_tracks.iter().any(|t| {
                    t.is_3d
                        || t.clips
                            .iter()
                            .any(|c| matches!(c.layer.kind, LayerKind::CameraLayer { .. }))
                });
            let raw_samples = eval_f64(&sequence.motion_blur.samples, &base_env);
            let samples = if raw_samples.is_finite() {
                if has_shared_camera {
                    raw_samples.floor().clamp(1.0, 128.0) as u32
                } else {
                    raw_samples.round().clamp(1.0, 128.0) as u32
                }
            } else {
                1
            };
            let raw_shutter = eval_f64(&sequence.motion_blur.shutter, &base_env);
            let shutter_base = if raw_shutter.is_finite() {
                raw_shutter.clamp(0.0, 2.0)
            } else {
                0.0
            };
            let raw_sensitivity = if camera_plus_enabled {
                let s = eval_f64(&sequence.motion_blur.sensitivity, &base_env);
                if s.is_finite() {
                    s.clamp(0.0, 200.0)
                } else {
                    100.0
                }
            } else {
                100.0
            };
            let direction = if camera_plus_enabled {
                let d = eval_f64(&sequence.motion_blur.track_frame, &base_env);
                if d.is_finite() { d.round() as i32 } else { 0 }
            } else {
                0
            };
            let effective_shutter = shutter_base * raw_sensitivity * 0.01;
            let use_shared_shutter =
                has_shared_camera || direction != 0 || (raw_sensitivity - 100.0).abs() > 1e-6;
            if samples > 1 && effective_shutter > 1e-6 {
                let accum = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba16Float,
                )?;
                for i in 0..samples {
                    let sample_offset = if use_shared_shutter {
                        shared_shutter_offset(i, samples, effective_shutter, direction)
                    } else {
                        let frac = ((f64::from(i) + 0.5) / f64::from(samples)) - 0.5;
                        frac * effective_shutter
                    };
                    let sample_target = self.render_sequence_single(
                        project,
                        sequence,
                        plugins,
                        frame,
                        sample_offset,
                        camera_plus_enabled,
                        width,
                        height,
                        visited_comps,
                        visited_tracks,
                        comp_depth,
                        overrides,
                        transparent_background,
                    )?;
                    self.compositor.accumulate_motion_blur_sample(
                        &self.ctx,
                        &sample_target.view,
                        &accum,
                        samples,
                        i == 0,
                    );
                    self.targets.release(sample_target);
                }
                let resolved = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                self.compositor.blit(&self.ctx, &accum.view, &resolved);
                self.targets.release(accum);
                return Ok(resolved);
            }
        }

        self.render_sequence_single(
            project,
            sequence,
            plugins,
            frame,
            0.0,
            false,
            width,
            height,
            visited_comps,
            visited_tracks,
            comp_depth,
            overrides,
            transparent_background,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_sequence_single(
        &mut self,
        project: &Project,
        sequence: &Sequence,
        plugins: &PluginRegistry,
        base_frame: f64,
        sample_offset: f64,
        per_layer_mb: bool,
        width: u32,
        height: u32,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
        overrides: Option<&RenderOverrides>,
        transparent_background: bool,
    ) -> Result<RenderTarget, RenderError> {
        let eval_frame = base_frame + sample_offset;
        let fps = sequence
            .exact_fps
            .filter(|f| f.is_finite() && *f > 0.0)
            .unwrap_or_else(|| f64::from(sequence.fps.max(1)));
        let controls = RefCell::new(BTreeMap::new());
        let expr_stack = RefCell::new(HashSet::new());
        // Pre-populate sequence controls lazily (supports forward references & cycle detection).
        evaluate_sequence_controls_into(
            sequence,
            eval_frame,
            fps,
            project,
            plugins,
            &controls,
            &expr_stack,
        );

        let mut canvas =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        // P6 P0 & P9 P0: Nested compositions (`comp_depth > 0`) and transparent alpha exports
        // must clear to transparent `[0, 0, 0, 0]` instead of `sequence.background_color`.
        if comp_depth > 0 || transparent_background {
            self.compositor
                .clear_target(&self.ctx, &canvas, wgpu::Color::TRANSPARENT);
        } else {
            let bg = sequence.background_color;
            let bg_a = f64::from(bg[3].clamp(0.0, 1.0));
            self.compositor.clear_target(
                &self.ctx,
                &canvas,
                wgpu::Color {
                    r: f64::from(bg[0].clamp(0.0, 1.0)) * bg_a,
                    g: f64::from(bg[1].clamp(0.0, 1.0)) * bg_a,
                    b: f64::from(bg[2].clamp(0.0, 1.0)) * bg_a,
                    a: bg_a,
                },
            );
        }

        // Cache active Camera+ `LayerKind::CameraLayer` (type 9) by sample time so layers with
        // different per-layer `motion_blur_amount` (including `0`) sample the shared camera at
        // their own offset without redundant evaluations.
        let mut shared_camera_cache: HashMap<u64, Option<CameraParams>> = HashMap::new();
        let mut resolve_shared_camera = |at_frame: f64| -> Option<CameraParams> {
            *shared_camera_cache
                .entry(at_frame.to_bits())
                .or_insert_with(|| {
                    evaluate_active_camera_layer(
                        project,
                        sequence,
                        plugins,
                        base_frame,
                        at_frame,
                        fps,
                        width,
                        height,
                        &controls,
                        &expr_stack,
                    )
                })
        };

        // P9 P1-9: Solo state checks `t.solo` regardless of `enabled` (matching Zoidium).
        let any_solo = sequence.video_tracks.iter().any(|t| t.solo);

        // Editing Camera mode (`C`): isolate the selected 3D Scene clip directly as a raw 3D
        // viewport (with editor grid & selection AABB) — never applying clip effects, masks,
        // 2D transforms, or adjustment/other tracks over the editing camera view.
        if comp_depth == 0
            && let Some(ov) = overrides
            && !ov.is_scene_camera_override
            && let (Some(target_clip_id), Some(cam)) =
                (ov.editing_camera_clip_id, ov.editing_camera)
        {
            for track in &sequence.video_tracks {
                if let Some(clip) = track.clips.iter().find(|c| {
                    c.id == target_clip_id
                        && c.length > 0.0
                        && base_frame >= c.start
                        && base_frame < c.start + c.length
                }) {
                    let local_frame = eval_frame - clip.start;
                    let empty_props = BTreeMap::new();
                    let raw_time =
                        eval_clip_time_curve_raw(&clip.time_curve, local_frame, fps, clip.cut());
                    let time_env = EvalEnv {
                        frame: local_frame,
                        abs_frame: eval_frame,
                        time: raw_time,
                        fps,
                        sequence_resolution: sequence.resolution,
                        project,
                        sequence,
                        plugins,
                        controls: &controls,
                        parent_props: &empty_props,
                        active_clip_id: Some(clip.id),
                        cut: clip.cut(),
                        active_layer_id: Some(clip.layer.id),
                        active_object_id: None,
                        active_effect_id: None,
                        active_property_id: Some(format!("prop:clip:{}:time", clip.id)),
                        expr_stack: &expr_stack,
                    };
                    let clip_time = eval_clip_time_with_env(&clip.time_curve, &time_env);
                    let clip_env = EvalEnv {
                        frame: local_frame,
                        abs_frame: eval_frame,
                        time: clip_time,
                        fps,
                        sequence_resolution: sequence.resolution,
                        project,
                        sequence,
                        plugins,
                        controls: &controls,
                        parent_props: &empty_props,
                        active_clip_id: Some(clip.id),
                        cut: clip.cut(),
                        active_layer_id: Some(clip.layer.id),
                        active_object_id: None,
                        active_effect_id: None,
                        active_property_id: None,
                        expr_stack: &expr_stack,
                    };
                    let scene_override = Scene3DOverride {
                        editing_camera: cam,
                        selected_object_ids: &ov.selected_object_ids,
                        show_editor_overlays: true,
                    };
                    let layer_env = clip_env.with_layer(clip.layer.id);
                    if let Some(raw_3d) = self.render_layer_content(
                        &canvas,
                        &clip.layer,
                        &layer_env,
                        width,
                        height,
                        visited_comps,
                        visited_tracks,
                        comp_depth,
                        None,
                        Some(&scene_override),
                    )? {
                        self.targets.release(canvas);
                        return Ok(raw_3d);
                    }
                    return Ok(canvas);
                }
            }
        }

        // Identify tracks consumed as Track Mattes so they are rendered only offscreen as mattes
        // and not composited directly onto the main canvas.
        let consumed_matte_tracks = collect_consumed_matte_tracks(
            sequence,
            sequence.video_tracks.len(),
            base_frame,
            any_solo,
        );

        // Spec 03 §7.3: render video tracks strictly bottom-to-top (0 -> N - 1).
        for (track_idx, track) in sequence.video_tracks.iter().enumerate() {
            if !track.enabled
                || (any_solo && !track.solo)
                || consumed_matte_tracks.contains(&track_idx)
            {
                continue;
            }
            for clip in &track.clips {
                if clip.length <= 0.0
                    || base_frame < clip.start
                    || base_frame >= clip.start + clip.length
                    || matches!(clip.layer.kind, LayerKind::CameraLayer { .. })
                {
                    continue;
                }
                let empty_props = BTreeMap::new();
                let cut = clip.cut();
                // Per-layer `motion_blur_amount` scales the shutter offset for both the layer
                // itself and its shared camera (matching Zoidium `shared-camera.js:409-417`).
                let layer_offset = if per_layer_mb
                    && sample_offset.abs() > 1e-12
                    && let Some(p3d) = sequence.layer_3d_props.get(&clip.layer.id)
                {
                    let base_local = base_frame - clip.start;
                    let base_time =
                        eval_clip_time_curve_raw(&clip.time_curve, base_local, fps, cut);
                    let amount_env = EvalEnv {
                        frame: base_local,
                        abs_frame: base_frame,
                        time: base_time,
                        fps,
                        sequence_resolution: sequence.resolution,
                        project,
                        sequence,
                        plugins,
                        controls: &controls,
                        parent_props: &empty_props,
                        active_clip_id: Some(clip.id),
                        active_layer_id: Some(clip.layer.id),
                        active_object_id: None,
                        active_effect_id: None,
                        active_property_id: Some(format!(
                            "prop:layer:{}:motionBlurAmount",
                            clip.layer.id
                        )),
                        expr_stack: &expr_stack,
                        cut,
                    };
                    let amount = eval_f64(&p3d.motion_blur_amount, &amount_env);
                    if amount.is_finite() {
                        sample_offset * amount
                    } else {
                        0.0
                    }
                } else {
                    sample_offset
                };
                let layer_eval_frame = base_frame + layer_offset;
                let layer_shared_camera = resolve_shared_camera(layer_eval_frame);
                // P7 P1-7: Unclamped local_frame preserves true motion-blur velocity across boundaries.
                let local_frame = layer_eval_frame - clip.start;
                // P7 P0-8: Pass pre-expression keyframed time to clip `time` expression.
                let raw_time = eval_clip_time_curve_raw(&clip.time_curve, local_frame, fps, cut);
                let time_env = EvalEnv {
                    frame: local_frame,
                    abs_frame: layer_eval_frame,
                    time: raw_time,
                    fps,
                    sequence_resolution: sequence.resolution,
                    project,
                    sequence,
                    plugins,
                    controls: &controls,
                    parent_props: &empty_props,
                    active_clip_id: Some(clip.id),
                    cut,
                    active_layer_id: Some(clip.layer.id),
                    active_object_id: None,
                    active_effect_id: None,
                    active_property_id: Some(format!("prop:clip:{}:time", clip.id)),
                    expr_stack: &expr_stack,
                };
                let clip_time = eval_clip_time_with_env(&clip.time_curve, &time_env);
                let clip_env = EvalEnv {
                    frame: local_frame,
                    abs_frame: layer_eval_frame,
                    time: clip_time,
                    fps,
                    sequence_resolution: sequence.resolution,
                    project,
                    sequence,
                    plugins,
                    controls: &controls,
                    parent_props: &empty_props,
                    active_clip_id: Some(clip.id),
                    cut,
                    active_layer_id: Some(clip.layer.id),
                    active_object_id: None,
                    active_effect_id: None,
                    active_property_id: None,
                    expr_stack: &expr_stack,
                };

                let scene_override = overrides.and_then(|ov| {
                    let cam = ov.editing_camera?;
                    let clip_matches = ov
                        .editing_camera_clip_id
                        .is_some_and(|target_id| target_id == clip.id);
                    clip_matches.then_some(Scene3DOverride {
                        editing_camera: cam,
                        selected_object_ids: &ov.selected_object_ids,
                        show_editor_overlays: !ov.is_scene_camera_override,
                    })
                });

                let cpu_clip_started = (comp_depth == 0 && self.active_render_times.is_some())
                    .then(RenderInstant::now);
                let gpu_clip_query = if comp_depth == 0 {
                    self.start_gpu_render_span(clip.id.to_string(), track.id.to_string())
                } else {
                    None
                };
                let matte_bundle = if let Some((matte_mode, matte_idx)) =
                    resolve_track_matte_spec(sequence, track, clip, track_idx)
                {
                    match self.render_track_as_matte(
                        project,
                        sequence,
                        plugins,
                        matte_idx,
                        base_frame,
                        layer_eval_frame,
                        fps,
                        width,
                        height,
                        &controls,
                        &expr_stack,
                        visited_comps,
                        visited_tracks,
                        comp_depth,
                        layer_shared_camera,
                        0,
                    ) {
                        Ok(opt) => opt.map(|t| (t, matte_mode)),
                        Err(err) => {
                            self.targets.release(canvas);
                            return Err(err);
                        }
                    }
                } else {
                    None
                };

                let comp_res = self.render_and_composite_layer(
                    canvas,
                    &clip.layer,
                    Some(&clip.time_curve),
                    &clip_env,
                    width,
                    height,
                    visited_comps,
                    visited_tracks,
                    comp_depth,
                    Some(track_idx),
                    track.is_3d,
                    transparent_background,
                    layer_shared_camera,
                    0,
                    scene_override.as_ref(),
                    matte_bundle.as_ref().map(|(t, m)| (t, *m)),
                );
                if let Some((matte_target, _)) = matte_bundle {
                    self.targets.release(matte_target);
                }
                canvas = comp_res?;
                if let Some(started) = cpu_clip_started
                    && let Some(report) = self.active_render_times.as_mut()
                {
                    let millis = started.elapsed().as_secs_f32() * 1000.0;
                    *report.clips.entry(clip.id.to_string()).or_default() += millis;
                    *report.tracks.entry(track.id.to_string()).or_default() += millis;
                }
                if let Some(start_query) = gpu_clip_query {
                    self.end_gpu_render_span(start_query);
                }
            }
        }

        Ok(canvas)
    }

    /// Re-renders only lower video tracks (`tracks[0..track_limit]`) at `eval_frame` into a fresh
    /// target so temporal effects on an Adjustment layer sample real animated lower tracks at
    /// neighbor frames instead of reusing the frozen current-frame backdrop.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_sequence_prefix_tracks(
        &mut self,
        project: &Project,
        sequence: &Sequence,
        plugins: &PluginRegistry,
        eval_frame: f64,
        track_limit: usize,
        width: u32,
        height: u32,
        visited_comps: &mut Vec<Uuid>,
        visited_tracks: &mut Vec<Uuid>,
        comp_depth: usize,
        temporal_depth: usize,
        transparent_background: bool,
    ) -> Result<RenderTarget, RenderError> {
        let fps = sequence
            .exact_fps
            .filter(|f| f.is_finite() && *f > 0.0)
            .unwrap_or_else(|| f64::from(sequence.fps.max(1)));
        let controls = RefCell::new(BTreeMap::new());
        let expr_stack = RefCell::new(HashSet::new());
        evaluate_sequence_controls_into(
            sequence,
            eval_frame,
            fps,
            project,
            plugins,
            &controls,
            &expr_stack,
        );

        let mut canvas =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        if comp_depth > 0 || transparent_background {
            self.compositor
                .clear_target(&self.ctx, &canvas, wgpu::Color::TRANSPARENT);
        } else {
            let bg = sequence.background_color;
            let bg_a = f64::from(bg[3].clamp(0.0, 1.0));
            self.compositor.clear_target(
                &self.ctx,
                &canvas,
                wgpu::Color {
                    r: f64::from(bg[0].clamp(0.0, 1.0)) * bg_a,
                    g: f64::from(bg[1].clamp(0.0, 1.0)) * bg_a,
                    b: f64::from(bg[2].clamp(0.0, 1.0)) * bg_a,
                    a: bg_a,
                },
            );
        }

        let shared_camera = evaluate_active_camera_layer(
            project,
            sequence,
            plugins,
            eval_frame,
            eval_frame,
            fps,
            width,
            height,
            &controls,
            &expr_stack,
        );
        let any_solo = sequence.video_tracks.iter().any(|t| t.solo);
        let limit = track_limit.min(sequence.video_tracks.len());
        let consumed_matte_tracks =
            collect_consumed_matte_tracks(sequence, limit, eval_frame, any_solo);

        for (track_idx, track) in sequence.video_tracks[..limit].iter().enumerate() {
            if !track.enabled
                || (any_solo && !track.solo)
                || consumed_matte_tracks.contains(&track_idx)
            {
                continue;
            }
            for clip in &track.clips {
                if clip.length <= 0.0
                    || eval_frame < clip.start
                    || eval_frame >= clip.start + clip.length
                {
                    continue;
                }
                let local_frame = eval_frame - clip.start;
                let empty_props = BTreeMap::new();
                let raw_time =
                    eval_clip_time_curve_raw(&clip.time_curve, local_frame, fps, clip.cut());
                let time_env = EvalEnv {
                    frame: local_frame,
                    abs_frame: eval_frame,
                    time: raw_time,
                    fps,
                    sequence_resolution: sequence.resolution,
                    project,
                    sequence,
                    plugins,
                    controls: &controls,
                    parent_props: &empty_props,
                    active_clip_id: Some(clip.id),
                    cut: clip.cut(),
                    active_layer_id: Some(clip.layer.id),
                    active_object_id: None,
                    active_effect_id: None,
                    active_property_id: Some(format!("prop:clip:{}:time", clip.id)),
                    expr_stack: &expr_stack,
                };
                let clip_time = eval_clip_time_with_env(&clip.time_curve, &time_env);
                let clip_env = EvalEnv {
                    frame: local_frame,
                    abs_frame: eval_frame,
                    time: clip_time,
                    fps,
                    sequence_resolution: sequence.resolution,
                    project,
                    sequence,
                    plugins,
                    controls: &controls,
                    parent_props: &empty_props,
                    active_clip_id: Some(clip.id),
                    cut: clip.cut(),
                    active_layer_id: Some(clip.layer.id),
                    active_object_id: None,
                    active_effect_id: None,
                    active_property_id: None,
                    expr_stack: &expr_stack,
                };

                let matte_bundle = if let Some((matte_mode, matte_idx)) =
                    resolve_track_matte_spec(sequence, track, clip, track_idx)
                {
                    match self.render_track_as_matte(
                        project,
                        sequence,
                        plugins,
                        matte_idx,
                        eval_frame,
                        eval_frame,
                        fps,
                        width,
                        height,
                        &controls,
                        &expr_stack,
                        visited_comps,
                        visited_tracks,
                        comp_depth,
                        shared_camera,
                        temporal_depth,
                    ) {
                        Ok(opt) => opt.map(|t| (t, matte_mode)),
                        Err(err) => {
                            self.targets.release(canvas);
                            return Err(err);
                        }
                    }
                } else {
                    None
                };

                let comp_res = self.render_and_composite_layer(
                    canvas,
                    &clip.layer,
                    Some(&clip.time_curve),
                    &clip_env,
                    width,
                    height,
                    visited_comps,
                    visited_tracks,
                    comp_depth,
                    Some(track_idx),
                    track.is_3d,
                    transparent_background,
                    shared_camera,
                    temporal_depth,
                    None,
                    matte_bundle.as_ref().map(|(t, m)| (t, *m)),
                );
                if let Some((matte_target, _)) = matte_bundle {
                    self.targets.release(matte_target);
                }
                canvas = comp_res?;
            }
        }
        Ok(canvas)
    }
}

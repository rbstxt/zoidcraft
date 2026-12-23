use super::*;

impl ProjectRenderEngine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_builtin_effect(
        &mut self,
        source: RenderTarget,
        effect_id: &str,
        param_tracks: &BTreeMap<String, PropertyTrack>,
        preserved: &BTreeMap<String, serde_json::Value>,
        env: &EvalEnv<'_>,
        mut temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
    ) -> Result<RenderTarget, RenderError> {
        let canonical_id = crate::effects::canonical_effect_id(effect_id);
        let width = source.width;
        let height = source.height;
        let mut reg_params = RegEffectParams::new(
            [width as f32, height as f32],
            env.time as f32,
            env.clock_frame() as f32,
        );
        reg_params.set(
            "_absTime",
            RegParamValue::Float((env.abs_frame / env.fps.max(1.0)) as f32),
        );
        if canonical_id == "beam"
            && param_tracks
                .get("time")
                .and_then(|t| t.expression.as_deref())
                .is_some()
        {
            reg_params.set("_timeIsSeconds", RegParamValue::Bool(true));
        }
        reg_params.set(
            "_sequenceResolution",
            RegParamValue::Vec2([
                env.sequence_resolution[0].max(1) as f32,
                env.sequence_resolution[1].max(1) as f32,
            ]),
        );
        let mut aux_tex: Option<Arc<RenderTarget>> = None;
        let mut source_image_asset: Option<String> = None;

        for (name, track) in param_tracks {
            let val = eval_property_track(track, env);
            match val {
                PropertyValue::Number(v) => {
                    reg_params.set(name.clone(), RegParamValue::Float(v as f32));
                }
                PropertyValue::Vec2(v) => {
                    reg_params.set(
                        name.clone(),
                        RegParamValue::Vec2([v[0] as f32, v[1] as f32]),
                    );
                }
                PropertyValue::Vec3(v) | PropertyValue::Color(v) => {
                    reg_params.set(
                        name.clone(),
                        RegParamValue::Vec3([v[0] as f32, v[1] as f32, v[2] as f32]),
                    );
                }
                PropertyValue::Vec4(v) | PropertyValue::ColorRgba(v) => {
                    reg_params.set(
                        name.clone(),
                        RegParamValue::Vec4([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]),
                    );
                }
                PropertyValue::Option(v) => {
                    reg_params.set(name.clone(), RegParamValue::Int(v as i32));
                }
                PropertyValue::Bool(v) => {
                    reg_params.set(name.clone(), RegParamValue::Bool(v));
                }
                PropertyValue::Text(s) | PropertyValue::List(s) | PropertyValue::Shader(s) => {
                    if effect_id == "colorcurves" && name == "curves" {
                        let lut =
                            bake_color_curves_lut_rgba8(&serde_json::Value::String(s.clone()));
                        reg_params.set("lut", RegParamValue::Lut1D(lut));
                    }
                    if name == "sourceImage" && !s.is_empty() {
                        source_image_asset = Some(s.clone());
                    }
                    reg_params.set(name.clone(), RegParamValue::String(s));
                }
                PropertyValue::Gradient(stops) => {
                    let shader_stops: Vec<ShaderGradientStop> = if stops.is_empty() {
                        vec![ShaderGradientStop::new(0.0, [1.0, 1.0, 1.0, 1.0])]
                    } else {
                        stops
                            .iter()
                            .map(|s| {
                                ShaderGradientStop::new(s.position as f32, parse_css_rgba(&s.color))
                            })
                            .collect()
                    };
                    let raw = bake_gradient_rgba8(&GradientSpec {
                        stops: shader_stops,
                        ..GradientSpec::default()
                    });
                    let lut: Vec<[u8; 4]> = raw.as_chunks::<4>().0.to_vec();
                    reg_params.set(name.clone(), RegParamValue::Lut1D(lut));
                }
                PropertyValue::Curve(curve_json) => {
                    let lut = bake_color_curves_lut_rgba8(&curve_json);
                    reg_params.set("lut", RegParamValue::Lut1D(lut));
                }
                PropertyValue::Asset(Some(asset_id)) => {
                    if name == "sourceImage" {
                        source_image_asset = Some(asset_id.clone());
                    }
                    if effect_id == "cubelut" || canonical_id == "magiclooks" {
                        if let Some(record) = env.project.assets.get(&asset_id)
                            && let Some(parsed) = self.get_or_parse_cube_lut(record)
                        {
                            reg_params.set("lut", parsed.lut.clone());
                            reg_params.set("domainMin", RegParamValue::Vec3(parsed.domain_min));
                            reg_params.set("domainMax", RegParamValue::Vec3(parsed.domain_max));
                        }
                    } else if aux_tex.is_none() {
                        // P4 P0-9: `displacementmap` and `layerinputdisplacement` expect straight
                        // (unpremultiplied) RGB vectors so semi-transparent map texels are not corrupted.
                        let premultiply = !matches!(
                            canonical_id,
                            "displacementmap" | "layerinputdisplacement" | "timedisplacement"
                        );
                        aux_tex =
                            self.ensure_image_asset_texture(env.project, &asset_id, premultiply);
                    }
                }
                PropertyValue::Json(v) => {
                    // Preserve JSON params (`looksInstances`, `chainOrder`, `curves`, `graph`) as String.
                    if effect_id == "colorcurves" && name == "curves" {
                        let lut = bake_color_curves_lut_rgba8(&v);
                        reg_params.set("lut", RegParamValue::Lut1D(lut));
                    }
                    let encoded = match v {
                        serde_json::Value::String(s) => s,
                        other => serde_json::to_string(&other).unwrap_or_default(),
                    };
                    reg_params.set(name.clone(), RegParamValue::String(encoded));
                }
                PropertyValue::Asset(None) => {}
            }
        }

        // Also surface JSON/String metadata stored in `fx.preserved` (`looksInstances`, `chainOrder`, `graph`, `curves`, `sourceImage`).
        for key in [
            "looksInstances",
            "chainOrder",
            "graph",
            "curves",
            "sourceImage",
        ] {
            if !reg_params.values.contains_key(key)
                && let Some(v) = preserved.get(key)
            {
                let encoded = match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => serde_json::to_string(other).unwrap_or_default(),
                };
                if key == "sourceImage" && source_image_asset.is_none() && !encoded.is_empty() {
                    source_image_asset = Some(encoded.clone());
                }
                reg_params.set(key.to_owned(), RegParamValue::String(encoded));
            }
        }

        // Wave 2D B4: `nodeeffect` (`node-effect`) -> compile graph via `compile_node_effect_to_glsl`
        // and execute via the cached CustomShader pipeline!
        if matches!(effect_id, "nodeeffect" | "node-effect") {
            return self.apply_node_effect(source, param_tracks, preserved, env, temporal_ctx);
        }

        // Wave 2D B4: Magic Looks (`looks` / `magiclooks` / `magic-looks`) with `.cube` LUT resolution
        // and explicit `apply_magic_looks_chain` dispatch when `looksInstances` is non-empty.
        if canonical_id == "magiclooks" {
            if !reg_params.values.contains_key("lut")
                && let Some(json_str) = reg_params.string("looksInstances")
                && let Ok(serde_json::Value::Array(items)) =
                    serde_json::from_str::<serde_json::Value>(json_str)
            {
                'lut_search: for item in &items {
                    for candidate in [
                        item.get("lutAsset"),
                        item.get("lut"),
                        item.get("cubeLut"),
                        item.get("params").and_then(|p| p.get("lutAsset")),
                        item.get("params").and_then(|p| p.get("lut")),
                    ] {
                        if let Some(asset_id) = candidate.and_then(serde_json::Value::as_str)
                            && let Some(record) = env.project.assets.get(asset_id)
                            && let Some(parsed) = self.get_or_parse_cube_lut(record)
                        {
                            reg_params.set("lut", parsed.lut.clone());
                            reg_params.set("domainMin", RegParamValue::Vec3(parsed.domain_min));
                            reg_params.set("domainMax", RegParamValue::Vec3(parsed.domain_max));
                            break 'lut_search;
                        }
                    }
                }
            }
            let has_instances = reg_params.string("looksInstances").is_some_and(|s| {
                let t = s.trim();
                !t.is_empty() && t != "[]" && t != "null"
            });
            if has_instances {
                let dst = self.targets.acquire(
                    &self.ctx,
                    width,
                    height,
                    wgpu::TextureFormat::Rgba8Unorm,
                )?;
                let mut encoder = self.ctx.encoder();
                let targets = EffectTargets {
                    input: &source.view,
                    output: &dst.view,
                    aux: aux_tex.as_deref().map(|t| &t.view),
                    aux2: None,
                };
                match self.effects.apply_magic_looks_chain(
                    &self.ctx.device,
                    &self.ctx.queue,
                    &mut encoder,
                    &reg_params,
                    &targets,
                    width,
                    height,
                ) {
                    Ok(()) => {
                        drop(encoder);
                        self.targets.release(source);
                        return Ok(dst);
                    }
                    Err(err) => {
                        self.targets.release(dst);
                        self.targets.release(source);
                        return Err(RenderError::Effect(err.to_string()));
                    }
                }
            }
        }

        // P6 P1: Scale built-in CM3 `"mask"` effect pixel parameters (`position`, `size`)
        // by preview resolution ratio `(width / seq_w, height / seq_h)`.
        if effect_id == "mask" {
            let seq_w = env.sequence_resolution[0].max(1) as f32;
            let seq_h = env.sequence_resolution[1].max(1) as f32;
            let sx = (width as f32) / seq_w;
            let sy = (height as f32) / seq_h;
            let pos = reg_params.vec2_or("position", [0.0, 0.0]);
            let sz = reg_params.vec2_or("size", [250.0, 250.0]);
            reg_params.set("position", RegParamValue::Vec2([pos[0] * sx, pos[1] * sy]));
            reg_params.set("size", RegParamValue::Vec2([sz[0] * sx, sz[1] * sy]));
        }

        // Wave 2D B2: `layer-input` plugin effect composites another track's capture OR `sourceImage` asset onto `source`.
        if matches!(effect_id, "layer-input" | "layerinput") {
            return self.apply_layer_input_effect(
                source,
                &reg_params,
                &source_image_asset,
                &aux_tex,
                env,
                width,
                height,
                temporal_ctx,
            );
        }

        // Wave 2D B2: `layerinputdisplacement` (`layer-input-displacement`) renders track/image source as `aux`.
        if canonical_id == "layerinputdisplacement" {
            return self.apply_layer_input_displacement_effect(
                source,
                &reg_params,
                &source_image_asset,
                &aux_tex,
                env,
                width,
                height,
                temporal_ctx,
            );
        }

        // Wave 2D B3: `timedisplacement` multi-slice temporal sampler guided by track/image map!
        if canonical_id == "timedisplacement"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_time_displacement_effect(
                source,
                &reg_params,
                &source_image_asset,
                &aux_tex,
                env,
                width,
                height,
                tctx,
            );
        }

        // Wave 2D B3: `ccwidetime` multi-frame forward/backward HDR (`Rgba16Float`) tap accumulator!
        // Accumulating in 16-bit float eliminates 8-bit quantization across many taps and properly
        // averages instead of blowing out white when `nativeMotionBlur` is enabled.
        if canonical_id == "ccwidetime"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_cc_wide_time_effect(source, &reg_params, env, width, height, tctx);
        }

        // Wave 2D B3: `timedifference` renders offset frame as `aux` into `timedifference` shader!
        if canonical_id == "timedifference"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_time_difference_effect(
                source,
                &reg_params,
                env,
                width,
                height,
                tctx,
            );
        }

        // Wave 2D B4: `vhs` multi-frame exponential persistence trail (`2 + round(persistence * 8)` taps, decay 0.6).
        if canonical_id == "vhs"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
            && reg_params.float_or("persistence", 0.35) > 0.0
            && env.clock_frame() >= 1.0
        {
            return self.apply_vhs_effect(source, effect_id, &reg_params, env, width, height, tctx);
        }

        // Zoidium Datamosh samples `-d, -2d, ...` inside the current I-frame
        // segment. Motion matching accumulates those pairwise displacements;
        // analytic looks use only the earliest sample as their anchor.
        if canonical_id == "datamosh"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_datamosh_effect(
                source,
                effect_id,
                &reg_params,
                &aux_tex,
                env,
                width,
                height,
                tctx,
            );
        }

        // P4 P0-2 + Wave 2D B4: Temporal `timeoffset` effect honoring `units` (`0 = frames`, `1 = seconds`).
        if effect_id == "timeoffset"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_time_offset_effect(source, &reg_params, env, width, height, tctx);
        }

        // P4 P0-2 + P7 P0: Temporal `posterizetime` / `posterizetime-legacy` effect.
        if matches!(effect_id, "posterizetime" | "posterizetime-legacy")
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_posterize_time_effect(source, &reg_params, env, width, height, tctx);
        }

        // Wave 2D B4: Temporal `timeremap` honoring both Zoidium (`remap`, `mode`, `sourceTime`, `speed`, `blend`)
        // and legacy (`time`, `frameBlending`), integrating animated `speed` curves across `[0..frame]`,
        // and blending fractional frames via `effects.run_frame_mix` (NOT `SrcOver`!).
        if matches!(effect_id, "timeremap" | "time-remap")
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_time_remap_effect(
                source,
                param_tracks,
                &reg_params,
                env,
                width,
                height,
                tctx,
            );
        }

        // Wave 2D B4: `echo` & `echo-legacy` (newest-on-top oldest->newest loop for CompositeInFront/over,
        // and `mode`/`strength`/`threshold`/`wsum`/`finalize` for `echo-legacy`!).
        if canonical_id == "echo"
            && let Some(tctx) = temporal_ctx.as_deref_mut()
        {
            return self.apply_echo_effect(
                source,
                effect_id,
                &reg_params,
                env,
                width,
                height,
                tctx,
            );
        }

        // Wave 2D B4: `smartmotionblur` & `smart-motion-blur-lite` honoring `reconstruction`
        // (Shutter Samples via `run_shutter_accumulate` OR Optical Flow passing `prev`/`next` + `quality` + `analysis`/`analysisFrames`).
        if canonical_id == "smartmotionblur"
            && let Some(tctx) = temporal_ctx
        {
            return self.apply_smart_motion_blur_effect(
                source,
                effect_id,
                canonical_id,
                &reg_params,
                env,
                width,
                height,
                tctx,
            );
        }

        let dst =
            self.targets
                .acquire(&self.ctx, width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        let aux_view = aux_tex.as_deref().map(|t| &t.view);

        let mut encoder = self.ctx.encoder();
        let targets = EffectTargets {
            input: &source.view,
            output: &dst.view,
            aux: aux_view,
            aux2: None,
        };

        let instance_key = env
            .active_effect_id
            .map_or(0, |effect_uuid| effect_uuid.as_u128());
        let run_res = self.effects.run_effect_for_instance(
            &self.ctx.device,
            &self.ctx.queue,
            &mut encoder,
            effect_id,
            &reg_params,
            &targets,
            instance_key,
        );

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
}

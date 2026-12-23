use super::*;

impl ProjectRenderEngine {
    pub(crate) fn apply_custom_glsl_shader(
        &mut self,
        source: RenderTarget,
        frag_shader: &str,
        custom_properties: &[CustomProperty],
        env: &EvalEnv<'_>,
        temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
        enabled_track: Option<&PropertyTrack>,
    ) -> Result<RenderTarget, RenderError> {
        self.apply_custom_glsl_shader_impl(
            source,
            frag_shader,
            custom_properties,
            env,
            temporal_ctx,
            enabled_track,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_custom_glsl_shader_impl(
        &mut self,
        source: RenderTarget,
        frag_shader: &str,
        custom_properties: &[CustomProperty],
        env: &EvalEnv<'_>,
        mut temporal_ctx: Option<&mut TemporalEffectContext<'_>>,
        enabled_track: Option<&PropertyTrack>,
        feedback_override: Option<ShaderFeedbackBinding>,
    ) -> Result<RenderTarget, RenderError> {
        if frag_shader.trim().is_empty() {
            return Ok(source);
        }

        // Rewrite Shader+ `zCurve`/`zCurves` and `zGradientCycle` helper calls with
        // `<Name>_range` / `<Name>_repetitions` uniforms before translation (matching
        // Zoidium `plugins/shader-plus/runtime.js:190-197`).
        let mut curve_names: Vec<String> = Vec::new();
        let mut gradient_names: Vec<String> = Vec::new();
        for cp in custom_properties {
            let shader_kind = cp
                .metadata
                .get("type")
                .and_then(|t| t.get("zoidiumShader"))
                .and_then(|s| s.get("kind"))
                .and_then(serde_json::Value::as_str);
            if shader_kind == Some("curve") || matches!(cp.track.value, PropertyValue::Curve(_)) {
                curve_names.push(fix_property_name(&cp.name));
            }
            if shader_kind == Some("gradient")
                || matches!(cp.track.value, PropertyValue::Gradient(_))
            {
                gradient_names.push(fix_property_name(&cp.name));
            }
        }
        // Build CompileOptions and hash raw shader + curve/gradient binding names + defines
        // BEFORE running GLSL string rewrites so `bind_curve_ranges` / `bind_gradient_cycles`
        // only execute on a pipeline cache miss.
        let compile_opts = build_custom_shader_compile_options(frag_shader, custom_properties, env);
        let mut shader_hash = fnv1a_hash64(frag_shader.as_bytes());
        shader_hash = hash_u64(shader_hash, curve_names.len() as u64);
        for name in &curve_names {
            shader_hash = hash_u64(shader_hash, fnv1a_hash64(name.as_bytes()));
        }
        shader_hash = hash_u64(shader_hash, gradient_names.len() as u64);
        for name in &gradient_names {
            shader_hash = hash_u64(shader_hash, fnv1a_hash64(name.as_bytes()));
        }
        for (k, v) in &compile_opts.defines {
            shader_hash = hash_u64(shader_hash, fnv1a_hash64(k.as_bytes()));
            shader_hash = hash_u64(shader_hash, fnv1a_hash64(v.as_bytes()));
        }

        self.cache_tick = self.cache_tick.wrapping_add(1);
        let tick = self.cache_tick;

        if let Some(entry) = self.custom_pipelines.get_mut(&shader_hash) {
            entry.last_used = tick;
        } else {
            let transformed_source: Cow<'_, str> =
                if curve_names.is_empty() && gradient_names.is_empty() {
                    Cow::Borrowed(frag_shader)
                } else {
                    let mut src = frag_shader.to_owned();
                    if !curve_names.is_empty() {
                        src = zc_shader::bind_curve_ranges(&src, &curve_names);
                    }
                    if !gradient_names.is_empty() {
                        src = zc_shader::bind_gradient_cycles(&src, &gradient_names);
                    }
                    Cow::Owned(src)
                };
            let compiled = match zc_shader::translate_glsl_es100_with_options(
                transformed_source.as_ref(),
                &compile_opts,
            ) {
                Ok(c) => c,
                Err(err) => {
                    self.targets.release(source);
                    return Err(RenderError::Shader(err.to_string()));
                }
            };

            let limits = self.ctx.device.limits();
            if u64::from(compiled.uniform_layout.byte_size) > limits.max_uniform_buffer_binding_size
            {
                self.targets.release(source);
                return Err(RenderError::Shader(format!(
                    "custom shader UBO size {} exceeds device limit {}",
                    compiled.uniform_layout.byte_size, limits.max_uniform_buffer_binding_size
                )));
            }
            let tex_count = compiled.texture_bindings.len() as u32;
            if tex_count > limits.max_sampled_textures_per_shader_stage
                || tex_count > limits.max_samplers_per_shader_stage
            {
                self.targets.release(source);
                return Err(RenderError::Shader(format!(
                    "custom shader texture/sampler count {tex_count} exceeds device stage limits ({}/{})",
                    limits.max_sampled_textures_per_shader_stage,
                    limits.max_samplers_per_shader_stage
                )));
            }

            let mut layout_entries = Vec::new();
            if compiled.uniform_layout.byte_size > 0 {
                layout_entries.push(wgpu::BindGroupLayoutEntry {
                    binding: compiled.uniform_layout.binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(u64::from(
                            compiled.uniform_layout.byte_size,
                        )),
                    },
                    count: None,
                });
            }
            for tb in &compiled.texture_bindings {
                layout_entries.push(wgpu::BindGroupLayoutEntry {
                    binding: tb.texture_binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                });
                layout_entries.push(wgpu::BindGroupLayoutEntry {
                    binding: tb.sampler_binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                });
            }

            if (layout_entries.len() as u32) > limits.max_bindings_per_bind_group {
                self.targets.release(source);
                return Err(RenderError::Shader(format!(
                    "custom shader binding count {} exceeds device limit {}",
                    layout_entries.len(),
                    limits.max_bindings_per_bind_group
                )));
            }

            let scope = self
                .ctx
                .device
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let bind_group_layout =
                self.ctx
                    .device
                    .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("zc-custom-glsl-bgl"),
                        entries: &layout_entries,
                    });
            let pipeline_layout =
                self.ctx
                    .device
                    .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("zc-custom-glsl-pipeline-layout"),
                        bind_group_layouts: &[Some(&bind_group_layout)],
                        immediate_size: 0,
                    });
            let fs_module = self
                .ctx
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("zc-custom-glsl-fs"),
                    source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(&compiled.wgsl)),
                });
            let vs_entry = if frag_shader.contains("bgCoord") {
                "vs_main_bg"
            } else {
                "vs_main"
            };
            let pipeline =
                self.ctx
                    .device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("zc-custom-glsl-pipeline"),
                        layout: Some(&pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &self.custom_vs_module,
                            entry_point: Some(vs_entry),
                            compilation_options: wgpu::PipelineCompilationOptions::default(),
                            buffers: &[],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &fs_module,
                            entry_point: None,
                            compilation_options: wgpu::PipelineCompilationOptions::default(),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: wgpu::TextureFormat::Rgba8Unorm,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                        }),
                        primitive: wgpu::PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    });
            if let Some(err) = crate::context::pop_validation_error(scope) {
                self.targets.release(source);
                return Err(RenderError::Shader(format!(
                    "GPU validation error compiling custom shader: {err}"
                )));
            }

            while self.custom_pipelines.len() >= MAX_CUSTOM_PIPELINES {
                let Some(&oldest) = self
                    .custom_pipelines
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_used)
                    .map(|(k, _)| k)
                else {
                    break;
                };
                self.custom_pipelines.remove(&oldest);
            }

            self.custom_pipelines.insert(
                shader_hash,
                CachedCustomPipeline {
                    compiled,
                    bind_group_layout,
                    pipeline,
                    last_used: tick,
                },
            );
        }

        // Snapshot uniform field types and declared `sampler2D` texture names without borrowing self.
        let uniform_field_types: HashMap<String, UniformType> = self.custom_pipelines[&shader_hash]
            .compiled
            .uniform_layout
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty))
            .collect();
        let declared_samplers: HashSet<String> = self.custom_pipelines[&shader_hash]
            .compiled
            .texture_bindings
            .iter()
            .filter(|tb| !tb.is_diffuse)
            .map(|tb| tb.name.clone())
            .collect();

        // Populate CM3 + Expressions+ built-in uniforms before custom properties (P8 P0-1, P0-4).
        let mut uniform_values: BTreeMap<String, UniformValue> = BTreeMap::new();
        uniform_values.insert(
            "resolution".to_owned(),
            UniformValue::Vec2([source.width as f32, source.height as f32]),
        );
        // P8 P0-1: ZoidCraft allocates exact-sized render targets so `uvScale` is `[1.0, 1.0]`.
        uniform_values.insert("uvScale".to_owned(), UniformValue::Vec2([1.0, 1.0]));
        uniform_values.insert("time".to_owned(), UniformValue::Float(env.time as f32));
        uniform_values.insert("ne_time".to_owned(), UniformValue::Float(env.time as f32));
        uniform_values.insert(
            "frame".to_owned(),
            UniformValue::Float(env.clock_frame() as f32),
        );
        uniform_values.insert("fps".to_owned(), UniformValue::Float(env.fps as f32));

        if env.plugins.is_enabled("expressions-plus") {
            uniform_values.insert("zTime".to_owned(), UniformValue::Float(env.time as f32));
            uniform_values.insert(
                "zFrame".to_owned(),
                UniformValue::Float(env.clock_frame() as f32),
            );
            uniform_values.insert("zFps".to_owned(), UniformValue::Float(env.fps as f32));

            let controls_map = env.controls.borrow();
            let controls_src = if !env.sequence.controls.is_empty() {
                &env.sequence.controls
            } else {
                &env.project.sequence.controls
            };
            for ctrl in controls_src {
                let ctl_name = format!("ctl_{}", sanitize_ctl_name(&ctrl.name));
                if let Some(val) = controls_map
                    .get(&ctrl.id)
                    .or_else(|| controls_map.get(&ctrl.name))
                {
                    let declared_ty = uniform_field_types.get(&ctl_name).copied();
                    if let Some(uval) = expr_value_to_uniform(val, declared_ty) {
                        uniform_values.insert(ctl_name, uval);
                    }
                }
            }
        }

        let mut extra_textures: HashMap<String, Arc<RenderTarget>> = HashMap::new();
        let mut repeat_textures: HashSet<String> = HashSet::new();
        let mut owned_temp_targets: Vec<RenderTarget> = Vec::new();
        let mut temp_texture_indices: HashMap<String, usize> = HashMap::new();
        let mut diffuse_aliases: HashSet<String> = HashSet::new();

        for cp in custom_properties {
            // P8 P0-5: Normalize whitespace in custom property names to underscores (`fixPropertyName`).
            let norm_name = fix_property_name(&cp.name);
            let shader_kind = cp
                .metadata
                .get("type")
                .and_then(|t| t.get("zoidiumShader"))
                .and_then(|s| s.get("kind"))
                .and_then(serde_json::Value::as_str);
            let is_layer_source = is_custom_shader_layer_input_prop(cp, None, &norm_name);
            let is_declared_sampler = declared_samplers.contains(&norm_name);

            let val = eval_property_track(&cp.track, env);

            // Handle Shader+ feedback (`Previous`) before generic value conversion. The outer
            // evaluation reconstructs any missing frames; recursive history evaluations receive
            // an explicit binding so they cannot recursively request themselves.
            if shader_kind == Some("feedback") {
                let binding = if let Some(binding) = feedback_override.as_ref() {
                    binding.clone()
                } else if let Some(tctx) = temporal_ctx.as_deref_mut() {
                    match self.prepare_shader_feedback(
                        tctx,
                        env,
                        frag_shader,
                        custom_properties,
                        enabled_track,
                        cp,
                        source.width,
                        source.height,
                    ) {
                        Ok(binding) => binding,
                        Err(err) => {
                            for target in owned_temp_targets {
                                self.targets.release(target);
                            }
                            self.targets.release(source);
                            return Err(err);
                        }
                    }
                } else {
                    ShaderFeedbackBinding::Empty
                };
                match binding {
                    ShaderFeedbackBinding::Input => {
                        diffuse_aliases.insert(norm_name);
                    }
                    ShaderFeedbackBinding::Texture(texture) => {
                        extra_textures.insert(norm_name, texture);
                    }
                    ShaderFeedbackBinding::Empty => {}
                }
                continue;
            }

            // Handle Shader+ timeSample temporal texture binding (P8 P0-3).
            if shader_kind == Some("timeSample") {
                let raw_off = val.as_f64().unwrap_or(0.0);
                let unit = cp
                    .metadata
                    .get("type")
                    .and_then(|t| t.get("zoidiumShader"))
                    .and_then(|s| s.get("units").or_else(|| s.get("unit")))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("frames");
                let frame_off = if unit.eq_ignore_ascii_case("seconds") {
                    raw_off * env.fps.max(1.0)
                } else {
                    raw_off
                };
                if frame_off.abs() < 1e-6 {
                    diffuse_aliases.insert(norm_name);
                } else if let Some(tctx) = temporal_ctx.as_deref_mut()
                    && let Ok(Some(sampled)) = self.render_temporal_layer_sample(
                        tctx,
                        env,
                        frame_off,
                        source.width,
                        source.height,
                    )
                {
                    let idx = owned_temp_targets.len();
                    owned_temp_targets.push(sampled);
                    temp_texture_indices.insert(norm_name, idx);
                }
                continue;
            }

            // Handle Shader+ `text` property rasterization & uniform binding
            // (`<Name>`, `<Name>_size`, `<Name>_grid`, `<Name>_aspect`, `<Name>_count`).
            if shader_kind == Some("text") {
                let text_opts = parse_shader_plus_text_options(&val);
                if let Ok((tex, size_px, grid, count)) =
                    self.rasterize_shader_plus_text(&text_opts, env)
                {
                    let idx = owned_temp_targets.len();
                    owned_temp_targets.push(tex);
                    temp_texture_indices.insert(norm_name.clone(), idx);
                    let aspect = size_px[0] / size_px[1].max(1.0);
                    uniform_values.insert(format!("{norm_name}_size"), UniformValue::Vec2(size_px));
                    uniform_values.insert(format!("{norm_name}_grid"), UniformValue::Vec2(grid));
                    uniform_values
                        .insert(format!("{norm_name}_aspect"), UniformValue::Float(aspect));
                    let count_name = format!("{norm_name}_count");
                    if uniform_field_types.get(&count_name).copied() == Some(UniformType::Int) {
                        uniform_values.insert(count_name, UniformValue::Int(count.round() as i32));
                    } else {
                        uniform_values.insert(count_name, UniformValue::Float(count));
                    }
                }
                continue;
            }

            // Handle Shader+ `path` property inputs (`<Name>Coverage`, `<Name>Points`,
            // `<Name>Length`, `<Name>Count`). Sampling evaluates mask geometry only;
            // it never renders the source layer, so cyclic layer references cannot occur.
            if shader_kind == Some("path") {
                let baked = bake_shader_plus_path_rgba16f(&val, env);
                if baked.count == 0 {
                    self.targets.release(source);
                    return Err(RenderError::Shader(format!(
                        "Shader+ Path input '{}' is missing or deleted",
                        cp.name
                    )));
                }
                if let Ok(points_tex) = self.ctx.create_rgba16f_texture(
                    "zc-custom-path-points-f16",
                    256,
                    1,
                    &baked.points_rgba16f,
                ) {
                    let idx = owned_temp_targets.len();
                    owned_temp_targets.push(points_tex);
                    temp_texture_indices.insert(format!("{norm_name}Points"), idx);
                }
                if let Ok(coverage_tex) = self.ctx.create_rgba8_texture(
                    "zc-custom-path-coverage",
                    baked.coverage_width,
                    baked.coverage_height,
                    &baked.coverage_rgba8,
                ) {
                    let idx = owned_temp_targets.len();
                    owned_temp_targets.push(coverage_tex);
                    temp_texture_indices.insert(format!("{norm_name}Coverage"), idx);
                }
                for len_name in [format!("{norm_name}Length"), format!("{norm_name}_length")] {
                    uniform_values.insert(len_name, UniformValue::Float(baked.length_widths));
                }
                for count_name in [format!("{norm_name}Count"), format!("{norm_name}_count")] {
                    if uniform_field_types.get(&count_name).copied() == Some(UniformType::Int) {
                        uniform_values.insert(count_name, UniformValue::Int(baked.count as i32));
                    } else {
                        uniform_values.insert(count_name, UniformValue::Float(baked.count as f32));
                    }
                }
                continue;
            }

            // Handle Layer Input track/layer/clip sources (`track:id:<id>`, `track:[...]`,
            // `layer:<id>`, `_zoidiumShaderLayerSource`, `layerInput`, `sourceLayer`, `inputLayer`).
            let layer_ref_opt = extract_layer_input_ref(cp, &val);
            let val_has_layer_prefix = layer_ref_opt.is_some_and(is_layer_input_token_prefix);
            if is_layer_source || val_has_layer_prefix {
                if let Some(layer_ref) = layer_ref_opt
                    && !layer_ref.is_empty()
                {
                    let stage = extract_layer_input_stage(cp, Some(&val));
                    let mut bound_layer = false;
                    if let Some(tctx) = temporal_ctx.as_deref_mut()
                        && let Ok(Some(captured)) = self.render_track_source(
                            layer_ref,
                            stage,
                            env,
                            source.width,
                            source.height,
                            tctx.visited_comps,
                            tctx.visited_tracks,
                            tctx.comp_depth,
                        )
                    {
                        let idx = owned_temp_targets.len();
                        owned_temp_targets.push(captured);
                        temp_texture_indices.insert(norm_name.clone(), idx);
                        bound_layer = true;
                    }
                    if !bound_layer
                        && !is_layer_input_token_prefix(layer_ref)
                        && let Some(tex) =
                            self.ensure_image_asset_texture(env.project, layer_ref, false)
                    {
                        extra_textures.insert(norm_name, tex);
                    }
                }
                continue;
            }

            match val {
                PropertyValue::Number(v) => {
                    uniform_values.insert(norm_name, UniformValue::Float(v as f32));
                }
                PropertyValue::Option(v) => {
                    uniform_values.insert(norm_name, UniformValue::Int(v as i32));
                }
                PropertyValue::Bool(v) => {
                    uniform_values.insert(norm_name, UniformValue::Bool(v));
                }
                PropertyValue::Vec2(v) => {
                    uniform_values
                        .insert(norm_name, UniformValue::Vec2([v[0] as f32, v[1] as f32]));
                }
                PropertyValue::Vec3(v) | PropertyValue::Color(v) => {
                    let declared_ty = uniform_field_types.get(&norm_name).copied();
                    if declared_ty == Some(UniformType::Vec4) {
                        uniform_values.insert(
                            norm_name,
                            UniformValue::Vec4([v[0] as f32, v[1] as f32, v[2] as f32, 1.0]),
                        );
                    } else {
                        uniform_values.insert(
                            norm_name,
                            UniformValue::Vec3([v[0] as f32, v[1] as f32, v[2] as f32]),
                        );
                    }
                }
                PropertyValue::Vec4(v) | PropertyValue::ColorRgba(v) => {
                    uniform_values.insert(
                        norm_name,
                        UniformValue::Vec4([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]),
                    );
                }
                PropertyValue::Asset(Some(asset_id)) => {
                    // P8 P1-2: Custom `sampler2D` image assets are straight (unpremultiplied) alpha.
                    if let Some(tex) =
                        self.ensure_image_asset_texture(env.project, &asset_id, false)
                    {
                        extra_textures.insert(norm_name, tex);
                    } else if is_declared_sampler
                        && !asset_id.trim().is_empty()
                        && let Some(tctx) = temporal_ctx.as_deref_mut()
                    {
                        let stage = extract_layer_input_stage(cp, None);
                        if let Ok(Some(captured)) = self.render_track_source(
                            asset_id.trim(),
                            stage,
                            env,
                            source.width,
                            source.height,
                            tctx.visited_comps,
                            tctx.visited_tracks,
                            tctx.comp_depth,
                        ) {
                            let idx = owned_temp_targets.len();
                            owned_temp_targets.push(captured);
                            temp_texture_indices.insert(norm_name, idx);
                        }
                    }
                }
                PropertyValue::Gradient(stops) => {
                    let (raw, cyclic, reps) = bake_project_gradient_spec_rgba8(&stops, cp);
                    if let Ok(tex) =
                        self.ctx
                            .create_rgba8_texture("zc-custom-gradient-lut", 256, 1, &raw)
                    {
                        let idx = owned_temp_targets.len();
                        owned_temp_targets.push(tex);
                        temp_texture_indices.insert(norm_name.clone(), idx);
                    }
                    if cyclic {
                        repeat_textures.insert(norm_name.clone());
                    }
                    uniform_values.insert(
                        format!("{norm_name}_repetitions"),
                        UniformValue::Float(reps),
                    );
                }
                PropertyValue::Curve(curve_json) => {
                    // P8 P2-2: Bake Shader+ curve LUT into `Rgba16Float` (1024x1) in `[0, 1]`
                    // with `<Name>_range` uniform for GLSL `mix(range.x, range.y, texel)`.
                    let (f16_bits, range) = bake_shader_plus_curve_rgba16f(&curve_json);
                    if let Ok(tex) = self.ctx.create_rgba16f_texture(
                        "zc-custom-curve-lut-f16",
                        1024,
                        1,
                        &f16_bits,
                    ) {
                        let idx = owned_temp_targets.len();
                        owned_temp_targets.push(tex);
                        temp_texture_indices.insert(norm_name.clone(), idx);
                    }
                    uniform_values.insert(format!("{norm_name}_range"), UniformValue::Vec2(range));
                }
                PropertyValue::Json(ref j) if shader_kind == Some("palette") => {
                    let colors = parse_palette_colors_json(j);
                    let count = colors.len() as i32;
                    let mut arr = Vec::with_capacity(16);
                    for c in colors.iter().take(16) {
                        arr.push(UniformValue::Vec4(*c));
                    }
                    while arr.len() < 16 {
                        arr.push(UniformValue::Vec4([0.0, 0.0, 0.0, 1.0]));
                    }
                    uniform_values.insert(norm_name.clone(), UniformValue::Array(arr));
                    uniform_values.insert(format!("{norm_name}_count"), UniformValue::Int(count));
                }
                PropertyValue::Text(ref s) if shader_kind == Some("palette") => {
                    if let Ok(j) = serde_json::from_str::<serde_json::Value>(s) {
                        let colors = parse_palette_colors_json(&j);
                        let count = colors.len() as i32;
                        let mut arr = Vec::with_capacity(16);
                        for c in colors.iter().take(16) {
                            arr.push(UniformValue::Vec4(*c));
                        }
                        while arr.len() < 16 {
                            arr.push(UniformValue::Vec4([0.0, 0.0, 0.0, 1.0]));
                        }
                        uniform_values.insert(norm_name.clone(), UniformValue::Array(arr));
                        uniform_values
                            .insert(format!("{norm_name}_count"), UniformValue::Int(count));
                    }
                }
                PropertyValue::Text(ref s) if shader_kind == Some("gradient") => {
                    let parsed = serde_json::from_str::<serde_json::Value>(s)
                        .unwrap_or(serde_json::Value::Null);
                    let (raw, cyclic, reps) = bake_shader_plus_gradient_json(&parsed, cp);
                    if let Ok(tex) =
                        self.ctx
                            .create_rgba8_texture("zc-custom-gradient-lut", 256, 1, &raw)
                    {
                        let idx = owned_temp_targets.len();
                        owned_temp_targets.push(tex);
                        temp_texture_indices.insert(norm_name.clone(), idx);
                    }
                    if cyclic {
                        repeat_textures.insert(norm_name.clone());
                    }
                    uniform_values.insert(
                        format!("{norm_name}_repetitions"),
                        UniformValue::Float(reps),
                    );
                }
                PropertyValue::Json(ref j) if shader_kind == Some("gradient") => {
                    let (raw, cyclic, reps) = bake_shader_plus_gradient_json(j, cp);
                    if let Ok(tex) =
                        self.ctx
                            .create_rgba8_texture("zc-custom-gradient-lut", 256, 1, &raw)
                    {
                        let idx = owned_temp_targets.len();
                        owned_temp_targets.push(tex);
                        temp_texture_indices.insert(norm_name.clone(), idx);
                    }
                    if cyclic {
                        repeat_textures.insert(norm_name.clone());
                    }
                    uniform_values.insert(
                        format!("{norm_name}_repetitions"),
                        UniformValue::Float(reps),
                    );
                }
                PropertyValue::Text(ref s) if shader_kind == Some("curve") => {
                    let parsed = serde_json::from_str::<serde_json::Value>(s)
                        .unwrap_or(serde_json::Value::Null);
                    let (f16_bits, range) = bake_shader_plus_curve_rgba16f(&parsed);
                    if let Ok(tex) = self.ctx.create_rgba16f_texture(
                        "zc-custom-curve-lut-f16",
                        1024,
                        1,
                        &f16_bits,
                    ) {
                        let idx = owned_temp_targets.len();
                        owned_temp_targets.push(tex);
                        temp_texture_indices.insert(norm_name.clone(), idx);
                    }
                    uniform_values.insert(format!("{norm_name}_range"), UniformValue::Vec2(range));
                }
                PropertyValue::Text(ref s) | PropertyValue::List(ref s)
                    if is_declared_sampler && shader_kind.is_none() =>
                {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        if let Some(tex) =
                            self.ensure_image_asset_texture(env.project, trimmed, false)
                        {
                            extra_textures.insert(norm_name, tex);
                        } else if let Some(tctx) = temporal_ctx.as_deref_mut() {
                            let stage = extract_layer_input_stage(cp, None);
                            if let Ok(Some(captured)) = self.render_track_source(
                                trimmed,
                                stage,
                                env,
                                source.width,
                                source.height,
                                tctx.visited_comps,
                                tctx.visited_tracks,
                                tctx.comp_depth,
                            ) {
                                let idx = owned_temp_targets.len();
                                owned_temp_targets.push(captured);
                                temp_texture_indices.insert(norm_name, idx);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let dst = match self.targets.acquire(
            &self.ctx,
            source.width,
            source.height,
            wgpu::TextureFormat::Rgba8Unorm,
        ) {
            Ok(t) => t,
            Err(err) => {
                for t in owned_temp_targets {
                    self.targets.release(t);
                }
                self.targets.release(source);
                return Err(err);
            }
        };

        let cached = &self.custom_pipelines[&shader_hash];
        let ubo_opt = if cached.compiled.uniform_layout.byte_size > 0 {
            let packed = pack_uniforms(&cached.compiled.uniform_layout, &uniform_values);
            Some(self.ctx.uniform(&packed))
        } else {
            None
        };

        let mut bg_entries = Vec::new();
        if let Some(ubo) = ubo_opt.as_ref() {
            bg_entries.push(wgpu::BindGroupEntry {
                binding: cached.compiled.uniform_layout.binding,
                resource: ubo.binding(),
            });
        }
        for tb in &cached.compiled.texture_bindings {
            let view = if tb.is_diffuse || diffuse_aliases.contains(&tb.name) {
                &source.view
            } else if let Some(&idx) = temp_texture_indices.get(&tb.name) {
                &owned_temp_targets[idx].view
            } else {
                extra_textures
                    .get(&tb.name)
                    .map_or(&self.fallback_transparent.view, |t| &t.view)
            };
            let sampler = if repeat_textures.contains(&tb.name) {
                &self.custom_sampler_repeat
            } else {
                &self.custom_sampler
            };
            bg_entries.push(wgpu::BindGroupEntry {
                binding: tb.texture_binding,
                resource: wgpu::BindingResource::TextureView(view),
            });
            bg_entries.push(wgpu::BindGroupEntry {
                binding: tb.sampler_binding,
                resource: wgpu::BindingResource::Sampler(sampler),
            });
        }

        let bind_group = self
            .ctx
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("zc-custom-glsl-bg"),
                layout: &cached.bind_group_layout,
                entries: &bg_entries,
            });

        let mut encoder = self.ctx.user_shader_encoder();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zc-custom-glsl-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&cached.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        drop(encoder);

        // Keep fallback_white reachable so compiler never treats it as dead.
        let _ = &self.fallback_white;

        for t in owned_temp_targets {
            self.targets.release(t);
        }
        self.targets.release(source);
        Ok(dst)
    }
}

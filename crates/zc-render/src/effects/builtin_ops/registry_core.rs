use super::*;

/// Lazily-compiled GPU post-processing pipeline registry and multi-pass effect runner.
pub struct EffectRegistry {
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) pipeline_layout: wgpu::PipelineLayout,
    pub(crate) linear_clamp_sampler: wgpu::Sampler,
    pub(crate) linear_repeat_sampler: wgpu::Sampler,
    pub(crate) _fallback_texture: wgpu::Texture,
    pub(crate) fallback_view: wgpu::TextureView,
    pub(crate) pipelines: HashMap<(&'static str, bool, wgpu::TextureFormat), wgpu::RenderPipeline>,
    pub(crate) polly_mesh_pipeline: Option<wgpu::RenderPipeline>,
    pub(crate) custom_pipelines: HashMap<u64, CustomPipelineEntry>,
    pub(crate) custom_tick: u64,
    pub(crate) scratch_pool: EffectScratchPool,
    /// Detection resources keyed by the stable project effect-instance UUID bits.
    pub(crate) tracery_detection: HashMap<u128, TraceryDetectionState>,
    /// Set by the render engine so effect uniforms join the frame's shared buffer.
    pub(crate) batch_ctx: Option<GpuContext>,
}

impl EffectRegistry {
    /// Creates a new `EffectRegistry` for render targets using `format`.
    ///
    /// Allocates zero effect pipelines up front; each built-in or plugin pipeline
    /// is compiled lazily on first invocation.
    #[must_use]
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zc-effect-bind-group-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(size_of::<EffectUniforms>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("zc-effect-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let linear_clamp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-effect-linear-clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let linear_repeat_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-effect-linear-repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let fallback_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zc-effect-fallback-1x1"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &fallback_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let fallback_view = fallback_texture.create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            format,
            bind_group_layout,
            pipeline_layout,
            linear_clamp_sampler,
            linear_repeat_sampler,
            _fallback_texture: fallback_texture,
            fallback_view,
            pipelines: HashMap::new(),
            polly_mesh_pipeline: None,
            custom_pipelines: HashMap::new(),
            custom_tick: 0,
            scratch_pool: EffectScratchPool::new(DEFAULT_EFFECT_SCRATCH_MAX_BYTES),
            tracery_detection: HashMap::new(),
            batch_ctx: None,
        }
    }

    /// Advances the internal frame epoch of the effect scratch target pool.
    pub fn begin_frame(&mut self) {
        self.scratch_pool.begin_frame();
    }

    /// Releases pooled intermediate effect targets older than `max_age_frames` epochs.
    pub fn trim_scratch_stale(&mut self, max_age_frames: u64) {
        self.scratch_pool.trim_stale(max_age_frames);
    }

    /// Immediately drops all idle intermediate textures held in the effect scratch pool.
    pub fn clear_scratch_pool(&mut self) {
        self.scratch_pool.clear();
    }

    /// Returns the render target texture format this registry compiles pipelines for.
    #[must_use]
    pub fn target_format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Returns the shared bind group layout used by all effects.
    #[must_use]
    pub fn bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.bind_group_layout
    }

    /// Returns the number of lazily compiled built-in / plugin pipelines currently cached.
    #[must_use]
    pub fn compiled_pipeline_count(&self) -> usize {
        self.pipelines.len()
    }

    /// Returns the number of cached custom WGSL shader pipelines (bounded by `MAX_CUSTOM_PIPELINES`).
    #[must_use]
    pub fn custom_pipeline_count(&self) -> usize {
        self.custom_pipelines.len()
    }

    /// Evicts all cached custom shader pipelines to free GPU pipeline memory during live editing.
    pub fn evict_custom_shaders(&mut self) {
        self.custom_pipelines.clear();
        self.custom_tick = 0;
    }

    /// Lazily compiles and caches a pipeline for `effect_id` (`additive = true` uses `src + dst`).
    pub fn ensure_pipeline(
        &mut self,
        device: &wgpu::Device,
        effect_id: &str,
        additive: bool,
    ) -> Result<&'static str, EffectError> {
        self.ensure_pipeline_for_format(device, effect_id, additive, self.format)
    }

    pub(crate) fn ensure_pipeline_for_format(
        &mut self,
        device: &wgpu::Device,
        effect_id: &str,
        additive: bool,
        format: wgpu::TextureFormat,
    ) -> Result<&'static str, EffectError> {
        let (canonical_id, body) = lookup_effect_shader(effect_id)
            .ok_or_else(|| EffectError::UnknownEffect(effect_id.to_owned()))?;
        let key = (canonical_id, additive, format);
        if !self.pipelines.contains_key(&key) {
            let full_wgsl = build_effect_wgsl(body);
            let pipeline = self.compile_wgsl_pipeline_for_format(
                device,
                &format!("zc-effect-{canonical_id}"),
                &full_wgsl,
                if additive { Some(ADDITIVE_BLEND) } else { None },
                format,
            );
            self.pipelines.insert(key, pipeline);
        }
        Ok(canonical_id)
    }

    /// Runs a standard CM3 or Zoidium plugin effect, automatically handling neutral
    /// auto-bypass, LUT texture upload, and multi-pass pipelines.
    ///
    /// Returns `Ok(false)` when auto-bypassed (zero GPU passes recorded), or
    /// `Ok(true)` when one or more render passes were encoded.
    pub fn run_effect(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        effect_id: &str,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
    ) -> Result<bool, EffectError> {
        self.run_effect_for_instance(device, queue, encoder, effect_id, params, targets, 0)
    }

    /// Variant of [`Self::run_effect`] that scopes stateful plugin resources to one
    /// project effect instance. Direct registry users without instance identity use zero.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_effect_for_instance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        effect_id: &str,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        instance_key: u128,
    ) -> Result<bool, EffectError> {
        if lookup_effect_shader(effect_id).is_none() {
            return Err(EffectError::UnknownEffect(effect_id.to_owned()));
        }
        if should_bypass(effect_id, params) {
            return Ok(false);
        }
        let width = params.resolution[0].round().max(0.0) as u32;
        let height = params.resolution[1].round().max(0.0) as u32;
        let max_dim = device.limits().max_texture_dimension_2d;
        if !params.resolution[0].is_finite()
            || !params.resolution[1].is_finite()
            || width == 0
            || height == 0
            || width > max_dim
            || height > max_dim
        {
            return Err(EffectError::InvalidDimensions { width, height });
        }

        let resolved = canonical_effect_id(effect_id);
        match resolved {
            "boxblur" => self.run_box_blur(device, encoder, params, targets, width, height)?,
            "gaussianblur" => {
                self.run_gaussian_blur(device, encoder, params, targets, width, height)?
            }
            "directionalblur" => {
                self.run_directional_blur(device, encoder, params, targets, width, height)?
            }
            "bloom" => self.run_glow_pyramid(
                device, encoder, "bloom", params, targets, width, height, false,
            )?,
            "anamorphicflare" => self.run_glow_pyramid(
                device,
                encoder,
                "anamorphicflare",
                params,
                targets,
                width,
                height,
                true,
            )?,
            "pixelsort" => self.run_pixel_sort(device, encoder, params, targets, width, height)?,
            "dropshadow" => {
                self.run_drop_shadow(device, encoder, params, targets, width, height)?
            }
            "sglow" => self.run_sglow(device, encoder, params, targets, width, height)?,
            "jpegdamage" => {
                self.run_jpeg_damage(device, encoder, params, targets, width, height)?
            }
            "datamosh" => self.run_datamosh(device, encoder, params, targets, width, height)?,
            "tracery" => self.run_tracery(
                device,
                queue,
                encoder,
                params,
                targets,
                width,
                height,
                instance_key,
            )?,
            "magiclooks" => {
                if has_magic_looks_chain(params) {
                    self.apply_magic_looks_chain(
                        device, queue, encoder, params, targets, width, height,
                    )?;
                } else {
                    let uniforms = pack_effect_uniforms(
                        effect_id,
                        params,
                        targets.aux.is_some(),
                        targets.aux2.is_some(),
                    );
                    let canonical = self.ensure_pipeline(device, resolved, false)?;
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
                }
            }
            "numbers" => self.run_text_field(
                device, queue, encoder, false, params, targets, width, height,
            )?,
            "timecode" => {
                self.run_text_field(device, queue, encoder, true, params, targets, width, height)?
            }
            "ccpixelpolly" => {
                self.run_pixel_polly(device, encoder, params, targets, width, height)?
            }
            "smartmotionblur" => self.run_smart_motion_blur(
                device, encoder, effect_id, params, targets, width, height,
            )?,
            _ => {
                let uploaded_lut = if targets.aux.is_none() {
                    self.upload_param_lut(device, queue, resolved, params)
                } else {
                    None
                };
                let lut_view = uploaded_lut
                    .as_ref()
                    .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
                let effective_aux = targets.aux.or(lut_view.as_ref());
                let uniforms = pack_effect_uniforms(
                    effect_id,
                    params,
                    effective_aux.is_some(),
                    targets.aux2.is_some(),
                );
                let canonical = self.ensure_pipeline(device, resolved, false)?;
                self.encode_pass(
                    device,
                    encoder,
                    (canonical, false, self.format),
                    &uniforms,
                    targets.input,
                    targets.output,
                    effective_aux,
                    targets.aux2,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                );
            }
        }
        Ok(true)
    }

    /// Compiles (or retrieves from the 64-entry LRU cache) a custom WGSL shader
    /// emitted by `zc-shader` and executes it on `targets`.
    pub fn run_custom_wgsl(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        wgsl_source: &str,
        uniforms: &EffectUniforms,
        targets: &EffectTargets<'_>,
    ) -> Result<(), EffectError> {
        if wgsl_source.trim().is_empty() {
            return Err(EffectError::CustomShaderInvalid(
                "WGSL source must not be empty".to_owned(),
            ));
        }
        let hash = fnv1a_hash64(wgsl_source.as_bytes());
        self.custom_tick = self.custom_tick.wrapping_add(1);
        let tick = self.custom_tick;

        if let Some(entry) = self.custom_pipelines.get_mut(&hash) {
            entry.last_used = tick;
        } else {
            if self.custom_pipelines.len() >= MAX_CUSTOM_PIPELINES {
                self.evict_lru_custom_pipeline();
            }
            let error_scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipeline = self.compile_wgsl_pipeline(
                device,
                &format!("zc-custom-shader-{hash:016x}"),
                wgsl_source,
                None,
            );
            if let Some(err) = crate::context::pop_validation_error(error_scope) {
                return Err(EffectError::CustomShaderInvalid(err.to_string()));
            }
            self.custom_pipelines.insert(
                hash,
                CustomPipelineEntry {
                    pipeline,
                    last_used: tick,
                },
            );
        }

        let uniform = self.uniform(device, uniforms);
        let bind_group = self.create_bind_group(
            device,
            &uniform,
            targets.input,
            targets.aux.unwrap_or(&self.fallback_view),
            targets.aux2.unwrap_or(&self.fallback_view),
        );
        let pipeline = &self.custom_pipelines[&hash].pipeline;
        record_fullscreen_pass(
            encoder,
            "zc-custom-shader-pass",
            pipeline,
            &bind_group,
            targets.output,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        Ok(())
    }

    pub(crate) fn evict_lru_custom_pipeline(&mut self) {
        if let Some((&oldest_key, _)) = self
            .custom_pipelines
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
        {
            self.custom_pipelines.remove(&oldest_key);
        }
    }
}

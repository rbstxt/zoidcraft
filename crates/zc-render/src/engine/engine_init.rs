use super::*;

impl ProjectRenderEngine {
    /// Creates a standalone headless [`ProjectRenderEngine`] (with software adapter fallback).
    pub fn new_headless() -> Result<Self, RenderError> {
        let ctx = GpuContext::new_headless()?;
        Self::from_context(ctx)
    }

    /// Creates a [`ProjectRenderEngine`] sharing an existing `wgpu` device and queue
    /// from a desktop host such as `eframe` / `egui-wgpu`.
    pub fn from_device_queue(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
    ) -> Result<Self, RenderError> {
        Self::from_context(GpuContext::from_shared(device, queue))
    }

    /// Creates a [`ProjectRenderEngine`] from an existing [`GpuContext`].
    pub fn from_context(ctx: GpuContext) -> Result<Self, RenderError> {
        let ctx = ctx.with_own_batch();
        let scene3d = Scene3DRenderer::new(&ctx)?;
        let compositor = Compositor2D::new(&ctx);
        let mut effects =
            EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);
        effects.batch_ctx = Some(ctx.clone());

        let custom_vs_module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render custom shader fullscreen vs"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(CUSTOM_SHADER_VS_WGSL)),
            });
        let custom_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render custom shader linear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let custom_sampler_repeat = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render custom shader repeat-u linear sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let fallback_transparent =
            ctx.create_rgba8_texture("zc-render fallback transparent", 1, 1, &[0, 0, 0, 0])?;
        let fallback_white =
            ctx.create_rgba8_texture("zc-render fallback white", 1, 1, &[255, 255, 255, 255])?;

        Ok(Self {
            ctx,
            scene3d,
            compositor,
            effects,
            targets: TargetPool::default(),
            mesh_cache: HashMap::new(),
            texture_cache: HashMap::new(),
            texture_cache_bytes: 0,
            gif_cache: HashMap::new(),
            apng_timing_cache: HashMap::new(),
            apng_composition_cache: HashMap::new(),
            apng_composition_cache_bytes: 0,
            video_pool: crate::video::VideoDecoderPool::new(),
            node_material_cache: HashMap::new(),
            node_material_cache_bytes: 0,
            ies_profile_cache: HashMap::new(),
            text_char_mesh_cache: HashMap::new(),
            cube_lut_cache: HashMap::new(),
            node_effect_cache: HashMap::new(),
            voronoi_stage_cache: HashMap::new(),
            plexus_workspace: PlexusWorkspace::default(),
            form_workspaces: HashMap::new(),
            unit_quad_mesh: None,
            readback_staging: None,
            registered_custom_3d_materials: HashSet::new(),
            custom_pipelines: HashMap::new(),
            feedback_histories: HashMap::new(),
            custom_vs_module,
            custom_sampler,
            custom_sampler_repeat,
            fallback_transparent,
            fallback_white,
            cache_tick: 0,
            output_target: None,
            current_render_dims: None,
            transparent_background: false,
            output_is_provisional: false,
            interactive: false,
            render_time_profiling: false,
            active_render_times: None,
            render_time_force_cpu: false,
            gpu_render_time_active: false,
            gpu_render_time_failed: false,
            timestamp_query_set: None,
            timestamp_resolve_buffer: None,
            timestamp_readback_buffer: None,
            timestamp_capacity: 0,
            timestamp_next: 0,
            timestamp_spans: Vec::new(),
            plugin_geometry_provider: None,
            plugin_geometry_errors: BTreeMap::new(),
        })
    }

    /// Configures whether the root sequence canvas clears to transparent `[0, 0, 0, 0]`
    /// (for transparent PNG / VP9 yuva420p export) instead of `sequence.background_color`.
    pub fn set_transparent_background(&mut self, enabled: bool) {
        self.transparent_background = enabled;
    }

    /// Returns whether transparent root background clearing is currently enabled.
    #[must_use]
    pub fn transparent_background(&self) -> bool {
        self.transparent_background
    }

    /// Returns a reference to the underlying GPU context.
    #[must_use]
    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    /// Returns the most recently rendered output [`RenderTarget`], if any.
    #[must_use]
    pub fn output_target(&self) -> Option<&RenderTarget> {
        self.output_target.as_ref()
    }

    /// Lets a frame come out without a video picture that takes long to decode, see
    /// [`Self::output_is_provisional`]. Otherwise, as an export needs it, rendering waits and
    /// fails with [`RenderError::MediaStalled`] rather than leaving out the picture.
    pub fn set_interactive(&mut self) {
        self.interactive = true;
        #[cfg(not(target_arch = "wasm32"))]
        self.video_pool
            .set_patience(std::time::Duration::from_secs(3));
    }

    /// Whether the last frame lacks a video picture that is still being decoded, so that it must
    /// not be cached.
    #[must_use]
    pub fn output_is_provisional(&self) -> bool {
        self.output_is_provisional
    }
}

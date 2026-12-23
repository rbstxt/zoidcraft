use super::*;

impl ProjectRenderEngine {
    /// Blits the most recently rendered output target directly into `dst` on the GPU.
    pub fn blit_output_to(&mut self, dst: &RenderTarget) -> bool {
        if let Some(src) = self.output_target.as_ref() {
            self.compositor.blit(&self.ctx, &src.view, dst);
            true
        } else {
            false
        }
    }

    /// Returns the number of GPU meshes currently cached.
    #[must_use]
    pub fn cached_mesh_count(&self) -> usize {
        self.mesh_cache.len()
    }

    /// Returns the number of decoded image / raster textures currently cached.
    #[must_use]
    pub fn cached_texture_count(&self) -> usize {
        self.texture_cache.len()
    }

    /// Clears all mesh, texture, and custom-shader caches immediately.
    pub fn invalidate_caches(&mut self) {
        self.mesh_cache.clear();
        self.texture_cache.clear();
        self.texture_cache_bytes = 0;
        self.gif_cache.clear();
        self.apng_timing_cache.clear();
        self.apng_composition_cache.clear();
        self.apng_composition_cache_bytes = 0;
        self.video_pool.clear();
        self.node_material_cache.clear();
        self.node_material_cache_bytes = 0;
        self.ies_profile_cache.clear();
        self.text_char_mesh_cache.clear();
        self.cube_lut_cache.clear();
        self.node_effect_cache.clear();
        self.readback_staging = None;
        self.scene3d.clear_msaa_attachments();
        self.registered_custom_3d_materials.clear();
        self.custom_pipelines.clear();
        self.feedback_histories.clear();
        self.effects.evict_custom_shaders();
        self.effects.clear_scratch_pool();
    }

    /// Renders `project` at `frame` into a GPU texture of size `(width, height)` and
    /// returns a zero-copy `&wgpu::TextureView` suitable for `egui-wgpu` presentation.
    pub fn render_frame_to_texture(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
    ) -> Result<&wgpu::TextureView, RenderError> {
        self.render_frame_to_texture_with_overrides(project, plugins, frame, width, height, None)
    }

    /// Renders `project` at `frame` with optional interactive viewport [`RenderOverrides`]
    /// (Editing Camera + selection AABB wireframe) and returns a zero-copy `&wgpu::TextureView`.
    pub fn render_frame_to_texture_with_overrides(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
        overrides: Option<&RenderOverrides>,
    ) -> Result<&wgpu::TextureView, RenderError> {
        let transparent = self.transparent_background;
        self.render_frame_to_texture_internal(
            project,
            plugins,
            frame,
            width,
            height,
            overrides,
            transparent,
        )
    }

    /// Renders `project` at `frame` with explicit [`RenderFrameOptions`] and returns a
    /// zero-copy `&wgpu::TextureView`.
    pub fn render_frame_to_texture_with_options(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
        options: &RenderFrameOptions,
    ) -> Result<&wgpu::TextureView, RenderError> {
        self.render_frame_to_texture_internal(
            project,
            plugins,
            frame,
            width,
            height,
            options.overrides.as_ref(),
            options.transparent_background || self.transparent_background,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_frame_to_texture_internal(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
        overrides: Option<&RenderOverrides>,
        transparent_background: bool,
    ) -> Result<&wgpu::TextureView, RenderError> {
        self.ctx
            .validate_dimensions(width, height, wgpu::TextureFormat::Rgba8Unorm)?;

        self.current_render_dims = Some((width, height));
        self.output_is_provisional = false;
        self.active_render_times = self.render_time_profiling.then(RenderTimeReport::default);
        self.prepare_render_time_measurement(project);
        self.targets.begin_frame();
        self.effects.begin_frame();
        if let Some(prev) = self.output_target.take() {
            self.targets.release(prev);
        }

        let mut visited_comps = Vec::with_capacity(4);
        visited_comps.push(project.sequence.id);
        let mut visited_tracks = Vec::with_capacity(4);
        self.ctx.begin_batch();
        let rendered = self.render_sequence(
            project,
            &project.sequence,
            plugins,
            frame,
            width,
            height,
            &mut visited_comps,
            &mut visited_tracks,
            0,
            overrides,
            transparent_background,
        );
        if rendered.is_ok() {
            self.encode_gpu_timestamp_readback();
        }
        self.ctx.end_batch();
        let final_target = rendered?;

        self.targets.trim_stale(4);
        self.effects.trim_scratch_stale(4);
        let stored = self.output_target.insert(final_target);
        if cfg!(not(target_arch = "wasm32")) && self.output_is_provisional && !self.interactive {
            return Err(RenderError::MediaStalled);
        }
        Ok(&stored.view)
    }

    /// Renders `project` at `frame` and queues it on `readback` without waiting for the GPU.
    pub fn render_frame_to_readback(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        readback: &mut FrameReadback,
    ) -> Result<(), RenderError> {
        let (width, height) = readback.source_size();
        self.render_frame_to_texture(project, plugins, frame, width, height)?;
        let target = self
            .output_target
            .as_ref()
            .ok_or_else(|| RenderError::Effect("output target missing after render".into()))?;
        readback.submit(target)
    }

    /// Renders `project` at `frame` and reads back tightly packed RGBA8 pixels
    /// (`width * height * 4` bytes, top-down row order).
    pub fn render_frame_rgba8(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        let transparent = self.transparent_background;
        self.render_frame_rgba8_transparent(project, plugins, frame, width, height, transparent)
    }

    /// Renders `project` at `frame` and reads back tightly packed RGBA8 pixels.
    pub async fn render_frame_rgba8_async(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, RenderError> {
        self.ctx.validate_rgba8_readback_dimensions(width, height)?;
        self.render_frame_to_texture_internal(
            project,
            plugins,
            frame,
            width,
            height,
            None,
            self.transparent_background,
        )?;
        let target = self
            .output_target
            .as_ref()
            .ok_or_else(|| RenderError::Effect("output target missing after render".into()))?;
        crate::readback_rgba8_async(&self.ctx, target).await
    }

    /// Renders `project` at `frame` with explicit `transparent_background` override and
    /// reads back tightly packed RGBA8 pixels (`width * height * 4` bytes, top-down).
    pub fn render_frame_rgba8_transparent(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
        transparent_background: bool,
    ) -> Result<Vec<u8>, RenderError> {
        let _ = self.ctx.validate_rgba8_readback_dimensions(width, height)?;
        let _ = self.render_frame_to_texture_internal(
            project,
            plugins,
            frame,
            width,
            height,
            None,
            transparent_background,
        )?;
        let Some(target) = self.output_target.as_ref() else {
            return Err(RenderError::Effect(
                "output target missing after render".to_owned(),
            ));
        };
        let mut pixels = Vec::new();
        readback_rgba8_with_staging(&self.ctx, target, &mut self.readback_staging, &mut pixels)?;
        Ok(pixels)
    }

    /// Renders `project` at `frame` with [`RenderFrameOptions`] and reads back RGBA8 pixels.
    pub fn render_frame_rgba8_with_options(
        &mut self,
        project: &Project,
        plugins: &PluginRegistry,
        frame: f64,
        width: u32,
        height: u32,
        options: &RenderFrameOptions,
    ) -> Result<Vec<u8>, RenderError> {
        let _ = self.ctx.validate_rgba8_readback_dimensions(width, height)?;
        let _ = self.render_frame_to_texture_with_options(
            project, plugins, frame, width, height, options,
        )?;
        let Some(target) = self.output_target.as_ref() else {
            return Err(RenderError::Effect(
                "output target missing after render".to_owned(),
            ));
        };
        let mut pixels = Vec::new();
        readback_rgba8_with_staging(&self.ctx, target, &mut self.readback_staging, &mut pixels)?;
        Ok(pixels)
    }
}

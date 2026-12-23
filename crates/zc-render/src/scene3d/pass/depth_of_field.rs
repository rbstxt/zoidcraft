use super::*;

impl Scene3DRenderer {
    /// Runs the standalone Camera+ 3-pass golden-angle bokeh Depth-of-Field filter
    /// (`16x16 tile max -> 17x17 tile dilate -> 64-sample foreground/background gather`)
    /// from `(color_src, depth_src)` into `color_dst`.
    pub fn apply_dof(
        &mut self,
        ctx: &GpuContext,
        color_src: &RenderTarget,
        depth_src: &RenderTarget,
        color_dst: &RenderTarget,
        params: &DofPassParams,
    ) -> Result<(), RenderError> {
        if depth_src.format != wgpu::TextureFormat::Depth32Float {
            return Err(RenderError::UnsupportedFormat(depth_src.format));
        }
        if color_src.width != depth_src.width
            || color_src.height != depth_src.height
            || color_src.width != color_dst.width
            || color_src.height != color_dst.height
        {
            return Err(RenderError::InvalidDimensions {
                width: color_dst.width,
                height: color_dst.height,
            });
        }

        self.ensure_dof_targets(ctx, color_src.width, color_src.height, color_src.format)?;
        self.ensure_dof_composite_pipeline(ctx, color_dst.format);

        let tile_target = self
            .dof_tile_target
            .as_ref()
            .expect("dof_tile_target ensured above");
        let dilate_target = self
            .dof_dilate_target
            .as_ref()
            .expect("dof_dilate_target ensured above");
        let composite_pipeline = &self.dof_composite_pipelines[&color_dst.format];

        let mut encoder = ctx.encoder();
        encode_dof_passes(
            ctx,
            &mut encoder,
            &self.dof_tile_bgl,
            &self.dof_composite_bgl,
            &self.dof_tile_pipeline,
            &self.dof_dilate_pipeline,
            composite_pipeline,
            &self.depth_nearest_sampler,
            color_src,
            depth_src,
            tile_target,
            dilate_target,
            color_dst,
            params,
        );
        drop(encoder);
        Ok(())
    }

    pub(crate) fn ensure_dof_targets(
        &mut self,
        ctx: &GpuContext,
        width: u32,
        height: u32,
        color_format: wgpu::TextureFormat,
    ) -> Result<(), RenderError> {
        let color_matches = self
            .dof_color_target
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height && t.format == color_format);
        if !color_matches {
            self.dof_color_target = Some(RenderTarget::new(
                ctx,
                width,
                height,
                color_format,
                Some("zc-render dof color src"),
            )?);
        }

        let tiles_x = width.div_ceil(DOF_TILE_SIZE).max(1);
        let tiles_y = height.div_ceil(DOF_TILE_SIZE).max(1);
        let tiles_match = self
            .dof_tile_target
            .as_ref()
            .is_some_and(|t| t.width == tiles_x && t.height == tiles_y);
        if !tiles_match {
            self.dof_tile_target = Some(RenderTarget::new(
                ctx,
                tiles_x,
                tiles_y,
                wgpu::TextureFormat::Rgba8Unorm,
                Some("zc-render dof tile max"),
            )?);
            self.dof_dilate_target = Some(RenderTarget::new(
                ctx,
                tiles_x,
                tiles_y,
                wgpu::TextureFormat::Rgba8Unorm,
                Some("zc-render dof tile dilate"),
            )?);
        }
        Ok(())
    }

    pub(crate) fn ensure_dof_composite_pipeline(
        &mut self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
    ) {
        if self.dof_composite_pipelines.contains_key(&format) {
            return;
        }
        let layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("zc-render dof composite pipeline layout"),
                bind_group_layouts: &[Some(&self.dof_composite_bgl)],
                immediate_size: 0,
            });
        let pipeline = create_fullscreen_pipeline(
            ctx,
            Some(&layout),
            &self.dof_composite_shader,
            format,
            "zc-render dof composite pipeline",
        );
        self.dof_composite_pipelines.insert(format, pipeline);
    }
}

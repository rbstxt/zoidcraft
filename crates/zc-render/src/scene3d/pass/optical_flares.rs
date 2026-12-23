use super::*;

impl Scene3DRenderer {
    /// Renders additive HDR screen-space optical lens flares over `color_target` with
    /// real depth-buffer occlusion sampled from `depth_target` via `textureSampleLevel`
    /// (100% Linux Mesa OpenGL/GLES safe).
    pub fn render_optical_flares(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        flares: &[OpticalFlareDrawCall],
    ) -> Result<(), RenderError> {
        if depth_target.format != wgpu::TextureFormat::Depth32Float {
            return Err(RenderError::UnsupportedFormat(depth_target.format));
        }
        if color_target.width != depth_target.width || color_target.height != depth_target.height {
            return Err(RenderError::InvalidDimensions {
                width: depth_target.width,
                height: depth_target.height,
            });
        }
        if flares.is_empty() {
            return Ok(());
        }

        self.ensure_optical_flare_pipeline(ctx, color_target.format);
        let flare_pipeline = &self.optical_flare_pipelines[&color_target.format];

        let mut encoder = ctx.encoder();
        encode_optical_flares_pass(
            ctx,
            &mut encoder,
            &self.optical_flare_bgl,
            flare_pipeline,
            &self.depth_nearest_sampler,
            color_target,
            depth_target,
            flares,
        );
        drop(encoder);
        Ok(())
    }

    pub(crate) fn ensure_optical_flare_pipeline(
        &mut self,
        ctx: &GpuContext,
        format: wgpu::TextureFormat,
    ) {
        if self.optical_flare_pipelines.contains_key(&format) {
            return;
        }
        let layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("zc-render optical flare pipeline layout"),
                bind_group_layouts: &[Some(&self.optical_flare_bgl)],
                immediate_size: 0,
            });
        // Additive HDR RGB over existing 3D color; premultiplied alpha union so transparent
        // backgrounds also receive visible flare glow when composited onto 2D layers.
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-render optical flare pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.optical_flare_shader,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &self.optical_flare_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        self.optical_flare_pipelines.insert(format, pipeline);
    }
}

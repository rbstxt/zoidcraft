use super::*;

impl EffectRegistry {
    pub(crate) fn create_temp_target(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        label: &str,
    ) -> ScratchTarget {
        let fmt = self.format;
        self.create_temp_target_with_format(device, width, height, fmt, label)
    }

    pub(crate) fn create_temp_target_with_format(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        label: &str,
    ) -> ScratchTarget {
        self.scratch_pool
            .acquire(device, width, height, format, label)
    }

    pub(crate) fn release_temp_target(&mut self, target: ScratchTarget) {
        self.scratch_pool.release(target);
    }

    pub(crate) fn release_temp_targets(&mut self, targets: Vec<ScratchTarget>) {
        for target in targets {
            self.scratch_pool.release(target);
        }
    }

    pub(crate) fn compile_wgsl_pipeline(
        &self,
        device: &wgpu::Device,
        label: &str,
        wgsl_source: &str,
        blend: Option<wgpu::BlendState>,
    ) -> wgpu::RenderPipeline {
        self.compile_wgsl_pipeline_for_format(device, label, wgsl_source, blend, self.format)
    }

    pub(crate) fn compile_wgsl_pipeline_for_format(
        &self,
        device: &wgpu::Device,
        label: &str,
        wgsl_source: &str,
        blend: Option<wgpu::BlendState>,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(wgsl_source)),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    pub(crate) fn uniform(&self, device: &wgpu::Device, uniforms: &EffectUniforms) -> UniformSlice {
        let bytes = bytemuck::bytes_of(uniforms);
        match &self.batch_ctx {
            Some(ctx) => ctx.uniform(bytes),
            None => UniformSlice::dedicated(device, bytes),
        }
    }

    pub(crate) fn create_bind_group(
        &self,
        device: &wgpu::Device,
        uniform: &UniformSlice,
        input_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        aux2_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-effect-bind-group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.linear_clamp_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(input_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(aux2_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.linear_repeat_sampler),
                },
            ],
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline_key: (&'static str, bool, wgpu::TextureFormat),
        uniforms: &EffectUniforms,
        input_view: &wgpu::TextureView,
        output_view: &wgpu::TextureView,
        aux_view: Option<&wgpu::TextureView>,
        aux2_view: Option<&wgpu::TextureView>,
        load_op: wgpu::LoadOp<wgpu::Color>,
    ) {
        let uniform = self.uniform(device, uniforms);
        let bind_group = self.create_bind_group(
            device,
            &uniform,
            input_view,
            aux_view.unwrap_or(&self.fallback_view),
            aux2_view.unwrap_or(&self.fallback_view),
        );
        let pipeline = &self.pipelines[&pipeline_key];
        record_fullscreen_pass(
            encoder,
            pipeline_key.0,
            pipeline,
            &bind_group,
            output_view,
            load_op,
        );
    }
}

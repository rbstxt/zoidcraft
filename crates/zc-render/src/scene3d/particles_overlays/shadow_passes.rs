use super::*;

pub(crate) fn clamp_shadow_map_size(ctx: &GpuContext, requested: u32) -> u32 {
    let max_dim = ctx
        .device
        .limits()
        .max_texture_dimension_2d
        .clamp(256, 4096);
    requested.clamp(256, max_dim)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_shadow_layer_pass(
    ctx: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    shadow_pipeline: &wgpu::RenderPipeline,
    shadow_bgl: &wgpu::BindGroupLayout,
    target_view: &wgpu::TextureView,
    light_view_proj: [[f32; 4]; 4],
    meshes: &[MeshDrawCall<'_>],
    label: &str,
) {
    let mut shadow_draws = Vec::new();
    let mut shadow_bgs: Vec<(wgpu::Buffer, wgpu::BindGroup)> = Vec::new();
    for draw in meshes {
        if !draw.cast_shadow || draw.mesh.index_count == 0 {
            continue;
        }
        let u = ShadowUniforms {
            light_view_proj,
            model: draw.model,
            slot_filter: [
                draw.material.material_slot_filter.unwrap_or(u32::MAX),
                0,
                0,
                0,
            ],
        };
        let buf = ctx.uniform(bytemuck::bytes_of(&u));
        let buffer = buf.buffer_handle();
        if !shadow_bgs.iter().any(|(cached, _)| *cached == buffer) {
            let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("zc-render shadow bg"),
                layout: shadow_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.dynamic_binding(size_of::<ShadowUniforms>() as u64),
                }],
            });
            shadow_bgs.push((buffer.clone(), bg));
        }
        shadow_draws.push((draw.mesh, buffer, buf.dynamic_offset()));
    }

    let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: target_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });

    if !shadow_draws.is_empty() {
        spass.set_pipeline(shadow_pipeline);
        for (mesh, buffer, offset) in &shadow_draws {
            let (_, bg) = shadow_bgs
                .iter()
                .find(|(cached, _)| cached == buffer)
                .expect("shadow bind group cached above");
            spass.set_bind_group(0, bg, &[*offset]);
            spass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            spass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            spass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }
}

pub(crate) fn create_shadow_bind_group_layout(ctx: &GpuContext) -> wgpu::BindGroupLayout {
    ctx.device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("zc-render shadow bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(size_of::<ShadowUniforms>() as u64),
                },
                count: None,
            }],
        })
}

pub(crate) fn create_shadow_pipeline(
    ctx: &GpuContext,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    compat: CompatMode,
) -> wgpu::RenderPipeline {
    let bias = match compat {
        CompatMode::Current => wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        },
        CompatMode::Legacy => wgpu::DepthBiasState::default(),
    };

    ctx.device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("zc-render shadow depth pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_shadow"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(MeshVertex::layout())],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias,
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        })
}

pub(crate) fn create_soft_circle_sprite(ctx: &GpuContext) -> Result<RenderTarget, RenderError> {
    const SIZE: u32 = 32;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let u = (x as f32 + 0.5) / (SIZE as f32) * 2.0 - 1.0;
            let v = (y as f32 + 0.5) / (SIZE as f32) * 2.0 - 1.0;
            let r = (u * u + v * v).sqrt();
            let alpha = (1.0 - r).clamp(0.0, 1.0);
            let smooth = alpha * alpha * (3.0 - 2.0 * alpha);
            let a_u8 = (smooth * 255.0).round() as u8;
            let idx = ((y * SIZE + x) * 4) as usize;
            // Premultiplied white radial glow.
            pixels[idx] = a_u8;
            pixels[idx + 1] = a_u8;
            pixels[idx + 2] = a_u8;
            pixels[idx + 3] = a_u8;
        }
    }
    ctx.create_rgba8_texture("zc-render default particle sprite", SIZE, SIZE, &pixels)
}

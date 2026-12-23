use super::*;

pub(crate) const SCENE_MSAA_SAMPLE_COUNT: u32 = 4;

pub(crate) struct SceneMsaaAttachments {
    pub(crate) size: wgpu::Extent3d,
    pub(crate) color: wgpu::TextureView,
    pub(crate) depth: wgpu::TextureView,
}

impl Scene3DRenderer {
    pub(crate) fn clear_msaa_attachments(&mut self) {
        self.msaa_attachments = None;
    }

    /// Converts 6 rendered cube-face textures (`+X, -X, +Y, -Y, +Z, -Z`) into a single
    /// equirectangular environment map (`Rgba8Unorm`) matching `SCENE3D_WGSL` reflection UVs.
    pub(crate) fn render_cube_faces_to_equirect(
        &self,
        ctx: &GpuContext,
        faces: [&RenderTarget; 6],
        dst: &RenderTarget,
    ) {
        let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-render cube to equirect bg"),
            layout: &self.cube_to_equirect_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&faces[0].view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&faces[1].view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&faces[2].view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&faces[3].view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&faces[4].view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&faces[5].view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&self.clamp_sampler),
                },
            ],
        });
        let mut encoder = ctx.encoder();
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zc-render cube to equirect pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&self.cube_to_equirect_pipeline);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.draw(0..3, 0..1);
        }
        drop(encoder);
    }

    pub(crate) fn ensure_msaa_attachments(&mut self, ctx: &GpuContext, width: u32, height: u32) {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        if self
            .msaa_attachments
            .as_ref()
            .is_some_and(|a| a.size == size)
        {
            return;
        }

        let create_view = |label, format| {
            ctx.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: SCENE_MSAA_SAMPLE_COUNT,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        self.msaa_attachments = Some(SceneMsaaAttachments {
            size,
            color: create_view(
                "zc-render scene3d MSAA color",
                wgpu::TextureFormat::Rgba8Unorm,
            ),
            depth: create_view(
                "zc-render scene3d MSAA depth",
                wgpu::TextureFormat::Depth32Float,
            ),
        });
    }
}

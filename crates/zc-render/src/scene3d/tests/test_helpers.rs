use super::*;

pub(super) fn headless_ctx_or_skip() -> Option<GpuContext> {
    match GpuContext::new_headless() {
        Ok(ctx) => Some(ctx),
        Err(RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => None,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    }
}

pub(super) fn readback_rgba8(ctx: &GpuContext, target: &RenderTarget) -> Vec<u8> {
    let (padded_bpr, staging_size, packed_len) = ctx
        .validate_rgba8_readback_dimensions(target.width, target.height)
        .expect("valid readback dims");
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("scene3d test readback"),
        size: staging_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("scene3d test readback encoder"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(target.height),
            },
        },
        wgpu::Extent3d {
            width: target.width,
            height: target.height,
            depth_or_array_layers: 1,
        },
    );
    ctx.queue.submit(std::iter::once(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    rx.recv().expect("map recv").expect("map ok");

    let mapped = slice.get_mapped_range().expect("mapped range");
    let row_bytes = (target.width * 4) as usize;
    let mut out = vec![0u8; packed_len];
    for y in 0..target.height as usize {
        let src_start = y * padded_bpr as usize;
        let dst_start = y * row_bytes;
        out[dst_start..dst_start + row_bytes]
            .copy_from_slice(&mapped[src_start..src_start + row_bytes]);
    }
    drop(mapped);
    staging.unmap();
    out
}

pub(super) fn create_split_quad_mesh_data() -> zc_scene::MeshData {
    use zc_scene::{MeshData, Vertex3D};
    // Full-view quad on Z=0: left half [-1..0] is material_slot=0 (red),
    // right half [0..1] is material_slot=1 (green).
    let vertices = vec![
        // Left half (slot 0)
        Vertex3D::new([-1.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0], 0),
        Vertex3D::new([0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.5, 0.0], 0),
        Vertex3D::new([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.5, 1.0], 0),
        Vertex3D::new([-1.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0], 0),
        // Right half (slot 1)
        Vertex3D::new([0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.5, 0.0], 1),
        Vertex3D::new([1.0, -1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0], 1),
        Vertex3D::new([1.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0], 1),
        Vertex3D::new([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.5, 1.0], 1),
    ];
    let colors = vec![
        [1.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
    ];
    let indices = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
    MeshData::with_colors(vertices, indices, colors)
}

pub(super) fn ortho_front_camera() -> CameraParams {
    let view = mat4_look_at_rh([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let proj = mat4_orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.1, 20.0);
    CameraParams {
        view,
        proj,
        view_proj: mat4_mul(proj, view),
        eye_position: [0.0, 0.0, 5.0],
    }
}

pub(super) fn render_rect_lit_quad_center(light: &SceneLight) -> Option<[u8; 4]> {
    let ctx = headless_ctx_or_skip()?;
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color = RenderTarget::new(&ctx, 16, 16, wgpu::TextureFormat::Rgba8Unorm, Some("color"))
        .expect("color");
    let depth = RenderTarget::new(
        &ctx,
        16,
        16,
        wgpu::TextureFormat::Depth32Float,
        Some("depth"),
    )
    .expect("depth");
    let vertices = [
        MeshVertex {
            position: [-1.0, -1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            material_slot: 0,
        },
        MeshVertex {
            position: [1.0, -1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 0.0],
            material_slot: 0,
        },
        MeshVertex {
            position: [1.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 1.0],
            material_slot: 0,
        },
        MeshVertex {
            position: [-1.0, 1.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 1.0],
            material_slot: 0,
        },
    ];
    let quad = GpuMesh::from_slices(&ctx, &vertices, &[0, 1, 2, 0, 2, 3], Some("quad"));
    let draws = [MeshDrawCall {
        mesh: &quad,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            base_color: [1.0, 1.0, 1.0],
            roughness: 0.7,
            metalness: 0.0,
            receive_shadow: false,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    let input = Scene3DPassInput {
        camera: ortho_front_camera(),
        lights: std::slice::from_ref(light),
        meshes: &draws,
        particles: &[],
        compat_mode: CompatMode::Current,
        editing_camera: false,
        selection_aabb: None,
    };
    renderer
        .render(&ctx, &color, &depth, &input)
        .expect("render rect light");
    let rgba = readback_rgba8(&ctx, &color);
    let center = (8usize * 16 + 8) * 4;
    Some([
        rgba[center],
        rgba[center + 1],
        rgba[center + 2],
        rgba[center + 3],
    ])
}

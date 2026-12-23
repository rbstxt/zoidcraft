use super::*;

#[repr(C)]
#[derive(Debug, Copy, Clone, Pod, Zeroable)]
pub(crate) struct PollyVertex {
    pub(crate) pos: [f32; 2],
    pub(crate) luv: [f32; 2],
    pub(crate) cuv: [f32; 2],
    pub(crate) shade: f32,
}

pub(crate) fn polly_hash01(a: u32, b: u32, seed: u32) -> f32 {
    let mut h = (a.wrapping_mul(0x8da6_b343))
        ^ (b.wrapping_mul(0xd816_3841))
        ^ (seed.wrapping_mul(0xcb1a_b31f));
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    ((h & 0x00ff_ffff) as f32) / 16_777_216.0
}

pub(crate) fn polly_rot_axis3(ax: f32, ay: f32, az: f32, angle: f32) -> [[f32; 3]; 3] {
    let len = (ax * ax + ay * ay + az * az).sqrt();
    if !len.is_finite() || len <= 1e-12 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let x = ax / len;
    let y = ay / len;
    let z = az / len;
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

pub(crate) fn build_pixel_polly_mesh(
    params: &EffectParams,
    width: f32,
    height: f32,
    t: f32,
) -> Vec<PollyVertex> {
    let spacing = params.float_or("gridSpacing", 10.0).clamp(1.0, 500.0);
    let force = params.float_or("force", 100.0);
    let gravity = params.float_or("gravity", 1.0);
    let fc = params.vec2_or("forceCenter", [0.5, 0.5]);
    let spin_rad = params.float_or("spinning", 0.0).to_radians();
    let dir_rand = (params.float_or("directionRandomness", 10.0) / 100.0).clamp(0.0, 1.0);
    let speed_rand = (params.float_or("speedRandomness", 10.0) / 100.0).clamp(0.0, 1.0);
    let obj_mode = params.int_or("object", 1).clamp(0, 3);
    let tris_mode = if params.values.contains_key("object") {
        obj_mode <= 1
    } else {
        params.int_or("sectorShape", 0) != 0
    };
    let depth_sort = params.bool_or("enableDepthSort", true);
    let raw_seed = if params.values.contains_key("randomSeed") {
        params.int_or("randomSeed", 1)
    } else {
        params.int_or("seed", 1)
    };
    let seed = (raw_seed as u32).wrapping_mul(0x632b_e5ab);

    let max_pieces = 8192usize;
    let per = if tris_mode { 2usize } else { 1usize };
    let mut g = spacing;
    let mut cols = (width / g).ceil().max(1.0) as usize;
    let mut rows = (height / g).ceil().max(1.0) as usize;
    while cols * rows * per > max_pieces {
        g *= 1.25;
        cols = (width / g).ceil().max(1.0) as usize;
        rows = (height / g).ceil().max(1.0) as usize;
    }

    let fcx = fc[0] * width;
    let fcy = fc[1] * height;
    let maxd = width.max(height).max(1.0);
    let cam_dist = maxd * 1.5;

    struct Piece {
        pub(super) index: u32,
        pub(super) z: f32,
        pub(super) tris: Vec<PollyVertex>,
    }
    let total = cols * rows * per;
    let mut pieces: Vec<Piece> = Vec::with_capacity(total);

    for n in 0..total {
        let cell = n / per;
        let ci = cell % cols;
        let cj = cell / cols;
        let x0 = (ci as f32) * g;
        let y0 = (cj as f32) * g;
        let corners: Vec<[f32; 2]> = if !tris_mode {
            vec![[x0, y0], [x0 + g, y0], [x0 + g, y0 + g], [x0, y0 + g]]
        } else if n % 2 == 0 {
            vec![[x0, y0], [x0 + g, y0], [x0, y0 + g]]
        } else {
            vec![[x0 + g, y0], [x0 + g, y0 + g], [x0, y0 + g]]
        };

        let inv_n = 1.0 / (corners.len() as f32);
        let cx: f32 = corners.iter().map(|p| p[0]).sum::<f32>() * inv_n;
        let cy: f32 = corners.iter().map(|p| p[1]).sum::<f32>() * inv_n;
        let cuv = [cx / width.max(1.0), cy / height.max(1.0)];

        let nu = n as u32;
        let h1 = polly_hash01(nu, 1, seed) * 2.0 - 1.0;
        let h2 = polly_hash01(nu, 2, seed) * 2.0 - 1.0;
        let h3 = polly_hash01(nu, 3, seed);
        let h4 = polly_hash01(nu, 4, seed) * 2.0 - 1.0;
        let h5 = polly_hash01(nu, 5, seed) * 2.0 - 1.0;
        let h6 = polly_hash01(nu, 6, seed) * 2.0 - 1.0;
        let h7 = polly_hash01(nu, 7, seed);

        let dx = cx - fcx;
        let dy = cy - fcy;
        let dist = dx.hypot(dy).max(1e-6);
        let ang = dy.atan2(dx) + dir_rand * std::f32::consts::PI * h1;
        let speed =
            (force / 100.0) * 0.6 * maxd / (1.0 + dist / (0.5 * maxd)) * (1.0 + speed_rand * h2);
        let vz = -speed * 0.5 * h3;
        let px = cx + ang.cos() * speed * t;
        let py = cy + ang.sin() * speed * t + 0.25 * gravity * height * t * t;
        let pz = vz * t;

        let rot = polly_rot_axis3(h4, h5, h6, t * (std::f32::consts::PI * h7 + spin_rad));
        let shade = (0.35 + 0.65 * rot[2][2]).max(0.0);

        let ox = width * 0.5;
        let oy = height * 0.5;
        let project = |pt: [f32; 2]| -> PollyVertex {
            let lx = pt[0] - cx;
            let ly = pt[1] - cy;
            let wx = rot[0][0] * lx + rot[0][1] * ly + px;
            let wy = rot[1][0] * lx + rot[1][1] * ly + py;
            let wz = rot[2][0] * lx + rot[2][1] * ly + pz;
            let s = cam_dist / (cam_dist - wz).max(cam_dist * 0.05);
            let sx_px = ox + (wx - ox) * s;
            let sy_px = oy + (wy - oy) * s;
            PollyVertex {
                pos: [
                    (sx_px / width.max(1.0)) * 2.0 - 1.0,
                    1.0 - (sy_px / height.max(1.0)) * 2.0,
                ],
                luv: [pt[0] / width.max(1.0), pt[1] / height.max(1.0)],
                cuv,
                shade,
            }
        };

        let pverts: Vec<PollyVertex> = corners.into_iter().map(project).collect();
        let tris = if pverts.len() == 3 {
            pverts
        } else {
            vec![
                pverts[0], pverts[1], pverts[2], pverts[0], pverts[2], pverts[3],
            ]
        };
        pieces.push(Piece {
            index: nu,
            z: pz,
            tris,
        });
    }

    if depth_sort {
        pieces.sort_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.index.cmp(&b.index)));
    }
    let mut verts = Vec::with_capacity(pieces.len() * 6);
    for p in pieces {
        verts.extend(p.tris);
    }
    verts
}

impl EffectRegistry {
    /// 3D projected shattered-polygon mesh runner for `ccpixelpolly`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_pixel_polly(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        params: &EffectParams,
        targets: &EffectTargets<'_>,
        width: u32,
        height: u32,
    ) -> Result<(), EffectError> {
        let u = pack_effect_uniforms("ccpixelpolly", params, false, false);
        let t = u.p0[0];
        if t <= 1e-5 {
            let canonical = self.ensure_pipeline(device, "ccpixelpolly", false)?;
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u,
                targets.input,
                targets.output,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            return Ok(());
        }

        let verts = build_pixel_polly_mesh(params, width as f32, height as f32, t);
        if verts.is_empty() {
            let canonical = self.ensure_pipeline(device, "ccpixelpolly", false)?;
            self.encode_pass(
                device,
                encoder,
                (canonical, false, self.format),
                &u,
                targets.input,
                targets.output,
                None,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
            return Ok(());
        }

        if self.polly_mesh_pipeline.is_none() {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-effect-ccpixelpolly-mesh"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER_POLLY_MESH_WGSL)),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-effect-ccpixelpolly-mesh"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<PollyVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x2,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x2,
                                offset: 8,
                                shader_location: 1,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x2,
                                offset: 16,
                                shader_location: 2,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32,
                                offset: 24,
                                shader_location: 3,
                            },
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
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
            });
            self.polly_mesh_pipeline = Some(pipeline);
        }

        let vb_bytes: &[u8] = bytemuck::cast_slice(&verts);
        let vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-polly-vb"),
            size: vb_bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: true,
        });
        {
            let mut mapped = vb
                .slice(..)
                .get_mapped_range_mut()
                .expect("mapped polly vertex buffer");
            mapped.copy_from_slice(vb_bytes);
        }
        vb.unmap();

        let uniform = self.uniform(device, &u);
        let bind_group = self.create_bind_group(
            device,
            &uniform,
            targets.input,
            &self.fallback_view,
            &self.fallback_view,
        );
        let pipeline = self
            .polly_mesh_pipeline
            .as_ref()
            .expect("polly mesh pipeline compiled");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("zc-ccpixelpolly-mesh"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: targets.output,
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        pass.draw(0..(verts.len() as u32), 0..1);
        Ok(())
    }
}

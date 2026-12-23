use super::*;

impl Scene3DRenderer {
    /// Compiles and caches a custom 3D WGSL material shader under `key`.
    ///
    /// `wgsl_fragment_body` must define:
    /// ```wgsl
    /// fn custom_material_fs(
    ///     world_pos: vec3<f32>,
    ///     world_normal: vec3<f32>,
    ///     uv: vec2<f32>,
    ///     vertex_color: vec4<f32>,
    ///     camera_pos: vec3<f32>,
    ///     time: f32,
    ///     params_a: vec4<f32>,
    ///     params_b: vec4<f32>,
    /// ) -> vec4<f32>
    /// ```
    /// Invalid WGSL returns `Err(RenderError::Shader(_))` without panicking.
    pub fn register_custom_material_shader(
        &mut self,
        ctx: &GpuContext,
        key: &str,
        wgsl_fragment_body: &str,
    ) -> Result<(), RenderError> {
        let full_src = format!(
            "{CUSTOM_MATERIAL_3D_PRELUDE}\n{wgsl_fragment_body}\n{CUSTOM_MATERIAL_3D_EPILOGUE}"
        );
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render custom 3d material wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Owned(full_src)),
            });
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(err) = crate::context::pop_validation_error(scope) {
            return Err(RenderError::Shader(format!(
                "custom 3D material '{key}' compilation failed: {err}"
            )));
        }
        // Evict stale pipelines for this key so subsequent draws rebuild with the new shader.
        self.custom_material_pipelines
            .retain(|k, _| k.shader_key != key);
        self.custom_material_shaders.insert(key.to_owned(), module);
        Ok(())
    }

    /// Draws a 3D mesh using a previously registered custom 3D WGSL material shader directly into
    /// `(color_target, depth_target)` with `LoadOp::Load` (preserving existing 3D color and depth).
    pub fn render_custom_material_mesh(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        camera: &CameraParams,
        shader_key: &str,
        draw: &CustomMaterial3DDrawCall<'_>,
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
        if !self.custom_material_shaders.contains_key(shader_key) {
            return Err(RenderError::Shader(format!(
                "custom 3D material shader '{shader_key}' is not registered"
            )));
        }
        if draw.mesh.index_count == 0 {
            return Ok(());
        }

        let neg_scale = mat4_upper3x3_det(draw.model) < 0.0;
        let key = CustomMaterialPipelineKey {
            shader_key: shader_key.to_owned(),
            format: color_target.format,
            side: effective_cull_side(draw.side, neg_scale),
            blend: draw.blend,
        };
        self.ensure_custom_material_pipeline(ctx, &key)?;
        let pipeline = &self.custom_material_pipelines[&key];
        let bgl = pipeline.get_bind_group_layout(0);

        let u = CustomShader3DUniforms {
            view_proj: camera.view_proj,
            model: draw.model,
            normal_matrix: draw.normal_matrix,
            camera_pos_time: [
                camera.eye_position[0],
                camera.eye_position[1],
                camera.eye_position[2],
                draw.time,
            ],
            params_a: draw.params_a,
            params_b: draw.params_b,
        };
        let ubo = ctx.uniform(bytemuck::bytes_of(&u));
        let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-render custom 3d mat bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ubo.binding(),
            }],
        });

        let mut encoder = ctx.user_shader_encoder();
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zc-render custom 3d mat pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_target.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(pipeline);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
            rpass.set_vertex_buffer(1, draw.mesh.color_buffer.slice(..));
            rpass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..draw.mesh.index_count, 0, 0..1);
        }
        drop(encoder);
        Ok(())
    }

    /// Compiles and caches a GLSL ES 1.00 custom 3D material shader (translated via `zc-shader`)
    /// under `key`, generating a matching WGSL vertex shader whose `@location(N)` outputs bind
    /// `vUv`, `vUvScaled`, `vNormal`, `vPosition`, `vColor`, and any custom varyings.
    pub fn register_glsl_custom_material_shader(
        &mut self,
        ctx: &GpuContext,
        key: &str,
        compiled: &CompiledCustomShader,
    ) -> Result<(), RenderError> {
        validate_material_sampled_texture_budget(
            compiled.texture_bindings.len() as u32,
            ctx.device.limits().max_sampled_textures_per_shader_stage,
        )
        .map_err(|err| {
            RenderError::Shader(format!(
                "GLSL custom 3D material '{key}' texture budget error: {err}"
            ))
        })?;
        let vert_src = build_glsl_custom_3d_vertex_wgsl(&compiled.glsl450_source);
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let vert_module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render glsl custom 3d vert wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Owned(vert_src)),
            });
        let frag_module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render glsl custom 3d frag wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(&compiled.wgsl)),
            });
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(err) = crate::context::pop_validation_error(scope) {
            return Err(RenderError::Shader(format!(
                "GLSL custom 3D material '{key}' compilation failed: {err}"
            )));
        }

        let mut frag_entries: Vec<wgpu::BindGroupLayoutEntry> = Vec::new();
        if compiled.uniform_layout.byte_size > 0 {
            frag_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
        }
        for tb in &compiled.texture_bindings {
            frag_entries.push(wgpu::BindGroupLayoutEntry {
                binding: tb.texture_binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
            frag_entries.push(wgpu::BindGroupLayoutEntry {
                binding: tb.sampler_binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
        }
        let frag_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("zc-render glsl custom 3d frag bgl"),
                entries: &frag_entries,
            });
        let pipeline_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("zc-render glsl custom 3d pipeline layout"),
                bind_group_layouts: &[Some(&frag_bgl), Some(&self.glsl_custom_xform_bgl)],
                immediate_size: 0,
            });

        self.glsl_custom_pipelines
            .retain(|k, _| k.shader_key != key);
        self.glsl_custom_shaders.insert(
            key.to_owned(),
            RegisteredGlslCustom3D {
                vert_module,
                frag_module,
                frag_bgl,
                pipeline_layout,
                uniform_layout: compiled.uniform_layout.clone(),
                texture_bindings: compiled.texture_bindings.clone(),
            },
        );
        Ok(())
    }

    /// Draws a 3D mesh using a registered GLSL ES 1.00 custom material shader directly into
    /// `(color_target, depth_target)` with `LoadOp::Load`.
    pub fn render_glsl_custom_material_mesh(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        camera: &CameraParams,
        shader_key: &str,
        draw: &GlslCustomMaterial3DDrawCall<'_>,
    ) -> Result<(), RenderError> {
        let empty: BTreeMap<String, &wgpu::TextureView> = BTreeMap::new();
        self.render_glsl_custom_material_mesh_with_textures(
            ctx,
            color_target,
            depth_target,
            camera,
            shader_key,
            draw,
            &empty,
        )
    }

    /// Draws a 3D mesh using a registered GLSL ES 1.00 custom material shader with explicit
    /// named `sampler2D` texture bindings (falling back to `fallback_white` only when unbound).
    #[allow(clippy::too_many_arguments)]
    pub fn render_glsl_custom_material_mesh_with_textures(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        camera: &CameraParams,
        shader_key: &str,
        draw: &GlslCustomMaterial3DDrawCall<'_>,
        textures: &BTreeMap<String, &wgpu::TextureView>,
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
        if !self.glsl_custom_shaders.contains_key(shader_key) {
            return Err(RenderError::Shader(format!(
                "GLSL custom 3D material shader '{shader_key}' is not registered"
            )));
        }
        if draw.mesh.index_count == 0 {
            return Ok(());
        }

        let neg_scale = mat4_upper3x3_det(draw.model) < 0.0;
        let key = CustomMaterialPipelineKey {
            shader_key: shader_key.to_owned(),
            format: color_target.format,
            side: effective_cull_side(draw.side, neg_scale),
            blend: draw.blend,
        };
        self.ensure_glsl_custom_material_pipeline(ctx, &key)?;
        let entry = &self.glsl_custom_shaders[shader_key];
        let pipeline = &self.glsl_custom_pipelines[&key];

        let ubo_opt = if entry.uniform_layout.byte_size > 0 {
            let bytes = pack_uniforms(&entry.uniform_layout, draw.uniform_values);
            Some(ctx.uniform(&bytes))
        } else {
            None
        };
        let mut frag_bg_entries: Vec<wgpu::BindGroupEntry<'_>> = Vec::new();
        if let Some(ubo) = ubo_opt.as_ref() {
            frag_bg_entries.push(wgpu::BindGroupEntry {
                binding: 0,
                resource: ubo.binding(),
            });
        }
        for tb in &entry.texture_bindings {
            let resolved_view = textures
                .get(&tb.name)
                .copied()
                .or_else(|| {
                    textures
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&tb.name))
                        .map(|(_, v)| *v)
                })
                .unwrap_or(&self.fallback_white.view);
            frag_bg_entries.push(wgpu::BindGroupEntry {
                binding: tb.texture_binding,
                resource: wgpu::BindingResource::TextureView(resolved_view),
            });
            frag_bg_entries.push(wgpu::BindGroupEntry {
                binding: tb.sampler_binding,
                resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
            });
        }
        let frag_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-render glsl custom 3d frag bg"),
            layout: &entry.frag_bgl,
            entries: &frag_bg_entries,
        });

        let xform = GlslCustom3DTransformUniforms {
            view_proj: camera.view_proj,
            model: draw.model,
            normal_matrix: draw.normal_matrix,
            camera_pos_pad: [
                camera.eye_position[0],
                camera.eye_position[1],
                camera.eye_position[2],
                0.0,
            ],
        };
        let xform_ubo = ctx.uniform(bytemuck::bytes_of(&xform));
        let xform_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("zc-render glsl custom 3d xform bg"),
            layout: &self.glsl_custom_xform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: xform_ubo.binding(),
            }],
        });

        let mut encoder = ctx.user_shader_encoder();
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zc-render glsl custom 3d mat pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_target.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(pipeline);
            rpass.set_bind_group(0, &frag_bg, &[]);
            rpass.set_bind_group(1, &xform_bg, &[]);
            rpass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
            rpass.set_vertex_buffer(1, draw.mesh.color_buffer.slice(..));
            rpass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..draw.mesh.index_count, 0, 0..1);
        }
        drop(encoder);
        Ok(())
    }

    pub(crate) fn ensure_glsl_custom_material_pipeline(
        &mut self,
        ctx: &GpuContext,
        key: &CustomMaterialPipelineKey,
    ) -> Result<(), RenderError> {
        if self.glsl_custom_pipelines.contains_key(key) {
            return Ok(());
        }
        let entry = self
            .glsl_custom_shaders
            .get(&key.shader_key)
            .ok_or_else(|| {
                RenderError::Shader(format!(
                    "GLSL custom 3D material shader '{}' is not registered",
                    key.shader_key
                ))
            })?;
        let cull_mode = match key.side {
            CullSide::Front => Some(wgpu::Face::Back),
            CullSide::Back => Some(wgpu::Face::Front),
            CullSide::Both => None,
        };
        // GLSL ES 1.00 fragment shaders output straight RGBA in `gl_FragColor`.
        let (blend_state, depth_write) = match key.blend {
            MaterialBlend::Opaque => (wgpu::BlendState::REPLACE, true),
            MaterialBlend::Normal => (wgpu::BlendState::ALPHA_BLENDING, false),
            other => material_blend_state(other),
        };
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-render glsl custom 3d material pipeline"),
                layout: Some(&entry.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &entry.vert_module,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(MeshVertex::layout()), Some(MeshVertexColor::layout())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &entry.frag_module,
                    entry_point: Some("main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: key.format,
                        blend: Some(blend_state),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(err) = crate::context::pop_validation_error(scope) {
            return Err(RenderError::Shader(format!(
                "GLSL custom 3D material '{}' pipeline failed: {err}",
                key.shader_key
            )));
        }
        self.glsl_custom_pipelines.insert(key.clone(), pipeline);
        Ok(())
    }

    pub(crate) fn ensure_custom_material_pipeline(
        &mut self,
        ctx: &GpuContext,
        key: &CustomMaterialPipelineKey,
    ) -> Result<(), RenderError> {
        if self.custom_material_pipelines.contains_key(key) {
            return Ok(());
        }
        let module = self
            .custom_material_shaders
            .get(&key.shader_key)
            .ok_or_else(|| {
                RenderError::Shader(format!(
                    "custom 3D material shader '{}' is not registered",
                    key.shader_key
                ))
            })?;
        let cull_mode = match key.side {
            CullSide::Front => Some(wgpu::Face::Back),
            CullSide::Back => Some(wgpu::Face::Front),
            CullSide::Both => None,
        };
        let (blend_state, depth_write) = material_blend_state(key.blend);
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-render custom 3d material pipeline"),
                layout: None,
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(MeshVertex::layout()), Some(MeshVertexColor::layout())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: key.format,
                        blend: Some(blend_state),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        #[cfg(not(target_arch = "wasm32"))]
        let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(err) = crate::context::pop_validation_error(scope) {
            return Err(RenderError::Shader(format!(
                "custom 3D material '{}' pipeline error: {err}",
                key.shader_key
            )));
        }
        self.custom_material_pipelines.insert(key.clone(), pipeline);
        Ok(())
    }
}

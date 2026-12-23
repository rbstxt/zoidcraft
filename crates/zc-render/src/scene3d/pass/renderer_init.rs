use super::*;

/// Forward 3D `wgpu` renderer with multi-light + omni point PCF shadows,
/// dynamic shadow map sizing, Material+ surface shading (AO, Cel, Fresnel, Color Ramp,
/// Procedural Bump Noise, UV Projections, Environment Reflection), per-vertex colors,
/// multi-slot materials, Camera+ 3-pass bokeh DOF, depth-occluded Optical Flares,
/// 3D custom shader materials, editing-camera gizmos, and instanced billboard particles.
pub struct Scene3DRenderer {
    pub(crate) shadow_shader: wgpu::ShaderModule,
    pub(crate) mesh_shader: wgpu::ShaderModule,
    pub(crate) lines_shader: wgpu::ShaderModule,
    pub(crate) particle_shader: wgpu::ShaderModule,
    pub(crate) dof_tile_shader: wgpu::ShaderModule,
    pub(crate) dof_dilate_shader: wgpu::ShaderModule,
    pub(crate) dof_composite_shader: wgpu::ShaderModule,
    pub(crate) optical_flare_shader: wgpu::ShaderModule,
    pub(crate) shadow_bgl: wgpu::BindGroupLayout,
    pub(crate) shadow_pipeline_current: wgpu::RenderPipeline,
    pub(crate) shadow_pipeline_legacy: wgpu::RenderPipeline,
    pub(crate) mesh_scene_bgl: wgpu::BindGroupLayout,
    pub(crate) mesh_obj_bgl: wgpu::BindGroupLayout,
    pub(crate) mesh_pipeline_layout: wgpu::PipelineLayout,
    pub(crate) mesh_pipelines: HashMap<MeshPipelineKey, wgpu::RenderPipeline>,
    pub(crate) lines_pipelines: HashMap<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
    pub(crate) particle_pipelines: HashMap<ParticlePipelineKey, wgpu::RenderPipeline>,
    pub(crate) dof_tile_bgl: wgpu::BindGroupLayout,
    pub(crate) dof_composite_bgl: wgpu::BindGroupLayout,
    pub(crate) dof_tile_pipeline: wgpu::RenderPipeline,
    pub(crate) dof_dilate_pipeline: wgpu::RenderPipeline,
    pub(crate) dof_composite_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(crate) optical_flare_bgl: wgpu::BindGroupLayout,
    pub(crate) optical_flare_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(crate) cube_to_equirect_bgl: wgpu::BindGroupLayout,
    pub(crate) cube_to_equirect_pipeline: wgpu::RenderPipeline,
    pub(crate) custom_material_shaders: HashMap<String, wgpu::ShaderModule>,
    pub(crate) custom_material_pipelines: HashMap<CustomMaterialPipelineKey, wgpu::RenderPipeline>,
    pub(crate) glsl_custom_xform_bgl: wgpu::BindGroupLayout,
    pub(crate) glsl_custom_shaders: HashMap<String, RegisteredGlslCustom3D>,
    pub(crate) glsl_custom_pipelines: HashMap<CustomMaterialPipelineKey, wgpu::RenderPipeline>,
    pub(crate) shadow_map_size_2d: u32,
    pub(crate) point_shadow_map_size: u32,
    pub(crate) _shadow_maps_2d_tex: wgpu::Texture,
    pub(crate) shadow_maps_2d_array_view: wgpu::TextureView,
    pub(crate) shadow_maps_2d_layer_views: Vec<wgpu::TextureView>,
    pub(crate) _point_shadow_maps_tex: wgpu::Texture,
    pub(crate) point_shadow_maps_array_view: wgpu::TextureView,
    pub(crate) point_shadow_maps_layer_views: Vec<wgpu::TextureView>,
    pub(crate) _ies_empty_tex: wgpu::Texture,
    pub(crate) ies_empty_view: wgpu::TextureView,
    pub(crate) ies_atlas_cache: HashMap<IesAtlasCacheKey, CachedIesAtlas>,
    pub(crate) ies_cache_tick: u64,
    pub(crate) _ltc1_tex: wgpu::Texture,
    pub(crate) ltc1_view: wgpu::TextureView,
    pub(crate) _ltc2_tex: wgpu::Texture,
    pub(crate) ltc2_view: wgpu::TextureView,
    pub(crate) shadow_initialized: bool,
    pub(crate) shadow_2d_dirty: [bool; MAX_SHADOW_MAPS_2D],
    pub(crate) point_shadow_dirty: [bool; MAX_POINT_SHADOW_LIGHTS],
    pub(crate) shadow_2d_fingerprints: [Option<u64>; MAX_SHADOW_MAPS_2D],
    pub(crate) point_shadow_fingerprints: [Option<u64>; MAX_POINT_SHADOW_LIGHTS],
    pub(crate) shadow_sampler: wgpu::Sampler,
    pub(crate) linear_sampler: wgpu::Sampler,
    pub(crate) ltc_sampler: wgpu::Sampler,
    pub(crate) clamp_sampler: wgpu::Sampler,
    pub(crate) mirror_sampler: wgpu::Sampler,
    pub(crate) depth_nearest_sampler: wgpu::Sampler,
    pub(crate) fallback_white: RenderTarget,
    pub(crate) fallback_normal: RenderTarget,
    pub(crate) fallback_particle: RenderTarget,
    pub(crate) dof_color_target: Option<RenderTarget>,
    pub(crate) dof_tile_target: Option<RenderTarget>,
    pub(crate) dof_dilate_target: Option<RenderTarget>,
    pub(crate) msaa_attachments: Option<SceneMsaaAttachments>,
    pub(crate) grid_vertex_buffer: wgpu::Buffer,
    pub(crate) grid_vertex_count: u32,
}

impl Scene3DRenderer {
    /// Initializes shaders, multi-light shadow arrays, default textures, DOF passes,
    /// Optical Flares pass, and editor grid geometry.
    pub fn new(ctx: &GpuContext) -> Result<Self, RenderError> {
        let shadow_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d shadow wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADOW_WGSL)),
            });
        let mesh_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d forward wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SCENE3D_WGSL)),
            });
        let lines_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d lines wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(LINES_WGSL)),
            });
        let particle_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d particles wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(PARTICLE_WGSL)),
            });
        let dof_tile_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d dof tile wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(DOF_TILE_WGSL)),
            });
        let dof_dilate_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d dof dilate wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(DOF_DILATE_WGSL)),
            });
        let dof_composite_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d dof composite wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(DOF_COMPOSITE_WGSL)),
            });
        let optical_flare_shader = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("zc-render scene3d optical flare wgsl"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(OPTICAL_FLARE_WGSL)),
            });
        let cube_to_equirect_shader =
            ctx.device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("zc-render scene3d cube to equirect wgsl"),
                    source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(CUBE_TO_EQUIRECT_WGSL)),
                });

        let stage_texture_limit = ctx.device.limits().max_sampled_textures_per_shader_stage;
        validate_material_sampled_texture_budget(
            SCENE3D_MESH_OBJECT_SAMPLED_TEXTURES,
            stage_texture_limit,
        )?;

        let shadow_bgl = create_shadow_bind_group_layout(ctx);
        let shadow_pipeline_layout =
            ctx.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("zc-render shadow pipeline layout"),
                    bind_group_layouts: &[Some(&shadow_bgl)],
                    immediate_size: 0,
                });
        let shadow_pipeline_current = create_shadow_pipeline(
            ctx,
            &shadow_shader,
            &shadow_pipeline_layout,
            CompatMode::Current,
        );
        let shadow_pipeline_legacy = create_shadow_pipeline(
            ctx,
            &shadow_shader,
            &shadow_pipeline_layout,
            CompatMode::Legacy,
        );
        let dof_tile_bgl = create_dof_tile_bind_group_layout(ctx);
        let dof_tile_layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("zc-render dof tile pipeline layout"),
                bind_group_layouts: &[Some(&dof_tile_bgl)],
                immediate_size: 0,
            });
        let dof_tile_pipeline = create_fullscreen_pipeline(
            ctx,
            Some(&dof_tile_layout),
            &dof_tile_shader,
            wgpu::TextureFormat::Rgba8Unorm,
            "zc-render dof tile pipeline",
        );
        let dof_dilate_pipeline = create_fullscreen_pipeline(
            ctx,
            None,
            &dof_dilate_shader,
            wgpu::TextureFormat::Rgba8Unorm,
            "zc-render dof dilate pipeline",
        );
        let dof_composite_bgl = create_dof_composite_bind_group_layout(ctx);
        let optical_flare_bgl = create_optical_flare_bind_group_layout(ctx);
        let cube_face_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let cube_to_equirect_bgl =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("zc-render cube to equirect bgl"),
                    entries: &[
                        cube_face_entry(0),
                        cube_face_entry(1),
                        cube_face_entry(2),
                        cube_face_entry(3),
                        cube_face_entry(4),
                        cube_face_entry(5),
                        wgpu::BindGroupLayoutEntry {
                            binding: 6,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                });
        let cube_to_equirect_layout =
            ctx.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("zc-render cube to equirect pipeline layout"),
                    bind_group_layouts: &[Some(&cube_to_equirect_bgl)],
                    immediate_size: 0,
                });
        let cube_to_equirect_pipeline = create_fullscreen_pipeline(
            ctx,
            Some(&cube_to_equirect_layout),
            &cube_to_equirect_shader,
            wgpu::TextureFormat::Rgba8Unorm,
            "zc-render cube to equirect pipeline",
        );
        let glsl_custom_xform_bgl =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("zc-render glsl custom 3d xform bgl"),
                    entries: &[wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    }],
                });

        let initial_shadow_size = clamp_shadow_map_size(ctx, SHADOW_MAP_SIZE);
        let initial_point_shadow_size = clamp_shadow_map_size(ctx, POINT_SHADOW_MAP_SIZE).min(2048);
        let (shadow_maps_2d_tex, shadow_maps_2d_array_view, shadow_maps_2d_layer_views) =
            create_depth_array_texture(
                ctx,
                initial_shadow_size,
                MAX_SHADOW_MAPS_2D as u32,
                "zc-render 2d shadow map array",
            );
        let (point_shadow_maps_tex, point_shadow_maps_array_view, point_shadow_maps_layer_views) =
            create_depth_array_texture(
                ctx,
                initial_point_shadow_size,
                (MAX_POINT_SHADOW_LIGHTS * 6) as u32,
                "zc-render point shadow map array",
            );
        // Scenes without photometric lights bind this constant black 1x1 texture.
        // Real atlases are cached per scene-content key below, so a scene without
        // IES lights performs no atlas allocation or upload at all.
        let ies_empty_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zc-render empty IES photometric atlas"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &ies_empty_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0, 0, 0, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let ies_empty_view = ies_empty_tex.create_view(&wgpu::TextureViewDescriptor::default());

        // Three.js r91 Linearly Transformed Cosine tables, converted offline from
        // RGBA32F to little-endian RGBA16F. The source tables are MIT licensed
        // (assets/ltc/LICENSE.txt) and are identical to Zoidium's bundled copy.
        const LTC_TABLE_SIZE: u32 = 64;
        static LTC1_RGBA16F: &[u8] = include_bytes!("../../../assets/ltc/ltc1.f16le");
        static LTC2_RGBA16F: &[u8] = include_bytes!("../../../assets/ltc/ltc2.f16le");
        let create_ltc_texture = |label: &str, bytes: &[u8]| {
            let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: LTC_TABLE_SIZE,
                    height: LTC_TABLE_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            ctx.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(LTC_TABLE_SIZE * 8),
                    rows_per_image: Some(LTC_TABLE_SIZE),
                },
                wgpu::Extent3d {
                    width: LTC_TABLE_SIZE,
                    height: LTC_TABLE_SIZE,
                    depth_or_array_layers: 1,
                },
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };
        let (_ltc1_tex, ltc1_view) = create_ltc_texture("zc-render LTC matrix table", LTC1_RGBA16F);
        let (_ltc2_tex, ltc2_view) =
            create_ltc_texture("zc-render LTC fresnel table", LTC2_RGBA16F);

        let shadow_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render shadow comparison sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let linear_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render linear repeat sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let clamp_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render linear clamp sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let ltc_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render LTC lookup sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            // Zoidium's r91 table textures use linear minification and nearest
            // magnification rather than bilinear interpolation in both modes.
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let mirror_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render linear mirror-repeat sampler"),
            address_mode_u: wgpu::AddressMode::MirrorRepeat,
            address_mode_v: wgpu::AddressMode::MirrorRepeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let depth_nearest_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("zc-render depth nearest clamp sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: None,
            ..Default::default()
        });

        let fallback_white =
            ctx.create_rgba8_texture("zc-render fallback white", 1, 1, &[255, 255, 255, 255])?;
        let fallback_normal =
            ctx.create_rgba8_texture("zc-render fallback normal", 1, 1, &[128, 128, 255, 255])?;
        let fallback_particle = create_soft_circle_sprite(ctx)?;

        let grid_verts = build_editor_grid_and_axes();
        let grid_bytes = bytemuck::cast_slice(&grid_verts);
        let grid_vertex_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zc-render editor grid vertices"),
            size: grid_bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue.write_buffer(&grid_vertex_buffer, 0, grid_bytes);

        let mesh_scene_bgl =
            ctx.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("zc-render scene3d group0 layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Depth,
                                view_dimension: wgpu::TextureViewDimension::D2Array,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Depth,
                                view_dimension: wgpu::TextureViewDimension::D2Array,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 4,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 5,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 6,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 7,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 8,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                });

        let tex2d_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let mesh_obj_bgl = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("zc-render scene3d group1 layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    tex2d_entry(1),
                    tex2d_entry(2),
                    tex2d_entry(3),
                    sampler_entry(4),
                    tex2d_entry(5),
                    tex2d_entry(6),
                    tex2d_entry(7),
                    tex2d_entry(8),
                    tex2d_entry(9),
                    sampler_entry(10),
                    tex2d_entry(11),
                ],
            });
        let mesh_pipeline_layout =
            ctx.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("zc-render scene3d mesh pipeline layout"),
                    bind_group_layouts: &[Some(&mesh_scene_bgl), Some(&mesh_obj_bgl)],
                    immediate_size: 0,
                });

        Ok(Self {
            shadow_shader,
            mesh_shader,
            lines_shader,
            particle_shader,
            dof_tile_shader,
            dof_dilate_shader,
            dof_composite_shader,
            optical_flare_shader,
            shadow_bgl,
            shadow_pipeline_current,
            shadow_pipeline_legacy,
            mesh_scene_bgl,
            mesh_obj_bgl,
            mesh_pipeline_layout,
            mesh_pipelines: HashMap::new(),
            lines_pipelines: HashMap::new(),
            particle_pipelines: HashMap::new(),
            dof_tile_bgl,
            dof_composite_bgl,
            dof_tile_pipeline,
            dof_dilate_pipeline,
            dof_composite_pipelines: HashMap::new(),
            optical_flare_bgl,
            optical_flare_pipelines: HashMap::new(),
            cube_to_equirect_bgl,
            cube_to_equirect_pipeline,
            custom_material_shaders: HashMap::new(),
            custom_material_pipelines: HashMap::new(),
            glsl_custom_xform_bgl,
            glsl_custom_shaders: HashMap::new(),
            glsl_custom_pipelines: HashMap::new(),
            shadow_map_size_2d: initial_shadow_size,
            point_shadow_map_size: initial_point_shadow_size,
            _shadow_maps_2d_tex: shadow_maps_2d_tex,
            shadow_maps_2d_array_view,
            shadow_maps_2d_layer_views,
            _point_shadow_maps_tex: point_shadow_maps_tex,
            point_shadow_maps_array_view,
            point_shadow_maps_layer_views,
            _ies_empty_tex: ies_empty_tex,
            ies_empty_view,
            ies_atlas_cache: HashMap::new(),
            ies_cache_tick: 0,
            _ltc1_tex,
            ltc1_view,
            _ltc2_tex,
            ltc2_view,
            shadow_initialized: false,
            shadow_2d_dirty: [false; MAX_SHADOW_MAPS_2D],
            point_shadow_dirty: [false; MAX_POINT_SHADOW_LIGHTS],
            shadow_2d_fingerprints: [None; MAX_SHADOW_MAPS_2D],
            point_shadow_fingerprints: [None; MAX_POINT_SHADOW_LIGHTS],
            shadow_sampler,
            linear_sampler,
            ltc_sampler,
            clamp_sampler,
            mirror_sampler,
            depth_nearest_sampler,
            fallback_white,
            fallback_normal,
            fallback_particle,
            dof_color_target: None,
            dof_tile_target: None,
            dof_dilate_target: None,
            msaa_attachments: None,
            grid_vertex_buffer,
            grid_vertex_count: grid_verts.len() as u32,
        })
    }
}

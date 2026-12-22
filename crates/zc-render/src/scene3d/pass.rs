//! `Scene3DRenderer` state plus the main mesh, shadow, line, particle and custom-material passes.

use super::*;

const SCENE_MSAA_SAMPLE_COUNT: u32 = 4;

struct SceneMsaaAttachments {
    size: wgpu::Extent3d,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

const IES_ATLAS_CACHE_MAX: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct IesAtlasCacheKey {
    present_bits: u16,
    profile_hashes: [[u8; 32]; MAX_SCENE_LIGHTS],
}

impl IesAtlasCacheKey {
    fn from_lights(lights: &[SceneLight]) -> Option<Self> {
        let mut key = Self {
            present_bits: 0,
            profile_hashes: [[0; 32]; MAX_SCENE_LIGHTS],
        };
        let mut any = false;
        for (idx, light) in lights.iter().take(MAX_SCENE_LIGHTS).enumerate() {
            if let Some(profile) = light.ies_profile.as_ref() {
                key.present_bits |= 1_u16 << idx;
                key.profile_hashes[idx] = profile.content_hash;
                any = true;
            }
        }
        any.then_some(key)
    }
}

pub(crate) struct CachedIesAtlas {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    last_used: u64,
}

fn create_ies_atlas_texture(ctx: &GpuContext, label: &str) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: IES_ATLAS_WIDTH as u32,
            height: (IES_ATLAS_SLOT_HEIGHT * MAX_SCENE_LIGHTS) as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write_ies_atlas_texture(ctx: &GpuContext, texture: &wgpu::Texture, bytes: &[u8]) {
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((IES_ATLAS_WIDTH * 4) as u32),
            rows_per_image: Some((IES_ATLAS_SLOT_HEIGHT * MAX_SCENE_LIGHTS) as u32),
        },
        wgpu::Extent3d {
            width: IES_ATLAS_WIDTH as u32,
            height: (IES_ATLAS_SLOT_HEIGHT * MAX_SCENE_LIGHTS) as u32,
            depth_or_array_layers: 1,
        },
    );
}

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
    shadow_2d_fingerprints: [Option<u64>; MAX_SHADOW_MAPS_2D],
    point_shadow_fingerprints: [Option<u64>; MAX_POINT_SHADOW_LIGHTS],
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
    msaa_attachments: Option<SceneMsaaAttachments>,
    pub(crate) grid_vertex_buffer: wgpu::Buffer,
    pub(crate) grid_vertex_count: u32,
}

#[derive(Clone, Copy)]
enum ShadowLightKey {
    Matrix([[f32; 4]; 4]),
    Point {
        position: [f32; 3],
        near: f32,
        far: f32,
    },
}

fn hash_mat4(hasher: &mut std::collections::hash_map::DefaultHasher, matrix: &[[f32; 4]; 4]) {
    for row in matrix {
        for value in row {
            std::hash::Hash::hash(&value.to_bits(), hasher);
        }
    }
}

/// Exact identity of everything a shadow depth pass rasterizes. Camera motion, light colors,
/// materials and receiver settings are deliberately absent: they do not alter the depth map.
fn shadow_pass_fingerprint(
    meshes: &[MeshDrawCall<'_>],
    compat_mode: CompatMode,
    light: ShadowLightKey,
) -> u64 {
    use std::hash::Hasher;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&compat_mode, &mut hasher);
    match light {
        ShadowLightKey::Matrix(matrix) => {
            std::hash::Hash::hash(&0_u8, &mut hasher);
            hash_mat4(&mut hasher, &matrix);
        }
        ShadowLightKey::Point {
            position,
            near,
            far,
        } => {
            std::hash::Hash::hash(&1_u8, &mut hasher);
            for value in position {
                std::hash::Hash::hash(&value.to_bits(), &mut hasher);
            }
            std::hash::Hash::hash(&near.to_bits(), &mut hasher);
            std::hash::Hash::hash(&far.to_bits(), &mut hasher);
        }
    }
    let mut caster_count = 0_u32;
    for draw in meshes {
        if !draw.cast_shadow || draw.mesh.index_count == 0 {
            continue;
        }
        caster_count += 1;
        std::hash::Hash::hash(&draw.mesh.mesh_id, &mut hasher);
        std::hash::Hash::hash(&draw.mesh.index_count, &mut hasher);
        std::hash::Hash::hash(&draw.material.material_slot_filter, &mut hasher);
        hash_mat4(&mut hasher, &draw.model);
    }
    std::hash::Hash::hash(&caster_count, &mut hasher);
    hasher.finish()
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
        static LTC1_RGBA16F: &[u8] = include_bytes!("../../assets/ltc/ltc1.f16le");
        static LTC2_RGBA16F: &[u8] = include_bytes!("../../assets/ltc/ltc2.f16le");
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

    /// Returns the currently allocated 2D directional/spot shadow map resolution (in pixels).
    pub fn shadow_map_size(&self) -> u32 {
        self.shadow_map_size_2d
    }

    /// Dynamically resizes the 2D directional/spot shadow map texture array AND the omni
    /// PointLight cube-face shadow array (`0` resets to [`SHADOW_MAP_SIZE`] / [`POINT_SHADOW_MAP_SIZE`];
    /// values are safely clamped to `[256, min(4096, max_texture_dimension_2d)]` for 2D and
    /// `[256, min(2048, max_texture_dimension_2d)]` per cube face for point lights).
    pub fn set_shadow_map_size(&mut self, ctx: &GpuContext, requested_size: u32) {
        let target_2d = clamp_shadow_map_size(
            ctx,
            if requested_size == 0 {
                SHADOW_MAP_SIZE
            } else {
                requested_size
            },
        );
        let target_point = clamp_shadow_map_size(
            ctx,
            if requested_size == 0 {
                POINT_SHADOW_MAP_SIZE
            } else {
                requested_size
            },
        )
        .min(2048);

        if target_2d != self.shadow_map_size_2d {
            let (tex, array_view, layer_views) = create_depth_array_texture(
                ctx,
                target_2d,
                MAX_SHADOW_MAPS_2D as u32,
                "zc-render 2d shadow map array",
            );
            self._shadow_maps_2d_tex = tex;
            self.shadow_maps_2d_array_view = array_view;
            self.shadow_maps_2d_layer_views = layer_views;
            self.shadow_map_size_2d = target_2d;
            self.shadow_initialized = false;
        }

        if target_point != self.point_shadow_map_size {
            let (tex, array_view, layer_views) = create_depth_array_texture(
                ctx,
                target_point,
                (MAX_POINT_SHADOW_LIGHTS * 6) as u32,
                "zc-render point shadow map array",
            );
            self._point_shadow_maps_tex = tex;
            self.point_shadow_maps_array_view = array_view;
            self.point_shadow_maps_layer_views = layer_views;
            self.point_shadow_map_size = target_point;
            self.shadow_initialized = false;
        }
    }

    /// Renders a 3D scene into premultiplied RGBA `color_target` with
    /// `Depth32Float` `depth_target`.
    pub fn render(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
    ) -> Result<(), RenderError> {
        self.render_with_options(
            ctx,
            color_target,
            depth_target,
            input,
            &Scene3DRenderOptions::default(),
        )
    }

    /// Renders a 3D scene into premultiplied RGBA `color_target` with
    /// `Depth32Float` `depth_target`, plus optional editor helper wireframe lines
    /// drawn strictly when `input.editing_camera == true`.
    pub fn render_with_extra_lines(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        extra_lines: &[LineVertex],
    ) -> Result<(), RenderError> {
        self.render_with_options(
            ctx,
            color_target,
            depth_target,
            input,
            &Scene3DRenderOptions {
                extra_lines,
                ..Default::default()
            },
        )
    }

    /// Renders a 3D scene with full extended options (extra PBR+ texture maps,
    /// Camera+ 3-pass DOF post-pass, editor helper wireframes, lighting mode).
    pub fn render_with_options(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        options: &Scene3DRenderOptions<'_>,
    ) -> Result<(), RenderError> {
        self.render_with_extended_options(
            ctx,
            color_target,
            depth_target,
            input,
            &Scene3DExtendedOptions {
                base: *options,
                ..Default::default()
            },
        )
    }

    /// Renders a 3D scene with Wave 2C extended options (AO maps, dynamic shadow map size,
    /// depth-occluded Optical Flares, Material+ surface shading, multi-slot & vertex colors).
    pub fn render_with_extended_options(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        ext: &Scene3DExtendedOptions<'_>,
    ) -> Result<(), RenderError> {
        // Public callers can use the supplied depth texture in a later pass.
        self.render_scene(ctx, color_target, depth_target, input, ext, true)
    }

    pub(crate) fn render_scene(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        ext: &Scene3DExtendedOptions<'_>,
        preserve_depth: bool,
    ) -> Result<(), RenderError> {
        self.render_scene_with_aabbs(
            ctx,
            color_target,
            depth_target,
            input,
            ext,
            &[],
            preserve_depth,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_scene_with_aabbs(
        &mut self,
        ctx: &GpuContext,
        color_target: &RenderTarget,
        depth_target: &RenderTarget,
        input: &Scene3DPassInput<'_>,
        ext: &Scene3DExtendedOptions<'_>,
        mesh_world_aabbs: &[([f32; 3], [f32; 3])],
        preserve_depth: bool,
    ) -> Result<(), RenderError> {
        let options = &ext.base;
        if depth_target.format != wgpu::TextureFormat::Depth32Float {
            return Err(RenderError::UnsupportedFormat(depth_target.format));
        }
        if color_target.width != depth_target.width || color_target.height != depth_target.height {
            return Err(RenderError::InvalidDimensions {
                width: depth_target.width,
                height: depth_target.height,
            });
        }

        if ext.shadow_map_size > 0 {
            self.set_shadow_map_size(ctx, ext.shadow_map_size);
        }

        let dof_active = options.dof.filter(|d| {
            d.enabled
                && d.aperture.is_finite()
                && d.aperture > 0.0
                && ((d.near_blur_level.is_finite() && d.near_blur_level > 0.0)
                    || (d.far_blur_level.is_finite() && d.far_blur_level > 0.0))
                && !input.editing_camera
        });
        if dof_active.is_some() {
            self.ensure_dof_targets(
                ctx,
                color_target.width,
                color_target.height,
                color_target.format,
            )?;
            self.ensure_dof_composite_pipeline(ctx, color_target.format);
        }
        if !ext.optical_flares.is_empty() {
            self.ensure_optical_flare_pipeline(ctx, color_target.format);
        }

        // WebGPU guarantees 4× sampling for Rgba8Unorm and Depth32Float, with
        // color resolve only. Keep single-sample depth when a later pass needs it.
        let use_msaa = !preserve_depth
            && dof_active.is_none()
            && ext.optical_flares.is_empty()
            && color_target.format == wgpu::TextureFormat::Rgba8Unorm;
        // WebGL2 can restrict the sample counts supported by Depth32Float.
        #[cfg(target_arch = "wasm32")]
        let use_msaa = use_msaa && ctx.device.adapter_info().backend != wgpu::Backend::Gl;
        let sample_count = if use_msaa { SCENE_MSAA_SAMPLE_COUNT } else { 1 };
        if use_msaa {
            self.ensure_msaa_attachments(ctx, color_target.width, color_target.height);
        }
        let lines_pipeline_key = (color_target.format, sample_count);

        // Pre-warm all needed pipelines before encoding commands.
        for draw in input.meshes {
            let neg_scale = mat4_upper3x3_det(draw.model) < 0.0;
            let key = MeshPipelineKey {
                format: color_target.format,
                sample_count,
                side: effective_cull_side(draw.material.side, neg_scale),
                blend: draw.material.blend,
                polygon_offset_cap: draw.material.polygon_offset_cap,
            };
            self.ensure_mesh_pipeline(ctx, key);
        }
        if input.editing_camera {
            self.ensure_lines_pipeline(ctx, lines_pipeline_key);
        }
        for pdraw in input.particles {
            let key = ParticlePipelineKey {
                format: color_target.format,
                sample_count,
                blend: pdraw.blend,
            };
            self.ensure_particle_pipeline(ctx, key);
        }

        // Assign up to MAX_SHADOW_MAPS_2D Spot/Directional and MAX_POINT_SHADOW_LIGHTS Point casters.
        let shadow_assign = assign_shadow_lights_with_aabbs(
            input.lights,
            input.meshes,
            mesh_world_aabbs,
            input.compat_mode,
        );

        let mut encoder = ctx.encoder();

        // 1. Shadow map passes; layers without casters are cleared once and then left alone.
        // New arrays are cleared as a whole first: on some Metal devices, clearing the unused
        // layers after a caster pass corrupts the layer that pass just rendered.
        if !self.shadow_initialized {
            for view in self
                .shadow_maps_2d_layer_views
                .iter()
                .chain(&self.point_shadow_maps_layer_views)
            {
                clear_depth_layer(&mut encoder, view, "zc-render shadow init clear");
            }
            self.shadow_2d_dirty = [false; MAX_SHADOW_MAPS_2D];
            self.shadow_2d_fingerprints = [None; MAX_SHADOW_MAPS_2D];
            self.point_shadow_dirty = [false; MAX_POINT_SHADOW_LIGHTS];
            self.point_shadow_fingerprints = [None; MAX_POINT_SHADOW_LIGHTS];
            self.shadow_initialized = true;
        }
        {
            let has_shadow_casters = input
                .meshes
                .iter()
                .any(|draw| draw.cast_shadow && draw.mesh.index_count > 0);
            let shadow_pipeline = match input.compat_mode {
                CompatMode::Current => &self.shadow_pipeline_current,
                CompatMode::Legacy => &self.shadow_pipeline_legacy,
            };
            let shadow_bgl = &self.shadow_bgl;

            // 1a. 2D shadow array layers (Spot + Directional)
            for &(slot, light_view_proj, _) in &shadow_assign.spot_dir_casters {
                if has_shadow_casters {
                    let fingerprint = shadow_pass_fingerprint(
                        input.meshes,
                        input.compat_mode,
                        ShadowLightKey::Matrix(light_view_proj),
                    );
                    if self.shadow_2d_fingerprints[slot] != Some(fingerprint) {
                        encode_shadow_layer_pass(
                            ctx,
                            &mut encoder,
                            shadow_pipeline,
                            shadow_bgl,
                            &self.shadow_maps_2d_layer_views[slot],
                            light_view_proj,
                            input.meshes,
                            "zc-render shadow 2d pass",
                        );
                        self.shadow_2d_fingerprints[slot] = Some(fingerprint);
                        self.shadow_2d_dirty[slot] = true;
                    }
                } else if self.shadow_2d_dirty[slot] {
                    clear_depth_layer(
                        &mut encoder,
                        &self.shadow_maps_2d_layer_views[slot],
                        "zc-render shadow 2d empty clear",
                    );
                    self.shadow_2d_fingerprints[slot] = None;
                    self.shadow_2d_dirty[slot] = false;
                }
            }

            // 1b. PointLight cube-face shadow array layers (6 faces per active PointLight)
            for &(pslot, pos, near, far, _) in &shadow_assign.point_casters {
                if has_shadow_casters {
                    let faces = point_light_cube_face_matrices(pos, near, far);
                    let fingerprint = shadow_pass_fingerprint(
                        input.meshes,
                        input.compat_mode,
                        ShadowLightKey::Point {
                            position: pos,
                            near,
                            far,
                        },
                    );
                    if self.point_shadow_fingerprints[pslot] != Some(fingerprint) {
                        for (face_idx, &face_vp) in faces.iter().enumerate() {
                            let layer = pslot * 6 + face_idx;
                            encode_shadow_layer_pass(
                                ctx,
                                &mut encoder,
                                shadow_pipeline,
                                shadow_bgl,
                                &self.point_shadow_maps_layer_views[layer],
                                face_vp,
                                input.meshes,
                                "zc-render shadow point face pass",
                            );
                        }
                        self.point_shadow_fingerprints[pslot] = Some(fingerprint);
                        self.point_shadow_dirty[pslot] = true;
                    }
                } else if self.point_shadow_dirty[pslot] {
                    for face_idx in 0..6 {
                        let layer = pslot * 6 + face_idx;
                        clear_depth_layer(
                            &mut encoder,
                            &self.point_shadow_maps_layer_views[layer],
                            "zc-render shadow point empty clear",
                        );
                    }
                    self.point_shadow_fingerprints[pslot] = None;
                    self.point_shadow_dirty[pslot] = false;
                }
            }
        }

        // Photometric atlases belong to the light data, not to the renderer as a
        // whole: several scene layers can be recorded into one submission, so one
        // mutable shared texture would make every layer see the last layer's data.
        // Cache exact profile-content keys and upload only when a new combination
        // appears. Scenes with no IES lights bind the constant empty texture.
        let ies_key = IesAtlasCacheKey::from_lights(input.lights);
        let ies_atlas_view = if let Some(key) = ies_key {
            self.ies_cache_tick = self.ies_cache_tick.wrapping_add(1);
            let tick = self.ies_cache_tick;
            if !self.ies_atlas_cache.contains_key(&key) {
                let mut ies_atlas = vec![0_u8; IES_ATLAS_SLOT_BYTES * MAX_SCENE_LIGHTS];
                for (idx, light) in input.lights.iter().take(MAX_SCENE_LIGHTS).enumerate() {
                    if let Some(profile) = light.ies_profile.as_ref() {
                        let start = idx * IES_ATLAS_SLOT_BYTES;
                        let len = profile.atlas_rgba8.len().min(IES_ATLAS_SLOT_BYTES);
                        ies_atlas[start..start + len].copy_from_slice(&profile.atlas_rgba8[..len]);
                    }
                }
                let texture =
                    create_ies_atlas_texture(ctx, "zc-render cached IES photometric atlas");
                write_ies_atlas_texture(ctx, &texture, &ies_atlas);
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                if self.ies_atlas_cache.len() >= IES_ATLAS_CACHE_MAX
                    && let Some((oldest, _)) = self
                        .ies_atlas_cache
                        .iter()
                        .min_by_key(|(_, entry)| entry.last_used)
                        .map(|(key, entry)| (*key, entry.last_used))
                {
                    self.ies_atlas_cache.remove(&oldest);
                }
                self.ies_atlas_cache.insert(
                    key,
                    CachedIesAtlas {
                        _texture: texture,
                        view,
                        last_used: tick,
                    },
                );
            }
            if let Some(entry) = self.ies_atlas_cache.get_mut(&key) {
                entry.last_used = tick;
            }
            &self.ies_atlas_cache[&key].view
        } else {
            &self.ies_empty_view
        };

        // Build scene uniform buffer shared across all mesh draw calls.
        let scene_uniforms = build_scene_uniforms_with_sizes(
            &input.camera,
            input.lights,
            &shadow_assign,
            options.linear_lighting,
            self.shadow_map_size_2d,
            self.point_shadow_map_size,
        );
        let scene_ubo = ctx.uniform(bytemuck::bytes_of(&scene_uniforms));

        // Pre-build shared scene bind group once per pass and per-draw object bind groups.
        let scene_bg = (!input.meshes.is_empty()).then(|| {
            ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("zc-render scene3d group0"),
                layout: &self.mesh_scene_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: scene_ubo.binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            &self.shadow_maps_2d_array_view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            &self.point_shadow_maps_array_view,
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(ies_atlas_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&self.ltc1_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&self.ltc2_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 8,
                        resource: wgpu::BindingResource::Sampler(&self.ltc_sampler),
                    },
                ],
            })
        });

        struct PreparedMeshDraw<'a> {
            key: MeshPipelineKey,
            mesh: &'a GpuMesh,
            obj_bg: wgpu::BindGroup,
            obj_offset: u32,
            view_z: f32,
        }

        #[derive(PartialEq, Eq, Hash)]
        struct MeshObjectBindGroupKey {
            uniform_buffer: wgpu::Buffer,
            albedo: wgpu::TextureView,
            normal: wgpu::TextureView,
            matcap: wgpu::TextureView,
            mat_sampler: wgpu::Sampler,
            emissive: wgpu::TextureView,
            roughness: wgpu::TextureView,
            metalness: wgpu::TextureView,
            alpha_map: wgpu::TextureView,
            env_map: wgpu::TextureView,
            ao_map: wgpu::TextureView,
        }

        let mut prepared_meshes = Vec::with_capacity(input.meshes.len());
        let mut mesh_object_bgs: HashMap<u64, Vec<(MeshObjectBindGroupKey, wgpu::BindGroup)>> =
            HashMap::new();
        for (draw_idx, draw) in input.meshes.iter().enumerate() {
            if draw.mesh.index_count == 0 {
                continue;
            }
            let extra_maps = options
                .mesh_extra_maps
                .get(draw_idx)
                .copied()
                .unwrap_or_default();
            let ao_view = ext.mesh_ao_views.get(draw_idx).copied().flatten();
            let neg_scale = mat4_upper3x3_det(draw.model) < 0.0;
            let key = MeshPipelineKey {
                format: color_target.format,
                sample_count,
                side: effective_cull_side(draw.material.side, neg_scale),
                blend: draw.material.blend,
                polygon_offset_cap: draw.material.polygon_offset_cap,
            };

            let obj_u = build_object_uniforms(draw, &extra_maps, ao_view.is_some(), neg_scale);
            let obj_ubo = ctx.uniform(bytemuck::bytes_of(&obj_u));

            let albedo = draw.albedo_view.unwrap_or(&self.fallback_white.view);
            let normal = draw.normal_view.unwrap_or(&self.fallback_normal.view);
            let matcap = draw.matcap_view.unwrap_or(&self.fallback_white.view);
            let emissive = extra_maps
                .emissive_view
                .unwrap_or(&self.fallback_white.view);
            let roughness = extra_maps
                .roughness_view
                .unwrap_or(&self.fallback_white.view);
            let metalness = extra_maps
                .metalness_view
                .unwrap_or(&self.fallback_white.view);
            let alpha_map = extra_maps.alpha_view.unwrap_or(&self.fallback_white.view);
            let env_map = extra_maps.env_view.unwrap_or(&self.fallback_white.view);
            let ao_map = ao_view.unwrap_or(&self.fallback_white.view);

            let mat_sampler = match draw.material.wrap {
                TextureWrap::ClampToEdge => &self.clamp_sampler,
                TextureWrap::Repeat => &self.linear_sampler,
                TextureWrap::MirroredRepeat => &self.mirror_sampler,
            };

            let bg_key = MeshObjectBindGroupKey {
                uniform_buffer: obj_ubo.buffer_handle(),
                albedo: albedo.clone(),
                normal: normal.clone(),
                matcap: matcap.clone(),
                mat_sampler: mat_sampler.clone(),
                emissive: emissive.clone(),
                roughness: roughness.clone(),
                metalness: metalness.clone(),
                alpha_map: alpha_map.clone(),
                env_map: env_map.clone(),
                ao_map: ao_map.clone(),
            };
            let cache_hash = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                bg_key.hash(&mut hasher);
                hasher.finish()
            };
            let bucket = mesh_object_bgs.entry(cache_hash).or_default();
            let cached_bg = bucket
                .iter()
                .find(|(key, _)| *key == bg_key)
                .map(|(_, bg)| bg.clone());
            let obj_bg = if let Some(bg) = cached_bg {
                bg
            } else {
                let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("zc-render scene3d group1"),
                    layout: &self.mesh_obj_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: obj_ubo.dynamic_binding(size_of::<ObjectUniforms>() as u64),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(albedo),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(normal),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(matcap),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(mat_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(emissive),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: wgpu::BindingResource::TextureView(roughness),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: wgpu::BindingResource::TextureView(metalness),
                        },
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: wgpu::BindingResource::TextureView(alpha_map),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: wgpu::BindingResource::TextureView(env_map),
                        },
                        wgpu::BindGroupEntry {
                            binding: 10,
                            resource: wgpu::BindingResource::Sampler(&self.clamp_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 11,
                            resource: wgpu::BindingResource::TextureView(ao_map),
                        },
                    ],
                });
                bucket.push((bg_key, bg.clone()));
                bg
            };

            let world_origin = [draw.model[3][0], draw.model[3][1], draw.model[3][2]];
            let view_z = view_space_z(&input.camera.view, world_origin);

            prepared_meshes.push(PreparedMeshDraw {
                key,
                mesh: draw.mesh,
                obj_bg: obj_bg.clone(),
                obj_offset: obj_ubo.dynamic_offset(),
                view_z,
            });
        }

        let mut opaque_mesh_order = Vec::with_capacity(prepared_meshes.len());
        let mut transparent_mesh_order = Vec::new();
        for (idx, item) in prepared_meshes.iter().enumerate() {
            if item.key.blend == MaterialBlend::Opaque {
                opaque_mesh_order.push(idx);
            } else {
                transparent_mesh_order.push(idx);
            }
        }
        // Sort transparent 3D draws back-to-front (more negative view_z = farther in RH view space).
        transparent_mesh_order.sort_by(|&a, &b| {
            prepared_meshes[a]
                .view_z
                .total_cmp(&prepared_meshes[b].view_z)
        });

        // Prepare editing-camera overlay resources (only when editing_camera == true).
        let editor_lines_res = if input.editing_camera {
            let lines_pipeline = &self.lines_pipelines[&lines_pipeline_key];
            let lines_bgl = lines_pipeline.get_bind_group_layout(0);
            let lu = LinesUniforms {
                view_proj: input.camera.view_proj,
            };
            let lines_ubo = ctx.uniform(bytemuck::bytes_of(&lu));
            let lines_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("zc-render lines bg"),
                layout: &lines_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: lines_ubo.binding(),
                }],
            });

            let aabb_buf = input.selection_aabb.map(|(bmin, bmax)| {
                let verts = build_aabb_wireframe(bmin, bmax);
                let bytes = bytemuck::cast_slice(&verts);
                let buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("zc-render selection aabb vertices"),
                    size: bytes.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                ctx.queue.write_buffer(&buf, 0, bytes);
                (buf, verts.len() as u32)
            });

            let extra_lines = options.extra_lines;
            let extra_buf = if !extra_lines.is_empty() {
                let max_buf = ctx.device.limits().max_buffer_size;
                let max_verts = (max_buf / (size_of::<LineVertex>() as u64).max(1))
                    .min(u32::MAX as u64) as usize;
                let capped_lines = if extra_lines.len() > max_verts {
                    &extra_lines[..max_verts & !1usize]
                } else {
                    extra_lines
                };
                if capped_lines.is_empty() {
                    None
                } else {
                    let bytes = bytemuck::cast_slice(capped_lines);
                    let buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("zc-render editor helper lines vertices"),
                        size: bytes.len() as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    ctx.queue.write_buffer(&buf, 0, bytes);
                    Some((buf, capped_lines.len() as u32))
                }
            } else {
                None
            };

            Some((lines_bg, aabb_buf, extra_buf))
        } else {
            None
        };

        // Prepare instanced particle draws.
        struct PreparedParticles {
            key: ParticlePipelineKey,
            bg: wgpu::BindGroup,
            instance_buf: wgpu::Buffer,
            instance_count: u32,
            view_z: f32,
        }

        let mut prepared_particles = Vec::new();
        if !input.particles.is_empty() {
            let res_w = color_target.width.max(1) as f32;
            let res_h = color_target.height.max(1) as f32;

            for pdraw in input.particles {
                if pdraw.instances.is_empty() {
                    continue;
                }
                let key = ParticlePipelineKey {
                    format: color_target.format,
                    sample_count,
                    blend: pdraw.blend,
                };
                let pipeline = &self.particle_pipelines[&key];
                let bgl = pipeline.get_bind_group_layout(0);
                // Fallback particle sprite is already premultiplied; custom sprites honor the caller flag.
                let straight_sprite =
                    options.particle_sprites_straight_alpha && pdraw.sprite_view.is_some();
                let pu = ParticleUniforms {
                    view: input.camera.view,
                    proj: input.camera.proj,
                    resolution_flags: [res_w, res_h, if straight_sprite { 1.0 } else { 0.0 }, 0.0],
                };
                let ubo = ctx.uniform(bytemuck::bytes_of(&pu));
                let sprite = pdraw.sprite_view.unwrap_or(&self.fallback_particle.view);
                let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("zc-render particle bg"),
                    layout: &bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: ubo.binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(sprite),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.clamp_sampler),
                        },
                    ],
                });

                // Sort Normal-blended particle instances back-to-front using precomputed view-space depth.
                let sorted_instances;
                let (upload_instances, avg_z): (&[ParticleInstance], f32) =
                    if pdraw.blend == ParticleBlend::Normal && pdraw.instances.len() > 1 {
                        let mut z_sum = 0.0_f32;
                        let mut indexed: Vec<(f32, usize)> = pdraw
                            .instances
                            .iter()
                            .enumerate()
                            .map(|(idx, inst)| {
                                let z = view_space_z(&input.camera.view, inst.position);
                                z_sum += z;
                                (z, idx)
                            })
                            .collect();
                        indexed.sort_by(|a, b| a.0.total_cmp(&b.0));
                        sorted_instances = indexed
                            .into_iter()
                            .map(|(_, idx)| pdraw.instances[idx])
                            .collect::<Vec<_>>();
                        (&sorted_instances, z_sum / (pdraw.instances.len() as f32))
                    } else {
                        let z_sum: f32 = pdraw
                            .instances
                            .iter()
                            .map(|inst| view_space_z(&input.camera.view, inst.position))
                            .sum();
                        (pdraw.instances, z_sum / (pdraw.instances.len() as f32))
                    };

                let max_buf = ctx.device.limits().max_buffer_size;
                let max_instances = (max_buf / (size_of::<ParticleInstance>() as u64).max(1))
                    .min(u32::MAX as u64) as usize;
                let capped_instances = if upload_instances.len() > max_instances {
                    &upload_instances[..max_instances]
                } else {
                    upload_instances
                };
                if capped_instances.is_empty() {
                    continue;
                }

                let ibytes = bytemuck::cast_slice(capped_instances);
                let instance_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("zc-render particle instances"),
                    size: ibytes.len() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                ctx.queue.write_buffer(&instance_buf, 0, ibytes);

                prepared_particles.push(PreparedParticles {
                    key,
                    bg,
                    instance_buf,
                    instance_count: capped_instances.len() as u32,
                    view_z: avg_z,
                });
            }

            // Draw Normal-blended particle batches back-to-front, then Additive batches.
            prepared_particles.sort_by(|a, b| {
                let a_add = a.key.blend == ParticleBlend::Additive;
                let b_add = b.key.blend == ParticleBlend::Additive;
                a_add
                    .cmp(&b_add)
                    .then_with(|| a.view_z.total_cmp(&b.view_z))
            });
        }

        // 2. Main 3D color + depth pass (renders to offscreen color target when DOF is active).
        let (main_color_view, main_depth_view, resolve_target, store) = if use_msaa {
            let attachments = self.msaa_attachments.as_ref().expect("MSAA attachments");
            (
                &attachments.color,
                &attachments.depth,
                Some(&color_target.view),
                wgpu::StoreOp::Discard,
            )
        } else {
            let color_view = if dof_active.is_some() {
                &self
                    .dof_color_target
                    .as_ref()
                    .expect("dof_color_target ensured above")
                    .view
            } else {
                &color_target.view
            };
            (color_view, &depth_target.view, None, wgpu::StoreOp::Store)
        };

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zc-render scene3d main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: main_color_view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: main_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Draw opaque meshes first, then back-to-front sorted transparent meshes.
            if let Some(ref bg0) = scene_bg {
                rpass.set_bind_group(0, bg0, &[]);
                for idx in opaque_mesh_order
                    .iter()
                    .chain(transparent_mesh_order.iter())
                {
                    let item = &prepared_meshes[*idx];
                    let pipeline = &self.mesh_pipelines[&item.key];
                    rpass.set_pipeline(pipeline);
                    rpass.set_bind_group(1, &item.obj_bg, &[item.obj_offset]);
                    rpass.set_vertex_buffer(0, item.mesh.vertex_buffer.slice(..));
                    rpass.set_vertex_buffer(1, item.mesh.color_buffer.slice(..));
                    rpass.set_index_buffer(
                        item.mesh.index_buffer.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    rpass.draw_indexed(0..item.mesh.index_count, 0, 0..1);
                }
            }

            // Draw instanced camera-facing particles.
            for pitem in &prepared_particles {
                let pipeline = &self.particle_pipelines[&pitem.key];
                rpass.set_pipeline(pipeline);
                rpass.set_bind_group(0, &pitem.bg, &[]);
                rpass.set_vertex_buffer(0, pitem.instance_buf.slice(..));
                rpass.draw(0..6, 0..pitem.instance_count);
            }

            // Draw editing-camera gizmos (strictly gated on editing_camera == true).
            if let Some((ref lines_bg, ref aabb_buf, ref extra_buf)) = editor_lines_res {
                let lines_pipeline = &self.lines_pipelines[&lines_pipeline_key];
                rpass.set_pipeline(lines_pipeline);
                rpass.set_bind_group(0, lines_bg, &[]);
                rpass.set_vertex_buffer(0, self.grid_vertex_buffer.slice(..));
                rpass.draw(0..self.grid_vertex_count, 0..1);

                if let Some((buf, count)) = aabb_buf {
                    rpass.set_vertex_buffer(0, buf.slice(..));
                    rpass.draw(0..*count, 0..1);
                }

                if let Some((buf, count)) = extra_buf {
                    rpass.set_vertex_buffer(0, buf.slice(..));
                    rpass.draw(0..*count, 0..1);
                }
            }
        }

        // 3. Optional Camera+ 3-pass bokeh DOF (tile max -> 17x17 tile dilate -> 64-tap gather).
        if let Some(dof) = dof_active {
            let dof_src = self
                .dof_color_target
                .as_ref()
                .expect("dof_color_target ensured above");
            let tile_target = self
                .dof_tile_target
                .as_ref()
                .expect("dof_tile_target ensured above");
            let dilate_target = self
                .dof_dilate_target
                .as_ref()
                .expect("dof_dilate_target ensured above");
            let composite_pipeline = &self.dof_composite_pipelines[&color_target.format];
            encode_dof_passes(
                ctx,
                &mut encoder,
                &self.dof_tile_bgl,
                &self.dof_composite_bgl,
                &self.dof_tile_pipeline,
                &self.dof_dilate_pipeline,
                composite_pipeline,
                &self.depth_nearest_sampler,
                dof_src,
                depth_target,
                tile_target,
                dilate_target,
                color_target,
                &dof,
            );
        }

        // 4. Optional Optical Flares additive HDR pass with depth-buffer occlusion.
        if !ext.optical_flares.is_empty() {
            let flare_pipeline = &self.optical_flare_pipelines[&color_target.format];
            encode_optical_flares_pass(
                ctx,
                &mut encoder,
                &self.optical_flare_bgl,
                flare_pipeline,
                &self.depth_nearest_sampler,
                color_target,
                depth_target,
                ext.optical_flares,
            );
        }

        let _ = (
            &self.shadow_shader,
            &self.dof_tile_shader,
            &self.dof_dilate_shader,
        );
        drop(encoder);
        Ok(())
    }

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

    fn ensure_msaa_attachments(&mut self, ctx: &GpuContext, width: u32, height: u32) {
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

    pub(crate) fn ensure_mesh_pipeline(&mut self, ctx: &GpuContext, key: MeshPipelineKey) {
        if self.mesh_pipelines.contains_key(&key) {
            return;
        }
        let cull_mode = match key.side {
            CullSide::Front => Some(wgpu::Face::Back),
            CullSide::Back => Some(wgpu::Face::Front),
            CullSide::Both => None,
        };
        let (blend_state, depth_write) = material_blend_state(key.blend);
        let depth_bias = if key.polygon_offset_cap {
            wgpu::DepthBiasState {
                constant: 1,
                slope_scale: 1.0,
                clamp: 0.0,
            }
        } else {
            wgpu::DepthBiasState::default()
        };

        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-render scene3d mesh pipeline"),
                layout: Some(&self.mesh_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.mesh_shader,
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
                    bias: depth_bias,
                }),
                multisample: wgpu::MultisampleState {
                    count: key.sample_count,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.mesh_shader,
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

        self.mesh_pipelines.insert(key, pipeline);
    }

    pub(crate) fn ensure_lines_pipeline(
        &mut self,
        ctx: &GpuContext,
        key: (wgpu::TextureFormat, u32),
    ) {
        if self.lines_pipelines.contains_key(&key) {
            return;
        }
        let (format, sample_count) = key;
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-render scene3d editor lines pipeline"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &self.lines_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(LineVertex::layout())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::LineList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: sample_count,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.lines_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        self.lines_pipelines.insert(key, pipeline);
    }

    pub(crate) fn ensure_particle_pipeline(&mut self, ctx: &GpuContext, key: ParticlePipelineKey) {
        if self.particle_pipelines.contains_key(&key) {
            return;
        }
        let blend = match key.blend {
            ParticleBlend::Normal => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
            ParticleBlend::Additive => wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            },
            ParticleBlend::Subtractive => wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::ReverseSubtract,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            },
            ParticleBlend::Multiply => wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Dst,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            },
        };

        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("zc-render scene3d particle pipeline"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &self.particle_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(ParticleInstance::layout())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: key.sample_count,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.particle_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: key.format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            });
        self.particle_pipelines.insert(key, pipeline);
    }
}

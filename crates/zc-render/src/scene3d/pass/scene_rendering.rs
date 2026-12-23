use super::*;

impl Scene3DRenderer {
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
            pub(super) key: MeshPipelineKey,
            pub(super) mesh: &'a GpuMesh,
            pub(super) obj_bg: wgpu::BindGroup,
            pub(super) obj_offset: u32,
            pub(super) view_z: f32,
        }

        #[derive(PartialEq, Eq, Hash)]
        struct MeshObjectBindGroupKey {
            pub(super) uniform_buffer: wgpu::Buffer,
            pub(super) albedo: wgpu::TextureView,
            pub(super) normal: wgpu::TextureView,
            pub(super) matcap: wgpu::TextureView,
            pub(super) mat_sampler: wgpu::Sampler,
            pub(super) emissive: wgpu::TextureView,
            pub(super) roughness: wgpu::TextureView,
            pub(super) metalness: wgpu::TextureView,
            pub(super) alpha_map: wgpu::TextureView,
            pub(super) env_map: wgpu::TextureView,
            pub(super) ao_map: wgpu::TextureView,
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
            pub(super) key: ParticlePipelineKey,
            pub(super) bg: wgpu::BindGroup,
            pub(super) instance_buf: wgpu::Buffer,
            pub(super) instance_count: u32,
            pub(super) view_z: f32,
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
}

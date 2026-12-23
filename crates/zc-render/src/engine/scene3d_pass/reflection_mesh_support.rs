use super::*;

impl ProjectRenderEngine {
    /// Captures all `reflection only` (`1`) and `both` (`2`) scene objects into a 6-face
    /// cubemap around the scene origin and converts it to an equirectangular `Rgba8Unorm`
    /// environment map matching `SCENE3D_WGSL` reflection sampling.
    pub(super) fn render_reflection_env_map(
        &mut self,
        collected: &CollectedScene3D,
        refl_mesh_indices: &[usize],
        refl_custom_indices: &[usize],
        compat_mode: RenderCompatMode,
        env: &EvalEnv<'_>,
    ) -> Result<RenderTarget, RenderError> {
        const CUBE_SIZE: u32 = 256;
        const EQUIRECT_W: u32 = 512;
        const EQUIRECT_H: u32 = 256;
        const CUBE_FACE_DIRS: [([f32; 3], [f32; 3]); 6] = [
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),   // +X
            ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),  // -X
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),   // +Y
            ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]), // -Y
            ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),   // +Z
            ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),  // -Z
        ];

        let probe_origin = [0.0_f32, 0.0, 0.0];
        let mut max_dist = 0.0_f32;
        for &i in refl_mesh_indices {
            let (bmin, bmax) = collected.meshes[i].world_aabb;
            for x in [bmin[0], bmax[0]] {
                for y in [bmin[1], bmax[1]] {
                    for z in [bmin[2], bmax[2]] {
                        let d = (x * x + y * y + z * z).sqrt();
                        if d.is_finite() {
                            max_dist = max_dist.max(d);
                        }
                    }
                }
            }
        }
        let probe_far = (max_dist * 2.0).clamp(5000.0, 1_000_000.0);

        let refl_lights: Vec<SceneLight> = collected
            .lights
            .iter()
            .map(|l| SceneLight {
                cast_shadow: false,
                ..l.clone()
            })
            .collect();
        let refl_meshes_draw: Vec<MeshDrawCall<'_>> = refl_mesh_indices
            .iter()
            .map(|&i| {
                let spec = &collected.meshes[i];
                MeshDrawCall {
                    mesh: spec.mesh.as_ref(),
                    model: spec.model,
                    normal_matrix: spec.normal_matrix,
                    material: spec.material,
                    albedo_view: spec.albedo.as_deref().map(|t| &t.view),
                    normal_view: spec.normal.as_deref().map(|t| &t.view),
                    matcap_view: spec.matcap.as_deref().map(|t| &t.view),
                    cast_shadow: false,
                    receive_shadow: false,
                }
            })
            .collect();
        let refl_extra_maps: Vec<MeshExtraMaps<'_>> = refl_mesh_indices
            .iter()
            .map(|&i| {
                let spec = &collected.meshes[i];
                MeshExtraMaps {
                    emissive_view: spec.emissive_map.as_deref().map(|t| &t.view),
                    roughness_view: spec.roughness_map.as_deref().map(|t| &t.view),
                    metalness_view: spec.metalness_map.as_deref().map(|t| &t.view),
                    alpha_view: spec.alpha_map.as_deref().map(|t| &t.view),
                    env_view: spec.env_map.as_deref().map(|t| &t.view),
                }
            })
            .collect();
        let refl_ao_views: Vec<Option<&wgpu::TextureView>> = refl_mesh_indices
            .iter()
            .map(|&i| collected.meshes[i].ao_map.as_deref().map(|t| &t.view))
            .collect();

        let mut face_targets: Vec<RenderTarget> = Vec::with_capacity(6);
        for _ in 0..6 {
            match self.targets.acquire(
                &self.ctx,
                CUBE_SIZE,
                CUBE_SIZE,
                wgpu::TextureFormat::Rgba8Unorm,
            ) {
                Ok(t) => face_targets.push(t),
                Err(err) => {
                    for ft in face_targets {
                        self.targets.release(ft);
                    }
                    return Err(err);
                }
            }
        }
        let cube_depth = match self.targets.acquire(
            &self.ctx,
            CUBE_SIZE,
            CUBE_SIZE,
            wgpu::TextureFormat::Depth32Float,
        ) {
            Ok(t) => t,
            Err(err) => {
                for ft in face_targets {
                    self.targets.release(ft);
                }
                return Err(err);
            }
        };
        let equirect = match self.targets.acquire(
            &self.ctx,
            EQUIRECT_W,
            EQUIRECT_H,
            wgpu::TextureFormat::Rgba8Unorm,
        ) {
            Ok(t) => t,
            Err(err) => {
                self.targets.release(cube_depth);
                for ft in face_targets {
                    self.targets.release(ft);
                }
                return Err(err);
            }
        };

        let mut face_res = Ok(());
        for (face_idx, (fwd, up)) in CUBE_FACE_DIRS.iter().enumerate() {
            let target = [
                probe_origin[0] + fwd[0],
                probe_origin[1] + fwd[1],
                probe_origin[2] + fwd[2],
            ];
            let face_cam = CameraParams::perspective_look_at(
                probe_origin,
                target,
                *up,
                90.0,
                1.0,
                0.1,
                probe_far,
            );
            // Pass `preserve_depth: true` so the small 256x256 probe faces use single-sample
            // depth and never reallocate the main viewport's 4x MSAA attachments.
            face_res = self.scene3d.render_scene(
                &self.ctx,
                &face_targets[face_idx],
                &cube_depth,
                &Scene3DPassInput {
                    camera: face_cam,
                    lights: &refl_lights,
                    meshes: &refl_meshes_draw,
                    particles: &[],
                    compat_mode,
                    editing_camera: false,
                    selection_aabb: None,
                },
                &Scene3DExtendedOptions {
                    base: Scene3DRenderOptions {
                        extra_lines: &[],
                        mesh_extra_maps: &refl_extra_maps,
                        dof: None,
                        linear_lighting: false,
                        particle_sprites_straight_alpha: true,
                    },
                    mesh_ao_views: &refl_ao_views,
                    shadow_map_size: 0,
                    optical_flares: &[],
                },
                true,
            );
            if face_res.is_err() {
                break;
            }
            for &cm_idx in refl_custom_indices {
                let cm = &collected.custom_material_meshes[cm_idx];
                if cm.is_glsl {
                    let mut uniforms = cm.glsl_uniforms.clone();
                    let t = env.time as f32;
                    uniforms
                        .entry("time".to_owned())
                        .or_insert(UniformValue::Float(t));
                    uniforms
                        .entry("uTime".to_owned())
                        .or_insert(UniformValue::Float(t));
                    uniforms
                        .entry("iTime".to_owned())
                        .or_insert(UniformValue::Float(t));
                    let res = [CUBE_SIZE as f32, CUBE_SIZE as f32];
                    uniforms
                        .entry("resolution".to_owned())
                        .or_insert(UniformValue::Vec2(res));
                    uniforms
                        .entry("uResolution".to_owned())
                        .or_insert(UniformValue::Vec2(res));
                    uniforms
                        .entry("iResolution".to_owned())
                        .or_insert(UniformValue::Vec2(res));
                    uniforms
                        .entry("cameraPosition".to_owned())
                        .or_insert(UniformValue::Vec3(face_cam.eye_position));
                    uniforms
                        .entry("uCameraPos".to_owned())
                        .or_insert(UniformValue::Vec3(face_cam.eye_position));
                    let tex_views: BTreeMap<String, &wgpu::TextureView> = collected
                        .custom_mesh_textures
                        .get(cm_idx)
                        .map(|m| m.iter().map(|(k, v)| (k.clone(), &v.view)).collect())
                        .unwrap_or_default();
                    let draw = GlslCustomMaterial3DDrawCall {
                        mesh: cm.mesh.as_ref(),
                        model: cm.model,
                        normal_matrix: cm.normal_matrix,
                        side: cm.side,
                        blend: cm.blend,
                        uniform_values: &uniforms,
                    };
                    let _ = self.scene3d.render_glsl_custom_material_mesh_with_textures(
                        &self.ctx,
                        &face_targets[face_idx],
                        &cube_depth,
                        &face_cam,
                        &cm.shader_key,
                        &draw,
                        &tex_views,
                    );
                } else {
                    let draw = CustomMaterial3DDrawCall {
                        mesh: cm.mesh.as_ref(),
                        model: cm.model,
                        normal_matrix: cm.normal_matrix,
                        side: cm.side,
                        blend: cm.blend,
                        time: env.time as f32,
                        params_a: cm.params_a,
                        params_b: cm.params_b,
                    };
                    let _ = self.scene3d.render_custom_material_mesh(
                        &self.ctx,
                        &face_targets[face_idx],
                        &cube_depth,
                        &face_cam,
                        &cm.shader_key,
                        &draw,
                    );
                }
            }
        }

        if face_res.is_ok() {
            let faces_ref = [
                &face_targets[0],
                &face_targets[1],
                &face_targets[2],
                &face_targets[3],
                &face_targets[4],
                &face_targets[5],
            ];
            self.scene3d
                .render_cube_faces_to_equirect(&self.ctx, faces_ref, &equirect);
        }

        self.targets.release(cube_depth);
        for ft in face_targets {
            self.targets.release(ft);
        }

        match face_res {
            Ok(()) => Ok(equirect),
            Err(err) => {
                self.targets.release(equirect);
                Err(err)
            }
        }
    }

    pub(super) fn ensure_particle_sprite_preset_texture(
        &mut self,
        name: &str,
    ) -> Option<Arc<RenderTarget>> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return None;
        }
        let key = TextureCacheKey {
            asset_key: format!("particle_sprite:{trimmed}"),
            content_hash: fnv1a_hash64(trimmed.as_bytes()),
            premultiply: false,
        };
        if let Some(cached) = self.touch_cached_texture(&key) {
            return Some(cached);
        }
        let (w, h, rgba) = generate_particle_sprite_by_name(trimmed, 128)?;
        let tex = self
            .ctx
            .create_rgba8_texture("zc-particle-sprite-preset", w, h, &rgba)
            .ok()?;
        Some(self.insert_cached_texture(key, tex))
    }

    pub(super) fn evaluate_object_slot_materials(
        &mut self,
        obj: &Object3D,
        env: &EvalEnv<'_>,
    ) -> HashMap<u32, EvaluatedMaterial> {
        let mut out = HashMap::new();
        for (k, spec) in &obj.material_slots {
            let slot_idx = match k.trim().to_ascii_lowercase().as_str() {
                "front" | "0" | "outer" | "face" => 0u32,
                "side" | "1" | "bevel" | "cap" | "inner" => 1u32,
                other => other.parse::<u32>().unwrap_or(1),
            };
            let evaluated = self.evaluate_material(Some(spec), env);
            out.insert(slot_idx, evaluated);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_effected_mesh(
        &mut self,
        objects: &[Object3D],
        parent_world: Mat4,
        eval_graph: &EvaluatedSceneGraph3D<'_>,
        node_idx: usize,
        object_id: Uuid,
        base_mesh: MeshData,
        world: Mat4,
        effector_chain: &[usize],
        effector_kinds: &[Option<SceneEffectorKind>],
        shared_effector_bounds: &HashMap<Uuid, SharedEffectorBounds>,
        char_ctx: Option<CharacterFractureContext>,
        mat_eval: &EvaluatedMaterial,
        slot_mats: &HashMap<u32, EvaluatedMaterial>,
        cast_shadow: bool,
        receive_shadow: bool,
        is_voronoi: bool,
        env: &EvalEnv<'_>,
        salt: u64,
        out: &mut CollectedScene3D,
    ) {
        if base_mesh.indices.is_empty() {
            return;
        }
        let rest_mesh = Arc::new(base_mesh);
        let instances = apply_scene_effector_chain(
            objects,
            parent_world,
            eval_graph,
            node_idx,
            Arc::clone(&rest_mesh),
            world,
            effector_chain,
            effector_kinds,
            shared_effector_bounds,
            char_ctx,
            env,
            &mut self.voronoi_stage_cache,
            &mut self.cache_tick,
        );
        if instances.is_empty() {
            return;
        }

        let mut uploaded: HashMap<usize, CachedMeshHandle> = HashMap::new();
        for (inst_idx, inst) in instances.into_iter().enumerate() {
            if inst.mesh.indices.is_empty() {
                continue;
            }
            let ptr_key = Arc::as_ptr(&inst.mesh) as usize;
            let cached = if let Some(hit) = uploaded.get(&ptr_key) {
                hit.clone()
            } else {
                let mut h = fnv1a_hash64(b"effected_mesh_v2");
                h = hash_u64(h, salt);
                h = hash_u64(h, inst_idx as u64);
                h = hash_u64(h, inst.mesh.vertices.len() as u64);
                h = hash_u64(h, inst.mesh.indices.len() as u64);
                h = hash_u64(h, inst.mesh.colors.len() as u64);
                for v in inst
                    .mesh
                    .vertices
                    .iter()
                    .step_by((inst.mesh.vertices.len() / 64).max(1))
                {
                    h = hash_u64(h, u64::from(v.position[0].to_bits()));
                    h = hash_u64(h, u64::from(v.position[1].to_bits()));
                    h = hash_u64(h, u64::from(v.position[2].to_bits()));
                }
                h = hash_u64(h, u64::from(inst.mesh.bounds.min.x.to_bits()));
                h = hash_u64(h, u64::from(inst.mesh.bounds.min.y.to_bits()));
                h = hash_u64(h, u64::from(inst.mesh.bounds.min.z.to_bits()));
                h = hash_u64(h, u64::from(inst.mesh.bounds.max.x.to_bits()));
                h = hash_u64(h, u64::from(inst.mesh.bounds.max.y.to_bits()));
                h = hash_u64(h, u64::from(inst.mesh.bounds.max.z.to_bits()));
                let key = MeshCacheKey {
                    object_id,
                    content_hash: h,
                };
                let handle = self.touch_cached_mesh(key).unwrap_or_else(|| {
                    self.insert_cached_mesh(key, &inst.mesh, "zc-effected-mesh")
                });
                uploaded.insert(ptr_key, handle.clone());
                handle
            };
            push_prepared_mesh_3d(
                out,
                object_id,
                &cached,
                inst.world,
                mat_eval,
                slot_mats,
                cast_shadow,
                receive_shadow,
                is_voronoi,
            );
        }
    }
}

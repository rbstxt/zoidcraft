use super::*;

pub(crate) fn load_obj_from_project(project: &Project, asset_id: &str) -> Option<MeshData> {
    let rec = project.assets.get(asset_id)?;
    let bytes = rec.bytes.as_deref()?;
    let text = std::str::from_utf8(bytes).ok()?;
    parse_obj(text).ok()
}

/// Procedural Geometry+ TorusKnot mesh builder.
pub(crate) fn build_torus_knot(
    radius: f32,
    tube: f32,
    tubular_segments: u32,
    radial_segments: u32,
    p: u32,
    q: u32,
) -> MeshData {
    let r = radius.max(0.1);
    let tube_r = tube.max(0.01);
    let t_segs = tubular_segments.clamp(8, 256);
    let r_segs = radial_segments.clamp(3, 64);
    let pf = p.max(1) as f32;
    let qf = q.max(1) as f32;

    let sample_curve = |u: f32| -> Vec3 {
        let cu = (pf * u).cos();
        let su = (pf * u).sin();
        let qu_over_p = qf * u;
        let cs = qu_over_p.cos();
        let ring = r * (2.0 + cs) * 0.5;
        Vec3::new(ring * cu, ring * su, r * qu_over_p.sin() * 0.5)
    };

    let mut points = Vec::with_capacity((t_segs + 1) as usize);
    let mut tangents = Vec::with_capacity((t_segs + 1) as usize);
    let du = 1e-3_f32;
    for i in 0..=t_segs {
        let u_frac = i as f32 / t_segs as f32;
        let u = u_frac * TAU;
        points.push(sample_curve(u));
        let p_prev = sample_curve(u - du);
        let p_next = sample_curve(u + du);
        tangents.push((p_next - p_prev).normalize_or_zero());
    }
    tangents[t_segs as usize] = tangents[0];

    // Parallel-transport (Bishop) frame along the closed knot curve.
    let mut normals = Vec::with_capacity((t_segs + 1) as usize);
    let mut binormals = Vec::with_capacity((t_segs + 1) as usize);
    let t0 = tangents[0];
    let init_up = if t0.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let n0 = t0.cross(init_up).normalize_or_zero();
    let b0 = t0.cross(n0).normalize_or_zero();
    normals.push(n0);
    binormals.push(b0);

    for i in 1..=(t_segs as usize) {
        let t_prev = tangents[i - 1];
        let t_curr = tangents[i];
        let n_prev = normals[i - 1];
        let axis = t_prev.cross(t_curr);
        let axis_len = axis.length();
        let n_rot = if axis_len > 1e-6 {
            let k = axis / axis_len;
            let angle = t_prev.dot(t_curr).clamp(-1.0, 1.0).acos();
            let (s, c) = angle.sin_cos();
            n_prev * c + k.cross(n_prev) * s + k * k.dot(n_prev) * (1.0 - c)
        } else {
            n_prev
        };
        let n_curr = (n_rot - t_curr * n_rot.dot(t_curr)).normalize_or_zero();
        let b_curr = t_curr.cross(n_curr).normalize_or_zero();
        normals.push(n_curr);
        binormals.push(b_curr);
    }

    // Distribute closed-loop holonomy twist evenly so seam i == t_segs matches i == 0.
    let n_end = normals[t_segs as usize];
    let twist_err = n_end.dot(b0).atan2(n_end.dot(n0));

    let mut vertices = Vec::with_capacity(((t_segs + 1) * (r_segs + 1)) as usize);
    let mut indices = Vec::with_capacity((t_segs * r_segs * 6) as usize);

    for i in 0..=t_segs {
        let u_frac = i as f32 / t_segs as f32;
        let p0 = points[i as usize];
        let t_i = tangents[i as usize];
        let theta = -twist_err * u_frac;
        let (st, ct) = theta.sin_cos();
        let normal = (normals[i as usize] * ct + binormals[i as usize] * st).normalize_or_zero();
        let binormal = t_i.cross(normal).normalize_or_zero();

        for j in 0..=r_segs {
            let v_frac = j as f32 / r_segs as f32;
            let v = v_frac * TAU;
            let dir = (v.cos() * normal + v.sin() * binormal).normalize_or_zero();
            let pos = p0 + dir * tube_r;
            vertices.push(Vertex3D::new(
                pos.to_array(),
                dir.to_array(),
                [u_frac, v_frac],
                0,
            ));
        }
    }

    let stride = r_segs + 1;
    for i in 0..t_segs {
        for j in 0..r_segs {
            let a = i * stride + j;
            let b = (i + 1) * stride + j;
            let c = (i + 1) * stride + j + 1;
            let d = i * stride + j + 1;
            // Reversed winding so CCW triangles face outward along `dir`.
            indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }

    MeshData::new(vertices, indices)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_prepared_mesh_ex(
    out: &mut CollectedScene3D,
    object_id: Uuid,
    cached: &CachedMeshHandle,
    world: Mat4,
    mat_eval: &EvaluatedMaterial,
    slot_mats: &HashMap<u32, EvaluatedMaterial>,
    cast_shadow: bool,
    receive_shadow: bool,
    is_voronoi: bool,
) {
    let model = world.to_cols_array_2d();
    let normal_matrix = compute_normal_matrix(world);

    // Custom 3D shader material route (`MaterialSpec::CustomShader`).
    if let Some(shader_key) = mat_eval.custom_shader_key.as_ref() {
        out.custom_material_meshes.push(PreparedCustomMaterialMesh {
            mesh: Arc::clone(&cached.mesh),
            model,
            normal_matrix,
            side: mat_eval.params.side,
            blend: mat_eval.params.blend,
            shader_key: shader_key.clone(),
            is_glsl: mat_eval.custom_shader_is_glsl,
            params_a: mat_eval.custom_params_a,
            params_b: mat_eval.custom_params_b,
            glsl_uniforms: mat_eval.custom_glsl_uniforms.clone(),
        });
        return;
    }

    let world_aabb = transform_aabb_world(cached.bounds, world);
    let slots = &cached.material_slots;
    if slots.len() > 1 {
        for &slot in slots {
            let effective = slot_mats.get(&slot).unwrap_or(mat_eval);
            if let Some(shader_key) = effective.custom_shader_key.as_ref() {
                out.custom_material_meshes.push(PreparedCustomMaterialMesh {
                    mesh: Arc::clone(&cached.mesh),
                    model,
                    normal_matrix,
                    side: effective.params.side,
                    blend: effective.params.blend,
                    shader_key: shader_key.clone(),
                    is_glsl: effective.custom_shader_is_glsl,
                    params_a: effective.custom_params_a,
                    params_b: effective.custom_params_b,
                    glsl_uniforms: effective.custom_glsl_uniforms.clone(),
                });
                continue;
            }
            let mut mat = effective.params;
            mat.use_vertex_color = cached.has_vertex_colors;
            mat.material_slot_filter = Some(slot);
            mat.polygon_offset_cap = is_voronoi && slot == 1;
            mat.receive_shadow = mat.receive_shadow && receive_shadow;
            out.meshes.push(PreparedMeshSpec {
                object_id,
                world_aabb,
                mesh: Arc::clone(&cached.mesh),
                model,
                normal_matrix,
                material: mat,
                albedo: effective.albedo.clone(),
                normal: effective.normal.clone(),
                matcap: effective.matcap.clone(),
                emissive_map: effective.emissive_map.clone(),
                roughness_map: effective.roughness_map.clone(),
                metalness_map: effective.metalness_map.clone(),
                alpha_map: effective.alpha_map.clone(),
                ao_map: effective.ao_map.clone(),
                env_map: effective.env_map.clone(),
                cast_shadow,
                receive_shadow: mat.receive_shadow,
            });
        }
    } else {
        let slot0 = slots.first().copied().unwrap_or(0);
        let effective = slot_mats.get(&slot0).unwrap_or(mat_eval);
        let mut mat = effective.params;
        mat.use_vertex_color = cached.has_vertex_colors;
        mat.material_slot_filter = None;
        mat.polygon_offset_cap = is_voronoi && slot0 == 1;
        mat.receive_shadow = mat.receive_shadow && receive_shadow;
        out.meshes.push(PreparedMeshSpec {
            object_id,
            world_aabb,
            mesh: Arc::clone(&cached.mesh),
            model,
            normal_matrix,
            material: mat,
            albedo: effective.albedo.clone(),
            normal: effective.normal.clone(),
            matcap: effective.matcap.clone(),
            emissive_map: effective.emissive_map.clone(),
            roughness_map: effective.roughness_map.clone(),
            metalness_map: effective.metalness_map.clone(),
            alpha_map: effective.alpha_map.clone(),
            ao_map: effective.ao_map.clone(),
            env_map: effective.env_map.clone(),
            cast_shadow,
            receive_shadow: mat.receive_shadow,
        });
    }
}

pub(crate) fn object_shadow_flags(obj: &Object3D) -> (bool, bool) {
    let cast = parse_preserved_bool_flag(
        obj.preserved
            .get("castShadow")
            .or_else(|| obj.preserved.get("cast_shadow")),
        true,
    );
    let recv = parse_preserved_bool_flag(
        obj.preserved
            .get("receiveShadow")
            .or_else(|| obj.preserved.get("receive_shadow")),
        true,
    );
    (cast, recv)
}

pub(crate) fn object_uses_normalized_uv(obj: &Object3D) -> bool {
    if let Some(MaterialSpec::CustomPbr(m)) = obj.material.as_ref()
        && m.uv_normalized
    {
        return true;
    }
    parse_preserved_bool_flag(
        obj.preserved
            .get("uvNormalized")
            .or_else(|| obj.preserved.get("uv_normalized")),
        false,
    )
}

pub(crate) fn eval_obj_color_rgb(
    obj: &Object3D,
    keys: &[&str],
    default: [f32; 3],
    env: &EvalEnv<'_>,
) -> [f32; 3] {
    if let Some(track) = lookup_obj_prop_value(obj, keys) {
        return eval_color_rgb(&track, env, default);
    }
    for &k in keys {
        if let Some(v) = obj.preserved.get(k)
            && let Some(rgba) = parse_json_rgba(v)
        {
            return [rgba[0], rgba[1], rgba[2]];
        }
    }
    default
}

pub(crate) fn eval_model_lid_rotation(data: &zc_project::ModelData, env: &EvalEnv<'_>) -> f32 {
    for k in ["lidRotation", "lid_rotation", "lidAngle", "lid"] {
        if let Some(tr) = data.model_properties.get(k) {
            return eval_f32(tr, env);
        }
    }
    0.0
}

pub(crate) fn build_model_mesh_cpu(data: &zc_project::ModelData, env: &EvalEnv<'_>) -> MeshData {
    // CM3 built-in procedural preset models (`1` = AK-47, `2` = Mystery Box with animated lid).
    if let Some(preset) = data.preset_type
        && matches!(preset, 1 | 2)
    {
        let lid_rot = eval_model_lid_rotation(data, env);
        return build_preset_model(preset, lid_rot);
    }
    if let Some(id) = data.asset_id.as_deref()
        && let Some(rec) = env.project.assets.get(id)
        && let Some(bytes) = rec.bytes.as_deref()
    {
        let is_glb_or_gltf = bytes.starts_with(b"glTF")
            || rec.filename.to_ascii_lowercase().ends_with(".glb")
            || rec.filename.to_ascii_lowercase().ends_with(".gltf")
            || bytes.iter().copied().find(|b| !b.is_ascii_whitespace()) == Some(b'{');
        if is_glb_or_gltf && let Ok(mesh) = parse_gltf_or_glb(bytes) {
            return mesh;
        }
        if let Ok(text) = std::str::from_utf8(bytes)
            && let Ok(mesh) = parse_obj(text)
        {
            return mesh;
        }
    }
    build_box(12.0, 12.0, 12.0)
}

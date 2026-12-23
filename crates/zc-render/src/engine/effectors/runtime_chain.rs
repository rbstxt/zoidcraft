use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_scene_effector_chain(
    objects: &[Object3D],
    parent_world: Mat4,
    eval_graph: &EvaluatedSceneGraph3D<'_>,
    node_idx: usize,
    rest_mesh: Arc<MeshData>,
    initial_world: Mat4,
    effector_chain: &[usize],
    effector_kinds: &[Option<SceneEffectorKind>],
    shared_effector_bounds: &HashMap<Uuid, SharedEffectorBounds>,
    char_ctx: Option<CharacterFractureContext>,
    env: &EvalEnv<'_>,
    voronoi_cache: &mut HashMap<u64, CachedVoronoiStage>,
    cache_tick: &mut u64,
) -> Vec<DeformedInstance> {
    let mut instances = vec![DeformedInstance {
        mesh: Arc::clone(&rest_mesh),
        world: initial_world,
    }];
    let mut upstream_deformers: Vec<usize> = Vec::new();
    let mut curved_upstream = false;
    let node_world = eval_graph.nodes[node_idx].world_mat;
    let initial_local_offset = if node_world.determinant().abs() > 1e-9 {
        node_world.inverse() * initial_world
    } else {
        Mat4::IDENTITY
    };

    for (step_idx, &e_idx) in effector_chain.iter().enumerate() {
        let Some(kind) = effector_kinds[e_idx] else {
            continue;
        };
        let e_node = &eval_graph.nodes[e_idx];
        let e_obj_env = env.with_object(e_node.obj.id);
        let e_env = e_obj_env.with_parent_props(&e_node.parent_props);
        let e_world = e_node.world_mat;

        match kind {
            SceneEffectorKind::Repeater(mode) => {
                let rep = parse_repeater_params(e_node.obj, mode, &e_env);
                if rep.mode == RepeaterMode::Echo {
                    let head = env.cut[0];
                    let frames =
                        repeater_echo_frames(env.clock_frame(), rep.count, rep.delay_frames)
                            .into_iter()
                            .map(|f| f - head);
                    let mut next = Vec::with_capacity(frames.len() * instances.len());
                    let mut echo_frame_cache: HashMap<u64, Vec<DeformedInstance>> = HashMap::new();
                    let target_uuid = eval_graph.nodes[node_idx].obj.id;
                    for ef in frames {
                        if (ef - env.frame).abs() < 1e-6 {
                            for inst in &instances {
                                next.push(DeformedInstance {
                                    mesh: Arc::clone(&inst.mesh),
                                    world: inst.world,
                                });
                            }
                            continue;
                        }
                        let frame_key = ef.to_bits();
                        if let Some(cached) = echo_frame_cache.get(&frame_key) {
                            for inst in cached {
                                next.push(DeformedInstance {
                                    mesh: Arc::clone(&inst.mesh),
                                    world: inst.world,
                                });
                            }
                            continue;
                        }
                        let echo_env = env_at_frame(env, ef);
                        let echo_graph = evaluate_scene_graph_3d(objects, parent_world, &echo_env);
                        let echo_e_world = echo_graph
                            .by_uuid
                            .get(&e_node.obj.id)
                            .map_or(e_world, |&ei| echo_graph.nodes[ei].world_mat);
                        let inv_echo_e = if echo_e_world.determinant().abs() > 1e-9 {
                            echo_e_world.inverse()
                        } else {
                            Mat4::IDENTITY
                        };
                        // Anchor historical child transforms into the Echo Repeater's current frame
                        // (matching Zoidium `scene-repeaters.js:rebuildEchoInstances`).
                        let anchor_delta = e_world * inv_echo_e;
                        let echo_child_world = echo_graph
                            .by_uuid
                            .get(&target_uuid)
                            .map_or(initial_world, |&i| {
                                echo_graph.nodes[i].world_mat * initial_local_offset
                            });
                        let evaluated = if step_idx == 0 {
                            vec![DeformedInstance {
                                mesh: Arc::clone(&rest_mesh),
                                world: anchor_delta * echo_child_world,
                            }]
                        } else {
                            let echo_upstream: Vec<usize> = effector_chain[..step_idx]
                                .iter()
                                .filter_map(|&u_idx| {
                                    echo_graph
                                        .by_uuid
                                        .get(&eval_graph.nodes[u_idx].obj.id)
                                        .copied()
                                })
                                .collect();
                            let echo_kinds: Vec<Option<SceneEffectorKind>> = echo_graph
                                .nodes
                                .iter()
                                .map(|n| detect_scene_effector_kind(n.obj))
                                .collect();
                            let echo_node_idx =
                                echo_graph.by_uuid.get(&target_uuid).copied().unwrap_or(0);
                            let mut echo_insts = apply_scene_effector_chain(
                                objects,
                                parent_world,
                                &echo_graph,
                                echo_node_idx,
                                Arc::clone(&rest_mesh),
                                echo_child_world,
                                &echo_upstream,
                                &echo_kinds,
                                shared_effector_bounds,
                                char_ctx,
                                &echo_env,
                                voronoi_cache,
                                cache_tick,
                            );
                            for inst in &mut echo_insts {
                                inst.world = anchor_delta * inst.world;
                            }
                            echo_insts
                        };
                        for inst in &evaluated {
                            next.push(DeformedInstance {
                                mesh: Arc::clone(&inst.mesh),
                                world: inst.world,
                            });
                        }
                        echo_frame_cache.insert(frame_key, evaluated);
                    }
                    instances = next;
                } else {
                    let count = rep.count.clamp(1, MAX_REPEATS);
                    let inv_r = if e_world.determinant().abs() > 1e-9 {
                        e_world.inverse()
                    } else {
                        Mat4::IDENTITY
                    };
                    let mut next = Vec::with_capacity(instances.len() * count as usize);
                    for inst in &instances {
                        let rel = inv_r * inst.world;
                        for copy_i in 0..count {
                            let tr = repeater_instance_transform(&rep, copy_i);
                            let copy_local = Transform3D {
                                position: tr.position,
                                rotation: tr.rotation_rad,
                                scale: tr.scale,
                                euler_order: rep.euler_order,
                            }
                            .to_matrix();
                            next.push(DeformedInstance {
                                mesh: Arc::clone(&inst.mesh),
                                world: e_world * copy_local * rel,
                            });
                        }
                    }
                    instances = next;
                }
            }
            SceneEffectorKind::RadialRepeater => {
                let count = eval_obj_u32(e_node.obj, &["count", "copies", "repeats"], 8, &e_env)
                    .clamp(1, MAX_REPEATS);
                let has_sweep = lookup_obj_prop_value(e_node.obj, &["sweep"]).is_some();
                let has_end_angle =
                    lookup_obj_prop_value(e_node.obj, &["endAngle", "end_angle"]).is_some();
                let zoidium_radial = has_sweep && !has_end_angle;
                let radius = eval_obj_f32(
                    e_node.obj,
                    &["radius"],
                    if zoidium_radial { 100.0 } else { 20.0 },
                    &e_env,
                );
                let radians_mode = e_node
                    .obj
                    .preserved
                    .get("zoidiumRadialRadians")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(zoidium_radial);
                let raw_start =
                    eval_obj_f32(e_node.obj, &["startAngle", "start_angle"], 0.0, &e_env);
                let start_angle_rad = if radians_mode {
                    raw_start
                } else {
                    raw_start.to_radians()
                };
                let span_rad = if zoidium_radial {
                    let raw_sweep =
                        eval_obj_f32(e_node.obj, &["sweep"], std::f32::consts::TAU, &e_env);
                    if radians_mode {
                        raw_sweep
                    } else {
                        raw_sweep.to_radians()
                    }
                } else {
                    let raw_end =
                        eval_obj_f32(e_node.obj, &["endAngle", "end_angle"], 360.0, &e_env);
                    let end_rad = if radians_mode {
                        raw_end
                    } else {
                        raw_end.to_radians()
                    };
                    end_rad - start_angle_rad
                };
                let default_align = u32::from(!zoidium_radial);
                let align_to_circle = if let Some(s) = eval_obj_str(
                    e_node.obj,
                    &["alignToCircle", "align_to_circle", "align"],
                    &e_env,
                ) {
                    !matches!(
                        s.trim().to_ascii_lowercase().as_str(),
                        "0" | "false" | "no" | "off"
                    )
                } else {
                    eval_obj_u32(
                        e_node.obj,
                        &["alignToCircle", "align_to_circle", "align"],
                        default_align,
                        &e_env,
                    ) != 0
                };
                // Axis: 0 = X (YZ plane), 1 = Y (XZ plane), 2 = Z (XY plane).
                // Zoidium `plane`: 0 = XY (axis 2), 1 = XZ (axis 1, default), 2 = YZ (axis 0).
                let axis = if lookup_obj_prop_value(e_node.obj, &["axis"]).is_some() {
                    if let Some(s) = eval_obj_str(e_node.obj, &["axis"], &e_env) {
                        match s.trim().to_ascii_lowercase().as_str() {
                            "x" | "0" => 0u32,
                            "y" | "1" => 1u32,
                            _ => 2u32,
                        }
                    } else {
                        eval_obj_u32(e_node.obj, &["axis"], 2, &e_env).min(2)
                    }
                } else if lookup_obj_prop_value(e_node.obj, &["plane"]).is_some() {
                    match eval_obj_u32(e_node.obj, &["plane"], 1, &e_env) {
                        0 => 2u32, // XY -> around Z
                        2 => 0u32, // YZ -> around X
                        _ => 1u32, // XZ -> around Y
                    }
                } else if zoidium_radial {
                    1u32
                } else {
                    2u32
                };
                let rot_step = eval_obj_vec3(
                    e_node.obj,
                    &["rotationStep", "rotation_step"],
                    Vec3::ZERO,
                    &e_env,
                );
                let scale_end =
                    eval_obj_vec3(e_node.obj, &["scaleEnd", "scale_end"], Vec3::ONE, &e_env);
                let full_circle = (span_rad.abs() - std::f32::consts::TAU).abs() < 1e-3;
                let inv_r = if e_world.determinant().abs() > 1e-9 {
                    e_world.inverse()
                } else {
                    Mat4::IDENTITY
                };
                let euler_order = map_euler_order(e_node.obj.euler_order);
                let mut next = Vec::with_capacity(instances.len() * count as usize);
                for inst in &instances {
                    let rel = inv_r * inst.world;
                    for copy_i in 0..count {
                        let angle_t = if count <= 1 {
                            0.0
                        } else if full_circle {
                            (copy_i as f32) / (count as f32)
                        } else {
                            (copy_i as f32) / ((count - 1) as f32)
                        };
                        let scale_t = if count <= 1 {
                            0.0
                        } else {
                            (copy_i as f32) / ((count - 1) as f32)
                        };
                        let a = start_angle_rad + span_rad * angle_t;
                        let (s, c) = a.sin_cos();
                        let (pos, base_rot) = match axis {
                            0 => (
                                Vec3::new(0.0, c * radius, s * radius),
                                if align_to_circle {
                                    Vec3::new(a, 0.0, 0.0)
                                } else {
                                    Vec3::ZERO
                                },
                            ),
                            1 => (
                                Vec3::new(c * radius, 0.0, s * radius),
                                if align_to_circle {
                                    Vec3::new(0.0, -a, 0.0)
                                } else {
                                    Vec3::ZERO
                                },
                            ),
                            _ => (
                                Vec3::new(c * radius, s * radius, 0.0),
                                if align_to_circle {
                                    Vec3::new(0.0, 0.0, a)
                                } else {
                                    Vec3::ZERO
                                },
                            ),
                        };
                        let rot = base_rot + rot_step * (copy_i as f32);
                        let scale = Vec3::ONE.lerp(scale_end, scale_t);
                        let copy_local = Transform3D {
                            position: pos,
                            rotation: rot,
                            scale,
                            euler_order,
                        }
                        .to_matrix();
                        next.push(DeformedInstance {
                            mesh: Arc::clone(&inst.mesh),
                            world: e_world * copy_local * rel,
                        });
                    }
                }
                instances = next;
            }
            SceneEffectorKind::GridRepeater => {
                let nx = eval_obj_u32(e_node.obj, &["countX", "count_x", "xCount"], 3, &e_env)
                    .clamp(1, 32);
                let ny = eval_obj_u32(e_node.obj, &["countY", "count_y", "yCount"], 3, &e_env)
                    .clamp(1, 32);
                let nz = eval_obj_u32(e_node.obj, &["countZ", "count_z", "zCount"], 1, &e_env)
                    .clamp(1, 32);
                let default_sp = eval_obj_f32(e_node.obj, &["spacing"], 12.0, &e_env);
                let spacing_v = eval_obj_vec3(
                    e_node.obj,
                    &["spacing", "gridSpacing", "step"],
                    Vec3::splat(default_sp),
                    &e_env,
                );
                let sp_x =
                    eval_obj_f32(e_node.obj, &["spacingX", "spacing_x"], spacing_v.x, &e_env);
                let sp_y =
                    eval_obj_f32(e_node.obj, &["spacingY", "spacing_y"], spacing_v.y, &e_env);
                let sp_z =
                    eval_obj_f32(e_node.obj, &["spacingZ", "spacing_z"], spacing_v.z, &e_env);
                let centered = eval_obj_bool(e_node.obj, &["centered"], true, &e_env);
                let inv_r = if e_world.determinant().abs() > 1e-9 {
                    e_world.inverse()
                } else {
                    Mat4::IDENTITY
                };
                let total_cap = (nx * ny * nz).min(MAX_REPEATS) as usize;
                let mut next = Vec::with_capacity(instances.len() * total_cap);
                for inst in &instances {
                    let rel = inv_r * inst.world;
                    let mut emitted = 0usize;
                    let center_x = if centered {
                        (nx as f32 - 1.0) * 0.5
                    } else {
                        0.0
                    };
                    let center_y = if centered {
                        (ny as f32 - 1.0) * 0.5
                    } else {
                        0.0
                    };
                    let center_z = if centered {
                        (nz as f32 - 1.0) * 0.5
                    } else {
                        0.0
                    };
                    'grid: for iz in 0..nz {
                        let oz = (iz as f32 - center_z) * sp_z;
                        for iy in 0..ny {
                            let oy = (iy as f32 - center_y) * sp_y;
                            for ix in 0..nx {
                                if emitted >= total_cap {
                                    break 'grid;
                                }
                                let ox = (ix as f32 - center_x) * sp_x;
                                let copy_local = Mat4::from_translation(Vec3::new(ox, oy, oz));
                                next.push(DeformedInstance {
                                    mesh: Arc::clone(&inst.mesh),
                                    world: e_world * copy_local * rel,
                                });
                                emitted += 1;
                            }
                        }
                    }
                }
                instances = next;
            }
            SceneEffectorKind::Twist => {
                let params = parse_twist_params(e_node.obj, &e_env);
                let group_bounds = shared_effector_bounds
                    .get(&e_node.obj.id)
                    .filter(|entry| entry.mesh_count >= 2)
                    .map(|entry| entry.bounds);
                let shared_bounds = union_aabb(
                    group_bounds,
                    compute_instances_shared_bounds(&instances, e_world),
                );
                for inst in &mut instances {
                    let Some(df) = compute_deformer_frame(e_world, inst.world) else {
                        continue;
                    };
                    let deformed =
                        apply_twist_with_params(&inst.mesh, &params, shared_bounds, Some(&df));
                    inst.mesh = Arc::new(deformed);
                }
                upstream_deformers.push(e_idx);
                curved_upstream = true;
            }
            SceneEffectorKind::Warp => {
                let params = parse_warp_params(e_node.obj, &e_env);
                let group_bounds = shared_effector_bounds
                    .get(&e_node.obj.id)
                    .filter(|entry| entry.mesh_count >= 2)
                    .map(|entry| entry.bounds);
                let shared_bounds = union_aabb(
                    group_bounds,
                    compute_instances_shared_bounds(&instances, e_world),
                );
                for inst in &mut instances {
                    let Some(df) = compute_deformer_frame(e_world, inst.world) else {
                        continue;
                    };
                    let deformed =
                        apply_warp_with_params(&inst.mesh, &params, shared_bounds, Some(&df));
                    inst.mesh = Arc::new(deformed);
                }
                upstream_deformers.push(e_idx);
                curved_upstream = true;
            }
            SceneEffectorKind::Shear => {
                let params = parse_shear_params(e_node.obj, &e_env);
                let group_bounds = shared_effector_bounds
                    .get(&e_node.obj.id)
                    .filter(|entry| entry.mesh_count >= 2)
                    .map(|entry| entry.bounds);
                let shared_bounds = union_aabb(
                    group_bounds,
                    compute_instances_shared_bounds(&instances, e_world),
                );
                for inst in &mut instances {
                    let Some(df) = compute_deformer_frame(e_world, inst.world) else {
                        continue;
                    };
                    let deformed =
                        apply_shear_with_params(&inst.mesh, &params, shared_bounds, Some(&df));
                    inst.mesh = Arc::new(deformed);
                }
                upstream_deformers.push(e_idx);
                curved_upstream = true;
            }
            SceneEffectorKind::Plain => {
                let params = parse_plain_params(e_node.obj, &e_env);
                let group_bounds = shared_effector_bounds
                    .get(&e_node.obj.id)
                    .filter(|entry| entry.mesh_count >= 2)
                    .map(|entry| entry.bounds);
                let shared_bounds = union_aabb(
                    group_bounds,
                    compute_instances_shared_bounds(&instances, e_world),
                );
                for inst in &mut instances {
                    let Some(df) = compute_deformer_frame(e_world, inst.world) else {
                        continue;
                    };
                    let deformed = apply_plain(&inst.mesh, &params, shared_bounds, Some(&df));
                    inst.mesh = Arc::new(deformed);
                }
                upstream_deformers.push(e_idx);
            }
            SceneEffectorKind::VoronoiFracture => {
                let params = parse_voronoi_params(e_node.obj, &e_env);
                let char_mode = parse_voronoi_character_mode(e_node.obj, &e_env);
                let group_entry = shared_effector_bounds.get(&e_node.obj.id).copied();
                let group_bounds = group_entry
                    .filter(|entry| entry.mesh_count >= 2)
                    .map(|entry| entry.bounds);
                let inst_bounds = compute_instances_shared_bounds(&instances, e_world);
                let field_shared_bounds = union_aabb(group_bounds, inst_bounds);
                let use_unified_grid =
                    group_entry.is_some_and(|e| e.distinct_nodes >= 2) || instances.len() > 1;
                for inst in &mut instances {
                    let df = compute_deformer_frame(e_world, inst.world);
                    let deformed = apply_voronoi_to_instance(
                        &inst.mesh,
                        &params,
                        char_mode,
                        char_ctx,
                        field_shared_bounds,
                        use_unified_grid,
                        df.as_ref(),
                        voronoi_cache,
                        cache_tick,
                    );
                    inst.mesh = Arc::new(deformed);
                }
                upstream_deformers.push(e_idx);
            }
            SceneEffectorKind::Delay => {
                let params = parse_delay_params(e_node.obj, &e_env);
                let window = params.window.clamp(1, 120);
                if params.strength > 0.0
                    && env.clock_frame() > 0.0
                    && !upstream_deformers.is_empty()
                {
                    let target_uuid = eval_graph.nodes[node_idx].obj.id;
                    let mut history_by_inst: Vec<Vec<MeshData>> =
                        vec![Vec::with_capacity(window as usize); instances.len()];
                    for step in 1..=window {
                        let hf = (env.frame - f64::from(step)).max(env.history_min_frame());
                        let h_env = env_at_frame(env, hf);
                        let h_graph = evaluate_scene_graph_3d(objects, parent_world, &h_env);
                        let h_world = h_graph
                            .by_uuid
                            .get(&target_uuid)
                            .map_or(initial_world, |&i| {
                                h_graph.nodes[i].world_mat * initial_local_offset
                            });
                        let h_upstream: Vec<usize> = upstream_deformers
                            .iter()
                            .filter_map(|&u_idx| {
                                h_graph
                                    .by_uuid
                                    .get(&eval_graph.nodes[u_idx].obj.id)
                                    .copied()
                            })
                            .collect();
                        let h_kinds: Vec<Option<SceneEffectorKind>> = h_graph
                            .nodes
                            .iter()
                            .map(|n| detect_scene_effector_kind(n.obj))
                            .collect();
                        let h_node_idx = h_graph.by_uuid.get(&target_uuid).copied().unwrap_or(0);
                        let h_insts = apply_scene_effector_chain(
                            objects,
                            parent_world,
                            &h_graph,
                            h_node_idx,
                            Arc::clone(&rest_mesh),
                            h_world,
                            &h_upstream,
                            &h_kinds,
                            shared_effector_bounds,
                            char_ctx,
                            &h_env,
                            voronoi_cache,
                            cache_tick,
                        );
                        for (slot, hi) in history_by_inst.iter_mut().zip(h_insts) {
                            slot.push((*hi.mesh).clone());
                        }
                    }
                    for (inst, hist) in instances.iter_mut().zip(history_by_inst.iter()) {
                        let hist_refs: Vec<&MeshData> = hist.iter().collect();
                        let ref_rest = if rest_mesh.vertices.len() == inst.mesh.vertices.len() {
                            rest_mesh.as_ref()
                        } else {
                            inst.mesh.as_ref()
                        };
                        let delayed = apply_delay(
                            ref_rest,
                            inst.mesh.as_ref(),
                            &hist_refs,
                            &params,
                            curved_upstream,
                        );
                        inst.mesh = Arc::new(delayed);
                    }
                }
            }
        }
    }

    instances
}

pub(crate) fn compute_instances_shared_bounds(
    instances: &[DeformedInstance],
    deformer_world: Mat4,
) -> Option<Aabb3> {
    if instances.len() <= 1 {
        return None;
    }
    let pairs: Vec<(&MeshData, Mat4)> = instances
        .iter()
        .map(|i| (i.mesh.as_ref(), i.world))
        .collect();
    compute_shared_deformer_bounds(&pairs, deformer_world)
}

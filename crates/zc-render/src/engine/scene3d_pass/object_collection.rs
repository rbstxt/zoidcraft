use super::*;

impl ProjectRenderEngine {
    pub(crate) fn collect_scene_objects(
        &mut self,
        objects: &[Object3D],
        parent_world: Mat4,
        env: &EvalEnv<'_>,
        out: &mut CollectedScene3D,
    ) {
        let eval_graph = evaluate_scene_graph_3d(objects, parent_world, env);
        let effectors_active =
            env.plugins.is_enabled("repeater") || env.plugins.is_enabled("effector-plus");
        let expresstext_active =
            env.plugins.is_enabled("expresstext-plus") || env.plugins.is_enabled("text-plus");

        let mut effector_kinds: Vec<Option<SceneEffectorKind>> = vec![None; eval_graph.nodes.len()];
        let mut has_mesh_descendant: Vec<bool> = vec![false; eval_graph.nodes.len()];
        for (idx, node) in eval_graph.nodes.iter().enumerate() {
            if effectors_active && node.render_enabled {
                effector_kinds[idx] = detect_scene_effector_kind(node.obj);
            }
            if matches!(
                node.obj.kind,
                Object3DKind::Shape3D(_) | Object3DKind::Text3D(_) | Object3DKind::Model(_)
            ) && node.render_enabled
            {
                let mut cur = Some(idx);
                while let Some(c) = cur {
                    has_mesh_descendant[c] = true;
                    cur = eval_graph.nodes[c].parent;
                }
            }
        }

        let mut pending_effected: Vec<PendingEffectedMesh> = Vec::new();
        for (node_idx, node) in eval_graph.nodes.iter().enumerate() {
            if !node.render_enabled {
                continue;
            }
            let obj = node.obj;
            let world = node.world_mat;
            let obj_env = env.with_object(obj.id);
            let node_env = obj_env.with_parent_props(&node.parent_props);

            'node: {
                match &obj.kind {
                    Object3DKind::Group { .. } | Object3DKind::Dummy { .. } => {
                        // Check Optical Flares (`zoidium:optical-flares/flare` / `type: 13`).
                        if env.plugins.is_enabled("optical-flares") && is_optical_flare_object(obj)
                        {
                            out.optical_flares
                                .push(collect_optical_flare(obj, world, &node_env));
                            out.optical_flare_modes
                                .push(parse_optical_flare_source_mode(
                                    obj,
                                    out.viewport_dims,
                                    &node_env,
                                ));
                        }
                        // Check Trapcode Suite (`Particular`, `Form`, `Plexus`, `3D Stroke`, `Lux`).
                        if env.plugins.is_enabled("trapcode-suite")
                            && let Some(tc_kind) = detect_trapcode_extended_kind(obj)
                        {
                            self.collect_trapcode_object(obj, tc_kind, world, &node_env, out);
                        }
                    }
                    Object3DKind::Camera(cam) => {
                        let parent_mat = node
                            .parent
                            .map_or(parent_world, |p| eval_graph.nodes[p].world_mat);
                        let cam_params = build_camera_params_from_node(
                            cam,
                            obj,
                            parent_mat,
                            node.local_pos,
                            node.local_rot,
                            node.local_scale,
                            node.euler_order,
                            &node_env,
                            out.viewport_dims,
                        );
                        let is_cam_plus = is_camera_plus_object(obj, env.plugins);
                        let should_select = if cam.active && is_cam_plus {
                            !out.camera_is_camera_plus
                        } else if cam.active {
                            !out.camera_is_active
                        } else {
                            out.camera.is_none()
                        };
                        if should_select {
                            out.camera = Some(cam_params);
                            out.camera_is_active = cam.active;
                            out.camera_is_camera_plus = cam.active && is_cam_plus;
                            out.dof = eval_camera_dof(cam, &node_env);
                        }
                        let aspect = out.viewport_dims[0].max(1.0) / out.viewport_dims[1].max(1.0);
                        let fov_deg = eval_camera_effective_fov_deg(cam, aspect, &node_env);
                        let near = (cam.near as f32).max(1e-4);
                        let far = (cam.far as f32).max(near + 1.0);
                        out.camera_helpers.push(CollectedCameraHelper {
                            object_id: obj.id,
                            fov_deg,
                            aspect,
                            near,
                            far,
                            world: world.to_cols_array_2d(),
                        });
                    }
                    Object3DKind::Light(light) => {
                        let mut color = eval_color_rgb(&light.color, &node_env, [1.0, 1.0, 1.0]);
                        let ground =
                            eval_color_rgb(&light.ground_color, &node_env, [0.2, 0.2, 0.2]);
                        // P5 P1: CM3 light.target lives in world space (parent === null),
                        // updated in-place by TrackTo `solveLightAim` when constrained.
                        let target_world = node.light_target_world.unwrap_or_else(|| {
                            Vec3::from_array(eval_vec3(&light.target, &node_env))
                        });
                        let mut intensity = eval_f32(&light.intensity, &node_env);
                        let mut angle_deg = eval_f32(&light.angle, &node_env);
                        let mut kind = map_light_kind(light.kind);
                        let mut position = world.w_axis.truncate().to_array();
                        let mut target = target_world.to_array();
                        let distance = if light.distance.is_finite() {
                            (light.distance as f32).max(0.0)
                        } else {
                            0.0
                        };
                        let decay = if light.decay.is_finite() {
                            (light.decay as f32).max(0.0)
                        } else {
                            1.0
                        };
                        let mut penumbra = if light.penumbra.is_finite() {
                            (light.penumbra as f32).clamp(0.0, 1.0)
                        } else {
                            0.5
                        };
                        if !intensity.is_finite() || intensity < 0.0 {
                            intensity = 0.0;
                        }
                        let mut helper_kind = kind;
                        let mut helper_angle = angle_deg;
                        let mut helper_ground = ground;
                        let mut light_ground = ground;
                        let mut light_ies_profile = None;
                        let plugin_kind = obj
                            .preserved
                            .get("zoidiumPluginObjectType")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        if plugin_kind.contains("area-light") || plugin_kind.contains("area_light")
                        {
                            // Real rectangular Area Light (GPU kind 6, Linearly Transformed Cosines):
                            // pack exact world right axis (`u_axis`), oriented emission normal,
                            // and `half_width` / `half_height` into `SceneLight`.
                            let area_w = eval_obj_f32(obj, &["width", "sizeX"], 20.0, &node_env)
                                .clamp(0.1, 1000.0);
                            let area_h = eval_obj_f32(obj, &["height", "sizeY"], 12.0, &node_env)
                                .clamp(0.1, 1000.0);
                            let half_w = (area_w * 0.5).clamp(0.05, 500.0);
                            let half_h = (area_h * 0.5).clamp(0.05, 500.0);
                            let p = Vec3::from_array(position);
                            let fwd = target_light_direction(p, target_world, Vec3::Z);
                            let u_axis = rectangular_light_width_axis(fwd);
                            target = (p + fwd * 50.0).to_array();
                            kind = RenderLightKind::Point;
                            helper_kind = RenderLightKind::Spot;
                            helper_angle = 60.0;
                            light_ground = u_axis.to_array();
                            angle_deg = half_w;
                            penumbra = -(1000.0 + half_h);
                        } else if plugin_kind.contains("ies-light")
                            || plugin_kind.contains("ies_light")
                        {
                            // Real LM-63 `.ies` Photometric Light (GPU kind 7):
                            // parse `.ies` profile text (asset or inline) or preset candela LUT
                            // and orient toward its Target property, including the default origin.
                            let p = Vec3::from_array(position);
                            let fwd = target_light_direction(p, target_world, Vec3::NEG_Z);
                            target = (p + fwd * 50.0).to_array();
                            light_ies_profile = Some(resolve_ies_profile(
                                &mut self.ies_profile_cache,
                                obj,
                                &node_env,
                            ));
                            kind = RenderLightKind::Point;
                            helper_kind = RenderLightKind::Spot;
                            helper_angle = if angle_deg > 1.0 {
                                angle_deg.clamp(12.0, 120.0)
                            } else {
                                60.0
                            };
                            light_ground = [0.0, 0.0, 0.0];
                            angle_deg = 0.0;
                            penumbra = -2000.0;
                        } else if plugin_kind.contains("portal-light")
                            || plugin_kind.contains("portal_light")
                        {
                            // Real Portal Light (GPU kind 8): the portal rectangle is integrated
                            // with the same Linearly Transformed Cosine emitter as Area lights.
                            let portal_w = eval_obj_f32(obj, &["width", "sizeX"], 24.0, &node_env)
                                .clamp(0.1, 1000.0);
                            let portal_h = eval_obj_f32(obj, &["height", "sizeY"], 24.0, &node_env)
                                .clamp(0.1, 1000.0);
                            let half_w = (portal_w * 0.5).clamp(0.05, 500.0);
                            let half_h = (portal_h * 0.5).clamp(0.05, 500.0);
                            let p = Vec3::from_array(position);
                            let fwd = target_light_direction(p, target_world, Vec3::Z);
                            let u_axis = rectangular_light_width_axis(fwd);
                            target = (p + fwd * 50.0).to_array();
                            kind = RenderLightKind::Point;
                            helper_kind = RenderLightKind::Spot;
                            helper_angle = 75.0;
                            light_ground = u_axis.to_array();
                            angle_deg = half_w;
                            penumbra = -(3000.0 + half_h);
                        } else if plugin_kind.contains("sun-light")
                            || plugin_kind.contains("sun_light")
                        {
                            kind = RenderLightKind::Directional;
                            helper_kind = RenderLightKind::Directional;
                            let elev = eval_obj_f32(obj, &["sunElevation"], 45.0, &node_env)
                                .clamp(-90.0, 90.0)
                                .to_radians();
                            let azim =
                                eval_obj_f32(obj, &["sunAzimuth"], 135.0, &node_env).to_radians();
                            let sun_dir = Vec3::new(
                                elev.cos() * azim.cos(),
                                elev.sin(),
                                elev.cos() * azim.sin(),
                            );
                            position = (sun_dir * 200.0).to_array();
                            target = [0.0, 0.0, 0.0];
                            let kelvin = eval_obj_f32(obj, &["temperature"], 5600.0, &node_env)
                                .clamp(1000.0, 15_000.0);
                            let k_rgb = kelvin_to_rgb(kelvin);
                            color = [
                                (color[0] * k_rgb[0]).clamp(0.0, 1.0),
                                (color[1] * k_rgb[1]).clamp(0.0, 1.0),
                                (color[2] * k_rgb[2]).clamp(0.0, 1.0),
                            ];
                            helper_ground = ground;
                        }
                        if kind == RenderLightKind::Spot
                            && (!angle_deg.is_finite() || angle_deg <= 0.0)
                        {
                            intensity = 0.0;
                        }
                        if light.cast_shadow && light.shadow_map_size > 0 {
                            out.max_shadow_map_size =
                                out.max_shadow_map_size.max(light.shadow_map_size);
                        }
                        if out.lights.len() < MAX_SCENE_LIGHTS {
                            out.lights.push(SceneLight {
                                kind,
                                color,
                                ground_color: light_ground,
                                position,
                                target,
                                intensity,
                                angle_deg,
                                distance,
                                decay,
                                penumbra,
                                ies_profile: light_ies_profile,
                                cast_shadow: light.cast_shadow,
                                shadow_bias: light.shadow_bias as f32,
                            });
                        }
                        out.light_helpers.push(CollectedLightHelper {
                            object_id: obj.id,
                            kind: helper_kind,
                            position,
                            target,
                            angle_deg: helper_angle,
                            color,
                            ground_color: helper_ground,
                        });
                    }
                    Object3DKind::Shape3D(shape) => {
                        let effector_chain = collect_node_effector_chain(
                            &eval_graph,
                            node_idx,
                            &effector_kinds,
                            &has_mesh_descendant,
                        );
                        let mat_eval = self.evaluate_material(obj.material.as_ref(), &node_env);
                        let slot_mats = self.evaluate_object_slot_materials(obj, &node_env);
                        let (cast_sh, recv_sh) = object_shadow_flags(obj);
                        let has_voronoi = effector_chain.iter().any(|&i| {
                            effector_kinds[i] == Some(SceneEffectorKind::VoronoiFracture)
                        });
                        let is_plugin_geometry =
                            matches!(shape, Shape3DKind::PluginGeometry { .. });
                        if effector_chain.is_empty() {
                            let cached = if is_plugin_geometry {
                                self.ensure_plugin_geometry_mesh(obj, shape, &node_env)
                            } else {
                                self.ensure_shape_mesh(obj, shape, &node_env)
                            };
                            if let Some(cached) = cached {
                                push_prepared_mesh_3d(
                                    out, obj.id, &cached, world, &mat_eval, &slot_mats, cast_sh,
                                    recv_sh, false,
                                );
                            }
                        } else {
                            let plugin_base = if is_plugin_geometry {
                                match shape {
                                    Shape3DKind::PluginGeometry {
                                        plugin, properties, ..
                                    } => self.plugin_geometry_base_mesh(
                                        obj.id, plugin, properties, &node_env,
                                    ),
                                    _ => None,
                                }
                            } else {
                                Some(build_shape_mesh_cpu(shape, &node_env))
                            };
                            let Some(plugin_base) = plugin_base else {
                                break 'node;
                            };
                            let mut base_mesh = apply_object_effectors(plugin_base, obj, &node_env);
                            if object_uses_normalized_uv(obj) {
                                apply_normalized_uv_layout(&mut base_mesh);
                            }
                            pending_effected.push(PendingEffectedMesh {
                                node_idx,
                                object_id: obj.id,
                                base_mesh,
                                world,
                                effector_chain,
                                mat_eval,
                                slot_mats,
                                cast_shadow: cast_sh,
                                receive_shadow: recv_sh,
                                is_voronoi: has_voronoi,
                                salt: 0,
                                reflection_visibility: node.reflection_visibility,
                                char_ctx: None,
                            });
                        }
                    }
                    Object3DKind::Text3D(text_data) => {
                        let effector_chain = collect_node_effector_chain(
                            &eval_graph,
                            node_idx,
                            &effector_kinds,
                            &has_mesh_descendant,
                        );
                        let mat_eval = self.evaluate_material(obj.material.as_ref(), &node_env);
                        let slot_mats = self.evaluate_object_slot_materials(obj, &node_env);
                        let (cast_sh, recv_sh) = object_shadow_flags(obj);
                        let has_voronoi = effector_chain.iter().any(|&i| {
                            effector_kinds[i] == Some(SceneEffectorKind::VoronoiFracture)
                        });

                        let express = if expresstext_active {
                            collect_express_text(&eval_graph, node_idx, &node_env)
                        } else {
                            ExpressTextSetup::default()
                        };
                        let text_plus_groups = if env.plugins.is_enabled("text-plus") {
                            collect_text_plus_3d_groups(&eval_graph, node_idx)
                        } else {
                            Vec::new()
                        };
                        // Check if any Voronoi Fracture effector specifies character ranges or per-character mode on this Text3D.
                        let voronoi_char_configs: Vec<VoronoiCharacterConfig> = effector_chain
                            .iter()
                            .copied()
                            .filter(|&e_idx| {
                                effector_kinds[e_idx] == Some(SceneEffectorKind::VoronoiFracture)
                            })
                            .filter_map(|e_idx| {
                                let e_node = &eval_graph.nodes[e_idx];
                                let e_obj_env = env.with_object(e_node.obj.id);
                                let e_env = e_obj_env.with_parent_props(&e_node.parent_props);
                                parse_voronoi_character_config(e_node.obj, e_idx, &e_env)
                            })
                            .collect();

                        if !express.layers.is_empty()
                            || !text_plus_groups.is_empty()
                            || !voronoi_char_configs.is_empty()
                        {
                            let (text_params, ext_opts) =
                                build_text3d_params_and_options(text_data, obj);
                            let char_meshes = self.get_or_build_text_character_meshes(
                                env.project,
                                text_data.font.as_deref(),
                                &text_params,
                                &ext_opts,
                                node.local_scale,
                            );
                            if !char_meshes.is_empty() {
                                let container_world = text_frame(
                                    &eval_graph,
                                    node_idx,
                                    parent_world,
                                    ext_opts.text_scale_mode,
                                );
                                let run = self.express_letter_run(
                                    &eval_graph,
                                    &express,
                                    node_idx,
                                    container_world,
                                    parent_world,
                                    &char_meshes,
                                    &node_env,
                                );
                                let index_offset =
                                    eval_f64(&text_data.character_index_offset, &node_env).round()
                                        as isize
                                        + run.offset as isize;
                                let count_override =
                                    eval_f64(&text_data.character_count_override, &node_env)
                                        .round()
                                        .max(0.0) as usize;
                                let overridden =
                                    (count_override > 0).then(|| ExpressTextLetterList {
                                        total: count_override,
                                        order: (0..count_override).collect(),
                                    });
                                let list = overridden.as_ref().unwrap_or(&run.list);
                                let total = list.total;
                                let aux = &run.aux;

                                let readers: Vec<SceneEtPropReader<'_>> = express
                                    .layers
                                    .iter()
                                    .map(|layer| layer.reader(&node_env, &run))
                                    .collect();
                                let et_layers: Vec<ExpressTextLayer<'_>> = express
                                    .layers
                                    .iter()
                                    .zip(readers.iter())
                                    .map(|(layer, reader)| ExpressTextLayer {
                                        kind: layer.kind,
                                        props: reader,
                                    })
                                    .collect();

                                let voronoi_char_masks: Vec<(usize, Option<Vec<bool>>)> =
                                    voronoi_char_configs
                                        .iter()
                                        .map(|cfg| {
                                            let mask = if cfg.characters_spec.trim().is_empty() {
                                                None
                                            } else {
                                                Some(parse_character_ranges(
                                                    &cfg.characters_spec,
                                                    char_meshes.len(),
                                                    cfg.invert_characters,
                                                ))
                                            };
                                            (cfg.effector_idx, mask)
                                        })
                                        .collect();

                                // Pre-evaluate Character Material overrides from `zoidium:text-plus/character-material` groups.
                                let mut tp_char_mats: Vec<CharacterMaterial> = Vec::new();
                                for &(g_idx, g_kind) in &text_plus_groups {
                                    if g_kind == TextPlus3DGroupKind::CharacterMaterial {
                                        let g_obj = eval_graph.nodes[g_idx].obj;
                                        let g_env = env.with_object(g_obj.id);
                                        let sel = match eval_obj_str(
                                            g_obj,
                                            &["characterNumbers", "characters"],
                                            &g_env,
                                        ) {
                                            Some(raw) => {
                                                let trimmed = raw.trim();
                                                if trimmed.is_empty()
                                                    || trimmed == "*"
                                                    || trimmed.eq_ignore_ascii_case("all")
                                                {
                                                    (0..char_meshes.len()).collect()
                                                } else {
                                                    parse_character_selection(
                                                        trimmed,
                                                        char_meshes.len(),
                                                    )
                                                }
                                            }
                                            None => (0..char_meshes.len()).collect(),
                                        };
                                        let gm =
                                            self.evaluate_material(g_obj.material.as_ref(), &g_env);
                                        let gsm =
                                            self.evaluate_object_slot_materials(g_obj, &g_env);
                                        let bevel_front =
                                            eval_obj_i32(g_obj, &["bevelMaterial"], 0, &g_env) != 1;
                                        tp_char_mats.push(CharacterMaterial {
                                            letters: sel,
                                            material: gm,
                                            slots: gsm,
                                            bevel_front,
                                        });
                                    }
                                }

                                let char_count_local = char_meshes.len();
                                for ch in char_meshes.iter() {
                                    if ch.mesh.indices.is_empty() {
                                        continue;
                                    }
                                    let eff_idx = (ch.index as isize + index_offset)
                                        .clamp(0, total.saturating_sub(1) as isize)
                                        as usize;
                                    let base_local = [
                                        f64::from(ch.anchor_pos.x),
                                        f64::from(ch.anchor_pos.y),
                                        f64::from(ch.anchor_pos.z),
                                    ];

                                    // 1. Evaluate ExpressText+ transform stack (if active)
                                    let mut acc_pos = Vec3::ZERO;
                                    let mut acc_rot_euler = Vec3::ZERO;
                                    let mut acc_scale = Vec3::ONE;
                                    if !et_layers.is_empty() {
                                        let ctrl = evaluate_expresstext_stack(
                                            &et_layers, env.frame, eff_idx, list, base_local, aux,
                                        );
                                        acc_pos += Vec3::new(
                                            ctrl.position[0] as f32,
                                            ctrl.position[1] as f32,
                                            ctrl.position[2] as f32,
                                        );
                                        acc_rot_euler += Vec3::new(
                                            ctrl.rotation[0] as f32,
                                            ctrl.rotation[1] as f32,
                                            ctrl.rotation[2] as f32,
                                        );
                                        acc_scale *= Vec3::new(
                                            ctrl.scale[0] as f32,
                                            ctrl.scale[1] as f32,
                                            ctrl.scale[2] as f32,
                                        );
                                    }

                                    // 2. Evaluate all 7 `zoidium:text-plus/*` 3D modifier groups
                                    if !text_plus_groups.is_empty() {
                                        let (tp_pos, tp_rot, tp_scale) =
                                            evaluate_text_plus_3d_for_char(
                                                &eval_graph,
                                                &text_plus_groups,
                                                ch.index,
                                                char_count_local,
                                                env,
                                            );
                                        acc_pos += tp_pos;
                                        acc_rot_euler += tp_rot;
                                        acc_scale *= tp_scale;
                                    }

                                    // Resolve per-character material override (`character-material` group).
                                    let mut ch_mat = mat_eval.clone();
                                    let mut ch_slot_mats = slot_mats.clone();
                                    for group in &tp_char_mats {
                                        if group.letters.contains(&ch.index) {
                                            let gm = &group.material;
                                            if gm.albedo.is_some()
                                                || gm.matcap.is_some()
                                                || gm.custom_shader_key.is_some()
                                                || gm.params.base_color != [1.0, 1.0, 1.0]
                                                || gm.params.shading != ShadingModel::StandardPbr
                                            {
                                                ch_mat = gm.clone();
                                            }
                                            for (slot_k, slot_m) in &group.slots {
                                                ch_slot_mats.insert(*slot_k, slot_m.clone());
                                            }
                                        }
                                    }

                                    let char_pos = ch.anchor_pos + acc_pos;
                                    let char_rot =
                                        euler_to_quat(acc_rot_euler, express.rotation_order);
                                    let anchor_mat = Mat4::from_scale_rotation_translation(
                                        acc_scale, char_rot, char_pos,
                                    );
                                    let glyph_mat = Mat4::from_translation(ch.mesh_offset)
                                        * Mat4::from_scale(ch.mesh_scale);
                                    let char_world = container_world * anchor_mat * glyph_mat;
                                    let char_salt = (ch.index as u64).wrapping_add(1);
                                    // The last Character Material holding the letter decides.
                                    let bevel_front = text_data.bevel
                                        && tp_char_mats
                                            .iter()
                                            .rev()
                                            .find(|m| m.letters.contains(&ch.index))
                                            .is_some_and(|m| m.bevel_front);
                                    let glyph = || {
                                        let mut mesh = ch.mesh.clone();
                                        if bevel_front {
                                            paint_bevel_as_front(
                                                &mut mesh,
                                                text_data.size[1].max(0.0) as f32,
                                            );
                                        }
                                        mesh
                                    };

                                    // Filter out any VoronoiFracture effector whose `characters`/`invertCharacters` range excludes this character.
                                    let filtered_chain: Vec<usize> = if voronoi_char_masks
                                        .is_empty()
                                    {
                                        effector_chain.clone()
                                    } else {
                                        effector_chain
                                            .iter()
                                            .copied()
                                            .filter(|&idx| {
                                                voronoi_char_masks
                                                    .iter()
                                                    .find(|&&(v_idx, _)| v_idx == idx)
                                                    .and_then(|(_, mask)| mask.as_ref())
                                                    .is_none_or(|mask| {
                                                        mask.get(ch.index).copied().unwrap_or(true)
                                                    })
                                            })
                                            .collect()
                                    };

                                    let et_voronoi_params = if !et_layers.is_empty() {
                                        evaluate_expresstext_voronoi_params(
                                            &et_layers, env.frame, eff_idx, list, base_local,
                                        )
                                        .filter(|vp| {
                                            vp.distance.abs() > 1e-5 || vp.scatter.abs() > 1e-5
                                        })
                                    } else {
                                        None
                                    };

                                    // Fast path: when no effector chain and no active ExpressText+ Voronoi
                                    // shatter, check the GPU mesh cache BEFORE cloning `ch.mesh` or running
                                    // CPU effectors.
                                    if filtered_chain.is_empty() && et_voronoi_params.is_none() {
                                        let mut h =
                                            hash_text3d_and_effectors(text_data, obj, &node_env);
                                        h = hash_u64(h, 0xE7_0001);
                                        h = hash_u64(h, char_salt);
                                        h = hash_u64(h, u64::from(bevel_front));
                                        let key = MeshCacheKey {
                                            object_id: obj.id,
                                            content_hash: h,
                                        };
                                        let cached_opt =
                                            if let Some(hit) = self.touch_cached_mesh(key) {
                                                Some(hit)
                                            } else {
                                                let mut ch_mesh =
                                                    apply_object_effectors(glyph(), obj, &node_env);
                                                if object_uses_normalized_uv(obj) {
                                                    apply_normalized_uv_layout_with_reference(
                                                        &mut ch_mesh,
                                                        Some(ch.uv_reference),
                                                    );
                                                }
                                                if ch_mesh.indices.is_empty() {
                                                    None
                                                } else {
                                                    Some(self.insert_cached_mesh(
                                                        key,
                                                        &ch_mesh,
                                                        "zc-expresstext-char-mesh",
                                                    ))
                                                }
                                            };
                                        if let Some(cached) = cached_opt {
                                            push_prepared_mesh_3d(
                                                out,
                                                obj.id,
                                                &cached,
                                                char_world,
                                                &ch_mat,
                                                &ch_slot_mats,
                                                cast_sh,
                                                recv_sh,
                                                false,
                                            );

                                            // 4. ExpressText+ Repeater effector (`evaluate_expresstext_repeater_instances`).
                                            if !et_layers.is_empty() {
                                                let rep_insts =
                                                    evaluate_expresstext_repeater_instances(
                                                        &et_layers, env.frame, eff_idx, list,
                                                        base_local, aux,
                                                    );
                                                for r_inst in rep_insts {
                                                    let r_pos = ch.anchor_pos
                                                        + Vec3::new(
                                                            r_inst.controls.position[0] as f32,
                                                            r_inst.controls.position[1] as f32,
                                                            r_inst.controls.position[2] as f32,
                                                        );
                                                    let r_rot = euler_to_quat(
                                                        Vec3::new(
                                                            r_inst.controls.rotation[0] as f32,
                                                            r_inst.controls.rotation[1] as f32,
                                                            r_inst.controls.rotation[2] as f32,
                                                        ),
                                                        express.rotation_order,
                                                    );
                                                    let r_scale = Vec3::new(
                                                        r_inst.controls.scale[0] as f32,
                                                        r_inst.controls.scale[1] as f32,
                                                        r_inst.controls.scale[2] as f32,
                                                    );
                                                    let r_world = container_world
                                                        * Mat4::from_scale_rotation_translation(
                                                            r_scale, r_rot, r_pos,
                                                        )
                                                        * glyph_mat;
                                                    let mut r_mat = ch_mat.clone();
                                                    r_mat.params.opacity = (r_mat.params.opacity
                                                        * r_inst.opacity as f32)
                                                        .clamp(0.0, 1.0);
                                                    if r_mat.params.opacity < 0.999
                                                        && r_mat.params.blend
                                                            == MaterialBlend::Opaque
                                                    {
                                                        r_mat.params.blend = MaterialBlend::Normal;
                                                    }
                                                    push_prepared_mesh_3d(
                                                        out,
                                                        obj.id,
                                                        &cached,
                                                        r_world,
                                                        &r_mat,
                                                        &ch_slot_mats,
                                                        cast_sh,
                                                        recv_sh,
                                                        false,
                                                    );
                                                }
                                            }
                                        }
                                        continue;
                                    }

                                    // 3. ExpressText+ Voronoi shatter effector (`shatter_glyph_triangles` + `apply_chunk_pose_to_positions`).
                                    // Keep the glyph completely intact when `distance == 0 && scatter == 0`.
                                    let mut ch_mesh =
                                        apply_object_effectors(glyph(), obj, &node_env);
                                    if object_uses_normalized_uv(obj) {
                                        apply_normalized_uv_layout_with_reference(
                                            &mut ch_mesh,
                                            Some(ch.uv_reference),
                                        );
                                    }
                                    let mut et_voronoi_applied = false;
                                    if let Some(vparams) = &et_voronoi_params {
                                        let shattered = shatter_letter(&ch_mesh, vparams);
                                        if !shattered.indices.is_empty() {
                                            ch_mesh = shattered;
                                            et_voronoi_applied = true;
                                        }
                                    }
                                    let ch_has_voronoi = et_voronoi_applied
                                        || filtered_chain.iter().any(|&i| {
                                            effector_kinds[i]
                                                == Some(SceneEffectorKind::VoronoiFracture)
                                        });

                                    if filtered_chain.is_empty() {
                                        if !ch_mesh.indices.is_empty() {
                                            let mut h = hash_text3d_and_effectors(
                                                text_data, obj, &node_env,
                                            );
                                            h = hash_u64(h, 0xE7_0001);
                                            h = hash_u64(h, char_salt);
                                            h = hash_u64(h, u64::from(bevel_front));
                                            if let Some(vparams) = &et_voronoi_params
                                                && et_voronoi_applied
                                            {
                                                h = hash_shatter(h, vparams);
                                            }
                                            let key = MeshCacheKey {
                                                object_id: obj.id,
                                                content_hash: h,
                                            };
                                            let cached =
                                                self.touch_cached_mesh(key).unwrap_or_else(|| {
                                                    self.insert_cached_mesh(
                                                        key,
                                                        &ch_mesh,
                                                        "zc-expresstext-char-mesh",
                                                    )
                                                });
                                            push_prepared_mesh_3d(
                                                out,
                                                obj.id,
                                                &cached,
                                                char_world,
                                                &ch_mat,
                                                &ch_slot_mats,
                                                cast_sh,
                                                recv_sh,
                                                ch_has_voronoi,
                                            );

                                            // 4. ExpressText+ Repeater effector (`evaluate_expresstext_repeater_instances`).
                                            if !et_layers.is_empty() {
                                                let rep_insts =
                                                    evaluate_expresstext_repeater_instances(
                                                        &et_layers, env.frame, eff_idx, list,
                                                        base_local, aux,
                                                    );
                                                for r_inst in rep_insts {
                                                    let r_pos = ch.anchor_pos
                                                        + Vec3::new(
                                                            r_inst.controls.position[0] as f32,
                                                            r_inst.controls.position[1] as f32,
                                                            r_inst.controls.position[2] as f32,
                                                        );
                                                    let r_rot = euler_to_quat(
                                                        Vec3::new(
                                                            r_inst.controls.rotation[0] as f32,
                                                            r_inst.controls.rotation[1] as f32,
                                                            r_inst.controls.rotation[2] as f32,
                                                        ),
                                                        express.rotation_order,
                                                    );
                                                    let r_scale = Vec3::new(
                                                        r_inst.controls.scale[0] as f32,
                                                        r_inst.controls.scale[1] as f32,
                                                        r_inst.controls.scale[2] as f32,
                                                    );
                                                    let r_world = container_world
                                                        * Mat4::from_scale_rotation_translation(
                                                            r_scale, r_rot, r_pos,
                                                        )
                                                        * glyph_mat;
                                                    let mut r_mat = ch_mat.clone();
                                                    r_mat.params.opacity = (r_mat.params.opacity
                                                        * r_inst.opacity as f32)
                                                        .clamp(0.0, 1.0);
                                                    if r_mat.params.opacity < 0.999
                                                        && r_mat.params.blend
                                                            == MaterialBlend::Opaque
                                                    {
                                                        r_mat.params.blend = MaterialBlend::Normal;
                                                    }
                                                    push_prepared_mesh_3d(
                                                        out,
                                                        obj.id,
                                                        &cached,
                                                        r_world,
                                                        &r_mat,
                                                        &ch_slot_mats,
                                                        cast_sh,
                                                        recv_sh,
                                                        ch_has_voronoi,
                                                    );
                                                }
                                            }
                                        }
                                    } else {
                                        pending_effected.push(PendingEffectedMesh {
                                            node_idx,
                                            object_id: obj.id,
                                            base_mesh: ch_mesh,
                                            world: char_world,
                                            effector_chain: filtered_chain,
                                            mat_eval: ch_mat,
                                            slot_mats: ch_slot_mats,
                                            cast_shadow: cast_sh,
                                            receive_shadow: recv_sh,
                                            is_voronoi: ch_has_voronoi,
                                            salt: char_salt,
                                            reflection_visibility: node.reflection_visibility,
                                            char_ctx: Some(CharacterFractureContext {
                                                char_index: ch.index,
                                            }),
                                        });
                                    }
                                }
                                break 'node;
                            }
                        }

                        if effector_chain.is_empty() {
                            if let Some(cached) = self.ensure_text3d_mesh(obj, text_data, &node_env)
                            {
                                push_prepared_mesh_3d(
                                    out, obj.id, &cached, world, &mat_eval, &slot_mats, cast_sh,
                                    recv_sh, false,
                                );
                            }
                        } else {
                            let mut base_mesh = apply_object_effectors(
                                build_text3d_mesh_cpu(obj, text_data, &node_env),
                                obj,
                                &node_env,
                            );
                            if object_uses_normalized_uv(obj) {
                                apply_normalized_uv_layout(&mut base_mesh);
                            }
                            pending_effected.push(PendingEffectedMesh {
                                node_idx,
                                object_id: obj.id,
                                base_mesh,
                                world,
                                effector_chain,
                                mat_eval,
                                slot_mats,
                                cast_shadow: cast_sh,
                                receive_shadow: recv_sh,
                                is_voronoi: has_voronoi,
                                salt: 0,
                                reflection_visibility: node.reflection_visibility,
                                char_ctx: None,
                            });
                        }
                    }
                    Object3DKind::Model(model_data) => {
                        let effector_chain = collect_node_effector_chain(
                            &eval_graph,
                            node_idx,
                            &effector_kinds,
                            &has_mesh_descendant,
                        );
                        let mat_eval = self.evaluate_material(obj.material.as_ref(), &node_env);
                        let slot_mats = self.evaluate_object_slot_materials(obj, &node_env);
                        let (cast_sh, recv_sh) = object_shadow_flags(obj);
                        let has_voronoi = effector_chain.iter().any(|&i| {
                            effector_kinds[i] == Some(SceneEffectorKind::VoronoiFracture)
                        });
                        if effector_chain.is_empty() {
                            if let Some(cached) = self.ensure_model_mesh(obj, model_data, &node_env)
                            {
                                push_prepared_mesh_3d(
                                    out, obj.id, &cached, world, &mat_eval, &slot_mats, cast_sh,
                                    recv_sh, false,
                                );
                            }
                        } else {
                            let mut base_mesh = apply_object_effectors(
                                build_model_mesh_cpu(model_data, &node_env),
                                obj,
                                &node_env,
                            );
                            if object_uses_normalized_uv(obj) {
                                apply_normalized_uv_layout(&mut base_mesh);
                            }
                            pending_effected.push(PendingEffectedMesh {
                                node_idx,
                                object_id: obj.id,
                                base_mesh,
                                world,
                                effector_chain,
                                mat_eval,
                                slot_mats,
                                cast_shadow: cast_sh,
                                receive_shadow: recv_sh,
                                is_voronoi: has_voronoi,
                                salt: 0,
                                reflection_visibility: node.reflection_visibility,
                                char_ctx: None,
                            });
                        }
                    }
                    Object3DKind::Particles(pdata) => {
                        if pdata.number == 0 {
                            break 'node;
                        }
                        let sim_time = if pdata.time.animated || pdata.time.expression.is_some() {
                            eval_f32(&pdata.time, &node_env)
                        } else {
                            let base = eval_f32(&pdata.time, &node_env);
                            if base.abs() > 1e-6 {
                                base
                            } else {
                                env.time as f32
                            }
                        };
                        let params = ParticleSystemParams {
                            count: pdata.number,
                            rate: pdata.rate as f32,
                            lifetime: pdata.lifetime as f32,
                            position_dist: match pdata.pdist {
                                1 => PositionDistribution::Sphere,
                                2 => PositionDistribution::Disk,
                                _ => PositionDistribution::Box,
                            },
                            origin: Vec3::new(
                                pdata.ipos[0] as f32,
                                pdata.ipos[1] as f32,
                                pdata.ipos[2] as f32,
                            ),
                            position_spread: Vec3::new(
                                pdata.pspread[0] as f32,
                                pdata.pspread[1] as f32,
                                pdata.pspread[2] as f32,
                            ),
                            radius: pdata.iradius as f32,
                            radius_spread: pdata.rspread as f32,
                            velocity_dist: match pdata.vdist {
                                1 => VelocityDistribution::Sphere,
                                2 => VelocityDistribution::Radial,
                                _ => VelocityDistribution::Box,
                            },
                            velocity: Vec3::new(
                                pdata.ivel[0] as f32,
                                pdata.ivel[1] as f32,
                                pdata.ivel[2] as f32,
                            ),
                            velocity_spread: Vec3::new(
                                pdata.vspread[0] as f32,
                                pdata.vspread[1] as f32,
                                pdata.vspread[2] as f32,
                            ),
                            radial_velocity: pdata.irvel as f32,
                            radial_velocity_spread: pdata.rvspread as f32,
                            gravity: Vec3::new(
                                pdata.accel[0] as f32,
                                pdata.accel[1] as f32,
                                pdata.accel[2] as f32,
                            ),
                            initial_angle_deg: pdata.iang as f32,
                            angle_spread_deg: pdata.aspread as f32,
                            angular_velocity_deg: pdata.angvel as f32,
                            angular_velocity_spread_deg: pdata.avspread as f32,
                            blending: match pdata.blending {
                                1 => ParticleBlending::Add,
                                2 => ParticleBlending::Subtractive,
                                3 => ParticleBlending::Multiply,
                                _ => ParticleBlending::Normal,
                            },
                            color_gradient: convert_gradient_stops(&pdata.color),
                            size_gradient: convert_size_gradient_stops(&pdata.size),
                        };

                        let world_scale = (world.x_axis.truncate().length()
                            + world.y_axis.truncate().length()
                            + world.z_axis.truncate().length())
                            / 3.0;
                        if world_scale <= 1e-6 {
                            break 'node;
                        }
                        // Use CM3 32-texel LUT evaluator for exact ClipMaker 3 / Particles+ parity.
                        let eval_list = evaluate_particles_cm3_lut(sim_time, &params, false);
                        let mut instances = Vec::with_capacity(eval_list.len());
                        for p in eval_list {
                            if !p.alive || p.size <= 0.0 {
                                continue;
                            }
                            let world_p = world.transform_point3(Vec3::from_array(p.position));
                            let a = p.color[3].clamp(0.0, 1.0);
                            instances.push(RenderParticleInstance {
                                position: world_p.to_array(),
                                size: (p.size * world_scale).max(1e-4),
                                rotation: p.angle,
                                color: [p.color[0] * a, p.color[1] * a, p.color[2] * a, a],
                                end_position: [0.0; 3],
                                params: [0.0; 4],
                            });
                        }
                        if !instances.is_empty() {
                            // P5 P0: Particle sprite textures are straight-alpha (not premultiplied).
                            // Fall back to Particles+ 54/54 procedural sprite preset when no image asset is bound.
                            let sprite_preset_name = pdata.sprite_preset.as_deref().or_else(|| {
                                obj.preserved
                                    .get("_zoidiumParticlesPlusSprite")
                                    .and_then(serde_json::Value::as_str)
                            });
                            let sprite = pdata
                                .texture
                                .as_deref()
                                .and_then(|id| {
                                    self.ensure_image_asset_texture(env.project, id, false)
                                })
                                .or_else(|| {
                                    sprite_preset_name.and_then(|name| {
                                        self.ensure_particle_sprite_preset_texture(name)
                                    })
                                });
                            out.particles.push(PreparedParticlesSpec {
                                instances,
                                sprite,
                                blend: match pdata.blending {
                                    1 => ParticleBlend::Additive,
                                    2 => ParticleBlend::Subtractive,
                                    3 => ParticleBlend::Multiply,
                                    _ => ParticleBlend::Normal,
                                },
                            });
                        }
                    }
                }
            }
            out.mesh_reflection_visibility
                .resize(out.meshes.len(), node.reflection_visibility);
            out.custom_mesh_reflection_visibility
                .resize(out.custom_material_meshes.len(), node.reflection_visibility);
            out.particle_reflection_visibility
                .resize(out.particles.len(), node.reflection_visibility);
        }

        // Precompute unified effector-space AABBs across all descendant meshes sharing an effector
        // node (matching Zoidium `scene-deform.js:evaluateTree`) before evaluating deformer chains.
        if !pending_effected.is_empty() {
            let mut bounds_acc: HashMap<Uuid, (Aabb3, HashSet<usize>, usize)> = HashMap::new();
            for item in &pending_effected {
                accumulate_effector_bounds(
                    &eval_graph,
                    item.node_idx,
                    &item.base_mesh,
                    item.world,
                    &item.effector_chain,
                    &effector_kinds,
                    &mut bounds_acc,
                );
            }
            let shared_effector_bounds: HashMap<Uuid, SharedEffectorBounds> = bounds_acc
                .into_iter()
                .map(|(id, (bounds, nodes, mesh_count))| {
                    (
                        id,
                        SharedEffectorBounds {
                            bounds,
                            distinct_nodes: nodes.len(),
                            mesh_count,
                        },
                    )
                })
                .collect();
            for item in pending_effected {
                self.emit_effected_mesh(
                    objects,
                    parent_world,
                    &eval_graph,
                    item.node_idx,
                    item.object_id,
                    item.base_mesh,
                    item.world,
                    &item.effector_chain,
                    &effector_kinds,
                    &shared_effector_bounds,
                    item.char_ctx,
                    &item.mat_eval,
                    &item.slot_mats,
                    item.cast_shadow,
                    item.receive_shadow,
                    item.is_voronoi,
                    env,
                    item.salt,
                    out,
                );
                out.mesh_reflection_visibility
                    .resize(out.meshes.len(), item.reflection_visibility);
                out.custom_mesh_reflection_visibility
                    .resize(out.custom_material_meshes.len(), item.reflection_visibility);
            }
        }
    }
}

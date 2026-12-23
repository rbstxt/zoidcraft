#![cfg(test)]

use super::*;

use zc_scene::{evaluate_field, prepare_field_for_bounds};

pub(crate) fn make_unit_eval_env<'a>(
    project: &'a Project,
    plugins: &'a PluginRegistry,
    controls: &'a RefCell<BTreeMap<String, ExprValue>>,
    parent_props: &'a BTreeMap<String, ExprValue>,
    expr_stack: &'a RefCell<HashSet<String>>,
    frame: f64,
    fps: f64,
) -> EvalEnv<'a> {
    EvalEnv {
        frame,
        abs_frame: frame,
        time: frame / fps.max(1.0),
        fps,
        sequence_resolution: project.sequence.resolution,
        project,
        sequence: &project.sequence,
        plugins,
        controls,
        parent_props,
        active_clip_id: None,
        active_layer_id: None,
        active_object_id: None,
        active_effect_id: None,
        active_property_id: None,
        expr_stack,
        cut: [0.0; 2],
    }
}

pub(crate) fn make_empty_group(name: &str) -> Object3D {
    Object3D::new(
        name,
        Object3DKind::Group {
            reflection_visibility: 0,
            custom_properties: Vec::new(),
            children: Vec::new(),
        },
    )
}

pub(crate) fn mean_world_x(mesh: &MeshData, world: Mat4) -> f32 {
    assert!(!mesh.vertices.is_empty());
    let sum: f64 = mesh
        .vertices
        .iter()
        .map(|v| f64::from(world.transform_point3(Vec3::from_array(v.position)).x))
        .sum();
    (sum / mesh.vertices.len() as f64) as f32
}

#[test]
pub(crate) fn shared_bounds_voronoi_fracture_aligns_multi_child_seams_and_explosion_center() {
    let proj = Project::new_cm3_default();
    let mut plugins = PluginRegistry::new();
    plugins.enable("repeater").expect("enable repeater");
    let controls = RefCell::new(BTreeMap::new());
    let parent_props = BTreeMap::new();
    let expr_stack = RefCell::new(HashSet::new());
    let env = make_unit_eval_env(
        &proj,
        &plugins,
        &controls,
        &parent_props,
        &expr_stack,
        0.0,
        30.0,
    );

    let mut left_box = Object3D::new_shape_3d(
        "LeftBox",
        Shape3DKind::Box {
            size: [10.0, 10.0, 10.0],
        },
    );
    left_box.position = PropertyTrack::vec3([-5.0, 0.0, 0.0]);

    let mut right_box = Object3D::new_shape_3d(
        "RightBox",
        Shape3DKind::Box {
            size: [10.0, 10.0, 10.0],
        },
    );
    right_box.position = PropertyTrack::vec3([5.0, 0.0, 0.0]);

    let group = Object3D::new(
        "PairGroup",
        Object3DKind::Group {
            reflection_visibility: 0,
            custom_properties: Vec::new(),
            children: vec![left_box.clone(), right_box.clone()],
        },
    );

    let mut voronoi = Object3D::new(
        "Voronoi",
        Object3DKind::Group {
            reflection_visibility: 0,
            custom_properties: Vec::new(),
            children: vec![group],
        },
    );
    voronoi.preserved.insert(
        "zoidiumPluginObjectType".to_owned(),
        serde_json::json!("zoidium:repeater/voronoi-fracture"),
    );
    voronoi
        .preserved
        .insert("property.cells".to_owned(), serde_json::json!(12));
    voronoi
        .preserved
        .insert("property.seed".to_owned(), serde_json::json!(7));
    voronoi
        .preserved
        .insert("property.distance".to_owned(), serde_json::json!(6.0));

    let objects = vec![voronoi.clone()];
    let eval_graph = evaluate_scene_graph_3d(&objects, Mat4::IDENTITY, &env);
    let effector_kinds: Vec<Option<SceneEffectorKind>> = eval_graph
        .nodes
        .iter()
        .map(|n| detect_scene_effector_kind(n.obj))
        .collect();
    let has_mesh_desc = vec![true; eval_graph.nodes.len()];

    let left_idx = eval_graph.by_uuid[&left_box.id];
    let right_idx = eval_graph.by_uuid[&right_box.id];
    let left_chain =
        collect_node_effector_chain(&eval_graph, left_idx, &effector_kinds, &has_mesh_desc);
    let right_chain =
        collect_node_effector_chain(&eval_graph, right_idx, &effector_kinds, &has_mesh_desc);
    assert_eq!(left_chain.len(), 1);
    assert_eq!(right_chain, left_chain);

    let base_box = Arc::new(build_box(10.0, 10.0, 10.0));
    let mut bounds_acc: HashMap<Uuid, (Aabb3, HashSet<usize>, usize)> = HashMap::new();
    accumulate_effector_bounds(
        &eval_graph,
        left_idx,
        &base_box,
        eval_graph.nodes[left_idx].world_mat,
        &left_chain,
        &effector_kinds,
        &mut bounds_acc,
    );
    accumulate_effector_bounds(
        &eval_graph,
        right_idx,
        &base_box,
        eval_graph.nodes[right_idx].world_mat,
        &right_chain,
        &effector_kinds,
        &mut bounds_acc,
    );
    let shared_bounds: HashMap<Uuid, SharedEffectorBounds> = bounds_acc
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

    let sb = shared_bounds[&voronoi.id];
    assert_eq!(sb.distinct_nodes, 2);
    assert_eq!(sb.mesh_count, 2);
    assert!((sb.bounds.min.x - (-10.0)).abs() < 1e-4);
    assert!((sb.bounds.max.x - 10.0).abs() < 1e-4);

    let mut vcache = HashMap::new();
    let mut tick = 0u64;
    let left_insts = apply_scene_effector_chain(
        &objects,
        Mat4::IDENTITY,
        &eval_graph,
        left_idx,
        Arc::clone(&base_box),
        eval_graph.nodes[left_idx].world_mat,
        &left_chain,
        &effector_kinds,
        &shared_bounds,
        None,
        &env,
        &mut vcache,
        &mut tick,
    );
    let right_insts = apply_scene_effector_chain(
        &objects,
        Mat4::IDENTITY,
        &eval_graph,
        right_idx,
        Arc::clone(&base_box),
        eval_graph.nodes[right_idx].world_mat,
        &right_chain,
        &effector_kinds,
        &shared_bounds,
        None,
        &env,
        &mut vcache,
        &mut tick,
    );

    let left_mean_x = mean_world_x(&left_insts[0].mesh, left_insts[0].world);
    let right_mean_x = mean_world_x(&right_insts[0].mesh, right_insts[0].world);
    assert!(
        left_mean_x < -6.0,
        "left sibling must explode outward in -X from shared center (mean_x={left_mean_x})"
    );
    assert!(
        right_mean_x > 6.0,
        "right sibling must explode outward in +X from shared center (mean_x={right_mean_x})"
    );
}

#[test]
pub(crate) fn shared_bounds_warp_keeps_touching_sibling_seam_continuous() {
    let proj = Project::new_cm3_default();
    let mut plugins = PluginRegistry::new();
    plugins.enable("repeater").expect("enable repeater");
    let controls = RefCell::new(BTreeMap::new());
    let parent_props = BTreeMap::new();
    let expr_stack = RefCell::new(HashSet::new());
    let env = make_unit_eval_env(
        &proj,
        &plugins,
        &controls,
        &parent_props,
        &expr_stack,
        0.0,
        30.0,
    );

    let mut left_box = Object3D::new_shape_3d(
        "Left",
        Shape3DKind::Box {
            size: [10.0, 4.0, 4.0],
        },
    );
    left_box.position = PropertyTrack::vec3([-5.0, 0.0, 0.0]);
    let mut right_box = Object3D::new_shape_3d(
        "Right",
        Shape3DKind::Box {
            size: [10.0, 4.0, 4.0],
        },
    );
    right_box.position = PropertyTrack::vec3([5.0, 0.0, 0.0]);

    let mut warp = Object3D::new(
        "Warp",
        Object3DKind::Group {
            reflection_visibility: 0,
            custom_properties: Vec::new(),
            children: vec![left_box.clone(), right_box.clone()],
        },
    );
    warp.preserved.insert(
        "zoidiumPluginObjectType".to_owned(),
        serde_json::json!("zoidium:repeater/warp"),
    );
    warp.preserved
        .insert("property.amount".to_owned(), serde_json::json!(1.2));
    warp.preserved
        .insert("property.subdivision".to_owned(), serde_json::json!(4));

    let objects = vec![warp.clone()];
    let eval_graph = evaluate_scene_graph_3d(&objects, Mat4::IDENTITY, &env);
    let effector_kinds: Vec<Option<SceneEffectorKind>> = eval_graph
        .nodes
        .iter()
        .map(|n| detect_scene_effector_kind(n.obj))
        .collect();
    let has_mesh_desc = vec![true; eval_graph.nodes.len()];
    let left_idx = eval_graph.by_uuid[&left_box.id];
    let right_idx = eval_graph.by_uuid[&right_box.id];
    let chain = collect_node_effector_chain(&eval_graph, left_idx, &effector_kinds, &has_mesh_desc);

    let base_mesh = Arc::new(build_box(10.0, 4.0, 4.0));
    let mut bounds_acc = HashMap::new();
    accumulate_effector_bounds(
        &eval_graph,
        left_idx,
        &base_mesh,
        eval_graph.nodes[left_idx].world_mat,
        &chain,
        &effector_kinds,
        &mut bounds_acc,
    );
    accumulate_effector_bounds(
        &eval_graph,
        right_idx,
        &base_mesh,
        eval_graph.nodes[right_idx].world_mat,
        &chain,
        &effector_kinds,
        &mut bounds_acc,
    );
    let shared_bounds: HashMap<Uuid, SharedEffectorBounds> = bounds_acc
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

    let mut vcache = HashMap::new();
    let mut tick = 0u64;
    let left_out = apply_scene_effector_chain(
        &objects,
        Mat4::IDENTITY,
        &eval_graph,
        left_idx,
        Arc::clone(&base_mesh),
        eval_graph.nodes[left_idx].world_mat,
        &chain,
        &effector_kinds,
        &shared_bounds,
        None,
        &env,
        &mut vcache,
        &mut tick,
    );
    let right_out = apply_scene_effector_chain(
        &objects,
        Mat4::IDENTITY,
        &eval_graph,
        right_idx,
        Arc::clone(&base_mesh),
        eval_graph.nodes[right_idx].world_mat,
        &chain,
        &effector_kinds,
        &shared_bounds,
        None,
        &env,
        &mut vcache,
        &mut tick,
    );

    // Vertices on the shared touching seam `x = 0` (the unified Warp pivot) must remain
    // at unbent Y = +-2.0 on BOTH siblings, proving unified bounds continuity.
    let seam_max_y = |inst: &DeformedInstance| -> f32 {
        inst.mesh
            .vertices
            .iter()
            .map(|v| inst.world.transform_point3(Vec3::from_array(v.position)))
            .filter(|p| p.x.abs() < 1e-2)
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    let ly = seam_max_y(&left_out[0]);
    let ry = seam_max_y(&right_out[0]);
    assert!(
        (ly - 2.0).abs() < 1e-3 && (ry - 2.0).abs() < 1e-3,
        "shared Warp pivot at x=0 must keep touching seam aligned (ly={ly}, ry={ry})"
    );
}

#[test]
pub(crate) fn per_character_voronoi_fracture_modes_and_selection_rules() {
    let proj = Project::new_cm3_default();
    let plugins = PluginRegistry::new();
    let controls = RefCell::new(BTreeMap::new());
    let parent_props = BTreeMap::new();
    let expr_stack = RefCell::new(HashSet::new());
    let env = make_unit_eval_env(
        &proj,
        &plugins,
        &controls,
        &parent_props,
        &expr_stack,
        0.0,
        30.0,
    );

    // Empty `characters` with `invertCharacters = true` keeps whole-text path (Zoidium parity).
    let mut whole_obj = make_empty_group("VoronoiWhole");
    whole_obj
        .preserved
        .insert("property.characters".to_owned(), serde_json::json!(""));
    whole_obj
        .preserved
        .insert("property.invertCharacters".to_owned(), serde_json::json!(1));
    assert!(parse_voronoi_character_config(&whole_obj, 0, &env).is_none());
    assert_eq!(
        parse_voronoi_character_mode(&whole_obj, &env),
        VoronoiCharacterMode::Volume
    );

    // Explicit `byCharacter` / `fractureMode = "character"` -> WholeCharacter.
    let mut by_char = make_empty_group("VoronoiByChar");
    by_char
        .preserved
        .insert("property.byCharacter".to_owned(), serde_json::json!(true));
    assert_eq!(
        parse_voronoi_character_mode(&by_char, &env),
        VoronoiCharacterMode::WholeCharacter
    );
    assert!(parse_voronoi_character_config(&by_char, 0, &env).is_some());

    // Explicit `perCharacter` / `splitCharacters` -> PerCharacterSubdivide.
    let mut per_char = make_empty_group("VoronoiPerChar");
    per_char
        .preserved
        .insert("property.perCharacter".to_owned(), serde_json::json!("on"));
    assert_eq!(
        parse_voronoi_character_mode(&per_char, &env),
        VoronoiCharacterMode::PerCharacterSubdivide
    );
    assert!(parse_voronoi_character_config(&per_char, 0, &env).is_some());

    // WholeCharacter execution keeps each glyph intact while exploding outward from shared center.
    let glyph = build_box(4.0, 6.0, 2.0);
    let shared_text_bounds = Aabb3 {
        min: Vec3::new(-12.0, -3.0, -1.0),
        max: Vec3::new(12.0, 3.0, 1.0),
    };
    let params = VoronoiFractureParams {
        cells: 12,
        seed: 5,
        distance: 5.0,
        spin_rad: 0.6,
        random_colors: true,
        ..VoronoiFractureParams::default()
    };
    let mut vcache = HashMap::new();
    let mut tick = 0u64;
    let df_left = compute_deformer_frame(
        Mat4::IDENTITY,
        Mat4::from_translation(Vec3::new(-10.0, 0.0, 0.0)),
    );
    let df_right = compute_deformer_frame(
        Mat4::IDENTITY,
        Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0)),
    );
    let out_left = apply_voronoi_to_instance(
        &glyph,
        &params,
        VoronoiCharacterMode::WholeCharacter,
        Some(CharacterFractureContext { char_index: 0 }),
        Some(shared_text_bounds),
        false,
        df_left.as_ref(),
        &mut vcache,
        &mut tick,
    );
    let out_right = apply_voronoi_to_instance(
        &glyph,
        &params,
        VoronoiCharacterMode::WholeCharacter,
        Some(CharacterFractureContext { char_index: 2 }),
        Some(shared_text_bounds),
        false,
        df_right.as_ref(),
        &mut vcache,
        &mut tick,
    );
    assert_eq!(out_left.vertices.len(), glyph.vertices.len());
    assert_eq!(out_right.vertices.len(), glyph.vertices.len());
    let left_world = Mat4::from_translation(Vec3::new(-10.0, 0.0, 0.0));
    let right_world = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0));
    assert!(mean_world_x(&out_left, left_world) < -14.0);
    assert!(mean_world_x(&out_right, right_world) > 14.0);
    assert_ne!(out_left.colors[0], out_right.colors[0]);

    // PerCharacterSubdivide fractures repeated glyphs with distinct character-aligned seeds.
    let sub_0 = apply_voronoi_to_instance(
        &glyph,
        &params,
        VoronoiCharacterMode::PerCharacterSubdivide,
        Some(CharacterFractureContext { char_index: 0 }),
        Some(shared_text_bounds),
        false,
        df_left.as_ref(),
        &mut vcache,
        &mut tick,
    );
    let sub_1 = apply_voronoi_to_instance(
        &glyph,
        &params,
        VoronoiCharacterMode::PerCharacterSubdivide,
        Some(CharacterFractureContext { char_index: 1 }),
        Some(shared_text_bounds),
        false,
        df_left.as_ref(),
        &mut vcache,
        &mut tick,
    );
    assert!(sub_0.vertices.len() > glyph.vertices.len());
    assert_ne!(sub_0.vertices[0].position, sub_1.vertices[0].position);
}

#[test]
pub(crate) fn field_falloff_invert_clamp_remap_and_noise_math() {
    let proj = Project::new_cm3_default();
    let plugins = PluginRegistry::new();
    let controls = RefCell::new(BTreeMap::new());
    let parent_props = BTreeMap::new();
    let expr_stack = RefCell::new(HashSet::new());
    let env_t2 = make_unit_eval_env(
        &proj,
        &plugins,
        &controls,
        &parent_props,
        &expr_stack,
        60.0,
        30.0,
    );

    // Verify field alias parsing: `random` -> Noise, `fieldOffset`, `fieldRemap`, `fieldInvert`,
    // `fieldNoiseSpeed`, and `seed` fallback (`scene-fields.js:310`).
    let mut obj = make_empty_group("FieldObj");
    obj.preserved
        .insert("property.field".to_owned(), serde_json::json!("random"));
    obj.preserved.insert(
        "property.fieldOffset".to_owned(),
        serde_json::json!([2.0, -3.0, 4.0]),
    );
    obj.preserved.insert(
        "property.fieldRotation".to_owned(),
        serde_json::json!([0.0, 45.0, 0.0]),
    );
    obj.preserved
        .insert("property.fieldFalloff".to_owned(), serde_json::json!(50.0));
    obj.preserved.insert(
        "property.fieldRemap".to_owned(),
        serde_json::json!("ease-in"),
    );
    obj.preserved
        .insert("property.fieldInvert".to_owned(), serde_json::json!("on"));
    obj.preserved.insert(
        "property.fieldNoiseScale".to_owned(),
        serde_json::json!(40.0),
    );
    obj.preserved.insert(
        "property.fieldNoiseSpeed".to_owned(),
        serde_json::json!(1.5),
    );
    obj.preserved
        .insert("property.seed".to_owned(), serde_json::json!(42));

    let parsed = parse_effector_field_from_obj(&obj, &env_t2).expect("parsed noise field");
    assert_eq!(parsed.field_type, EffectorFieldType::Noise);
    assert_eq!(parsed.position, Vec3::new(2.0, -3.0, 4.0));
    assert_eq!(parsed.rotation_deg, Vec3::new(0.0, 45.0, 0.0));
    assert!((parsed.falloff - 50.0).abs() < 1e-5);
    assert_eq!(parsed.curve, FieldFalloffCurve::EaseIn);
    assert!(parsed.invert);
    assert!((parsed.noise_scale - 40.0).abs() < 1e-5);
    assert!((parsed.evolution - 3.0).abs() < 1e-5);
    assert_eq!(parsed.seed, 42);

    // Verify Linear sweep, Box, Sphere falloff, invert, clamp [0, 1], and remap curves.
    let bounds = Aabb3 {
        min: Vec3::new(-10.0, -10.0, -10.0),
        max: Vec3::new(10.0, 10.0, 10.0),
    };
    let linear_field = EffectorField {
        field_type: EffectorFieldType::Linear,
        sweep: 50.0,
        falloff: 50.0,
        curve: FieldFalloffCurve::Linear,
        invert: false,
        ..EffectorField::default()
    };
    let prep_lin = prepare_field_for_bounds(&linear_field, bounds);
    let w_left = evaluate_field(Vec3::new(-10.0, 0.0, 0.0), &prep_lin);
    let w_mid = evaluate_field(Vec3::new(0.0, 0.0, 0.0), &prep_lin);
    let w_right = evaluate_field(Vec3::new(10.0, 0.0, 0.0), &prep_lin);
    assert!((w_left - 1.0).abs() < 1e-6);
    assert!((w_mid - 0.5).abs() < 1e-6);
    assert!(w_right.abs() < 1e-6);

    let linear_inv = EffectorField {
        invert: true,
        ..linear_field.clone()
    };
    let prep_inv = prepare_field_for_bounds(&linear_inv, bounds);
    assert!(evaluate_field(Vec3::new(-10.0, 0.0, 0.0), &prep_inv).abs() < 1e-6);
    assert!((evaluate_field(Vec3::new(10.0, 0.0, 0.0), &prep_inv) - 1.0).abs() < 1e-6);

    let ease_in_field = EffectorField {
        curve: FieldFalloffCurve::EaseIn,
        ..linear_field.clone()
    };
    let ease_out_field = EffectorField {
        curve: FieldFalloffCurve::EaseOut,
        ..linear_field
    };
    let prep_in = prepare_field_for_bounds(&ease_in_field, bounds);
    let prep_out = prepare_field_for_bounds(&ease_out_field, bounds);
    assert!((evaluate_field(Vec3::ZERO, &prep_in) - 0.25).abs() < 1e-6);
    assert!((evaluate_field(Vec3::ZERO, &prep_out) - 0.75).abs() < 1e-6);

    // Sphere field clamped strictly to [0, 1] across extreme coordinates.
    let sphere_field = EffectorField {
        field_type: EffectorFieldType::Sphere,
        falloff: 100.0,
        ..EffectorField::default()
    };
    let prep_sph = prepare_field_for_bounds(&sphere_field, bounds);
    assert!((evaluate_field(Vec3::ZERO, &prep_sph) - 1.0).abs() < 1e-6);
    assert!(evaluate_field(Vec3::new(100.0, 0.0, 0.0), &prep_sph).abs() < 1e-6);
    assert!((evaluate_field(Vec3::new(5.0, 0.0, 0.0), &prep_sph) - 0.5).abs() < 1e-6);
}

#[test]
pub(crate) fn echo_repeater_evaluates_historical_frames_anchored_to_current_repeater_pose() {
    let proj = Project::new_cm3_default();
    let mut plugins = PluginRegistry::new();
    plugins.enable("repeater").expect("enable repeater");
    let controls = RefCell::new(BTreeMap::new());
    let parent_props = BTreeMap::new();
    let expr_stack = RefCell::new(HashSet::new());
    let env = make_unit_eval_env(
        &proj,
        &plugins,
        &controls,
        &parent_props,
        &expr_stack,
        15.0,
        30.0,
    );

    let linear_vec3_track = |x0: f64, x1: f64, end_frame: f64| PropertyTrack {
        animated: true,
        expression: None,
        static_behavior: ProjectStaticBehavior::Constant,
        value: PropertyValue::Vec3([x0, 0.0, 0.0]),
        keyframes: vec![
            PropertyKeyframe::from_cm3_tween(
                0.0,
                PropertyValue::Vec3([x0, 0.0, 0.0]),
                1,
                [[-10.0, 0.0], [10.0, 0.0]],
                true,
            ),
            PropertyKeyframe::from_cm3_tween(
                end_frame,
                PropertyValue::Vec3([x1, 0.0, 0.0]),
                1,
                [[-10.0, 0.0], [10.0, 0.0]],
                true,
            ),
        ],
        channels: Vec::new(),
    };

    let mut child = Object3D::new_shape_3d(
        "MovingBox",
        Shape3DKind::Box {
            size: [4.0, 4.0, 4.0],
        },
    );
    // Child moves 1 unit/frame from x=0 at frame 0 to x=30 at frame 30.
    child.position = linear_vec3_track(0.0, 30.0, 30.0);

    let mut echo = Object3D::new(
        "Echo",
        Object3DKind::Group {
            reflection_visibility: 0,
            custom_properties: Vec::new(),
            children: vec![child.clone()],
        },
    );
    echo.preserved.insert(
        "zoidiumPluginObjectType".to_owned(),
        serde_json::json!("zoidium:repeater/echo-repeater"),
    );
    echo.preserved.insert(
        "repeaterProperties".to_owned(),
        serde_json::json!({ "count": 3, "delay": 5.0 }),
    );
    // Echo Repeater itself moves to x=100 at frame 15; copies must stay anchored in its current frame.
    echo.position = linear_vec3_track(0.0, 100.0, 15.0);

    let objects = vec![echo];
    let eval_graph = evaluate_scene_graph_3d(&objects, Mat4::IDENTITY, &env);
    let effector_kinds: Vec<Option<SceneEffectorKind>> = eval_graph
        .nodes
        .iter()
        .map(|n| detect_scene_effector_kind(n.obj))
        .collect();
    let has_mesh_desc = vec![true; eval_graph.nodes.len()];
    let child_idx = eval_graph.by_uuid[&child.id];
    let chain =
        collect_node_effector_chain(&eval_graph, child_idx, &effector_kinds, &has_mesh_desc);

    let mut vcache = HashMap::new();
    let mut tick = 0u64;
    let insts = apply_scene_effector_chain(
        &objects,
        Mat4::IDENTITY,
        &eval_graph,
        child_idx,
        Arc::new(build_box(4.0, 4.0, 4.0)),
        eval_graph.nodes[child_idx].world_mat,
        &chain,
        &effector_kinds,
        &HashMap::new(),
        None,
        &env,
        &mut vcache,
        &mut tick,
    );
    assert_eq!(insts.len(), 3);
    let xs: Vec<f32> = insts.iter().map(|i| i.world.w_axis.x).collect();
    assert!(
        (xs[0] - 115.0).abs() < 1e-3
            && (xs[1] - 110.0).abs() < 1e-3
            && (xs[2] - 105.0).abs() < 1e-3,
        "Echo Repeater must evaluate child at frames [15, 10, 5] anchored to current repeater x=100, got {xs:?}"
    );
}

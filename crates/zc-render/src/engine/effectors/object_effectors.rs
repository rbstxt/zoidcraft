use super::*;

pub(crate) fn parse_inline_field(item: &serde_json::Value) -> Option<EffectorField> {
    let field_val = item.get("field").or_else(|| item.get("fieldType"));
    let field_type = match field_val {
        Some(serde_json::Value::Number(n)) => {
            EffectorFieldType::from_u32(n.as_u64().unwrap_or(0) as u32)
        }
        Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "linear" | "1" => EffectorFieldType::Linear,
            "box" | "2" => EffectorFieldType::Box,
            "sphere" | "3" => EffectorFieldType::Sphere,
            "cylinder" | "4" => EffectorFieldType::Cylinder,
            "noise" | "random" | "5" => EffectorFieldType::Noise,
            _ => EffectorFieldType::Infinite,
        },
        _ => EffectorFieldType::Infinite,
    };
    let invert = parse_preserved_bool_flag(item.get("fieldInvert"), false);
    if field_type == EffectorFieldType::Infinite && !invert {
        return None;
    }
    let curve = match item
        .get("fieldCurve")
        .or_else(|| item.get("fieldFalloffCurve"))
        .or_else(|| item.get("fieldRemap"))
    {
        Some(serde_json::Value::String(s)) => {
            match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
                "smooth" | "smoothstep" | "1" => FieldFalloffCurve::Smooth,
                "easein" | "ease-in" | "in" | "2" => FieldFalloffCurve::EaseIn,
                "easeout" | "ease-out" | "out" | "3" => FieldFalloffCurve::EaseOut,
                _ => FieldFalloffCurve::Linear,
            }
        }
        Some(serde_json::Value::Number(n)) => {
            FieldFalloffCurve::from_u32(n.as_u64().unwrap_or(0) as u32)
        }
        _ => FieldFalloffCurve::Linear,
    };
    Some(EffectorField {
        field_type,
        position: json_vec3(
            item.get("fieldPosition")
                .or_else(|| item.get("fieldOffset")),
            Vec3::ZERO,
        ),
        rotation_deg: json_vec3(item.get("fieldRotation"), Vec3::ZERO),
        scale: json_vec3(item.get("fieldScale"), Vec3::splat(100.0)),
        falloff: item
            .get("fieldFalloff")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(100.0) as f32,
        curve,
        invert,
        sweep: item
            .get("fieldSweep")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(100.0) as f32,
        noise_scale: item
            .get("fieldNoiseScale")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(100.0) as f32,
        evolution: item
            .get("fieldNoiseEvolution")
            .or_else(|| item.get("fieldEvolution"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0) as f32,
        seed: item
            .get("fieldSeed")
            .or_else(|| item.get("seed"))
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(1) as i32,
        legacy: parse_preserved_bool_flag(
            item.get("fieldLegacy").or_else(|| item.get("legacyField")),
            false,
        ),
    })
}

pub(crate) fn apply_object_effectors(
    mut mesh: MeshData,
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> MeshData {
    if !(env.plugins.is_enabled("repeater") || env.plugins.is_enabled("effector-plus")) {
        return mesh;
    }
    let Some(list) = obj
        .preserved
        .get("effectors")
        .and_then(serde_json::Value::as_array)
    else {
        return mesh;
    };

    for item in list {
        let kind = item
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let axis = match item
            .get("axis")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("y")
            .to_ascii_lowercase()
            .as_str()
        {
            "x" => DeformAxis::X,
            "z" => DeformAxis::Z,
            _ => DeformAxis::Y,
        };
        let field = parse_inline_field(item);
        match kind.trim().to_ascii_lowercase().as_str() {
            "repeater" | "linear_repeater" | "linear-repeater" | "random_repeater"
            | "random-repeater" => {
                let mode = match kind.trim().to_ascii_lowercase().as_str() {
                    "linear_repeater" | "linear-repeater" => RepeaterMode::Linear,
                    "random_repeater" | "random-repeater" => RepeaterMode::Random,
                    _ => match item
                        .get("mode")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("step")
                        .to_ascii_lowercase()
                        .as_str()
                    {
                        "linear" => RepeaterMode::Linear,
                        "random" => RepeaterMode::Random,
                        _ => RepeaterMode::Step,
                    },
                };
                let count = item
                    .get("count")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(1) as u32;
                let offset = json_vec3(
                    item.get("positionStep").or_else(|| item.get("offset")),
                    Vec3::ZERO,
                );
                let rotation = json_vec3(
                    item.get("rotationStep").or_else(|| item.get("rotation")),
                    Vec3::ZERO,
                );
                let scale = json_vec3(
                    item.get("scaleStep").or_else(|| item.get("scale")),
                    Vec3::ONE,
                );
                let params = RepeaterParams {
                    mode,
                    count: count.clamp(1, MAX_REPEATS),
                    euler_order: map_euler_order(obj.euler_order),
                    position_step: offset,
                    rotation_step_rad: rotation,
                    scale_step: scale,
                    position_end: json_vec3(
                        item.get("positionEnd").or_else(|| item.get("offset")),
                        Vec3::new(40.0, 0.0, 0.0),
                    ),
                    rotation_end_rad: json_vec3(
                        item.get("rotationEnd").or_else(|| item.get("rotation")),
                        Vec3::ZERO,
                    ),
                    scale_end: json_vec3(
                        item.get("scaleEnd").or_else(|| item.get("scale")),
                        Vec3::ONE,
                    ),
                    position_min: json_vec3(item.get("positionMin"), Vec3::splat(-10.0)),
                    position_max: json_vec3(item.get("positionMax"), Vec3::splat(10.0)),
                    rotation_min_rad: json_vec3(item.get("rotationMin"), Vec3::ZERO),
                    rotation_max_rad: json_vec3(item.get("rotationMax"), Vec3::ZERO),
                    scale_min: json_vec3(item.get("scaleMin"), Vec3::ONE),
                    scale_max: json_vec3(item.get("scaleMax"), Vec3::ONE),
                    seed: item
                        .get("seed")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(1) as i32,
                    delay_frames: 5.0,
                };
                mesh = apply_repeater_with_params(&mesh, &params);
            }
            "twist" => {
                let params = TwistParams {
                    angle: item
                        .get("angle")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    axis,
                    offset: item
                        .get("offset")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    subdivision: item
                        .get("subdivision")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(1) as u32,
                    field,
                };
                let bounds = mesh.bounds;
                mesh = apply_twist_with_params(&mesh, &params, Some(bounds), None);
            }
            "warp" => {
                let warp_axis = match item.get("axis") {
                    Some(serde_json::Value::Number(n)) => {
                        WarpAxis::from_u32(n.as_u64().unwrap_or(0) as u32)
                    }
                    _ => match axis {
                        DeformAxis::Z => WarpAxis::IntoZ,
                        DeformAxis::X | DeformAxis::Y => WarpAxis::IntoY,
                    },
                };
                let params = WarpParams {
                    strength: item
                        .get("strength")
                        .or_else(|| item.get("bend"))
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    axis: warp_axis,
                    offset: item
                        .get("offset")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    subdivision: item
                        .get("subdivision")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(1) as u32,
                    field,
                };
                mesh = apply_warp_with_params(&mesh, &params, None, None);
            }
            "shear" => {
                let direction = match item
                    .get("direction")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("x")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "y" | "1" => DeformAxis::Y,
                    "z" | "2" => DeformAxis::Z,
                    _ => DeformAxis::X,
                };
                let params = ShearParams {
                    amount: item
                        .get("amount")
                        .or_else(|| item.get("strength"))
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    axis,
                    direction,
                    pivot: json_vec3(item.get("pivot"), Vec3::ZERO),
                    subdivision: item
                        .get("subdivision")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(1) as u32,
                    field,
                };
                mesh = apply_shear_with_params(&mesh, &params, None, None);
            }
            "plain" => {
                let params = PlainParams {
                    position_offset: json_vec3(
                        item.get("positionOffset").or_else(|| item.get("offset")),
                        Vec3::ZERO,
                    ),
                    rotation_offset_deg: json_vec3(
                        item.get("rotationOffset").or_else(|| item.get("rotation")),
                        Vec3::ZERO,
                    ),
                    scale_offset: json_vec3(
                        item.get("scaleOffset").or_else(|| item.get("scale")),
                        Vec3::ZERO,
                    ),
                    uniform_scale: item
                        .get("uniformScale")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    field,
                };
                mesh = apply_plain(&mesh, &params, None, None);
            }
            "voronoi_fracture" | "voronoi-fracture" | "fracture" => {
                let params = VoronoiFractureParams {
                    cells: item
                        .get("cell_count")
                        .or_else(|| item.get("cells"))
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(8) as u32,
                    seed: item
                        .get("seed")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(1) as i32,
                    closed: parse_preserved_bool_flag(item.get("closed"), true),
                    distance: item
                        .get("distance")
                        .or_else(|| item.get("explode"))
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    scatter: item
                        .get("scatter")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    offset: item
                        .get("offset")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    spin_rad: item
                        .get("spin")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    direction: json_vec3(item.get("direction"), Vec3::ZERO),
                    rotation_deg: json_vec3(item.get("rotationDeg"), Vec3::ZERO),
                    fragment_scale: item
                        .get("fragmentScale")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(100.0) as f32,
                    gravity: item
                        .get("gravity")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    random_colors: parse_preserved_bool_flag(item.get("colors"), false),
                    randomness: item
                        .get("randomness")
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0) as f32,
                    field,
                    ..VoronoiFractureParams::default()
                };
                mesh = apply_voronoi_fracture_with_params(&mesh, &params, None, None);
            }
            _ => {}
        }
    }
    mesh
}

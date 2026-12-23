use super::*;

pub(super) fn parse_twist_params(obj: &Object3D, env: &EvalEnv<'_>) -> TwistParams {
    // Support explicit radian property (`angleRad`/`angle_rad`); otherwise ZoidCraft UI stores
    // Twist `angle` in degrees (default 0.0).
    let strength = eval_obj_f32(obj, &["strength", "twistStrength"], 1.0, env);
    let angle = if lookup_obj_prop_value(obj, &["angleRad", "angle_rad"]).is_some() {
        eval_obj_f32(obj, &["angleRad", "angle_rad"], 0.0, env) * strength
    } else {
        let angle_deg = eval_obj_f32(obj, &["angle", "twistAngle"], 0.0, env);
        (angle_deg * strength).to_radians()
    };
    TwistParams {
        angle,
        axis: parse_deform_axis_from_obj(obj, &["axis", "twistAxis"], DeformAxis::Y, env),
        offset: eval_obj_f32(obj, &["offset", "twistOffset"], 0.0, env),
        subdivision: parse_subdivision_from_obj(obj, env),
        field: parse_effector_field_from_obj(obj, env),
    }
}

pub(super) fn parse_warp_params(obj: &Object3D, env: &EvalEnv<'_>) -> WarpParams {
    let strength = eval_obj_f32(
        obj,
        &["amount", "strength", "bend", "angle", "warpStrength"],
        0.0,
        env,
    );
    let is_legacy = obj
        .preserved
        .get("zoidiumSubdivisionMode")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("legacy"));
    let mut subdivision = parse_subdivision_from_obj(obj, env);
    if !is_legacy && strength.abs() > 1e-4 && subdivision <= 1 {
        subdivision = 16;
    }
    WarpParams {
        strength,
        axis: parse_warp_axis_from_obj(obj, &["axis", "warpAxis"], env),
        offset: eval_obj_f32(obj, &["offset", "warpOffset"], 0.0, env),
        subdivision,
        field: parse_effector_field_from_obj(obj, env),
    }
}

pub(super) fn parse_shear_params(obj: &Object3D, env: &EvalEnv<'_>) -> ShearParams {
    ShearParams {
        amount: eval_obj_f32(obj, &["amount", "strength", "shearAmount"], 0.0, env),
        axis: parse_deform_axis_from_obj(obj, &["axis", "shearAxis"], DeformAxis::Y, env),
        direction: parse_deform_axis_from_obj(
            obj,
            &["direction", "shearDirection"],
            DeformAxis::X,
            env,
        ),
        pivot: eval_obj_vec3(obj, &["pivot", "shearPivot"], Vec3::ZERO, env),
        subdivision: parse_subdivision_from_obj(obj, env),
        field: parse_effector_field_from_obj(obj, env),
    }
}

pub(super) fn parse_plain_params(obj: &Object3D, env: &EvalEnv<'_>) -> PlainParams {
    PlainParams {
        position_offset: eval_obj_vec3(
            obj,
            &[
                "positionOffset",
                "offsetPosition",
                "position_offset",
                "offset",
                "plainPosition",
            ],
            Vec3::ZERO,
            env,
        ),
        rotation_offset_deg: eval_obj_vec3(
            obj,
            &[
                "rotationOffset",
                "offsetRotation",
                "rotation_offset",
                "rotationOffsetDeg",
                "plainRotation",
            ],
            Vec3::ZERO,
            env,
        ),
        scale_offset: eval_obj_vec3(
            obj,
            &["scaleOffset", "offsetScale", "scale_offset", "plainScale"],
            Vec3::ZERO,
            env,
        ),
        uniform_scale: eval_obj_f32(obj, &["uniformScale", "uniform_scale"], 0.0, env),
        field: parse_effector_field_from_obj(obj, env),
    }
}

pub(super) fn parse_delay_params(obj: &Object3D, env: &EvalEnv<'_>) -> DelayParams {
    let mode = if let Some(s) = eval_obj_str(obj, &["mode", "delayMode"], env) {
        match s.trim().to_ascii_lowercase().as_str() {
            "average" | "1" => DelayMode::Average,
            "spring" | "2" => DelayMode::Spring,
            _ => DelayMode::Blend,
        }
    } else {
        DelayMode::from_u32(eval_obj_u32(obj, &["mode", "delayMode"], 0, env))
    };
    let raw_strength = eval_obj_f32(obj, &["strength", "delayStrength"], 75.0, env);
    let strength = if raw_strength > 1.0 {
        (raw_strength / 100.0).clamp(0.0, 1.0)
    } else {
        raw_strength.clamp(0.0, 1.0)
    };
    DelayParams {
        mode,
        strength,
        window: eval_obj_u32(obj, &["window", "delayWindow", "frames"], 12, env).clamp(1, 120),
        spring_damping: eval_obj_f32(
            obj,
            &["springDamping", "spring_damping", "damping"],
            SPRING_DAMPING,
            env,
        ),
        spring_cycles: eval_obj_f32(
            obj,
            &["springCycles", "spring_cycles", "cycles"],
            SPRING_CYCLES,
            env,
        ),
    }
}

pub(super) fn parse_voronoi_params(obj: &Object3D, env: &EvalEnv<'_>) -> VoronoiFractureParams {
    let distribution =
        if let Some(s) = eval_obj_str(obj, &["distribution", "siteDistribution"], env) {
            match s.trim().to_ascii_lowercase().as_str() {
                "surface" | "1" => FractureDistribution::Surface,
                "center" | "2" => FractureDistribution::Center,
                "edges" | "3" => FractureDistribution::Edges,
                _ => FractureDistribution::Uniform,
            }
        } else {
            FractureDistribution::from_u32(eval_obj_u32(
                obj,
                &["distribution", "siteDistribution"],
                0,
                env,
            ))
        };
    VoronoiFractureParams {
        cells: eval_obj_u32(
            obj,
            &["cells", "cellCount", "cell_count", "pieces"],
            24,
            env,
        )
        .clamp(1, 1000),
        seed: eval_obj_i32(obj, &["seed"], 1, env),
        closed: eval_obj_bool(obj, &["closed", "cap", "caps"], true, env),
        distribution,
        cell_scale: eval_obj_vec3(obj, &["cellScale", "cell_scale"], Vec3::splat(100.0), env),
        distance: eval_obj_f32(obj, &["distance", "explode", "explosion"], 0.0, env),
        scatter: eval_obj_f32(obj, &["scatter"], 0.0, env),
        offset: eval_obj_f32(obj, &["offset", "shrink"], 0.0, env),
        spin_rad: if lookup_obj_prop_value(obj, &["spin", "spinRad", "spin_rad"]).is_some() {
            eval_obj_f32(obj, &["spin", "spinRad", "spin_rad"], 0.0, env)
        } else {
            eval_obj_f32(obj, &["spinDeg", "spin_deg"], 0.0, env).to_radians()
        },
        direction: eval_obj_vec3(
            obj,
            &["fragmentDirection", "direction", "fragment_direction"],
            Vec3::ZERO,
            env,
        ),
        rotation_deg: eval_obj_vec3(
            obj,
            &["fragmentRotation", "rotationDeg", "rotation_deg"],
            Vec3::ZERO,
            env,
        ),
        fragment_scale: eval_obj_f32(obj, &["fragmentScale", "fragment_scale"], 100.0, env),
        gravity: eval_obj_f32(obj, &["gravity"], 0.0, env),
        randomness: eval_obj_f32(obj, &["randomness"], 0.0, env),
        random_colors: eval_obj_u32(obj, &["colors", "randomColors"], 1, env) != 0,
        field: parse_effector_field_from_obj(obj, env),
    }
}

pub(super) fn parse_repeater_params(
    obj: &Object3D,
    default_mode: RepeaterMode,
    env: &EvalEnv<'_>,
) -> RepeaterParams {
    let mode = if let Some(s) = eval_obj_str(obj, &["mode", "repeaterMode"], env) {
        match s.trim().to_ascii_lowercase().as_str() {
            "linear" | "1" => RepeaterMode::Linear,
            "random" | "2" => RepeaterMode::Random,
            "echo" | "3" => RepeaterMode::Echo,
            "step" | "0" => RepeaterMode::Step,
            _ => default_mode,
        }
    } else {
        default_mode
    };
    RepeaterParams {
        mode,
        count: eval_obj_u32(obj, &["count", "copies", "repeats"], 5, env).clamp(1, MAX_REPEATS),
        euler_order: map_euler_order(obj.euler_order),
        position_step: eval_obj_vec3(
            obj,
            &["positionStep", "position_step", "offset", "positionOffset"],
            Vec3::new(10.0, 0.0, 0.0),
            env,
        ),
        rotation_step_rad: eval_obj_vec3(
            obj,
            &["rotationStep", "rotation_step", "rotationOffset"],
            Vec3::ZERO,
            env,
        ),
        scale_step: eval_obj_vec3(
            obj,
            &["scaleStep", "scale_step", "scaleOffset"],
            Vec3::ONE,
            env,
        ),
        position_end: eval_obj_vec3(
            obj,
            &["positionEnd", "position_end", "endPosition", "offset"],
            Vec3::new(40.0, 0.0, 0.0),
            env,
        ),
        rotation_end_rad: eval_obj_vec3(
            obj,
            &["rotationEnd", "rotation_end", "endRotation"],
            Vec3::new(0.0, 0.0, std::f32::consts::FRAC_PI_2),
            env,
        ),
        scale_end: eval_obj_vec3(obj, &["scaleEnd", "scale_end", "endScale"], Vec3::ONE, env),
        position_min: eval_obj_vec3(
            obj,
            &["positionMin", "position_min"],
            Vec3::splat(-10.0),
            env,
        ),
        position_max: eval_obj_vec3(
            obj,
            &["positionMax", "position_max"],
            Vec3::splat(10.0),
            env,
        ),
        rotation_min_rad: eval_obj_vec3(obj, &["rotationMin", "rotation_min"], Vec3::ZERO, env),
        rotation_max_rad: eval_obj_vec3(obj, &["rotationMax", "rotation_max"], Vec3::ZERO, env),
        scale_min: eval_obj_vec3(obj, &["scaleMin", "scale_min"], Vec3::ONE, env),
        scale_max: eval_obj_vec3(obj, &["scaleMax", "scale_max"], Vec3::ONE, env),
        seed: eval_obj_i32(obj, &["seed"], 1, env),
        delay_frames: eval_obj_f64(
            obj,
            &[
                "delay",
                "delayFrames",
                "delay_frames",
                "frameDelay",
                "echoDelay",
            ],
            5.0,
            env,
        ),
    }
}

pub(super) fn parse_geom_euler_order(raw: &str) -> GeomEulerOrder {
    match raw.trim().to_ascii_uppercase().as_str() {
        "XZY" | "1" => GeomEulerOrder::XZY,
        "YXZ" | "2" => GeomEulerOrder::YXZ,
        "YZX" | "3" => GeomEulerOrder::YZX,
        "ZXY" | "4" => GeomEulerOrder::ZXY,
        "ZYX" | "5" => GeomEulerOrder::ZYX,
        _ => GeomEulerOrder::XYZ,
    }
}

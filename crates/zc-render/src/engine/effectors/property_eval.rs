use super::*;

pub(super) fn json_to_property_track(
    val: &serde_json::Value,
    default: PropertyValue,
) -> PropertyTrack {
    match val {
        serde_json::Value::Number(n) => PropertyTrack::number(
            n.as_f64()
                .unwrap_or_else(|| default.as_f64().unwrap_or(0.0)),
        ),
        serde_json::Value::Bool(b) => PropertyTrack::constant(PropertyValue::Bool(*b)),
        serde_json::Value::String(s) => PropertyTrack::text(s.clone()),
        serde_json::Value::Array(arr) => {
            if arr.len() >= 3 {
                PropertyTrack::vec3([
                    arr[0].as_f64().unwrap_or(0.0),
                    arr[1].as_f64().unwrap_or(0.0),
                    arr[2].as_f64().unwrap_or(0.0),
                ])
            } else if arr.len() == 2 {
                PropertyTrack::vec2([
                    arr[0].as_f64().unwrap_or(0.0),
                    arr[1].as_f64().unwrap_or(0.0),
                ])
            } else if let Some(v) = arr.first().and_then(serde_json::Value::as_f64) {
                PropertyTrack::number(v)
            } else {
                PropertyTrack::constant(default)
            }
        }
        serde_json::Value::Object(map) => {
            if let Ok(track) = serde_json::from_value::<PropertyTrack>(val.clone()) {
                return track;
            }
            if let (Some(x), Some(y), Some(z)) = (
                map.get("x").and_then(serde_json::Value::as_f64),
                map.get("y").and_then(serde_json::Value::as_f64),
                map.get("z").and_then(serde_json::Value::as_f64),
            ) {
                return PropertyTrack::vec3([x, y, z]);
            }
            // CM3 Vector3 serialized as `{ "objects": [x_track, y_track, z_track] }` (preserving per-axis keyframes!).
            if let Some(objs_val) = map.get("objects") {
                let items: Vec<&serde_json::Value> = match objs_val {
                    serde_json::Value::Array(arr) => arr.iter().collect(),
                    serde_json::Value::Object(om) => {
                        let mut indexed: Vec<(usize, &serde_json::Value)> = om
                            .iter()
                            .filter_map(|(k, v)| k.parse::<usize>().ok().map(|i| (i, v)))
                            .collect();
                        indexed.sort_by_key(|(i, _)| *i);
                        indexed.into_iter().map(|(_, v)| v).collect()
                    }
                    _ => Vec::new(),
                };
                if items.len() >= 3 {
                    let tx = json_to_property_track(items[0], PropertyValue::Number(0.0));
                    let ty = json_to_property_track(items[1], PropertyValue::Number(0.0));
                    let tz = json_to_property_track(items[2], PropertyValue::Number(0.0));
                    let base_v = [
                        tx.value.as_f64().unwrap_or(0.0),
                        ty.value.as_f64().unwrap_or(0.0),
                        tz.value.as_f64().unwrap_or(0.0),
                    ];
                    let any_anim = tx.animated
                        || ty.animated
                        || tz.animated
                        || !tx.keyframes.is_empty()
                        || !ty.keyframes.is_empty()
                        || !tz.keyframes.is_empty();
                    if !any_anim {
                        return PropertyTrack::vec3(base_v);
                    }
                    let mut times: Vec<f64> = Vec::new();
                    for tr in [&tx, &ty, &tz] {
                        for kf in &tr.keyframes {
                            if kf.frame.is_finite()
                                && !times.iter().any(|&t| (t - kf.frame).abs() < 1e-6)
                            {
                                times.push(kf.frame);
                            }
                        }
                    }
                    times.sort_by(f64::total_cmp);
                    let mut keyframes = Vec::with_capacity(times.len());
                    for frame in times {
                        let vx = eval_track_keyframes_only(&tx, frame)
                            .as_f64()
                            .unwrap_or(base_v[0]);
                        let vy = eval_track_keyframes_only(&ty, frame)
                            .as_f64()
                            .unwrap_or(base_v[1]);
                        let vz = eval_track_keyframes_only(&tz, frame)
                            .as_f64()
                            .unwrap_or(base_v[2]);
                        keyframes.push(PropertyKeyframe::from_cm3_tween(
                            frame,
                            PropertyValue::Vec3([vx, vy, vz]),
                            1,
                            [[-10.0, 0.0], [10.0, 0.0]],
                            true,
                        ));
                    }
                    return PropertyTrack {
                        value: PropertyValue::Vec3(base_v),
                        animated: true,
                        keyframes,
                        channels: Vec::new(),
                        expression: None,
                        static_behavior: ProjectStaticBehavior::default(),
                    };
                }
            }
            let explicit_base = map
                .get("value")
                .or_else(|| map.get("v"))
                .map(|v| json_to_property_value(v, &default));
            let animated = map
                .get("animated")
                .or_else(|| map.get("a"))
                .is_some_and(|v| parse_preserved_bool_flag(Some(v), false));
            let expression = map
                .get("expression")
                .or_else(|| map.get("e"))
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(ToOwned::to_owned);
            let mut keyframes = Vec::new();
            if let Some(kf_arr) = map
                .get("keyframes")
                .or_else(|| map.get("k"))
                .and_then(serde_json::Value::as_array)
            {
                for kf in kf_arr {
                    if let Some(kobj) = kf.as_object()
                        && let Some(frame) = kobj
                            .get("frame")
                            .or_else(|| kobj.get("t"))
                            .or_else(|| kobj.get("f"))
                            .and_then(serde_json::Value::as_f64)
                    {
                        let kv = kobj.get("value").or_else(|| kobj.get("v")).map_or_else(
                            || explicit_base.clone().unwrap_or_else(|| default.clone()),
                            |v| json_to_property_value(v, &default),
                        );
                        let tween = kobj
                            .get("tween")
                            .or_else(|| kobj.get("e"))
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(1) as u32;
                        let mut cp = [[-10.0, 0.0], [10.0, 0.0]];
                        if let Some(cparr) = kobj
                            .get("controlPoints")
                            .or_else(|| kobj.get("cp"))
                            .or_else(|| kobj.get("handles"))
                            .and_then(serde_json::Value::as_array)
                            && cparr.len() >= 2
                        {
                            for i in 0..2 {
                                if let Some(pair) = cparr[i].as_array()
                                    && pair.len() >= 2
                                {
                                    cp[i][0] = pair[0].as_f64().unwrap_or(cp[i][0]);
                                    cp[i][1] = pair[1].as_f64().unwrap_or(cp[i][1]);
                                }
                            }
                        }
                        keyframes
                            .push(PropertyKeyframe::from_cm3_tween(frame, kv, tween, cp, true));
                    }
                }
            }
            let mut channels = Vec::new();
            if let Some(ch_arr) = map
                .get("channels")
                .or_else(|| map.get("objects"))
                .or_else(|| map.get("p"))
                .and_then(serde_json::Value::as_array)
            {
                for ch in ch_arr {
                    channels.push(json_to_property_track(ch, PropertyValue::Number(0.0)));
                }
            }
            let base_val = if let Some(v) = explicit_base {
                v
            } else if !channels.is_empty() {
                let vals: Vec<f64> = channels
                    .iter()
                    .map(|c| c.value.as_f64().unwrap_or(0.0))
                    .collect();
                match vals.as_slice() {
                    [x, y, z, w, ..] => PropertyValue::Vec4([*x, *y, *z, *w]),
                    [x, y, z] => PropertyValue::Vec3([*x, *y, *z]),
                    [x, y] => PropertyValue::Vec2([*x, *y]),
                    [x] => PropertyValue::Number(*x),
                    _ => default,
                }
            } else if let Some(first_kf) = keyframes
                .iter()
                .find(|k| k.frame.abs() < 1e-6)
                .or_else(|| keyframes.first())
            {
                first_kf.value.clone()
            } else {
                default
            };
            let any_channel_animated = channels
                .iter()
                .any(|c| c.animated || c.expression.is_some() || !c.keyframes.is_empty());
            PropertyTrack {
                animated: animated
                    || expression.is_some()
                    || !keyframes.is_empty()
                    || any_channel_animated,
                expression,
                static_behavior: ProjectStaticBehavior::Constant,
                value: base_val,
                keyframes,
                channels,
            }
        }
        serde_json::Value::Null => PropertyTrack::constant(default),
    }
}

pub(super) fn json_to_property_value(
    val: &serde_json::Value,
    default: &PropertyValue,
) -> PropertyValue {
    match val {
        serde_json::Value::Number(n) => PropertyValue::Number(n.as_f64().unwrap_or(0.0)),
        serde_json::Value::Bool(b) => PropertyValue::Bool(*b),
        serde_json::Value::String(s) => PropertyValue::Text(s.clone()),
        serde_json::Value::Array(arr) if arr.len() >= 3 => PropertyValue::Vec3([
            arr[0].as_f64().unwrap_or(0.0),
            arr[1].as_f64().unwrap_or(0.0),
            arr[2].as_f64().unwrap_or(0.0),
        ]),
        serde_json::Value::Array(arr) if arr.len() == 2 => PropertyValue::Vec2([
            arr[0].as_f64().unwrap_or(0.0),
            arr[1].as_f64().unwrap_or(0.0),
        ]),
        _ => default.clone(),
    }
}

pub(super) fn lookup_obj_prop_value(obj: &Object3D, keys: &[&str]) -> Option<PropertyTrack> {
    if let Object3DKind::Group {
        custom_properties, ..
    } = &obj.kind
    {
        for &key in keys {
            if let Some(cp) = custom_properties
                .iter()
                .find(|cp| cp.name.eq_ignore_ascii_case(key))
            {
                return Some(cp.track.clone());
            }
        }
    }
    for &key in keys {
        let prop_key = format!("property.{key}");
        if let Some(v) = obj.preserved.get(&prop_key) {
            return Some(json_to_property_track(v, PropertyValue::Number(0.0)));
        }
        for container in [
            "characterProperties",
            "repeaterProperties",
            "effectorProperties",
            "fieldProperties",
            "properties",
        ] {
            if let Some(m) = obj
                .preserved
                .get(container)
                .and_then(serde_json::Value::as_object)
                && let Some(v) = m.get(key).or_else(|| {
                    m.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(key))
                        .map(|(_, val)| val)
                })
            {
                return Some(json_to_property_track(v, PropertyValue::Number(0.0)));
            }
        }
        if let Some(v) = obj.preserved.get(key) {
            return Some(json_to_property_track(v, PropertyValue::Number(0.0)));
        }
        if let Some((_, v)) = obj.preserved.iter().find(|(k, _)| {
            k.strip_prefix("property.")
                .is_some_and(|stripped| stripped.eq_ignore_ascii_case(key))
        }) {
            return Some(json_to_property_track(v, PropertyValue::Number(0.0)));
        }
    }
    None
}

pub(super) fn eval_obj_f32(obj: &Object3D, keys: &[&str], default: f32, env: &EvalEnv<'_>) -> f32 {
    lookup_obj_prop_value(obj, keys)
        .and_then(|t| eval_property_track(&t, env).as_f64())
        .map_or(default, |v| v as f32)
}

pub(super) fn eval_obj_f64(obj: &Object3D, keys: &[&str], default: f64, env: &EvalEnv<'_>) -> f64 {
    lookup_obj_prop_value(obj, keys)
        .and_then(|t| eval_property_track(&t, env).as_f64())
        .unwrap_or(default)
}

pub(super) fn eval_obj_u32(obj: &Object3D, keys: &[&str], default: u32, env: &EvalEnv<'_>) -> u32 {
    lookup_obj_prop_value(obj, keys)
        .and_then(|t| eval_property_track(&t, env).as_f64())
        .map_or(default, |v| v.round().max(0.0) as u32)
}

pub(super) fn eval_obj_i32(obj: &Object3D, keys: &[&str], default: i32, env: &EvalEnv<'_>) -> i32 {
    lookup_obj_prop_value(obj, keys)
        .and_then(|t| eval_property_track(&t, env).as_f64())
        .map_or(default, |v| v.round() as i32)
}

pub(super) fn eval_obj_bool(
    obj: &Object3D,
    keys: &[&str],
    default: bool,
    env: &EvalEnv<'_>,
) -> bool {
    lookup_obj_prop_value(obj, keys).map_or(default, |t| match eval_property_track(&t, env) {
        PropertyValue::Bool(b) => b,
        PropertyValue::Option(o) => o != 0,
        PropertyValue::Number(n) => n.abs() > 1e-6,
        PropertyValue::Text(s) | PropertyValue::List(s) => {
            match s.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => true,
                "0" | "false" | "off" | "no" => false,
                _ => default,
            }
        }
        _ => default,
    })
}

pub(super) fn eval_obj_vec3(
    obj: &Object3D,
    keys: &[&str],
    default: Vec3,
    env: &EvalEnv<'_>,
) -> Vec3 {
    lookup_obj_prop_value(obj, keys)
        .and_then(|t| eval_property_track(&t, env).as_vec3())
        .map_or(default, |v| {
            Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
        })
}

pub(super) fn eval_obj_str(obj: &Object3D, keys: &[&str], env: &EvalEnv<'_>) -> Option<String> {
    lookup_obj_prop_value(obj, keys).and_then(|t| match eval_property_track(&t, env) {
        PropertyValue::Text(s) | PropertyValue::List(s) => Some(s),
        _ => None,
    })
}

pub(super) fn parse_deform_axis_from_obj(
    obj: &Object3D,
    keys: &[&str],
    default: DeformAxis,
    env: &EvalEnv<'_>,
) -> DeformAxis {
    if let Some(s) = eval_obj_str(obj, keys, env) {
        return match s.trim().to_ascii_lowercase().as_str() {
            "x" | "0" => DeformAxis::X,
            "y" | "1" => DeformAxis::Y,
            "z" | "2" => DeformAxis::Z,
            _ => default,
        };
    }
    if let Some(t) = lookup_obj_prop_value(obj, keys)
        && let Some(n) = eval_property_track(&t, env).as_f64()
    {
        return match n.round() as i32 {
            0 => DeformAxis::X,
            1 => DeformAxis::Y,
            2 => DeformAxis::Z,
            _ => default,
        };
    }
    default
}

pub(super) fn parse_warp_axis_from_obj(
    obj: &Object3D,
    keys: &[&str],
    env: &EvalEnv<'_>,
) -> WarpAxis {
    if let Some(s) = eval_obj_str(obj, keys, env) {
        return match s.trim().to_ascii_lowercase().as_str() {
            "z" | "1" | "into_z" | "intoz" => WarpAxis::IntoZ,
            _ => WarpAxis::IntoY,
        };
    }
    WarpAxis::from_u32(eval_obj_u32(obj, keys, 0, env))
}

pub(super) fn parse_subdivision_from_obj(obj: &Object3D, env: &EvalEnv<'_>) -> u32 {
    if obj
        .preserved
        .get("zoidiumSubdivisionMode")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("legacy"))
        && let Some(lvl) = obj
            .preserved
            .get("zoidiumLegacySubdivisionLevel")
            .and_then(serde_json::Value::as_u64)
    {
        return 4_u32.pow((lvl as u32).min(4));
    }
    if let Some(track) = lookup_obj_prop_value(obj, &["subdivision", "subdivide", "polygons"]) {
        match eval_property_track(&track, env) {
            PropertyValue::Option(idx) => {
                // Zoidium option indices 0..=4 map to 4^idx polygons per triangle (1, 4, 16, 64, 256).
                return 4_u32.pow(idx.min(4));
            }
            PropertyValue::Text(s) | PropertyValue::List(s) => {
                if let Ok(n) = s.trim().parse::<u32>() {
                    return n.clamp(1, 256);
                }
            }
            PropertyValue::Number(n) => {
                return (n.round().max(1.0) as u32).clamp(1, 256);
            }
            _ => {}
        }
    }
    // Legacy Zoidium fallback (`curveQuality` + `polygonCount`, `scene-deform.js:53`).
    if lookup_obj_prop_value(obj, &["curveQuality", "polygonCount"]).is_some() {
        let quality_on = eval_obj_bool(obj, &["curveQuality"], true, env);
        if quality_on {
            let poly = eval_obj_u32(obj, &["polygonCount"], 16, env);
            return zc_scene::subdivision_polygons(poly);
        }
    }
    1
}

pub(super) fn parse_effector_field_from_obj(
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> Option<EffectorField> {
    let field_type = if let Some(s) = eval_obj_str(obj, &["field", "fieldType", "field_type"], env)
    {
        match s.trim().to_ascii_lowercase().as_str() {
            "linear" | "1" => EffectorFieldType::Linear,
            "box" | "2" => EffectorFieldType::Box,
            "sphere" | "3" => EffectorFieldType::Sphere,
            "cylinder" | "4" => EffectorFieldType::Cylinder,
            "noise" | "random" | "5" => EffectorFieldType::Noise,
            _ => EffectorFieldType::Infinite,
        }
    } else {
        EffectorFieldType::from_u32(eval_obj_u32(
            obj,
            &["field", "fieldType", "field_type"],
            0,
            env,
        ))
    };
    let invert = eval_obj_bool(obj, &["fieldInvert", "field_invert"], false, env);
    if field_type == EffectorFieldType::Infinite && !invert {
        return None;
    }
    // When a Noise field explicitly specifies zero noise strength, treat as uniform (infinite) weight.
    if field_type == EffectorFieldType::Noise
        && lookup_obj_prop_value(obj, &["fieldNoiseStrength", "field_noise_strength"]).is_some()
        && eval_obj_f32(
            obj,
            &["fieldNoiseStrength", "field_noise_strength"],
            100.0,
            env,
        )
        .abs()
            <= 1e-6
    {
        return if invert {
            Some(EffectorField {
                field_type: EffectorFieldType::Infinite,
                invert: true,
                ..EffectorField::default()
            })
        } else {
            None
        };
    }
    let curve = if let Some(s) = eval_obj_str(
        obj,
        &[
            "fieldCurve",
            "field_curve",
            "fieldFalloffCurve",
            "fieldRemap",
            "field_remap",
        ],
        env,
    ) {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "smooth" | "smoothstep" | "1" => FieldFalloffCurve::Smooth,
            "easein" | "ease-in" | "in" | "2" => FieldFalloffCurve::EaseIn,
            "easeout" | "ease-out" | "out" | "3" => FieldFalloffCurve::EaseOut,
            _ => FieldFalloffCurve::Linear,
        }
    } else {
        FieldFalloffCurve::from_u32(eval_obj_u32(
            obj,
            &[
                "fieldCurve",
                "field_curve",
                "fieldFalloffCurve",
                "fieldRemap",
                "field_remap",
            ],
            0,
            env,
        ))
    };
    let base_evolution = eval_obj_f32(
        obj,
        &["fieldNoiseEvolution", "fieldEvolution", "field_evolution"],
        0.0,
        env,
    );
    let noise_speed = eval_obj_f32(obj, &["fieldNoiseSpeed", "field_noise_speed"], 0.0, env);
    let evolution = base_evolution + noise_speed * (env.time as f32);
    Some(EffectorField {
        field_type,
        position: eval_obj_vec3(
            obj,
            &[
                "fieldPosition",
                "field_position",
                "fieldOffset",
                "field_offset",
            ],
            Vec3::ZERO,
            env,
        ),
        rotation_deg: eval_obj_vec3(obj, &["fieldRotation", "field_rotation"], Vec3::ZERO, env),
        scale: eval_obj_vec3(obj, &["fieldScale", "field_scale"], Vec3::splat(100.0), env),
        falloff: eval_obj_f32(obj, &["fieldFalloff", "field_falloff"], 100.0, env),
        curve,
        invert,
        sweep: eval_obj_f32(obj, &["fieldSweep", "field_sweep"], 100.0, env),
        noise_scale: eval_obj_f32(obj, &["fieldNoiseScale", "field_noise_scale"], 100.0, env),
        evolution,
        // Matches Zoidium `scene-fields.js:310`: Noise field falls back to object's `seed` property.
        seed: eval_obj_i32(obj, &["fieldSeed", "field_seed", "seed"], 1, env),
        legacy: eval_obj_bool(obj, &["fieldLegacy", "legacyField"], false, env),
    })
}

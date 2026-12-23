use super::*;

pub(super) fn parse_particular_emitter_shape(obj: &Object3D, env: &EvalEnv<'_>) -> u32 {
    if let Some(s) = eval_obj_str(obj, &["emitterType", "emitterShape", "shape"], env) {
        return zc_plugin::trapcode::parse_particular_emitter_type(&s, 0);
    }
    eval_obj_u32(obj, &["emitterType", "emitterShape", "shape"], 0, env).min(2)
}

pub(super) fn parse_particular_blend_mode(obj: &Object3D, env: &EvalEnv<'_>) -> ParticleBlend {
    if let Some(s) = eval_obj_str(obj, &["blending", "blendMode", "transferMode"], env) {
        return match s.trim().to_ascii_lowercase().as_str() {
            "0" | "normal" | "alpha" => ParticleBlend::Normal,
            "2" | "sub" | "subtractive" => ParticleBlend::Subtractive,
            "3" | "mul" | "multiply" => ParticleBlend::Multiply,
            _ => ParticleBlend::Additive,
        };
    }
    match eval_obj_i32(obj, &["blending", "blendMode", "transferMode"], 1, env) {
        0 => ParticleBlend::Normal,
        2 => ParticleBlend::Subtractive,
        3 => ParticleBlend::Multiply,
        _ => ParticleBlend::Additive,
    }
}

pub(super) fn parse_particular_color_over_life(
    obj: &Object3D,
    base_color: [f32; 3],
    opacity: f32,
    env: &EvalEnv<'_>,
) -> Vec<(f32, [f32; 4])> {
    let parse_json_stops = |raw: &serde_json::Value| -> Option<Vec<(f32, [f32; 4])>> {
        let arr = raw
            .as_array()
            .or_else(|| raw.get("stops").and_then(|v| v.as_array()))?;
        let mut stops = Vec::with_capacity(arr.len());
        let denom = arr.len().saturating_sub(1).max(1) as f32;
        for (idx, item) in arr.iter().enumerate() {
            if let Some(map) = item.as_object() {
                let pos = map
                    .get("pos")
                    .or_else(|| map.get("position"))
                    .or_else(|| map.get("t"))
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(idx as f32 / denom)
                    .clamp(0.0, 1.0);
                let col = map
                    .get("color")
                    .and_then(|v| {
                        let a = v.as_array()?;
                        Some([
                            a.first().and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                            a.get(1).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                            a.get(2).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32,
                            a.get(3)
                                .and_then(|x| x.as_f64())
                                .unwrap_or(f64::from(opacity)) as f32,
                        ])
                    })
                    .unwrap_or([base_color[0], base_color[1], base_color[2], opacity]);
                let alpha = map
                    .get("alpha")
                    .or_else(|| map.get("opacity"))
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32)
                    .unwrap_or(col[3]);
                stops.push((pos, [col[0], col[1], col[2], alpha * opacity]));
            }
        }
        if stops.is_empty() {
            None
        } else {
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            Some(stops)
        }
    };

    if let Some(track) =
        lookup_obj_prop_value(obj, &["colorOverLife", "colorGradient", "colorStops"])
    {
        match eval_property_track(&track, env) {
            PropertyValue::Gradient(g_stops) if !g_stops.is_empty() => {
                let mut stops: Vec<(f32, [f32; 4])> = g_stops
                    .iter()
                    .map(|s| {
                        let c = parse_css_rgba(&s.color);
                        (
                            (s.position as f32).clamp(0.0, 1.0),
                            [c[0], c[1], c[2], c[3] * opacity],
                        )
                    })
                    .collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                return stops;
            }
            PropertyValue::Json(v) => {
                if let Some(stops) = parse_json_stops(&v) {
                    return stops;
                }
            }
            _ => {}
        }
    }
    for key in ["colorOverLife", "colorGradient", "colorStops"] {
        if let Some(raw) = obj
            .preserved
            .get(&format!("property.{key}"))
            .or_else(|| obj.preserved.get(key))
            && let Some(stops) = parse_json_stops(raw)
        {
            return stops;
        }
    }
    let end_color = eval_obj_color_rgb(obj, &["endColor", "colorEnd"], base_color, env);
    vec![
        (
            0.0,
            [base_color[0], base_color[1], base_color[2], opacity * 0.2],
        ),
        (0.08, [base_color[0], base_color[1], base_color[2], opacity]),
        (
            0.75,
            [
                base_color[0] * 0.3 + end_color[0] * 0.7,
                base_color[1] * 0.3 + end_color[1] * 0.7,
                base_color[2] * 0.3 + end_color[2] * 0.7,
                opacity * 0.75,
            ],
        ),
        (1.0, [end_color[0], end_color[1], end_color[2], 0.0]),
    ]
}

pub(super) fn eval_particular_color_over_life(stops: &[(f32, [f32; 4])], t: f32) -> [f32; 4] {
    if stops.is_empty() {
        return [1.0, 1.0, 1.0, 1.0];
    }
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 && (t1 - t0) > 1e-6 {
            let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            return [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
                c0[3] + (c1[3] - c0[3]) * f,
            ];
        }
    }
    stops[stops.len() - 1].1
}

pub(super) fn parse_particular_size_over_life(
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> Vec<(f32, f32)> {
    let parse_json_pts = |raw: &serde_json::Value| -> Option<Vec<(f32, f32)>> {
        let arr = raw
            .as_array()
            .or_else(|| raw.get("points").and_then(|v| v.as_array()))
            .or_else(|| raw.get("stops").and_then(|v| v.as_array()))?;
        let mut pts = Vec::with_capacity(arr.len());
        let denom = arr.len().saturating_sub(1).max(1) as f32;
        for (idx, item) in arr.iter().enumerate() {
            if let Some(v) = item.as_f64() {
                pts.push((idx as f32 / denom, (v as f32).max(0.0)));
            } else if let Some(pair) = item.as_array()
                && pair.len() >= 2
            {
                let x = pair[0].as_f64().unwrap_or(f64::from(idx as f32 / denom)) as f32;
                let y = pair[1].as_f64().unwrap_or(1.0) as f32;
                pts.push((x.clamp(0.0, 1.0), y.max(0.0)));
            } else if let Some(map) = item.as_object() {
                let x = map
                    .get("t")
                    .or_else(|| map.get("x"))
                    .or_else(|| map.get("pos"))
                    .or_else(|| map.get("position"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(f64::from(idx as f32 / denom)) as f32;
                let y = map
                    .get("v")
                    .or_else(|| map.get("y"))
                    .or_else(|| map.get("value"))
                    .or_else(|| map.get("size"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0) as f32;
                pts.push((x.clamp(0.0, 1.0), y.max(0.0)));
            }
        }
        if pts.is_empty() {
            None
        } else {
            pts.sort_by(|a, b| a.0.total_cmp(&b.0));
            Some(pts)
        }
    };

    if let Some(track) = lookup_obj_prop_value(obj, &["sizeOverLife", "sizeCurve", "sizeGradient"])
    {
        match eval_property_track(&track, env) {
            PropertyValue::Gradient(g_stops) if !g_stops.is_empty() => {
                let mut pts: Vec<(f32, f32)> = g_stops
                    .iter()
                    .map(|s| {
                        let c = parse_css_rgba(&s.color);
                        ((s.position as f32).clamp(0.0, 1.0), c[0].max(0.0))
                    })
                    .collect();
                pts.sort_by(|a, b| a.0.total_cmp(&b.0));
                return pts;
            }
            PropertyValue::Json(v) => {
                if let Some(pts) = parse_json_pts(&v) {
                    return pts;
                }
            }
            _ => {}
        }
    }
    for key in ["sizeOverLife", "sizeCurve", "sizeGradient"] {
        if let Some(raw) = obj
            .preserved
            .get(&format!("property.{key}"))
            .or_else(|| obj.preserved.get(key))
            && let Some(pts) = parse_json_pts(raw)
        {
            return pts;
        }
    }
    vec![(0.0, 0.55), (0.15, 1.0), (1.0, 0.25)]
}

pub(super) fn eval_particular_size_over_life(pts: &[(f32, f32)], t: f32) -> f32 {
    if pts.is_empty() {
        return 1.0;
    }
    if t <= pts[0].0 {
        return pts[0].1;
    }
    for w in pts.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if t <= t1 && (t1 - t0) > 1e-6 {
            let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            return v0 + (v1 - v0) * f;
        }
    }
    pts[pts.len() - 1].1
}

pub(super) fn scalar_track_value(value: &PropertyValue) -> Option<f64> {
    value.as_f64().or_else(|| match value {
        PropertyValue::Json(json) => json.as_f64(),
        _ => None,
    })
}

pub(super) fn track_has_percent_magnitude(track: &PropertyTrack) -> bool {
    scalar_track_value(&track.value).is_some_and(|v| v > 1.0)
        || track
            .keyframes
            .iter()
            .any(|kf| scalar_track_value(&kf.value).is_some_and(|v| v > 1.0))
        || track.channels.iter().any(track_has_percent_magnitude)
}

/// Evaluates a legacy percent-or-fraction scalar with one unit decision for the
/// whole track. A 100 -> 0 fade therefore remains percent-scaled when the
/// current interpolated value crosses 1.0; tracks whose values all stay at or
/// below 1.0 keep the fraction interpretation used by older ZoidCraft projects.
pub(super) fn eval_obj_percent_or_fraction(
    obj: &Object3D,
    keys: &[&str],
    default_fraction: f32,
    env: &EvalEnv<'_>,
) -> f32 {
    let Some(track) = lookup_obj_prop_value(obj, keys) else {
        return default_fraction;
    };
    let raw = eval_property_track(&track, env)
        .as_f64()
        .unwrap_or(f64::from(default_fraction)) as f32;
    // An expression can return percent although no stored value is above 1.0.
    if track_has_percent_magnitude(&track) || raw > 1.0 {
        raw / 100.0
    } else {
        raw
    }
}

pub(super) fn parse_form_base_shape(obj: &Object3D, env: &EvalEnv<'_>) -> u32 {
    let keys = ["baseFormType", "baseForm", "baseShape", "formType"];
    if let Some(s) = eval_obj_str(obj, &keys, env) {
        return zc_plugin::trapcode::parse_form_base_type(&s, 0);
    }
    eval_obj_u32(obj, &keys, 0, env).min(7)
}

pub(super) fn parse_plexus_geometry_type(obj: &Object3D, env: &EvalEnv<'_>) -> u32 {
    let keys = ["geometryType", "plexusGeometryType", "geometry"];
    if let Some(s) = eval_obj_str(obj, &keys, env) {
        return zc_plugin::trapcode::parse_plexus_geometry_type(&s, 3);
    }
    eval_obj_u32(obj, &keys, 3, env).min(5)
}

pub(super) fn parse_plexus_primitive_shape(obj: &Object3D, env: &EvalEnv<'_>) -> u32 {
    if let Some(s) = eval_obj_str(obj, &["primitiveShape", "primitive", "shape"], env) {
        return zc_plugin::trapcode::parse_plexus_primitive_shape(&s, 0);
    }
    eval_obj_u32(obj, &["primitiveShape", "primitive", "shape"], 0, env).min(4)
}

pub(super) fn default_scene_camera(width: u32, height: u32) -> CameraParams {
    let aspect = (width.max(1) as f32) / (height.max(1) as f32);
    CameraParams::perspective_look_at(
        [0.0, 0.0, 80.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        60.0,
        aspect,
        0.1,
        5000.0,
    )
}

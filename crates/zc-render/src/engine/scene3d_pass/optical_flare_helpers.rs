use super::*;

pub(crate) fn lookup_nested_obj_json<'a>(
    obj: &'a Object3D,
    path: &[&str],
) -> Option<&'a serde_json::Value> {
    let (first, rest) = path.split_first()?;
    let mut cur = obj
        .preserved
        .get(&format!("property.{first}"))
        .or_else(|| obj.preserved.get(*first))?;
    for seg in rest {
        cur = cur.get(*seg)?;
    }
    Some(cur)
}

/// Parses Optical Flares `positioning.sourceType`:
/// `0` / `"2d"` / `"screen"` -> `Screen2D`, `2` / `"light"` -> `TrackLight`, else `World3D`.
pub(crate) fn parse_optical_flare_source_mode(
    obj: &Object3D,
    viewport_dims: [f32; 2],
    env: &EvalEnv<'_>,
) -> OpticalFlareSourceMode {
    let raw_mode = lookup_nested_obj_json(obj, &["positioning", "sourceType"])
        .or_else(|| lookup_nested_obj_json(obj, &["positioning", "mode"]))
        .or_else(|| lookup_nested_obj_json(obj, &["sourceType"]));

    let mode_code: i32 = if let Some(v) = raw_mode {
        if let Some(s) = v.as_str() {
            match s.trim().to_ascii_lowercase().as_str() {
                "0" | "2d" | "screen" | "screen2d" | "xy" => 0,
                "2" | "light" | "lights" | "tracklight" | "track-light" | "track_light" => 2,
                _ => 1,
            }
        } else {
            eval_json_anim_number(Some(v), env.frame, 1.0).round() as i32
        }
    } else if let Some(s) = eval_obj_str(obj, &["sourceType", "positioningMode"], env) {
        match s.trim().to_ascii_lowercase().as_str() {
            "0" | "2d" | "screen" | "screen2d" | "xy" => 0,
            "2" | "light" | "lights" | "tracklight" | "track-light" | "track_light" => 2,
            _ => 1,
        }
    } else if lookup_obj_prop_value(obj, &["sourceType", "positioningMode"]).is_some() {
        eval_obj_i32(obj, &["sourceType", "positioningMode"], 1, env)
    } else {
        1
    };

    match mode_code {
        0 => {
            // Zoidium stores `flareSetup.positionXY` as a pixel offset from the screen
            // center (positive Y down), not as UV. Convert it with the viewport dimensions
            // exactly like `optflares-math.js:offsetToLayout` followed by NDC conversion.
            let zoidium_offset = lookup_nested_obj_json(obj, &["flareSetup", "positionXY"])
                .or_else(|| lookup_nested_obj_json(obj, &["positionXY"]))
                .map(|v| {
                    let track = json_to_property_track(v, PropertyValue::Vec2([0.0, 0.0]));
                    eval_vec2(&track, env)
                });
            let xy = if let Some(offset) = zoidium_offset {
                [
                    0.5 + offset[0] / viewport_dims[0].max(1.0),
                    0.5 + offset[1] / viewport_dims[1].max(1.0),
                ]
            } else {
                // Legacy ZoidCraft flat properties are normalized UV/screen positions.
                lookup_nested_obj_json(obj, &["positioning", "position2D"])
                    .or_else(|| lookup_nested_obj_json(obj, &["positioning", "screenPos"]))
                    .or_else(|| lookup_nested_obj_json(obj, &["position2D"]))
                    .or_else(|| lookup_nested_obj_json(obj, &["screenPos"]))
                    .map(|v| eval_json_anim_vec2(Some(v), env.frame, [0.5, 0.5]))
                    .unwrap_or_else(|| {
                        let x = eval_obj_f32(obj, &["posX", "screenX", "x2d"], 0.5, env);
                        let y = eval_obj_f32(obj, &["posY", "screenY", "y2d"], 0.5, env);
                        [x, y]
                    })
            };
            OpticalFlareSourceMode::Screen2D { uv: xy }
        }
        2 => {
            let light_idx = lookup_nested_obj_json(obj, &["positioning", "lightIndex"])
                .or_else(|| lookup_nested_obj_json(obj, &["positioning", "targetLightIndex"]))
                .map(|v| {
                    eval_json_anim_number(Some(v), env.frame, 0.0)
                        .round()
                        .max(0.0) as usize
                })
                .unwrap_or_else(|| {
                    eval_obj_u32(obj, &["lightIndex", "targetLightIndex"], 0, env) as usize
                });
            OpticalFlareSourceMode::TrackLight {
                light_index: light_idx,
            }
        }
        _ => OpticalFlareSourceMode::World3D,
    }
}

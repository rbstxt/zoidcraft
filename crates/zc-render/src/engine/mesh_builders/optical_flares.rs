use super::*;

pub(crate) fn is_optical_flare_object(obj: &Object3D) -> bool {
    let raw = obj
        .preserved
        .get("zoidiumPluginObjectType")
        .and_then(serde_json::Value::as_str)
        .or(match &obj.kind {
            Object3DKind::Dummy { original_type, .. } => original_type.as_deref(),
            _ => None,
        });
    if raw.is_some_and(|s| {
        let low = s.trim().to_ascii_lowercase().replace('_', "-");
        low.contains("optical-flare")
            || low.contains("opticalflare")
            || low.contains("optflares")
            || low == "flare"
    }) {
        return true;
    }
    // Zoidium `plugins/optical-flares/manifest.json` registers numeric object3d type 13.
    let numeric_type = obj
        .preserved
        .get("type")
        .and_then(serde_json::Value::as_u64)
        .or_else(|| match &obj.kind {
            Object3DKind::Dummy { payload, .. } => {
                payload.get("type").and_then(serde_json::Value::as_u64)
            }
            _ => None,
        });
    numeric_type == Some(13)
}

pub(crate) fn lookup_nested_json<'a>(
    obj: &'a Object3D,
    path: &[&str],
) -> Option<&'a serde_json::Value> {
    fn walk<'a>(root: &'a serde_json::Value, path: &[&str]) -> Option<&'a serde_json::Value> {
        let mut cur = root;
        for &seg in path {
            let map = cur.as_object()?;
            cur = map.get(seg).or_else(|| {
                map.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(seg))
                    .map(|(_, v)| v)
            })?;
        }
        Some(cur)
    }

    if let Some(props) = obj.preserved.get("properties")
        && let Some(v) = walk(props, path)
    {
        return Some(v);
    }
    if let Object3DKind::Dummy { payload, .. } = &obj.kind {
        if let Some(props) = payload.get("properties")
            && let Some(v) = walk(props, path)
        {
            return Some(v);
        }
        if let Some(v) = walk(payload, path) {
            return Some(v);
        }
    }
    if let Some((&first, rest)) = path.split_first() {
        let property_key = format!("property.{first}");
        let root = obj
            .preserved
            .get(first)
            .or_else(|| obj.preserved.get(&property_key));
        if let Some(root) = root {
            if rest.is_empty() {
                return Some(root);
            }
            if let Some(v) = walk(root, rest) {
                return Some(v);
            }
        }
    }
    None
}

pub(crate) fn eval_nested_f32(obj: &Object3D, path: &[&str], env: &EvalEnv<'_>) -> Option<f32> {
    let val = lookup_nested_json(obj, path)?;
    let track = json_to_property_track(val, PropertyValue::Number(0.0));
    eval_property_track(&track, env).as_f64().map(|v| v as f32)
}

pub(crate) fn eval_nested_bool(obj: &Object3D, path: &[&str], env: &EvalEnv<'_>) -> Option<bool> {
    let val = lookup_nested_json(obj, path)?;
    let track = json_to_property_track(val, PropertyValue::Option(0));
    Some(eval_bool(&track, env, false))
}

pub(crate) fn eval_nested_color_rgb(
    obj: &Object3D,
    path: &[&str],
    env: &EvalEnv<'_>,
) -> Option<[f32; 3]> {
    let val = lookup_nested_json(obj, path)?;
    if let Some(rgba) = parse_json_rgba(val) {
        return Some([rgba[0], rgba[1], rgba[2]]);
    }
    let track = json_to_property_track(val, PropertyValue::Color([1.0, 1.0, 1.0]));
    Some(eval_color_rgb(&track, env, [1.0, 1.0, 1.0]))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OpticalFlarePresetProfile {
    pub(crate) color: [f32; 3],
    pub(crate) brightness: f32,
    pub(crate) scale: f32,
    pub(crate) anamorphic: f32,
    pub(crate) ghosts: u32,
    pub(crate) starburst_rays: u32,
    pub(crate) ring_intensity: f32,
}

pub(crate) fn resolve_optical_flare_preset(
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> OpticalFlarePresetProfile {
    // Profiles calibrated to Zoidium `plugins/optical-flares/optflares-defs.js` PRESET_STACKS:
    // 0 = Default Lens Flare, 1 = Anamorphic Blue, 2 = Sparkle Burst,
    // 3 = Cinematic Warm, 4 = Sci-Fi Plasma.
    let preset_idx =
        if let Some(raw_str) = eval_obj_str(obj, &["preset", "flarePreset", "style"], env) {
            let low = raw_str.trim().to_ascii_lowercase();
            if low.contains("anamorphic") || low == "1" {
                1u32
            } else if low.contains("sparkle") || low == "2" {
                2
            } else if low.contains("cinematic") || low.contains("warm") || low == "3" {
                3
            } else if low.contains("scifi")
                || low.contains("sci-fi")
                || low.contains("plasma")
                || low == "4"
            {
                4
            } else {
                0
            }
        } else if lookup_obj_prop_value(obj, &["preset", "flarePreset", "objectType"]).is_some() {
            eval_obj_u32(obj, &["preset", "flarePreset", "objectType"], 0, env)
        } else {
            lookup_nested_json(obj, &["objectType"])
                .and_then(serde_json::Value::as_u64)
                .map_or(0, |v| v as u32)
        };

    match preset_idx {
        1 => OpticalFlarePresetProfile {
            // Anamorphic Blue: wide sapphire cinema streaks, soft multi-iris & blue hoop.
            color: [0.38, 0.66, 1.0],
            brightness: 1.1,
            scale: 1.05,
            anamorphic: 1.65,
            ghosts: 3,
            starburst_rays: 2,
            ring_intensity: 0.45,
        },
        2 => OpticalFlarePresetProfile {
            // Sparkle Burst: twinkling sparkle field, shimmer, spikeball, glint & green-cyan ring.
            color: [1.0, 0.95, 0.85],
            brightness: 1.15,
            scale: 0.95,
            anamorphic: 0.15,
            ghosts: 5,
            starburst_rays: 18,
            ring_intensity: 0.55,
        },
        3 => OpticalFlarePresetProfile {
            // Cinematic Warm: golden core, warm orange anamorphic streak, amber iris chain.
            color: [1.0, 0.78, 0.48],
            brightness: 1.05,
            scale: 1.05,
            anamorphic: 0.9,
            ghosts: 5,
            starburst_rays: 6,
            ring_intensity: 0.6,
        },
        4 => OpticalFlarePresetProfile {
            // Sci-Fi Plasma: cyan-plasma core, iridescent hoop + chromatic ring + caustic glint.
            color: [0.42, 0.92, 1.0],
            brightness: 1.15,
            scale: 1.0,
            anamorphic: 0.35,
            ghosts: 5,
            starburst_rays: 8,
            ring_intensity: 1.2,
        },
        _ => OpticalFlarePresetProfile {
            // Default Lens Flare: balanced core, anamorphic streak, iris ghosts, shimmer & ring.
            color: [1.0, 0.92, 0.8],
            brightness: 1.0,
            scale: 1.0,
            anamorphic: 0.5,
            ghosts: 4,
            starburst_rays: 8,
            ring_intensity: 0.4,
        },
    }
}

pub(crate) fn summarize_optical_flare_stack(
    obj: &Object3D,
    base: OpticalFlarePresetProfile,
    env: &EvalEnv<'_>,
) -> OpticalFlarePresetProfile {
    let Some(stack) = lookup_nested_json(obj, &["stack"]).and_then(serde_json::Value::as_array)
    else {
        return base;
    };
    if stack.is_empty() {
        return base;
    }

    let read_el_num = |el: &serde_json::Value, group: &str, key: &str, default: f32| -> f32 {
        el.get("properties")
            .and_then(|p| p.get(group))
            .and_then(|g| g.get(key))
            .map_or(default, |v| {
                let tr = json_to_property_track(v, PropertyValue::Number(f64::from(default)));
                eval_property_track(&tr, env)
                    .as_f64()
                    .map_or(default, |n| n as f32)
            })
    };

    let any_solo = stack
        .iter()
        .any(|el| read_el_num(el, "element", "solo", 0.0) >= 0.5);

    let mut streak_acc = 0.0_f32;
    let mut ring_acc = 0.0_f32;
    let mut ghost_acc = 0u32;
    let mut ray_acc = 0u32;
    let mut col_sum = [0.0_f32; 3];
    let mut col_weight = 0.0_f32;

    for el in stack {
        let enabled = read_el_num(el, "element", "enabled", 1.0) >= 0.5;
        let solo = read_el_num(el, "element", "solo", 0.0) >= 0.5;
        if !enabled || (any_solo && !solo) {
            continue;
        }
        let opacity = (read_el_num(el, "element", "opacity", 100.0) / 100.0).clamp(0.0, 2.0);
        let el_scale = (read_el_num(el, "globalParams", "scale", 100.0) / 100.0).clamp(0.0, 5.0);
        if opacity <= 1e-3 || el_scale <= 1e-3 {
            continue;
        }
        let etype = el
            .get("type")
            .and_then(serde_json::Value::as_u64)
            .map_or_else(
                || {
                    read_el_num(el, "element", "elementType", 0.0)
                        .round()
                        .max(0.0) as u32
                },
                |v| v as u32,
            );
        let aspect = read_el_num(el, "globalParams", "aspectRatio", 1.0).clamp(0.1, 20.0);
        let w = opacity * el_scale.clamp(0.25, 2.0);
        if let Some(cval) = el
            .get("properties")
            .and_then(|p| p.get("globalParams"))
            .and_then(|g| g.get("color"))
            && let Some(rgba) = parse_json_rgba(cval)
        {
            col_sum[0] += rgba[0] * w;
            col_sum[1] += rgba[1] * w;
            col_sum[2] += rgba[2] * w;
            col_weight += w;
        }
        match etype {
            // 1 = Multi Iris, 2 = Iris, 10 = Caustic, 11 = Lens Orbs
            1 => ghost_acc = ghost_acc.saturating_add(2),
            2 | 10 | 11 => ghost_acc = ghost_acc.saturating_add(1),
            // 3 = Anamorphic Streak
            3 => streak_acc += opacity * (aspect / 6.0).clamp(0.35, 2.2) * el_scale.clamp(0.4, 1.8),
            // 4 = Shimmer, 5 = Glint, 6 = Spike Ball, 7 = Sparkle
            4 => ray_acc = ray_acc.saturating_add(6),
            5 => ray_acc = ray_acc.saturating_add(4),
            6 => ray_acc = ray_acc.saturating_add(8),
            7 => ray_acc = ray_acc.saturating_add(14),
            // 8 = Ring, 9 = Hoop
            8 => ring_acc += opacity * 0.55 * el_scale.clamp(0.4, 1.6),
            9 => ring_acc += opacity * 0.75 * el_scale.clamp(0.4, 1.6),
            _ => {}
        }
    }

    let color = if col_weight > 1e-4 {
        [
            (col_sum[0] / col_weight).clamp(0.0, 1.0),
            (col_sum[1] / col_weight).clamp(0.0, 1.0),
            (col_sum[2] / col_weight).clamp(0.0, 1.0),
        ]
    } else {
        base.color
    };

    OpticalFlarePresetProfile {
        color,
        brightness: base.brightness,
        scale: base.scale,
        anamorphic: streak_acc.clamp(0.0, 4.0),
        ghosts: ghost_acc.min(8),
        starburst_rays: ray_acc.min(24),
        ring_intensity: ring_acc.clamp(0.0, 2.0),
    }
}

pub(crate) fn eval_optical_element_color(
    el: &serde_json::Value,
    group: &str,
    key: &str,
    default: [f32; 3],
    env: &EvalEnv<'_>,
) -> [f32; 3] {
    let Some(val) = el
        .get("properties")
        .and_then(|p| p.get(group))
        .and_then(|g| g.get(key))
    else {
        return default;
    };
    if let Some(rgba) = parse_json_rgba(val) {
        return [rgba[0], rgba[1], rgba[2]];
    }
    let track = json_to_property_track(
        val,
        PropertyValue::Color([
            f64::from(default[0]),
            f64::from(default[1]),
            f64::from(default[2]),
        ]),
    );
    eval_color_rgb(&track, env, default)
}

pub(crate) fn eval_optical_element_vec2(
    obj: &Object3D,
    path: &[&str],
    default: [f32; 2],
    env: &EvalEnv<'_>,
) -> Option<[f32; 2]> {
    let val = lookup_nested_json(obj, path)?;
    let track = json_to_property_track(
        val,
        PropertyValue::Vec2([f64::from(default[0]), f64::from(default[1])]),
    );
    Some(eval_vec2(&track, env))
}

/// Evaluates the serialized Optical Flares element stack as independent shader elements.
///
/// This is the CPU counterpart of Zoidium `plugins/optical-flares/optflares.js:update()`:
/// it preserves stack order, per-element distance, rotation, aspect ratio, color, opacity,
/// blend mode, matte, procedural lens texture and solo/enabled visibility instead of folding
/// the stack into aggregate streak/ring/ghost scalars. ZoidCraft's simplified stack editor
/// stores normalized `globalParams.distance`/`position`; native Zoidium projects store
/// percentage distances in `element.distance`.
pub(crate) fn evaluate_optical_flare_elements(
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> ([OpticalFlareElement; MAX_OPTICAL_FLARE_ELEMENTS], u32) {
    let mut out = [OpticalFlareElement::default(); MAX_OPTICAL_FLARE_ELEMENTS];
    let Some(stack) = lookup_nested_json(obj, &["flareSetup", "stack"])
        .or_else(|| lookup_nested_json(obj, &["stack"]))
        .and_then(serde_json::Value::as_array)
    else {
        return (out, 0);
    };
    if stack.is_empty() {
        return (out, 0);
    }

    let read_el_num = |el: &serde_json::Value, group: &str, key: &str, default: f32| -> f32 {
        el.get("properties")
            .and_then(|p| p.get(group))
            .and_then(|g| g.get(key))
            .map_or(default, |v| {
                let tr = json_to_property_track(v, PropertyValue::Number(f64::from(default)));
                eval_property_track(&tr, env)
                    .as_f64()
                    .map_or(default, |n| n as f32)
            })
    };

    let any_solo = stack
        .iter()
        .any(|el| read_el_num(el, "element", "solo", 0.0) >= 0.5);
    let root_offset = eval_nested_f32(obj, &["global", "scaleOffset"], env).unwrap_or(0.0) >= 0.5
        || eval_nested_f32(obj, &["flareSetup", "scaleOffset"], env).unwrap_or(0.0) >= 0.5;
    let seed_base = eval_nested_f32(obj, &["global", "globalSeed"], env).unwrap_or(5000.0) * 0.001;
    let global_color = eval_nested_color_rgb(obj, &["global", "color"], env).unwrap_or([1.0; 3]);

    let count = stack.len().min(MAX_OPTICAL_FLARE_ELEMENTS);
    let mut last_visible = None::<usize>;
    for (i, el) in stack.iter().take(count).enumerate() {
        let element_distance_raw = el
            .get("properties")
            .and_then(|p| p.get("element"))
            .and_then(|g| g.get("distance"))
            .map(|v| {
                let tr = json_to_property_track(v, PropertyValue::Number(0.0));
                eval_property_track(&tr, env)
                    .as_f64()
                    .map_or(0.0, |n| n as f32)
            });
        let (distance_percent, distance_axis) = if let Some(raw) = element_distance_raw {
            (raw, raw / 100.0)
        } else {
            // ZoidCraft's simplified editor stores axis-normalized positions directly.
            let axis = read_el_num(el, "globalParams", "position", f32::NAN);
            let axis = if axis.is_finite() {
                axis
            } else {
                read_el_num(el, "globalParams", "distance", 0.0)
            };
            (axis * 100.0, axis)
        };

        let element_scale_offset = read_el_num(el, "globalParams", "scaleOffset", 0.0) >= 0.5;
        let element_scale = if element_scale_offset {
            1.0 / (1.0 + distance_percent.max(0.0) / 100.0)
        } else {
            1.0
        };
        let offset_factor = if root_offset {
            1.0 / (1.0 + distance_percent.max(0.0) / 100.0)
        } else {
            1.0
        };
        let opacity = read_el_num(el, "element", "opacity", 100.0) / 100.0;
        let size_factor = (read_el_num(el, "globalParams", "scale", 100.0) / 100.0)
            * element_scale
            * offset_factor;
        let etype = el
            .get("type")
            .and_then(serde_json::Value::as_u64)
            .map_or_else(
                || {
                    read_el_num(el, "element", "elementType", 0.0)
                        .round()
                        .max(0.0) as u32
                },
                |v| v as u32,
            )
            .min(11);
        let enabled = read_el_num(el, "element", "enabled", 1.0) >= 0.5;
        let solod = read_el_num(el, "element", "solo", 0.0) >= 0.5;
        let zero_contribution = opacity == 0.0 || size_factor == 0.0;
        let visible = enabled && (!any_solo || solod) && !zero_contribution;
        if visible {
            last_visible = Some(i);
        }
        let element_color = eval_optical_element_color(el, "globalParams", "color", [1.0; 3], env);
        out[i] = OpticalFlareElement {
            element_type: etype,
            visible,
            distance: distance_axis,
            rotation_rad: read_el_num(el, "element", "rotation", 0.0).to_radians(),
            opacity,
            scale: size_factor,
            aspect_ratio: read_el_num(el, "globalParams", "aspectRatio", 1.0).max(0.01),
            animate: if read_el_num(el, "element", "animate", 1.0) >= 0.5 {
                1.0
            } else {
                0.0
            },
            texture_mode: read_el_num(el, "lensTexture", "textureImage", 0.0)
                .round()
                .clamp(0.0, 9.0) as u32,
            illumination_radius: read_el_num(el, "lensTexture", "illuminationRadius", 100.0),
            falloff: read_el_num(el, "lensTexture", "falloff", 0.5),
            matte_shape: read_el_num(el, "matteBox", "shape", 0.0)
                .round()
                .clamp(0.0, 5.0) as u32,
            matte_start: read_el_num(el, "matteBox", "startRange", 25.0),
            matte_fade: read_el_num(el, "matteBox", "fadeAmount", 25.0),
            blend_mode: read_el_num(el, "globalParams", "blendMode", 0.0)
                .round()
                .clamp(0.0, 2.0) as u32,
            seed: (read_el_num(
                el,
                "globalParams",
                "globalSeed",
                5000.0 + etype as f32 * 100.0,
            ) + seed_base)
                * 0.001,
            color: [
                element_color[0] * global_color[0],
                element_color[1] * global_color[1],
                element_color[2] * global_color[2],
            ],
        };
    }

    // Match Zoidium's trimmed loop bound: trailing invisible elements cannot contribute,
    // while order and values of all visible/invisible elements before the last visible one
    // remain unchanged for blend-mode composition.
    let shader_count = last_visible.map_or(0, |idx| idx + 1) as u32;
    (out, shader_count)
}

pub(crate) fn evaluate_optical_flare_center_layout(obj: &Object3D, env: &EvalEnv<'_>) -> [f32; 2] {
    let resolution_y = env.sequence_resolution[1].max(1) as f32;
    let offset = eval_optical_element_vec2(obj, &["flareSetup", "centerPosition"], [0.0, 0.0], env)
        .or_else(|| eval_optical_element_vec2(obj, &["centerPosition"], [0.0, 0.0], env))
        .unwrap_or([0.0, 0.0]);
    let scale = 2.0 / resolution_y;
    [offset[0] * scale, -offset[1] * scale]
}

pub(crate) fn collect_optical_flare(
    obj: &Object3D,
    world: Mat4,
    env: &EvalEnv<'_>,
) -> CollectedOpticalFlare {
    let world_pos = world.w_axis.truncate();
    let preset = summarize_optical_flare_stack(obj, resolve_optical_flare_preset(obj, env), env);

    // Resolve color: flat `color`/`flareColor`/`tint` overrides nested Zoidium `flareSetup.color * global.color` & preset.
    let nested_setup_color = eval_nested_color_rgb(obj, &["flareSetup", "color"], env);
    let base_color = if lookup_obj_prop_value(obj, &["color", "flareColor", "tint"]).is_some()
        || obj.preserved.contains_key("color")
        || obj.preserved.contains_key("flareColor")
        || obj.preserved.contains_key("tint")
    {
        eval_obj_color_rgb(obj, &["color", "flareColor", "tint"], preset.color, env)
    } else if let Some(sc) = nested_setup_color {
        // `flareSetup.color` is the shader tint exactly. Element colors already include
        // `global.color` during stack evaluation; the preset profile is only a legacy fallback.
        sc
    } else {
        preset.color
    };

    let brightness = if lookup_obj_prop_value(obj, &["brightness", "intensity"]).is_some() {
        eval_obj_f32(obj, &["brightness", "intensity"], preset.brightness, env)
    } else if let Some(pct) = eval_nested_f32(obj, &["flareSetup", "brightness"], env) {
        pct / 100.0
    } else {
        preset.brightness
    }
    .clamp(0.0, 10.0);

    let scale = if lookup_obj_prop_value(obj, &["scale", "size"]).is_some() {
        eval_obj_f32(obj, &["scale", "size"], preset.scale, env)
    } else if let Some(setup_pct) = eval_nested_f32(obj, &["flareSetup", "scale"], env) {
        let global_pct = eval_nested_f32(obj, &["global", "scale"], env).unwrap_or(100.0);
        (setup_pct / 100.0) * (global_pct / 100.0)
    } else {
        preset.scale
    }
    .clamp(0.05, 8.0);

    let aspect_ratio = if lookup_obj_prop_value(obj, &["aspectRatio", "aspect"]).is_some() {
        eval_obj_f32(obj, &["aspectRatio", "aspect"], 1.0, env).clamp(0.1, 10.0)
    } else {
        eval_nested_f32(obj, &["global", "aspectRatio"], env)
            .unwrap_or(1.0)
            .clamp(0.1, 10.0)
    };

    let anamorphic =
        if lookup_obj_prop_value(obj, &["anamorphic", "streak", "streakIntensity"]).is_some() {
            eval_obj_f32(
                obj,
                &["anamorphic", "streak", "streakIntensity"],
                preset.anamorphic,
                env,
            )
        } else {
            preset.anamorphic * aspect_ratio.sqrt()
        }
        .clamp(0.0, 4.0);

    let ghosts = eval_obj_u32(obj, &["ghosts", "ghostCount"], preset.ghosts, env).min(8);
    let starburst_rays = eval_obj_u32(
        obj,
        &["starburstRays", "rays", "starburst"],
        preset.starburst_rays,
        env,
    )
    .min(24);
    let ring_intensity = eval_obj_f32(
        obj,
        &["ringIntensity", "ring", "halo"],
        preset.ring_intensity,
        env,
    )
    .clamp(0.0, 2.0);

    let occlusion_enabled = if lookup_obj_prop_value(
        obj,
        &["occlusion", "occlusionEnabled", "occlude", "depthOcclusion"],
    )
    .is_some()
    {
        eval_obj_bool(
            obj,
            &["occlusion", "occlusionEnabled", "occlude", "depthOcclusion"],
            true,
            env,
        )
    } else {
        eval_nested_bool(obj, &["positioning", "foreground", "occlude"], env).unwrap_or(true)
    };

    let flicker_amount = if lookup_obj_prop_value(obj, &["flickerAmount", "flicker"]).is_some() {
        let raw = eval_obj_f32(obj, &["flickerAmount", "flicker"], 0.0, env);
        if raw > 1.5 { raw / 100.0 } else { raw }
    } else {
        eval_nested_f32(obj, &["positioning", "flicker", "amount"], env).unwrap_or(0.0) / 100.0
    }
    .clamp(0.0, 1.0);

    let flicker_speed = if lookup_obj_prop_value(obj, &["flickerSpeed"]).is_some() {
        eval_obj_f32(obj, &["flickerSpeed"], 6.0, env)
    } else {
        eval_nested_f32(obj, &["positioning", "flicker", "speed"], env).unwrap_or(2.0)
    }
    .max(0.0);

    let evolution = if lookup_obj_prop_value(obj, &["evolution", "animationEvolution"]).is_some() {
        eval_obj_f32(obj, &["evolution", "animationEvolution"], 0.0, env)
    } else {
        eval_nested_f32(obj, &["flareSetup", "animationEvolution"], env)
            .unwrap_or(0.0)
            .to_radians()
    };

    let brightness = brightness.clamp(0.0, 10.0);

    let rotation_rad = if obj.preserved.contains_key("property.rotation")
        || obj.preserved.contains_key("rotation")
    {
        eval_obj_f32(obj, &["rotation"], 0.0, env)
    } else if lookup_obj_prop_value(obj, &["angle", "rotationOffset"]).is_some() {
        eval_obj_f32(obj, &["angle", "rotationOffset"], 0.0, env).to_radians()
    } else {
        eval_nested_f32(obj, &["flareSetup", "rotationOffset"], env)
            .unwrap_or(0.0)
            .to_radians()
    };

    let (elements, element_count) = evaluate_optical_flare_elements(obj, env);
    let global_aspect_ratio = aspect_ratio;
    let color_mode = eval_nested_f32(obj, &["flareSetup", "colorMode"], env)
        .unwrap_or(0.0)
        .round()
        .clamp(0.0, 2.0) as u32;
    let gpu_quality = if eval_nested_f32(obj, &["flareSetup", "gpu"], env).unwrap_or(1.0) >= 0.5 {
        1.0
    } else {
        0.0
    };

    CollectedOpticalFlare {
        world_pos,
        color: base_color,
        brightness,
        scale,
        anamorphic,
        ghosts,
        starburst_rays,
        ring_intensity,
        occlusion_enabled,
        rotation_rad,
        center_layout: evaluate_optical_flare_center_layout(obj, env),
        global_aspect_ratio,
        evolution_rad: evolution,
        time_seconds: env.clock_time() as f32,
        flicker_amount,
        flicker_speed,
        gpu_quality,
        color_mode,
        element_count,
        elements,
    }
}

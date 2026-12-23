use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextPlus3DGroupKind {
    TextPlus,
    GradientTransform,
    CharacterShake,
    SelectedTransform,
    SelectedShake,
    RandomScatter,
    CharacterMaterial,
}

pub(super) fn detect_text_plus_3d_group_kind(obj: &Object3D) -> Option<TextPlus3DGroupKind> {
    let raw = obj
        .preserved
        .get("zoidiumPluginObjectType")
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            obj.preserved
                .get("effectorType")
                .and_then(serde_json::Value::as_str)
        })
        .or_else(|| {
            obj.preserved
                .get("type")
                .and_then(serde_json::Value::as_str)
        })
        .or(match &obj.kind {
            Object3DKind::Dummy { original_type, .. } => original_type.as_deref(),
            _ => None,
        })?;
    let mut low = raw.trim().to_ascii_lowercase().replace('_', "-");
    if let Some(rest) = low.strip_prefix("zoidcraft:") {
        low = format!("zoidium:{rest}");
    }
    match low.as_str() {
        "zoidium:text-plus/text-plus" | "zoidium:text-plus/container" => {
            Some(TextPlus3DGroupKind::TextPlus)
        }
        "zoidium:text-plus/gradient-transform" => Some(TextPlus3DGroupKind::GradientTransform),
        "zoidium:text-plus/character-shake" => Some(TextPlus3DGroupKind::CharacterShake),
        "zoidium:text-plus/selected-transform" => Some(TextPlus3DGroupKind::SelectedTransform),
        "zoidium:text-plus/selected-shake" => Some(TextPlus3DGroupKind::SelectedShake),
        "zoidium:text-plus/random-scatter" => Some(TextPlus3DGroupKind::RandomScatter),
        "zoidium:text-plus/character-material" => Some(TextPlus3DGroupKind::CharacterMaterial),
        _ => None,
    }
}

pub(super) fn text_plus_delay_rank(
    order: &str,
    char_idx: usize,
    total_chars: usize,
    seed: f64,
) -> f64 {
    if total_chars <= 1 {
        return 0.0;
    }
    let pos = char_idx.min(total_chars - 1);
    match order.trim().to_ascii_lowercase().as_str() {
        "end" | "1" => (total_chars - 1 - pos) as f64,
        "middle" | "2" => {
            let center = (total_chars - 1) / 2;
            if pos == center {
                0.0
            } else if pos > center {
                ((pos - center) * 2 - 1) as f64
            } else {
                ((center - pos) * 2) as f64
            }
        }
        "random" | "3" => {
            let mut perm: Vec<usize> = (0..total_chars).collect();
            for i in (1..total_chars).rev() {
                let r = text_seeded_random(seed, i as i32, 11);
                let swap = ((r * (i + 1) as f64).floor() as usize).min(i);
                perm.swap(i, swap);
            }
            perm.iter().position(|&v| v == pos).unwrap_or(pos) as f64
        }
        _ => pos as f64,
    }
}

pub(super) fn collect_text_plus_3d_groups(
    eval_graph: &EvaluatedSceneGraph3D<'_>,
    node_idx: usize,
) -> Vec<(usize, TextPlus3DGroupKind)> {
    let mut out = Vec::new();
    let mut cur = eval_graph.nodes[node_idx].parent;
    let mut guard = 0usize;
    while let Some(anc) = cur {
        if guard >= 256 {
            break;
        }
        if eval_graph.nodes[anc].render_enabled
            && let Some(kind) = detect_text_plus_3d_group_kind(eval_graph.nodes[anc].obj)
        {
            out.push((anc, kind));
        }
        cur = eval_graph.nodes[anc].parent;
        guard += 1;
    }
    out.reverse();
    out
}

pub(super) fn evaluate_text_plus_3d_for_char(
    eval_graph: &EvaluatedSceneGraph3D<'_>,
    groups: &[(usize, TextPlus3DGroupKind)],
    char_idx: usize,
    total_chars: usize,
    env: &EvalEnv<'_>,
) -> (Vec3, Vec3, Vec3) {
    let mut pos = Vec3::ZERO;
    let mut rot = Vec3::ZERO;
    let mut scale = Vec3::ONE;
    let t_norm = if total_chars <= 1 {
        0.0
    } else {
        char_idx as f32 / (total_chars - 1) as f32
    };

    for &(g_idx, kind) in groups {
        let g_obj = eval_graph.nodes[g_idx].obj;
        let g_env = env.with_object(g_obj.id);
        let strength = eval_obj_f32(g_obj, &["strength", "amount"], 1.0, &g_env);
        match kind {
            TextPlus3DGroupKind::TextPlus => {
                let delay = eval_obj_f64(g_obj, &["delayPerCharacter", "delay"], 0.0, &g_env);
                let delay_order = eval_obj_str(g_obj, &["delayOrder"], &g_env)
                    .or_else(|| {
                        Some(
                            eval_obj_f64(g_obj, &["delayOrder"], 0.0, &g_env)
                                .round()
                                .to_string(),
                        )
                    })
                    .unwrap_or_default();
                let seed = eval_obj_f64(g_obj, &["randomSeed", "seed"], 1.0, &g_env);
                let char_env = if delay.abs() > 1e-6 && total_chars > 1 {
                    let order_rank =
                        text_plus_delay_rank(&delay_order, char_idx, total_chars, seed);
                    let delayed =
                        (g_env.clock_frame() - order_rank * delay).max(0.0) - g_env.cut[0];
                    g_env.with_frame(delayed)
                } else {
                    g_env.clone()
                };
                let p_off = eval_obj_vec3(
                    g_obj,
                    &["charPosition", "positionOffset"],
                    Vec3::ZERO,
                    &char_env,
                );
                let r_off = eval_obj_vec3(
                    g_obj,
                    &["charRotation", "rotationOffset"],
                    Vec3::ZERO,
                    &char_env,
                );
                let s_off =
                    eval_obj_vec3(g_obj, &["charScale", "scaleOffset"], Vec3::ONE, &char_env);
                pos += p_off * strength;
                rot += r_off * strength;
                scale *= Vec3::ONE.lerp(s_off, strength.clamp(0.0, 1.0));
            }
            TextPlus3DGroupKind::GradientTransform => {
                let reverse = eval_obj_bool(g_obj, &["reverse"], false, &g_env);
                let u = if reverse { 1.0 - t_norm } else { t_norm } * strength;
                let p_start = eval_obj_vec3(
                    g_obj,
                    &["firstPosition", "startPosition", "posStart"],
                    Vec3::ZERO,
                    &g_env,
                );
                let p_end = eval_obj_vec3(
                    g_obj,
                    &["lastPosition", "endPosition", "posEnd", "position"],
                    Vec3::ZERO,
                    &g_env,
                );
                let r_start = eval_obj_vec3(
                    g_obj,
                    &["firstRotation", "startRotation", "rotStart"],
                    Vec3::ZERO,
                    &g_env,
                );
                let r_end = eval_obj_vec3(
                    g_obj,
                    &["lastRotation", "endRotation", "rotEnd", "rotation"],
                    Vec3::ZERO,
                    &g_env,
                );
                let s_start = eval_obj_vec3(
                    g_obj,
                    &["firstScale", "startScale", "scaleStart"],
                    Vec3::ONE,
                    &g_env,
                );
                let s_end = eval_obj_vec3(
                    g_obj,
                    &["lastScale", "endScale", "scaleEnd", "scale"],
                    Vec3::ONE,
                    &g_env,
                );
                pos += p_start.lerp(p_end, u);
                rot += r_start.lerp(r_end, u);
                scale *= s_start.lerp(s_end, u);
            }
            TextPlus3DGroupKind::CharacterShake | TextPlus3DGroupKind::SelectedShake => {
                if kind == TextPlus3DGroupKind::SelectedShake {
                    let sel_raw = eval_obj_str(g_obj, &["characterNumbers", "characters"], &g_env)
                        .unwrap_or_else(|| "1".to_owned());
                    let sel = parse_character_selection(&sel_raw, total_chars);
                    if !sel.contains(&char_idx) {
                        continue;
                    }
                }
                let has_zoidium_shake = lookup_obj_prop_value(
                    g_obj,
                    &[
                        "shakeAmplitude",
                        "shakePeriod",
                        "shakePhase",
                        "shakeAxis",
                        "shakeDelayPerCharacter",
                        "shakeDelayOrder",
                        "shakeRandomSeed",
                    ],
                )
                .is_some();
                let p_amp = eval_obj_vec3(
                    g_obj,
                    &["positionAmplitude", "amplitude"],
                    Vec3::ZERO,
                    &g_env,
                );
                let r_amp = eval_obj_vec3(g_obj, &["rotationAmplitude"], Vec3::ZERO, &g_env);
                let s_amp = eval_obj_vec3(g_obj, &["scaleAmplitude"], Vec3::ZERO, &g_env);
                let has_legacy_vec_amp = p_amp.length_squared() > 1e-12
                    || r_amp.length_squared() > 1e-12
                    || s_amp.length_squared() > 1e-12;

                if has_zoidium_shake || !has_legacy_vec_amp {
                    let amp = eval_obj_f64(g_obj, &["shakeAmplitude"], 0.25, &g_env);
                    let period = eval_obj_f64(g_obj, &["shakePeriod"], 24.0, &g_env).max(0.1);
                    let phase = eval_obj_f64(g_obj, &["shakePhase"], 0.0, &g_env);
                    let delay = eval_obj_f64(
                        g_obj,
                        &["shakeDelayPerCharacter", "delayPerCharacter", "delay"],
                        0.0,
                        &g_env,
                    );
                    let delay_order =
                        eval_obj_str(g_obj, &["shakeDelayOrder", "delayOrder"], &g_env)
                            .or_else(|| {
                                Some(
                                    eval_obj_f64(
                                        g_obj,
                                        &["shakeDelayOrder", "delayOrder"],
                                        0.0,
                                        &g_env,
                                    )
                                    .round()
                                    .to_string(),
                                )
                            })
                            .unwrap_or_default();
                    let seed = eval_obj_f64(
                        g_obj,
                        &["shakeRandomSeed", "randomSeed", "seed"],
                        1.0,
                        &g_env,
                    );
                    let rank = text_plus_delay_rank(&delay_order, char_idx, total_chars, seed);
                    let ang = shake_angle(amp, period, env.clock_frame() - rank * delay + phase)
                        as f32
                        * strength;
                    let axis_vec =
                        lookup_obj_prop_value(g_obj, &["shakeAxis"]).map_or(Vec3::Z, |track| {
                            match eval_property_track(&track, &g_env) {
                                PropertyValue::Vec3(v) | PropertyValue::Color(v) => {
                                    let raw = Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32);
                                    if raw.length_squared() > 1e-12 {
                                        raw.normalize()
                                    } else {
                                        Vec3::Z
                                    }
                                }
                                PropertyValue::Text(s) => {
                                    match s.trim().to_ascii_lowercase().as_str() {
                                        "x" | "0" => Vec3::X,
                                        "y" | "1" => Vec3::Y,
                                        _ => Vec3::Z,
                                    }
                                }
                                other => match other.as_f64().map(|v| v.round() as i32) {
                                    Some(0) => Vec3::X,
                                    Some(1) => Vec3::Y,
                                    _ => Vec3::Z,
                                },
                            }
                        });
                    rot += axis_vec * ang;
                }
                if has_legacy_vec_amp {
                    let freq = eval_obj_f64(g_obj, &["frequency", "speed"], 4.0, &g_env);
                    let stagger = eval_obj_f64(g_obj, &["stagger", "phaseOffset"], 0.35, &g_env);
                    let period = (env.fps / freq.max(0.01)).max(1.0);
                    let ph = env.clock_frame() + char_idx as f64 * stagger * period;
                    let ax = shake_angle(1.0, period, ph);
                    let ay = shake_angle(1.0, period, ph + period * 0.27);
                    let az = shake_angle(1.0, period, ph + period * 0.53);
                    pos += Vec3::new(
                        p_amp.x * ax as f32,
                        p_amp.y * ay as f32,
                        p_amp.z * az as f32,
                    ) * strength;
                    rot += Vec3::new(
                        r_amp.x * ax as f32,
                        r_amp.y * ay as f32,
                        r_amp.z * az as f32,
                    ) * strength;
                    scale *= Vec3::ONE
                        + Vec3::new(
                            s_amp.x * ax as f32,
                            s_amp.y * ay as f32,
                            s_amp.z * az as f32,
                        ) * strength;
                }
            }
            TextPlus3DGroupKind::SelectedTransform => {
                let sel_raw = eval_obj_str(g_obj, &["characterNumbers", "characters"], &g_env)
                    .unwrap_or_else(|| "1".to_owned());
                let sel = parse_character_selection(&sel_raw, total_chars);
                if !sel.contains(&char_idx) {
                    continue;
                }
                let p_off = eval_obj_vec3(
                    g_obj,
                    &["charPosition", "positionOffset", "position"],
                    Vec3::ZERO,
                    &g_env,
                );
                let r_off = eval_obj_vec3(
                    g_obj,
                    &["charRotation", "rotationOffset", "rotation"],
                    Vec3::ZERO,
                    &g_env,
                );
                let s_off = eval_obj_vec3(
                    g_obj,
                    &["charScale", "scaleOffset", "scale"],
                    Vec3::ONE,
                    &g_env,
                );
                pos += p_off * strength;
                rot += r_off * strength;
                scale *= Vec3::ONE.lerp(s_off, strength.clamp(0.0, 1.0));
            }
            TextPlus3DGroupKind::RandomScatter => {
                let seed = eval_obj_f64(g_obj, &["seed", "randomSeed"], 1.0, &g_env);
                let u01 = |ch: i32| text_seeded_random(seed, char_idx as i32, ch) as f32;
                let has_minmax = lookup_obj_prop_value(
                    g_obj,
                    &[
                        "positionMin",
                        "positionMax",
                        "rotationMin",
                        "rotationMax",
                        "scaleMin",
                        "scaleMax",
                    ],
                )
                .is_some();
                if has_minmax {
                    let pmin = eval_obj_vec3(g_obj, &["positionMin"], Vec3::ZERO, &g_env);
                    let pmax = eval_obj_vec3(g_obj, &["positionMax"], Vec3::ZERO, &g_env);
                    let rmin = eval_obj_vec3(g_obj, &["rotationMin"], Vec3::ZERO, &g_env);
                    let rmax = eval_obj_vec3(g_obj, &["rotationMax"], Vec3::ZERO, &g_env);
                    let smin = eval_obj_vec3(g_obj, &["scaleMin"], Vec3::ONE, &g_env);
                    let smax = eval_obj_vec3(g_obj, &["scaleMax"], Vec3::ONE, &g_env);
                    pos += Vec3::new(
                        pmin.x + (pmax.x - pmin.x) * u01(0),
                        pmin.y + (pmax.y - pmin.y) * u01(1),
                        pmin.z + (pmax.z - pmin.z) * u01(2),
                    ) * strength;
                    rot += Vec3::new(
                        rmin.x + (rmax.x - rmin.x) * u01(3),
                        rmin.y + (rmax.y - rmin.y) * u01(4),
                        rmin.z + (rmax.z - rmin.z) * u01(5),
                    ) * strength;
                    let s_rand = Vec3::new(
                        smin.x + (smax.x - smin.x) * u01(6),
                        smin.y + (smax.y - smin.y) * u01(7),
                        smin.z + (smax.z - smin.z) * u01(8),
                    );
                    scale *= Vec3::ONE.lerp(s_rand, strength.clamp(0.0, 1.0));
                } else {
                    let p_amp = eval_obj_vec3(
                        g_obj,
                        &["positionRange", "position", "scatter"],
                        Vec3::ZERO,
                        &g_env,
                    );
                    let r_amp =
                        eval_obj_vec3(g_obj, &["rotationRange", "rotation"], Vec3::ZERO, &g_env);
                    let s_amp = eval_obj_vec3(g_obj, &["scaleRange", "scale"], Vec3::ZERO, &g_env);
                    let r = |ch: i32| u01(ch) * 2.0 - 1.0;
                    pos += Vec3::new(p_amp.x * r(0), p_amp.y * r(1), p_amp.z * r(2)) * strength;
                    rot += Vec3::new(r_amp.x * r(3), r_amp.y * r(4), r_amp.z * r(5)) * strength;
                    scale *= Vec3::ONE
                        + Vec3::new(s_amp.x * r(6), s_amp.y * r(7), s_amp.z * r(8)) * strength;
                }
            }
            TextPlus3DGroupKind::CharacterMaterial => {}
        }
    }
    (pos, rot, scale)
}

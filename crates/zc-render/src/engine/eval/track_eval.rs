use super::*;

pub(crate) fn eval_sequence_control_value(
    ctrl: &zc_project::SequenceControl,
    env: &EvalEnv<'_>,
) -> Result<ExprValue, ExprError> {
    let raw = eval_property_track_checked(&ctrl.track, env)?;
    let mut expr_val = property_value_to_expr(&raw);
    // P7 P0-2: Coerce Checkbox string values `"0"`/`"1"` to numeric `0.0`/`1.0`.
    if ctrl.kind == SequenceControlKind::Checkbox {
        expr_val = match expr_val {
            ExprValue::String(s) => ExprValue::Number(s.trim().parse::<f64>().unwrap_or(0.0)),
            ExprValue::Bool(b) => ExprValue::Number(if b { 1.0 } else { 0.0 }),
            other => other,
        };
    }
    Ok(expr_val)
}

pub(crate) fn evaluate_sequence_controls_into(
    sequence: &Sequence,
    frame: f64,
    fps: f64,
    project: &Project,
    plugins: &PluginRegistry,
    controls: &RefCell<BTreeMap<String, ExprValue>>,
    expr_stack: &RefCell<HashSet<String>>,
) {
    let empty_props = BTreeMap::new();
    for ctrl in &sequence.controls {
        if controls.borrow().contains_key(&ctrl.id) {
            continue;
        }
        let cycle_key = format!("ctrl:{}", ctrl.id);
        if !expr_stack.borrow_mut().insert(cycle_key.clone()) {
            continue;
        }
        let env = EvalEnv {
            frame,
            abs_frame: frame,
            time: frame / fps,
            fps,
            sequence_resolution: sequence.resolution,
            project,
            sequence,
            plugins,
            controls,
            parent_props: &empty_props,
            active_clip_id: None,
            active_layer_id: None,
            active_object_id: None,
            active_effect_id: None,
            active_property_id: Some(cycle_key.clone()),
            expr_stack,
            cut: [0.0; 2],
        };
        if let Ok(evaluated) = eval_sequence_control_value(ctrl, &env) {
            let mut map = controls.borrow_mut();
            map.insert(ctrl.id.clone(), evaluated.clone());
            map.insert(ctrl.name.clone(), evaluated);
        }
        expr_stack.borrow_mut().remove(&cycle_key);
    }
}

pub(crate) fn eval_property_track(track: &PropertyTrack, env: &EvalEnv<'_>) -> PropertyValue {
    match eval_property_track_checked(track, env) {
        Ok(val) => val,
        Err(_) => eval_track_base_only(track, env.frame),
    }
}

pub(crate) fn eval_property_track_checked(
    track: &PropertyTrack,
    env: &EvalEnv<'_>,
) -> Result<PropertyValue, ExprError> {
    let has_expr = track
        .expression
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());

    // P7 P0-7: When a grouped track has its own expression, compute raw keyframed base_value
    // without running child channel expressions. When it has NO expression, evaluate channels
    // with their own expressions!
    let base_value = if !track.channels.is_empty() {
        if has_expr {
            eval_track_base_only(track, env.frame)
        } else {
            eval_channel_tracks(track, env)
        }
    } else {
        eval_track_keyframes_only(track, env.frame)
    };

    if let Some(expr_src) = track.expression.as_deref()
        && !expr_src.trim().is_empty()
    {
        let config = if env.plugins.is_enabled("expressions-plus") {
            EvalConfig::expressions_plus()
        } else {
            EvalConfig::vanilla()
        };
        let self_prop_id = HandleId::new(
            env.active_property_id
                .clone()
                .unwrap_or_else(|| "thisProperty".to_owned()),
        );
        let ctx = EngineExprContext {
            env,
            track,
            base_value: &base_value,
            self_prop_id,
        };
        let source = env.plugins.with_expression_functions(expr_src);
        let outcome = zc_expr::eval_with_fallback(&source, &ctx, &config);
        if let Some(err) = outcome.error {
            if matches!(err, ExprError::CycleDetected(_)) {
                return Err(err);
            }
            debug!(expression = expr_src, error = %err, "expression fallback to base value");
            return Ok(base_value);
        }
        return Ok(coerce_expr_value(&outcome.value, &base_value));
    }

    Ok(base_value)
}

pub(crate) fn eval_track_base_only(track: &PropertyTrack, frame: f64) -> PropertyValue {
    if !track.channels.is_empty() {
        let mut comps = Vec::with_capacity(track.channels.len());
        for ch in &track.channels {
            comps.push(eval_track_keyframes_only(ch, frame).as_f64().unwrap_or(0.0));
        }
        return assemble_channel_value(&track.value, &comps);
    }
    eval_track_keyframes_only(track, frame)
}

pub(crate) fn assemble_channel_value(template: &PropertyValue, comps: &[f64]) -> PropertyValue {
    match (template, comps.len()) {
        (PropertyValue::Color(_), 3..) => PropertyValue::Color([comps[0], comps[1], comps[2]]),
        (PropertyValue::ColorRgba(_), 4..) => {
            PropertyValue::ColorRgba([comps[0], comps[1], comps[2], comps[3]])
        }
        (_, 2) => PropertyValue::Vec2([comps[0], comps[1]]),
        (_, 3) => PropertyValue::Vec3([comps[0], comps[1], comps[2]]),
        (_, 4..) => PropertyValue::Vec4([comps[0], comps[1], comps[2], comps[3]]),
        (_, 1) => PropertyValue::Number(comps[0]),
        _ => template.clone(),
    }
}

pub(crate) fn eval_channel_tracks(track: &PropertyTrack, env: &EvalEnv<'_>) -> PropertyValue {
    let mut comps = Vec::with_capacity(track.channels.len());
    for ch in &track.channels {
        comps.push(eval_f64(ch, env));
    }
    assemble_channel_value(&track.value, &comps)
}

/// Evaluates a clip's `time_curve` keyframes at `local_frame`, continuing linear clip `time`
/// across the frames removed by a split or trim (`cut = [head, tail]`), and falling back to
/// `(local_frame + cut[0]) / fps` when the track is an unconfigured zero placeholder
/// (`keyframes.is_empty() && expression.is_none() && value == 0.0`).
pub(crate) fn eval_clip_time_curve_raw(
    tc: &PropertyTrack,
    local_frame: f64,
    fps: f64,
    cut: [f64; 2],
) -> f64 {
    if let Some(t) = clip_time_across_cut(tc, local_frame, cut) {
        return t;
    }
    if tc.keyframes.is_empty()
        && tc.expression.is_none()
        && tc.value.as_f64().is_some_and(|v| v == 0.0)
    {
        return (local_frame + cut[0]) / fps.max(1.0);
    }
    eval_track_keyframes_only(tc, local_frame)
        .as_f64()
        .unwrap_or((local_frame + cut[0]) / fps.max(1.0))
}

/// Media time of a linear clip `time` outside the clip's endpoints, across the frames a split or
/// trim removed (`[head, tail]`), clamped at the original source bounds so time effects and video
/// materials keep reading across the cut.
pub(crate) fn clip_time_across_cut(
    tc: &PropertyTrack,
    local_frame: f64,
    [head, tail]: [f64; 2],
) -> Option<f64> {
    let [a, b] = tc.keyframes.as_slice() else {
        return None;
    };
    let linear = !tc.animated && tc.expression.is_none() && !b.is_bezier && b.easing_index <= 1;
    let head_reach = head.max(0.0);
    let tail_reach = tail.max(0.0);
    let before = local_frame < a.frame && head_reach > 0.0;
    let after = local_frame > b.frame && tail_reach > 0.0;
    if !linear || !(before || after) || b.frame <= a.frame {
        return None;
    }
    let clamped = local_frame.clamp(a.frame - head_reach, b.frame + tail_reach);
    let (from, to) = (a.value.as_f64()?, b.value.as_f64()?);
    Some(from + (to - from) * (clamped - a.frame) / (b.frame - a.frame))
}

/// Evaluates a clip's `time_curve` with full expression support, preserving linear
/// `time_env.time` for an unconfigured zero placeholder track and continuing linear clip `time`
/// across cut boundaries.
pub(crate) fn eval_clip_time_with_env(tc: &PropertyTrack, time_env: &EvalEnv<'_>) -> f64 {
    if let Some(t) = clip_time_across_cut(tc, time_env.frame, time_env.cut) {
        return t;
    }
    if tc.keyframes.is_empty()
        && tc.expression.is_none()
        && tc.value.as_f64().is_some_and(|v| v == 0.0)
    {
        return time_env.time;
    }
    eval_f64(tc, time_env)
}

pub(crate) fn eval_track_keyframes_only(track: &PropertyTrack, frame: f64) -> PropertyValue {
    // P7 P1-3: Whenever a track has multiple keyframes, evaluate the full keyframe curve
    // (matching CM3 `PZ.property.dynamic.keyframes.prototype.get`).
    let use_keyframes = !track.keyframes.is_empty()
        && (track.animated
            || track.static_behavior == ProjectStaticBehavior::Linear
            || track.keyframes.len() > 1);
    if !use_keyframes {
        return track.value.clone();
    }
    if track.keyframes.len() == 1 {
        return track.keyframes[0].value.clone();
    }

    // Fast path: keyframes are almost always sorted by frame; avoid Vec alloc + sort.
    let sorted_storage: Vec<&PropertyKeyframe>;
    let (k0, k1): (&PropertyKeyframe, &PropertyKeyframe) = if track
        .keyframes
        .is_sorted_by(|a, b| a.frame.total_cmp(&b.frame).is_le())
    {
        let kfs = &track.keyframes;
        if frame <= kfs[0].frame {
            return kfs[0].value.clone();
        }
        let last = &kfs[kfs.len() - 1];
        if frame >= last.frame {
            return last.value.clone();
        }
        let upper = kfs.partition_point(|kf| kf.frame <= frame);
        let seg_idx = upper.saturating_sub(1).min(kfs.len() - 2);
        (&kfs[seg_idx], &kfs[seg_idx + 1])
    } else {
        let mut sorted: Vec<&PropertyKeyframe> = track.keyframes.iter().collect();
        sorted.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        sorted_storage = sorted;
        if frame <= sorted_storage[0].frame {
            return sorted_storage[0].value.clone();
        }
        let last = sorted_storage[sorted_storage.len() - 1];
        if frame >= last.frame {
            return last.value.clone();
        }
        let upper = sorted_storage.partition_point(|kf| kf.frame <= frame);
        let seg_idx = upper.saturating_sub(1).min(sorted_storage.len() - 2);
        (sorted_storage[seg_idx], sorted_storage[seg_idx + 1])
    };
    let duration = k1.frame - k0.frame;
    if duration.abs() < 1e-9 {
        return k0.value.clone();
    }

    // P7 P1-2: Decode `k1.tween` directly. Hold (`(tween & 0xFF) == 0`) ALWAYS takes
    // precedence (never falling back to stale `easing_index` / `is_bezier`), and Bezier
    // strictly requires `(tween >> 8) == 1` matching CM3 / Easing+.
    let ease_idx = (k1.tween & 0xFF) as u8;
    if ease_idx == 0 {
        return k0.value.clone();
    }
    let is_bezier = (k1.tween >> 8) == 1;
    let (mode, easing) = if is_bezier {
        (InterpolationMode::Bezier, zc_anim::EasingKind::Linear)
    } else {
        InterpolationMode::from_cm3_tween_code(u16::from(ease_idx))
    };
    if mode == InterpolationMode::Discrete {
        return k0.value.clone();
    }

    let t = ((frame - k0.frame) / duration).clamp(0.0, 1.0);
    let eased = if mode == InterpolationMode::Interpolated {
        eval_easing(easing, t)
    } else {
        t
    };

    let interp_scalar = |v0: f64, v1: f64| -> f64 {
        if mode == InterpolationMode::Bezier {
            eval_segment_bezier(
                BezierSegment {
                    start_frame: k0.frame,
                    start_value: v0,
                    out_tangent: k0.control_points[1],
                    end_frame: k1.frame,
                    end_value: v1,
                    in_tangent: k1.control_points[0],
                },
                frame,
            )
        } else {
            v0 + (v1 - v0) * eased
        }
    };

    match (&k0.value, &k1.value) {
        (PropertyValue::Number(a), PropertyValue::Number(b)) => {
            PropertyValue::Number(interp_scalar(*a, *b))
        }
        (PropertyValue::Vec2(a), PropertyValue::Vec2(b)) => {
            PropertyValue::Vec2([interp_scalar(a[0], b[0]), interp_scalar(a[1], b[1])])
        }
        (PropertyValue::Vec3(a), PropertyValue::Vec3(b)) => PropertyValue::Vec3([
            interp_scalar(a[0], b[0]),
            interp_scalar(a[1], b[1]),
            interp_scalar(a[2], b[2]),
        ]),
        (PropertyValue::Color(a), PropertyValue::Color(b)) => PropertyValue::Color([
            interp_scalar(a[0], b[0]),
            interp_scalar(a[1], b[1]),
            interp_scalar(a[2], b[2]),
        ]),
        (PropertyValue::Vec4(a), PropertyValue::Vec4(b)) => PropertyValue::Vec4([
            interp_scalar(a[0], b[0]),
            interp_scalar(a[1], b[1]),
            interp_scalar(a[2], b[2]),
            interp_scalar(a[3], b[3]),
        ]),
        (PropertyValue::ColorRgba(a), PropertyValue::ColorRgba(b)) => PropertyValue::ColorRgba([
            interp_scalar(a[0], b[0]),
            interp_scalar(a[1], b[1]),
            interp_scalar(a[2], b[2]),
            interp_scalar(a[3], b[3]),
        ]),
        _ => k0.value.clone(),
    }
}

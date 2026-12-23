//! Moves the keyframes a project stores outside the session model (layer payloads, masks and
//! other per-layer side tables) together with their clip when it is cut or rate-stretched, and
//! rescales sequence timing when the project frame rate changes.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use zc_project::{
    EffectInstance, EffectKind, Layer, LayerKind, Object3D, Object3DKind, PropertyTrack,
    PropertyValue, Sequence, clip_cut, set_clip_cut,
};

/// ExpressText+ frame-duration parameter names matching Zoidium `core/sequence-timing.js`.
const EXPRESS_DURATION_KEYS: &[&str] = &[
    "shakeDelay",
    "plainDelay",
    "randomDelay",
    "formulaDelay",
    "splineDelay",
    "orbitDelay",
    "repeaterDelay",
    "repeaterLag",
    "twistDelay",
    "wrapDelay",
    "voronoiDelay",
];

/// Text+ frame-duration parameter names matching Zoidium `core/sequence-timing.js`.
const TEXT_PLUS_DURATION_KEYS: &[&str] = &["delayPerCharacter", "shakeDelayPerCharacter"];

/// Maps every keyframe in `item` from `frame` to `frame * scale + shift`.
pub(crate) fn retime<T: Serialize + DeserializeOwned>(item: &mut T, (scale, shift): (f64, f64)) {
    if let Ok(retimed) = try_retime(item, scale, shift) {
        *item = retimed;
    }
}

fn try_retime<T: Serialize + DeserializeOwned>(
    item: &T,
    scale: f64,
    shift: f64,
) -> serde_json::Result<T> {
    let mut value = serde_json::to_value(item)?;
    retime_value(&mut value, scale, shift);
    serde_json::from_value(value)
}

/// Rescales every frame-indexed timing value in `seq` by `ratio = new_fps / old_fps` so edit
/// durations, keyframes, markers, cuts, and frame-based delays keep their timing in seconds.
pub(crate) fn rescale_sequence_timing(
    seq: &mut Sequence,
    new_fps: u32,
    exact_fps: Option<f64>,
    ratio: f64,
) -> Result<(), crate::SessionError> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err(crate::SessionError::InvalidArgument(
            "frame-rate conversion is outside the supported timing range".to_owned(),
        ));
    }
    seq.fps = new_fps.clamp(1, 240);
    seq.exact_fps = exact_fps;
    if (ratio - 1.0).abs() < 1e-12 {
        return Ok(());
    }

    // 1. Rescale all typed and plugin JSON keyframes (and Bezier X handles) across the sequence.
    *seq = try_retime(seq, ratio, 0.0).map_err(|error| {
        crate::SessionError::InvalidArgument(format!("could not rescale keyframes: {error}"))
    })?;

    // 2. Rescale sequence length, markers, and Precomp+ frame offsets.
    seq.length_frames *= ratio;
    for marker in &mut seq.markers {
        marker.frame *= ratio;
    }
    for offset in seq.precomp_offsets.values_mut() {
        *offset *= ratio;
    }

    // 3. Rescale clip boundaries with exact adjacent-edge reuse and scale clip cut offsets.
    for vt in &mut seq.video_tracks {
        rescale_clips(
            &mut vt.clips,
            ratio,
            |c| (c.start, c.length),
            |c, start, length| {
                c.start = start;
                c.length = length;
            },
            |c, r| {
                let [head, tail] = clip_cut(&c.preserved);
                set_clip_cut(&mut c.preserved, [head * r, tail * r]);
            },
        );
        for clip in &mut vt.clips {
            scale_layer_frame_durations(&mut clip.layer, ratio);
            reset_unused_time_handles(&mut clip.time_curve, clip.length);
        }
    }
    for at in &mut seq.audio_tracks {
        rescale_clips(
            &mut at.clips,
            ratio,
            |c| (c.start, c.length),
            |c, start, length| {
                c.start = start;
                c.length = length;
            },
            |c, r| {
                let [head, tail] = clip_cut(&c.preserved);
                set_clip_cut(&mut c.preserved, [head * r, tail * r]);
            },
        );
    }

    for clip in seq.audio_tracks.iter_mut().flat_map(|t| &mut t.clips) {
        reset_unused_time_handles(&mut clip.time_curve, clip.length);
    }

    // 4. Rescale frame-duration properties in camera-layer side tables.
    for objects in seq.camera_layer_objects.values_mut() {
        for obj in objects {
            scale_object_frame_durations(obj, ratio);
        }
    }
    zc_project::validate_finite_floats(seq).map_err(|error| {
        crate::SessionError::InvalidArgument(format!("could not rescale timing: {error}"))
    })
}

/// The Bezier handles of a plain time ramp have no effect and are not part of the document. They
/// stay at their defaults, so that a composition does not change when it is opened.
fn reset_unused_time_handles(time_curve: &mut PropertyTrack, length: f64) {
    if crate::sync_from_project::is_plain_time_ramp(time_curve, length) {
        for key in &mut time_curve.keyframes {
            key.control_points =
                zc_project::PropertyKeyframe::linear(key.frame, key.value.clone()).control_points;
        }
    }
}

#[inline]
fn canonical_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

fn rescale_clips<T>(
    clips: &mut [T],
    ratio: f64,
    get_span: impl Fn(&T) -> (f64, f64),
    set_span: impl Fn(&mut T, f64, f64),
    scale_cut: impl Fn(&mut T, f64),
) {
    let mut order: Vec<usize> = (0..clips.len()).collect();
    order.sort_by(|&a, &b| get_span(&clips[a]).0.total_cmp(&get_span(&clips[b]).0));
    let mut boundaries: HashMap<u64, f64> = HashMap::new();
    for idx in order {
        let (old_start, old_len) = get_span(&clips[idx]);
        let old_end = old_start + old_len;
        // Reuse the exact scaled end of an adjacent clip (including the last ULP) so
        // touching or split clips never open a gap or overlap after an FPS change.
        let start = boundaries
            .get(&canonical_f64_bits(old_start))
            .copied()
            .unwrap_or(old_start * ratio);
        let length = (old_end * ratio - start).max(0.0);
        boundaries.insert(canonical_f64_bits(old_end), start + length);
        set_span(&mut clips[idx], start, length);
        scale_cut(&mut clips[idx], ratio);
    }
}

fn scale_duration_track_values(track: &mut PropertyTrack, ratio: f64) {
    if let PropertyValue::Number(v) = &mut track.value {
        *v *= ratio;
    }
    for kf in &mut track.keyframes {
        if let PropertyValue::Number(v) = &mut kf.value {
            *v *= ratio;
        }
        kf.control_points[0][1] *= ratio;
        kf.control_points[1][1] *= ratio;
    }
    for ch in &mut track.channels {
        scale_duration_track_values(ch, ratio);
    }
}

fn scale_json_duration_entry(val: &mut Value, ratio: f64) {
    match val {
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                *val = json!(f * ratio);
            }
        }
        Value::Object(map) => {
            if let Some(v) = map.get("value").and_then(Value::as_f64) {
                map.insert("value".to_owned(), json!(v * ratio));
            }
            if let Some(kfs) = map.get_mut("keyframes").and_then(Value::as_array_mut) {
                for kf in kfs {
                    let Some(ko) = kf.as_object_mut() else {
                        continue;
                    };
                    if let Some(v) = ko.get("value").and_then(Value::as_f64) {
                        ko.insert("value".to_owned(), json!(v * ratio));
                    }
                    for cp_name in ["control_points", "controlPoints"] {
                        if let Some(handles) = ko.get_mut(cp_name).and_then(Value::as_array_mut) {
                            for h in handles {
                                if let Some(y) = h.get_mut(1)
                                    && let Some(yv) = y.as_f64()
                                {
                                    *y = json!(yv * ratio);
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

fn scale_json_duration_keys_recursive(val: &mut Value, keys: &[&str], ratio: f64) {
    match val {
        Value::Array(items) => {
            for item in items {
                scale_json_duration_keys_recursive(item, keys, ratio);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if keys.contains(&k.as_str()) {
                    scale_json_duration_entry(v, ratio);
                } else {
                    scale_json_duration_keys_recursive(v, keys, ratio);
                }
            }
        }
        _ => {}
    }
}

fn scale_echo_time_offset_params(
    id: &str,
    params: &mut BTreeMap<String, PropertyTrack>,
    ratio: f64,
) {
    let lower = id.to_ascii_lowercase();
    if lower == "echo" || lower == "echo-legacy" {
        if let Some(delay) = params.get_mut("delay") {
            scale_duration_track_values(delay, ratio);
        }
    } else if lower == "timeoffset" {
        let is_seconds = params.get("units").is_some_and(|u| match &u.value {
            PropertyValue::Option(1) => true,
            PropertyValue::Number(n) => (*n - 1.0).abs() < 1e-6,
            PropertyValue::Text(s) => {
                s.eq_ignore_ascii_case("seconds") || s.eq_ignore_ascii_case("sec")
            }
            _ => false,
        });
        if !is_seconds && let Some(offset) = params.get_mut("offset") {
            scale_duration_track_values(offset, ratio);
        }
    }
}

fn scale_effect_frame_durations(fx: &mut EffectInstance, ratio: f64) {
    match &mut fx.kind {
        EffectKind::Standard(id) => {
            scale_echo_time_offset_params(id.as_str(), &mut fx.params, ratio);
        }
        EffectKind::Plugin { effect_id, .. } => {
            scale_echo_time_offset_params(effect_id.as_str(), &mut fx.params, ratio);
        }
        EffectKind::EffectGroup { children, .. } => {
            for child in children {
                scale_effect_frame_durations(child, ratio);
            }
        }
        EffectKind::CustomShader { .. } => {}
    }
}

fn scale_object_frame_durations(obj: &mut Object3D, ratio: f64) {
    let is_text_plus_or_express = obj
        .preserved
        .get("type")
        .or_else(|| obj.preserved.get("pluginType"))
        .and_then(Value::as_str)
        .is_some_and(|t| {
            t.starts_with("zoidium:text-plus/") || t.starts_with("zoidium:expresstext-plus/")
        });
    if is_text_plus_or_express {
        for v in obj.preserved.values_mut() {
            scale_json_duration_keys_recursive(v, TEXT_PLUS_DURATION_KEYS, ratio);
            scale_json_duration_keys_recursive(v, EXPRESS_DURATION_KEYS, ratio);
        }
    }
    if let Object3DKind::Group {
        custom_properties,
        children,
        ..
    } = &mut obj.kind
    {
        for cp in custom_properties {
            let key = cp
                .metadata
                .get("effectorKey")
                .and_then(Value::as_str)
                .unwrap_or(&cp.name);
            if EXPRESS_DURATION_KEYS.contains(&key)
                || (is_text_plus_or_express && TEXT_PLUS_DURATION_KEYS.contains(&key))
            {
                scale_duration_track_values(&mut cp.track, ratio);
            }
        }
        for child in children {
            scale_object_frame_durations(child, ratio);
        }
    }
}

fn scale_layer_frame_durations(layer: &mut Layer, ratio: f64) {
    for fx in &mut layer.effects {
        scale_effect_frame_durations(fx, ratio);
    }
    if matches!(layer.kind, LayerKind::PrecompRef { .. })
        && let Some(off) = layer.preserved.get_mut("offset")
    {
        scale_json_duration_entry(off, ratio);
    }
    if matches!(layer.kind, LayerKind::Text2D { .. }) {
        for key in ["zoidiumTextPlus2D", "textPlus"] {
            if let Some(tp) = layer.preserved.get_mut(key) {
                scale_json_duration_keys_recursive(tp, TEXT_PLUS_DURATION_KEYS, ratio);
            }
        }
    }
    match &mut layer.kind {
        LayerKind::Composite { layers } => {
            for child in layers {
                scale_layer_frame_durations(child, ratio);
            }
        }
        LayerKind::Scene3D { objects, .. } => {
            for obj in objects {
                scale_object_frame_durations(obj, ratio);
            }
        }
        _ => {}
    }
}

/// Typed tracks and plugin payloads both keep their keys in `keyframes: [{ frame, .. }]`.
fn retime_value(value: &mut Value, scale: f64, shift: f64) {
    match value {
        Value::Array(items) => {
            for item in items {
                retime_value(item, scale, shift);
            }
        }
        Value::Object(map) => {
            for (name, child) in map {
                match child {
                    Value::Array(keys) if name == "keyframes" => {
                        for key in keys {
                            retime_key(key, scale, shift);
                        }
                    }
                    _ => retime_value(child, scale, shift),
                }
            }
        }
        _ => {}
    }
}

fn retime_key(key: &mut Value, scale: f64, shift: f64) {
    let Some(key) = key.as_object_mut() else {
        return;
    };
    let Some(frame) = key.get("frame").and_then(Value::as_f64) else {
        return;
    };
    key.insert("frame".to_owned(), json!(frame * scale + shift));
    if (scale - 1.0).abs() < 1e-12 {
        return;
    }
    // Bezier handle X offsets are frames too.
    for name in ["control_points", "controlPoints"] {
        let Some(handles) = key.get_mut(name).and_then(Value::as_array_mut) else {
            continue;
        };
        for handle in handles {
            if let Some(x) = handle.get_mut(0)
                && let Some(frames) = x.as_f64()
            {
                *x = json!(frames * scale);
            }
        }
    }
}

// Leave room for conversion from seconds at the largest supported frame rate.
pub(crate) fn validate_clip_span(start: f64, length: f64) -> Result<(), crate::SessionError> {
    let end = start + length;
    if start >= 0.0 && length > 0.0 && end > start && (end * 240.0).is_finite() {
        Ok(())
    } else {
        Err(crate::SessionError::InvalidArgument(
            "clip span is outside the supported timing range".to_owned(),
        ))
    }
}

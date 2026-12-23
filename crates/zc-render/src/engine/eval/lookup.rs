use super::*;

pub(crate) fn lookup_layer_property_track<'a>(
    layer: &'a Layer,
    name: &str,
) -> Option<&'a PropertyTrack> {
    let key = name.trim().to_ascii_lowercase();
    match key.as_str() {
        "position" | "pos" => Some(&layer.position),
        "scale" => Some(&layer.scale),
        "rotation" | "rot" => Some(&layer.rotation),
        "anchor" | "anchorpoint" | "anchor point" => Some(&layer.anchor),
        "opacity" => Some(&layer.opacity),
        _ => None,
    }
}

pub(crate) fn lookup_object_property_track<'a>(
    obj: &'a Object3D,
    name: &str,
) -> Option<&'a PropertyTrack> {
    let key = name.trim().to_ascii_lowercase();
    match key.as_str() {
        "position" | "pos" => return Some(&obj.position),
        "rotation" | "rot" => return Some(&obj.rotation),
        "scale" => return Some(&obj.scale),
        "enabled" | "visible" => return Some(&obj.enabled),
        _ => {}
    }
    match &obj.kind {
        Object3DKind::Camera(cam) => match key.as_str() {
            "fov" => Some(&cam.fov),
            "zoom" => Some(&cam.zoom),
            "shakeamplitude" | "shake amplitude" => Some(&cam.shake_amplitude),
            "shakespeed" | "shake speed" => Some(&cam.shake_speed),
            _ => None,
        },
        Object3DKind::Light(light) => match key.as_str() {
            "color" => Some(&light.color),
            "groundcolor" | "ground color" => Some(&light.ground_color),
            "target" => Some(&light.target),
            "intensity" => Some(&light.intensity),
            "angle" => Some(&light.angle),
            _ => None,
        },
        Object3DKind::Group {
            custom_properties, ..
        } => custom_properties
            .iter()
            .find(|cp| cp.name == name || cp.name.eq_ignore_ascii_case(name))
            .map(|cp| &cp.track),
        Object3DKind::Particles(p) => (key == "time").then_some(&p.time),
        Object3DKind::Model(m) => m.model_properties.get(name).or_else(|| {
            m.model_properties
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        }),
        _ => None,
    }
}

pub(crate) fn lookup_effect_property_track<'a>(
    fx: &'a EffectInstance,
    name: &str,
) -> Option<&'a PropertyTrack> {
    if name.eq_ignore_ascii_case("enabled") {
        return Some(&fx.enabled);
    }
    if let Some(t) = fx.params.get(name) {
        return Some(t);
    }
    if let Some((_, t)) = fx.params.iter().find(|(k, _)| {
        k.eq_ignore_ascii_case(name) || fix_property_name(k).eq_ignore_ascii_case(name)
    }) {
        return Some(t);
    }
    match &fx.kind {
        EffectKind::EffectGroup {
            custom_properties, ..
        }
        | EffectKind::CustomShader {
            custom_properties, ..
        } => custom_properties
            .iter()
            .find(|cp| {
                cp.name == name
                    || cp.name.eq_ignore_ascii_case(name)
                    || fix_property_name(&cp.name).eq_ignore_ascii_case(name)
            })
            .map(|cp| &cp.track),
        _ => None,
    }
}

pub(crate) fn sorted_unique_key_frames(track: &PropertyTrack) -> Vec<f64> {
    let mut frames: Vec<f64> = if !track.channels.is_empty() {
        track
            .channels
            .iter()
            .flat_map(|ch| ch.keyframes.iter().map(|k| k.frame))
            .collect()
    } else {
        track.keyframes.iter().map(|k| k.frame).collect()
    };
    frames.sort_by(f64::total_cmp);
    let mut dedup: Vec<f64> = Vec::with_capacity(frames.len());
    for f in frames {
        if dedup.last().is_none_or(|&prev| (f - prev).abs() > 1e-9) {
            dedup.push(f);
        }
    }
    dedup
}

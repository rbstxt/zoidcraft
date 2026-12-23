use super::*;

pub(crate) fn shift_property_track(track: &mut PropertyTrack, delta: f64) {
    for kf in &mut track.keyframes {
        kf.frame += delta;
    }
    for ch in &mut track.channels {
        shift_property_track(ch, delta);
    }
}

pub(crate) fn shift_json_keyframes(val: &mut Value, delta: f64) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                shift_json_keyframes(item, delta);
            }
        }
        Value::Object(map) => {
            if let Some(kfs) = map.get_mut("keyframes").and_then(Value::as_array_mut) {
                for kf in kfs {
                    if let Some(kf_obj) = kf.as_object_mut() {
                        if let Some(f) = kf_obj.get("frame").and_then(value_as_f64) {
                            kf_obj.insert("frame".to_owned(), Value::from(f + delta));
                        } else if let Some(f) = kf_obj.get("t").and_then(value_as_f64) {
                            kf_obj.insert("t".to_owned(), Value::from(f + delta));
                        } else if let Some(f) = kf_obj.get("f").and_then(value_as_f64) {
                            kf_obj.insert("f".to_owned(), Value::from(f + delta));
                        }
                    }
                }
            }
            for (k, v) in map.iter_mut() {
                if k != "keyframes" {
                    shift_json_keyframes(v, delta);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn shift_custom_properties(props: &mut [CustomProperty], delta: f64) {
    for cp in props {
        shift_property_track(&mut cp.track, delta);
    }
}

pub(crate) fn shift_material(mat: &mut MaterialSpec, delta: f64) {
    match mat {
        MaterialSpec::SingleColor { color, .. } => shift_property_track(color, delta),
        MaterialSpec::Texture(m) => {
            shift_property_track(&mut m.repeat, delta);
            shift_property_track(&mut m.offset, delta);
            shift_property_track(&mut m.center, delta);
            shift_property_track(&mut m.rotation, delta);
        }
        MaterialSpec::Video(m) => {
            shift_property_track(&mut m.color, delta);
            shift_property_track(&mut m.opacity, delta);
        }
        MaterialSpec::CustomPbr(m) => {
            shift_property_track(&mut m.color, delta);
            shift_property_track(&mut m.emissive, delta);
            shift_property_track(&mut m.roughness, delta);
            shift_property_track(&mut m.metalness, delta);
            shift_property_track(&mut m.opacity, delta);
            shift_property_track(&mut m.repeat, delta);
            shift_property_track(&mut m.offset, delta);
            shift_property_track(&mut m.center, delta);
            shift_property_track(&mut m.rotation, delta);
        }
        MaterialSpec::CustomShader {
            custom_properties, ..
        } => shift_custom_properties(custom_properties, delta),
        MaterialSpec::PbrPlus(m) => {
            shift_property_track(&mut m.base_color, delta);
            shift_property_track(&mut m.emissive, delta);
            shift_property_track(&mut m.emissive_intensity, delta);
            shift_property_track(&mut m.roughness, delta);
            shift_property_track(&mut m.metalness, delta);
            shift_property_track(&mut m.opacity, delta);
            shift_property_track(&mut m.repeat, delta);
            shift_property_track(&mut m.offset, delta);
            shift_property_track(&mut m.center, delta);
            shift_property_track(&mut m.rotation, delta);
            if let Some(t) = m.normal_scale_track.as_mut() {
                shift_property_track(t, delta);
            }
            if let Some(t) = m.reflection_intensity_track.as_mut() {
                shift_property_track(t, delta);
            }
            for v in m.preserved.values_mut() {
                shift_json_keyframes(v, delta);
            }
        }
        MaterialSpec::Matcap(m) => {
            shift_property_track(&mut m.color, delta);
            shift_property_track(&mut m.brightness, delta);
            shift_property_track(&mut m.opacity, delta);
        }
        MaterialSpec::ImagePlus(m) => {
            shift_property_track(&mut m.opacity, delta);
            shift_property_track(&mut m.repeat, delta);
            shift_property_track(&mut m.offset, delta);
            shift_property_track(&mut m.center, delta);
            shift_property_track(&mut m.rotation, delta);
        }
        MaterialSpec::NodeMaterial { graph, .. } => shift_json_keyframes(graph, delta),
        MaterialSpec::Unknown { payload, .. } => shift_json_keyframes(payload, delta),
    }
}

pub(crate) fn shift_camera_data(cam: &mut CameraData, delta: f64) {
    shift_property_track(&mut cam.fov, delta);
    shift_property_track(&mut cam.zoom, delta);
    shift_property_track(&mut cam.focal_length, delta);
    shift_property_track(&mut cam.film_offset_x, delta);
    shift_property_track(&mut cam.film_offset_y, delta);
    shift_property_track(&mut cam.shake_amplitude, delta);
    shift_property_track(&mut cam.shake_speed, delta);
    if let Some(dof) = cam.dof.as_mut() {
        if let Some(t) = dof.enabled_track.as_mut() {
            shift_property_track(t, delta);
        }
        shift_property_track(&mut dof.focus_distance, delta);
        shift_property_track(&mut dof.aperture, delta);
        shift_property_track(&mut dof.focus_area_width, delta);
        shift_property_track(&mut dof.near_blur, delta);
        shift_property_track(&mut dof.far_blur, delta);
    }
    if let Some(vib) = cam.vibrate.as_mut() {
        shift_property_track(&mut vib.position_amplitude, delta);
        shift_property_track(&mut vib.rotation_amplitude, delta);
        shift_property_track(&mut vib.frequency, delta);
        shift_property_track(&mut vib.position_frequency, delta);
        shift_property_track(&mut vib.rotation_frequency, delta);
    }
    if let Some(mb) = cam.motion_blur.as_mut() {
        shift_property_track(&mut mb.shutter, delta);
    }
}

pub(crate) fn shift_object_3d(obj: &mut Object3D, delta: f64) {
    shift_property_track(&mut obj.enabled, delta);
    shift_property_track(&mut obj.position, delta);
    shift_property_track(&mut obj.rotation, delta);
    shift_property_track(&mut obj.scale, delta);
    if let Some(mat) = obj.material.as_mut() {
        shift_material(mat, delta);
    }
    for mat in obj.material_slots.values_mut() {
        shift_material(mat, delta);
    }
    if let Some(track_to) = obj.constraints.track_to.as_mut() {
        shift_property_track(&mut track_to.influence, delta);
    }
    if let Some(follow) = obj.constraints.follow.as_mut() {
        shift_property_track(&mut follow.position_offset, delta);
        shift_property_track(&mut follow.rotation_offset, delta);
        shift_property_track(&mut follow.scale_offset, delta);
    }
    match &mut obj.kind {
        Object3DKind::Group {
            custom_properties,
            children,
            ..
        } => {
            shift_custom_properties(custom_properties, delta);
            for child in children {
                shift_object_3d(child, delta);
            }
        }
        Object3DKind::Text3D(t) => {
            shift_property_track(&mut t.character_index_offset, delta);
            shift_property_track(&mut t.character_count_override, delta);
        }
        Object3DKind::Light(l) => {
            shift_property_track(&mut l.color, delta);
            shift_property_track(&mut l.ground_color, delta);
            shift_property_track(&mut l.target, delta);
            shift_property_track(&mut l.intensity, delta);
            shift_property_track(&mut l.angle, delta);
        }
        Object3DKind::Camera(cam) => shift_camera_data(cam, delta),
        Object3DKind::Particles(p) => shift_property_track(&mut p.time, delta),
        Object3DKind::Model(m) => {
            for track in m.model_properties.values_mut() {
                shift_property_track(track, delta);
            }
        }
        Object3DKind::Dummy { payload, .. } => shift_json_keyframes(payload, delta),
        Object3DKind::Shape3D(_) => {}
    }
    for v in obj.preserved.values_mut() {
        shift_json_keyframes(v, delta);
    }
}

pub(crate) fn shift_shape_2d(node: &mut Shape2DNode, delta: f64) {
    shift_property_track(&mut node.position, delta);
    shift_property_track(&mut node.rotation, delta);
    shift_property_track(&mut node.scale, delta);
    for op in &mut node.operations {
        match op {
            DrawOp::Fill { color } => shift_property_track(color, delta),
            DrawOp::Stroke {
                color,
                size,
                opacity,
            } => {
                shift_property_track(color, delta);
                shift_property_track(size, delta);
                shift_property_track(opacity, delta);
            }
        }
    }
    if let Shape2DKind::Group { children } = &mut node.kind {
        for child in children {
            shift_shape_2d(child, delta);
        }
    }
}

pub(crate) fn shift_effect(fx: &mut EffectInstance, delta: f64) {
    shift_property_track(&mut fx.enabled, delta);
    for track in fx.params.values_mut() {
        shift_property_track(track, delta);
    }
    match &mut fx.kind {
        EffectKind::CustomShader {
            custom_properties, ..
        } => shift_custom_properties(custom_properties, delta),
        EffectKind::EffectGroup {
            custom_properties,
            children,
        } => {
            shift_custom_properties(custom_properties, delta);
            for child in children {
                shift_effect(child, delta);
            }
        }
        EffectKind::Standard(_) | EffectKind::Plugin { .. } => {}
    }
}

pub(crate) fn shift_layer(layer: &mut Layer, delta: f64, side_tables: &mut SequenceSideTables) {
    shift_property_track(&mut layer.position, delta);
    shift_property_track(&mut layer.scale, delta);
    shift_property_track(&mut layer.rotation, delta);
    shift_property_track(&mut layer.anchor, delta);
    shift_property_track(&mut layer.opacity, delta);
    for fx in &mut layer.effects {
        shift_effect(fx, delta);
    }
    if let Some(masks) = side_tables.layer_masks.get_mut(&layer.id) {
        for mask in masks {
            shift_property_track(&mut mask.path, delta);
        }
    }
    if let Some(cam_objs) = side_tables.camera_layer_objects.get_mut(&layer.id) {
        for obj in cam_objs {
            shift_object_3d(obj, delta);
        }
    }
    if let Some(backdrop) = side_tables.scene_backdrops.get_mut(&layer.id) {
        shift_property_track(&mut backdrop.opacity, delta);
    }
    if let Some(p3d) = side_tables.layer_3d_props.get_mut(&layer.id) {
        shift_property_track(&mut p3d.depth, delta);
        shift_property_track(&mut p3d.rotation_x, delta);
        shift_property_track(&mut p3d.rotation_y, delta);
        shift_property_track(&mut p3d.motion_blur_amount, delta);
    }
    if let Some(tp2d) = layer.preserved.get_mut("zoidiumTextPlus2D") {
        shift_json_keyframes(tp2d, delta);
    }
    match &mut layer.kind {
        LayerKind::Composite { layers } => {
            for child in layers {
                shift_layer(child, delta, side_tables);
            }
        }
        LayerKind::Scene3D { objects, .. } => {
            for obj in objects {
                shift_object_3d(obj, delta);
            }
        }
        LayerKind::Shape2D { shapes }
        | LayerKind::Text2D { shapes, .. }
        | LayerKind::PresetShape2D { shapes, .. } => {
            for shape in shapes {
                shift_shape_2d(shape, delta);
            }
        }
        LayerKind::CameraLayer { camera } => shift_camera_data(camera, delta),
        LayerKind::Plugin { payload, .. } => shift_json_keyframes(payload, delta),
        LayerKind::Video { .. }
        | LayerKind::Adjustment
        | LayerKind::Image { .. }
        | LayerKind::Generator
        | LayerKind::PrecompRef { .. } => {}
    }
}

pub(crate) fn shift_audio_clip_data(audio: &mut AudioClipData, delta: f64) {
    shift_property_track(&mut audio.volume, delta);
    shift_property_track(&mut audio.pan, delta);
}

//! Boundary normalization for project documents loaded from disk.
//!
//! Runtime code assumes numeric project data is finite and structural timeline
//! lengths are positive. Importers can accept malformed or extreme values, but
//! every load path funnels through this module once before the project reaches
//! the editing/rendering runtime.

use crate::model::{
    CameraData, CameraDofParams, CameraMotionBlurParams, CameraShakeParams, CameraVibrateParams,
    CustomProperty, DrawOp, EffectInstance, EffectKind, FollowConstraint, GradientStop, Layer,
    LayerKind, LayerMask, LightData, MaterialSpec, ModelData, Object3D, Object3DKind,
    ObjectConstraints, ParticlesData, Project, PropertyKeyframe, PropertyTrack, PropertyValue,
    Sequence, SequenceControl, Shape2DKind, Shape2DNode, Shape3DKind, Text3DData,
    TrackToConstraint,
};

fn finite(value: &mut f64, fallback: f64) {
    if !value.is_finite() {
        *value = fallback;
    }
}

fn finite32(value: &mut f32, fallback: f32) {
    if !value.is_finite() {
        *value = fallback;
    }
}

fn finite_array<const N: usize>(values: &mut [f64; N], fallback: f64) {
    for value in values {
        finite(value, fallback);
    }
}

fn positive(value: &mut f64, fallback: f64) {
    if !value.is_finite() || *value <= 0.0 {
        *value = fallback;
    }
}

fn nonnegative(value: &mut f64, fallback: f64) {
    if !value.is_finite() || *value < 0.0 {
        *value = fallback;
    }
}

fn sanitize_gradient_stop(stop: &mut GradientStop) {
    finite(&mut stop.position, 0.0);
}

fn sanitize_property_value(value: &mut PropertyValue) {
    match value {
        PropertyValue::Number(v) => finite(v, 0.0),
        PropertyValue::Vec2(v) => finite_array(v, 0.0),
        PropertyValue::Vec3(v) => finite_array(v, 0.0),
        PropertyValue::Vec4(v) => finite_array(v, 0.0),
        PropertyValue::Color(v) => finite_array(v, 1.0),
        PropertyValue::ColorRgba(v) => finite_array(v, 1.0),
        PropertyValue::Gradient(stops) => {
            for stop in stops {
                sanitize_gradient_stop(stop);
            }
        }
        PropertyValue::Option(_)
        | PropertyValue::Text(_)
        | PropertyValue::List(_)
        | PropertyValue::Asset(_)
        | PropertyValue::Shader(_)
        | PropertyValue::Curve(_)
        | PropertyValue::Bool(_)
        | PropertyValue::Json(_) => {}
    }
}

fn sanitize_keyframe(keyframe: &mut PropertyKeyframe) {
    finite(&mut keyframe.frame, 0.0);
    sanitize_property_value(&mut keyframe.value);
    for point in &mut keyframe.control_points {
        finite_array(point, 0.0);
    }
}

fn sanitize_track(track: &mut PropertyTrack) {
    sanitize_property_value(&mut track.value);
    for keyframe in &mut track.keyframes {
        sanitize_keyframe(keyframe);
    }
    for channel in &mut track.channels {
        sanitize_track(channel);
    }
}

fn sanitize_custom_property(property: &mut CustomProperty) {
    sanitize_track(&mut property.track);
}

fn sanitize_camera_motion_blur(params: &mut CameraMotionBlurParams) {
    sanitize_track(&mut params.shutter);
}

fn sanitize_sequence_control(control: &mut SequenceControl) {
    sanitize_track(&mut control.track);
}

fn sanitize_layer_mask(mask: &mut LayerMask) {
    finite(&mut mask.feather, 0.0);
    finite(&mut mask.expansion, 0.0);
    finite(&mut mask.opacity, 1.0);
}

fn sanitize_sequence(sequence: &mut Sequence) {
    if sequence.fps == 0 {
        sequence.fps = 30;
    }
    sequence.fps = sequence.fps.clamp(1, 240);
    if sequence
        .exact_fps
        .is_some_and(|fps| !fps.is_finite() || fps <= 0.0)
    {
        sequence.exact_fps = None;
    }
    for channel in &mut sequence.background_color {
        finite32(channel, 0.0);
    }
    if !sequence.background_color[3].is_finite() {
        sequence.background_color[3] = 1.0;
    }
    sanitize_track(&mut sequence.motion_blur.samples);
    sanitize_track(&mut sequence.motion_blur.shutter);
    sanitize_track(&mut sequence.motion_blur.track_frame);
    sanitize_track(&mut sequence.motion_blur.sensitivity);

    for marker in &mut sequence.markers {
        finite(&mut marker.frame, 0.0);
    }
    for control in &mut sequence.controls {
        sanitize_sequence_control(control);
    }

    for track in &mut sequence.video_tracks {
        for clip in &mut track.clips {
            finite(&mut clip.start, 0.0);
            positive(&mut clip.length, 1.0);
            sanitize_track(&mut clip.time_curve);
            sanitize_layer(&mut clip.layer);
        }
    }
    for track in &mut sequence.audio_tracks {
        for clip in &mut track.clips {
            finite(&mut clip.start, 0.0);
            positive(&mut clip.length, 1.0);
            sanitize_track(&mut clip.time_curve);
            sanitize_audio_clip_data(&mut clip.audio);
        }
    }

    if !sequence.length_frames.is_finite() || sequence.length_frames <= 0.0 {
        let mut max_end = 0.0_f64;
        for track in &sequence.video_tracks {
            for clip in &track.clips {
                max_end = max_end.max(clip.start + clip.length);
            }
        }
        for track in &sequence.audio_tracks {
            for clip in &track.clips {
                max_end = max_end.max(clip.start + clip.length);
            }
        }
        sequence.length_frames = if max_end.is_finite() && max_end > 0.0 {
            max_end
        } else {
            1.0
        };
    }

    for masks in sequence.layer_masks.values_mut() {
        for mask in masks {
            sanitize_layer_mask(mask);
        }
    }
    for offset in sequence.precomp_offsets.values_mut() {
        finite(offset, 0.0);
    }
    for objects in sequence.camera_layer_objects.values_mut() {
        for object in objects {
            sanitize_object(object);
        }
    }
    for backdrop in sequence.scene_backdrops.values_mut() {
        finite_array(&mut backdrop.color, 0.0);
        sanitize_track(&mut backdrop.opacity);
    }
    for props in sequence.layer_3d_props.values_mut() {
        sanitize_track(&mut props.depth);
        sanitize_track(&mut props.rotation_x);
        sanitize_track(&mut props.rotation_y);
        sanitize_track(&mut props.motion_blur_amount);
    }
}

fn sanitize_audio_clip_data(data: &mut crate::model::AudioClipData) {
    sanitize_track(&mut data.volume);
    sanitize_track(&mut data.pan);
}

fn sanitize_layer(layer: &mut Layer) {
    sanitize_track(&mut layer.position);
    sanitize_track(&mut layer.rotation);
    sanitize_track(&mut layer.scale);
    sanitize_track(&mut layer.opacity);
    sanitize_track(&mut layer.anchor);
    for effect in &mut layer.effects {
        sanitize_effect(effect);
    }
    match &mut layer.kind {
        LayerKind::Composite { layers } => {
            for child in layers {
                sanitize_layer(child);
            }
        }
        LayerKind::Scene3D { objects, .. } => {
            for object in objects {
                sanitize_object(object);
            }
        }
        LayerKind::Shape2D { shapes } => {
            for shape in shapes {
                sanitize_shape2d(shape);
            }
        }
        LayerKind::Text2D { shapes, .. } | LayerKind::PresetShape2D { shapes, .. } => {
            for shape in shapes {
                sanitize_shape2d(shape);
            }
        }
        LayerKind::CameraLayer { camera } => sanitize_camera_data(camera),
        LayerKind::Video { .. }
        | LayerKind::Adjustment
        | LayerKind::Image { .. }
        | LayerKind::Generator
        | LayerKind::PrecompRef { .. }
        | LayerKind::Plugin { .. } => {}
    }
}

fn sanitize_shape2d(shape: &mut Shape2DNode) {
    sanitize_track(&mut shape.position);
    sanitize_track(&mut shape.rotation);
    sanitize_track(&mut shape.scale);
    for operation in &mut shape.operations {
        match operation {
            DrawOp::Fill { color } => sanitize_track(color),
            DrawOp::Stroke {
                color,
                size,
                opacity,
            } => {
                sanitize_track(color);
                sanitize_track(size);
                sanitize_track(opacity);
            }
        }
    }
    if let Shape2DKind::Group { children } = &mut shape.kind {
        for child in children {
            sanitize_shape2d(child);
        }
    }
}

fn sanitize_object(object: &mut Object3D) {
    sanitize_track(&mut object.enabled);
    sanitize_track(&mut object.position);
    sanitize_track(&mut object.rotation);
    sanitize_track(&mut object.scale);
    if let Some(material) = &mut object.material {
        sanitize_material(material);
    }
    for material in object.material_slots.values_mut() {
        sanitize_material(material);
    }
    sanitize_constraints(&mut object.constraints);
    match &mut object.kind {
        Object3DKind::Group {
            custom_properties,
            children,
            ..
        } => {
            for property in custom_properties {
                sanitize_custom_property(property);
            }
            for child in children {
                sanitize_object(child);
            }
        }
        Object3DKind::Text3D(data) => sanitize_text3d(data),
        Object3DKind::Shape3D(shape) => sanitize_shape3d(shape),
        Object3DKind::Light(light) => sanitize_light(light),
        Object3DKind::Camera(camera) => sanitize_camera_data(camera),
        Object3DKind::Particles(particles) => sanitize_particles(particles),
        Object3DKind::Model(model) => sanitize_model(model),
        Object3DKind::Dummy { .. } => {}
    }
}

fn sanitize_text3d(data: &mut Text3DData) {
    finite_array(&mut data.size, 1.0);
    finite(&mut data.bevel_thickness, 0.1);
    finite(&mut data.bevel_size, 0.5);
    finite(&mut data.spacing, 0.0);
    sanitize_track(&mut data.character_index_offset);
    sanitize_track(&mut data.character_count_override);
    finite(&mut data.bevel_tension, 0.5);
}

fn sanitize_shape3d(shape: &mut Shape3DKind) {
    match shape {
        Shape3DKind::Box { size } => finite_array(size, 1.0),
        Shape3DKind::Cylinder {
            top_radius,
            bottom_radius,
            height,
            ..
        } => {
            finite(top_radius, 1.0);
            finite(bottom_radius, 1.0);
            finite(height, 1.0);
        }
        Shape3DKind::Rectangle { size } => finite_array(size, 1.0),
        Shape3DKind::Circle { radius, .. } | Shape3DKind::Sphere { radius, .. } => {
            finite(radius, 1.0);
        }
        Shape3DKind::Donut { radius, tube, .. } => {
            finite(radius, 1.0);
            finite(tube, 1.0);
        }
        Shape3DKind::Wire {
            size, thickness, ..
        } => {
            finite_array(size, 1.0);
            finite(thickness, 1.0);
        }
        Shape3DKind::CustomGeometry { .. } => {}
        Shape3DKind::PluginGeometry { .. } => {}
        Shape3DKind::Cone {
            radius,
            height,
            top_radius,
            ..
        } => {
            finite(radius, 1.0);
            finite(height, 1.0);
            finite(top_radius, 0.0);
        }
        Shape3DKind::RoundedBox {
            size,
            radius,
            corner_radius,
            bevel_size,
            ..
        } => {
            finite_array(size, 1.0);
            finite(radius, 0.0);
            if let Some(value) = corner_radius {
                finite(value, 0.0);
            }
            if let Some(value) = bevel_size {
                finite(value, 0.0);
            }
        }
        Shape3DKind::Tetrahedron { radius, .. }
        | Shape3DKind::Octahedron { radius, .. }
        | Shape3DKind::Dodecahedron { radius, .. }
        | Shape3DKind::Icosahedron { radius, .. } => finite(radius, 1.0),
        Shape3DKind::Capsule { radius, length, .. } => {
            finite(radius, 1.0);
            finite(length, 1.0);
        }
        Shape3DKind::TorusKnot { radius, tube, .. } => {
            finite(radius, 1.0);
            finite(tube, 1.0);
        }
        Shape3DKind::Tube {
            outer_radius,
            inner_radius,
            height,
            ..
        } => {
            finite(outer_radius, 12.0);
            finite(inner_radius, 8.0);
            finite(height, 24.0);
        }
        Shape3DKind::Gear {
            inner_radius,
            outer_radius,
            thickness,
            tooth_width,
            bevel_size,
            ..
        } => {
            finite(inner_radius, 10.0);
            finite(outer_radius, 16.0);
            finite(thickness, 6.0);
            finite(tooth_width, 0.55);
            finite(bevel_size, 0.3);
        }
        Shape3DKind::Helix {
            radius,
            height,
            turns,
            tube_radius,
            ..
        } => {
            finite(radius, 14.0);
            finite(height, 32.0);
            finite(turns, 3.0);
            finite(tube_radius, 2.0);
        }
        Shape3DKind::Spline {
            points,
            start,
            end,
            thickness,
            thickness_map,
            tension,
            ..
        } => {
            for point in points {
                finite_array(point, 0.0);
            }
            finite(start, 0.0);
            finite(end, 1.0);
            finite(thickness, 2.0);
            for stop in thickness_map {
                sanitize_gradient_stop(stop);
            }
            finite(tension, 1.0);
        }
    }
}

fn sanitize_light(light: &mut LightData) {
    sanitize_track(&mut light.color);
    sanitize_track(&mut light.ground_color);
    sanitize_track(&mut light.target);
    sanitize_track(&mut light.intensity);
    sanitize_track(&mut light.angle);
    finite(&mut light.penumbra, 0.5);
    finite(&mut light.decay, 1.0);
    finite(&mut light.distance, 0.0);
    finite(&mut light.shadow_bias, 0.002);
}

fn sanitize_camera_shake(shake: &mut CameraShakeParams) {
    finite_array(&mut shake.amplitude, 0.0);
    finite_array(&mut shake.frequency, 0.0);
    finite_array(&mut shake.phase, 0.0);
    finite_array(&mut shake.noise, 0.0);
    finite_array(&mut shake.smooth, 1.0);
}

fn sanitize_camera_dof(dof: &mut CameraDofParams) {
    if let Some(track) = &mut dof.enabled_track {
        sanitize_track(track);
    }
    sanitize_track(&mut dof.focus_distance);
    sanitize_track(&mut dof.aperture);
    sanitize_track(&mut dof.focus_area_width);
    sanitize_track(&mut dof.near_blur);
    sanitize_track(&mut dof.far_blur);
}

fn sanitize_camera_vibrate(vibrate: &mut CameraVibrateParams) {
    sanitize_track(&mut vibrate.position_amplitude);
    sanitize_track(&mut vibrate.rotation_amplitude);
    sanitize_track(&mut vibrate.frequency);
    sanitize_track(&mut vibrate.position_frequency);
    sanitize_track(&mut vibrate.rotation_frequency);
}

fn sanitize_camera_data(camera: &mut CameraData) {
    sanitize_track(&mut camera.fov);
    positive(&mut camera.near, 0.1);
    positive(&mut camera.far, 5000.0);
    if camera.far < camera.near {
        camera.far = camera.near;
    }
    sanitize_track(&mut camera.zoom);
    sanitize_track(&mut camera.shake_amplitude);
    sanitize_track(&mut camera.shake_speed);
    sanitize_camera_shake(&mut camera.shake);
    if let Some(dof) = &mut camera.dof {
        sanitize_camera_dof(dof);
    }
    if let Some(vibrate) = &mut camera.vibrate {
        sanitize_camera_vibrate(vibrate);
    }
    sanitize_track(&mut camera.focal_length);
    positive(&mut camera.film_gate, 36.0);
    sanitize_track(&mut camera.film_offset_x);
    sanitize_track(&mut camera.film_offset_y);
    if let Some(motion_blur) = &mut camera.motion_blur {
        sanitize_camera_motion_blur(motion_blur);
    }
}

fn sanitize_particles(particles: &mut ParticlesData) {
    sanitize_track(&mut particles.time);
    for stop in &mut particles.color {
        sanitize_gradient_stop(stop);
    }
    for stop in &mut particles.size {
        sanitize_gradient_stop(stop);
    }
    nonnegative(&mut particles.rate, 0.0);
    nonnegative(&mut particles.lifetime, 0.0);
    finite_array(&mut particles.ipos, 0.0);
    finite_array(&mut particles.pspread, 0.0);
    finite(&mut particles.iradius, 0.0);
    finite(&mut particles.rspread, 0.0);
    finite_array(&mut particles.ivel, 0.0);
    finite_array(&mut particles.vspread, 0.0);
    finite(&mut particles.irvel, 0.0);
    finite(&mut particles.rvspread, 0.0);
    finite_array(&mut particles.accel, 0.0);
    finite(&mut particles.iang, 0.0);
    finite(&mut particles.aspread, 0.0);
    finite(&mut particles.angvel, 0.0);
    finite(&mut particles.avspread, 0.0);
}

fn sanitize_model(model: &mut ModelData) {
    for track in model.model_properties.values_mut() {
        sanitize_track(track);
    }
}

fn sanitize_constraints(constraints: &mut ObjectConstraints) {
    if let Some(track_to) = &mut constraints.track_to {
        sanitize_track_to(track_to);
    }
    if let Some(follow) = &mut constraints.follow {
        sanitize_follow(follow);
    }
}

fn sanitize_track_to(track_to: &mut TrackToConstraint) {
    sanitize_track(&mut track_to.influence);
}

fn sanitize_follow(follow: &mut FollowConstraint) {
    sanitize_track(&mut follow.position_offset);
    sanitize_track(&mut follow.rotation_offset);
    sanitize_track(&mut follow.scale_offset);
}

fn sanitize_material(material: &mut MaterialSpec) {
    match material {
        MaterialSpec::SingleColor { color, .. } => sanitize_track(color),
        MaterialSpec::Texture(texture) => {
            sanitize_track(&mut texture.repeat);
            sanitize_track(&mut texture.offset);
            sanitize_track(&mut texture.center);
            sanitize_track(&mut texture.rotation);
        }
        MaterialSpec::Video(video) => {
            sanitize_track(&mut video.color);
            sanitize_track(&mut video.opacity);
        }
        MaterialSpec::CustomPbr(pbr) => {
            sanitize_track(&mut pbr.color);
            sanitize_track(&mut pbr.emissive);
            sanitize_track(&mut pbr.roughness);
            sanitize_track(&mut pbr.metalness);
            sanitize_track(&mut pbr.opacity);
            finite(&mut pbr.normal_scale, 1.0);
            sanitize_track(&mut pbr.repeat);
            sanitize_track(&mut pbr.offset);
            sanitize_track(&mut pbr.center);
            sanitize_track(&mut pbr.rotation);
        }
        MaterialSpec::CustomShader {
            custom_properties, ..
        } => {
            for property in custom_properties {
                sanitize_custom_property(property);
            }
        }
        MaterialSpec::PbrPlus(pbr) => {
            sanitize_track(&mut pbr.base_color);
            sanitize_track(&mut pbr.emissive);
            sanitize_track(&mut pbr.roughness);
            sanitize_track(&mut pbr.metalness);
            finite(&mut pbr.normal_scale, 1.0);
            sanitize_track(&mut pbr.opacity);
            sanitize_track(&mut pbr.repeat);
            sanitize_track(&mut pbr.offset);
            sanitize_track(&mut pbr.center);
            sanitize_track(&mut pbr.rotation);
            finite(&mut pbr.reflection_intensity, 1.0);
            if let Some(track) = &mut pbr.normal_scale_track {
                sanitize_track(track);
            }
            if let Some(track) = &mut pbr.reflection_intensity_track {
                sanitize_track(track);
            }
            sanitize_track(&mut pbr.emissive_intensity);
            finite(&mut pbr.alpha_test, 0.0);
        }
        MaterialSpec::Matcap(matcap) => {
            sanitize_track(&mut matcap.color);
            sanitize_track(&mut matcap.brightness);
            sanitize_track(&mut matcap.opacity);
        }
        MaterialSpec::ImagePlus(image) => {
            sanitize_track(&mut image.opacity);
            sanitize_track(&mut image.repeat);
            sanitize_track(&mut image.offset);
            sanitize_track(&mut image.center);
            sanitize_track(&mut image.rotation);
        }
        MaterialSpec::NodeMaterial { .. } | MaterialSpec::Unknown { .. } => {}
    }
}

fn sanitize_effect(effect: &mut EffectInstance) {
    sanitize_track(&mut effect.enabled);
    for track in effect.params.values_mut() {
        sanitize_track(track);
    }
    match &mut effect.kind {
        EffectKind::CustomShader {
            custom_properties, ..
        } => {
            for property in custom_properties {
                sanitize_custom_property(property);
            }
        }
        EffectKind::EffectGroup {
            custom_properties,
            children,
        } => {
            for property in custom_properties {
                sanitize_custom_property(property);
            }
            for child in children {
                sanitize_effect(child);
            }
        }
        EffectKind::Standard(_) | EffectKind::Plugin { .. } => {}
    }
}

/// Normalizes a project once at the document-load boundary.
///
/// The function deliberately preserves authored finite values, including
/// negative positions/scales, while replacing NaN or infinity with a local
/// neutral default and repairing non-positive structural durations.
pub fn sanitize_loaded_project(project: &mut Project) {
    sanitize_sequence(&mut project.sequence);
    for composition in project.compositions.values_mut() {
        sanitize_sequence(composition);
    }
}

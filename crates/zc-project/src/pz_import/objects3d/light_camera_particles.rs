use super::*;

pub(crate) fn parse_light_data(props: Option<&Map<String, Value>>, sub_type: u32) -> LightData {
    let kind = match sub_type {
        2 => LightKind::Point,
        3 => LightKind::Directional,
        4 => LightKind::Hemisphere,
        5 => LightKind::Ambient,
        _ => LightKind::Spot,
    };
    let mut light = LightData::for_kind(kind);
    let Some(props) = props else {
        return light;
    };
    if let Some(v) = props.get("color") {
        light.color = parse_property_track(v, PropertyValue::Color([1.0, 1.0, 1.0]));
    }
    if let Some(v) = props.get("groundColor") {
        light.ground_color = parse_property_track(v, PropertyValue::Color([1.0, 1.0, 1.0]));
    }
    if let Some(v) = props.get("target") {
        light.target = parse_property_track(v, PropertyValue::Vec3([0.0, 0.0, 0.0]));
    }
    if let Some(v) = props.get("intensity") {
        light.intensity = parse_property_track(v, PropertyValue::Number(1.0));
    }
    if let Some(v) = props.get("angle") {
        light.angle = parse_property_track(v, PropertyValue::Number(60.0));
    }
    if let Some(v) = props.get("zoidiumCastShadows").and_then(value_as_u32) {
        light.cast_shadow = v != 0;
    }
    if let Some(v) = prop_track_f64(props, "penumbra") {
        light.penumbra = v;
    }
    if let Some(v) = prop_track_f64(props, "decay") {
        light.decay = v;
    }
    if let Some(v) = prop_track_f64(props, "distance") {
        light.distance = v;
    }
    if let Some(v) = props
        .get("shadowMapSize")
        .or_else(|| props.get("zoidiumShadowMapSize"))
        .or_else(|| props.get("shadow_map_size"))
        .and_then(prop_track_u32_val)
    {
        light.shadow_map_size = v.clamp(64, 4096);
    }
    if let Some(v) = prop_track_f64(props, "shadowBias")
        .or_else(|| prop_track_f64(props, "zoidiumShadowBias"))
        .or_else(|| prop_track_f64(props, "shadow_bias"))
    {
        light.shadow_bias = v.clamp(-1.0, 1.0);
    }
    light
}

pub(crate) fn parse_camera_data(
    props: Option<&Map<String, Value>>,
    sub_type: u32,
    plugins: &mut BTreeSet<String>,
) -> CameraData {
    let mut cam = CameraData {
        kind: if sub_type == 2 {
            CameraKind::Orthographic
        } else {
            CameraKind::Perspective
        },
        ..CameraData::default()
    };
    let Some(props) = props else {
        return cam;
    };

    if let Some(v) = props.get("active").and_then(value_as_bool) {
        cam.active = v;
    }
    if let Some(proj) = prop_str(props, "projection") {
        plugins.insert("camera-plus".to_owned());
        cam.kind = if proj.eq_ignore_ascii_case("orthographic") {
            CameraKind::Orthographic
        } else {
            CameraKind::Perspective
        };
    }
    if let Some(v) = props.get("focalLength") {
        plugins.insert("camera-plus".to_owned());
        cam.focal_length = parse_property_track(v, PropertyValue::Number(35.0));
    }
    if let Some(fg) = prop_f64(props, "filmGate") {
        plugins.insert("camera-plus".to_owned());
        cam.film_gate = fg;
    }
    if let Some(v) = props.get("fov") {
        cam.fov = parse_property_track(v, PropertyValue::Number(60.0));
    } else if props.contains_key("focalLength") || props.contains_key("filmGate") {
        // Derive vertical FOV from horizontal filmGate & focalLength at 16:9 default aspect.
        let fl = cam.focal_length.value.as_f64().unwrap_or(35.0).max(1.0);
        let gate_h = cam.film_gate / (16.0 / 9.0);
        let v_fov_deg = 2.0 * (gate_h / (2.0 * fl)).atan().to_degrees();
        if v_fov_deg.is_finite() && v_fov_deg > 0.0 {
            cam.fov = PropertyTrack::number(v_fov_deg);
        }
    }
    if let Some(near) = prop_f64(props, "near") {
        cam.near = near;
    }
    if let Some(far) = prop_f64(props, "far") {
        cam.far = far;
    }
    if let Some(v) = props.get("zoom") {
        plugins.insert("camera-plus".to_owned());
        cam.zoom = parse_property_track(v, PropertyValue::Number(1.0));
    }
    if let Some(v) = props.get("filmOffsetX") {
        plugins.insert("camera-plus".to_owned());
        cam.film_offset_x = parse_property_track(v, PropertyValue::Number(0.0));
    }
    if let Some(v) = props.get("filmOffsetY") {
        plugins.insert("camera-plus".to_owned());
        cam.film_offset_y = parse_property_track(v, PropertyValue::Number(0.0));
    }

    if let Some(v) = props.get("shakeAmplitude") {
        cam.shake_amplitude = parse_property_track(v, PropertyValue::Number(0.0));
    }
    if let Some(v) = props.get("shakeSpeed") {
        cam.shake_speed = parse_property_track(v, PropertyValue::Number(30.0));
    }
    if let Some(shake_obj) = props.get("shake").and_then(Value::as_object) {
        let mut s = CameraShakeParams::default();
        if let Some(m) = shake_obj.get("mode").and_then(value_as_u32) {
            s.mode = m;
        }
        if let Some(v) = prop_vec4(shake_obj, "amplitude") {
            s.amplitude = v;
        }
        if let Some(v) = prop_vec4(shake_obj, "frequency") {
            s.frequency = v;
        }
        if let Some(v) = prop_vec4(shake_obj, "phase") {
            s.phase = v;
        }
        if let Some(v) = prop_vec4(shake_obj, "noise") {
            s.noise = v;
        }
        if let Some(v) = prop_vec4(shake_obj, "smooth") {
            s.smooth = v;
        }
        cam.shake = s;
    }

    // Camera+ nested `depthOfField` or legacy flat `dof*` keys (camera-runtime.js:456-465).
    let has_legacy_dof = props.contains_key("dof")
        || props.contains_key("dofFocusDistance")
        || props.contains_key("dofAperture")
        || props.contains_key("dofFocusAreaWidth")
        || props.contains_key("dofNearBlurLevel")
        || props.contains_key("dofFarBlurLevel");
    if let Some(dof_obj) = props.get("depthOfField").and_then(Value::as_object) {
        plugins.insert("camera-plus".to_owned());
        cam.dof = Some(parse_camera_dof_map(dof_obj, props));
    } else if has_legacy_dof {
        plugins.insert("camera-plus".to_owned());
        let empty = Map::new();
        cam.dof = Some(parse_camera_dof_map(&empty, props));
    }

    // Camera+ nested `vibrate` object (plugins/camera-plus/vibrate.js:21-35).
    if let Some(vib_obj) = props.get("vibrate").and_then(Value::as_object) {
        plugins.insert("camera-plus".to_owned());
        let mut vib = CameraVibrateParams::default();
        if let Some(v) = vib_obj.get("enabled").and_then(value_as_bool) {
            vib.enabled = v;
        }
        if let Some(v) = vib_obj.get("regularPulse").and_then(value_as_bool) {
            vib.regular_pulse = v;
        }
        if let Some(v) = vib_obj.get("relative").and_then(value_as_bool) {
            vib.relative = v;
        }
        if let Some(v) = vib_obj.get("seed").and_then(value_as_u32) {
            vib.seed = v;
        }
        if let Some(v) = vib_obj.get("enablePosition").and_then(value_as_bool) {
            vib.enable_position = v;
        }
        if let Some(v) = vib_obj.get("positionAmplitude") {
            vib.position_amplitude = parse_property_track(v, PropertyValue::Vec3([0.0, 0.0, 0.0]));
        }
        if let Some(v) = vib_obj.get("positionFrequency") {
            vib.position_frequency = parse_property_track(v, PropertyValue::Number(2.0));
            vib.frequency = vib.position_frequency.clone();
        }
        if let Some(v) = vib_obj.get("enableRotation").and_then(value_as_bool) {
            vib.enable_rotation = v;
        }
        if let Some(v) = vib_obj.get("rotationAmplitude") {
            vib.rotation_amplitude = parse_property_track(v, PropertyValue::Vec3([0.0, 0.0, 0.0]));
        }
        if let Some(v) = vib_obj.get("rotationFrequency") {
            vib.rotation_frequency = parse_property_track(v, PropertyValue::Number(2.0));
        }
        if let Some(v) = vib_obj.get("frequency") {
            vib.frequency = parse_property_track(v, PropertyValue::Number(2.0));
            if !vib_obj.contains_key("positionFrequency") {
                vib.position_frequency = vib.frequency.clone();
            }
            if !vib_obj.contains_key("rotationFrequency") {
                vib.rotation_frequency = vib.frequency.clone();
            }
        }
        cam.vibrate = Some(vib);
    }

    // Camera+ nested `motionBlur` object (plugins/camera-plus/camera-class.js:103-112).
    if let Some(mb_obj) = props.get("motionBlur").and_then(Value::as_object) {
        plugins.insert("camera-plus".to_owned());
        let mut mb = CameraMotionBlurParams::default();
        if let Some(v) = mb_obj.get("enabled").and_then(value_as_bool) {
            mb.enabled = v;
        }
        if let Some(v) = mb_obj.get("samples").and_then(value_as_u32) {
            mb.samples = v.clamp(1, 8);
        }
        if let Some(v) = mb_obj.get("shutter") {
            mb.shutter = parse_property_track(v, PropertyValue::Number(0.5));
        }
        cam.motion_blur = Some(mb);
    }

    cam
}

pub(crate) fn parse_camera_dof_map(
    dof_obj: &Map<String, Value>,
    legacy_props: &Map<String, Value>,
) -> CameraDofParams {
    let mut dof = CameraDofParams::default();
    if let Some(v) = dof_obj.get("enabled").or_else(|| legacy_props.get("dof")) {
        let track = parse_property_track(v, PropertyValue::Option(0));
        dof.enabled = track.value.as_option().unwrap_or(0) != 0;
        if track.animated || track.expression.is_some() || track.keyframes.len() > 1 {
            dof.enabled_track = Some(track);
        }
    }
    if let Some(v) = dof_obj
        .get("focusDistance")
        .or_else(|| legacy_props.get("dofFocusDistance"))
    {
        dof.focus_distance = parse_property_track(v, PropertyValue::Number(80.0));
    }
    if let Some(v) = dof_obj
        .get("aperture")
        .or_else(|| legacy_props.get("dofAperture"))
    {
        dof.aperture = parse_property_track(v, PropertyValue::Number(3.0));
    }
    if let Some(v) = dof_obj
        .get("focusAreaWidth")
        .or_else(|| legacy_props.get("dofFocusAreaWidth"))
    {
        dof.focus_area_width = parse_property_track(v, PropertyValue::Number(0.0));
    }
    if let Some(v) = dof_obj
        .get("nearBlurLevel")
        .or_else(|| legacy_props.get("dofNearBlurLevel"))
    {
        dof.near_blur = parse_property_track(v, PropertyValue::Number(100.0));
    }
    if let Some(v) = dof_obj
        .get("farBlurLevel")
        .or_else(|| legacy_props.get("dofFarBlurLevel"))
    {
        dof.far_blur = parse_property_track(v, PropertyValue::Number(100.0));
    }
    dof
}

pub(crate) fn parse_particles_data(props: Option<&Map<String, Value>>) -> ParticlesData {
    // Fall back to sensible non-zero CM3 starter defaults when a `.pz` Particles object omits
    // `number`, `rate`, or `lifetime`. Explicit values in `props` still override these.
    let mut data = ParticlesData {
        number: 100,
        rate: 25.0,
        lifetime: 2.0,
        ..ParticlesData::default()
    };
    let Some(p) = props else {
        return data;
    };
    if let Some(v) = p.get("time") {
        data.time = parse_property_track(v, PropertyValue::Number(0.0));
    }
    if let Some(v) = p.get("color") {
        data.color = parse_particle_color_stops(v);
    }
    if let Some(v) = p.get("size") {
        data.size = parse_particle_size_stops(v);
    }
    if let Some(v) = prop_f64(p, "number")
        .or_else(|| prop_f64(p, "count"))
        .or_else(|| prop_f64(p, "maxParticles"))
    {
        data.number = v.round().max(0.0) as u32;
    }
    if let Some(v) = prop_f64(p, "rate") {
        data.rate = v;
    }
    if let Some(v) = prop_f64(p, "lifetime") {
        data.lifetime = v;
    }
    if let Some(v) = p.get("pdist").and_then(value_as_u32) {
        data.pdist = v;
    }
    if let Some(v) = prop_vec3(p, "ipos") {
        data.ipos = v;
    }
    if let Some(v) = prop_vec3(p, "pspread") {
        data.pspread = v;
    }
    if let Some(v) = prop_f64(p, "iradius") {
        data.iradius = v;
    }
    if let Some(v) = prop_f64(p, "rspread") {
        data.rspread = v;
    }
    if let Some(v) = p.get("vdist").and_then(value_as_u32) {
        data.vdist = v;
    }
    if let Some(v) = prop_vec3(p, "ivel").or_else(|| prop_vec3(p, "velocity")) {
        data.ivel = v;
    }
    if let Some(v) = prop_vec3(p, "vspread")
        .or_else(|| prop_vec3(p, "velocitySpread"))
        .or_else(|| prop_f64(p, "velocitySpread").map(|s| [s, s, s]))
    {
        data.vspread = v;
    }
    if let Some(v) = prop_f64(p, "irvel") {
        data.irvel = v;
    }
    if let Some(v) = prop_f64(p, "rvspread") {
        data.rvspread = v;
    }
    if let Some(v) = prop_vec3(p, "accel")
        .or_else(|| prop_vec3(p, "gravity"))
        .or_else(|| prop_f64(p, "gravity").map(|g| [0.0, g, 0.0]))
    {
        data.accel = v;
    }
    if let Some(v) = prop_f64(p, "iang") {
        data.iang = v;
    }
    if let Some(v) = prop_f64(p, "aspread") {
        data.aspread = v;
    }
    if let Some(v) = prop_f64(p, "angvel") {
        data.angvel = v;
    }
    if let Some(v) = prop_f64(p, "avspread") {
        data.avspread = v;
    }
    if let Some(v) = p.get("blending").and_then(value_as_u32) {
        data.blending = v;
    }
    if let Some(v) = p.get("texture") {
        data.texture = v.as_str().map(ToOwned::to_owned);
    }
    data
}

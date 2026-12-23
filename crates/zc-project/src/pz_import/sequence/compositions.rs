use super::*;

pub(crate) fn parse_compositions(
    media_val: Option<&Value>,
    root_seq_val: Option<&Value>,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> (BTreeMap<Uuid, Sequence>, BTreeMap<String, Uuid>) {
    let mut compositions = BTreeMap::new();
    let mut comp_ids = BTreeMap::new();
    let Some(arr) = media_val.and_then(Value::as_array) else {
        return (compositions, comp_ids);
    };

    // Pass 1: discover all Precomp+ media entries and assign UUIDs so nested precomps can resolve.
    let mut comp_entries: Vec<(String, Uuid, &Map<String, Value>)> = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let explicit_comp_id = obj
            .get("comp")
            .and_then(|c| c.get("id"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let is_legacy_comp = obj.get("isComp").and_then(Value::as_bool) == Some(true);
        if explicit_comp_id.is_none() && !is_legacy_comp {
            continue;
        }
        let comp_id = explicit_comp_id
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("comp-{idx}"));
        let uuid = Uuid::new_v4();
        comp_ids.insert(comp_id.clone(), uuid);
        comp_entries.push((comp_id, uuid, obj));
    }

    if comp_entries.is_empty() {
        return (compositions, comp_ids);
    }
    plugins.insert("precomp-plus".to_owned());

    // Inherit root sequence properties (resolution, rate, motionBlur) without root controls/markers.
    let base_props = root_seq_val
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object)
        .cloned()
        .map(|mut p| {
            p.remove("zoidiumControls");
            p.remove("markers");
            p
        })
        .unwrap_or_default();

    // Pass 2: parse each composition's `data[]` tracks into a `Sequence`.
    for (comp_id, uuid, obj) in comp_entries {
        let mut seq_props = base_props.clone();
        let comp_props = obj.get("properties").and_then(Value::as_object);
        let comp_name = comp_props
            .and_then(|p| prop_str(p, "name"))
            .or_else(|| {
                obj.get("title")
                    .and_then(Value::as_str)
                    .map(sanitize_display_name)
            })
            .or_else(|| {
                obj.get("name")
                    .and_then(Value::as_str)
                    .map(sanitize_display_name)
            })
            .unwrap_or_else(|| comp_id.clone());
        seq_props.insert("name".to_owned(), Value::String(comp_name));
        if let Some(bg) = comp_props.and_then(|p| {
            p.get("backgroundColor")
                .or_else(|| p.get("zoidcraftBackgroundColor"))
        }) {
            seq_props.insert("backgroundColor".to_owned(), bg.clone());
        }
        if let Some(markers) = comp_props.and_then(|p| p.get("markers")) {
            seq_props.insert("markers".to_owned(), markers.clone());
        }

        let mut video_tracks = Vec::new();
        let mut audio_tracks = Vec::new();
        if let Some(tracks) = obj.get("data").and_then(Value::as_array) {
            for track in tracks {
                let is_audio = track.get("type").and_then(value_as_u32) == Some(1);
                if is_audio {
                    audio_tracks.push(track.clone());
                } else {
                    video_tracks.push(track.clone());
                }
            }
        }

        let mut synth = Map::new();
        synth.insert("properties".to_owned(), Value::Object(seq_props));
        if let Some(len) = obj.get("compLength") {
            synth.insert("length".to_owned(), len.clone());
        }
        synth.insert("videoTracks".to_owned(), Value::Array(video_tracks));
        synth.insert("audioTracks".to_owned(), Value::Array(audio_tracks));
        if let Some(cl) = obj.get("comp").and_then(|c| c.get("clipLinks"))
            && !cl.is_null()
        {
            synth.insert("clipLinks".to_owned(), cl.clone());
        }
        if let Some(mc) = obj.get("comp").and_then(|c| c.get("markerColors"))
            && !mc.is_null()
        {
            synth.insert("markerColors".to_owned(), mc.clone());
        }

        let synth_val = Value::Object(synth);
        let mut comp_seq = parse_sequence(Some(&synth_val), &comp_ids, plugins, warnings);
        comp_seq.id = uuid;
        comp_seq
            .preserved
            .insert("comp_id".to_owned(), Value::String(comp_id));
        if let Some(src) = obj.get("comp").and_then(|c| c.get("compSource")) {
            comp_seq
                .preserved
                .insert("compSource".to_owned(), src.clone());
        }
        compositions.insert(uuid, comp_seq);
    }

    (compositions, comp_ids)
}

#[derive(Default)]
pub(crate) struct SequenceSideTables {
    pub(crate) layer_masks: BTreeMap<Uuid, Vec<LayerMask>>,
    pub(crate) precomp_offsets: BTreeMap<Uuid, f64>,
    pub(crate) camera_layer_objects: BTreeMap<Uuid, Vec<Object3D>>,
    pub(crate) scene_backdrops: BTreeMap<Uuid, SceneBackdrop>,
    pub(crate) layer_3d_props: BTreeMap<Uuid, Layer3DProps>,
    pub(crate) track_layer_input_ids: BTreeMap<Uuid, String>,
    pub(crate) bypassed_effects: BTreeSet<Uuid>,
}

pub(crate) fn parse_sequence(
    seq_val: Option<&Value>,
    comp_ids: &BTreeMap<String, Uuid>,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> Sequence {
    let mut seq = Sequence::default();
    let Some(obj) = seq_val.and_then(Value::as_object) else {
        return seq;
    };

    let props = obj.get("properties").and_then(Value::as_object);
    if let Some(props) = props {
        if let Some(name) = prop_str(props, "name") {
            seq.name = name;
        }
        if let Some(res) = prop_vec2(props, "resolution") {
            seq.resolution = [
                res[0].round().max(1.0) as u32,
                res[1].round().max(1.0) as u32,
            ];
        }
        if let Some(rate) = prop_f64(props, "rate") {
            seq.fps = (rate.round() as u32).clamp(1, 240);
            if rate.is_finite() && rate > 0.0 && (rate - f64::from(seq.fps)).abs() > 1e-6 {
                seq.exact_fps = Some(rate);
            }
        }
        if let Some(mb) = props.get("motionBlur") {
            seq.motion_blur.enabled = value_as_u32(mb).unwrap_or(0) != 0;
        }
        if let Some(samples) = props.get("motionBlurSamples") {
            seq.motion_blur.samples = parse_property_track(samples, PropertyValue::Number(16.0));
        }
        if let Some(shutter) = props.get("motionBlurShutter") {
            seq.motion_blur.shutter = parse_property_track(shutter, PropertyValue::Number(0.5));
        }
        if let Some(tf_val) = props.get("motionBlurTrackFrame").filter(|v| !v.is_null()) {
            seq.motion_blur.track_frame = parse_property_track(tf_val, PropertyValue::Option(0));
            plugins.insert("camera-plus".to_owned());
        }
        if let Some(sens_val) = props.get("motionBlurSensitivity").filter(|v| !v.is_null()) {
            seq.motion_blur.sensitivity =
                parse_property_track(sens_val, PropertyValue::Number(100.0));
            plugins.insert("camera-plus".to_owned());
        }
        if let Some(bg_val) = props
            .get("backgroundColor")
            .or_else(|| props.get("zoidcraftBackgroundColor"))
            .or_else(|| obj.get("backgroundColor"))
            .or_else(|| obj.get("zoidcraftBackgroundColor"))
            && let Some(bg) = parse_rgba_f32(bg_val)
        {
            seq.background_color = bg;
        }
        if let Some(markers_val) = props.get("markers") {
            let (markers, kf_colors) = parse_markers(markers_val);
            seq.markers = markers;
            if kf_colors.iter().any(|c| !c.is_null()) {
                seq.preserved
                    .insert("markerColors".to_owned(), Value::Array(kf_colors));
            }
        }
        if let Some(mc) = props
            .get("markerColors")
            .or_else(|| props.get("zoidcraftMarkerColors"))
            .filter(|v| v.is_array())
        {
            seq.preserved.insert("markerColors".to_owned(), mc.clone());
        }
        if let Some(controls_val) = props.get("zoidiumControls") {
            let (controls, next_id) = parse_sequence_controls(controls_val);
            if let Some(nid) = next_id {
                seq.preserved
                    .insert("zoidiumControls.nextId".to_owned(), Value::from(nid));
            }
            if !controls.is_empty() {
                plugins.insert("expressions-plus".to_owned());
                seq.controls = controls;
            }
        }
        for (k, v) in props {
            if !matches!(
                k.as_str(),
                "name"
                    | "resolution"
                    | "rate"
                    | "zoidcraftBackgroundColor"
                    | "motionBlur"
                    | "motionBlurSamples"
                    | "motionBlurShutter"
                    | "motionBlurTrackFrame"
                    | "motionBlurSensitivity"
                    | "markers"
                    | "markerColors"
                    | "zoidcraftMarkerColors"
                    | "zoidiumControls"
                    | "customProperties"
                    | "userProperties"
                    | "extraProperties"
            ) {
                seq.preserved.insert(format!("property.{k}"), v.clone());
            }
        }
    } else if let Some(bg_val) = obj
        .get("backgroundColor")
        .or_else(|| obj.get("zoidcraftBackgroundColor"))
        && let Some(bg) = parse_rgba_f32(bg_val)
    {
        seq.background_color = bg;
    }

    // Legacy CM3/Zoidium sequence-level `customProperties` / `userProperties` / `extraProperties`.
    let legacy_seq_customs = parse_custom_properties_from_maps(obj, props);
    if !legacy_seq_customs.is_empty() {
        plugins.insert("expressions-plus".to_owned());
        for cp in legacy_seq_customs {
            if seq
                .controls
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&cp.name))
            {
                continue;
            }
            let kind = match cp.track.value {
                PropertyValue::Color(_) | PropertyValue::ColorRgba(_) => SequenceControlKind::Color,
                PropertyValue::Vec2(_) => SequenceControlKind::Point2D,
                PropertyValue::Vec3(_) => SequenceControlKind::Point3D,
                PropertyValue::Bool(_) | PropertyValue::Option(_) => SequenceControlKind::Checkbox,
                _ => SequenceControlKind::Slider,
            };
            seq.controls.push(SequenceControl {
                id: Uuid::new_v4().to_string(),
                name: cp.name,
                kind,
                track: cp.track,
                preserved: cp.metadata,
            });
        }
    }

    seq.length_frames = obj.get("length").and_then(value_as_f64).unwrap_or(0.0);

    let mut side_tables = SequenceSideTables::default();
    let mut video_clip_index_maps: Vec<Vec<Option<usize>>> = Vec::new();
    // CM3 videoTracks are already bottom-to-top (`0 -> N-1`).
    if let Some(tracks) = obj.get("videoTracks").and_then(Value::as_array) {
        for (idx, track_val) in tracks.iter().enumerate() {
            let (track, index_map) = parse_video_track(
                track_val,
                idx,
                seq.resolution,
                seq.fps,
                comp_ids,
                &mut side_tables,
                plugins,
                warnings,
            );
            seq.video_tracks.push(track);
            video_clip_index_maps.push(index_map);
        }
    }

    let mut audio_clip_index_maps: Vec<Vec<Option<usize>>> = Vec::new();
    if let Some(tracks) = obj.get("audioTracks").and_then(Value::as_array) {
        for (idx, track_val) in tracks.iter().enumerate() {
            let (track, index_map) = parse_audio_track(track_val, idx, seq.fps, warnings);
            seq.audio_tracks.push(track);
            audio_clip_index_maps.push(index_map);
        }
    }

    seq.layer_masks = side_tables.layer_masks;
    seq.precomp_offsets = side_tables.precomp_offsets;
    seq.camera_layer_objects = side_tables.camera_layer_objects;
    seq.scene_backdrops = side_tables.scene_backdrops;
    seq.layer_3d_props = side_tables.layer_3d_props;
    seq.track_layer_input_ids = side_tables.track_layer_input_ids;
    seq.bypassed_effects = side_tables.bypassed_effects;

    if !seq.length_frames.is_finite() || seq.length_frames <= 0.0 {
        let mut max_end = 0.0_f64;
        for track in &seq.video_tracks {
            for clip in &track.clips {
                max_end = max_end.max(clip.start + clip.length);
            }
        }
        for track in &seq.audio_tracks {
            for clip in &track.clips {
                max_end = max_end.max(clip.start + clip.length);
            }
        }
        seq.length_frames = max_end;
    }

    if let Some(clip_links_val) = obj.get("clipLinks") {
        resolve_clip_links(
            clip_links_val,
            &mut seq,
            &video_clip_index_maps,
            &audio_clip_index_maps,
        );
    }

    for (k, v) in obj {
        if !matches!(
            k.as_str(),
            "properties" | "length" | "videoTracks" | "audioTracks" | "clipLinks"
        ) {
            seq.preserved.insert(k.clone(), v.clone());
        }
    }

    seq
}

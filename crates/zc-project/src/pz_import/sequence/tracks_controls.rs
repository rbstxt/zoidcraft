use super::*;

pub(crate) fn parse_rgba_f32(val: &Value) -> Option<[f32; 4]> {
    if let Some(obj) = val.as_object() {
        if let Some(inner) = obj.get("value") {
            return parse_rgba_f32(inner);
        }
        if let Some(kfs) = obj.get("keyframes").and_then(Value::as_array)
            && let Some(first_val) = kfs.first().and_then(kf_value)
        {
            return parse_rgba_f32(first_val);
        }
    }
    if let Some(arr) = val.as_array() {
        if arr.len() >= 4 {
            let r = value_as_f64(&arr[0])?;
            let g = value_as_f64(&arr[1])?;
            let b = value_as_f64(&arr[2])?;
            let a = value_as_f64(&arr[3])?;
            return Some([r as f32, g as f32, b as f32, a as f32]);
        }
        if arr.len() == 3 {
            let r = value_as_f64(&arr[0])?;
            let g = value_as_f64(&arr[1])?;
            let b = value_as_f64(&arr[2])?;
            return Some([r as f32, g as f32, b as f32, 1.0]);
        }
    }
    if let Some(s) = val.as_str() {
        let hex = s.trim().strip_prefix('#')?;
        if hex.len() == 6 || hex.len() == 8 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = if hex.len() == 8 {
                u8::from_str_radix(&hex[6..8], 16).ok()?
            } else {
                255
            };
            return Some([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                f32::from(a) / 255.0,
            ]);
        }
    }
    None
}

pub(crate) fn parse_markers(val: &Value) -> (Vec<Marker>, Vec<Value>) {
    let mut out = Vec::new();
    let mut colors = Vec::new();
    let Some(kfs) = val.get("keyframes").and_then(Value::as_array) else {
        return (out, colors);
    };
    for (idx, kf) in kfs.iter().enumerate() {
        let frame = kf_frame(kf).unwrap_or(0.0);
        let label = match kf_value(kf) {
            Some(Value::String(s)) => sanitize_display_name(s),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => (idx + 1).to_string(),
        };
        let color = kf
            .get("color")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or(Value::Null, |s| Value::String(s.to_owned()));
        let group = kf.get("zoidiumMarkerGroup").and_then(|value| {
            let name = value.get("name").and_then(Value::as_str)?;
            let color = value
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or(crate::model::MARKER_GROUP_COLORS[0]);
            let hidden = value
                .get("hidden")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            normalize_marker_group(name, color, hidden)
        });
        out.push(Marker {
            frame,
            label,
            group,
        });
        colors.push(color);
    }
    (out, colors)
}

pub(crate) fn parse_sequence_controls(val: &Value) -> (Vec<SequenceControl>, Option<u64>) {
    // Unwrap `{ value: "<json>" }` if serialized as a wrapped static property object.
    let unwrapped = if let Some(inner) = val.as_object().and_then(|o| o.get("value")) {
        if val.get("controls").is_none() {
            inner
        } else {
            val
        }
    } else {
        val
    };

    let parsed_owned;
    let obj_val = if let Some(s) = unwrapped.as_str() {
        if s.trim().is_empty() {
            return (Vec::new(), None);
        }
        match serde_json::from_str::<Value>(s) {
            Ok(v) => {
                parsed_owned = v;
                &parsed_owned
            }
            Err(_) => return (Vec::new(), None),
        }
    } else {
        unwrapped
    };

    let next_id = obj_val.get("nextId").and_then(Value::as_u64);
    let Some(arr) = obj_val.get("controls").and_then(Value::as_array) else {
        return (Vec::new(), next_id);
    };

    let mut out = Vec::new();
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let type_obj = obj.get("type").and_then(Value::as_object);
        let props_obj = obj.get("properties").and_then(Value::as_object);

        let id = type_obj
            .and_then(|t| t.get("zoidcraftControlId"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                type_obj
                    .and_then(|t| t.get("zoidiumControlId"))
                    .and_then(Value::as_str)
            })
            .or_else(|| obj.get("id").and_then(Value::as_str))
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let name = props_obj
            .and_then(|p| prop_str(p, "name"))
            .or_else(|| {
                obj.get("name")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| "Control".to_owned());

        let kind_str = type_obj
            .and_then(|t| t.get("zoidiumControlKind"))
            .and_then(Value::as_str)
            .or_else(|| obj.get("kind").and_then(Value::as_str))
            .or_else(|| obj.get("type").and_then(Value::as_str))
            .unwrap_or("slider");

        let kind = match kind_str.trim().to_ascii_lowercase().as_str() {
            "angle" => SequenceControlKind::Angle,
            "checkbox" => SequenceControlKind::Checkbox,
            "dropdown" | "menu" | "dropdown menu" => SequenceControlKind::Dropdown,
            "color" => SequenceControlKind::Color,
            "point 2d" | "point2d" | "point_2d" | "vector2" => SequenceControlKind::Point2D,
            "point 3d" | "point3d" | "point_3d" | "vector3" => SequenceControlKind::Point3D,
            _ => SequenceControlKind::Slider,
        };

        let default_val = match kind {
            SequenceControlKind::Color => PropertyValue::Color([1.0, 1.0, 1.0]),
            SequenceControlKind::Point2D => PropertyValue::Vec2([0.0, 0.0]),
            SequenceControlKind::Point3D => PropertyValue::Vec3([0.0, 0.0, 0.0]),
            SequenceControlKind::Checkbox | SequenceControlKind::Dropdown => {
                PropertyValue::Option(0)
            }
            _ => PropertyValue::Number(0.0),
        };

        let track = if obj.contains_key("keyframes") || obj.contains_key("objects") {
            parse_property_track(item, default_val)
        } else if let Some(v) = obj.get("value").or_else(|| obj.get("property")) {
            parse_property_track(v, default_val)
        } else if let Some(v) = type_obj.and_then(|t| t.get("value")) {
            parse_property_track(v, default_val)
        } else {
            PropertyTrack::constant(default_val)
        };

        let mut preserved = BTreeMap::new();
        if let Some(to) = type_obj {
            for meta_key in ["min", "max", "step", "scaleFactor", "decimals", "items"] {
                if let Some(mv) = to.get(meta_key) {
                    preserved.insert(meta_key.to_owned(), mv.clone());
                }
            }
            preserved.insert("type".to_owned(), Value::Object(to.clone()));
        }
        for (k, v) in obj {
            if !matches!(
                k.as_str(),
                "id" | "name"
                    | "kind"
                    | "type"
                    | "value"
                    | "property"
                    | "properties"
                    | "animated"
                    | "expression"
                    | "keyframes"
                    | "objects"
            ) {
                preserved.insert(k.clone(), v.clone());
            }
        }
        out.push(SequenceControl {
            id,
            name,
            kind,
            track,
            preserved,
        });
    }
    (out, next_id)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_video_track(
    val: &Value,
    index: usize,
    seq_res: [u32; 2],
    fps: u32,
    comp_ids: &BTreeMap<String, Uuid>,
    side_tables: &mut SequenceSideTables,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> (VideoTrack, Vec<Option<usize>>) {
    let track_id = Uuid::new_v4();
    let Some(obj) = val.as_object() else {
        return (
            VideoTrack {
                id: track_id,
                name: format!("Video {}", index + 1),
                enabled: true,
                solo: false,
                locked: false,
                is_3d: false,
                clips: Vec::new(),
                preserved: BTreeMap::new(),
            },
            Vec::new(),
        );
    };

    let enabled = obj.get("enabled").and_then(value_as_bool).unwrap_or(true);
    let solo = obj
        .get("zoidiumSolo")
        .or_else(|| obj.get("solo"))
        .and_then(value_as_bool)
        .unwrap_or(false);
    let locked = obj
        .get("zoidiumLocked")
        .or_else(|| obj.get("locked"))
        .and_then(value_as_bool)
        .unwrap_or(false);
    let is_3d = obj.get("track3d").and_then(value_as_bool).unwrap_or(false);
    if is_3d {
        plugins.insert("camera-plus".to_owned());
    }
    if let Some(layer_input_id) = obj
        .get("_zoidiumLayerInputId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        side_tables
            .track_layer_input_ids
            .insert(track_id, layer_input_id.to_owned());
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("Video {}", index + 1));

    let mut clips = Vec::new();
    let mut clip_index_map = Vec::new();
    if let Some(arr) = obj.get("clips").and_then(Value::as_array) {
        clip_index_map.reserve(arr.len());
        for clip_val in arr {
            if let Some(clip) = parse_video_clip(
                clip_val,
                seq_res,
                fps,
                comp_ids,
                side_tables,
                plugins,
                warnings,
            ) {
                clip_index_map.push(Some(clips.len()));
                clips.push(clip);
            } else {
                clip_index_map.push(None);
            }
        }
    }

    let mut preserved = BTreeMap::new();
    for (k, v) in obj {
        if !matches!(
            k.as_str(),
            "type"
                | "name"
                | "enabled"
                | "solo"
                | "locked"
                | "zoidiumSolo"
                | "zoidiumLocked"
                | "track3d"
                | "clips"
        ) {
            preserved.insert(k.clone(), v.clone());
        }
    }

    (
        VideoTrack {
            id: track_id,
            name,
            enabled,
            solo,
            locked,
            is_3d,
            clips,
            preserved,
        },
        clip_index_map,
    )
}

pub(crate) fn parse_audio_track(
    val: &Value,
    index: usize,
    fps: u32,
    warnings: &mut Vec<String>,
) -> (AudioTrack, Vec<Option<usize>>) {
    let Some(obj) = val.as_object() else {
        return (
            AudioTrack {
                id: Uuid::new_v4(),
                name: format!("Audio {}", index + 1),
                enabled: true,
                muted: false,
                solo: false,
                locked: false,
                clips: Vec::new(),
                preserved: BTreeMap::new(),
            },
            Vec::new(),
        );
    };

    let enabled = obj.get("enabled").and_then(value_as_bool).unwrap_or(true);
    // Zoidium persists audio track mute as `enabled: false` (no separate `muted` field).
    let muted = obj.get("muted").and_then(value_as_bool).unwrap_or(!enabled);
    let solo = obj
        .get("zoidiumSolo")
        .or_else(|| obj.get("solo"))
        .and_then(value_as_bool)
        .unwrap_or(false);
    let locked = obj
        .get("zoidiumLocked")
        .or_else(|| obj.get("locked"))
        .and_then(value_as_bool)
        .unwrap_or(false);
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("Audio {}", index + 1));

    let mut clips = Vec::new();
    let mut clip_index_map = Vec::new();
    if let Some(arr) = obj.get("clips").and_then(Value::as_array) {
        clip_index_map.reserve(arr.len());
        for clip_val in arr {
            if let Some(clip) = parse_audio_clip(clip_val, fps, warnings) {
                clip_index_map.push(Some(clips.len()));
                clips.push(clip);
            } else {
                clip_index_map.push(None);
            }
        }
    }

    let mut preserved = BTreeMap::new();
    for (k, v) in obj {
        if !matches!(
            k.as_str(),
            "type"
                | "name"
                | "enabled"
                | "muted"
                | "solo"
                | "locked"
                | "zoidiumSolo"
                | "zoidiumLocked"
                | "clips"
        ) {
            preserved.insert(k.clone(), v.clone());
        }
    }

    (
        AudioTrack {
            id: Uuid::new_v4(),
            name,
            enabled,
            muted,
            solo,
            locked,
            clips,
            preserved,
        },
        clip_index_map,
    )
}

use super::*;

pub(crate) fn parse_constraints(
    props: &Map<String, Value>,
    is_camera_or_light: bool,
    plugins: &mut BTreeSet<String>,
) -> ObjectConstraints {
    let mut constraints = ObjectConstraints {
        zoidium_id: prop_str(props, "zoidiumId").filter(|s| !s.is_empty()),
        track_to: None,
        follow: None,
    };

    if let Some(target_id) = prop_str(props, "zoidiumTrackTo").filter(|s| !s.is_empty()) {
        plugins.insert("constraints".to_owned());
        // Zoidium constraint-properties.js:99: default trackAxis is 5 (-Z) for cameras & lights, 2 (+Z) otherwise.
        let default_track_axis = if is_camera_or_light { 5 } else { 2 };
        constraints.track_to = Some(TrackToConstraint {
            target_id,
            track_axis: props
                .get("zoidiumTrackAxis")
                .and_then(value_as_u32)
                .unwrap_or(default_track_axis),
            up_axis: props
                .get("zoidiumUpAxis")
                .and_then(value_as_u32)
                .unwrap_or(1),
            // Zoidium constraint-properties.js:128: zoidiumInfluence is stored in percent [0, 100], default 100.
            influence: props.get("zoidiumInfluence").map_or_else(
                || PropertyTrack::number(100.0),
                |v| parse_property_track(v, PropertyValue::Number(100.0)),
            ),
        });
    }

    if let Some(target_id) = prop_str(props, "zoidiumFollow").filter(|s| !s.is_empty()) {
        plugins.insert("constraints".to_owned());
        constraints.follow = Some(FollowConstraint {
            target_id,
            space: props
                .get("zoidiumFollowSpace")
                .and_then(value_as_u32)
                .unwrap_or(0),
            follow_position: props
                .get("zoidiumFollowPosition")
                .and_then(value_as_u32)
                .unwrap_or(1)
                != 0,
            follow_rotation: props
                .get("zoidiumFollowRotation")
                .and_then(value_as_u32)
                .unwrap_or(1)
                != 0,
            // Zoidium follow-properties.js:28: zoidiumFollowScale defaults to 1 (On).
            follow_scale: props
                .get("zoidiumFollowScale")
                .and_then(value_as_u32)
                .unwrap_or(1)
                != 0,
            position_offset: props.get("zoidiumFollowPositionOffset").map_or_else(
                || PropertyTrack::vec3([0.0, 0.0, 0.0]),
                |v| parse_property_track(v, PropertyValue::Vec3([0.0, 0.0, 0.0])),
            ),
            rotation_offset: props.get("zoidiumFollowRotationOffset").map_or_else(
                || PropertyTrack::vec3([0.0, 0.0, 0.0]),
                |v| parse_property_track(v, PropertyValue::Vec3([0.0, 0.0, 0.0])),
            ),
            scale_offset: props.get("zoidiumFollowScaleOffset").map_or_else(
                || PropertyTrack::vec3([1.0, 1.0, 1.0]),
                |v| parse_property_track(v, PropertyValue::Vec3([1.0, 1.0, 1.0])),
            ),
            fallback_pose: props.get("zoidiumFollowFallback").cloned(),
        });
    }

    constraints
}

pub(crate) fn collect_scene_object_id_maps(
    objects: &[Object3D],
    id_to_uuid: &mut BTreeMap<String, String>,
    zoidium_ids: &mut BTreeSet<String>,
    name_to_uuid: &mut BTreeMap<String, Option<String>>,
    current_uuids: &mut BTreeSet<String>,
) {
    for obj in objects {
        let new_uuid = obj.id.to_string();
        current_uuids.insert(new_uuid.clone());
        if let Some(zid) = obj.constraints.zoidium_id.as_deref()
            && !zid.is_empty()
        {
            id_to_uuid.insert(zid.to_owned(), new_uuid.clone());
            zoidium_ids.insert(zid.to_owned());
        }
        for key in ["id", "property.id"] {
            if let Some(raw_id) = obj.preserved.get(key).and_then(Value::as_str)
                && !raw_id.is_empty()
            {
                id_to_uuid
                    .entry(raw_id.to_owned())
                    .or_insert_with(|| new_uuid.clone());
            }
        }
        if !obj.name.is_empty() {
            name_to_uuid
                .entry(obj.name.clone())
                .and_modify(|slot| *slot = None)
                .or_insert_with(|| Some(new_uuid.clone()));
        }
        if let Object3DKind::Group { children, .. } = &obj.kind {
            collect_scene_object_id_maps(
                children,
                id_to_uuid,
                zoidium_ids,
                name_to_uuid,
                current_uuids,
            );
        }
    }
}

pub(crate) fn apply_scene_constraint_target_remap(
    objects: &mut [Object3D],
    id_to_uuid: &BTreeMap<String, String>,
    zoidium_ids: &BTreeSet<String>,
    name_to_uuid: &BTreeMap<String, Option<String>>,
    current_uuids: &BTreeSet<String>,
) {
    let remap_target = |target_id: &mut String| {
        if target_id.is_empty() || current_uuids.contains(target_id.as_str()) {
            return;
        }
        if Uuid::parse_str(target_id).is_ok() {
            if let Some(mapped) = id_to_uuid.get(target_id.as_str()) {
                *target_id = mapped.clone();
                return;
            }
        } else if zoidium_ids.contains(target_id.as_str()) {
            // Preserve explicit non-UUID Zoidium IDs (e.g. `"text-target-id"`) that match
            // a target object's preserved `zoidium_id`.
            return;
        } else if let Some(mapped) = id_to_uuid.get(target_id.as_str()) {
            *target_id = mapped.clone();
            return;
        }
        if let Some(Some(mapped)) = name_to_uuid.get(target_id.as_str()) {
            *target_id = mapped.clone();
        }
    };

    for obj in objects {
        if let Some(tt) = obj.constraints.track_to.as_mut() {
            remap_target(&mut tt.target_id);
        }
        if let Some(fl) = obj.constraints.follow.as_mut() {
            remap_target(&mut fl.target_id);
        }
        if let Some(zid) = obj.constraints.zoidium_id.as_deref()
            && Uuid::parse_str(zid).is_ok()
            && zid != obj.id.to_string()
        {
            obj.constraints.zoidium_id = None;
        }
        if let Object3DKind::Group { children, .. } = &mut obj.kind {
            apply_scene_constraint_target_remap(
                children,
                id_to_uuid,
                zoidium_ids,
                name_to_uuid,
                current_uuids,
            );
        }
    }
}

pub(crate) fn remap_scene_constraint_targets(objects: &mut [Object3D]) {
    let mut id_to_uuid = BTreeMap::new();
    let mut zoidium_ids = BTreeSet::new();
    let mut name_to_uuid = BTreeMap::new();
    let mut current_uuids = BTreeSet::new();
    collect_scene_object_id_maps(
        objects,
        &mut id_to_uuid,
        &mut zoidium_ids,
        &mut name_to_uuid,
        &mut current_uuids,
    );
    apply_scene_constraint_target_remap(
        objects,
        &id_to_uuid,
        &zoidium_ids,
        &name_to_uuid,
        &current_uuids,
    );
}

pub(crate) fn extract_asset_str(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    let obj = val.as_object()?;
    if let Some(v) = obj.get("value") {
        return extract_asset_str(v);
    }
    if let Some(kfs) = obj.get("keyframes").and_then(Value::as_array) {
        return kfs
            .first()
            .and_then(|kf| kf.get("value").or_else(|| kf.get("v")))
            .and_then(extract_asset_str);
    }
    None
}

pub(crate) fn extract_model_asset_id(
    obj: &Map<String, Value>,
    props: Option<&Map<String, Value>>,
) -> Option<String> {
    let model_props = props
        .and_then(|p| p.get("modelProperties"))
        .and_then(Value::as_object);
    for key in ["asset", "assetId", "model", "customGeometry", "file", "src"] {
        if let Some(id) = props.and_then(|p| p.get(key)).and_then(extract_asset_str) {
            return Some(id);
        }
        if let Some(id) = model_props
            .and_then(|mp| mp.get(key))
            .and_then(extract_asset_str)
        {
            return Some(id);
        }
        if let Some(id) = obj.get(key).and_then(extract_asset_str) {
            return Some(id);
        }
    }
    None
}

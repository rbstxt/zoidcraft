use super::*;

/// Normalizes a CM3/Zoidium dynamic property JSON object (using `keyframes` / `objects` /
/// `expression` / `animated`) into either a plain static JSON value (when constant) or a
/// serialized `PropertyTrack` (when animated or expression-driven).
pub(crate) fn normalize_preserved_plugin_prop(val: &Value) -> Value {
    let Some(map) = val.as_object() else {
        return val.clone();
    };
    if map.contains_key("static_behavior") || map.contains_key("channels") {
        return val.clone();
    }
    let looks_like_cm3_track = map.contains_key("keyframes")
        || map.contains_key("objects")
        || map.contains_key("expression")
        || map.contains_key("animated");
    if !looks_like_cm3_track {
        return val.clone();
    }
    let default_val = infer_default_value(val);
    let track = parse_property_track(val, default_val);
    if track_is_dynamic(&track) {
        serde_json::to_value(&track).unwrap_or_else(|_| val.clone())
    } else {
        property_value_to_plain_json(&track.value)
    }
}

pub(crate) fn is_known_object3d_prop_for_kind(key: &str, kind: &Object3DKind) -> bool {
    let is_core = matches!(
        key,
        "name"
            | "enabled"
            | "position"
            | "rotation"
            | "scale"
            | "eulerOrder"
            | "zoidiumUvMode"
            | "zoidiumShadowMode"
            | "zoidiumId"
            | "zoidiumTrackTo"
            | "zoidiumTrackAxis"
            | "zoidiumUpAxis"
            | "zoidiumInfluence"
            | "zoidiumFollow"
            | "zoidiumFollowSpace"
            | "zoidiumFollowPosition"
            | "zoidiumFollowRotation"
            | "zoidiumFollowScale"
            | "zoidiumFollowPositionOffset"
            | "zoidiumFollowRotationOffset"
            | "zoidiumFollowScaleOffset"
            | "zoidiumFollowFallback"
    );
    if is_core {
        return true;
    }
    match kind {
        Object3DKind::Group { .. } => {
            matches!(
                key,
                "reflectionVisibility" | "customProperties" | "userProperties" | "extraProperties"
            )
        }
        Object3DKind::Shape3D(_) => {
            matches!(key, "geometryProperties" | "zoidiumCastShadows")
        }
        Object3DKind::Model(_) => {
            matches!(
                key,
                "modelProperties"
                    | "zoidiumCastShadows"
                    | "asset"
                    | "assetId"
                    | "model"
                    | "customGeometry"
                    | "file"
                    | "src"
            )
        }
        Object3DKind::Text3D(_) => matches!(
            key,
            "text"
                | "font"
                | "size"
                | "detail"
                | "bevel"
                | "bevelSize"
                | "positionMode"
                | "spacing"
                | "characterIndexOffset"
                | "characterCountOverride"
                | "bevelSide"
                | "bevelDetail"
                | "bevelProfile"
                | "bevelTension"
                | "zoidiumTextScaleMode"
                | "zoidiumCastShadows"
        ),
        Object3DKind::Camera(_) => matches!(
            key,
            "shake"
                | "shakeAmplitude"
                | "shakeSpeed"
                | "active"
                | "projection"
                | "focalLength"
                | "filmGate"
                | "zoom"
                | "filmOffsetX"
                | "filmOffsetY"
                | "fov"
                | "near"
                | "far"
                | "depthOfField"
                | "vibrate"
                | "motionBlur"
                | "dof"
                | "dofFocusDistance"
                | "dofAperture"
                | "dofFocusAreaWidth"
                | "dofNearBlurLevel"
                | "dofFarBlurLevel"
        ),
        Object3DKind::Light(_) => matches!(
            key,
            "color"
                | "groundColor"
                | "target"
                | "intensity"
                | "angle"
                | "zoidiumCastShadows"
                | "shadowMapSize"
                | "zoidiumShadowMapSize"
                | "shadow_map_size"
                | "shadowBias"
                | "zoidiumShadowBias"
                | "shadow_bias"
        ),
        Object3DKind::Particles(_) => matches!(
            key,
            "time"
                | "number"
                | "rate"
                | "lifetime"
                | "pdist"
                | "ipos"
                | "pspread"
                | "iradius"
                | "rspread"
                | "vdist"
                | "ivel"
                | "vspread"
                | "irvel"
                | "rvspread"
                | "accel"
                | "iang"
                | "aspread"
                | "angvel"
                | "avspread"
                | "blending"
                | "texture"
                | "zoidiumCastShadows"
        ),
        Object3DKind::Dummy { .. } => false,
    }
}

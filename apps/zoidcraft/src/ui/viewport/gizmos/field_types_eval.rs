use super::*;

pub(super) const COLOR_FIELD_ACTIVE: Color32 = Color32::from_rgb(0x50, 0xe0, 0xd0);

pub(super) const FIELD_HANDLE_RADIUS_PX: f32 = 5.0;

pub(super) const FIELD_HANDLE_HIT_RADIUS_PX: f32 = 10.0;

pub(super) const FIELD_RING_SEGMENTS: usize = 32;

/// Active geometric Falloff Field shape rendered in the 3D editor viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldWireframeKind {
    Linear,
    Box,
    Sphere,
    Cylinder,
}

/// Which session property controls a falloff field's size/radius so drag handles
/// write back to the exact schema property present on the effector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldExtentProperty {
    Radius(&'static str),
    Size(&'static str),
    Scale(&'static str),
}

/// Interactive handle identifier for direct viewport manipulation of a falloff field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldEditHandle {
    Center,
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

/// Evaluated falloff field properties in effector-local space.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct EvaluatedFalloffField {
    pub kind: FieldWireframeKind,
    pub position_prop: &'static str,
    pub extent_prop: FieldExtentProperty,
    pub local_position: Vec3,
    pub rotation_deg: Vec3,
    pub local_direction: Option<Vec3>,
    pub raw_extent: Vec3,
    pub outer_half: Vec3,
    pub inner_half: Option<Vec3>,
    pub falloff_frac: f32,
}

/// World-space wireframe line segments and interactive drag handle positions for a falloff field.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FieldWireframeGeometry {
    pub kind: FieldWireframeKind,
    /// Primary solid segments (inner full-strength core when falloff is partial, else outer boundary).
    pub primary_segments: Vec<(Vec3, Vec3)>,
    /// Secondary dashed/dimmer falloff boundary segments (outer falloff shell or Linear end plane).
    pub falloff_segments: Vec<(Vec3, Vec3)>,
    pub center_world: Vec3,
    pub handles: Vec<(FieldEditHandle, Vec3)>,
}

#[derive(Debug, Clone)]
pub(super) struct FieldEditDrag {
    pub(super) clip_id: String,
    pub(super) object_id: String,
    pub(super) handle: FieldEditHandle,
    pub(super) kind: FieldWireframeKind,
    pub(super) position_prop: &'static str,
    pub(super) extent_prop: FieldExtentProperty,
    pub(super) start_pointer: Pos2,
    pub(super) init_center_world: Vec3,
    pub(super) init_plane_hit: Option<Vec3>,
    pub(super) effector_world: Mat4,
    pub(super) drag_axis_world: Vec3,
    pub(super) init_handle_screen: Pos2,
    pub(super) init_center_screen: Pos2,
    pub(super) init_local_pos: Vec3,
    pub(super) init_raw_extent: Vec3,
    pub(super) init_outer_half: Vec3,
    pub(super) changed: bool,
}

impl Default for FieldEditDrag {
    fn default() -> Self {
        Self {
            clip_id: String::new(),
            object_id: String::new(),
            handle: FieldEditHandle::Center,
            kind: FieldWireframeKind::Sphere,
            position_prop: "fieldPosition",
            extent_prop: FieldExtentProperty::Radius("fieldRadius"),
            start_pointer: Pos2::ZERO,
            init_center_world: Vec3::ZERO,
            init_plane_hit: None,
            effector_world: Mat4::IDENTITY,
            drag_axis_world: Vec3::X,
            init_handle_screen: Pos2::ZERO,
            init_center_screen: Pos2::ZERO,
            init_local_pos: Vec3::ZERO,
            init_raw_extent: Vec3::ONE,
            init_outer_half: Vec3::ONE,
            changed: false,
        }
    }
}

pub(super) fn field_edit_drag_id() -> egui::Id {
    egui::Id::unique("zc_viewport_field_edit_drag")
}

pub(super) fn reconcile_stale_field_edit_drag(
    ui: &Ui,
    session: &mut Session,
    valid_target: Option<(&str, &str)>,
) {
    let drag_id = field_edit_drag_id();
    let Some(drag) = ui.ctx().data(|d| d.get_temp::<FieldEditDrag>(drag_id)) else {
        return;
    };
    let still_valid =
        valid_target.is_some_and(|(cid, oid)| drag.clip_id == cid && drag.object_id == oid);
    if !still_valid {
        ui.ctx()
            .data_mut(|d| d.remove_temp::<FieldEditDrag>(drag_id));
        if session.history.is_in_transaction() {
            let _ = session.commit_transaction(drag.changed);
        }
    }
}

/// Returns `true` if `kind` matches an Effector / Repeater class that can carry a Falloff Field.
#[must_use]
pub(crate) fn is_field_effector_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    low.starts_with("zoidium:repeater/")
        || low.starts_with("zoidcraft:repeater/")
        || low.starts_with("zoidium:effector-plus/")
        || low.starts_with("zoidcraft:effector-plus/")
        || low.starts_with("effector-plus/")
        || low.starts_with("repeater/")
        || contains_ascii_case_insensitive(&low, b"effector")
        || contains_ascii_case_insensitive(&low, b"expresstext")
        || matches!(
            low.as_str(),
            "twist"
                | "warp"
                | "bend"
                | "shear"
                | "voronoi-fracture"
                | "fracture"
                | "plain"
                | "plain-effector"
                | "delay"
                | "delay-effector"
        )
}

/// Evaluates an effector object's active Falloff Field properties at `local_frame`.
/// Returns `None` when the object is not a field effector or its field is Infinite/None/Noise.
#[must_use]
pub(crate) fn evaluate_falloff_field(
    obj: &SessionObject3D,
    local_frame: f64,
) -> Option<EvaluatedFalloffField> {
    let props = &obj.properties;
    let has_field_prop = props.contains_key("field")
        || props.contains_key("fieldType")
        || props.contains_key("field_type");
    if !has_field_prop && !is_field_effector_kind(&obj.kind) {
        return None;
    }

    let kind = if let Some(s) =
        eval_prop_str_from_keys(props, &["field", "fieldType", "field_type"], local_frame)
    {
        match s.trim().to_ascii_lowercase().as_str() {
            "linear" | "1" => Some(FieldWireframeKind::Linear),
            "box" | "cube" | "2" => Some(FieldWireframeKind::Box),
            "sphere" | "radial" | "3" => Some(FieldWireframeKind::Sphere),
            "cylinder" | "4" => Some(FieldWireframeKind::Cylinder),
            _ => None,
        }
    } else {
        let (v, _, found) = eval_prop_from_keys_scalar(
            props,
            &["field", "fieldType", "field_type"],
            local_frame,
            0.0,
        );
        if !found {
            None
        } else {
            match v.round() as i32 {
                1 => Some(FieldWireframeKind::Linear),
                2 => Some(FieldWireframeKind::Box),
                3 => Some(FieldWireframeKind::Sphere),
                4 => Some(FieldWireframeKind::Cylinder),
                _ => None,
            }
        }
    }?;

    let position_prop =
        if props.contains_key("field_position") && !props.contains_key("fieldPosition") {
            "field_position"
        } else {
            "fieldPosition"
        };
    let local_position = eval_prop_from_keys_vec3(
        props,
        &["fieldPosition", "field_position"],
        local_frame,
        Vec3::ZERO,
    );
    let rotation_deg = eval_prop_from_keys_vec3(
        props,
        &["fieldRotation", "field_rotation"],
        local_frame,
        Vec3::ZERO,
    );
    let local_direction =
        if props.contains_key("fieldDirection") || props.contains_key("field_direction") {
            let dir = eval_prop_from_keys_vec3(
                props,
                &["fieldDirection", "field_direction"],
                local_frame,
                Vec3::ZERO,
            );
            (dir.length_squared() > 1e-6).then(|| dir.normalize())
        } else {
            None
        };

    let (extent_prop, raw_extent, outer_half) = if props.contains_key("fieldRadius")
        || props.contains_key("field_radius")
    {
        let key = if props.contains_key("fieldRadius") {
            "fieldRadius"
        } else {
            "field_radius"
        };
        let r = (eval_prop_from_keys_scalar(props, &[key], local_frame, 10.0).0 as f32)
            .abs()
            .max(0.5);
        (
            FieldExtentProperty::Radius(key),
            Vec3::splat(r),
            Vec3::splat(r),
        )
    } else if props.contains_key("fieldSize") || props.contains_key("field_size") {
        let key = if props.contains_key("fieldSize") {
            "fieldSize"
        } else {
            "field_size"
        };
        let size = eval_prop_from_keys_vec3(props, &[key], local_frame, Vec3::splat(20.0)).abs();
        let half = (size * 0.5).max(Vec3::splat(0.5));
        (
            FieldExtentProperty::Size(key),
            size.max(Vec3::splat(1.0)),
            half,
        )
    } else {
        let key = if props.contains_key("field_scale") && !props.contains_key("fieldScale") {
            "field_scale"
        } else {
            "fieldScale"
        };
        let scale = eval_prop_from_keys_vec3(
            props,
            &["fieldScale", "field_scale"],
            local_frame,
            Vec3::splat(20.0),
        )
        .abs();
        let half = (scale * 0.5).max(Vec3::splat(2.0));
        (
            FieldExtentProperty::Scale(key),
            scale.max(Vec3::splat(1.0)),
            half,
        )
    };

    let falloff_raw = eval_prop_from_keys_scalar(
        props,
        &["fieldFalloff", "field_falloff"],
        local_frame,
        100.0,
    )
    .0 as f32;
    let falloff_frac = if falloff_raw.is_finite() {
        (falloff_raw / 100.0).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let inner_half = if falloff_frac > 0.01 && falloff_frac < 0.99 {
        Some((outer_half * (1.0 - falloff_frac)).max(Vec3::splat(0.25)))
    } else {
        None
    };

    Some(EvaluatedFalloffField {
        kind,
        position_prop,
        extent_prop,
        local_position,
        rotation_deg,
        local_direction,
        raw_extent,
        outer_half,
        inner_half,
        falloff_frac,
    })
}

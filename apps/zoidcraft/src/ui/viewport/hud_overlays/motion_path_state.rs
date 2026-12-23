use super::*;

pub(crate) fn active_single_video_clip_transform(
    session: &Session,
) -> Option<ActiveVideoClipTransform> {
    if session.selection.clip_ids.len() != 1 {
        return None;
    }
    let clip_id = &session.selection.clip_ids[0];
    let (track, clip) = session
        .document()
        .video_tracks
        .iter()
        .find_map(|t| t.clips.iter().find(|c| &c.id == clip_id).map(|c| (t, c)))?;

    let frame = session.playback.current_frame;
    if frame < clip.start || frame > clip.start + clip.length {
        return None;
    }

    let local_f = frame - clip.start;
    let pos_2d = clip.properties.get("position").map_or(GeomVec2::ZERO, |p| {
        eval_prop_vec2(p, local_f, GeomVec2::ZERO)
    });
    let scale_2d = clip
        .properties
        .get("scale")
        .map_or(GeomVec2::ONE, |p| eval_prop_vec2(p, local_f, GeomVec2::ONE));
    let anchor_2d = clip.properties.get("anchor").map_or(GeomVec2::ZERO, |p| {
        eval_prop_vec2(p, local_f, GeomVec2::ZERO)
    });
    let rotation = clip
        .properties
        .get("rotation")
        .map_or(0.0, |p| eval_prop_scalar(p, local_f, 0.0) as f32);

    Some(ActiveVideoClipTransform {
        clip_id: clip.id.clone(),
        clip_start: clip.start,
        locked: track.locked,
        pos_2d,
        scale_2d,
        anchor_2d,
        rotation,
    })
}

pub(crate) fn collect_active_motion_path(session: &Session) -> Option<MotionPathTarget> {
    let (track, clip) = if session.selection.clip_ids.len() == 1 {
        let clip_id = &session.selection.clip_ids[0];
        session
            .document()
            .video_tracks
            .iter()
            .find_map(|t| t.clips.iter().find(|c| &c.id == clip_id).map(|c| (t, c)))?
    } else {
        let obj_id = session.selection.object_3d_ids.first()?;
        session.document().video_tracks.iter().find_map(|t| {
            t.clips
                .iter()
                .find(|c| c.objects_3d.iter().any(|o| &o.id == obj_id))
                .map(|c| (t, c))
        })?
    };

    let frame = session.playback.current_frame;
    if clip.length > 0.0 && (frame < clip.start || frame > clip.start + clip.length) {
        return None;
    }
    let cur_local = frame - clip.start;

    // Prefer selected 3D object's animated `position` (supports Camera, Light, Text3D, Shape3D,
    // Group, Effector, and any nested 3D object).
    for obj_id in &session.selection.object_3d_ids {
        if let Some(obj) = clip.objects_3d.iter().find(|o| &o.id == obj_id)
            && let Some(prop) = obj.properties.get("position")
            && prop.animated
            && prop.keyframes.len() >= 2
        {
            let mut kfs: Vec<MotionPathKeyframe> = prop
                .keyframes
                .iter()
                .filter_map(|k| {
                    value_to_vec3(&k.value).map(|v| MotionPathKeyframe {
                        frame: k.frame,
                        value: v,
                        tween: k.tween,
                        control_points: k.control_points,
                        continuous_tangent: k.continuous_tangent,
                    })
                })
                .collect();
            if kfs.len() < 2 {
                continue;
            }
            kfs.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            let parent_world = obj.parent_id.as_deref().map_or(Mat4::IDENTITY, |pid| {
                compute_object_3d_world_matrix(&clip.objects_3d, pid, cur_local)
            });
            return Some(MotionPathTarget {
                clip_id: clip.id.clone(),
                target_id: obj.id.clone(),
                frame_offset: clip.start,
                clip_length: clip.length,
                is_3d: true,
                locked: track.locked || prop.expression.is_some(),
                parent_id: obj.parent_id.clone(),
                parent_world,
                keyframes: kfs,
            });
        }
    }

    // Fallback to selected clip's own 2D `position` keyframes.
    if session.selection.clip_ids.len() == 1
        && let Some(prop) = clip.properties.get("position")
        && prop.animated
        && prop.keyframes.len() >= 2
    {
        let mut kfs: Vec<MotionPathKeyframe> = prop
            .keyframes
            .iter()
            .filter_map(|k| {
                value_to_vec3(&k.value).map(|v| MotionPathKeyframe {
                    frame: k.frame,
                    value: v,
                    tween: k.tween,
                    control_points: k.control_points,
                    continuous_tangent: k.continuous_tangent,
                })
            })
            .collect();
        if kfs.len() >= 2 {
            kfs.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            return Some(MotionPathTarget {
                clip_id: clip.id.clone(),
                target_id: clip.id.clone(),
                frame_offset: clip.start,
                clip_length: clip.length,
                is_3d: false,
                locked: track.locked || prop.expression.is_some(),
                parent_id: None,
                parent_world: Mat4::IDENTITY,
                keyframes: kfs,
            });
        }
    }

    None
}

pub(crate) fn write_clip_transform_vec2(
    session: &mut Session,
    clip_id: &str,
    property: &str,
    local_frame: f64,
    value: GeomVec2,
) {
    let is_animated = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip_id)
        .and_then(|c| c.properties.get(property))
        .is_some_and(|p| p.animated);

    let json_val = json!([f64::from(value.x), f64::from(value.y)]);
    if is_animated {
        let _ = session.execute(Command::SetKeyframe {
            target_id: clip_id.to_string(),
            property: property.to_string(),
            frame: local_frame.round(),
            value: json_val,
            tween: None,
        });
    } else {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: clip_id.to_string(),
            property: property.to_string(),
            value: json_val,
        });
    }
}

pub(crate) fn write_clip_transform_scalar(
    session: &mut Session,
    clip_id: &str,
    property: &str,
    local_frame: f64,
    value: f64,
) {
    let is_animated = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip_id)
        .and_then(|c| c.properties.get(property))
        .is_some_and(|p| p.animated);

    let json_val = json!(value);
    if is_animated {
        let _ = session.execute(Command::SetKeyframe {
            target_id: clip_id.to_string(),
            property: property.to_string(),
            frame: local_frame.round(),
            value: json_val,
            tween: None,
        });
    } else {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: clip_id.to_string(),
            property: property.to_string(),
            value: json_val,
        });
    }
}

/// Maps CM3 center-origin Y-up 2D layer pixels onto screen coordinates inside `canvas_rect`.
#[must_use]
pub fn layer_2d_to_screen(pos_2d: GeomVec2, canvas_rect: Rect, ratio: f32) -> Pos2 {
    pos2(
        canvas_rect.center().x + pos_2d.x * ratio,
        canvas_rect.center().y - pos_2d.y * ratio,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn hit_test_2d_handles(
    handles: &[(Transform2DHandle, Pos2)],
    pointer: Pos2,
    pivot: Pos2,
    u_min_x: f32,
    u_max_x: f32,
    u_min_y: f32,
    u_max_y: f32,
    rotation: f32,
    canvas_rect: Rect,
) -> Option<Transform2DHandle> {
    let visible_bounds = canvas_rect.expand(HANDLE_SIZE_PX * 0.5);
    for &(kind, pt) in handles {
        if visible_bounds.contains(pt) && pointer.distance(pt) <= 8.5 {
            return Some(kind);
        }
    }
    if visible_bounds.contains(pivot) && pointer.distance(pivot) <= 9.0 {
        return Some(Transform2DHandle::Anchor);
    }
    // Check inside rotated, anchor-offset bounding box for Body translation drag.
    let d = pointer - pivot;
    let (sr, cr) = (-rotation).sin_cos();
    let lx = d.x * cr + d.y * sr;
    let ly = -d.x * sr + d.y * cr;
    if lx >= u_min_x && lx <= u_max_x && ly >= u_min_y && ly <= u_max_y {
        return Some(Transform2DHandle::Body);
    }
    None
}

pub(crate) fn handle_cursor_icon(handle: Transform2DHandle) -> CursorIcon {
    match handle {
        Transform2DHandle::Body => CursorIcon::Move,
        Transform2DHandle::TopLeft | Transform2DHandle::BottomRight => CursorIcon::ResizeNwSe,
        Transform2DHandle::TopRight | Transform2DHandle::BottomLeft => CursorIcon::ResizeNeSw,
        Transform2DHandle::Top | Transform2DHandle::Bottom => CursorIcon::ResizeVertical,
        Transform2DHandle::Left | Transform2DHandle::Right => CursorIcon::ResizeHorizontal,
        Transform2DHandle::Rotate => CursorIcon::Grab,
        Transform2DHandle::Anchor => CursorIcon::AllScroll,
    }
}

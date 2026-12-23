use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_and_paint_falloff_field(
    ui: &mut Ui,
    session: &mut Session,
    state: &ViewportState,
    cam: &ResolvedCamera3D,
    panel_rect: Rect,
    canvas_rect: Rect,
    visible_canvas: Rect,
    panel_resp: &egui::Response,
    clip_id: &str,
    obj_id: &str,
    local_frame: f64,
    world: Mat4,
    origin_screen: Option<Pos2>,
    locked: bool,
    pointer_in_hud: bool,
    field: Option<&EvaluatedFalloffField>,
    action: &mut ViewportAction,
) -> bool {
    let drag_id = field_edit_drag_id();
    let mut active_drag = ui.ctx().data(|d| d.get_temp::<FieldEditDrag>(drag_id));
    if let Some(ref drag) = active_drag {
        let still_valid =
            !locked && field.is_some() && drag.clip_id == clip_id && drag.object_id == obj_id;
        if !still_valid {
            let changed = drag.changed;
            ui.ctx()
                .data_mut(|d| d.remove_temp::<FieldEditDrag>(drag_id));
            if session.history.is_in_transaction() {
                let _ = session.commit_transaction(changed);
            }
            active_drag = None;
        }
    }

    let Some(field) = field else {
        return false;
    };

    let geom = build_field_wireframe_geometry(field, world);
    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (
        pointer_pos,
        press_origin,
        primary_pressed,
        primary_down,
        modifiers,
        space_down,
        esc_pressed,
    ) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.press_origin(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.modifiers,
            !wants_kb && i.key_down(egui::Key::Space),
            !wants_kb && i.key_pressed(egui::Key::Escape),
        )
    });
    let hit_pos = if primary_pressed {
        press_origin.or(pointer_pos)
    } else {
        pointer_pos
    };

    let dragging_center = active_drag
        .as_ref()
        .is_some_and(|d| d.handle == FieldEditHandle::Center);

    // Project interactive handles; offset Center slightly with a leader line when it sits
    // directly on top of the main 3D transform gizmo origin so both remain independently grabbable.
    let mut projected_handles: Vec<(FieldEditHandle, Pos2, Vec3, Option<Pos2>)> =
        Vec::with_capacity(geom.handles.len());
    for &(handle, world_pos) in &geom.handles {
        let Some(raw_sp) = cam.project_world_point(world_pos, canvas_rect) else {
            continue;
        };
        let (sp, leader) = if handle == FieldEditHandle::Center
            && !dragging_center
            && origin_screen.is_some_and(|orig| raw_sp.distance(orig) < 18.0)
        {
            (raw_sp + vec2(-18.0, -18.0), Some(raw_sp))
        } else {
            (raw_sp, None)
        };
        projected_handles.push((handle, sp, world_pos, leader));
    }

    let hovered_handle = if active_drag.is_none()
        && matches!(state.drag_state, ViewportDragState::None)
        && !pointer_in_hud
        && !space_down
        && let Some(pos) = hit_pos
        && pointer_hits_viewport(ui, pos, panel_rect)
        && visible_canvas.contains(pos)
    {
        let mut best: Option<(FieldEditHandle, f32)> = None;
        for &(handle, sp, _, _) in &projected_handles {
            let d = pos.distance(sp);
            if d <= FIELD_HANDLE_HIT_RADIUS_PX && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((handle, d));
            }
        }
        best.map(|(h, _)| h)
    } else {
        None
    };

    let is_dragging = active_drag.is_some();
    let active_handle = active_drag.as_ref().map(|d| d.handle).or(hovered_handle);

    // Paint the 3D wireframe and drag handles clipped strictly to `visible_canvas`.
    if visible_canvas.is_positive() {
        let painter = ui.painter().with_clip_rect(visible_canvas);
        let base_col = if is_dragging {
            COLOR_FIELD_ACTIVE
        } else {
            COLOR_WIRE_FIELD_AMBER
        };
        let primary_stroke = Stroke::new(
            1.7,
            Color32::from_rgba_unmultiplied(base_col.r(), base_col.g(), base_col.b(), 235),
        );
        let falloff_stroke = Stroke::new(
            1.2,
            Color32::from_rgba_unmultiplied(base_col.r(), base_col.g(), base_col.b(), 155),
        );

        for &(a, b) in &geom.primary_segments {
            draw_3d_line(&painter, cam, canvas_rect, a, b, primary_stroke);
        }

        match geom.kind {
            FieldWireframeKind::Box | FieldWireframeKind::Linear => {
                for &(a, b) in &geom.falloff_segments {
                    draw_3d_dashed_line(&painter, cam, canvas_rect, a, b, falloff_stroke, 8);
                }
            }
            FieldWireframeKind::Sphere => {
                for (idx, &(a, b)) in geom.falloff_segments.iter().enumerate() {
                    if idx.is_multiple_of(2) {
                        draw_3d_line(&painter, cam, canvas_rect, a, b, falloff_stroke);
                    }
                }
            }
            FieldWireframeKind::Cylinder => {
                let cap_segs = FIELD_RING_SEGMENTS * 2;
                for (idx, &(a, b)) in geom.falloff_segments.iter().enumerate() {
                    if idx < cap_segs {
                        if idx.is_multiple_of(2) {
                            draw_3d_line(&painter, cam, canvas_rect, a, b, falloff_stroke);
                        }
                    } else {
                        draw_3d_dashed_line(&painter, cam, canvas_rect, a, b, falloff_stroke, 8);
                    }
                }
            }
        }

        // Paint subtle 3D cross at the field center when editing or when full-range falloff collapses inner core.
        if is_dragging || field.inner_half.is_none() {
            let cross_r = (10.0 * cam.world_units_per_px(geom.center_world, canvas_rect)).max(0.5);
            let (lx, ly, lz) = field_local_basis(field);
            let cx = normalized_or(world.transform_vector3(lx), Vec3::X) * cross_r;
            let cy = normalized_or(world.transform_vector3(ly), Vec3::Y) * cross_r;
            let cz = normalized_or(world.transform_vector3(lz), Vec3::Z) * cross_r;
            for axis in [cx, cy, cz] {
                draw_3d_line(
                    &painter,
                    cam,
                    canvas_rect,
                    geom.center_world - axis,
                    geom.center_world + axis,
                    falloff_stroke,
                );
            }
        }

        // Paint interactive drag handles.
        let dark_outline = Color32::from_rgba_unmultiplied(15, 20, 28, 225);
        for &(handle, sp, _, leader) in &projected_handles {
            if let Some(anchor) = leader {
                painter.line_segment([anchor, sp], Stroke::new(1.0, falloff_stroke.color));
            }
            let is_hot = active_handle == Some(handle);
            let col = if is_dragging && is_hot {
                COLOR_FIELD_ACTIVE
            } else if is_hot {
                COLOR_GIZMO_HOVER
            } else {
                base_col
            };
            if handle == FieldEditHandle::Center {
                let r = if is_hot {
                    FIELD_HANDLE_RADIUS_PX + 1.5
                } else {
                    FIELD_HANDLE_RADIUS_PX + 0.5
                };
                let diamond = vec![
                    pos2(sp.x, sp.y - r),
                    pos2(sp.x + r, sp.y),
                    pos2(sp.x, sp.y + r),
                    pos2(sp.x - r, sp.y),
                ];
                painter.add(Shape::convex_polygon(
                    diamond,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 230),
                    Stroke::new(1.3, dark_outline),
                ));
                if leader.is_some() {
                    painter.text(
                        sp + vec2(0.0, -(r + 6.0)),
                        Align2::CENTER_CENTER,
                        "F",
                        FontId::monospace(9.0),
                        col,
                    );
                }
            } else {
                let r = if is_hot {
                    FIELD_HANDLE_RADIUS_PX + 0.8
                } else {
                    FIELD_HANDLE_RADIUS_PX - 0.5
                };
                painter.circle_filled(sp, r + 1.1, dark_outline);
                painter.circle(
                    sp,
                    r,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 240),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
                );
            }
        }
    }

    // Start a new falloff field handle drag on primary press.
    if active_drag.is_none()
        && !locked
        && !space_down
        && matches!(state.drag_state, ViewportDragState::None)
        && let Some(h) = hovered_handle
        && let Some(pos) = hit_pos
    {
        ui.ctx().set_cursor_icon(match h {
            FieldEditHandle::Center => CursorIcon::Move,
            _ => CursorIcon::Grab,
        });
        let is_primary_double_click = panel_resp.double_clicked_by(PointerButton::Primary)
            || ui.input(|i| i.pointer.button_double_clicked(PointerButton::Primary));
        if primary_pressed
            && !(is_editing_camera_active(session) && is_primary_double_click)
            && session.begin_transaction("Edit Falloff Field").is_ok()
        {
            let init_plane_hit = if h == FieldEditHandle::Center {
                cam.screen_ray(pos, canvas_rect).and_then(|(ro, rd)| {
                    ray_plane_intersect(ro, rd, geom.center_world, cam.forward)
                })
            } else {
                None
            };
            let (init_handle_screen, handle_world) = projected_handles
                .iter()
                .find(|(hh, _, _, _)| *hh == h)
                .map_or((pos, geom.center_world), |(_, sp, wp, _)| (*sp, *wp));
            let init_center_screen = cam
                .project_world_point(geom.center_world, canvas_rect)
                .unwrap_or(pos);
            let drag_axis_world = if h == FieldEditHandle::Center {
                Vec3::ZERO
            } else {
                normalized_or(handle_world - geom.center_world, Vec3::X)
            };
            active_drag = Some(FieldEditDrag {
                clip_id: clip_id.to_owned(),
                object_id: obj_id.to_owned(),
                handle: h,
                kind: field.kind,
                position_prop: field.position_prop,
                extent_prop: field.extent_prop,
                start_pointer: pos,
                init_center_world: geom.center_world,
                init_plane_hit,
                effector_world: world,
                drag_axis_world,
                init_handle_screen,
                init_center_screen,
                init_local_pos: field.local_position,
                init_raw_extent: field.raw_extent,
                init_outer_half: field.outer_half,
                changed: false,
            });
        } else {
            return false;
        }
    }

    // Active falloff field handle drag update.
    if let Some(mut drag) = active_drag {
        if esc_pressed {
            ui.ctx()
                .data_mut(|d| d.remove_temp::<FieldEditDrag>(drag_id));
            if session.history.is_in_transaction() {
                let _ = session.cancel_transaction();
            }
            action.transform_modified = true;
            return true;
        }

        if let Some(pos) = pointer_pos {
            if !drag.changed && (pos - drag.start_pointer).length() > 0.5 {
                drag.changed = true;
            }
            if drag.changed {
                if drag.handle == FieldEditHandle::Center {
                    let next_pos = compute_field_center_drag(
                        cam,
                        canvas_rect,
                        drag.init_center_world,
                        drag.init_plane_hit,
                        drag.effector_world,
                        drag.init_local_pos,
                        drag.start_pointer,
                        pos,
                        modifiers.shift,
                    );
                    write_object_3d_vec3(
                        session,
                        &drag.object_id,
                        drag.position_prop,
                        local_frame,
                        next_pos,
                    );
                    action.transform_modified = true;
                } else {
                    let next_extent = compute_field_extent_drag(
                        cam,
                        canvas_rect,
                        drag.kind,
                        drag.handle,
                        drag.extent_prop,
                        drag.init_center_world,
                        drag.init_center_screen,
                        drag.init_handle_screen,
                        drag.effector_world,
                        drag.drag_axis_world,
                        drag.init_raw_extent,
                        drag.init_outer_half,
                        drag.start_pointer,
                        pos,
                        modifiers.shift,
                        modifiers.alt,
                    );
                    match drag.extent_prop {
                        FieldExtentProperty::Radius(prop) => {
                            write_object_3d_scalar(
                                session,
                                &drag.object_id,
                                prop,
                                local_frame,
                                next_extent.x,
                            );
                        }
                        FieldExtentProperty::Size(prop) | FieldExtentProperty::Scale(prop) => {
                            write_object_3d_vec3(
                                session,
                                &drag.object_id,
                                prop,
                                local_frame,
                                next_extent,
                            );
                        }
                    }
                    action.transform_modified = true;
                }
            }
        }

        if primary_down {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            ui.ctx().data_mut(|d| d.insert_temp(drag_id, drag));
            return true;
        }
        ui.ctx()
            .data_mut(|d| d.remove_temp::<FieldEditDrag>(drag_id));
        if session.history.is_in_transaction() {
            let _ = session.commit_transaction(drag.changed);
        }
        return true;
    }

    false
}

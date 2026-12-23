#![cfg(test)]

use super::*;

pub(crate) fn make_shape_plus_rect_session(closed: bool) -> (Session, String, PathContourSource) {
    let mut session = Session::new();
    let track_id = session.document().video_tracks[0].id.clone();
    let res = session
        .execute(Command::AddClip {
            track_id,
            kind: "zoidium:shape-plus/shape-layer".to_owned(),
            name: Some("Bezier Test".to_owned()),
            start: 0.0,
            length: 120.0,
        })
        .expect("add shape-plus clip");
    let clip_id = res["clip_id"].as_str().expect("clip_id").to_owned();
    let clip_uuid = Uuid::parse_str(&clip_id).expect("clip uuid");
    let payload = json!({
        "schemaVersion": 1, "renderVersion": 1, "nextId": 5,
        "contents": [{
            "id": "s1", "kind": "group",
            "properties": { "name": "Group 1", "enabled": 1, "anchor": [0.0, 0.0], "position": [0.0, 0.0], "scale": [1.0, 1.0], "rotation": 0.0, "opacity": 1.0 },
            "contents": [{
                "id": "s2", "kind": "path",
                "vertexIds": ["v1", "v2", "v3", "v4"],
                "vertexModes": { "v1": "corner", "v2": "corner", "v3": "smooth", "v4": "smooth" },
                "properties": {
                    "name": "Path", "enabled": 1, "closed": if closed { 1 } else { 0 },
                    "path": [
                        -300.0, -150.0, 0.0, 0.0, 0.0, 0.0,
                         300.0, -150.0, 0.0, 0.0, 0.0, 0.0,
                         300.0,  150.0, 0.0, -30.0, 0.0, 30.0,
                        -300.0,  150.0, 0.0, 30.0, 0.0, -30.0
                    ]
                }
            }]
        }]
    });
    session
        .execute(Command::UpdateShapePlusPayload {
            clip_id: clip_uuid,
            payload,
        })
        .expect("payload");
    let _ = session.selection.select_clip(
        clip_id.clone(),
        Some("zoidium:shape-plus/shape-layer"),
        false,
    );
    session.playback.editing_camera = false;
    (
        session,
        clip_id,
        PathContourSource::ShapePlus {
            item_id: "s2".to_owned(),
        },
    )
}

pub(crate) fn run_step(
    ctx: &egui::Context,
    session: &mut Session,
    state: &mut ViewportState,
    time: f64,
    modifiers: egui::Modifiers,
    mut events: Vec<egui::Event>,
) -> ViewportAction {
    let palette = ThemePalette::default();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    events.insert(0, egui::Event::ModifiersChanged(modifiers));
    let raw = egui::RawInput {
        screen_rect: Some(screen_rect),
        time: Some(time),
        events,
        focused: true,
        ..Default::default()
    };
    let mut action = ViewportAction::default();
    let mut full = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                action = show_viewport(ui, session, state, None, &palette);
            });
    });
    full.textures_delta.clear();
    action
}

pub(crate) fn click(pos: Pos2, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: true,
            modifiers,
        },
        egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        },
    ]
}

pub(crate) fn add_rect_mask(
    session: &mut Session,
    clip_uuid: Uuid,
    id: &str,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> PathContourSource {
    let path = zc_session::path_model::new_path(
        &[
            zc_session::path_model::PathVertex::corner([x0, y0]),
            zc_session::path_model::PathVertex::corner([x1, y0]),
            zc_session::path_model::PathVertex::corner([x1, y1]),
            zc_session::path_model::PathVertex::corner([x0, y1]),
        ],
        vec!["corner".to_owned(); 4],
        true,
    );
    let mut mask = zc_session::path_model::new_layer_mask(0, &path);
    mask.id = id.to_owned();
    session
        .execute(Command::AddLayerMask {
            clip_id: clip_uuid,
            mask,
        })
        .expect("add mask");
    PathContourSource::LayerMask {
        mask_id: id.to_owned(),
    }
}

#[test]
pub(crate) fn multi_vertex_shift_click_marquee_and_simultaneous_drag() {
    let ctx = egui::Context::default();
    let (mut session, clip_id, source) = make_shape_plus_rect_session(true);
    let mut state = ViewportState::new();
    state.active_draw_tool = Some(1);
    let (v0_s, v1_s, v2_s) = (pos2(220.0, 230.0), pos2(420.0, 230.0), pos2(420.0, 130.0));
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        click(v0_s, egui::Modifiers::NONE),
    );
    assert_eq!(
        state.selected_vertex_indices_for(&clip_id, &source),
        BTreeSet::from([0])
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.04,
        egui::Modifiers::SHIFT,
        click(v1_s, egui::Modifiers::SHIFT),
    );
    assert_eq!(
        state.selected_vertex_indices_for(&clip_id, &source),
        BTreeSet::from([0, 1])
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.08,
        egui::Modifiers::SHIFT,
        click(v1_s, egui::Modifiers::SHIFT),
    );
    assert_eq!(
        state.selected_vertex_indices_for(&clip_id, &source),
        BTreeSet::from([0])
    );
    // Marquee over {2, 3}, then drag v2 by (+30, -15) px -> (+90, +45) in Shape+ coords.
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.12,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(pos2(200.0, 110.0)),
            egui::Event::PointerButton {
                pos: pos2(200.0, 110.0),
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.14,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(pos2(440.0, 150.0))],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.16,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerButton {
            pos: pos2(440.0, 150.0),
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(
        state.selected_vertex_indices_for(&clip_id, &source),
        BTreeSet::from([2, 3])
    );
    let drag_end = pos2(v2_s.x + 30.0, v2_s.y - 15.0);
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.18,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(v2_s),
            egui::Event::PointerButton {
                pos: v2_s,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let act = run_step(
        &ctx,
        &mut session,
        &mut state,
        0.20,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(drag_end)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.22,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerButton {
            pos: drag_end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(act.transform_modified);
    let verts = &collect_editable_contours_for_clip(&session, &clip_id, 0.0)[0].vertices;
    assert!((verts[2].point[0] - 390.0).abs() < 2.0 && (verts[2].point[1] - 195.0).abs() < 2.0);
    assert!((verts[1].point[0] - 300.0).abs() < 1e-3);
}

#[test]
pub(crate) fn shift_select_and_drag_across_two_masks_is_one_undo_step() {
    let ctx = egui::Context::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let clip_uuid = Uuid::parse_str(&clip_id).expect("uuid");
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = false;
    let m1 = add_rect_mask(&mut session, clip_uuid, "m1", 300.0, 270.0, 600.0, 540.0);
    let m2 = add_rect_mask(&mut session, clip_uuid, "m2", 1200.0, 270.0, 1500.0, 540.0);
    let mut state = ViewportState::new();
    state.active_draw_tool = Some(1);

    // On 640x360 (scale 1/3): m1.v0 = (100, 90), m2.v0 = (400, 90).
    let (p1, p2) = (pos2(100.0, 90.0), pos2(400.0, 90.0));
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        click(p1, egui::Modifiers::NONE),
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.04,
        egui::Modifiers::SHIFT,
        click(p2, egui::Modifiers::SHIFT),
    );
    assert_eq!(
        state.selected_vertex_indices_for(&clip_id, &m1),
        BTreeSet::from([0])
    );
    assert_eq!(
        state.selected_vertex_indices_for(&clip_id, &m2),
        BTreeSet::from([0])
    );

    let undo_before = session.history.undo_len();
    let drag_end = pos2(p1.x + 20.0, p1.y + 10.0);
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.08,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(p1),
            egui::Event::PointerButton {
                pos: p1,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.10,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(drag_end)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.12,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerButton {
            pos: drag_end,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(
        session.history.undo_len(),
        undo_before + 1,
        "multi-mask drag must be one undo step"
    );
    let cs = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert!(
        (cs[0].vertices[0].point[0] - 360.0).abs() < 3.0
            && (cs[0].vertices[0].point[1] - 300.0).abs() < 3.0
    );
    assert!(
        (cs[1].vertices[0].point[0] - 1260.0).abs() < 3.0
            && (cs[1].vertices[0].point[1] - 300.0).abs() < 3.0
    );
}

#[test]
pub(crate) fn pen_adds_point_on_animated_mask_and_deletes_vertex_on_hover() {
    let ctx = egui::Context::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let clip_uuid = Uuid::parse_str(&clip_id).expect("uuid");
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = false;
    let m1 = add_rect_mask(
        &mut session,
        clip_uuid,
        "m_anim",
        480.0,
        270.0,
        1440.0,
        810.0,
    );
    session
        .edit_path(clip_uuid, &to_path_target(&m1), |p| {
            p.set_animated(true, 0.0)?;
            p.toggle_key(20.0)
        })
        .expect("animate mask");
    let mut state = ViewportState::new();
    state.active_draw_tool = Some(0); // Pen tool

    // Click midpoint of top segment (screen 320, 90) -> inserts 5th vertex on BOTH keyframes.
    let mid_s = pos2(320.0, 90.0);
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(mid_s)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.02,
        egui::Modifiers::NONE,
        click(mid_s, egui::Modifiers::NONE),
    );
    let path_after_add = session
        .editable_path(clip_uuid, &to_path_target(&m1))
        .expect("path");
    assert_eq!(
        zc_session::path_model::path_key_frames(&path_after_add.track),
        vec![0.0, 20.0]
    );
    assert_eq!(path_after_add.vertices_at(0.0).len(), 5);
    assert_eq!(path_after_add.vertices_at(20.0).len(), 5);

    // Hover & click vertex 0 (screen 160, 90) -> deletes vertex across BOTH keyframes.
    let v0_s = pos2(160.0, 90.0);
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.06,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(v0_s)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.08,
        egui::Modifiers::NONE,
        click(v0_s, egui::Modifiers::NONE),
    );
    let path_after_del = session
        .editable_path(clip_uuid, &to_path_target(&m1))
        .expect("path");
    assert_eq!(path_after_del.vertices_at(0.0).len(), 4);
    assert_eq!(path_after_del.vertices_at(20.0).len(), 4);
}

#[test]
pub(crate) fn snapping_hits_frame_center_and_cmd_disables_it() {
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let targets = collect_snap_targets(canvas, None, &[], 1920.0, 1080.0, &|_, _| false);
    let near_center = pos2(323.0, 177.0);
    let snapped =
        snap_screen_point_with_guides(near_center, &targets, PATH_SNAP_THRESHOLD_PX, false);
    assert_eq!(snapped.snapped, pos2(320.0, 180.0));
    assert_eq!(snapped.guides.len(), 2);
    let disabled =
        snap_screen_point_with_guides(near_center, &targets, PATH_SNAP_THRESHOLD_PX, true);
    assert_eq!(disabled.snapped, near_center);
    assert!(disabled.guides.is_empty());
}

#[test]
pub(crate) fn vertex_tangent_modes_smooth_symmetric_and_alt_break() {
    let mut v = BezierVertex2D {
        point: [0.0, 0.0],
        in_h: [-20.0, 0.0],
        out_h: [40.0, 0.0],
    };
    let mut mode = "smooth".to_owned();
    let mut broken = None;
    let init_in = v.in_h;
    apply_handle_drag(
        &mut v,
        &mut mode,
        false,
        [0.0, 50.0],
        false,
        &mut broken,
        init_in,
    );
    assert_eq!(mode, "smooth");
    assert!((v.out_h[0] - 0.0).abs() < 1e-6 && (v.out_h[1] - 50.0).abs() < 1e-6);
    assert!((v.in_h[0] - 0.0).abs() < 1e-6 && (v.in_h[1] - (-20.0)).abs() < 1e-6);

    let mut mode_sym = "symmetric".to_owned();
    let sym_init_in = v.in_h;
    apply_handle_drag(
        &mut v,
        &mut mode_sym,
        false,
        [30.0, 40.0],
        false,
        &mut broken,
        sym_init_in,
    );
    assert_eq!(mode_sym, "symmetric");
    assert!((v.in_h[0] - (-30.0)).abs() < 1e-6 && (v.in_h[1] - (-40.0)).abs() < 1e-6);

    let frozen_in = v.in_h;
    apply_handle_drag(
        &mut v,
        &mut mode_sym,
        false,
        [60.0, -10.0],
        true,
        &mut broken,
        frozen_in,
    );
    assert_eq!(mode_sym, "corner");
    assert!((v.out_h[0] - 60.0).abs() < 1e-6 && (v.out_h[1] - (-10.0)).abs() < 1e-6);
    assert!((v.in_h[0] - frozen_in[0]).abs() < 1e-6 && (v.in_h[1] - frozen_in[1]).abs() < 1e-6);

    let mut verts = vec![
        BezierVertex2D {
            point: [0.0, 0.0],
            in_h: [0.0, 0.0],
            out_h: [0.0, 0.0],
        },
        BezierVertex2D {
            point: [100.0, 0.0],
            in_h: [0.0, 0.0],
            out_h: [0.0, 0.0],
        },
        BezierVertex2D {
            point: [100.0, 100.0],
            in_h: [0.0, 0.0],
            out_h: [0.0, 0.0],
        },
    ];
    let mut modes = vec!["corner".to_owned(); 3];
    apply_vertex_mode_to_contour(&mut verts, &mut modes, 1, "symmetric", true);
    assert_eq!(modes[1], "symmetric");
    assert!(verts[1].out_h[0].hypot(verts[1].out_h[1]) > 10.0);
    assert!((verts[1].in_h[0] + verts[1].out_h[0]).abs() < 1e-6);
    assert!((verts[1].in_h[1] + verts[1].out_h[1]).abs() < 1e-6);
    apply_vertex_mode_to_contour(&mut verts, &mut modes, 1, "corner", true);
    assert_eq!(modes[1], "corner");
    assert_eq!(verts[1].in_h, [0.0, 0.0]);
    assert_eq!(verts[1].out_h, [0.0, 0.0]);
}

#[test]
pub(crate) fn delete_key_removes_selected_vertices_respects_min_count_and_consumes_key() {
    let ctx = egui::Context::default();
    let (mut session, clip_id, source) = make_shape_plus_rect_session(true);
    let mut state = ViewportState::new();
    state.active_draw_tool = Some(1);
    state.set_path_vertex_selection(
        clip_id.clone(),
        source.clone(),
        BTreeSet::from([1, 3]),
        Some(1),
    );

    let palette = ThemePalette::default();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let press_key =
        |session: &mut Session, state: &mut ViewportState, time: f64, key: egui::Key| {
            let mut key_still_present = true;
            let raw = egui::RawInput {
                screen_rect: Some(screen_rect),
                time: Some(time),
                events: vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                focused: true,
                ..Default::default()
            };
            let mut act = ViewportAction::default();
            let mut full = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        act = show_viewport(ui, session, state, None, &palette);
                        key_still_present = ui.input(|i| i.key_pressed(key));
                    });
            });
            full.textures_delta.clear();
            (act, key_still_present)
        };

    let (act, still) = press_key(&mut session, &mut state, 0.02, egui::Key::Delete);
    assert!(act.transform_modified);
    assert_eq!(
        collect_editable_contours_for_clip(&session, &clip_id, 0.0)[0]
            .vertices
            .len(),
        2
    );
    assert!(!still, "Delete key must be consumed");

    let (act2, still2) = press_key(&mut session, &mut state, 0.04, egui::Key::Backspace);
    assert!(!act2.transform_modified);
    assert_eq!(
        collect_editable_contours_for_clip(&session, &clip_id, 0.0)[0]
            .vertices
            .len(),
        2
    );
    assert!(!still2);
}

#[test]
pub(crate) fn multi_vertex_free_transform_box_scales_and_rotates_selected_vertices_and_handles() {
    let ctx = egui::Context::default();
    let (mut session, clip_id, source) = make_shape_plus_rect_session(true);
    let mut state = ViewportState::new();
    state.active_draw_tool = Some(1);
    state.set_path_vertex_selection(
        clip_id.clone(),
        source.clone(),
        BTreeSet::from([2, 3]),
        Some(2),
    );
    let clip_tf = active_single_video_clip_transform(&session).expect("clip tf");
    let canvas_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let sel_map = BTreeMap::from([(source, BTreeSet::from([2, 3]))]);
    let contours = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    let bbox = compute_multi_selected_vertices_box(
        &clip_tf,
        &contours,
        &sel_map,
        canvas_rect,
        1920.0,
        1080.0,
    )
    .expect("bounding box");

    let tr = bbox.rect.right_top();
    let tr_drag = pos2(tr.x + 50.0, tr.y - 24.0);
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(tr)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.02,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(tr),
            egui::Event::PointerButton {
                pos: tr,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let scale_act = run_step(
        &ctx,
        &mut session,
        &mut state,
        0.04,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(tr_drag)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.06,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerButton {
            pos: tr_drag,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(scale_act.transform_modified);
    let scaled = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert!(scaled[0].vertices[2].point[0] > 350.0);
    assert!(scaled[0].vertices[2].out_h[1].abs() > 40.0);
    assert!((scaled[0].vertices[0].point[0] - (-300.0)).abs() < 1e-3);

    let bbox2 = compute_multi_selected_vertices_box(
        &clip_tf,
        &scaled,
        &sel_map,
        canvas_rect,
        1920.0,
        1080.0,
    )
    .expect("bounding box after scale");
    let rot_h = bbox2.rotate_handle;
    let rot_90 = pos2(bbox2.pivot.x + (bbox2.pivot.y - rot_h.y), bbox2.pivot.y);
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.08,
        egui::Modifiers::SHIFT,
        vec![
            egui::Event::PointerMoved(rot_h),
            egui::Event::PointerButton {
                pos: rot_h,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::SHIFT,
            },
        ],
    );
    let rot_act = run_step(
        &ctx,
        &mut session,
        &mut state,
        0.10,
        egui::Modifiers::SHIFT,
        vec![egui::Event::PointerMoved(rot_90)],
    );
    run_step(
        &ctx,
        &mut session,
        &mut state,
        0.12,
        egui::Modifiers::SHIFT,
        vec![egui::Event::PointerButton {
            pos: rot_90,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::SHIFT,
        }],
    );
    assert!(rot_act.transform_modified);
    let rotated = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert!((rotated[0].vertices[2].point[1] - rotated[0].vertices[3].point[1]).abs() > 200.0);
    assert!((rotated[0].vertices[0].point[0] - (-300.0)).abs() < 1e-3);
}

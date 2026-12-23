use super::*;

#[test]
pub(crate) fn headless_shape_plus_pen_tool_click_drag_close_commits_valid_payload() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let track_id = session.document().video_tracks[0].id.clone();

    // Add a Shape+ clip.
    let res = session
        .execute(Command::AddClip {
            track_id,
            kind: "zoidium:shape-plus/shape-layer".to_owned(),
            name: Some("Vector Layer".to_owned()),
            start: 0.0,
            length: 120.0,
        })
        .expect("add shape-plus clip");
    let clip_id = res
        .get("clip_id")
        .and_then(Value::as_str)
        .expect("clip_id")
        .to_owned();
    let _ = session.selection.select_clip(
        clip_id.clone(),
        Some("zoidium:shape-plus/shape-layer"),
        false,
    );
    session.playback.editing_camera = false;

    let mut state = ViewportState::new();
    state.active_draw_tool = Some(0); // Pen tool

    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                events: Vec<egui::Event>|
     -> ViewportAction {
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
    };

    let p0 = pos2(220.0, 140.0);
    let p1 = pos2(420.0, 140.0);
    let p1_handle = pos2(450.0, 170.0);
    let p2 = pos2(320.0, 260.0);

    // Prime layout.
    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(p0)],
    );

    // Vertex 0: sharp click.
    step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(
        state.pen_draft.as_ref().map(|d| d.vertices.len()),
        Some(1),
        "after p0 press"
    );
    step(
        &mut session,
        &mut state,
        0.04,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );

    // Vertex 1: click + drag to pull symmetric Bezier handles.
    step(
        &mut session,
        &mut state,
        0.06,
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
    step(
        &mut session,
        &mut state,
        0.08,
        vec![egui::Event::PointerMoved(p1_handle)],
    );
    step(
        &mut session,
        &mut state,
        0.10,
        vec![
            egui::Event::PointerMoved(p1_handle),
            egui::Event::PointerButton {
                pos: p1_handle,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(
        state.pen_draft.as_ref().map(|d| d.vertices.len()),
        Some(2),
        "after p1 drag"
    );

    // Vertex 2: sharp click.
    step(
        &mut session,
        &mut state,
        0.12,
        vec![
            egui::Event::PointerMoved(p2),
            egui::Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    step(
        &mut session,
        &mut state,
        0.14,
        vec![
            egui::Event::PointerMoved(p2),
            egui::Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(
        state.pen_draft.as_ref().map(|d| d.vertices.len()),
        Some(3),
        "after p2 click"
    );

    // Close contour by clicking p0 again.
    let close_act = step(
        &mut session,
        &mut state,
        0.16,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        close_act.transform_modified,
        "expected close_act.transform_modified=true; pen_draft={:?}, is_sp={}, clip_tf_exists={}, vc_kind={:?}",
        state.pen_draft,
        is_clip_shape_plus(&session, &clip_id),
        active_single_video_clip_transform(&session).is_some(),
        find_project_video_clip(&session, &clip_id).map(|v| &v.layer.kind)
    );
    assert!(state.pen_draft.is_none());

    // Inspect committed Shape+ payload and validate against canonical Shape+ validator!
    let vc = find_project_video_clip(&session, &clip_id).expect("shape plus video clip");
    let LayerKind::Plugin { payload, .. } = &vc.layer.kind else {
        panic!("expected Plugin layer kind");
    };
    assert!(
        zc_render::shape_plus::validate_shape_plus_payload(payload).is_ok(),
        "committed Shape+ payload must pass canonical validator: {payload}"
    );
    let contours = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert!(
        contours.iter().any(|c| c.closed
            && c.vertices.len() == 3
            && c.vertices[1].out_h[0].hypot(c.vertices[1].out_h[1]) > 5.0),
        "expected closed 3-vertex Shape+ path with curved vertex 1 handles"
    );
}

#[test]
pub(crate) fn layer_mask_vertex_drag_and_de_casteljau_split_emit_update_layer_mask() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let clip_uuid = Uuid::parse_str(&clip_id).expect("clip uuid");
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = false;

    // Add a rectangular LayerMask in [0..1920, 0..1080] mask space.
    let mask = LayerMask {
        id: "mask-test-1".to_owned(),
        name: "Mask 1".to_owned(),
        enabled: true,
        mode: MaskMode::Add,
        invert: false,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        closed: true,
        locked: false,
        outline_color: "#58a6ff".to_owned(),
        vertex_ids: vec![
            "v1".to_owned(),
            "v2".to_owned(),
            "v3".to_owned(),
            "v4".to_owned(),
        ],
        vertex_modes: BTreeMap::new(),
        path: PropertyTrack::constant(PropertyValue::Json(json!([
            480.0, 270.0, 0.0, 0.0, 0.0, 0.0, 1440.0, 270.0, 0.0, 0.0, 0.0, 0.0, 1440.0, 810.0,
            0.0, 0.0, 0.0, 0.0, 480.0, 810.0, 0.0, 0.0, 0.0, 0.0
        ]))),
        preserved: BTreeMap::new(),
    };
    session
        .execute(Command::AddLayerMask {
            clip_id: clip_uuid,
            mask,
        })
        .expect("add layer mask");

    let mut state = ViewportState::new();
    state.active_draw_tool = Some(1); // Bezier/Vertex Edit tool

    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                events: Vec<egui::Event>|
     -> ViewportAction {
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
    };

    // Screen mapping: 640x360 = 1/3 scale of 1920x1080.
    // v1 = (480, 270) -> screen (160, 90); top segment midpoint -> screen (320, 90).
    let v1_s = pos2(160.0, 90.0);
    let v1_drag_to = pos2(190.0, 105.0);
    let top_mid_s = pos2(335.0, 97.5);

    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(v1_s)],
    );
    // 1. Drag vertex 0.
    step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(v1_s),
            egui::Event::PointerButton {
                pos: v1_s,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let drag_act = step(
        &mut session,
        &mut state,
        0.04,
        vec![egui::Event::PointerMoved(v1_drag_to)],
    );
    step(
        &mut session,
        &mut state,
        0.06,
        vec![
            egui::Event::PointerMoved(v1_drag_to),
            egui::Event::PointerButton {
                pos: v1_drag_to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(drag_act.transform_modified);
    let after_drag = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert!((after_drag[0].vertices[0].point[0] - 570.0).abs() < 3.0);
    assert!((after_drag[0].vertices[0].point[1] - 315.0).abs() < 3.0);

    // 2. Click on the top Bezier segment to split it via De Casteljau subdivision.
    let split_act = step(
        &mut session,
        &mut state,
        0.10,
        vec![
            egui::Event::PointerMoved(top_mid_s),
            egui::Event::PointerButton {
                pos: top_mid_s,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    step(
        &mut session,
        &mut state,
        0.12,
        vec![
            egui::Event::PointerMoved(top_mid_s),
            egui::Event::PointerButton {
                pos: top_mid_s,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(split_act.transform_modified);
    let after_split = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert_eq!(
        after_split[0].vertices.len(),
        5,
        "De Casteljau split on segment must insert 1 vertex (4 -> 5)"
    );

    // Verify exact De Casteljau midpoint preservation on a curved cubic.
    let a = BezierVertex2D {
        point: [0.0, 0.0],
        in_h: [0.0, 0.0],
        out_h: [40.0, 120.0],
    };
    let b = BezierVertex2D {
        point: [200.0, 0.0],
        in_h: [-40.0, 120.0],
        out_h: [0.0, 0.0],
    };
    let orig_mid = eval_cubic_point_2d(&a, &b, 0.5);
    let (a2, mid, b2) = subdivide_cubic_bezier(&a, &b, 0.5);
    assert!((mid.point[0] - orig_mid[0]).abs() < 1e-6);
    assert!((mid.point[1] - orig_mid[1]).abs() < 1e-6);
    let orig_quarter = eval_cubic_point_2d(&a, &b, 0.25);
    let left_half = eval_cubic_point_2d(&a2, &mid, 0.5);
    assert!((left_half[0] - orig_quarter[0]).abs() < 1e-6);
    assert!((left_half[1] - orig_quarter[1]).abs() < 1e-6);
    let orig_three_quarter = eval_cubic_point_2d(&a, &b, 0.75);
    let right_half = eval_cubic_point_2d(&mid, &b2, 0.5);
    assert!((right_half[0] - orig_three_quarter[0]).abs() < 1e-6);
    assert!((right_half[1] - orig_three_quarter[1]).abs() < 1e-6);
}

#[test]
pub(crate) fn anchor_drag_2d_and_canvas_snapping_math() {
    // 1. Anchor drag with position compensation keeps any layer point visually stationary.
    let init_anchor = GeomVec2::new(10.0, -20.0);
    let init_pos = GeomVec2::new(50.0, 30.0);
    let scale = GeomVec2::new(2.0, 0.5);
    let rot = 0.4_f32;
    let world_delta = GeomVec2::new(40.0, -15.0);
    let (new_anchor, new_pos) =
        compute_anchor_drag_2d(init_anchor, init_pos, scale, rot, world_delta, true);

    let eval_world = |q: GeomVec2, pos: GeomVec2, anchor: GeomVec2| -> GeomVec2 {
        let ds = GeomVec2::new((q.x - anchor.x) * scale.x, (q.y - anchor.y) * scale.y);
        let (sr, cr) = rot.sin_cos();
        GeomVec2::new(pos.x + ds.x * cr - ds.y * sr, pos.y + ds.x * sr + ds.y * cr)
    };
    let probe = GeomVec2::new(123.0, -45.0);
    let before = eval_world(probe, init_pos, init_anchor);
    let after = eval_world(probe, new_pos, new_anchor);
    assert!(
        (before.x - after.x).abs() < 1e-3 && (before.y - after.y).abs() < 1e-3,
        "compensated anchor drag must keep layer pixels stationary: before={before:?}, after={after:?}"
    );

    // 2. Canvas snapping to center (0, 0) and Rule of Thirds (seq_w/6 = 320, seq_h/6 = 180).
    let snap_center = snap_2d_position(
        GeomVec2::new(4.0, -3.5),
        GeomVec2::new(0.5, 0.5),
        GeomVec2::ZERO,
        0.0,
        1920.0,
        1080.0,
        10.0,
    );
    assert!((snap_center.snapped_pos.x - 0.0).abs() < 1e-4);
    assert!((snap_center.snapped_pos.y - 0.0).abs() < 1e-4);
    assert_eq!(snap_center.guide_x, Some(0.0));
    assert_eq!(snap_center.guide_y, Some(0.0));

    let snap_thirds = snap_2d_position(
        GeomVec2::new(324.0, -176.0),
        GeomVec2::new(0.25, 0.25),
        GeomVec2::ZERO,
        0.0,
        1920.0,
        1080.0,
        10.0,
    );
    assert!((snap_thirds.snapped_pos.x - 320.0).abs() < 1e-4);
    assert!((snap_thirds.snapped_pos.y - (-180.0)).abs() < 1e-4);
    assert_eq!(snap_thirds.guide_x, Some(320.0));
    assert_eq!(snap_thirds.guide_y, Some(-180.0));
}

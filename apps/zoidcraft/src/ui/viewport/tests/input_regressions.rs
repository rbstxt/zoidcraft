use super::*;

#[test]
pub(crate) fn fast_flick_on_2d_corner_handle_uses_press_origin_and_scales_instead_of_body_move() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let track_id = session.document().video_tracks[0].id.clone();
    session
        .execute(Command::AddClip {
            track_id,
            kind: "shape_layer".to_string(),
            name: Some("FlickRect".to_string()),
            start: 0.0,
            length: 120.0,
        })
        .expect("add 2D video clip");
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.selection.select_clip(&clip_id, None, false);
    session.playback.transform_controls_2d = true;
    session.playback.editing_camera = false;

    let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let mut state = ViewportState::new();
    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                events: Vec<egui::Event>|
     -> ViewportAction {
        let mut action = ViewportAction::default();
        let raw = egui::RawInput {
            screen_rect: Some(panel),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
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

    // Scale the clip to 0.5x so its TopLeft corner handle sits strictly inside the canvas.
    let _ = session.execute(Command::SetPropertyValue {
        target_id: clip_id.clone(),
        property: "scale".to_string(),
        value: json!([0.5, 0.5]),
    });
    let _ = step(&mut session, &mut state, 0.0, vec![]);

    let seq_w = session.document().resolution[0].max(1) as f32;
    let seq_h = session.document().resolution[1].max(1) as f32;
    let canvas = compute_canvas_rect(panel, seq_w as u32, seq_h as u32);
    let ratio = canvas.width() / seq_w;
    // TopLeft corner of a 0.5x scale centered layer is at center - (0.25 * seq_w, 0.25 * seq_h) * ratio.
    let tl_corner = pos2(
        canvas.center().x - 0.25 * seq_w * ratio,
        canvas.center().y - 0.25 * seq_h * ratio,
    );
    // Simulate a fast click-drag flick: press_origin is right on TopLeft handle,
    // and pointer moves 22 px diagonally inward (> 8.5 px handle hit radius) in the SAME press frame!
    let flick_end = pos2(tl_corner.x + 22.0, tl_corner.y + 22.0);
    let act = step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(tl_corner),
            egui::Event::PointerButton {
                pos: tl_corner,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(flick_end),
        ],
    );

    assert!(
        matches!(
            &state.drag_state,
            ViewportDragState::Transform2D(d) if d.handle == Transform2DHandle::TopLeft
        ),
        "fast flick starting on TopLeft handle must grab Transform2DHandle::TopLeft (not Body), got {:?}",
        state.drag_state
    );
    assert!(act.transform_modified);

    // Position must remain unchanged (no Body fall-through), while scale shrinks from 0.5.
    let tf = active_single_video_clip_transform(&session).expect("active transform");
    assert!(
        tf.pos_2d.x.abs() < 1e-3 && tf.pos_2d.y.abs() < 1e-3,
        "corner handle flick must not move position: {:?}",
        tf.pos_2d
    );
    assert!(
        tf.scale_2d.x < 0.48 && tf.scale_2d.y < 0.48,
        "inward TopLeft flick must scale layer down, got {:?}",
        tf.scale_2d
    );
}

#[test]
pub(crate) fn fast_flick_on_3d_gizmo_axis_uses_press_origin() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            kind: "box".to_string(),
            name: Some("Box".to_string()),
            parent_id: None,
        })
        .expect("add 3D box");
    let obj_id = session.document().video_tracks[0].clips[0]
        .objects_3d
        .last()
        .expect("box object")
        .id
        .clone();
    let _ = session
        .selection
        .select_clip(&clip_id, Some("scene"), false);
    let _ = session.selection.select_object_3d(&obj_id, "box", false);
    session.playback.editing_camera = true;

    let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let mut state = ViewportState::new();
    state.gizmo_3d_mode = Gizmo3DMode::Translate;

    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                events: Vec<egui::Event>|
     -> ViewportAction {
        let mut action = ViewportAction::default();
        let raw = egui::RawInput {
            screen_rect: Some(panel),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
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
    let _ = step(&mut session, &mut state, 0.0, vec![]);

    let canvas = compute_canvas_rect(panel, 1920, 1080);
    let origin_s = state
        .camera
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin projects");
    let aspect = canvas.width() / canvas.height().max(1.0);
    let world_len = (GIZMO_SCREEN_LEN_PX
        * ResolvedCamera3D::from_editor_camera(&state.camera, aspect)
            .world_units_per_px(Vec3::ZERO, canvas))
    .max(0.05);
    let tip_x = state
        .camera
        .project_world_point(Vec3::X * world_len, canvas)
        .expect("tip_x projects");
    let press_pt = pos2(
        origin_s.x + (tip_x.x - origin_s.x) * 0.75,
        origin_s.y + (tip_x.y - origin_s.y) * 0.75,
    );
    // Coalesced fast flick 24 px off the X axis shaft in the press frame.
    let flick_pt = pos2(press_pt.x + 24.0, press_pt.y - 24.0);
    let act = step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(press_pt),
            egui::Event::PointerButton {
                pos: press_pt,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(flick_pt),
        ],
    );

    assert!(
        matches!(
            &state.drag_state,
            ViewportDragState::Gizmo3D(d) if d.handle == Gizmo3DHandle::AxisX
        ),
        "fast flick starting on 3D AxisX handle must grab Gizmo3DHandle::AxisX, got {:?}",
        state.drag_state
    );
    assert!(act.transform_modified);
}

#[test]
pub(crate) fn editing_camera_shift_left_drag_pans_and_discrete_wheel_dollies_gently() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session
        .selection
        .select_clip(&clip_id, Some("scene"), false);
    session.playback.editing_camera = true;

    let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let mut state = ViewportState::new();
    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                modifiers: egui::Modifiers,
                mut events: Vec<egui::Event>|
     -> ViewportAction {
        let mut action = ViewportAction::default();
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let raw = egui::RawInput {
            screen_rect: Some(panel),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        };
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

    let p0 = pos2(480.0, 270.0);
    let p1 = pos2(540.0, 240.0);
    let _ = step(
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(p0)],
    );

    // 1. Shift+Left-Drag must pan (shifting target & position together while preserving distance).
    let target_before = state.camera.target;
    let dist_before = state.camera.distance();
    let _ = step(
        &mut session,
        &mut state,
        0.02,
        egui::Modifiers::SHIFT,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::SHIFT,
            },
        ],
    );
    let act_pan = step(
        &mut session,
        &mut state,
        0.04,
        egui::Modifiers::SHIFT,
        vec![egui::Event::PointerMoved(p1)],
    );
    assert!(act_pan.camera_changed);
    assert!(
        matches!(state.drag_state, ViewportDragState::CameraPan),
        "Shift+Left-Drag must enter CameraPan, got {:?}",
        state.drag_state
    );
    assert!(
        (state.camera.target - target_before).length() > 1e-2,
        "Shift+Left-Drag must translate camera target"
    );
    assert!(
        (state.camera.distance() - dist_before).abs() < 1e-3,
        "Shift+Left-Drag pan must preserve camera distance"
    );
    let _ = step(
        &mut session,
        &mut state,
        0.06,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerButton {
            pos: p1,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(matches!(state.drag_state, ViewportDragState::None));

    // 2. 15 discrete mouse wheel zoom-out ticks (3 lines each) must dolly smoothly & controllably
    //    (e.g. ~2.5x–3.0x distance rather than shrinking the entire 3D grid to a 15x+ speck).
    state.camera.reset();
    let d0 = state.camera.distance();
    let mut t = 0.2;
    for _ in 0..15 {
        t += 0.05;
        let _ = step(
            &mut session,
            &mut state,
            t,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(p0),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, -3.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    // Flush any egui wheel smoothing tail.
    for _ in 0..8 {
        t += 0.05;
        let _ = step(
            &mut session,
            &mut state,
            t,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(p0)],
        );
    }
    let ratio = state.camera.distance() / d0;
    assert!(
        ratio > 1.3 && ratio < 4.0,
        "15 discrete wheel ticks must dolly smoothly within (1.3x, 4.0x), got {ratio:.2}x"
    );
}

#[test]
pub(crate) fn gizmo_3d_rotate_normalizes_tiny_or_negative_zero_euler_components() {
    let out = compute_gizmo_3d_rotate(
        Gizmo3DHandle::AxisY,
        Gizmo3DSpace::World,
        -Vec3::Z,
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Mat4::IDENTITY,
        Vec3::new(-0.0, 0.0, -0.0),
        GeomEulerOrder::XYZ,
        0.5,
        false,
    );
    assert!(out.y.abs() > 0.4);
    assert_eq!(out.x, 0.0);
    assert_eq!(out.z, 0.0);
    assert!(
        out.x.is_sign_positive() && out.z.is_sign_positive(),
        "3D rotation gizmo Euler output must never emit -0.0: {out:?}"
    );

    // Rotating by a tiny sub-epsilon angle must also normalize cleanly to +0.0.
    let tiny = compute_gizmo_3d_rotate(
        Gizmo3DHandle::AxisX,
        Gizmo3DSpace::Local,
        -Vec3::Z,
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Mat4::IDENTITY,
        Vec3::ZERO,
        GeomEulerOrder::XYZ,
        -1e-6,
        false,
    );
    assert_eq!(tiny, Vec3::ZERO);
    assert!(tiny.x.is_sign_positive() && tiny.y.is_sign_positive() && tiny.z.is_sign_positive());
}

#[test]
pub(crate) fn transparency_grid_paints_single_cached_2x2_textured_quad() {
    let ctx = egui::Context::default();
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
    let raw = egui::RawInput {
        screen_rect: Some(canvas),
        ..Default::default()
    };
    let mut full1 = ctx.run_ui(raw.clone(), |ui| {
        paint_transparency_grid(ui.painter(), canvas, canvas);
    });
    assert_eq!(
        full1.shapes.len(),
        1,
        "transparency grid must emit a single textured quad instead of per-cell meshes"
    );
    if let Shape::Mesh(mesh) = &full1.shapes[0].shape {
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices.len(), 6);
    } else {
        panic!("expected single textured Mesh quad for transparency grid");
    }
    let first_set_count = full1.textures_delta.set.len();
    assert!(
        first_set_count >= 1,
        "first frame should upload 2x2 checker texture"
    );
    full1.textures_delta.clear();

    // Second frame must reuse the cached TextureHandle (zero new texture uploads).
    let mut full2 = ctx.run_ui(raw, |ui| {
        paint_transparency_grid(ui.painter(), canvas, canvas);
    });
    assert_eq!(full2.shapes.len(), 1);
    assert_eq!(
        full2.textures_delta.set.len(),
        0,
        "subsequent frames must reuse the cached 2x2 checker texture without re-uploading"
    );
    full2.textures_delta.clear();
}

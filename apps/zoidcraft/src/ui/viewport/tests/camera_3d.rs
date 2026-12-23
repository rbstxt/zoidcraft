use super::*;

#[test]
pub(crate) fn headless_viewport_3d_editing_camera_pinch_modifier_wheel_and_trackpad_gestures() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.selection.select_clip(clip_id, Some("scene"), false);
    session.playback.editing_camera = true;

    let mut state = ViewportState::new();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let hover = pos2(320.0, 180.0);

    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                modifiers: egui::Modifiers,
                mut events: Vec<egui::Event>|
     -> ViewportAction {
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
    };

    // Prime layout.
    let _ = step(
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(hover)],
    );

    // 1. Trackpad pinch dollies camera closer.
    let d0 = state.camera.distance();
    let a_pinch = step(
        &mut session,
        &mut state,
        0.016,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(hover), egui::Event::Zoom(1.25)],
    );
    assert!(a_pinch.camera_changed);
    assert!(state.camera.distance() < d0);

    // 2. Cmd+Wheel fine dolly (was dead code in egui 0.37).
    let d1 = state.camera.distance();
    let a_cmd = step(
        &mut session,
        &mut state,
        0.032,
        egui::Modifiers::COMMAND,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::COMMAND,
            },
        ],
    );
    assert!(a_cmd.camera_changed);
    assert!(state.camera.distance() < d1);

    // 3. Shift+Wheel fast dolly (was dead code in egui 0.37 because Shift shifts Y -> X).
    let d2 = state.camera.distance();
    let a_shift = step(
        &mut session,
        &mut state,
        0.35,
        egui::Modifiers::SHIFT,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::SHIFT,
            },
        ],
    );
    assert!(a_shift.camera_changed);
    assert!(state.camera.distance() < d2);

    // 4. Two-finger trackpad swipe orbits camera while preserving distance.
    let pos_before_orbit = state.camera.position;
    let dist_before_orbit = state.camera.distance();
    let a_orbit = step(
        &mut session,
        &mut state,
        0.65,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(20.0, -12.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(a_orbit.camera_changed);
    assert!((state.camera.distance() - dist_before_orbit).abs() < 1e-3);
    assert!((state.camera.position - pos_before_orbit).length() > 0.1);

    // 5. Shift + two-finger trackpad pans both X and Y (un-remapped raw wheel points).
    let target_before_pan = state.camera.target;
    let a_pan = step(
        &mut session,
        &mut state,
        0.68,
        egui::Modifiers::SHIFT,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(15.0, 15.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::SHIFT,
            },
        ],
    );
    assert!(a_pan.camera_changed);
    let target_delta = state.camera.target - target_before_pan;
    assert!(target_delta.length() > 0.1);
    assert!(
        target_delta.y.abs() > 1e-3,
        "Shift+Trackpad pan must preserve vertical Y delta (not folded onto X)"
    );
}

#[test]
pub(crate) fn resolved_camera_3d_handles_camera_plus_focal_length_film_gate_and_offset() {
    let mut cam_props = BTreeMap::new();
    cam_props.insert("enabled".to_owned(), test_static_prop(json!(1)));
    cam_props.insert("active".to_owned(), test_static_prop(json!(1)));
    cam_props.insert(
        "position".to_owned(),
        test_static_prop(json!([0.0, 0.0, 100.0])),
    );
    cam_props.insert(
        "rotation".to_owned(),
        test_static_prop(json!([0.0, 0.0, 0.0])),
    );
    cam_props.insert("scale".to_owned(), test_static_prop(json!([1.0, 1.0, 1.0])));
    cam_props.insert("focalLength".to_owned(), test_static_prop(json!(50.0)));
    cam_props.insert("filmGate".to_owned(), test_static_prop(json!(36.0)));
    cam_props.insert("filmOffsetX".to_owned(), test_static_prop(json!(25.0)));
    cam_props.insert("filmOffsetY".to_owned(), test_static_prop(json!(10.0)));
    cam_props.insert("zoom".to_owned(), test_static_prop(json!(1.0)));

    let cam_obj = SessionObject3D {
        id: "cam-plus-1".to_owned(),
        parent_id: None,
        kind: "zoidium:camera-plus/camera".to_owned(),
        name: "Camera+".to_owned(),
        source_id: None,
        properties: cam_props.clone(),
    };

    // Also include a legacy snake_case camera to verify override & kind detection.
    let mut cam2_props = cam_props;
    cam2_props.insert("filmOffsetX".to_owned(), test_static_prop(json!(0.0)));
    cam2_props.insert("filmOffsetY".to_owned(), test_static_prop(json!(0.0)));
    cam2_props.insert("active".to_owned(), test_static_prop(json!(0)));
    let cam_obj2 = SessionObject3D {
        id: "cam-legacy-2".to_owned(),
        parent_id: None,
        kind: "zoidium:camera_plus/camera".to_owned(),
        name: "Cam 2".to_owned(),
        source_id: None,
        properties: cam2_props,
    };

    let clip = SessionClip {
        id: "clip-scene-1".to_owned(),
        kind: "scene".to_owned(),
        name: "Scene".to_owned(),
        start: 0.0,
        length: 120.0,
        time_start: 0.0,
        time_end: 120.0,
        time_animated: false,
        media_length: None,
        source_clip_id: None,
        cut: [0.0; 2],
        properties: BTreeMap::new(),
        objects_3d: vec![cam_obj, cam_obj2],
        effects: Vec::new(),
    };

    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let cam_offset = ResolvedCamera3D::from_scene_clip(&clip, 0.0, 1920.0, 1080.0);
    let cam_centered = ResolvedCamera3D::from_scene_clip_with_override(
        &clip,
        0.0,
        1920.0,
        1080.0,
        Some("cam-legacy-2"),
    );

    assert_eq!(cam_offset.camera_object_id.as_deref(), Some("cam-plus-1"));
    assert_eq!(
        cam_centered.camera_object_id.as_deref(),
        Some("cam-legacy-2")
    );
    // 50mm lens on 36mm horizontal gate at 16:9 has ~22.9 deg vertical FOV (not default 60 deg).
    assert!(
        (cam_offset.fov_deg - 22.9).abs() < 1.0,
        "expected ~22.9 deg vertical FOV for 50mm/36mm 16:9, got {}",
        cam_offset.fov_deg
    );

    let p_centered = cam_centered
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin projects");
    let p_shifted = cam_offset
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin projects with film offset");
    assert!((p_centered.x - 480.0).abs() < 1.0);
    assert!((p_centered.y - 270.0).abs() < 1.0);
    assert!(
        (p_shifted.x - p_centered.x).abs() > 20.0,
        "filmOffsetX must shift projected origin horizontally"
    );
    assert!(
        (p_shifted.y - p_centered.y).abs() > 10.0,
        "filmOffsetY must shift projected origin vertically"
    );
}

#[test]
pub(crate) fn headless_gizmo_3d_translate_rotate_scale_and_raycast_pick() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = true;

    // Add a 3D box at the origin.
    let add_res = session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "box".to_owned(),
            name: Some("GizmoBox".to_owned()),
        })
        .expect("add 3d box");
    let obj_id = add_res
        .get("object_id")
        .and_then(Value::as_str)
        .expect("object_id")
        .to_owned();
    let _ = session.execute(Command::SetPropertyValue {
        target_id: obj_id.clone(),
        property: "position".to_owned(),
        value: json!([0.0, 0.0, 0.0]),
    });
    let _ = session.execute(Command::SetPropertyValue {
        target_id: obj_id.clone(),
        property: "scale".to_owned(),
        value: json!([1.0, 1.0, 1.0]),
    });

    let mut state = ViewportState::new();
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

    // 1. Test 3D Raycast Picking at origin projection.
    let cam_res = ResolvedCamera3D::from_editor_camera(&state.camera, 640.0 / 360.0);
    let origin_screen = cam_res
        .project_world_point(Vec3::ZERO, screen_rect)
        .expect("origin projects");
    let picked =
        raycast_pick_3d_object(&session, &state, origin_screen, screen_rect, 1920.0, 1080.0);
    assert!(
        picked.is_some(),
        "raycast at box screen center must hit a 3D object"
    );

    // 2. Select the box and drag the +X Translate gizmo shaft rightwards.
    let _ = session
        .selection
        .select_object_3d(obj_id.clone(), "box", false);
    state.gizmo_3d_mode = Gizmo3DMode::Translate;
    state.gizmo_3d_space = Gizmo3DSpace::World;

    let world_len =
        (GIZMO_SCREEN_LEN_PX * cam_res.world_units_per_px(Vec3::ZERO, screen_rect)).max(0.05);
    let x_mid = cam_res
        .project_world_point(Vec3::X * (world_len * 0.65), screen_rect)
        .expect("X shaft projects");
    let x_drag_end = x_mid + vec2(40.0, 0.0);

    // Prime layout.
    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(x_mid)],
    );
    // Press on X axis shaft.
    step(
        &mut session,
        &mut state,
        0.016,
        vec![
            egui::Event::PointerMoved(x_mid),
            egui::Event::PointerButton {
                pos: x_mid,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    // Drag right.
    let drag_act = step(
        &mut session,
        &mut state,
        0.032,
        vec![egui::Event::PointerMoved(x_drag_end)],
    );
    // Release.
    step(
        &mut session,
        &mut state,
        0.048,
        vec![
            egui::Event::PointerMoved(x_drag_end),
            egui::Event::PointerButton {
                pos: x_drag_end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(drag_act.transform_modified);
    assert!(!session.history.is_in_transaction());

    let moved_pos = session.document().video_tracks[0].clips[0]
        .objects_3d
        .iter()
        .find(|o| o.id == obj_id)
        .and_then(|o| o.properties.get("position"))
        .map(|p| eval_prop_vec3(p, 0.0, Vec3::ZERO))
        .expect("box position");
    assert!(
        moved_pos.x > 5.0 && moved_pos.y.abs() < 1e-3 && moved_pos.z.abs() < 1e-3,
        "X translate gizmo must move box along +X only, got {moved_pos:?}"
    );

    // 3. Verify Rotate & Scale gizmo pure math helpers.
    let rot_after = compute_gizmo_3d_rotate(
        Gizmo3DHandle::AxisY,
        Gizmo3DSpace::Local,
        Vec3::NEG_Z,
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Mat4::IDENTITY,
        Vec3::ZERO,
        GeomEulerOrder::YXZ,
        0.5,
        false,
    );
    assert!(
        rot_after.y.abs() > 0.4,
        "Y rotation gizmo must rotate around Y, got {rot_after:?}"
    );

    let scale_after = compute_gizmo_3d_scale(
        &cam_res,
        screen_rect,
        Gizmo3DHandle::AxisX,
        Vec3::ZERO,
        origin_screen,
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::ONE,
        x_mid,
        x_mid + vec2(36.0, 0.0),
        false,
    );
    assert!(
        scale_after.x > 1.3 && (scale_after.y - 1.0).abs() < 1e-4,
        "X scale gizmo must scale X only, got {scale_after:?}"
    );
}

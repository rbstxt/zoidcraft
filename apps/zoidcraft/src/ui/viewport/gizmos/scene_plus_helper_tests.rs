#![cfg(test)]

use super::*;

pub(crate) fn static_prop(val: Value) -> SessionProperty {
    SessionProperty {
        animated: false,
        expression: None,
        default_value: val,
        keyframes: Vec::new(),
    }
}

pub(crate) fn make_obj(kind: &str, props: &[(&str, Value)]) -> SessionObject3D {
    let mut properties = BTreeMap::new();
    for (k, v) in props {
        properties.insert((*k).to_owned(), static_prop(v.clone()));
    }
    SessionObject3D {
        id: "obj_1".to_owned(),
        parent_id: None,
        kind: kind.to_owned(),
        name: "TestObj".to_owned(),
        source_id: None,
        properties,
    }
}

#[test]
pub(crate) fn repeater_linear_and_step_points_match_expected_origins_and_world_transform() {
    let lin = make_obj(
        "zoidium:repeater/linear-repeater",
        &[
            ("count", json!(5)),
            ("positionEnd", json!([40.0, 20.0, 0.0])),
        ],
    );
    let local = compute_repeater_copy_origins_local(&lin, 0.0);
    assert_eq!(local.len(), 5);
    assert!((local[0] - Vec3::ZERO).length() < 1e-5);
    assert!((local[2] - Vec3::new(20.0, 10.0, 0.0)).length() < 1e-5);
    assert!((local[4] - Vec3::new(40.0, 20.0, 0.0)).length() < 1e-5);

    // World transform translates and scales copy origins cleanly.
    let world = Mat4::from_translation(Vec3::new(5.0, -3.0, 2.0));
    let world_pts = compute_repeater_copy_origins_world(&lin, world, 0.0);
    assert!((world_pts[0] - Vec3::new(5.0, -3.0, 2.0)).length() < 1e-5);
    assert!((world_pts[4] - Vec3::new(45.0, 17.0, 2.0)).length() < 1e-5);

    // Step repeater caps at MAX_REPEATS (128).
    let step = make_obj(
        "zoidium:repeater/repeater",
        &[
            ("count", json!(500)),
            ("positionStep", json!([2.0, 0.0, 0.0])),
        ],
    );
    let step_pts = compute_repeater_copy_origins_local(&step, 0.0);
    assert_eq!(step_pts.len(), 128);
    assert!((step_pts[127] - Vec3::new(254.0, 0.0, 0.0)).length() < 1e-4);
}

#[test]
pub(crate) fn repeater_radial_points_cover_xy_xz_yz_planes_and_partial_sweeps() {
    // XY plane (plane = 0), 4 copies around full circle -> (R,0,0), (0,R,0), (-R,0,0), (0,-R,0).
    let xy = make_obj(
        "zoidium:repeater/radial-repeater",
        &[
            ("count", json!(4)),
            ("radius", json!(10.0)),
            ("plane", json!(0)),
            ("startAngle", json!(0.0)),
            ("sweep", json!(std::f64::consts::TAU)),
        ],
    );
    let pts_xy = compute_repeater_copy_origins_local(&xy, 0.0);
    assert_eq!(pts_xy.len(), 4);
    assert!((pts_xy[0] - Vec3::new(10.0, 0.0, 0.0)).length() < 1e-4);
    assert!((pts_xy[1] - Vec3::new(0.0, 10.0, 0.0)).length() < 1e-4);
    assert!((pts_xy[2] - Vec3::new(-10.0, 0.0, 0.0)).length() < 1e-4);
    assert!((pts_xy[3] - Vec3::new(0.0, -10.0, 0.0)).length() < 1e-4);

    // XZ plane (plane = 1), 4 copies around full circle -> (R,0,0), (0,0,R), (-R,0,0), (0,0,-R).
    let xz = make_obj(
        "radial-repeater",
        &[
            ("count", json!(4)),
            ("radius", json!(12.0)),
            ("plane", json!(1)),
            ("sweep", json!(std::f64::consts::TAU)),
        ],
    );
    let pts_xz = compute_repeater_copy_origins_local(&xz, 0.0);
    assert!((pts_xz[0] - Vec3::new(12.0, 0.0, 0.0)).length() < 1e-4);
    assert!((pts_xz[1] - Vec3::new(0.0, 0.0, 12.0)).length() < 1e-4);
    assert!((pts_xz[2] - Vec3::new(-12.0, 0.0, 0.0)).length() < 1e-4);
    assert!((pts_xz[3] - Vec3::new(0.0, 0.0, -12.0)).length() < 1e-4);

    // YZ plane (plane = 2), half-circle sweep (PI) with 3 copies includes both endpoints.
    let yz = make_obj(
        "zoidium:repeater/radial",
        &[
            ("count", json!(3)),
            ("radius", json!(8.0)),
            ("plane", json!(2)),
            ("startAngle", json!(0.0)),
            ("sweep", json!(std::f64::consts::PI)),
        ],
    );
    let pts_yz = compute_repeater_copy_origins_local(&yz, 0.0);
    assert_eq!(pts_yz.len(), 3);
    assert!((pts_yz[0] - Vec3::new(0.0, 8.0, 0.0)).length() < 1e-4);
    assert!((pts_yz[1] - Vec3::new(0.0, 0.0, 8.0)).length() < 1e-4);
    assert!((pts_yz[2] - Vec3::new(0.0, -8.0, 0.0)).length() < 1e-4);
}

#[test]
pub(crate) fn repeater_grid_points_centered_uncentered_and_capped() {
    let centered = make_obj(
        "zoidium:repeater/grid-repeater",
        &[
            ("countX", json!(3)),
            ("countY", json!(2)),
            ("countZ", json!(1)),
            ("spacing", json!([10.0, 20.0, 5.0])),
            ("centered", json!(1)),
        ],
    );
    let pts_c = compute_repeater_copy_origins_local(&centered, 0.0);
    assert_eq!(pts_c.len(), 6);
    // X varies fastest, then Y: first row y = -10, second row y = +10.
    assert!((pts_c[0] - Vec3::new(-10.0, -10.0, 0.0)).length() < 1e-4);
    assert!((pts_c[1] - Vec3::new(0.0, -10.0, 0.0)).length() < 1e-4);
    assert!((pts_c[2] - Vec3::new(10.0, -10.0, 0.0)).length() < 1e-4);
    assert!((pts_c[5] - Vec3::new(10.0, 10.0, 0.0)).length() < 1e-4);
    let centroid = pts_c.iter().copied().sum::<Vec3>() / (pts_c.len() as f32);
    assert!(centroid.length() < 1e-4);

    let uncentered = make_obj(
        "grid-repeater",
        &[
            ("countX", json!(3)),
            ("countY", json!(2)),
            ("countZ", json!(1)),
            ("spacing", json!([10.0, 20.0, 5.0])),
            ("centered", json!(0)),
        ],
    );
    let pts_u = compute_repeater_copy_origins_local(&uncentered, 0.0);
    assert_eq!(pts_u.len(), 6);
    assert!((pts_u[0] - Vec3::ZERO).length() < 1e-4);
    assert!((pts_u[2] - Vec3::new(20.0, 0.0, 0.0)).length() < 1e-4);
    assert!((pts_u[5] - Vec3::new(20.0, 20.0, 0.0)).length() < 1e-4);

    let oversized = make_obj(
        "zoidium:repeater/grid",
        &[
            ("countX", json!(10)),
            ("countY", json!(10)),
            ("countZ", json!(2)),
        ],
    );
    assert_eq!(
        compute_repeater_copy_origins_local(&oversized, 0.0).len(),
        128
    );
}

#[test]
pub(crate) fn repeater_random_and_echo_points_match_runtime() {
    let rand_obj = make_obj(
        "zoidium:repeater/random-repeater",
        &[
            ("count", json!(6)),
            ("seed", json!(42)),
            ("positionMin", json!([-5.0, -2.0, 0.0])),
            ("positionMax", json!([5.0, 2.0, 10.0])),
        ],
    );
    let rand_pts = compute_repeater_copy_origins_local(&rand_obj, 0.0);
    assert_eq!(rand_pts.len(), 6);
    assert_eq!(rand_pts[0], Vec3::ZERO);
    for p in &rand_pts[1..] {
        assert!((-5.0..=5.0).contains(&p.x));
        assert!((-2.0..=2.0).contains(&p.y));
        assert!((0.0..=10.0).contains(&p.z));
    }

    let echo_obj = make_obj("zoidium:repeater/echo-repeater", &[("count", json!(4))]);
    let echo_pts = compute_repeater_copy_origins_local(&echo_obj, 0.0);
    assert_eq!(echo_pts, vec![Vec3::ZERO; 4]);
}

#[test]
pub(crate) fn field_wireframe_sphere_box_and_linear_geometry_and_handles() {
    // 1. Sphere field with partial falloff produces 3 inner rings + 3 outer falloff rings.
    let sphere_obj = make_obj(
        "zoidium:repeater/warp",
        &[
            ("field", json!(3)),
            ("fieldPosition", json!([2.0, 4.0, -6.0])),
            ("fieldRadius", json!(20.0)),
            ("fieldFalloff", json!(50.0)),
        ],
    );
    let sphere_field = evaluate_falloff_field(&sphere_obj, 0.0).expect("sphere field");
    assert_eq!(sphere_field.kind, FieldWireframeKind::Sphere);
    assert_eq!(sphere_field.outer_half, Vec3::splat(20.0));
    assert_eq!(sphere_field.inner_half, Some(Vec3::splat(10.0)));
    let sphere_geom = build_field_wireframe_geometry(&sphere_field, Mat4::IDENTITY);
    assert_eq!(sphere_geom.primary_segments.len(), FIELD_RING_SEGMENTS * 3);
    assert_eq!(sphere_geom.falloff_segments.len(), FIELD_RING_SEGMENTS * 3);
    assert!((sphere_geom.center_world - Vec3::new(2.0, 4.0, -6.0)).length() < 1e-4);
    // Every primary vertex sits at inner radius 10; every falloff vertex sits at outer radius 20.
    for &(a, _) in &sphere_geom.primary_segments {
        assert!(((a - sphere_geom.center_world).length() - 10.0).abs() < 1e-3);
    }
    for &(a, _) in &sphere_geom.falloff_segments {
        assert!(((a - sphere_geom.center_world).length() - 20.0).abs() < 1e-3);
    }
    assert_eq!(sphere_geom.handles.len(), 4);

    // 2. Box field with partial falloff produces 12 inner edges + 12 outer falloff edges.
    let box_obj = make_obj(
        "zoidium:repeater/twist",
        &[
            ("fieldType", json!("box")),
            ("fieldPosition", json!([0.0, 0.0, 0.0])),
            ("fieldSize", json!([20.0, 10.0, 30.0])),
            ("fieldFalloff", json!(25.0)),
        ],
    );
    let box_field = evaluate_falloff_field(&box_obj, 0.0).expect("box field");
    let box_world = Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0));
    let box_geom = build_field_wireframe_geometry(&box_field, box_world);
    assert_eq!(box_geom.primary_segments.len(), 12);
    assert_eq!(box_geom.falloff_segments.len(), 12);
    assert!((box_geom.center_world - Vec3::new(10.0, 0.0, 0.0)).length() < 1e-4);
    // +X handle sits at center.x + outer_half.x = 10 + 10 = 20.
    let pos_x = box_geom
        .handles
        .iter()
        .find_map(|&(h, p)| (h == FieldEditHandle::PosX).then_some(p))
        .expect("+X handle");
    assert!((pos_x - Vec3::new(20.0, 0.0, 0.0)).length() < 1e-4);

    // 3. Linear field with direction arrow + start/end falloff planes.
    let lin_obj = make_obj(
        "zoidium:repeater/shear",
        &[
            ("field", json!(1)),
            ("fieldScale", json!([40.0, 12.0, 12.0])),
            ("fieldFalloff", json!(50.0)),
            ("fieldDirection", json!([0.0, 1.0, 0.0])),
        ],
    );
    let lin_field = evaluate_falloff_field(&lin_obj, 0.0).expect("linear field");
    let lin_geom = build_field_wireframe_geometry(&lin_field, Mat4::IDENTITY);
    // 1 shaft + 4 arrowhead wings + 4 start plane edges = 9 primary segments; 4 end plane edges.
    assert_eq!(lin_geom.primary_segments.len(), 9);
    assert_eq!(lin_geom.falloff_segments.len(), 4);
    let tip = lin_geom
        .handles
        .iter()
        .find_map(|&(h, p)| (h == FieldEditHandle::PosX).then_some(p))
        .expect("linear tip handle");
    assert!((tip - Vec3::new(0.0, 20.0, 0.0)).length() < 1e-4);

    // 4. Infinite (0) and Noise (5) produce no field wireframe.
    let inf_obj = make_obj("zoidium:repeater/voronoi-fracture", &[("field", json!(0))]);
    assert!(evaluate_falloff_field(&inf_obj, 0.0).is_none());
    let noise_obj = make_obj("zoidium:repeater/warp", &[("field", json!(5))]);
    assert!(evaluate_falloff_field(&noise_obj, 0.0).is_none());
}

#[test]
pub(crate) fn field_center_and_extent_drag_math_respects_world_inverse_and_schema() {
    let cam = ResolvedCamera3D::from_editor_camera(&EditorCameraState::new(), 16.0 / 9.0);
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let center_s = cam
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin projects");
    let init_hit = cam
        .screen_ray(center_s, canvas)
        .and_then(|(ro, rd)| ray_plane_intersect(ro, rd, Vec3::ZERO, cam.forward));
    // Dragging right on screen moves local fieldPosition along +X (scaled by inverse of 2x effector scale).
    let eff_world = Mat4::from_scale(Vec3::splat(2.0));
    let moved = compute_field_center_drag(
        &cam,
        canvas,
        Vec3::ZERO,
        init_hit,
        eff_world,
        Vec3::ZERO,
        center_s,
        center_s + vec2(60.0, 0.0),
        false,
    );
    assert!(moved.x > 1.0);
    assert!(moved.y.abs() < 1e-2);

    let handle_s = pos2(580.0, 270.0); // 100 px along +X from (480, 270)
    // Dragging +50px outward increases outer_half from 20 -> 30 (50% increase).
    let next_radius = compute_field_extent_drag(
        &cam,
        canvas,
        FieldWireframeKind::Sphere,
        FieldEditHandle::PosX,
        FieldExtentProperty::Radius("fieldRadius"),
        Vec3::ZERO,
        pos2(480.0, 270.0),
        handle_s,
        Mat4::IDENTITY,
        Vec3::X,
        Vec3::splat(20.0),
        Vec3::splat(20.0),
        handle_s,
        pos2(630.0, 270.0),
        false,
        false,
    );
    assert!((next_radius.x - 30.0).abs() < 1e-3);

    // Box X-face drag updates only X full size (40 -> 60), leaving Y and Z unchanged.
    let next_box = compute_field_extent_drag(
        &cam,
        canvas,
        FieldWireframeKind::Box,
        FieldEditHandle::PosX,
        FieldExtentProperty::Scale("fieldScale"),
        Vec3::ZERO,
        pos2(480.0, 270.0),
        handle_s,
        Mat4::IDENTITY,
        Vec3::X,
        Vec3::new(40.0, 20.0, 20.0),
        Vec3::new(20.0, 10.0, 10.0),
        handle_s,
        pos2(630.0, 270.0),
        false,
        false,
    );
    assert!((next_box.x - 60.0).abs() < 1e-3);
    assert!((next_box.y - 20.0).abs() < 1e-3);
    assert!((next_box.z - 20.0).abs() < 1e-3);
}

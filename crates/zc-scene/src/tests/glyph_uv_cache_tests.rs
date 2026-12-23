use super::*;

#[test]
pub(crate) fn glyph_outline_2d_extraction_and_fallback() {
    let ttf = make_minimal_test_ttf();

    // Primary font contains 'A' with advance 600 / 1000 * 100 = 60.0 and an arched quadratic curve.
    let outline = extract_glyph_outline_2d(&ttf, 'A', 100.0).expect("glyph 'A' must extract");
    assert_eq!(outline.contours.len(), 1);
    assert!(
        outline.contours[0].len() > 5,
        "adaptive curve subdivision should refine quadratic curve, got {} pts",
        outline.contours[0].len()
    );
    assert!((outline.advance - 60.0).abs() < 1e-6);

    let min_x = outline.contours[0]
        .iter()
        .map(|p| p[0])
        .fold(f64::INFINITY, f64::min);
    let max_y = outline.contours[0]
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    assert!((min_x - 5.0).abs() < 1e-6);
    assert!(max_y > 55.0 && max_y <= 80.0);

    // Missing glyph returns None so fallback resolution triggers cleanly.
    assert!(extract_glyph_outline_2d(&ttf, 'Z', 100.0).is_none());
    assert!(extract_glyph_outline_2d(&ttf, 'A', 0.0).is_none());

    // Fallback resolution: primary misses or invalid -> falls back to second font.
    let via_fb = extract_glyph_outline_2d_with_fallback(Some(b"not a font"), Some(&ttf), 'A', 50.0)
        .expect("fallback font must resolve 'A'");
    assert_eq!(via_fb.contours.len(), 1);
    assert!((via_fb.advance - 30.0).abs() < 1e-6);

    // Exact cubic Bezier extraction preserves the elevated quadratic handles.
    let bez = extract_glyph_bezier_outline_2d_with_fallback(Some(&ttf), None, 'A', 100.0)
        .expect("bezier outline must extract");
    assert_eq!(bez.contours.len(), 1);
    assert!(bez.contours[0].len() >= 3);
    let has_handles = bez.contours[0]
        .iter()
        .any(|v| v[2].abs() > 1e-3 || v[3].abs() > 1e-3 || v[4].abs() > 1e-3 || v[5].abs() > 1e-3);
    assert!(
        has_handles,
        "quadratic curve must elevate to non-zero cubic handles"
    );
}

#[test]
pub(crate) fn split_text_uvs_use_whole_word_frame_and_legacy_layout_offsets() {
    let ttf = make_minimal_test_ttf();
    let params = Text3DParams {
        text: String::from("AA"),
        height: 20.0,
        thickness: 3.0,
        letter_spacing: 4.0,
        ..Text3DParams::default()
    };
    let chars =
        build_text3d_character_meshes(&ttf, &params, &Text3DExtendedOptions::default(), Vec3::ONE)
            .expect("split chars");
    assert_eq!(chars.len(), 2);
    assert!(!chars[0].uv_reference.bounds.is_empty());
    assert!(chars[1].uv_reference.offset.x > chars[0].uv_reference.offset.x);

    let mut word0 = chars[0].mesh.clone();
    let mut word1 = chars[1].mesh.clone();
    apply_normalized_uv_layout_with_reference(&mut word0, Some(chars[0].uv_reference));
    apply_normalized_uv_layout_with_reference(&mut word1, Some(chars[1].uv_reference));
    let cap_uv = |mesh: &MeshData| {
        mesh.vertices
            .iter()
            .find(|v| v.material_slot == 0)
            .expect("cap vertex")
            .uv
    };
    let scale = {
        let size = chars[0].uv_reference.bounds.size();
        if size.y > 1e-6 {
            size.y
        } else if size.x > 1e-6 {
            size.x
        } else {
            size.z.max(1.0)
        }
    };
    let expected_du = (chars[1].uv_reference.offset.x - chars[0].uv_reference.offset.x) / scale;
    assert!(
        (cap_uv(&word1)[0] - cap_uv(&word0)[0] - expected_du).abs() < 1e-4,
        "whole-word cap U delta mismatch: {:?} vs {:?}, expected {expected_du}",
        cap_uv(&word0),
        cap_uv(&word1)
    );

    let mut isolated0 = chars[0].mesh.clone();
    let mut isolated1 = chars[1].mesh.clone();
    apply_normalized_uv_layout(&mut isolated0);
    apply_normalized_uv_layout(&mut isolated1);
    assert_eq!(cap_uv(&isolated0), cap_uv(&isolated1));

    let legacy_params = Text3DParams {
        uv_mode: UvMode::Legacy,
        ..params
    };
    let legacy = build_text3d_character_meshes(
        &ttf,
        &legacy_params,
        &Text3DExtendedOptions::default(),
        Vec3::ONE,
    )
    .expect("legacy split chars");
    let cap_delta = cap_uv(&legacy[1].mesh)[0] - cap_uv(&legacy[0].mesh)[0];
    let expected_cap_delta = legacy[1].layout_pos.x - legacy[0].layout_pos.x;
    assert!((cap_delta - expected_cap_delta).abs() < 1e-4);

    let wall = |mesh: &MeshData| {
        let start = mesh
            .vertices
            .iter()
            .position(|v| v.material_slot == 1)
            .expect("wall vertex");
        (
            mesh.vertices[start].uv,
            mesh.vertices[start].position,
            mesh.vertices[start + 1].position,
        )
    };
    let (uv0, a0, b0) = wall(&legacy[0].mesh);
    let (uv1, _, _) = wall(&legacy[1].mesh);
    let vertical = (a0[0] - b0[0]).abs() < (a0[1] - b0[1]).abs();
    let expected_wall_delta = if vertical {
        legacy[1].layout_pos.y - legacy[0].layout_pos.y
    } else {
        expected_cap_delta
    };
    assert!((uv1[0] - uv0[0] - expected_wall_delta).abs() < 1e-4);
}

#[test]
pub(crate) fn cached_text3d_and_2d_glyph_outlines_are_deterministic_and_scale_exact() {
    let ttf = make_minimal_test_ttf();

    // Repeated calls with duplicate glyphs hit both unit-scale glyph & cap caches and per-call mesh cache.
    let params = Text3DParams {
        text: String::from("AAA\nAA"),
        height: 24.0,
        thickness: 4.0,
        bevel_enabled: true,
        bevel_thickness: 0.4,
        bevel_size: 0.4,
        bevel_segments: 2,
        ..Text3DParams::default()
    };
    let opts = Text3DExtendedOptions::default();
    let mesh1 = build_text3d_mesh_with_options(&ttf, &params, &opts).expect("first build");
    let mesh2 = build_text3d_mesh_with_options(&ttf, &params, &opts).expect("cached build");
    assert_eq!(mesh1, mesh2);
    assert!(!mesh1.vertices.is_empty());

    // Negative letter spacing forces overlapping glyphs onto the unified tessellation fallback path.
    let overlap_params = Text3DParams {
        text: String::from("AA"),
        letter_spacing: -8.0,
        ..params.clone()
    };
    let overlap_mesh =
        build_text3d_mesh_with_options(&ttf, &overlap_params, &opts).expect("overlap build");
    assert!(!overlap_mesh.vertices.is_empty());
    assert!(
        overlap_mesh.bounds.max.x - overlap_mesh.bounds.min.x
            < mesh1.bounds.max.x - mesh1.bounds.min.x
    );

    // Per-character build reuses identical extruded meshes for repeated glyphs.
    let chars = build_text3d_character_meshes(&ttf, &params, &opts, Vec3::ONE).expect("chars");
    assert_eq!(chars.len(), 5);
    assert_eq!(chars[0].mesh, chars[1].mesh);
    assert_eq!(chars[0].mesh, chars[4].mesh);

    // Fallback font cache produces identical meshes across repeated calls and overlapping spacing.
    let fb_params = Text3DParams {
        text: String::from("ZOID ZOID"),
        ..params
    };
    let fb1 = build_fallback_text_mesh(&fb_params);
    let fb2 = build_fallback_text_mesh(&fb_params);
    assert_eq!(fb1, fb2);
    let fb_overlap = build_fallback_text_mesh(&Text3DParams {
        letter_spacing: -6.0,
        ..fb_params
    });
    assert!(!fb_overlap.vertices.is_empty());

    // 2D outline and Bezier caches scale linearly across font sizes.
    let out_50 = extract_glyph_outline_2d(&ttf, 'A', 50.0).expect("50");
    let out_100 = extract_glyph_outline_2d(&ttf, 'A', 100.0).expect("100");
    assert!((out_100.advance - out_50.advance * 2.0).abs() < 1e-6);
    assert_eq!(out_50.contours[0].len(), out_100.contours[0].len());
    for (p50, p100) in out_50.contours[0].iter().zip(&out_100.contours[0]) {
        assert!((p100[0] - p50[0] * 2.0).abs() < 1e-6);
        assert!((p100[1] - p50[1] * 2.0).abs() < 1e-6);
    }

    let bez_40 = extract_glyph_bezier_outline_2d(&ttf, 'A', 40.0).expect("bez 40");
    let bez_80 = extract_glyph_bezier_outline_2d(&ttf, 'A', 80.0).expect("bez 80");
    assert_eq!(bez_40.contours[0].len(), bez_80.contours[0].len());
    for (a, b) in bez_40.contours[0].iter().zip(&bez_80.contours[0]) {
        for i in 0..6 {
            assert!((b[i] - a[i] * 2.0).abs() < 1e-6);
        }
    }
}

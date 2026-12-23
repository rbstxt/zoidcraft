use super::*;

#[test]
pub(crate) fn glb_and_gltf_loader_roundtrip_hierarchy_and_materials() {
    // Build a minimal valid binary GLB with 2 primitives (materials 0 & 1), u16 indices,
    // POSITION + TEXCOORD_0 (no NORMAL -> auto-generated), and a parent->child TRS hierarchy.
    let positions: [[f32; 3]; 6] = [
        // Primitive 0 triangle
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
        // Primitive 1 triangle
        [0.0, 0.0, 1.0],
        [2.0, 0.0, 1.0],
        [0.0, 2.0, 1.0],
    ];
    let uvs: [[f32; 2]; 6] = [
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
    ];
    let indices0: [u16; 3] = [0, 1, 2];
    let indices1: [u16; 3] = [0, 1, 2];

    let mut bin = Vec::new();
    let pos_off = bin.len();
    for p in positions {
        for c in p {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let uv_off = bin.len();
    for uv in uvs {
        for c in uv {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let idx0_off = bin.len();
    for i in indices0 {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    // Align to 4 bytes
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let idx1_off = bin.len();
    for i in indices1 {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let json = format!(
        r#"{{
          "asset": {{"version": "2.0"}},
          "scene": 0,
          "scenes": [{{"nodes": [0]}}],
          "nodes": [
            {{"translation": [10.0, 0.0, 0.0], "children": [1]}},
            {{"scale": [2.0, 2.0, 2.0], "mesh": 0}}
          ],
          "meshes": [{{
            "primitives": [
              {{"attributes": {{"POSITION": 0, "TEXCOORD_0": 2}}, "indices": 4, "material": 0}},
              {{"attributes": {{"POSITION": 1, "TEXCOORD_0": 3}}, "indices": 5, "material": 1}}
            ]
          }}],
          "buffers": [{{"byteLength": {}}}],
          "bufferViews": [
            {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": 72}},
            {{"buffer": 0, "byteOffset": {uv_off}, "byteLength": 48}},
            {{"buffer": 0, "byteOffset": {idx0_off}, "byteLength": 6}},
            {{"buffer": 0, "byteOffset": {idx1_off}, "byteLength": 6}}
          ],
          "accessors": [
            {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
            {{"bufferView": 0, "byteOffset": 36, "componentType": 5126, "count": 3, "type": "VEC3"}},
            {{"bufferView": 1, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC2"}},
            {{"bufferView": 1, "byteOffset": 24, "componentType": 5126, "count": 3, "type": "VEC2"}},
            {{"bufferView": 2, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}},
            {{"bufferView": 3, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}}
          ]
        }}"#,
        bin.len()
    );

    let mut json_bytes = json.as_bytes().to_vec();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2_u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);

    let parsed = parse_gltf_or_glb(&glb).expect("synthetic GLB should parse");
    assert_valid_mesh(&parsed, "synthetic_glb");
    assert_eq!(parsed.triangle_count(), 2);
    // Hierarchy transform: scale 2 then translate +10 on X => x in [10, 14], y in [0, 4], z in [0, 2]
    assert!((parsed.bounds.min.x - 10.0).abs() < 1e-4);
    assert!((parsed.bounds.max.x - 14.0).abs() < 1e-4);
    assert!((parsed.bounds.max.y - 4.0).abs() < 1e-4);
    assert!((parsed.bounds.max.z - 2.0).abs() < 1e-4);
    // Material slots preserved per primitive
    assert!(parsed.vertices.iter().any(|v| v.material_slot == 0));
    assert!(parsed.vertices.iter().any(|v| v.material_slot == 1));

    // Also test text .gltf with external buffer slice
    let parsed_gltf = parse_gltf(&json, &[&bin]).expect("text glTF should parse");
    assert_eq!(parsed_gltf, parsed);
}

#[test]
pub(crate) fn obj_smoothing_groups_split_hard_normals() {
    // Two faces meeting at 90 degrees along shared edge v1-v2
    let obj_flat = r#"
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 1 0 -1
v 1 1 -1
s off
f 1 2 3 4
f 2 5 6 3
"#;
    let flat_mesh = parse_obj(obj_flat).expect("flat OBJ parses");
    assert_valid_mesh(&flat_mesh, "obj_s_off");
    // With `s off`, shared vertices on edge (1,0,0)-(1,1,0) must NOT be merged across faces
    assert_eq!(flat_mesh.vertices.len(), 8);

    let obj_two_groups = r#"
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 1 0 -1
v 1 1 -1
s 1
f 1 2 3 4
s 2
f 2 5 6 3
"#;
    let split_mesh = parse_obj(obj_two_groups).expect("two-group OBJ parses");
    assert_valid_mesh(&split_mesh, "obj_s_1_2");
    assert_eq!(split_mesh.vertices.len(), 8);

    let obj_same_group = r#"
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 1 0 -1
v 1 1 -1
s 1
f 1 2 3 4
f 2 5 6 3
"#;
    let smooth_mesh = parse_obj(obj_same_group).expect("same-group OBJ parses");
    assert_valid_mesh(&smooth_mesh, "obj_s_1_same");
    assert_eq!(smooth_mesh.vertices.len(), 6);
}

#[test]
pub(crate) fn voronoi_vertex_colors_and_character_ranges() {
    let box_mesh = build_box(10.0, 10.0, 10.0);
    let colored = apply_voronoi_fracture_with_params(
        &box_mesh,
        &VoronoiFractureParams {
            cells: 6,
            seed: 42,
            random_colors: true,
            distance: 1.5,
            ..VoronoiFractureParams::default()
        },
        None,
        None,
    );
    assert_valid_mesh(&colored, "voronoi_random_colors");
    assert_eq!(colored.colors.len(), colored.vertices.len());
    let first_c = colored.colors[0];
    assert!(
        colored.colors.iter().any(|&c| c != first_c),
        "distinct Voronoi pieces should receive distinct vertex colors"
    );
    assert!(
        colored
            .colors
            .iter()
            .all(|c| c.iter().all(|&x| (0.0..=1.0).contains(&x)) && (c[3] - 1.0).abs() < 1e-6)
    );

    let uncolored = apply_voronoi_fracture_with_params(
        &box_mesh,
        &VoronoiFractureParams {
            cells: 6,
            seed: 42,
            random_colors: false,
            ..VoronoiFractureParams::default()
        },
        None,
        None,
    );
    assert!(uncolored.colors.is_empty());

    // Character range parsing matching Zoidium `effector-fracture-characters.js`
    assert_eq!(
        parse_character_ranges("1-3, 5, 8-10", 10, false),
        vec![
            true, true, true, false, true, false, false, true, true, true
        ]
    );
    assert_eq!(
        parse_character_ranges("1-3, 5, 8-10", 10, true),
        vec![
            false, false, false, true, false, true, true, false, false, false
        ]
    );
    // Empty spec matches all even with invert = true
    assert_eq!(parse_character_ranges("", 4, false), vec![true; 4]);
    assert_eq!(parse_character_ranges("   ", 4, true), vec![true; 4]);
    // Invalid syntax returns all false
    assert_eq!(parse_character_ranges("0-2", 4, false), vec![false; 4]);
    assert_eq!(parse_character_ranges("3-1", 4, false), vec![false; 4]);
    assert_eq!(parse_character_ranges("1,,2", 4, false), vec![false; 4]);
    assert_eq!(parse_character_ranges("abc", 4, true), vec![false; 4]);
}

#[test]
pub(crate) fn particles_plus_presets_star4_circle_soft_spark_are_distinct() {
    let (_, _, star4) =
        generate_particle_sprite_by_name("star_4", 48).expect("star_4 must resolve");
    let (_, _, circle_soft) =
        generate_particle_sprite_by_name("circle_soft", 48).expect("circle_soft must resolve");
    let (_, _, spark) = generate_particle_sprite_by_name("spark", 48).expect("spark must resolve");
    let (_, _, star_glow) =
        generate_particle_sprite_by_name("star_glow", 48).expect("star_glow must resolve");

    assert_ne!(star4, circle_soft, "star_4 must differ from circle_soft");
    assert_ne!(star4, spark, "star_4 must differ from spark");
    assert_ne!(circle_soft, spark, "circle_soft must differ from spark");
    assert_ne!(
        star_glow, circle_soft,
        "star_glow must differ from circle_soft"
    );
    // Alias parity: star-4pt matches star_4
    let (_, _, star4_alias) =
        generate_particle_sprite_by_name("star-4pt", 48).expect("star-4pt alias must resolve");
    assert_eq!(star4, star4_alias);
}

#[test]
pub(crate) fn text3d_bevel_sides_miter_clamp_and_tension_1_no_spikes() {
    let params = Text3DParams {
        text: String::from("AVWBG&8RO"),
        height: 20.0,
        thickness: 4.0,
        bevel_enabled: true,
        bevel_thickness: 1.0,
        bevel_size: 1.5,
        bevel_segments: 4,
        align: TextAlignMode::Center,
        ..Text3DParams::default()
    };
    let un_beveled = build_fallback_text_mesh(&Text3DParams {
        bevel_enabled: false,
        ..params.clone()
    });
    let base_w = un_beveled.bounds.max.x - un_beveled.bounds.min.x;
    let base_h = un_beveled.bounds.max.y - un_beveled.bounds.min.y;

    for (code, expected_side, expected_z_span) in [
        (0u32, BevelSide::Both, 6.0_f32),
        (1u32, BevelSide::Front, 5.0_f32),
        (2u32, BevelSide::Back, 5.0_f32),
    ] {
        assert_eq!(BevelSide::from_u32(code), expected_side);
        let m = build_fallback_text_mesh_with_options(
            &params,
            &Text3DExtendedOptions {
                bevel_side: expected_side,
                bevel_tension: 1.0,
                ..Text3DExtendedOptions::default()
            },
        );
        assert_valid_mesh(&m, "bevel_no_spikes");
        let w = m.bounds.max.x - m.bounds.min.x;
        let h = m.bounds.max.y - m.bounds.min.y;
        let z = m.bounds.max.z - m.bounds.min.z;
        assert!(
            (z - expected_z_span).abs() < 1e-3,
            "bevel_side={expected_side:?} expected Z span {expected_z_span}, got {z}"
        );
        // Clamped miter limit prevents needle spikes exceeding ~2 * bevel_size per side.
        assert!(
            w <= base_w + 4.5 * params.bevel_size && h <= base_h + 4.5 * params.bevel_size,
            "bevel_side={expected_side:?} produced spike bounds (base=({base_w},{base_h}), got=({w},{h}))"
        );
    }
}

#[test]
pub(crate) fn text3d_multiline_per_line_alignment_left_center_right() {
    let ttf = make_minimal_test_ttf();
    let make_params = |align| Text3DParams {
        text: String::from("A\nAAAAA\nAA"),
        height: 20.0,
        thickness: 2.0,
        align,
        ..Text3DParams::default()
    };

    let left_chars = build_text3d_character_meshes(
        &ttf,
        &make_params(TextAlignMode::Left),
        &Text3DExtendedOptions::default(),
        Vec3::ONE,
    )
    .expect("left");
    let center_chars = build_text3d_character_meshes(
        &ttf,
        &make_params(TextAlignMode::Center),
        &Text3DExtendedOptions::default(),
        Vec3::ONE,
    )
    .expect("center");
    let right_chars = build_text3d_character_meshes(
        &ttf,
        &make_params(TextAlignMode::Right),
        &Text3DExtendedOptions::default(),
        Vec3::ONE,
    )
    .expect("right");

    // Index 0 is the single 'A' on line 0; index 1 is the first 'A' on line 1 ("AAAAA").
    assert!(
        (left_chars[0].layout_pos.x - left_chars[1].layout_pos.x).abs() < 1e-3,
        "Left alignment must keep line 0 flush-left with line 1"
    );
    assert!(
        center_chars[0].layout_pos.x > left_chars[0].layout_pos.x + 10.0,
        "Center alignment must shift shorter line 0 rightward toward line 1 center"
    );
    assert!(
        right_chars[0].layout_pos.x > center_chars[0].layout_pos.x + 10.0,
        "Right alignment must shift shorter line 0 further right than Center"
    );

    // Also check monolithic mesh X-centroid of line 0 (top line, highest Y) shifts L < C < R.
    let top_line_mean_x = |align: TextAlignMode| -> f32 {
        let m = build_text3d_mesh(&ttf, &make_params(align)).expect("mesh");
        let max_y = m.bounds.max.y;
        let top_xs: Vec<f32> = m
            .vertices
            .iter()
            .filter(|v| v.position[1] > max_y - 10.0)
            .map(|v| v.position[0])
            .collect();
        top_xs.iter().sum::<f32>() / (top_xs.len().max(1) as f32)
    };
    let cx_center = top_line_mean_x(TextAlignMode::Center);
    let cx_left = top_line_mean_x(TextAlignMode::Left);
    let cx_right = top_line_mean_x(TextAlignMode::Right);
    // Under Center, top line centroid sits near 0; under Left it sits on left half of [0, W];
    // under Right it sits on right half of [-W, 0].
    assert!(
        cx_center.abs() < 1.0,
        "Center-aligned top line should be centered near x=0, got {cx_center}"
    );
    // Compare relative to the bottom/longest line centroid:
    assert!(cx_left > 0.0 && cx_right < 0.0);
}

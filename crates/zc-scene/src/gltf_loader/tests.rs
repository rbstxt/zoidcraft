use super::*;

fn single_triangle_bin() -> Vec<u8> {
    let mut bin = Vec::new();
    for p in [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for c in p {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for idx in [0_u16, 1, 2] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    bin
}

fn wrap_gltf_with_nodes(nodes_json: &str, bin_len: usize) -> String {
    format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{nodes_json}],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1}}]}}],
              "buffers": [{{"byteLength": {bin_len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}}
              ]
            }}"#
    )
}

#[test]
fn deep_node_chain_exceeding_max_depth_returns_err_without_stack_overflow() {
    let bin = single_triangle_bin();
    // Build a 256-node linear chain (> MAX_NODE_DEPTH = 128).
    let chain_len = MAX_NODE_DEPTH + 128;
    let mut nodes = Vec::with_capacity(chain_len);
    for i in 0..chain_len {
        if i + 1 < chain_len {
            nodes.push(format!(r#"{{"children": [{}]}}"#, i + 1));
        } else {
            nodes.push(String::from(r#"{"mesh": 0}"#));
        }
    }
    let gltf = wrap_gltf_with_nodes(&nodes.join(","), bin.len());
    let err = parse_gltf(&gltf, &[&bin]).expect_err("deep node chain must fail cleanly");
    assert!(
        err.to_string().contains("depth"),
        "expected depth budget error, got: {err}"
    );
}

#[test]
fn diamond_dag_exceeding_max_scene_node_visits_returns_err_cleanly() {
    let bin = single_triangle_bin();
    // 16-level diamond DAG where each node points twice to the next level -> 2^16 = 65,536 visits
    // (> MAX_SCENE_NODE_VISITS = 4,096) while depth is only 16 (< MAX_NODE_DEPTH).
    let levels = 16;
    let mut nodes = Vec::with_capacity(levels + 1);
    for i in 0..levels {
        nodes.push(format!(r#"{{"children": [{n}, {n}]}}"#, n = i + 1));
    }
    nodes.push(String::from(r#"{"mesh": 0}"#));
    let gltf = wrap_gltf_with_nodes(&nodes.join(","), bin.len());
    let err = parse_gltf(&gltf, &[&bin]).expect_err("exponential diamond DAG must fail cleanly");
    assert!(
        err.to_string().contains("visit budget"),
        "expected node visit budget error, got: {err}"
    );
}

#[test]
fn cyclic_node_graph_returns_err_cleanly() {
    let bin = single_triangle_bin();
    let nodes = r#"{"children": [1], "mesh": 0}, {"children": [0]}"#;
    let gltf = wrap_gltf_with_nodes(nodes, bin.len());
    let err = parse_gltf(&gltf, &[&bin]).expect_err("cyclic node graph must fail cleanly");
    assert!(
        err.to_string().contains("cyclic"),
        "expected cyclic node error, got: {err}"
    );
}

#[test]
fn oversized_normal_and_texcoord_accessor_counts_rejected_before_decode() {
    let bin = single_triangle_bin();
    let huge_count = 50_000_000usize;

    // NORMAL claims 50,000,000 elements over a tiny 42-byte buffer -> must be rejected
    // by pre-decode count validation before touching bufferView bounds or allocating.
    let gltf_normal = format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{{"mesh": 0}}],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "NORMAL": 2}}, "indices": 1}}]}}],
              "buffers": [{{"byteLength": {bin_len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}},
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": {huge_count}, "type": "VEC3"}}
              ]
            }}"#,
        bin_len = bin.len()
    );
    let err = parse_gltf(&gltf_normal, &[&bin])
        .expect_err("oversized NORMAL count must fail before decoding");
    assert!(
        matches!(err, GltfLoadError::InvalidJson(_))
            && err.to_string().contains("NORMAL")
            && err.to_string().contains("vertex budget"),
        "expected pre-decode NORMAL vertex budget error, got: {err}"
    );

    // TEXCOORD_0 claims 50,000,000 elements over a tiny buffer -> must also be rejected
    // by pre-decode count validation.
    let gltf_uv = format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{{"mesh": 0}}],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "TEXCOORD_0": 2}}, "indices": 1}}]}}],
              "buffers": [{{"byteLength": {bin_len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}},
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": {huge_count}, "type": "VEC2"}}
              ]
            }}"#,
        bin_len = bin.len()
    );
    let err_uv = parse_gltf(&gltf_uv, &[&bin])
        .expect_err("oversized TEXCOORD_0 count must fail before decoding");
    assert!(
        matches!(err_uv, GltfLoadError::InvalidJson(_))
            && err_uv.to_string().contains("TEXCOORD_0")
            && err_uv.to_string().contains("vertex budget"),
        "expected pre-decode TEXCOORD_0 vertex budget error, got: {err_uv}"
    );
}

#[test]
fn node_listing_excessive_children_rejected_before_pushing_stack() {
    let bin = single_triangle_bin();
    // Node 0 lists MAX_SCENE_NODE_VISITS + 1 children pointing to leaf node 1.
    let many_children = vec!["1"; MAX_SCENE_NODE_VISITS + 1].join(",");
    let nodes = format!(r#"{{"children": [{many_children}]}}, {{"mesh": 0}}"#);
    let gltf = wrap_gltf_with_nodes(&nodes, bin.len());
    let err = parse_gltf(&gltf, &[&bin])
        .expect_err("node listing > MAX_SCENE_NODE_VISITS children must fail cleanly");
    assert!(
        matches!(err, GltfLoadError::InvalidJson(_)) && err.to_string().contains("visit budget"),
        "expected node visit budget error, got: {err}"
    );
}

#[test]
fn color0_vertex_colors_base_color_factor_and_external_bin_resolver() {
    // Build binary buffer containing:
    // [0..36]:   3 VEC3 f32 positions
    // [36..42]:  3 u16 indices
    // [42..44]:  2-byte pad
    // [44..56]:  3 VEC4 u8 COLOR_0 vertices
    // [56..74]:  3 VEC3 u16 COLOR_0 vertices
    let mut bin = single_triangle_bin();
    bin.extend_from_slice(&[0_u8, 0]);
    let u8_colors: [[u8; 4]; 3] = [[255, 0, 0, 255], [0, 255, 0, 128], [0, 0, 255, 255]];
    for c in u8_colors {
        bin.extend_from_slice(&c);
    }
    let u16_colors: [[u16; 3]; 3] = [[65535, 32768, 0], [0, 65535, 0], [0, 0, 65535]];
    for c in u16_colors {
        for ch in c {
            bin.extend_from_slice(&ch.to_le_bytes());
        }
    }

    // 1. COLOR_0 VEC4 UNSIGNED_BYTE multiplied by material baseColorFactor + external .bin resolver
    let gltf_combined = format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{{"mesh": 0}}],
              "materials": [
                {{"pbrMetallicRoughness": {{"baseColorFactor": [0.5, 0.5, 1.0, 0.5]}}}}
              ],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "COLOR_0": 2}}, "indices": 1, "material": 0}}]}}],
              "buffers": [{{"uri": "external_mesh.bin", "byteLength": {len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}},
                {{"buffer": 0, "byteOffset": 44, "byteLength": 12}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}},
                {{"bufferView": 2, "byteOffset": 0, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4"}}
              ]
            }}"#,
        len = bin.len()
    );
    let mesh = load_gltf_with_resolver(gltf_combined.as_bytes(), |uri| {
        (uri == "external_mesh.bin").then(|| bin.clone())
    })
    .expect("glTF with COLOR_0 + baseColorFactor + external resolver");
    assert_eq!(mesh.colors.len(), 3);
    assert!((mesh.colors[0][0] - 0.5).abs() < 1e-3);
    assert!((mesh.colors[0][3] - 0.5).abs() < 1e-3);
    assert!((mesh.colors[1][1] - 0.5).abs() < 1e-3);
    assert!((mesh.colors[2][2] - 1.0).abs() < 1e-3);

    // 2. COLOR_0 VEC3 UNSIGNED_SHORT (alpha defaults to 1.0)
    let gltf_u16 = format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{{"mesh": 0}}],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "COLOR_0": 2}}, "indices": 1}}]}}],
              "buffers": [{{"byteLength": {len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}},
                {{"buffer": 0, "byteOffset": 56, "byteLength": 18}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}},
                {{"bufferView": 2, "byteOffset": 0, "componentType": 5123, "normalized": true, "count": 3, "type": "VEC3"}}
              ]
            }}"#,
        len = bin.len()
    );
    let mesh_u16 = parse_gltf(&gltf_u16, &[&bin]).expect("glTF with VEC3 u16 COLOR_0");
    assert_eq!(mesh_u16.colors.len(), 3);
    assert!((mesh_u16.colors[0][0] - 1.0).abs() < 1e-3);
    assert!((mesh_u16.colors[0][1] - 0.5).abs() < 1e-3);
    assert!((mesh_u16.colors[0][3] - 1.0).abs() < 1e-5);

    // 3. Material baseColorFactor only (no COLOR_0 attribute)
    let gltf_mat_only = format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [{{"mesh": 0}}],
              "materials": [
                {{"pbrMetallicRoughness": {{"baseColorFactor": [0.2, 0.6, 0.8, 0.9]}}}}
              ],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1, "material": 0}}]}}],
              "buffers": [{{"byteLength": {len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}}
              ]
            }}"#,
        len = bin.len()
    );
    let mesh_mat = parse_gltf(&gltf_mat_only, &[&bin]).expect("glTF with baseColorFactor");
    assert_eq!(mesh_mat.colors.len(), 3);
    for c in &mesh_mat.colors {
        assert!((c[0] - 0.2).abs() < 1e-5);
        assert!((c[1] - 0.6).abs() < 1e-5);
        assert!((c[2] - 0.8).abs() < 1e-5);
        assert!((c[3] - 0.9).abs() < 1e-5);
    }
}

#[test]
fn instanced_gltf_nodes_and_base64_fast_path_preserve_geometry_and_transforms() {
    let mut bin = Vec::new();
    for f in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    for idx in [0_u16, 1, 2] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    // Encode bin to standard base64 inline to test LUT fast path + unescaped JSON string fast path.
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut b64 = String::new();
    for chunk in bin.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let n = (b0 << 16) | (b1 << 8) | b2;
        b64.push(ALPHA[((n >> 18) & 63) as usize] as char);
        b64.push(ALPHA[((n >> 12) & 63) as usize] as char);
        b64.push(if chunk.len() > 1 {
            ALPHA[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        b64.push(if chunk.len() > 2 {
            ALPHA[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    let gltf = format!(
        r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0, 1, 2]}}],
              "nodes": [
                {{"mesh": 0}},
                {{"mesh": 0, "translation": [10.0, 0.0, 0.0]}},
                {{"mesh": 0, "translation": [0.0, 5.0, 0.0], "scale": [-1.0, 1.0, 1.0]}}
              ],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1}}]}}],
              "buffers": [{{"uri": "data:application/octet-stream;base64,{b64}", "byteLength": {len}}}],
              "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": 36, "byteLength": 6}}
              ],
              "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "byteOffset": 0, "componentType": 5123, "count": 3, "type": "SCALAR"}}
              ]
            }}"#,
        len = bin.len()
    );
    let mesh = parse_gltf(&gltf, &[]).expect("instanced base64 glTF should parse");
    assert_eq!(mesh.vertices.len(), 9);
    assert_eq!(mesh.triangle_count(), 3);
    assert!((mesh.bounds.min.x - (-1.0)).abs() < 1e-5);
    assert!((mesh.bounds.max.x - 11.0).abs() < 1e-5);
    assert!((mesh.bounds.max.y - 6.0).abs() < 1e-5);
    // Mirrored node 2 must have flipped winding relative to node 0.
    assert_eq!(mesh.indices[0..3], [0, 1, 2]);
    assert_eq!(mesh.indices[6..9], [6, 8, 7]);
}

use super::*;

/// Baked Shader+ `Path` inputs matching Zoidium's public shader contract.
pub(super) struct ShaderPlusPathBake {
    pub(super) points_rgba16f: Vec<u16>,
    pub(super) coverage_rgba8: Vec<u8>,
    pub(super) coverage_width: u32,
    pub(super) coverage_height: u32,
    /// Path length normalized by the source width (`u` units).
    pub(super) length_widths: f32,
    /// 256 for a resolved path, 0 for a missing or invalid reference.
    pub(super) count: usize,
}

#[derive(Clone)]
pub(super) struct ShaderPathGeometry {
    pub(super) vertices: Vec<BezierVertex2D>,
    pub(super) closed: bool,
    pub(super) feather: f32,
    pub(super) expansion: f32,
    pub(super) opacity: f32,
    pub(super) invert: bool,
}

impl Default for ShaderPathGeometry {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
            closed: false,
            feather: 0.0,
            expansion: 0.0,
            opacity: 1.0,
            invert: false,
        }
    }
}

pub(super) fn empty_shader_path_bake() -> ShaderPlusPathBake {
    ShaderPlusPathBake {
        points_rgba16f: vec![0; 256 * 4],
        coverage_rgba8: vec![0, 0, 0, 0],
        coverage_width: 1,
        coverage_height: 1,
        length_widths: 0.0,
        count: 0,
    }
}

pub(super) fn shader_path_clip<'a>(
    env: &'a EvalEnv<'_>,
    json: &serde_json::Value,
) -> Option<&'a zc_project::VideoClip> {
    // Zoidium stores the CM3 clip address. In timeline clips the first two numeric
    // components are the video-track and clip indexes; extra nested components are ignored.
    if let Some(address) = json.get("clip").and_then(serde_json::Value::as_array) {
        let nums: Vec<usize> = address
            .iter()
            .filter_map(serde_json::Value::as_u64)
            .map(|n| n as usize)
            .collect();
        if nums.len() >= 2 {
            return env
                .sequence
                .video_tracks
                .get(nums[0])
                .and_then(|track| track.clips.get(nums[1]));
        }
    }

    // ZoidCraft's pre-parity JSON used a layer id or layer name plus a mask id.
    let layer_ref = json
        .get("layerId")
        .or_else(|| json.get("layer"))
        .and_then(serde_json::Value::as_str)?;
    env.sequence.video_tracks.iter().find_map(|track| {
        track
            .clips
            .iter()
            .find(|clip| clip.layer.id.to_string() == layer_ref || clip.layer.name == layer_ref)
    })
}

pub(super) fn typed_mask_geometry(
    mask: &zc_project::LayerMask,
    env: &EvalEnv<'_>,
) -> ShaderPathGeometry {
    let flat = if !mask.path.channels.is_empty() {
        mask.path
            .channels
            .iter()
            .map(|ch| eval_f32(ch, env))
            .collect()
    } else {
        eval_property_track_f32_array(&mask.path, env)
    };
    let vertex_count = flat.len() / 6;
    let mut vertices = Vec::with_capacity(vertex_count);
    for i in 0..vertex_count {
        let b = i * 6;
        vertices.push(BezierVertex2D {
            point: [flat[b], flat[b + 1]],
            in_h: [flat[b + 2], flat[b + 3]],
            out_h: [flat[b + 4], flat[b + 5]],
        });
    }
    ShaderPathGeometry {
        vertices,
        closed: mask.closed,
        feather: mask.feather as f32,
        expansion: mask.expansion as f32,
        opacity: mask.opacity as f32,
        invert: mask.invert,
    }
}

pub(super) fn find_reference_mask_geometry(
    json: &serde_json::Value,
    env: &EvalEnv<'_>,
) -> Option<ShaderPathGeometry> {
    let is_reference = json.get("version").and_then(serde_json::Value::as_u64) == Some(1)
        && json.get("source").and_then(serde_json::Value::as_str) == Some("mask");
    let has_legacy_ref = json.get("layerId").is_some() || json.get("layer").is_some();
    if !is_reference && !has_legacy_ref {
        return None;
    }
    let clip = shader_path_clip(env, json)?;
    let mask_ref = json
        .get("mask")
        .or_else(|| json.get("maskId"))
        .or_else(|| json.get("pathId"))
        .and_then(serde_json::Value::as_str);

    if let Some(typed_masks) = env.sequence.layer_masks.get(&clip.layer.id) {
        for (idx, mask) in typed_masks.iter().enumerate() {
            if mask.enabled
                && (mask_ref.is_none()
                    || mask_ref == Some(mask.id.as_str())
                    || mask_ref == Some(mask.name.as_str())
                    || mask_ref == Some(&idx.to_string()))
            {
                return Some(typed_mask_geometry(mask, env));
            }
        }
    }

    if let Some(arr) = clip
        .layer
        .preserved
        .get("zoidiumMasks")
        .and_then(serde_json::Value::as_array)
    {
        for (idx, item) in arr.iter().enumerate() {
            let id = item.get("id").and_then(serde_json::Value::as_str);
            let name = item
                .get("properties")
                .and_then(|p| p.get("name"))
                .and_then(serde_json::Value::as_str)
                .or_else(|| item.get("name").and_then(serde_json::Value::as_str));
            if mask_ref.is_some()
                && mask_ref != id
                && mask_ref != name
                && mask_ref != Some(&idx.to_string())
            {
                continue;
            }
            let evaluated = evaluate_zoidium_masks(std::slice::from_ref(item), env);
            if let Some(mask) = evaluated.into_iter().next() {
                return Some(ShaderPathGeometry {
                    vertices: mask.vertices,
                    closed: mask.closed,
                    feather: mask.feather,
                    expansion: mask.expansion,
                    opacity: mask.opacity,
                    invert: mask.invert,
                });
            }
        }
    }
    None
}

pub(super) fn inline_path_geometry(
    json: &serde_json::Value,
    env: &EvalEnv<'_>,
) -> Option<ShaderPathGeometry> {
    let closed = json
        .get("closed")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let verts_arr = json.get("vertices")?.as_array()?;
    let mut vertices = Vec::with_capacity(verts_arr.len());
    for v in verts_arr {
        let p = eval_json_anim_vec2(v.get("point").or(Some(v)), env.frame, [0.0, 0.0]);
        let inh = eval_json_anim_vec2(v.get("in"), env.frame, [0.0, 0.0]);
        let outh = eval_json_anim_vec2(v.get("out"), env.frame, [0.0, 0.0]);
        vertices.push(BezierVertex2D {
            point: p,
            in_h: inh,
            out_h: outh,
        });
    }
    if vertices.len() < 2 {
        return None;
    }
    // Legacy inline data used either normalized UV or mask pixels. Values outside
    // [-2, 2] are pixels; otherwise treat them as UV and scale into mask pixels.
    let normalized = vertices
        .iter()
        .all(|v| v.point[0].abs() <= 2.0 && v.point[1].abs() <= 2.0);
    if normalized {
        let seq_w = env.sequence_resolution[0].max(1) as f32;
        let seq_h = env.sequence_resolution[1].max(1) as f32;
        for v in &mut vertices {
            v.point = [v.point[0] * seq_w, (1.0 - v.point[1]) * seq_h];
            v.in_h = [v.in_h[0] * seq_w, -v.in_h[1] * seq_h];
            v.out_h = [v.out_h[0] * seq_w, -v.out_h[1] * seq_h];
        }
    }
    Some(ShaderPathGeometry {
        vertices,
        closed,
        ..ShaderPathGeometry::default()
    })
}

pub(super) fn sample_shader_path_points(geometry: &ShaderPathGeometry) -> (Vec<[f32; 2]>, f32) {
    if geometry.vertices.len() == 1 {
        let point = geometry.vertices[0].point;
        return (vec![point; 256], 0.0);
    }
    let flat = flatten_bezier_vertices(&geometry.vertices, geometry.closed, 1e-6);
    if flat.points.is_empty() {
        let point = geometry.vertices.first().map_or([0.0, 0.0], |v| v.point);
        return (vec![point; 256], 0.0);
    }
    let mut ring = flat.points;
    if geometry.closed
        && ring.len() > 1
        && ring
            .first()
            .is_some_and(|a| ring.last().is_some_and(|b| a.distance_squared(*b) <= 1e-10))
    {
        ring.pop();
    }
    let points = &ring;
    let segment_count = if geometry.closed {
        points.len()
    } else {
        points.len().saturating_sub(1)
    };
    let mut lengths = vec![0.0_f32; segment_count + 1];
    for i in 0..segment_count {
        let a = points[i % points.len()];
        let b = points[(i + 1) % points.len()];
        lengths[i + 1] = lengths[i] + a.distance(b);
    }
    let total = *lengths.last().unwrap_or(&0.0);
    let mut samples = Vec::with_capacity(256);
    for i in 0..256 {
        let target = if total <= 1e-6 {
            0.0
        } else if geometry.closed {
            total * i as f32 / 256.0
        } else {
            total * i as f32 / 255.0
        };
        if target <= 0.0 || segment_count == 0 {
            samples.push(points[0].to_array());
            continue;
        }
        if target >= total {
            let idx = if geometry.closed { 0 } else { points.len() - 1 };
            samples.push(points[idx].to_array());
            continue;
        }
        let seg = lengths
            .windows(2)
            .position(|w| target >= w[0] && target <= w[1])
            .unwrap_or(segment_count - 1);
        let span = (lengths[seg + 1] - lengths[seg]).max(1e-6);
        let u = ((target - lengths[seg]) / span).clamp(0.0, 1.0);
        let a = points[seg % points.len()];
        let b = points[(seg + 1) % points.len()];
        samples.push(a.lerp(b, u).to_array());
    }
    (samples, total)
}

/// Bakes a Shader+ `Path` property to the public Zoidium contract:
/// 256 equally spaced xy points in shader UV space, alpha coverage in mask space,
/// length normalized by source width, and count 0 when the reference is missing.
pub(super) fn bake_shader_plus_path_rgba16f(
    val: &PropertyValue,
    env: &EvalEnv<'_>,
) -> ShaderPlusPathBake {
    let parsed_owned;
    let json_val: Option<&serde_json::Value> = match val {
        PropertyValue::Json(v) => Some(v),
        PropertyValue::Text(s) => {
            parsed_owned = serde_json::from_str::<serde_json::Value>(s).ok();
            parsed_owned.as_ref()
        }
        _ => None,
    };
    let Some(json) = json_val else {
        return empty_shader_path_bake();
    };
    if json.is_null() {
        return empty_shader_path_bake();
    }

    let geometry =
        find_reference_mask_geometry(json, env).or_else(|| inline_path_geometry(json, env));
    let Some(geometry) = geometry else {
        return empty_shader_path_bake();
    };
    if geometry.vertices.is_empty() {
        return empty_shader_path_bake();
    }

    let source_w = env.sequence_resolution[0].max(1) as f32;
    let source_h = env.sequence_resolution[1].max(1) as f32;
    let (samples_px, length_px) = sample_shader_path_points(&geometry);
    let mut points_rgba16f = Vec::with_capacity(256 * 4);
    for [x, y] in samples_px {
        points_rgba16f.push(f32_to_f16_bits(x / source_w));
        points_rgba16f.push(f32_to_f16_bits(1.0 - y / source_h));
        points_rgba16f.push(f32_to_f16_bits(0.0));
        points_rgba16f.push(f32_to_f16_bits(1.0));
    }

    // Shader coverage is capped at a 1024 px long side, independent of the layer-mask
    // renderer's own 2048 px composite cap.
    let scale = (1024.0 / source_w.max(source_h)).min(1.0);
    let coverage_width = (source_w * scale).round().max(1.0) as u32;
    let coverage_height = (source_h * scale).round().max(1.0) as u32;
    let scaled_vertices = geometry
        .vertices
        .iter()
        .map(|v| {
            [
                v.point[0] * scale,
                v.point[1] * scale,
                v.in_h[0] * scale,
                v.in_h[1] * scale,
                v.out_h[0] * scale,
                v.out_h[1] * scale,
            ]
        })
        .collect();
    let raster_mask = ShapePlusMask {
        vertices: scaled_vertices,
        closed: geometry.closed,
        mode: "add".to_owned(),
        feather: geometry.feather * scale,
        expansion: geometry.expansion * scale,
        opacity: geometry.opacity,
        invert: geometry.invert,
        enabled: true,
    };
    let coverage = rasterize_masks_aa(
        std::slice::from_ref(&raster_mask),
        coverage_width,
        coverage_height,
    );
    let mut coverage_rgba8 = Vec::with_capacity(coverage.len() * 4);
    for alpha in coverage {
        coverage_rgba8.extend_from_slice(&[255, 255, 255, alpha]);
    }

    ShaderPlusPathBake {
        points_rgba16f,
        coverage_rgba8,
        coverage_width,
        coverage_height,
        length_widths: if source_w > 0.0 {
            length_px / source_w
        } else {
            0.0
        },
        count: 256,
    }
}

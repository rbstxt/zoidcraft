use super::*;

pub(crate) fn build_text_fill_draws<'a>(
    items: &'a [(Arc<GpuMesh>, Mat4, f32)],
    fill: [f32; 4],
    side: CullSide,
) -> Vec<MeshDrawCall<'a>> {
    items
        .iter()
        .filter_map(|(mesh, mat, char_op)| {
            let eff_op = (fill[3] * *char_op).clamp(0.0, 1.0);
            if eff_op <= 1e-4 {
                return None;
            }
            Some(MeshDrawCall {
                mesh: mesh.as_ref(),
                model: mat.to_cols_array_2d(),
                normal_matrix: compute_normal_matrix(*mat),
                material: MaterialParams {
                    shading: ShadingModel::Basic,
                    base_color: [fill[0], fill[1], fill[2]],
                    opacity: eff_op,
                    side,
                    blend: if eff_op < 0.999 {
                        MaterialBlend::Normal
                    } else {
                        MaterialBlend::Opaque
                    },
                    ..Default::default()
                },
                albedo_view: None,
                normal_view: None,
                matcap_view: None,
                cast_shadow: false,
                receive_shadow: false,
            })
        })
        .collect()
}

pub(crate) fn hash_paint_ops(mut h: u64, paint_ops: &[EvalPaintOp]) -> u64 {
    h = hash_u64(h, paint_ops.len() as u64);
    for op in paint_ops {
        match op {
            EvalPaintOp::Fill(c) => {
                h = hash_u64(h, 1);
                for ch in c {
                    h = hash_u64(h, u64::from(ch.to_bits()));
                }
            }
            EvalPaintOp::Stroke(c, w) => {
                h = hash_u64(h, 2);
                for ch in c {
                    h = hash_u64(h, u64::from(ch.to_bits()));
                }
                h = hash_u64(h, u64::from(w.to_bits()));
            }
        }
    }
    h
}

/// Rasterizes a flat 2D text `MeshData` on CPU with 2x2 subpixel supersampling into a tight
/// padded bounding box `(bx0, by0, bw, bh, silhouette_rgba)` matching the ortho camera transform.
pub(crate) fn rasterize_mesh_silhouette_2x2_boxed(
    mesh: &MeshData,
    model: Mat4,
    canvas_w: u32,
    canvas_h: u32,
    pad_px: f32,
) -> Option<(usize, usize, usize, usize, Vec<u8>)> {
    if canvas_w == 0 || canvas_h == 0 || mesh.indices.len() < 3 || mesh.vertices.is_empty() {
        return None;
    }
    let half_w = (canvas_w as f32) * 0.5;
    let half_h = (canvas_h as f32) * 0.5;
    let screen_pts: Vec<[f32; 2]> = mesh
        .vertices
        .iter()
        .map(|v| {
            let p = model.transform_point3(Vec3::from_array(v.position));
            [p.x + half_w, half_h - p.y]
        })
        .collect();

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (Some(&a), Some(&b), Some(&c)) = (
            screen_pts.get(tri[0] as usize),
            screen_pts.get(tri[1] as usize),
            screen_pts.get(tri[2] as usize),
        ) else {
            continue;
        };
        for p in [a, b, c] {
            if p[0].is_finite() && p[1].is_finite() {
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
        }
    }
    if !min_x.is_finite() || !max_x.is_finite() || !min_y.is_finite() || !max_y.is_finite() {
        return None;
    }

    let pad = pad_px.max(0.0) + 2.0;
    let bx0 = ((min_x - pad).floor() as isize).clamp(0, canvas_w as isize) as usize;
    let bx1 = ((max_x + pad).ceil() as isize).clamp(0, canvas_w as isize) as usize;
    let by0 = ((min_y - pad).floor() as isize).clamp(0, canvas_h as isize) as usize;
    let by1 = ((max_y + pad).ceil() as isize).clamp(0, canvas_h as isize) as usize;
    if bx0 >= bx1 || by0 >= by1 {
        return None;
    }

    let bw = bx1 - bx0;
    let bh = by1 - by0;
    let mut cov_bits = vec![0u8; bw * bh];
    const SUB_OFFSETS: [(f32, f32); 4] = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];

    for tri in mesh.indices.as_chunks::<3>().0 {
        let (Some(&a), Some(&b_raw), Some(&c_raw)) = (
            screen_pts.get(tri[0] as usize),
            screen_pts.get(tri[1] as usize),
            screen_pts.get(tri[2] as usize),
        ) else {
            continue;
        };
        let (mut b, mut c) = (b_raw, c_raw);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if !area.is_finite() || area.abs() < 1e-6 {
            continue;
        }
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        let tx0 =
            (a[0].min(b[0]).min(c[0]).floor() as isize).clamp(bx0 as isize, bx1 as isize) as usize;
        let tx1 =
            (a[0].max(b[0]).max(c[0]).ceil() as isize).clamp(bx0 as isize, bx1 as isize) as usize;
        let ty0 =
            (a[1].min(b[1]).min(c[1]).floor() as isize).clamp(by0 as isize, by1 as isize) as usize;
        let ty1 =
            (a[1].max(b[1]).max(c[1]).ceil() as isize).clamp(by0 as isize, by1 as isize) as usize;
        if tx0 >= tx1 || ty0 >= ty1 {
            continue;
        }

        let abx = b[0] - a[0];
        let aby = b[1] - a[1];
        let bcx = c[0] - b[0];
        let bcy = c[1] - b[1];
        let cax = a[0] - c[0];
        let cay = a[1] - c[1];

        for y in ty0..ty1 {
            let row = (y - by0) * bw;
            let yf = y as f32;
            for x in tx0..tx1 {
                let slot = &mut cov_bits[row + (x - bx0)];
                if *slot == 0x0F {
                    continue;
                }
                let xf = x as f32;
                let mut mask = *slot;
                for (si, &(ox, oy)) in SUB_OFFSETS.iter().enumerate() {
                    let bit = 1u8 << si;
                    if (mask & bit) != 0 {
                        continue;
                    }
                    let px = xf + ox;
                    let py = yf + oy;
                    let e0 = abx * (py - a[1]) - aby * (px - a[0]);
                    let e1 = bcx * (py - b[1]) - bcy * (px - b[0]);
                    let e2 = cax * (py - c[1]) - cay * (px - c[0]);
                    if e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0 {
                        mask |= bit;
                    }
                }
                *slot = mask;
            }
        }
    }

    let mut sil = vec![0u8; bw * bh * 4];
    for (i, &bits) in cov_bits.iter().enumerate() {
        if bits != 0 {
            let alpha = match bits.count_ones() {
                1 => 64,
                2 => 128,
                3 => 191,
                _ => 255,
            };
            let off = i * 4;
            sil[off] = alpha;
            sil[off + 1] = alpha;
            sil[off + 2] = alpha;
            sil[off + 3] = alpha;
        }
    }
    Some((bx0, by0, bw, bh, sil))
}

#[derive(Default)]
pub(crate) struct ShapePlusTextFontInfo {
    pub(crate) has_text: bool,
    pub(crate) font: Option<String>,
    pub(crate) fallback_font: Option<String>,
    pub(crate) combined_text: String,
}

pub(crate) fn extract_shape_plus_prop_string(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(obj) = val.as_object() {
        if let Some(s) = obj.get("value").and_then(serde_json::Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        if let Some(kfs) = obj.get("keyframes").and_then(serde_json::Value::as_array) {
            for kf in kfs {
                if let Some(s) = kf.get("value").and_then(serde_json::Value::as_str) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_owned());
                    }
                }
            }
        }
    }
    None
}

pub(crate) fn collect_shape_plus_text_font_info(
    node: &serde_json::Value,
    out: &mut ShapePlusTextFontInfo,
    depth: usize,
) {
    if depth > 24 {
        return;
    }
    match node {
        serde_json::Value::Object(obj) => {
            if obj.get("kind").and_then(serde_json::Value::as_str) == Some("text") {
                out.has_text = true;
                let props = obj.get("properties").and_then(serde_json::Value::as_object);
                let lookup = |keys: &[&str]| -> Option<String> {
                    for &k in keys {
                        if let Some(v) = props.and_then(|p| p.get(k)).or_else(|| obj.get(k))
                            && let Some(s) = extract_shape_plus_prop_string(v)
                        {
                            return Some(s);
                        }
                    }
                    None
                };
                if out.font.is_none() {
                    out.font = lookup(&[
                        "font",
                        "fontFamily",
                        "font_family",
                        "fontAsset",
                        "font_asset",
                        "fontName",
                        "font_name",
                    ]);
                }
                if out.fallback_font.is_none() {
                    out.fallback_font = lookup(&[
                        "fallbackFont",
                        "fallback_font",
                        "fallbackFontFamily",
                        "fallback_font_family",
                    ]);
                }
                if let Some(src_text) = lookup(&["sourceText", "text", "source_text"]) {
                    out.combined_text.push_str(&src_text);
                }
            }
            if let Some(contents) = obj.get("contents").and_then(serde_json::Value::as_array) {
                for child in contents {
                    collect_shape_plus_text_font_info(child, out, depth + 1);
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for child in arr {
                collect_shape_plus_text_font_info(child, out, depth + 1);
            }
        }
        _ => {}
    }
}

pub(crate) fn find_font_asset_hash(project: &Project, font_key: &str) -> Option<u64> {
    let key = font_key.trim();
    if key.is_empty() {
        return None;
    }
    if let Some(rec) = project.assets.get(key) {
        return Some(hash_asset_record(rec));
    }
    project.assets.values().find_map(|rec| {
        let matches = rec.url.as_deref() == Some(key)
            || rec.filename == key
            || rec
                .preserved
                .get("legacy_pz_asset_key")
                .and_then(serde_json::Value::as_str)
                == Some(key);
        matches.then(|| hash_asset_record(rec))
    })
}

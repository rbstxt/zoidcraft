use super::*;

/// Evaluates Fritsch-Butland monotone cubic Hermite spline (matching Zoidium `graph-curves.js:102-148`).
pub(crate) fn eval_monotone_cubic_curve(points: &[(f32, f32)], t: f32) -> f32 {
    if points.is_empty() {
        return t.clamp(0.0, 1.0);
    }
    if points.len() == 1 || t <= points[0].0 {
        return points[0].1.clamp(0.0, 1.0);
    }
    let last = points[points.len() - 1];
    if t >= last.0 {
        return last.1.clamp(0.0, 1.0);
    }
    let n = points.len();
    let mut dxs = Vec::with_capacity(n - 1);
    let mut secants = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let dx = (points[i + 1].0 - points[i].0).max(1e-6);
        dxs.push(dx);
        secants.push((points[i + 1].1 - points[i].1) / dx);
    }
    let mut slopes = vec![0.0_f32; n];
    slopes[0] = secants[0];
    slopes[n - 1] = secants[n - 2];
    for i in 1..(n - 1) {
        let a = secants[i - 1];
        let b = secants[i];
        if a * b <= 0.0 {
            slopes[i] = 0.0;
        } else {
            let w1 = 2.0 * dxs[i] + dxs[i - 1];
            let w2 = dxs[i] + 2.0 * dxs[i - 1];
            slopes[i] = (w1 + w2) / (w1 / a + w2 / b);
        }
    }

    let mut seg = 0;
    for i in 0..(n - 1) {
        if t <= points[i + 1].0 {
            seg = i;
            break;
        }
    }
    let h = dxs[seg];
    let u = ((t - points[seg].0) / h).clamp(0.0, 1.0);
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = u3 - 2.0 * u2 + u;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = u3 - u2;
    (h00 * points[seg].1
        + h10 * h * slopes[seg]
        + h01 * points[seg + 1].1
        + h11 * h * slopes[seg + 1])
        .clamp(0.0, 1.0)
}

pub(crate) fn parse_curve_points(val: Option<&serde_json::Value>) -> Option<Vec<(f32, f32)>> {
    let arr = val?.as_array()?;
    let mut parsed: Vec<(f32, f32)> = arr
        .iter()
        .filter_map(|p| {
            if let Some(a) = p.as_array()
                && a.len() >= 2
            {
                Some((a[0].as_f64()? as f32, a[1].as_f64()? as f32))
            } else if let Some(obj) = p.as_object() {
                let x = obj.get("x").and_then(serde_json::Value::as_f64)? as f32;
                let y = obj.get("y").and_then(serde_json::Value::as_f64)? as f32;
                Some((x, y))
            } else {
                None
            }
        })
        .collect();
    if parsed.is_empty() {
        return None;
    }
    parsed.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Deduplicate points within 0.0001 in X (matching Zoidium `graph-curves.js:52-68`).
    let mut dedup: Vec<(f32, f32)> = Vec::with_capacity(parsed.len().min(16));
    for pt in parsed {
        if dedup.last().is_none_or(|prev| (pt.0 - prev.0).abs() > 1e-4) {
            dedup.push((pt.0.clamp(0.0, 1.0), pt.1.clamp(0.0, 1.0)));
            if dedup.len() >= 16 {
                break;
            }
        }
    }
    Some(dedup)
}

/// Bakes a Shader+ Curve LUT to 1024×1 `Rgba16Float` (`Vec<u16>` of 1024*4 half-float bits)
/// strictly in `[0, 1]` and returns `(f16_bits, range)` (P8 P1-4, P2-2).
pub(crate) fn bake_shader_plus_curve_rgba16f(
    curve_json: &serde_json::Value,
) -> (Vec<u16>, [f32; 2]) {
    let parsed_owned;
    let obj = match curve_json {
        serde_json::Value::String(s) => {
            parsed_owned =
                serde_json::from_str::<serde_json::Value>(s).unwrap_or(serde_json::Value::Null);
            &parsed_owned
        }
        other => other,
    };
    let range = obj
        .get("range")
        .and_then(serde_json::Value::as_array)
        .filter(|a| a.len() >= 2)
        .map_or([0.0_f32, 1.0_f32], |a| {
            [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(1.0) as f32,
            ]
        });

    // Zoidium encodes `"channels": "rgba" | "single"` as a string metadata field alongside
    // top-level `"common"/"red"/"green"/"blue"` arrays; only descend into `"channels"` when
    // it is actually a nested JSON object.
    let channels_obj = match obj.get("channels") {
        Some(v) if v.is_object() => v,
        _ => obj,
    };
    let common_pts = parse_curve_points(
        channels_obj
            .get("common")
            .or_else(|| channels_obj.get("composite"))
            .or_else(|| channels_obj.get("rgb"))
            .or_else(|| obj.get("points")),
    );
    let r_pts = parse_curve_points(channels_obj.get("red").or_else(|| channels_obj.get("r")));
    let g_pts = parse_curve_points(channels_obj.get("green").or_else(|| channels_obj.get("g")));
    let b_pts = parse_curve_points(channels_obj.get("blue").or_else(|| channels_obj.get("b")));
    let is_rgb = r_pts.is_some() || g_pts.is_some() || b_pts.is_some();

    let mut out = Vec::with_capacity(1024 * 4);
    for i in 0..1024 {
        let t = (i as f32) / 1023.0;
        let common = common_pts
            .as_deref()
            .map_or(t, |pts| eval_monotone_cubic_curve(pts, t));
        let (r, g, b, a) = if is_rgb {
            let rv = r_pts
                .as_deref()
                .map_or(t, |pts| eval_monotone_cubic_curve(pts, t));
            let gv = g_pts
                .as_deref()
                .map_or(t, |pts| eval_monotone_cubic_curve(pts, t));
            let bv = b_pts
                .as_deref()
                .map_or(t, |pts| eval_monotone_cubic_curve(pts, t));
            (rv, gv, bv, common)
        } else {
            // Single mode writes `[common, common, common, common]` per Zoidium `bake.js:136`.
            (common, common, common, common)
        };
        out.push(f32_to_f16_bits(r));
        out.push(f32_to_f16_bits(g));
        out.push(f32_to_f16_bits(b));
        out.push(f32_to_f16_bits(a));
    }
    (out, range)
}

pub(crate) fn bake_color_curves_lut_rgba8(curve_json: &serde_json::Value) -> Vec<[u8; 4]> {
    // P4 P0-23: Parse stringified JSON curves from Zoidium `.pz` files, support both
    // `composite`/`red`/`green`/`blue` and `rgb`/`r`/`g`/`b`/`a`, and use Fritsch-Butland
    // monotone cubic Hermite interpolation instead of piecewise linear.
    let parsed_owned;
    let obj = match curve_json {
        serde_json::Value::String(s) => {
            parsed_owned =
                serde_json::from_str::<serde_json::Value>(s).unwrap_or(serde_json::Value::Null);
            &parsed_owned
        }
        other => other,
    };
    let master_pts = parse_curve_points(obj.get("composite").or_else(|| obj.get("rgb")));
    let r_pts = parse_curve_points(obj.get("red").or_else(|| obj.get("r")));
    let g_pts = parse_curve_points(obj.get("green").or_else(|| obj.get("g")));
    let b_pts = parse_curve_points(obj.get("blue").or_else(|| obj.get("b")));
    let a_pts = parse_curve_points(obj.get("alpha").or_else(|| obj.get("a")));

    let mut lut = Vec::with_capacity(256);
    for i in 0..256 {
        let t = i as f32 / 255.0;
        let master = master_pts
            .as_deref()
            .map_or(t, |pts| eval_monotone_cubic_curve(pts, t));
        let r = r_pts
            .as_deref()
            .map_or(master, |pts| eval_monotone_cubic_curve(pts, master));
        let g = g_pts
            .as_deref()
            .map_or(master, |pts| eval_monotone_cubic_curve(pts, master));
        let b = b_pts
            .as_deref()
            .map_or(master, |pts| eval_monotone_cubic_curve(pts, master));
        let a = a_pts
            .as_deref()
            .map_or(t, |pts| eval_monotone_cubic_curve(pts, t));
        lut.push([
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        ]);
    }
    lut
}

pub(crate) fn parse_cube_lut_bytes(
    bytes: &[u8],
    max_texture_dim: u32,
) -> Option<(RegParamValue, [f32; 3], [f32; 3])> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut size_1d: Option<usize> = None;
    let mut size_3d: Option<u32> = None;
    let mut domain_min = [0.0_f32; 3];
    let mut domain_max = [1.0_f32; 3];
    let mut triplets: Vec<[f32; 3]> = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        match tokens[0] {
            "TITLE" | "LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE" => continue,
            "LUT_1D_SIZE" => {
                if let Some(tok) = tokens.get(1) {
                    size_1d = tok.parse().ok();
                }
                continue;
            }
            "LUT_3D_SIZE" => {
                if let Some(tok) = tokens.get(1) {
                    size_3d = tok.parse().ok();
                }
                continue;
            }
            "DOMAIN_MIN" => {
                if tokens.len() == 4
                    && let (Ok(r), Ok(g), Ok(b)) = (
                        tokens[1].parse::<f32>(),
                        tokens[2].parse::<f32>(),
                        tokens[3].parse::<f32>(),
                    )
                    && r.is_finite()
                    && g.is_finite()
                    && b.is_finite()
                {
                    domain_min = [r, g, b];
                }
                continue;
            }
            "DOMAIN_MAX" => {
                if tokens.len() == 4
                    && let (Ok(r), Ok(g), Ok(b)) = (
                        tokens[1].parse::<f32>(),
                        tokens[2].parse::<f32>(),
                        tokens[3].parse::<f32>(),
                    )
                    && r.is_finite()
                    && g.is_finite()
                    && b.is_finite()
                {
                    domain_max = [r, g, b];
                }
                continue;
            }
            _ => {}
        }
        if tokens.len() == 3
            && let (Ok(r), Ok(g), Ok(b)) = (
                tokens[0].parse::<f32>(),
                tokens[1].parse::<f32>(),
                tokens[2].parse::<f32>(),
            )
            && r.is_finite()
            && g.is_finite()
            && b.is_finite()
        {
            triplets.push([r, g, b]);
        }
    }

    if let Some(n) = size_3d {
        if !(2..=MAX_CUBE_LUT_3D_SIZE).contains(&n) {
            return None;
        }
        let unwrapped_w = n.checked_mul(n)?;
        if unwrapped_w > max_texture_dim || n > max_texture_dim {
            return None;
        }
        let n_usize = n as usize;
        let total = n_usize.checked_mul(n_usize)?.checked_mul(n_usize)?;
        let byte_len = total.checked_mul(4)?;
        if triplets.len() < total {
            return None;
        }
        let mut data = vec![0u8; byte_len];
        for b in 0..n_usize {
            for g in 0..n_usize {
                for r in 0..n_usize {
                    let src_idx = b * n_usize * n_usize + g * n_usize + r;
                    let rgb = triplets[src_idx];
                    let dst_idx = (g * n_usize * n_usize + b * n_usize + r) * 4;
                    data[dst_idx] = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
                    data[dst_idx + 1] = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
                    data[dst_idx + 2] = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
                    data[dst_idx + 3] = 255;
                }
            }
        }
        return Some((
            RegParamValue::Lut3D { size: n, data },
            domain_min,
            domain_max,
        ));
    }

    let max_1d = MAX_CUBE_LUT_1D_SIZE.min(max_texture_dim as usize);
    let len = size_1d.unwrap_or(triplets.len());
    if (2..=max_1d).contains(&len) && triplets.len() >= len {
        let entries: Vec<[u8; 4]> = triplets
            .into_iter()
            .take(len)
            .map(|rgb| {
                [
                    (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    255,
                ]
            })
            .collect();
        return Some((RegParamValue::Lut1D(entries), domain_min, domain_max));
    }
    None
}

use super::*;

pub(crate) fn srgb_to_linear_cpu(x: f32) -> f32 {
    let cx = x.clamp(0.0, 1.0);
    if cx <= 0.04045 {
        cx / 12.92
    } else {
        ((cx + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn dominant_channel_triple(c: [f32; 3]) -> (usize, usize, usize) {
    if c[0] >= c[1] && c[0] >= c[2] {
        (0, 1, 2)
    } else if c[1] >= c[0] && c[1] >= c[2] {
        (1, 0, 2)
    } else {
        (2, 0, 1)
    }
}

pub(crate) fn rgb_hue_cpu(c: [f32; 3]) -> f32 {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let d = mx - mn;
    if d < 1e-7 {
        return 0.0;
    }
    let h = if (mx - c[0]).abs() < 1e-7 {
        let mut t = (c[1] - c[2]) / d;
        if c[1] < c[2] {
            t += 6.0;
        }
        t / 6.0
    } else if (mx - c[1]).abs() < 1e-7 {
        ((c[2] - c[0]) / d + 2.0) / 6.0
    } else {
        ((c[0] - c[1]) / d + 4.0) / 6.0
    };
    h.rem_euclid(1.0)
}

pub(crate) fn eval_monotone_cubic_curve(pts_in: &[[f32; 2]], x: f32) -> f32 {
    if pts_in.is_empty() {
        return x.clamp(0.0, 1.0);
    }
    if pts_in.len() == 1 {
        return pts_in[0][1].clamp(0.0, 1.0);
    }
    let mut pts: Vec<[f32; 2]> = pts_in
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
        .collect();
    if pts.len() < 2 {
        return x.clamp(0.0, 1.0);
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    // Deduplicate identical x coordinates
    let mut uniq: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
    for p in pts {
        if let Some(last) = uniq.last_mut()
            && (p[0] - last[0]).abs() < 1e-5
        {
            last[1] = p[1];
            continue;
        }
        uniq.push(p);
    }
    if uniq.len() < 2 {
        return uniq[0][1].clamp(0.0, 1.0);
    }
    let cx = x.clamp(0.0, 1.0);
    if cx <= uniq[0][0] {
        return uniq[0][1].clamp(0.0, 1.0);
    }
    let last = uniq.len() - 1;
    if cx >= uniq[last][0] {
        return uniq[last][1].clamp(0.0, 1.0);
    }

    // Fritsch-Carlson monotone cubic Hermite tangents
    let n = uniq.len();
    let mut dx = vec![0.0_f32; n - 1];
    let mut delta = vec![0.0_f32; n - 1];
    for i in 0..(n - 1) {
        dx[i] = (uniq[i + 1][0] - uniq[i][0]).max(1e-6);
        delta[i] = (uniq[i + 1][1] - uniq[i][1]) / dx[i];
    }
    let mut m = vec![0.0_f32; n];
    m[0] = delta[0];
    m[n - 1] = delta[n - 2];
    for i in 1..(n - 1) {
        if delta[i - 1] * delta[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            m[i] = 0.5 * (delta[i - 1] + delta[i]);
        }
    }
    for i in 0..(n - 1) {
        if delta[i].abs() < 1e-6 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / delta[i];
            let b = m[i + 1] / delta[i];
            let h = a.hypot(b);
            if h > 3.0 {
                let s = 3.0 / h;
                m[i] = s * a * delta[i];
                m[i + 1] = s * b * delta[i];
            }
        }
    }

    let mut seg = 0usize;
    for i in 0..(n - 1) {
        if cx >= uniq[i][0] && cx <= uniq[i + 1][0] {
            seg = i;
            break;
        }
    }
    let h = dx[seg];
    let t = ((cx - uniq[seg][0]) / h).clamp(0.0, 1.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    (h00 * uniq[seg][1] + h10 * h * m[seg] + h01 * uniq[seg + 1][1] + h11 * h * m[seg + 1])
        .clamp(0.0, 1.0)
}

pub(crate) fn parse_curve_points_value(v: &serde_json::Value) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    let Some(arr) = v.as_array() else {
        return out;
    };
    for item in arr {
        if let Some(pair) = item.as_array() {
            if pair.len() >= 2
                && let (Some(x), Some(y)) = (pair[0].as_f64(), pair[1].as_f64())
            {
                out.push([x as f32, y as f32]);
            }
        } else if let Some(obj) = item.as_object()
            && let (Some(x), Some(y)) = (
                obj.get("x").and_then(serde_json::Value::as_f64),
                obj.get("y").and_then(serde_json::Value::as_f64),
            )
        {
            out.push([x as f32, y as f32]);
        }
    }
    out
}

pub(crate) fn bake_curves_json_rgba8(json_str: &str) -> Vec<u8> {
    let mut out = vec![0u8; 256 * 4];
    let parsed: serde_json::Value =
        serde_json::from_str(json_str).unwrap_or(serde_json::Value::Null);
    let empty: Vec<[f32; 2]> = Vec::new();
    let pick = |keys: &[&str]| -> Vec<[f32; 2]> {
        let Some(obj) = parsed.as_object() else {
            return Vec::new();
        };
        for k in keys {
            if let Some(v) = obj.get(*k) {
                let pts = parse_curve_points_value(v);
                if !pts.is_empty() {
                    return pts;
                }
            }
        }
        empty.clone()
    };
    let master = pick(&["master", "rgb", "luma", "c"]);
    let red = pick(&["r", "red"]);
    let green = pick(&["g", "green"]);
    let blue = pick(&["b", "blue"]);
    let alpha = pick(&["a", "alpha"]);

    for i in 0..256usize {
        let x = (i as f32) / 255.0;
        let eval_ch = |ch: &[[f32; 2]]| -> f32 {
            let v1 = if ch.is_empty() {
                x
            } else {
                eval_monotone_cubic_curve(ch, x)
            };
            if master.is_empty() {
                v1
            } else {
                eval_monotone_cubic_curve(&master, v1)
            }
        };
        let r = eval_ch(&red);
        let g = eval_ch(&green);
        let b = eval_ch(&blue);
        let a = if alpha.is_empty() {
            x
        } else {
            eval_monotone_cubic_curve(&alpha, x)
        };
        out[i * 4] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[i * 4 + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[i * 4 + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[i * 4 + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    out
}

pub(crate) fn bake_scurve_json_rgba8(json_str: &str) -> Vec<u8> {
    let mut out = vec![0u8; 256 * 4];
    let parsed: serde_json::Value =
        serde_json::from_str(json_str).unwrap_or(serde_json::Value::Null);
    let pts = if parsed.is_array() {
        parse_curve_points_value(&parsed)
    } else if let Some(obj) = parsed.as_object() {
        obj.get("points")
            .or_else(|| obj.get("master"))
            .or_else(|| obj.get("curve"))
            .map(parse_curve_points_value)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for i in 0..256usize {
        let x = (i as f32) / 255.0;
        let y = if pts.is_empty() {
            x
        } else {
            eval_monotone_cubic_curve(&pts, x)
        };
        let u8v = (y.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[i * 4] = u8v;
        out[i * 4 + 1] = u8v;
        out[i * 4 + 2] = u8v;
        out[i * 4 + 3] = 255;
    }
    out
}

use super::*;

/// Applies a vertex tangent mode (`"corner"`, `"smooth"`, or `"symmetric"`) to vertex `idx`.
pub(crate) fn apply_vertex_mode_to_contour(
    vertices: &mut [BezierVertex2D],
    modes: &mut [String],
    idx: usize,
    mode: &str,
    closed: bool,
) {
    let n = vertices.len();
    if idx >= n || idx >= modes.len() {
        return;
    }
    if mode == "corner" {
        modes[idx] = "corner".to_owned();
        vertices[idx].in_h = [0.0, 0.0];
        vertices[idx].out_h = [0.0, 0.0];
        return;
    }
    if !matches!(mode, "smooth" | "symmetric") {
        modes[idx] = "corner".to_owned();
        return;
    }
    modes[idx] = mode.to_owned();
    let pt = vertices[idx].point;
    let unit = |v: [f64; 2]| -> ([f64; 2], f64) {
        let len = v[0].hypot(v[1]);
        if len > 1e-9 {
            ([v[0] / len, v[1] / len], len)
        } else {
            ([0.0, 0.0], 0.0)
        }
    };
    let (b_dir, before_len) = if closed || idx > 0 {
        let prev = vertices[if idx > 0 { idx - 1 } else { n - 1 }].point;
        unit([pt[0] - prev[0], pt[1] - prev[1]])
    } else {
        ([0.0, 0.0], 0.0)
    };
    let (a_dir, after_len) = if closed || idx + 1 < n {
        let next = vertices[(idx + 1) % n].point;
        unit([next[0] - pt[0], next[1] - pt[1]])
    } else {
        ([0.0, 0.0], 0.0)
    };
    let (mut dir, dir_len) = unit([b_dir[0] + a_dir[0], b_dir[1] + a_dir[1]]);
    if dir_len <= 1e-9 {
        dir = [1.0, 0.0];
    }
    let cur_out = vertices[idx].out_h[0].hypot(vertices[idx].out_h[1]);
    let cur_in = vertices[idx].in_h[0].hypot(vertices[idx].in_h[1]);
    let out_len = if cur_out > 1e-4 {
        cur_out
    } else if after_len > 1e-4 {
        after_len / 3.0
    } else if before_len > 1e-4 {
        before_len / 3.0
    } else {
        30.0
    };
    let in_len = if mode == "symmetric" {
        out_len
    } else if cur_in > 1e-4 {
        cur_in
    } else if before_len > 1e-4 {
        before_len / 3.0
    } else {
        out_len
    };
    vertices[idx].in_h = [-dir[0] * in_len, -dir[1] * in_len];
    vertices[idx].out_h = [dir[0] * out_len, dir[1] * out_len];
}

/// Applies an interactive tangent handle drag obeying `"symmetric"`, `"smooth"`, `"corner"`,
/// and `Alt`-drag broken-handle behavior.
pub(crate) fn apply_handle_drag(
    vertex: &mut BezierVertex2D,
    mode: &mut String,
    is_in_handle: bool,
    new_handle: [f64; 2],
    alt_down: bool,
    broken_opposite: &mut Option<[f64; 2]>,
    current_opposite: [f64; 2],
) {
    let set_pair = |v: &mut BezierVertex2D, dragged: [f64; 2], opp: [f64; 2]| {
        if is_in_handle {
            v.in_h = dragged;
            v.out_h = opp;
        } else {
            v.out_h = dragged;
            v.in_h = opp;
        }
    };
    if alt_down {
        let frozen = *broken_opposite.get_or_insert(current_opposite);
        set_pair(vertex, new_handle, frozen);
        *mode = "corner".to_owned();
        return;
    }
    *broken_opposite = None;
    let init_opp = if is_in_handle {
        vertex.out_h
    } else {
        vertex.in_h
    };
    let next_opp = match mode.as_str() {
        "symmetric" => [-new_handle[0], -new_handle[1]],
        "smooth" => {
            let (dl, ol) = (
                new_handle[0].hypot(new_handle[1]),
                init_opp[0].hypot(init_opp[1]),
            );
            if dl > 1e-6 && ol > 1e-4 {
                [-new_handle[0] / dl * ol, -new_handle[1] / dl * ol]
            } else {
                init_opp
            }
        }
        _ => init_opp,
    };
    set_pair(vertex, new_handle, next_opp);
}

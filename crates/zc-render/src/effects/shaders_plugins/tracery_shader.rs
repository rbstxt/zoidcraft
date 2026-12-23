/// Tracery (`tracery`, OpenZoid Legacy).
/// Multi-feature GPU keypoint/edge/region detection + bounding boxes, corner brackets,
/// markers (`0=dot`, `1=plus`, `2=cross`, `3=polygon`), connecting lines (`0=smooth/spline`,
/// `1=pcb`, `2=step`, `3=straight` with optional dash), directional arrows, callout boxes,
/// optional Cartesian/edge grid, and Show Mask view.
///
/// Pass 0 (`pass_idx == 0u`): Key mask extraction -> `t_aux`.
/// Pass 1 (`pass_idx == 1u`): Feature overlay composited onto `t_diffuse` reading key mask from `t_aux`.
/// Uniforms:
/// - `c0 = [keyR, keyG, keyB, 1]`, `c1 = [boxR, boxG, boxB, boxOpacity]`,
///   `c2 = [markerR, markerG, markerB, markerOpacity]`, `c3 = [lineR, lineG, lineB, lineOpacity]`
/// - `p0 = [threshold01, soften, gridDivisions, opacity]`
/// - `p1 = [boxLineWidth, markerSize, markerRotationRad, markerSides]`
/// - `p2 = [lineThickness, arrowSize, arrowPosition, boxShape]`
/// - `p3 = [point1X, point1Y, point1Size, point2X]`
/// - `p4 = [point2Y, point2Size, point3X, point3Y]`
/// - `p5 = [point3Size, dashLen, dashGap, lineType]`
/// - `p6 = [markerShape, boxFill, labelDX, labelDY]`
/// - `flags`: bit 0=showMask, bit 1=gridEnable, bit 2=boxEnable, bit 3=linesEnable,
///   bit 4=arrowEnable, bit 5=labelsEnable, bit 6=markerFilled, bit 7=detectEnable,
///   bit 8=dashEnable, bit 9=point1Enable, bit 10=point2Enable, bit 11=point3Enable.
pub const SHADER_TRACERY: &str = r#"
pub(crate) fn tr_seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let e = b - a;
    let len_e = max(length(e), 1e-5);
    let t = clamp(dot(p - a, e) / max(dot(e, e), 1e-8), 0.0, 1.0);
    return vec2<f32>(length(p - (a + e * t)), t * len_e);
}

pub(crate) fn tr_marker_cov(p: vec2<f32>, center: vec2<f32>, sz: f32, shape: u32, rot: f32, sides: f32, filled: bool) -> f32 {
    let dp = rot2(p - center, -rot);
    let r = max(sz * 0.5, 1.5);
    var cov: f32 = 0.0;
    switch (shape) {
        case 1u: {
            // Plus
            let h = max(abs(dp.x) - r, abs(dp.y) - 1.5);
            let v = max(abs(dp.y) - r, abs(dp.x) - 1.5);
            cov = clamp(1.0 - min(h, v), 0.0, 1.0);
        }
        case 2u: {
            // Cross (45-deg X)
            let cr = rot2(dp, PI * 0.25);
            let h = max(abs(cr.x) - r, abs(cr.y) - 1.5);
            let v = max(abs(cr.y) - r, abs(cr.x) - 1.5);
            cov = clamp(1.0 - min(h, v), 0.0, 1.0);
        }
        case 3u: {
            // Regular polygon
            let n = max(sides, 3.0);
            let an = PI / n;
            let ang = atan2(dp.y, dp.x) + PI;
            let sector = (ang - 2.0 * an * floor(ang / (2.0 * an))) - an;
            let d = length(dp) * cos(sector) - r * cos(an);
            cov = select(clamp(1.5 - abs(d), 0.0, 1.0), clamp(0.5 - d, 0.0, 1.0), filled);
        }
        default: {
            // Dot / ring
            let d = length(dp) - r;
            cov = select(clamp(1.5 - abs(d), 0.0, 1.0), clamp(0.5 - d, 0.0, 1.0), filled);
        }
    }
    return cov;
}

pub(crate) fn tr_box_and_brackets(
    p: vec2<f32>,
    center: vec2<f32>,
    half_sz: vec2<f32>,
    line_w: f32,
    shape: u32,
    corner_style: u32,
) -> vec2<f32> {
    let dp = abs(p - center);
    let lw = max(line_w * 0.5, 0.75);
    var border_cov = 0.0;
    var inside_cov = 0.0;
    if (shape >= 2u) {
        let rr = select(half_sz, vec2<f32>(min(half_sz.x, half_sz.y)), shape == 3u);
        let q = dp / max(rr, vec2<f32>(1.0));
        let d = (length(q) - 1.0) * min(rr.x, rr.y);
        border_cov = clamp(lw + 0.5 - abs(d), 0.0, 1.0);
        inside_cov = clamp(0.5 - d, 0.0, 1.0);
    } else {
        let hs = select(half_sz, vec2<f32>(max(half_sz.x, half_sz.y)), shape == 1u);
        if (corner_style == 3u) {
            // Rounded rectangle SDF
            let cr = min(hs.x, hs.y) * 0.28;
            let q = dp - (hs - vec2<f32>(cr));
            let d_round = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - cr;
            border_cov = clamp(lw + 0.5 - abs(d_round), 0.0, 1.0);
            inside_cov = clamp(0.5 - d_round, 0.0, 1.0);
        } else {
            let d_box = max(dp.x - hs.x, dp.y - hs.y);
            let full_border = clamp(lw + 0.5 - abs(d_box), 0.0, 1.0);
            let corner_len = min(hs.x, hs.y) * 0.35;
            let near_corner = (dp.x >= hs.x - corner_len) || (dp.y >= hs.y - corner_len);
            if (corner_style == 1u) {
                // Corners-only L-brackets
                border_cov = select(0.0, full_border, near_corner);
            } else if (corner_style == 2u) {
                // Full solid uniform box
                border_cov = full_border;
            } else {
                // Emphasized corner brackets over subtle full frame
                border_cov = full_border * select(0.55, 1.0, near_corner);
            }
            inside_cov = clamp(0.5 - d_box, 0.0, 1.0);
        }
    }
    return vec2<f32>(border_cov, inside_cov);
}

pub(crate) fn tr_connection_cov(
    p: vec2<f32>,
    a: vec2<f32>,
    b: vec2<f32>,
    thick: f32,
    line_type: u32,
    tension: f32,
    continuity: f32,
    bias: f32,
    corner: f32,
    dash_on: bool,
    dash_len: f32,
    dash_gap: f32,
) -> f32 {
    let hw = max(thick * 0.5, 0.6);
    var pts = array<vec2<f32>, 29>(vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(0.0));
    var count = 0;

    if (line_type == 1u) {
        // PCB traces: straight along the major axis, one 45-degree diagonal corner, then straight.
        let diff = b - a;
        let sx = sign(diff.x);
        let sy = sign(diff.y);
        let diag = min(abs(diff.x), abs(diff.y));
        pts[0] = a;
        pts[1] = a + vec2<f32>(sx * max(0.0, abs(diff.x) - diag), sy * max(0.0, abs(diff.y) - diag));
        pts[2] = b;
        count = 3;
    } else if (line_type == 2u) {
        // Smooth bend: quadratic through a tension-offset midpoint.
        let qm = vec2<f32>(
            (a.x + b.x) * 0.5 - (b.y - a.y) * 0.25 * tension,
            (a.y + b.y) * 0.5 + (b.x - a.x) * 0.25 * tension,
        );
        for (var i: i32 = 0; i <= 24; i = i + 1) {
            let t = f32(i) / 24.0;
            let mt = 1.0 - t;
            pts[i] = a * (mt * mt) + qm * (2.0 * mt * t) + b * (t * t);
        }
        count = 25;
    } else if (line_type == 3u) {
        // Step bend: horizontal to the selected corner fraction, then vertical.
        let cx = a.x + (b.x - a.x) * clamp(corner, 0.0, 1.0);
        pts[0] = a;
        pts[1] = vec2<f32>(cx, a.y);
        pts[2] = vec2<f32>(cx, b.y);
        pts[3] = b;
        count = 4;
    } else {
        // Spline: Kochanek-Bartels through duplicated endpoints.
        let chord = b - a;
        let gain = (1.0 - tension) * (1.0 - continuity) * 0.5;
        let m1 = chord * (gain * (1.0 - bias));
        let m2 = chord * (gain * (1.0 + bias));
        pts[0] = a;
        for (var i: i32 = 1; i <= 28; i = i + 1) {
            let t = f32(i) / 28.0;
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            pts[i] = a * h00 + m1 * h10 + b * h01 + m2 * h11;
        }
        count = 29;
    }

    var best_d = 1e6;
    var best_s = 0.0;
    var acc_s = 0.0;
    for (var i: i32 = 1; i < 29; i = i + 1) {
        if (i >= count) {
            break;
        }
        let seg = tr_seg_dist(p, pts[i - 1], pts[i]);
        if (seg.x < best_d) {
            best_d = seg.x;
            best_s = acc_s + seg.y;
        }
        acc_s = acc_s + length(pts[i] - pts[i - 1]);
    }

    var cov = clamp(hw + 0.5 - best_d, 0.0, 1.0);
    if (dash_on && cov > 0.0) {
        let period = max(dash_len + dash_gap, 2.0);
        let pos = best_s - period * floor(best_s / period);
        cov = cov * step(pos, dash_len);
    }
    return cov;
}

pub(crate) fn tr_arrow_cov(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, pos_t: f32, sz: f32) -> f32 {
    let dir_v = b - a;
    let len_v = length(dir_v);
    if (len_v < 2.0) {
        return 0.0;
    }
    let dir = dir_v / len_v;
    let perp = vec2<f32>(-dir.y, dir.x);
    let tip = mix(a, b, clamp(pos_t, 0.1, 0.9));
    let w1 = tip - dir * sz + perp * (sz * 0.45);
    let w2 = tip - dir * sz - perp * (sz * 0.45);
    let d1 = tr_seg_dist(p, tip, w1).x;
    let d2 = tr_seg_dist(p, tip, w2).x;
    return clamp(1.5 - min(d1, d2), 0.0, 1.0);
}

pub(crate) fn tr_digit_row(d: i32, gy: i32) -> u32 {
    if (d == 0) { var b = array<u32, 5>(7u, 5u, 5u, 5u, 7u); return b[gy]; }
    if (d == 1) { var b = array<u32, 5>(2u, 6u, 2u, 2u, 7u); return b[gy]; }
    if (d == 2) { var b = array<u32, 5>(7u, 1u, 7u, 4u, 7u); return b[gy]; }
    if (d == 3) { var b = array<u32, 5>(7u, 1u, 7u, 1u, 7u); return b[gy]; }
    if (d == 4) { var b = array<u32, 5>(5u, 5u, 7u, 1u, 1u); return b[gy]; }
    if (d == 5) { var b = array<u32, 5>(7u, 4u, 7u, 1u, 7u); return b[gy]; }
    if (d == 6) { var b = array<u32, 5>(7u, 4u, 7u, 5u, 7u); return b[gy]; }
    if (d == 7) { var b = array<u32, 5>(7u, 1u, 2u, 2u, 2u); return b[gy]; }
    if (d == 8) { var b = array<u32, 5>(7u, 5u, 7u, 5u, 7u); return b[gy]; }
    var b = array<u32, 5>(7u, 5u, 7u, 1u, 7u);
    return b[gy];
}


pub(crate) fn tr_data(x: i32, y: i32) -> vec4<f32> {
    return textureLoad(t_aux2, vec2<i32>(x, y), 0);
}

pub(crate) fn tr_box_edge(center: vec2<f32>, dims: vec2<f32>, edge_pos: vec2<f32>) -> vec2<f32> {
    let d = edge_pos - center;
    if (length(d) < 1e-4) {
        return center;
    }
    let tx = (dims.x * 0.5) / max(abs(d.x), 1e-4);
    let ty = (dims.y * 0.5) / max(abs(d.y), 1e-4);
    return center + d * min(tx, ty);
}

pub(crate) fn tr_label_bit(point_row: i32, char_index: i32, glyph_col: i32, glyph_row: i32) -> bool {
    let texel_x = 3 + char_index * 2 + select(0, 1, glyph_row >= 4);
    let packed4 = tr_data(texel_x, point_row);
    let component = glyph_row - (glyph_row / 4) * 4;
    var packed = packed4.x;
    if (component == 1) {
        packed = packed4.y;
    } else if (component == 2) {
        packed = packed4.z;
    } else if (component == 3) {
        packed = packed4.w;
    }
    let bits = u32(round(packed));
    return ((bits >> u32(4 - glyph_col)) & 1u) != 0u;
}

pub(crate) fn tr_rect_border(p: vec2<f32>, center: vec2<f32>, dims: vec2<f32>, width: f32) -> f32 {
    let q = abs(p - center) - dims * 0.5;
    let d = max(q.x, q.y);
    return clamp(width + 0.5 - abs(d), 0.0, 1.0);
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let inv_res = vec2<f32>(1.0) / res;

    // Pass 2 / Pass 3: Real separable 9-tap Gaussian pre-detection blur when blurStrength > 0.
    if (u.pass_idx == 2u || u.pass_idx == 3u) {
        let blur_px = max(f32((u.extra >> 24u) & 255u), 1.0);
        let dir = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), u.pass_idx == 2u);
        let step_uv = dir * (blur_px * 0.25) * inv_res;
        var acc = vec4<f32>(0.0);
        var wsum = 0.0;
        for (var i: i32 = -4; i <= 4; i = i + 1) {
            let fi = f32(i);
            let w = exp(-(fi * fi) / 7.5);
            let suv = clamp(in_v.v_uv + step_uv * fi, vec2<f32>(0.0), vec2<f32>(1.0));
            acc = acc + sample_diffuse(suv) * w;
            wsum = wsum + w;
        }
        return acc / max(wsum, EPS);
    }

    let texel = sample_diffuse(in_v.v_uv);
    let rgb = unpremultiply(texel);
    let lo = u.p0.x;
    let hi = max(u.p0.x + u.p0.y, lo + 1e-4);

    // Pass 0: quality-sized key-color match strength. Zoidium first box-blurs in the
    // small detection target (up to radius 8), then encodes `1 - distance(key) / 1.5`.
    if (u.pass_idx == 0u) {
        if (u.p7.z > 0.5) {
            let detect_texel = vec2<f32>(1.0) / max(u.p7.xy, vec2<f32>(1.0));
            let blur_radius = clamp(u.p6.z, 0.0, 8.0);
            var acc_rgb = vec3<f32>(0.0);
            var tap_count = 0.0;
            for (var dy: i32 = -8; dy <= 8; dy = dy + 1) {
                for (var dx: i32 = -8; dx <= 8; dx = dx + 1) {
                    let fx = f32(dx);
                    let fy = f32(dy);
                    if (abs(fx) <= blur_radius && abs(fy) <= blur_radius) {
                        let suv = clamp(
                            in_v.v_uv + vec2<f32>(fx, fy) * detect_texel,
                            vec2<f32>(0.0),
                            vec2<f32>(1.0),
                        );
                        acc_rgb = acc_rgb + unpremultiply(sample_diffuse(suv));
                        tap_count = tap_count + 1.0;
                    }
                }
            }
            let avg = acc_rgb / max(tap_count, 1.0);
            let strength = clamp(1.0 - distance(avg, u.c0.xyz) / 1.5, 0.0, 1.0);
            return vec4<f32>(strength, strength, strength, 1.0);
        }

        let dist = length(rgb - u.c0.xyz);
        let key_m = 1.0 - smoothstep(lo, hi, dist);
        let lum = luma601(rgb);
        let l_tl = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(-inv_res.x, -inv_res.y), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_tc = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(0.0, -inv_res.y), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_tr = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(inv_res.x, -inv_res.y), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_ml = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(-inv_res.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_mr = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(inv_res.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_bl = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(-inv_res.x, inv_res.y), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_bc = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(0.0, inv_res.y), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let l_br = luma601(unpremultiply(sample_diffuse(clamp(in_v.v_uv + vec2<f32>(inv_res.x, inv_res.y), vec2<f32>(0.0), vec2<f32>(1.0)))));
        let gx = -l_tl - 2.0 * l_ml - l_bl + l_tr + 2.0 * l_mr + l_br;
        let gy = -l_tl - 2.0 * l_tc - l_tr + l_bl + 2.0 * l_bc + l_br;
        let edge_mag = clamp(sqrt(gx * gx + gy * gy) * 0.75, 0.0, 1.0);
        return vec4<f32>(key_m, lum, edge_mag, 1.0);
    }

    let aux_feat = sample_aux(in_v.v_uv);
    let key_m = aux_feat.r;
    if ((u.flags & 1u) != 0u && (u.flags & 128u) != 0u) {
        return vec4<f32>(key_m, key_m, key_m, 1.0);
    }

    // Zoidium overlay coordinates are layer pixels measured from the top-left.
    let px_pos = vec2<f32>(in_v.v_uv.x * res.x, (1.0 - in_v.v_uv.y) * res.y);

    let g0 = tr_data(0, 0);
    let line_color = tr_data(1, 0);
    let spline_ctl = tr_data(2, 0);
    let dash_ctl = tr_data(3, 0);
    let arrow_color = tr_data(4, 0);
    let arrow_ctl = tr_data(5, 0);
    let box_ctl = tr_data(6, 0);
    let box_color = tr_data(7, 0);
    let box_fill_color = tr_data(8, 0);
    let marker_ctl = tr_data(9, 0);
    let marker_color = tr_data(10, 0);
    let grid_ctl = tr_data(11, 0);
    let grid_misc = tr_data(12, 0);
    let label_ctl = tr_data(13, 0);
    let label_misc = tr_data(14, 0);
    let point_ctl = tr_data(15, 0);

    let scale = max(g0.x, 1e-4);
    let master_op = clamp(g0.y, 0.0, 1.0);
    let alpha_layer = point_ctl.y > 0.5;
    var out_c = select(texel, vec4<f32>(0.0), alpha_layer);

    // Grid: Cartesian divisions or an edge box with inward ticks.
    if (grid_ctl.x > 0.5) {
        let divisions = max(grid_ctl.z, 1.0);
        let grid_rgb = grid_misc.xyz;
        let grid_a = clamp(grid_ctl.w, 0.0, 1.0) * master_op;
        let lw = max(scale, 1.0);
        var gcov = 0.0;
        if (grid_ctl.y < 0.5) {
            let cell = res / divisions;
            let fx = fract(px_pos.x / max(cell.x, 1.0)) * cell.x;
            let fy = fract(px_pos.y / max(cell.y, 1.0)) * cell.y;
            let dx = min(fx, cell.x - fx);
            let dy = min(fy, cell.y - fy);
            gcov = max(clamp(lw * 0.5 + 0.5 - dx, 0.0, 1.0), clamp(lw * 0.5 + 0.5 - dy, 0.0, 1.0));
        } else {
            let inset = 18.0 * scale;
            let center = res * 0.5;
            let dims = res - vec2<f32>(inset * 2.0);
            gcov = tr_rect_border(px_pos, center, dims, lw);
            let tick_len = 10.0 * scale;
            let nx = max(i32(round(divisions)), 2);
            for (var gi: i32 = 1; gi < 32; gi = gi + 1) {
                if (gi >= nx) {
                    break;
                }
                let x = inset + dims.x * f32(gi) / f32(nx);
                let top_d = tr_seg_dist(px_pos, vec2<f32>(x, inset), vec2<f32>(x, inset + tick_len)).x;
                let bot_d = tr_seg_dist(px_pos, vec2<f32>(x, res.y - inset), vec2<f32>(x, res.y - inset - tick_len)).x;
                gcov = max(gcov, clamp(1.0 - min(top_d, bot_d), 0.0, 1.0));
            }
            for (var gi: i32 = 1; gi < 32; gi = gi + 1) {
                if (gi >= nx) {
                    break;
                }
                let y = inset + dims.y * f32(gi) / f32(nx);
                let left_d = tr_seg_dist(px_pos, vec2<f32>(inset, y), vec2<f32>(inset + tick_len, y)).x;
                let right_d = tr_seg_dist(px_pos, vec2<f32>(res.x - inset, y), vec2<f32>(res.x - inset - tick_len, y)).x;
                gcov = max(gcov, clamp(1.0 - min(left_d, right_d), 0.0, 1.0));
            }
        }
        if (gcov > 0.0) {
            out_c = source_over(out_c, grid_rgb, gcov * grid_a);
        }
    }

    let line_type = u32(round(g0.z));
    let line_width = max(g0.w * scale, 0.5);
    let dash_on = dash_ctl.x > 0.5;
    let arrow_on = dash_ctl.w > 0.5;
    let box_on = box_ctl.x > 0.5;
    let box_shape = u32(round(box_ctl.y));
    let box_fill = u32(round(box_ctl.w));
    let marker_shape = u32(round(marker_ctl.x));
    let marker_filled = grid_misc.w > 0.5;
    let labels_on = label_ctl.x > 0.5;
    let lines_on = point_ctl.z > 0.5;
    let handles_on = label_misc.w > 0.5;
    let point_count = min(i32(round(point_ctl.x)), 30);

    for (var pi: i32 = 0; pi < 30; pi = pi + 1) {
        if (pi >= point_count) {
            break;
        }
        let row = pi + 1;
        let geom = tr_data(0, row);
        let label_anchor4 = tr_data(1, row);
        let label_meta = tr_data(2, row);
        let center = geom.xy;
        let dims = max(geom.zw, vec2<f32>(1.0));
        let label_anchor = label_anchor4.xy;

        if (box_on) {
            let bb = tr_box_and_brackets(
                px_pos,
                center,
                dims * 0.5,
                max(box_ctl.z * scale, 0.5),
                box_shape,
                0u,
            );
            if (bb.y > 0.0 && box_fill != 0u) {
                if (box_fill == 3u) {
                    let base_rgb = unpremultiply(out_c);
                    let inv_a = clamp(bb.y * box_fill_color.a * master_op, 0.0, 1.0);
                    let inv_rgb = base_rgb + (vec3<f32>(1.0) - base_rgb * 2.0) * inv_a;
                    out_c = vec4<f32>(inv_rgb * out_c.a, out_c.a);
                } else {
                    var fill_cov = bb.y;
                    if (box_fill == 2u) {
                        let hatch_period = 10.0 * scale;
                        fill_cov = fill_cov * step(0.5, fract((px_pos.x + px_pos.y) / max(hatch_period, 1.0)));
                    }
                    out_c = source_over(out_c, box_fill_color.xyz, fill_cov * box_fill_color.a * master_op);
                }
            }
            if (bb.x > 0.0) {
                out_c = source_over(out_c, box_color.xyz, bb.x * box_color.a * master_op);
            }
        }

        let mcov = tr_marker_cov(
            px_pos,
            center,
            max(marker_ctl.y * scale, 1.0),
            marker_shape,
            marker_ctl.z,
            marker_ctl.w,
            marker_filled,
        );
        if (mcov > 0.0) {
            out_c = source_over(out_c, marker_color.xyz, mcov * marker_color.a * master_op);
        }

        // Every leader line starts exactly at the point's own box edge and ends at
        // that point's own label anchor, even when the labels themselves are hidden.
        if (lines_on) {
            let edge = tr_box_edge(center, dims, label_anchor);
            let lcov = tr_connection_cov(
                px_pos,
                edge,
                label_anchor,
                line_width,
                line_type,
                spline_ctl.x,
                spline_ctl.y,
                spline_ctl.z,
                spline_ctl.w,
                dash_on,
                max(dash_ctl.y * scale, 1.0),
                max(dash_ctl.z * scale, 1.0),
            );
            if (lcov > 0.0) {
                out_c = source_over(out_c, line_color.xyz, lcov * line_color.a * master_op);
            }
            if (arrow_on) {
                let acov = tr_arrow_cov(
                    px_pos,
                    edge,
                    label_anchor,
                    clamp(arrow_ctl.z, 0.0, 1.0),
                    max(arrow_ctl.x * scale, 3.0),
                );
                if (acov > 0.0) {
                    out_c = source_over(out_c, arrow_color.xyz, acov * arrow_color.a * master_op);
                }
            }
            if (handles_on) {
                let hs = 5.0 * scale;
                let h0 = tr_rect_border(px_pos, edge, vec2<f32>(hs), max(scale, 1.0));
                let h1 = tr_rect_border(px_pos, label_anchor, vec2<f32>(hs), max(scale, 1.0));
                let hcov = max(h0, h1);
                if (hcov > 0.0) {
                    out_c = source_over(out_c, line_color.xyz, hcov * line_color.a * master_op);
                }
            }
        }

        if (labels_on) {
            let text_len = i32(round(label_meta.x));
            let font_px = max(label_meta.y, 4.0);
            let label_dims = max(label_meta.zw, vec2<f32>(2.0));
            let stroke_w = max(1.5 * scale, 0.75);
            let label_border = tr_rect_border(px_pos, label_anchor, label_dims, stroke_w);
            if (label_border > 0.0) {
                out_c = source_over(out_c, label_misc.xyz, label_border * label_ctl.w * master_op);
            }

            let cell_w = font_px * 6.0 / 7.0;
            let glyph_scale = font_px / 7.0;
            let text_w = f32(text_len) * cell_w;
            let text_left = label_anchor.x - text_w * 0.5;
            let text_top = label_anchor.y - font_px * 0.5;
            let rel_x = px_pos.x - text_left;
            let rel_y = px_pos.y - text_top;
            if (rel_x >= 0.0 && rel_x < text_w && rel_y >= 0.0 && rel_y < font_px) {
                let ci = i32(floor(rel_x / max(cell_w, 1e-3)));
                let in_cell = rel_x - f32(ci) * cell_w;
                let glyph_col = i32(floor(in_cell / max(glyph_scale, 1e-3)));
                let glyph_row = i32(floor(rel_y / max(glyph_scale, 1e-3)));
                if (ci >= 0 && ci < 24 && glyph_col >= 0 && glyph_col < 5 && glyph_row >= 0 && glyph_row < 7) {
                    if (tr_label_bit(row, ci, glyph_col, glyph_row)) {
                        out_c = source_over(out_c, label_misc.xyz, label_ctl.w * master_op);
                    }
                }
            }
        }
    }

    return out_c;
}
"#;

/// Linear / Optical-Flow Frame Mix (`framemix` / `timeremap`).
/// Dedicated clean frame interpolator between `t_diffuse` (frame A) and `t_aux` (frame B).
/// `p0.x = frac (0..1)`, `flags bit 0 = has_aux`.
/// `u.mode`:
/// - `0`: Exact premultiplied linear interpolation `mix(a, b, frac)` (matches `timeremap.js`).
/// - `1`: Straight-color interpolation (unpremult -> mix RGB & A -> premult).
/// - `2`: Bidirectional optical-flow warp blend between frame A and frame B at `frac`.
pub const SHADER_FRAME_MIX: &str = r#"
fn fm_rgba_diff(a: vec4<f32>, b: vec4<f32>) -> f32 {
    let d = abs(a - b);
    return dot(d.rgb, vec3<f32>(0.299, 0.587, 0.114)) + d.a * 0.5;
}

fn fm_sym_cost(
    uv: vec2<f32>,
    v_px: vec2<f32>,
    t: f32,
    inv_res: vec2<f32>,
    patch_r: f32,
) -> f32 {
    let lo = 0.5 * inv_res;
    let hi = vec2<f32>(1.0) - lo;
    let v_uv = v_px * inv_res;
    let ua = uv - v_uv * t;
    let ub = uv + v_uv * (1.0 - t);
    if (ua.x < 0.0 || ua.x > 1.0 || ua.y < 0.0 || ua.y > 1.0
        || ub.x < 0.0 || ub.x > 1.0 || ub.y < 0.0 || ub.y > 1.0) {
        return 2.0;
    }
    let dx = vec2<f32>(inv_res.x * patch_r, 0.0);
    let dy = vec2<f32>(0.0, inv_res.y * patch_r);
    let d0 = fm_rgba_diff(sample_diffuse(clamp(ua, lo, hi)), sample_aux(clamp(ub, lo, hi)));
    let dl = fm_rgba_diff(sample_diffuse(clamp(ua - dx, lo, hi)), sample_aux(clamp(ub - dx, lo, hi)));
    let dr = fm_rgba_diff(sample_diffuse(clamp(ua + dx, lo, hi)), sample_aux(clamp(ub + dx, lo, hi)));
    let du = fm_rgba_diff(sample_diffuse(clamp(ua - dy, lo, hi)), sample_aux(clamp(ub - dy, lo, hi)));
    let dd = fm_rgba_diff(sample_diffuse(clamp(ua + dy, lo, hi)), sample_aux(clamp(ub + dy, lo, hi)));
    return (d0 + dl + dr + du + dd) * 0.2;
}

fn fm_search_level(
    uv: vec2<f32>,
    init_px: vec2<f32>,
    step_px: f32,
    t: f32,
    inv_res: vec2<f32>,
    reg_pen: f32,
) -> vec2<f32> {
    let patch_r = max(1.0, step_px * 0.5);
    var best_px = vec2<f32>(0.0);
    var best_score = fm_sym_cost(uv, best_px, t, inv_res, patch_r);
    if (length(init_px) > 1e-4) {
        let init_score = fm_sym_cost(uv, init_px, t, inv_res, patch_r) + reg_pen * length(init_px);
        if (init_score < best_score) {
            best_score = init_score;
            best_px = init_px;
        }
    }
    for (var j: i32 = -1; j <= 1; j = j + 1) {
        for (var i: i32 = -1; i <= 1; i = i + 1) {
            if (i == 0 && j == 0) {
                continue;
            }
            let cand_px = init_px + vec2<f32>(f32(i), f32(j)) * step_px;
            let score = fm_sym_cost(uv, cand_px, t, inv_res, patch_r) + reg_pen * length(cand_px);
            if (score < best_score) {
                best_score = score;
                best_px = cand_px;
            }
        }
    }
    return best_px;
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let a = sample_diffuse(in_v.v_uv);
    if ((u.flags & 1u) == 0u) {
        return a;
    }
    let t = clamp(u.p0.x, 0.0, 1.0);
    let b = sample_aux(in_v.v_uv);

    if (u.mode == 1u) {
        let a_str = unpremultiply(a);
        let b_str = unpremultiply(b);
        let out_a = mix(a.a, b.a, t);
        let out_rgb = mix(a_str, b_str, t);
        return premultiply(out_rgb, out_a);
    }

    if (u.mode == 2u) {
        // Multi-scale coarse-to-fine block matching (16 -> 8 -> 4 -> 2 -> 1px)
        // with bidirectional symmetric warp: mix(sample(prev, uv - t*v), sample(next, uv + (1-t)*v), t).
        let res = max(u.resolution, vec2<f32>(1.0));
        let inv_res = vec2<f32>(1.0) / res;
        let lo = 0.5 * inv_res;
        let hi = vec2<f32>(1.0) - lo;

        let zero_fine = fm_sym_cost(in_v.v_uv, vec2<f32>(0.0), t, inv_res, 1.0);
        let zero_coarse = fm_sym_cost(in_v.v_uv, vec2<f32>(0.0), t, inv_res, 4.0);
        if (max(zero_fine, zero_coarse) < 0.012) {
            let lin = a + (b - a) * t;
            let la = clamp(lin.a, 0.0, 1.0);
            return vec4<f32>(clamp(lin.rgb, vec3<f32>(0.0), vec3<f32>(la)), la);
        }

        let reg_pen = 0.002 / 32.0;
        var best_px = vec2<f32>(0.0);
        best_px = fm_search_level(in_v.v_uv, best_px, 16.0, t, inv_res, reg_pen);
        best_px = fm_search_level(in_v.v_uv, best_px, 8.0, t, inv_res, reg_pen);
        best_px = fm_search_level(in_v.v_uv, best_px, 4.0, t, inv_res, reg_pen);
        best_px = fm_search_level(in_v.v_uv, best_px, 2.0, t, inv_res, reg_pen);
        best_px = fm_search_level(in_v.v_uv, best_px, 1.0, t, inv_res, reg_pen);

        // Parabolic sub-pixel refinement around integer match.
        var vel_px = best_px;
        let best_cost = fm_sym_cost(in_v.v_uv, best_px, t, inv_res, 1.0);
        if (length(best_px) > 1e-4) {
            let cmx = fm_sym_cost(in_v.v_uv, best_px - vec2<f32>(1.0, 0.0), t, inv_res, 1.0);
            let cpx = fm_sym_cost(in_v.v_uv, best_px + vec2<f32>(1.0, 0.0), t, inv_res, 1.0);
            let cmy = fm_sym_cost(in_v.v_uv, best_px - vec2<f32>(0.0, 1.0), t, inv_res, 1.0);
            let cpy = fm_sym_cost(in_v.v_uv, best_px + vec2<f32>(0.0, 1.0), t, inv_res, 1.0);
            let dx_den = cmx - 2.0 * best_cost + cpx;
            let dy_den = cmy - 2.0 * best_cost + cpy;
            if (dx_den > 1e-4) {
                vel_px.x = vel_px.x + clamp(0.5 * (cmx - cpx) / dx_den, -0.5, 0.5);
            }
            if (dy_den > 1e-4) {
                vel_px.y = vel_px.y + clamp(0.5 * (cmy - cpy) / dy_den, -0.5, 0.5);
            }
        }

        let flow = vel_px * inv_res;
        let wa = sample_diffuse(clamp(in_v.v_uv - flow * t, lo, hi));
        let wb = sample_aux(clamp(in_v.v_uv + flow * (1.0 - t), lo, hi));
        let warped = mix(wa, wb, t);
        let linear = mix(a, b, t);
        let warp_conf = 1.0 - smoothstep(0.28, 0.55, best_cost);
        let out_c = mix(linear, warped, warp_conf);
        let out_a = clamp(out_c.a, 0.0, 1.0);
        return vec4<f32>(clamp(out_c.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }

    let out_c = a + (b - a) * t;
    let out_a = clamp(out_c.a, 0.0, 1.0);
    return vec4<f32>(clamp(out_c.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

/// Weighted Shutter-Sample Accumulator (`shutteraccum`).
/// Used by `engine.rs` Smart Motion Blur Shutter Samples mode.
/// `t_diffuse = accumulator`, `t_aux = sample`, `p0 = [weight, inv_total_weight, 0, 0]`,
/// `flags bit 0 = has_aux`, `bit 1 = init (clear accumulator)`, `bit 2 = normalize_final`.
pub const SHADER_SHUTTER_ACCUM: &str = r#"
@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let has_aux = (u.flags & 1u) != 0u;
    let is_init = (u.flags & 2u) != 0u;
    let is_final = (u.flags & 4u) != 0u;
    let wt = max(u.p0.x, 0.0);
    let inv_total = select(1.0, max(u.p0.y, 0.0), is_final);

    let smp = select(sample_diffuse(in_v.v_uv), sample_aux(in_v.v_uv), has_aux);
    var acc = select(sample_diffuse(in_v.v_uv) + smp * wt, smp * wt, is_init);
    if (is_final) {
        acc = acc * inv_total;
        let out_a = clamp(acc.a, 0.0, 1.0);
        return vec4<f32>(clamp(acc.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }
    return acc;
}
"#;

/// Smart Motion Blur (`smartmotionblur` / `smart-motion-blur-lite`, Native FX / ZSMB).
/// Hierarchical coarse-to-fine block-matching optical-flow estimator with sub-pixel parabolic
/// refinement between `t_diffuse` (current), `t_aux` (previous frame), and `t_aux2` (next frame),
/// strict stationary / photometric-improvement confidence gating, and shutter integration.
///
/// Uniforms:
/// - `u.mode`: `0 = Result`, `1 = Motion Vectors`, `2 = Confidence`.
/// - `u.extra`: sample count from `quality` (`8..=24`).
/// - `flags bit 0 = hasPrev`, `bit 1 = hasNext`.
/// - `p0 = [blurAmount, sensitivity (0..1), maxDisplacementPx, smoothness (0..1)]`.
/// - `p1 = [shutterStart (-0.5 default), shutterSpan (1.0 default), 0, 0]`.
pub const SHADER_SMART_MOTION_BLUR: &str = r#"
pub(crate) fn smb_rgba_diff(a: vec4<f32>, b: vec4<f32>) -> f32 {
    let d = abs(a - b);
    let max_rgb = max(d.r, max(d.g, d.b));
    return 0.5 * luma601(d.rgb) + 0.5 * max_rgb + d.a * 0.25;
}

pub(crate) fn smb_cand_cost(
    uv: vec2<f32>,
    off_px: vec2<f32>,
    inv_res: vec2<f32>,
    patch_r: f32,
    has_prev: bool,
    has_next: bool,
    c0: vec4<f32>,
    cl: vec4<f32>,
    cr: vec4<f32>,
    cu: vec4<f32>,
    cd: vec4<f32>,
) -> f32 {
    let off_uv = off_px * inv_res;
    let dx = vec2<f32>(inv_res.x * patch_r, 0.0);
    let dy = vec2<f32>(0.0, inv_res.y * patch_r);
    let lo = 0.5 * inv_res;
    let hi = vec2<f32>(1.0) - lo;

    var acc = 0.0;
    var denom = 0.0;

    if (has_prev) {
        let qp = uv - off_uv;
        if (qp.x < 0.0 || qp.x > 1.0 || qp.y < 0.0 || qp.y > 1.0) {
            return 2.0;
        }
        let d0 = smb_rgba_diff(c0, sample_aux(clamp(qp, lo, hi)));
        let dl = smb_rgba_diff(cl, sample_aux(clamp(qp - dx, lo, hi)));
        let dr = smb_rgba_diff(cr, sample_aux(clamp(qp + dx, lo, hi)));
        let du = smb_rgba_diff(cu, sample_aux(clamp(qp - dy, lo, hi)));
        let dd = smb_rgba_diff(cd, sample_aux(clamp(qp + dy, lo, hi)));
        acc = acc + (d0 + dl + dr + du + dd) * 0.2;
        denom = denom + 1.0;
    }

    if (has_next) {
        let qn = uv + off_uv;
        if (qn.x < 0.0 || qn.x > 1.0 || qn.y < 0.0 || qn.y > 1.0) {
            return 2.0;
        }
        let d0 = smb_rgba_diff(c0, sample_aux2(clamp(qn, lo, hi)));
        let dl = smb_rgba_diff(cl, sample_aux2(clamp(qn - dx, lo, hi)));
        let dr = smb_rgba_diff(cr, sample_aux2(clamp(qn + dx, lo, hi)));
        let du = smb_rgba_diff(cu, sample_aux2(clamp(qn - dy, lo, hi)));
        let dd = smb_rgba_diff(cd, sample_aux2(clamp(qn + dy, lo, hi)));
        acc = acc + (d0 + dl + dr + du + dd) * 0.2;
        denom = denom + 1.0;
    }

    return acc / max(denom, 1.0);
}

pub(crate) fn smb_search_level(
    uv: vec2<f32>,
    init_px: vec2<f32>,
    step_px: f32,
    inv_res: vec2<f32>,
    reg_pen: f32,
    has_prev: bool,
    has_next: bool,
) -> vec2<f32> {
    let patch_r = clamp(step_px * 0.5, 1.0, 32.0);
    let dx = vec2<f32>(inv_res.x * patch_r, 0.0);
    let dy = vec2<f32>(0.0, inv_res.y * patch_r);
    let lo = 0.5 * inv_res;
    let hi = vec2<f32>(1.0) - lo;

    let c0 = sample_diffuse(clamp(uv, lo, hi));
    let cl = sample_diffuse(clamp(uv - dx, lo, hi));
    let cr = sample_diffuse(clamp(uv + dx, lo, hi));
    let cu = sample_diffuse(clamp(uv - dy, lo, hi));
    let cd = sample_diffuse(clamp(uv + dy, lo, hi));

    // Always allow zero-motion to reclaim the candidate at every scale.
    var best_px = vec2<f32>(0.0);
    var best_score = smb_cand_cost(uv, best_px, inv_res, patch_r, has_prev, has_next, c0, cl, cr, cu, cd);

    if (length(init_px) > 1e-4) {
        let init_score = smb_cand_cost(uv, init_px, inv_res, patch_r, has_prev, has_next, c0, cl, cr, cu, cd)
            + reg_pen * length(init_px);
        if (init_score < best_score) {
            best_score = init_score;
            best_px = init_px;
        }
    }

    let base_px = init_px;
    for (var j: i32 = -1; j <= 1; j = j + 1) {
        for (var i: i32 = -1; i <= 1; i = i + 1) {
            if (i == 0 && j == 0) {
                continue;
            }
            let cand_px = base_px + vec2<f32>(f32(i), f32(j)) * step_px;
            let score = smb_cand_cost(uv, cand_px, inv_res, patch_r, has_prev, has_next, c0, cl, cr, cu, cd)
                + reg_pen * length(cand_px);
            if (score < best_score) {
                best_score = score;
                best_px = cand_px;
            }
        }
    }
    return best_px;
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let cur = sample_diffuse(in_v.v_uv);
    let has_prev = (u.flags & 1u) != 0u;
    let has_next = (u.flags & 2u) != 0u;
    let res = max(u.resolution, vec2<f32>(1.0));
    let inv_res = vec2<f32>(1.0) / res;
    let lo = 0.5 * inv_res;
    let hi = vec2<f32>(1.0) - lo;
    let sensitivity = clamp(u.p0.y, 0.0, 1.0);
    let max_d = clamp(u.p0.z, 1.0, 256.0);
    let smooth_w = clamp(u.p0.w, 0.0, 1.0);

    // Pass 0: Multi-scale optical flow estimation -> Rgba16Float (xy = vel_px, z = conf, w = 1.0)
    if (u.pass_idx == 0u) {
        if (!has_prev && !has_next) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }

        // Fine 1-pixel 5-point cross patch on current frame for stationary detection & final refinement.
        let dx1 = vec2<f32>(inv_res.x, 0.0);
        let dy1 = vec2<f32>(0.0, inv_res.y);
        let c0 = cur;
        let cl = sample_diffuse(clamp(in_v.v_uv - dx1, lo, hi));
        let cr = sample_diffuse(clamp(in_v.v_uv + dx1, lo, hi));
        let cu = sample_diffuse(clamp(in_v.v_uv - dy1, lo, hi));
        let cd = sample_diffuse(clamp(in_v.v_uv + dy1, lo, hi));

        // Exact stationary fast-path: identical or near-identical pixels never blur.
        let zero_cost = smb_cand_cost(in_v.v_uv, vec2<f32>(0.0), inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
        if (zero_cost < 0.012) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }

        // Honor full maxDisplacement up to 256px via dynamic coarse-to-fine pyramid (up to 7 octaves + 1px fine).
        let max_reach = clamp(max_d * max(sensitivity, 0.05), 1.0, min(max_d, max(res.x, res.y) * 0.75));
        let max_step = clamp(max_reach * 0.5, 4.0, 128.0);
        let reg_pen = (0.002 + 0.004 * smooth_w) / max(max_reach, 1.0);

        var best_px = vec2<f32>(0.0);
        var step_px = max_step;
        for (var oct: i32 = 0; oct < 7; oct = oct + 1) {
            if (step_px < 1.5) {
                break;
            }
            best_px = smb_search_level(in_v.v_uv, best_px, step_px, inv_res, reg_pen, has_prev, has_next);
            step_px = step_px * 0.5;
        }

        // Finest 1-pixel search reusing c0/cl/cr/cu/cd, always keeping zero-motion eligible.
        let fine_base = best_px;
        var best_cost = zero_cost;
        var best_score = zero_cost;
        best_px = vec2<f32>(0.0);

        if (length(fine_base) > 1e-4) {
            let base_cost = smb_cand_cost(in_v.v_uv, fine_base, inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
            let base_score = base_cost + reg_pen * length(fine_base);
            if (base_score < best_score) {
                best_score = base_score;
                best_cost = base_cost;
                best_px = fine_base;
            }
        }

        for (var j: i32 = -1; j <= 1; j = j + 1) {
            for (var i: i32 = -1; i <= 1; i = i + 1) {
                if (i == 0 && j == 0) {
                    continue;
                }
                let cand_px = fine_base + vec2<f32>(f32(i), f32(j));
                let c_cost = smb_cand_cost(in_v.v_uv, cand_px, inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
                let score = c_cost + reg_pen * length(cand_px);
                if (score < best_score) {
                    best_score = score;
                    best_cost = c_cost;
                    best_px = cand_px;
                }
            }
        }

        // Bounded sub-pixel parabolic refinement around integer match.
        var vel_px_raw = best_px;
        if (length(best_px) > 1e-4) {
            let cmx = smb_cand_cost(in_v.v_uv, best_px - vec2<f32>(1.0, 0.0), inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
            let cpx = smb_cand_cost(in_v.v_uv, best_px + vec2<f32>(1.0, 0.0), inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
            let cmy = smb_cand_cost(in_v.v_uv, best_px - vec2<f32>(0.0, 1.0), inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
            let cpy = smb_cand_cost(in_v.v_uv, best_px + vec2<f32>(0.0, 1.0), inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd);
            let dx_den = cmx - 2.0 * best_cost + cpx;
            let dy_den = cmy - 2.0 * best_cost + cpy;
            if (dx_den > 1e-4) {
                vel_px_raw.x = vel_px_raw.x + clamp(0.5 * (cmx - cpx) / dx_den, -0.5, 0.5);
            }
            if (dy_den > 1e-4) {
                vel_px_raw.y = vel_px_raw.y + clamp(0.5 * (cmy - cpy) / dy_den, -0.5, 0.5);
            }
        }

        let v_len = length(vel_px_raw);
        let vel_clamped = select(vel_px_raw, vel_px_raw * (max_d / max(v_len, EPS)), v_len > max_d);
        let final_cost = select(
            best_cost,
            smb_cand_cost(in_v.v_uv, vel_clamped, inv_res, 1.0, has_prev, has_next, c0, cl, cr, cu, cd),
            v_len > 1e-4,
        );

        let improvement = max(zero_cost - final_cost, 0.0);
        let rel_drop = improvement / max(zero_cost, 1e-4);
        let match_conf = smoothstep(0.18, 0.45, rel_drop) * smoothstep(0.008, 0.03, improvement);
        let cut_conf = 1.0 - smoothstep(0.22, 0.50, final_cost);
        let mag_conf = smoothstep(0.35, 1.0, v_len);
        let conf = clamp(match_conf * cut_conf * mag_conf, 0.0, 1.0);
        return vec4<f32>(vel_clamped.x, vel_clamped.y, conf, 1.0);
    }

    // Pass 1: Bilateral spatial flow smoothing (honoring `smoothness`) + directional motion-blur gather.
    if (!has_prev && !has_next) {
        if (u.mode == 1u) {
            return vec4<f32>(0.5, 0.5, 0.0, 1.0);
        }
        if (u.mode == 2u) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
        return cur;
    }

    let flow0 = sample_aux(clamp(in_v.v_uv, lo, hi));
    var vel_sm = flow0.xy;
    var conf_sm = flow0.z;

    if (smooth_w > 1e-3) {
        let cur_rgb = unpremultiply(cur);
        let rad_step = mix(1.0, 2.75, smooth_w);
        let sigma_s = mix(0.85, 2.1, smooth_w);
        let inv2s2 = 0.5 / (sigma_s * sigma_s);
        let sigma_r = mix(0.08, 0.24, smooth_w);
        let inv2r2 = 0.5 / (sigma_r * sigma_r);
        var v_acc = vec2<f32>(0.0);
        var c_acc = 0.0;
        var w_acc = 0.0;
        for (var j: i32 = -2; j <= 2; j = j + 1) {
            for (var i: i32 = -2; i <= 2; i = i + 1) {
                let suv = clamp(in_v.v_uv + vec2<f32>(f32(i), f32(j)) * rad_step * inv_res, lo, hi);
                let nc = sample_diffuse(suv);
                let nrgb = unpremultiply(nc);
                let nf = sample_aux(suv);
                let d2 = f32(i * i + j * j);
                let cd = length(nrgb - cur_rgb) + abs(nc.a - cur.a) * 0.5;
                let w_sp = exp(-d2 * inv2s2);
                let w_rg = exp(-(cd * cd) * inv2r2);
                let w_cf = 0.15 + 0.85 * nf.z;
                let w = w_sp * w_rg * w_cf;
                v_acc = v_acc + nf.xy * w;
                c_acc = c_acc + nf.z * w;
                w_acc = w_acc + w;
            }
        }
        if (w_acc > EPS) {
            vel_sm = mix(flow0.xy, v_acc / w_acc, smooth_w);
            conf_sm = mix(flow0.z, c_acc / w_acc, smooth_w * 0.7);
        }
    }

    if (u.mode == 1u) {
        let vis = clamp((vel_sm * conf_sm) / max_d * 0.5 + vec2<f32>(0.5), vec2<f32>(0.0), vec2<f32>(1.0));
        return vec4<f32>(vis.x, vis.y, 0.5, 1.0);
    }
    if (u.mode == 2u) {
        return vec4<f32>(conf_sm, conf_sm, conf_sm, 1.0);
    }

    let shutter_start = u.p1.x;
    let shutter_span = u.p1.y;
    let shutter_px = vel_sm * u.p0.x * conf_sm;
    if (length(shutter_px) * abs(shutter_span) < 0.35) {
        return cur;
    }

    let shutter = shutter_px * inv_res;
    let taps = clamp(i32(u.extra), 8, 24);
    var sum = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var i: i32 = 0; i < 24; i = i + 1) {
        if (i >= taps) {
            break;
        }
        let frac = (f32(i) + 0.5) / f32(taps);
        let t = shutter_start + frac * shutter_span;
        let uv_s = clamp(in_v.v_uv + shutter * t, lo, hi);
        let tap_c = sample_diffuse(uv_s);
        let w = 1.0 - 0.15 * abs(frac - 0.5);
        sum = sum + tap_c * w;
        wsum = wsum + w;
    }
    return sum / max(wsum, 1.0);
}
"#;

/// Echo (`echo` / `echo-legacy`, Native FX + OpenZoid Legacy deterministic temporal composite).
/// Combines `t_diffuse` (current / accumulated) with `t_aux` (explicitly sampled temporal tap).
///
/// Modes (`flags bit 1 == 0`: native-fx `echo`):
/// - `u.mode`: `0=Add, 1=Maximum, 2=Minimum, 3=Screen (unpremult), 4=CompositeInFront (over),
///   5=CompositeInBack (behind), 6=Blend`.
/// - `flags bit 2 = newest_on_top`: helper ordering flag so `engine.rs` can composite
///   newest (`base`) over older (`tap`) cleanly in `CompositeInFront` / `over` mode.
///
/// Modes (`flags bit 1 != 0`: `echo-legacy` matching `fx_echo.glsl`):
/// - `u.mode`: `0=smear` (weighted accumulation; divides by `p1.x = wsum` when `p1.y > 0.5`),
///   `1=maximum`, `2=additive`, `3=screen`.
/// - Applies `echoGate(tap.rgb, threshold)` (`p0.w`) and blends wet result with `strength` (`p0.z`).
///
/// Uniforms:
/// - `p0 = [weight, decay, strength, threshold]`
/// - `p1 = [wsum, finalize_flag, 0, 0]`
/// - `flags bit 0 = has_aux`, `bit 1 = legacy_mode`, `bit 2 = newest_on_top`.
pub const SHADER_ECHO: &str = r#"
pub(crate) fn echo_gate(c: vec3<f32>, thresh: f32) -> f32 {
    if (thresh < 1e-3) {
        return 1.0;
    }
    return smoothstep(thresh - 0.08, thresh + 0.08, luma601(c));
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let base = sample_diffuse(in_v.v_uv);
    if ((u.flags & 1u) == 0u) {
        return base;
    }
    let is_legacy = (u.flags & 2u) != 0u;
    let newest_on_top = (u.flags & 4u) != 0u;

    if (is_legacy) {
        let tap_src = sample_aux(in_v.v_uv);
        let gate = echo_gate(tap_src.rgb, clamp(u.p0.w, 0.0, 1.0));
        let tap = clamp(tap_src * (gate * max(u.p0.x, 0.0)), vec4<f32>(0.0), vec4<f32>(1.0));
        var wet = base;
        switch (u.mode) {
            case 0u: {
                // Smear
                let s = base + tap;
                let wsum = max(u.p1.x, 1e-4);
                wet = select(s, s / wsum, u.p1.y > 0.5);
            }
            case 1u: {
                // Maximum
                wet = max(base, tap);
            }
            case 2u: {
                // Additive
                wet = clamp(base + tap, vec4<f32>(0.0), vec4<f32>(1.0));
            }
            default: {
                // Screen (fx_echo.glsl)
                let rgb = vec3<f32>(1.0) - (vec3<f32>(1.0) - base.rgb) * (vec3<f32>(1.0) - clamp(tap.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
                wet = vec4<f32>(rgb, max(base.a, tap.a));
            }
        }
        let str_w = select(1.0, clamp(u.p0.z, 0.0, 1.0), u.p1.y > 0.5);
        let mixed = mix(base, wet, str_w);
        let out_a = clamp(mixed.a, 0.0, 1.0);
        return vec4<f32>(clamp(mixed.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }

    let tap_raw = clamp(sample_aux(in_v.v_uv) * max(u.p0.x, 0.0), vec4<f32>(0.0), vec4<f32>(1.0));
    let tap = vec4<f32>(min(tap_raw.rgb, vec3<f32>(tap_raw.a)), tap_raw.a);
    switch (u.mode) {
        case 0u: {
            return clamp(base + tap, vec4<f32>(0.0), vec4<f32>(1.0));
        }
        case 1u: {
            return max(base, tap);
        }
        case 2u: {
            return min(base, tap);
        }
        case 3u: {
            let alpha = clamp(base.a + tap.a - base.a * tap.a, 0.0, 1.0);
            let bs = unpremultiply(base);
            let ts = unpremultiply(tap);
            let blend = vec3<f32>(1.0) - (vec3<f32>(1.0) - bs) * (vec3<f32>(1.0) - ts);
            let rgb = base.rgb * (1.0 - tap.a) + tap.rgb * (1.0 - base.a) + blend * base.a * tap.a;
            return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(alpha)), alpha);
        }
        case 4u: {
            // Composite in Front / Over: `newest_on_top` places `base` over `tap`, default places `tap` over `base`.
            let top = select(tap, base, newest_on_top);
            let bot = select(base, tap, newest_on_top);
            return vec4<f32>(
                top.rgb + bot.rgb * (1.0 - top.a),
                top.a + bot.a * (1.0 - top.a),
            );
        }
        case 5u: {
            // Composite in Back / Behind (base over tap)
            return vec4<f32>(
                base.rgb + tap.rgb * (1.0 - base.a),
                base.a + tap.a * (1.0 - base.a),
            );
        }
        default: {
            return mix(base, tap, clamp(u.p0.y, 0.0, 1.0));
        }
    }
}
"#;

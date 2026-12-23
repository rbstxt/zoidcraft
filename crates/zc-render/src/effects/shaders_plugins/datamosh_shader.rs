/// Datamosh (`datamosh`, OpenZoid Legacy).
/// Real 2-pass multi-frame datamosh using `t_aux` I-frame anchor + macroblock SAD motion field:
/// - `pass_idx == 0u`: Coarse macroblock SAD block-matching (`t_diffuse` current vs `t_aux` anchor)
///   into `Rgba16Float` motion field (`rg = (vx, vy)` in pixels).
/// - `pass_idx == 1u`: Full-res warp pass (`t_diffuse` current, `t_aux` anchor, `t_aux2` motion field)
///   supporting `algorithm == 0` (Motion matching with all 9 `motion` modes) AND `algorithm > 0`
///   (all 80 legacy look families: Motion, Multiply, Random, Spatial, Average, Mirror, Sweep, Wave, Tapered).
///
/// Uniforms:
/// - `p0 = [amount, intensity, blockSize, seed]`
/// - `p1 = [algorithm, hold, speed, acceleration]`
/// - `p2 = [blend, threshold, interval, samples]`
/// - `p3 = [searchBlockSize, spacing, segment, effTime]`
/// - `u.mode = motion (0..8)`, `flags bit 0 = has_aux`, `bit 1 = has_motion_field`.
pub const SHADER_DATAMOSH: &str = r#"
pub(crate) fn dm_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = hash12(i);
    let b = hash12(i + vec2<f32>(1.0, 0.0));
    let c = hash12(i + vec2<f32>(0.0, 1.0));
    let d = hash12(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

pub(crate) fn dm_tex_coord(p: vec2<f32>, res: vec2<f32>) -> vec2<f32> {
    return (clamp(p, vec2<f32>(0.0), res - vec2<f32>(1.0)) + vec2<f32>(0.5)) / res;
}

pub(crate) fn dm_block_cost(blk: vec2<f32>, off: vec2<f32>, bs: f32, res: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var gy: i32 = 0; gy < 3; gy = gy + 1) {
        for (var gx: i32 = 0; gx < 3; gx = gx + 1) {
            let p = blk * bs + (vec2<f32>(f32(gx), f32(gy)) + vec2<f32>(0.5)) * (bs / 3.0);
            let ca = sample_diffuse(dm_tex_coord(p, res));
            let cb = sample_aux(dm_tex_coord(p - off, res));
            let d = abs(ca - cb);
            sum = sum + dot(d.rgb, vec3<f32>(0.299, 0.587, 0.114)) + d.a * 0.4;
        }
    }
    return sum / 9.0;
}

pub(crate) fn dm_transform_motion(total: vec2<f32>, blk: vec2<f32>, p: vec2<f32>, res: vec2<f32>) -> vec2<f32> {
    let intensity = u.p0.y;
    let v = total * intensity;
    let n = p / res - vec2<f32>(0.5);
    switch (u.mode) {
        case 1u: {
            return v * 2.0;
        }
        case 2u: {
            return vec2<f32>(0.0, v.y);
        }
        case 3u: {
            return vec2<f32>(v.x, 0.0);
        }
        case 4u: {
            return -n * res.x * 0.04 * intensity;
        }
        case 5u: {
            return vec2<f32>(v.x + n.y * res.x * 0.05 * intensity, v.y);
        }
        case 6u: {
            return v + vec2<f32>(sin(u.frame * 0.2 + blk.y * 0.35), cos(u.frame * 0.25 + blk.x * 0.35)) * 4.0 * intensity;
        }
        case 7u: {
            return v.yx;
        }
        case 8u: {
            let r = vec2<f32>(
                hash12(blk + vec2<f32>(u.p0.w * 0.37, u.p3.z * 0.11)),
                hash12(blk * 1.7 + vec2<f32>(u.p3.z * 0.23 + 3.1, u.p0.w * 0.13)),
            );
            return (r - vec2<f32>(0.5)) * 24.0 * intensity;
        }
        default: {
            return v;
        }
    }
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let has_aux = (u.flags & 1u) != 0u;
    let has_motion = (u.flags & 2u) != 0u;

    // Pass 0: Multi-scale coarse-to-fine macroblock SAD motion estimation (up to +-32px)
    // into macroblock-aligned 8x8 / 16x16 Rgba16Float motion field.
    if (u.pass_idx == 0u) {
        let grid_dims = max(vec2<f32>(u.p3.x, u.p3.y), vec2<f32>(1.0));
        let blk = floor(in_v.v_uv * grid_dims);
        let search_bs = max(u.p3.z, 4.0);
        let zero_cost = dm_block_cost(blk, vec2<f32>(0.0), search_bs, res);
        if (zero_cost < 0.02) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }

        let reg_pen = 0.003;
        var best_off = vec2<f32>(0.0);
        var best_cost = zero_cost;
        var best_score = zero_cost;

        // Coarse search at 16px step across [-32, 32]
        for (var j: i32 = -2; j <= 2; j = j + 1) {
            for (var i: i32 = -2; i <= 2; i = i + 1) {
                if (i == 0 && j == 0) {
                    continue;
                }
                let off = clamp(vec2<f32>(f32(i), f32(j)) * 16.0, vec2<f32>(-32.0), vec2<f32>(32.0));
                let cost = dm_block_cost(blk, off, search_bs, res);
                let score = cost + reg_pen * length(off);
                if (score < best_score) {
                    best_score = score;
                    best_cost = cost;
                    best_off = off;
                }
            }
        }

        // Hierarchical refinement: 8px -> 4px -> 2px -> 1px
        var step_px = 8.0;
        for (var lv: i32 = 0; lv < 4; lv = lv + 1) {
            let center = best_off;
            for (var j: i32 = -1; j <= 1; j = j + 1) {
                for (var i: i32 = -1; i <= 1; i = i + 1) {
                    if (i == 0 && j == 0) {
                        continue;
                    }
                    let off = clamp(center + vec2<f32>(f32(i), f32(j)) * step_px, vec2<f32>(-32.0), vec2<f32>(32.0));
                    let cost = dm_block_cost(blk, off, search_bs, res);
                    let score = cost + reg_pen * length(off);
                    if (score < best_score) {
                        best_score = score;
                        best_cost = cost;
                        best_off = off;
                    }
                }
            }
            step_px = step_px * 0.5;
        }

        if (u.extra == 1u) {
            best_off = best_off + sample_aux2(in_v.v_uv).rg;
        }
        let conf = clamp((zero_cost - best_cost) / max(zero_cost, 1e-4), 0.0, 1.0);
        return vec4<f32>(best_off.x, best_off.y, conf, 1.0);
    }

    let orig = sample_diffuse(in_v.v_uv);
    let orig_rgb = unpremultiply(orig);
    let amount = clamp(u.p0.x, 0.0, 1.0);
    if (amount <= 1e-3) {
        return orig;
    }
    let intensity = u.p0.y;
    let bs = max(u.p0.z, 2.0);
    let seed = u.p0.w;
    let algorithm = u.p1.x;
    let hold = clamp(u.p1.y, 0.0, 1.0);
    let speed = max(u.p1.z, 0.0);
    let accel = clamp(u.p1.w, 0.0, 1.0);
    let blend_w = clamp(u.p2.x, 0.0, 1.0);
    let threshold = clamp(u.p2.y, 0.0, 1.0);
    let eff_t = u.p3.w;

    let cadence = floor(eff_t * max(speed, 0.01) * 6.0) + seed * 17.0;
    if (has_aux && hash12(vec2<f32>(cadence, 17.0)) < hold) {
        let anch = sample_aux(in_v.v_uv);
        let held = mix(orig, anch, amount);
        let ha = clamp(held.a, 0.0, 1.0);
        return vec4<f32>(clamp(held.rgb, vec3<f32>(0.0), vec3<f32>(ha)), ha);
    }

    // Motion-matching path (algorithm == 0 with live motion field)
    if (algorithm < 0.5 && has_aux && has_motion) {
        let p = in_v.v_uv * res;
        let search_bs = max(u.p3.x, 2.0);
        let blk = floor(p / search_bs);
        let mv_dims = max(vec2<f32>(textureDimensions(t_aux2, 0)), vec2<f32>(1.0));
        let total = sample_aux2(clamp((blk + vec2<f32>(0.5)) / mv_dims, vec2<f32>(0.0), vec2<f32>(1.0))).rg;
        let v = dm_transform_motion(total, blk, p, res) * speed;
        let m1 = sample_aux(dm_tex_coord(p - v, res));
        let m2 = sample_aux(dm_tex_coord(p - v * accel * 0.5, res));
        let moshed_rgba = mix(m1, m2, clamp(accel * 0.45, 0.0, 0.8));
        let moshed = unpremultiply(moshed_rgba);
        let c_delta = abs(orig_rgb - moshed);
        let diff = max(max(c_delta.r, max(c_delta.g, c_delta.b)), abs(orig.a - moshed_rgba.a));
        let jit = (hash12(blk + vec2<f32>(seed, u.p3.z)) - 0.5) * 0.30 * intensity;
        let act = smoothstep(threshold, threshold + 0.22, diff + jit);
        let m = clamp(act * blend_w * 1.4 * amount, 0.0, 1.0);
        var out_rgba = mix(orig, moshed_rgba, m);
        let out_a = clamp(out_rgba.a, 0.0, 1.0);
        let grain = (hash12(floor(p) + vec2<f32>(u.frame, seed * 1.7)) - 0.5) * 0.02 * m * out_a;
        return vec4<f32>(clamp(out_rgba.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }

    // Analytic look families (algorithm >= 1, or single-frame fallback)
    let bid = floor(in_v.v_uv * res / bs);
    let bc = (bid * bs + vec2<f32>(bs * 0.5)) / res;
    let bh1 = hash12(bid + vec2<f32>(cadence * 0.37, cadence * 0.11));
    let bh2 = hash12(bid * 1.71 + vec2<f32>(3.1, 7.7) + vec2<f32>(cadence * 0.13, -cadence * 0.07));
    let bh3 = hash12(bid * 0.37 + vec2<f32>(9.2, 1.3) + vec2<f32>(-cadence * 0.21, cadence * 0.31));

    let c_curr = unpremultiply(sample_diffuse(clamp(bc, vec2<f32>(0.0), vec2<f32>(1.0))));
    let c_prev = unpremultiply(select(
        sample_diffuse(clamp(bc, vec2<f32>(0.0), vec2<f32>(1.0))),
        sample_aux(clamp(bc, vec2<f32>(0.0), vec2<f32>(1.0))),
        has_aux,
    ));
    let diff_l = abs(luma601(c_curr) - luma601(c_prev));
    var act = smoothstep(threshold, threshold + 0.22, diff_l + (bh1 - 0.5) * 0.30 * intensity);

    let a = max(algorithm - 1.0, 0.0);
    let n = in_v.v_uv - vec2<f32>(0.5);
    let r = max(length(n), 1e-4);
    let dir = n / r;
    let inten = intensity * (1.0 + accel * 1.5);
    var v = vec2<f32>(0.0);

    if (algorithm < 0.5) {
        // Standalone fallback honoring `u.mode`
        let base_v = vec2<f32>(bh1 - 0.5, bh2 - 0.5) * 2.0 * inten;
        v = dm_transform_motion(base_v * 16.0, bid, in_v.v_uv * res, res) / max(res, vec2<f32>(1.0)) * 20.0;
    } else if (a < 0.5) {
        v = vec2<f32>(bh1 - 0.5, (bh2 - 0.5) * 0.45) * 2.0 * inten;
    } else if (a < 1.5) {
        v = vec2<f32>(bh1 - 0.5, bh2 - 0.5) * 6.0 * inten;
    } else if (a < 2.5) {
        v = vec2<f32>(bh1 + bh2 - 1.0, bh2 + bh3 - 1.0) * 2.0 * inten;
    } else if (a < 3.5) {
        v = vec2<f32>(0.0, (bh1 - 0.5) * 4.0 * inten);
    } else if (a < 4.5) {
        v = vec2<f32>((bh1 - 0.5) * 4.0 * inten, 0.0);
    } else if (a < 7.5) {
        let zm = select(select(0.8 + 0.8 * sin(eff_t * 3.0 + r * 20.0), 1.8, a < 6.5), 1.0, a < 5.5);
        v = -dir * (0.15 + bh1 * 0.85) * inten * 2.2 * zm;
    } else if (a < 8.5) {
        v = vec2<f32>(n.y * 8.0 * inten * (bh1 - 0.5), 0.0);
    } else if (a < 9.5) {
        let nz = dm_noise(bid * 0.35 + vec2<f32>(eff_t * 0.7, -eff_t * 0.5)) - 0.5;
        let nz2 = dm_noise(bid * 0.5 + vec2<f32>(-eff_t * 0.6 + 31.0, eff_t * 0.8 + 31.0)) - 0.5;
        v = vec2<f32>(nz, nz2) * 5.0 * inten;
    } else if (a < 10.5) {
        v = vec2<f32>(bh2 - 0.5, bh1 - 0.5) * 4.0 * inten;
    } else if (a < 15.5) {
        let scl = select(select(select(3.0, 0.5, a < 14.5), 2.0, a < 13.5), 1.0, a < 12.5);
        let cb = floor(in_v.v_uv * res / max(bs * scl, 2.0));
        let rh1 = hash12(cb + vec2<f32>(cadence * 0.43, 1.7));
        let rh2 = hash12(cb * 1.3 + vec2<f32>(5.0, cadence * 0.29));
        v = vec2<f32>(rh1 - 0.5, rh2 - 0.5) * 5.2 * inten;
    } else if (a < 16.5) {
        v = vec2<f32>(sin(bid.y * 0.35 + eff_t), cos(bid.x * 0.35 - eff_t * 1.2)) * 1.6 * inten;
    } else if (a < 28.5) {
        // 17..28: 12 distinct X/Y/inverse axis-weighted multiply modes (Zoidium datamosh.js:187-230)
        let ai = i32(round(a));
        let base_v = vec2<f32>(bh1 - 0.5, bh2 - 0.5) * 4.0 * inten;
        let mx = in_v.v_uv.x;
        let my = in_v.v_uv.y;
        let ix = 1.0 - mx;
        let iy = 1.0 - my;
        switch (ai) {
            case 17: { v = vec2<f32>(base_v.x * mx * 2.0, base_v.y); }
            case 18: { v = vec2<f32>(base_v.x * ix * 2.0, base_v.y); }
            case 19: { v = vec2<f32>(base_v.x, base_v.y * my * 2.0); }
            case 20: { v = vec2<f32>(base_v.x, base_v.y * iy * 2.0); }
            case 21: { v = base_v * vec2<f32>(mx * 2.0, my * 2.0); }
            case 22: { v = base_v * vec2<f32>(ix * 2.0, iy * 2.0); }
            case 23: { v = base_v * vec2<f32>(mx * 2.0, iy * 2.0); }
            case 24: { v = base_v * vec2<f32>(ix * 2.0, my * 2.0); }
            case 25: { v = vec2<f32>(base_v.x * abs(mx - 0.5) * 4.0, base_v.y * 0.5); }
            case 26: { v = vec2<f32>(base_v.x * 0.5, base_v.y * abs(my - 0.5) * 4.0); }
            case 27: { v = base_v * (1.0 - r * 1.4) * 1.8; }
            default: { v = base_v * (r * 2.2); }
        }
    } else if (a < 41.5) {
        // 29..41: 13 distinct neighbor-averaged / blurred / additive history vector fields
        let ai = i32(round(a));
        let step_b = f32(clamp((ai - 28) % 4 + 1, 1, 4));
        let h_l = hash12(bid - vec2<f32>(step_b, 0.0) + vec2<f32>(cadence * 0.37, 0.0)) - 0.5;
        let h_r = hash12(bid + vec2<f32>(step_b, 0.0) + vec2<f32>(cadence * 0.37, 0.0)) - 0.5;
        let h_u = hash12(bid + vec2<f32>(0.0, step_b) + vec2<f32>(0.0, cadence * 0.23)) - 0.5;
        let h_d = hash12(bid - vec2<f32>(0.0, step_b) + vec2<f32>(0.0, cadence * 0.23)) - 0.5;
        let avg_x = ((bh1 - 0.5) + h_l + h_r) / 3.0;
        let avg_y = ((bh2 - 0.5) + h_u + h_d) / 3.0;
        if (ai <= 32) {
            v = vec2<f32>(avg_x, avg_y) * (2.2 + 0.45 * step_b) * inten;
        } else if (ai <= 36) {
            v = vec2<f32>((bh1 - 0.5) + h_l + h_r, (bh2 - 0.5) + h_u + h_d) * (1.4 + 0.3 * step_b) * inten;
        } else {
            let diag = vec2<f32>(h_r - h_l, h_u - h_d);
            v = (vec2<f32>(avg_x, avg_y) * 2.4 + diag * (1.2 + 0.35 * f32(ai - 36))) * inten;
        }
    } else if (a < 47.5) {
        var m_uv = in_v.v_uv;
        if (a < 42.5) {
            m_uv = vec2<f32>(1.0 - in_v.v_uv.x, in_v.v_uv.y);
        } else if (a < 43.5) {
            m_uv = vec2<f32>(in_v.v_uv.x, 1.0 - in_v.v_uv.y);
        } else if (a < 44.5) {
            m_uv = vec2<f32>(min(in_v.v_uv.x, 1.0 - in_v.v_uv.x), in_v.v_uv.y);
        } else if (a < 45.5) {
            m_uv = vec2<f32>(max(in_v.v_uv.x, 1.0 - in_v.v_uv.x), in_v.v_uv.y);
        } else if (a < 46.5) {
            m_uv = vec2<f32>(in_v.v_uv.x, min(in_v.v_uv.y, 1.0 - in_v.v_uv.y));
        } else {
            m_uv = vec2<f32>(in_v.v_uv.x, max(in_v.v_uv.y, 1.0 - in_v.v_uv.y));
        }
        m_uv = clamp(in_v.v_uv + (m_uv - in_v.v_uv) * speed, vec2<f32>(0.0), vec2<f32>(1.0));
        let mc_rgba = select(sample_diffuse(m_uv), sample_aux(m_uv), has_aux);
        let mc = unpremultiply(mc_rgba);
        let delta = abs(orig_rgb - mc);
        act = max(act, smoothstep(threshold, threshold + 0.22, max(max(delta.r, max(delta.g, delta.b)), abs(orig.a - mc_rgba.a))));
        let mm = clamp(act * amount * clamp(blend_w * 1.5, 0.0, 1.0), 0.0, 1.0);
        let out_m = mix(orig, mc_rgba, mm);
        let ma = clamp(out_m.a, 0.0, 1.0);
        return vec4<f32>(clamp(out_m.rgb, vec3<f32>(0.0), vec3<f32>(ma)), ma);
    } else if (a < 52.5) {
        let sp = fract(eff_t * (0.1 + speed * 0.25));
        var s_uv = in_v.v_uv;
        if (a < 48.5) {
            // 48: Jittered horizontal sweep
            let jit = (hash12(vec2<f32>(bid.y, cadence)) - 0.5) * 0.35;
            s_uv.x = fract(in_v.v_uv.x + (sp + jit) * inten * 2.0);
        } else if (a < 49.5) {
            s_uv.x = fract(in_v.v_uv.x + sp * inten * 2.0);
        } else if (a < 50.5) {
            s_uv.x = fract(in_v.v_uv.x - sp * inten * 2.0);
        } else if (a < 51.5) {
            s_uv.y = fract(in_v.v_uv.y + sp * inten * 2.0);
        } else {
            s_uv.y = fract(in_v.v_uv.y - sp * inten * 2.0);
        }
        let sc_rgba = select(sample_diffuse(s_uv), sample_aux(s_uv), has_aux);
        let sc = unpremultiply(sc_rgba);
        let delta = abs(orig_rgb - sc);
        act = max(act, smoothstep(threshold, threshold + 0.22, max(max(delta.r, max(delta.g, delta.b)), abs(orig.a - sc_rgba.a))));
        let sm = clamp(act * amount * clamp(blend_w * 1.5, 0.0, 1.0), 0.0, 1.0);
        let out_s = mix(orig, sc_rgba, sm);
        let sa = clamp(out_s.a, 0.0, 1.0);
        return vec4<f32>(clamp(out_s.rgb, vec3<f32>(0.0), vec3<f32>(sa)), sa);
    } else {
        // 53..80: 28 distinct Sin/Cos/Middle/Outside/Oscillate/Tapered V1/V2/V3 wave modes
        let ai = i32(round(a)) - 53;
        let variant = ai % 7;
        let family = ai / 7; // 0=Sin/Cos, 1=Middle/Outside, 2=Oscillate V1/V2, 3=Tapered V1/V2/V3
        let freq = 0.25 + 0.14 * f32(variant + 1);
        let phase = eff_t * (1.8 + speed * 1.6);
        let wx = sin(bid.y * freq + phase);
        let wy = cos(bid.x * freq - phase * 1.15);
        let env_mid = 1.0 - abs(in_v.v_uv.x * 2.0 - 1.0);
        let env_out = abs(in_v.v_uv.x * 2.0 - 1.0);
        let env_taper = sin(in_v.v_uv.x * PI) * sin(in_v.v_uv.y * PI);
        switch (family) {
            case 0: {
                let sgn = select(1.0, -1.0, (variant & 1) != 0);
                v = vec2<f32>(wx * sgn, wy * select(0.0, 1.0, variant >= 3)) * (1.8 + 0.25 * f32(variant)) * inten;
            }
            case 1: {
                let mask = select(env_mid, env_out, variant >= 3);
                v = vec2<f32>(wx, wy * 0.65) * mask * (2.6 + 0.3 * f32(variant % 3)) * inten;
            }
            case 2: {
                let osc = sin(phase * (1.5 + 0.4 * f32(variant)));
                let axis_x = select(wx, (bh1 - 0.5) * 2.0, (variant & 1) != 0);
                let axis_y = select(wy, (bh2 - 0.5) * 2.0, (variant & 2) != 0);
                v = vec2<f32>(axis_x, axis_y) * osc * 2.4 * inten;
            }
            default: {
                let pow_k = 1.0 + 0.5 * f32(variant % 3);
                let taper = pow(max(env_taper, 0.0), pow_k);
                v = vec2<f32>(wx * taper, wy * taper * select(0.5, 1.2, variant >= 3)) * 2.8 * inten;
            }
        }
    }

    v = v * speed;
    let adv_uv = in_v.v_uv - v * act * 0.05;
    if (has_aux && has_motion) {
        // Real macroblock-aligned scene motion advection for default & analytic datamosh modes!
        let p = in_v.v_uv * res;
        let search_bs = max(u.p3.x, 4.0);
        let mv_blk = floor(p / search_bs);
        let mv_dims = max(vec2<f32>(textureDimensions(t_aux2, 0)), vec2<f32>(1.0));
        let mv_sample = sample_aux2(clamp((mv_blk + vec2<f32>(0.5)) / mv_dims, vec2<f32>(0.0), vec2<f32>(1.0)));
        let real_mv = dm_transform_motion(mv_sample.rg, mv_blk, p, res) * speed * (1.0 + accel * 0.75);
        let mv_mag = length(mv_sample.rg);
        act = max(act, smoothstep(0.35, 3.0, mv_mag) * (0.65 + 0.35 * mv_sample.b));
        // Advect anchor frame along real macroblock scene motion, accented by stylized look vector.
        let p_adv = p - real_mv - v * (bs * 0.25 * act);
        let p_blk = floor(p_adv / bs) * bs + vec2<f32>(bs * 0.5);
        let q_real = dm_tex_coord(mix(p_adv, p_blk, 0.65), res);
        let q_str_real = dm_tex_coord(p_adv - real_mv * (accel * 0.5), res);
        let s1 = sample_aux(q_real);
        let s2 = sample_aux(q_str_real);
        let mosh_rgba = mix(s1, s2, clamp(accel * 0.45, 0.0, 0.8));
        let mosh = unpremultiply(mosh_rgba);
        let c_delta = abs(orig_rgb - mosh);
        act = max(act, smoothstep(threshold, threshold + 0.22, max(max(c_delta.r, max(c_delta.g, c_delta.b)), abs(orig.a - mosh_rgba.a))));
        let m = clamp(act * blend_w * 1.4 * amount, 0.0, 1.0);
        let out_rgba = mix(orig, mosh_rgba, m);
        let out_a = clamp(out_rgba.a, 0.0, 1.0);
        let grain = (hash12(floor(p) + vec2<f32>(cadence, cadence * 1.7)) - 0.5) * 0.02 * m * out_a;
        return vec4<f32>(clamp(out_rgba.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }

    let suv = clamp(adv_uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let q = clamp(floor(suv * res / bs) * bs / res + (vec2<f32>(bs * 0.5) / res), vec2<f32>(0.0), vec2<f32>(1.0));
    let s1 = select(sample_diffuse(q), sample_aux(q), has_aux);
    let q_str = clamp(q - v * act * 0.05 * accel, vec2<f32>(0.0), vec2<f32>(1.0));
    let s2 = select(sample_diffuse(q_str), sample_aux(q_str), has_aux);
    let mosh_rgba = mix(s1, s2, clamp(accel * 0.45, 0.0, 0.8));
    let mosh = unpremultiply(mosh_rgba);

    let c_delta = abs(orig_rgb - mosh);
    act = max(act, smoothstep(threshold, threshold + 0.22, max(max(c_delta.r, max(c_delta.g, c_delta.b)), abs(orig.a - mosh_rgba.a))));
    let m = clamp(act * blend_w * 1.4 * amount, 0.0, 1.0);
    let out_rgba = mix(orig, mosh_rgba, m);
    let out_a = clamp(out_rgba.a, 0.0, 1.0);
    let grain = (hash12(floor(in_v.v_uv * res) + vec2<f32>(cadence, cadence * 1.7)) - 0.5) * 0.02 * m * out_a;
    return vec4<f32>(clamp(out_rgba.rgb + vec3<f32>(grain), vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

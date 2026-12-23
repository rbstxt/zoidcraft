/// Color Difference Key (`colordiffkey`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_colordiffkey.glsl` + `colordiffkey.js`:
/// Splits key-channel excess into two partial mattes A & B with independent levels,
/// combined matte levels, sRGB/linear accuracy mode, and 6 view modes.
/// `u.mode = view (0..=5)`, `c0.xyz = keyColor`,
/// `p0 = [keyPrimary, keyOther1, keyOther2, accurate]`,
/// `p1 = [keyDiff1, keyDiff2, partialAGamma, partialBGamma]`,
/// `p2 = partialA [inBlack, inWhite, outBlack, outWhite]`,
/// `p3 = partialB [inBlack, inWhite, outBlack, outWhite]`,
/// `p4 = [matteInBlack, matteInWhite, matteGamma, matchingSoftness]`.
pub const SHADER_COLOR_DIFF_KEY: &str = r#"
fn cdk_pick(c: vec3<f32>, idx: f32) -> f32 {
    if (idx < 0.5) {
        return c.r;
    }
    if (idx < 1.5) {
        return c.g;
    }
    return c.b;
}

fn cdk_levels(v: f32, in_black: f32, in_white: f32, gamma: f32, out_black: f32, out_white: f32) -> f32 {
    let t0 = clamp((v - in_black / 255.0) / max((in_white - in_black) / 255.0, 1e-4), 0.0, 1.0);
    let t1 = pow(t0, 1.0 / max(gamma, 0.01));
    return clamp(out_black / 255.0 + t1 * (out_white - out_black) / 255.0, 0.0, 1.0);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let px = sample_diffuse(in_v.v_uv);
    if (u.mode == 1u) {
        return px;
    }
    let a0 = max(px.a, 0.0);
    var c = select(vec3<f32>(0.0), px.rgb / max(px.a, EPS), px.a > EPS);
    if (u.p0.w > 0.5) {
        c = srgb_to_linear(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    let pri = cdk_pick(c, u.p0.x);
    let o1 = cdk_pick(c, u.p0.y);
    let o2 = cdk_pick(c, u.p0.z);
    let ua = 1.0 - clamp((pri - o1) / max(u.p1.x, 1e-3), 0.0, 1.0);
    let ub = 1.0 - clamp((pri - o2) / max(u.p1.y, 1e-3), 0.0, 1.0);
    let ca = cdk_levels(ua, u.p2.x, u.p2.y, u.p1.z, u.p2.z, u.p2.w);
    let cb = cdk_levels(ub, u.p3.x, u.p3.y, u.p1.w, u.p3.z, u.p3.w);
    let um = max(ua, ub);
    var cm = cdk_levels(max(ca, cb), u.p4.x, u.p4.y, u.p4.z, 0.0, 255.0);
    if (u.p4.w > 1e-4) {
        let s = clamp(u.p4.w, 0.0, 0.5);
        cm = smoothstep(0.0, max(1.0 - s, 1e-3), cm);
    }

    if (u.mode >= 2u) {
        var g = cm;
        if (u.mode == 3u) {
            g = um;
        } else if (u.mode == 4u) {
            g = ca;
        } else if (u.mode == 5u) {
            g = cb;
        }
        let m = clamp(g * a0, 0.0, 1.0);
        return vec4<f32>(m, m, m, 1.0);
    }
    return px * cm;
}
"#;

/// Advanced Spill Suppressor (`advspill`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_advspill.glsl` + `advspill.js`.
/// `p0 = [keyPrimary, keyOther1, keyOther2, keyHue]`,
/// `p1 = [suppression, spillRange, lumaCorrection, tolerance]`,
/// `p2 = [desaturate, neutral, 0, 0]`.
pub const SHADER_ADV_SPILL: &str = r#"
fn asp_pick(c: vec3<f32>, idx: f32) -> f32 {
    if (idx < 0.5) {
        return c.r;
    }
    if (idx < 1.5) {
        return c.g;
    }
    return c.b;
}

fn asp_luma_weight(idx: f32) -> f32 {
    if (idx < 0.5) {
        return 0.2126;
    }
    if (idx < 1.5) {
        return 0.7152;
    }
    return 0.0722;
}

fn asp_hue(c: vec3<f32>) -> f32 {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let d = mx - mn;
    if (d < 1e-7) {
        return 0.0;
    }
    var h = 0.0;
    if (mx == c.r) {
        h = (c.g - c.b) / d;
        if (c.g < c.b) {
            h = h + 6.0;
        }
        h = h / 6.0;
    } else if (mx == c.g) {
        h = ((c.b - c.r) / d + 2.0) / 6.0;
    } else {
        h = ((c.r - c.g) / d + 4.0) / 6.0;
    }
    return h;
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let px = sample_diffuse(in_v.v_uv);
    if (px.a <= EPS) {
        return px;
    }
    let s = px.rgb / px.a;
    let key_primary = u.p0.x;
    let key_o1 = u.p0.y;
    let key_o2 = u.p0.z;
    let key_hue = u.p0.w;
    let suppression = u.p1.x;
    let spill_range = u.p1.y;
    let luma_corr = u.p1.z;
    let tolerance = u.p1.w;
    let desaturate = u.p2.x;
    let neutral = u.p2.y;

    var w = 1.0;
    if (tolerance < 1.0) {
        let h = asp_hue(s);
        let d0 = abs(h - key_hue);
        let d = min(d0, 1.0 - d0);
        w = clamp(1.0 - d / max(tolerance * 0.5, 1e-4), 0.0, 1.0);
    }
    let c_o1 = asp_pick(s, key_o1);
    let c_o2 = asp_pick(s, key_o2);
    let mx = max(c_o1, c_o2);
    let avg = 0.5 * (c_o1 + c_o2);
    let lim = mx + (avg - mx) * spill_range;
    let spill = max(asp_pick(s, key_primary) - lim, 0.0) * suppression * w;
    let back = spill * asp_luma_weight(key_primary) * luma_corr + spill * neutral / 3.0;
    var outc = s + vec3<f32>(back);
    if (key_primary < 0.5) {
        outc.r = outc.r - spill;
    } else if (key_primary < 1.5) {
        outc.g = outc.g - spill;
    } else {
        outc.b = outc.b - spill;
    }
    if (desaturate > 0.0 && spill > 0.0) {
        let l = 0.2126 * outc.r + 0.7152 * outc.g + 0.0722 * outc.b;
        let k = min(desaturate * min(spill * 4.0, 1.0), 1.0);
        outc = outc + (vec3<f32>(l) - outc) * k;
    }
    return premultiply(outc, px.a);
}
"#;

/// Key Cleaner (`keycleaner`).
/// Variance-adaptive 5x5 chatter alpha stabilization + up to 24px multi-ring radial
/// edge decontamination + alpha contrast.
/// `p0 = [chatter, contrast, strength, estSigma]`, `p1 = [estStep, edgeRadiusPx, 0, 0]`.
pub const SHADER_KEY_CLEANER: &str = r#"
@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
    let px = sample_diffuse(in_v.v_uv);
    let a0 = max(px.a, 0.0);
    var c = select(vec3<f32>(0.0), px.rgb / max(px.a, EPS), px.a > EPS);
    var na = a0;

    let chatter = u.p0.x;
    let contrast = u.p0.y;
    let strength = clamp(u.p0.z, 0.0, 1.0);
    let est_sigma = u.p0.w;
    let edge_rad = clamp(select(est_sigma * 2.0, u.p1.y, u.p1.y > 0.0), 0.0, 24.0);

    if (chatter > 0.5) {
        // Pass 1: estimate local 5x5 alpha mean and variance to isolate chattering edges.
        var sum_a = 0.0;
        var sum_a2 = 0.0;
        for (var j: i32 = -2; j <= 2; j = j + 1) {
            for (var i: i32 = -2; i <= 2; i = i + 1) {
                let s_uv = clamp(in_v.v_uv + vec2<f32>(f32(i), f32(j)) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
                let sa = max(sample_diffuse(s_uv).a, 0.0);
                sum_a = sum_a + sa;
                sum_a2 = sum_a2 + sa * sa;
            }
        }
        let mean_a = sum_a / 25.0;
        let var_a = max(sum_a2 / 25.0 - mean_a * mean_a, 0.0);
        let range_denom = max(2.0 * var_a + 0.015, 0.015);

        // Pass 2: variance-adaptive bilateral stabilization preserving clean solid silhouettes.
        var bsum = 0.0;
        var wsum = 0.0;
        for (var j: i32 = -2; j <= 2; j = j + 1) {
            for (var i: i32 = -2; i <= 2; i = i + 1) {
                let s_uv = clamp(in_v.v_uv + vec2<f32>(f32(i), f32(j)) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
                let sa = max(sample_diffuse(s_uv).a, 0.0);
                let d2 = f32(i * i + j * j);
                let da = sa - a0;
                let w = exp(-d2 / 4.5) * exp(-(da * da) / range_denom);
                bsum = bsum + sa * w;
                wsum = wsum + w;
            }
        }
        let stab_a = bsum / max(wsum, EPS);
        let chatter_w = smoothstep(0.002, 0.05, var_a) * (1.0 - abs(a0 * 2.0 - 1.0) * 0.45);
        let tightened = clamp((stab_a - 0.5) * (1.0 + 0.5 * chatter_w) + 0.5, 0.0, 1.0);
        na = clamp(mix(a0, tightened, clamp(0.35 + chatter_w * 0.65, 0.0, 1.0)), 0.0, 1.0);
    }

    // Up to 24px multi-ring radial distance search to decontaminate semi-transparent edges
    // toward clean opaque interior foreground pixels.
    if (edge_rad > 1e-3 && strength > 1e-3 && a0 > 1e-4 && a0 < 0.999) {
        let sigma = max(edge_rad * 0.45, 0.75);
        let inv2s2 = 0.5 / (sigma * sigma);
        var csum = vec3<f32>(0.0);
        var wsum = 0.0;
        var ring_fracs = array<f32, 3>(0.28, 0.62, 1.0);
        for (var ring: i32 = 0; ring < 3; ring = ring + 1) {
            let r_px = edge_rad * ring_fracs[ring];
            let w_spat = exp(-(r_px * r_px) * inv2s2);
            let ang_off = f32(ring) * (PI / 12.0);
            for (var k: i32 = 0; k < 8; k = k + 1) {
                let ang = f32(k) * (TAU / 8.0) + ang_off;
                let off = vec2<f32>(cos(ang), sin(ang)) * r_px * texel;
                let q = sample_diffuse(clamp(in_v.v_uv + off, vec2<f32>(0.0), vec2<f32>(1.0)));
                let qa = max(q.a, 0.0);
                if (qa > EPS) {
                    let q_str = clamp(q.rgb / qa, vec3<f32>(0.0), vec3<f32>(1.0));
                    let w_fg = w_spat * pow(qa, 1.5);
                    csum = csum + q_str * w_fg;
                    wsum = wsum + w_fg;
                }
            }
        }
        if (wsum > 1e-4) {
            let t = clamp(strength * (1.0 - a0), 0.0, 1.0);
            c = mix(c, csum / wsum, t);
        }
    }

    na = clamp((na - 0.5) * contrast + 0.5, 0.0, 1.0);
    if (a0 <= EPS) {
        na = 0.0;
    }
    return premultiply(c, na);
}
"#;

/// Linear Color Key (`linearcolorkey`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_linearcolorkey.glsl` + `linearcolorkey.js`:
/// Distance keying in RGB / Hue / Chroma space with tolerance, softness, key/keep operation,
/// and 3 view modes (`0=Final, 1=Source, 2=Matte`).
/// `c0.xyz = keyColor`, `u.mode = view`,
/// `p0 = [matchMode (0=RGB,1=Hue,2=Chroma), tolerance, softness, keep]`.
pub const SHADER_LINEAR_COLOR_KEY: &str = r#"
fn lck_hsl(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let l = (mx + mn) * 0.5;
    let d = mx - mn;
    if (d < 1e-7) {
        return vec3<f32>(0.0, 0.0, l);
    }
    let s = select(d / max(mx + mn, EPS), d / max(2.0 - mx - mn, EPS), l > 0.5);
    var h = 0.0;
    if (mx == c.r) {
        h = (c.g - c.b) / d;
        if (c.g < c.b) {
            h = h + 6.0;
        }
        h = h / 6.0;
    } else if (mx == c.g) {
        h = ((c.b - c.r) / d + 2.0) / 6.0;
    } else {
        h = ((c.r - c.g) / d + 4.0) / 6.0;
    }
    return vec3<f32>(h, s, l);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let px = sample_diffuse(in_v.v_uv);
    if (u.mode == 1u) {
        return px;
    }
    let a0 = max(px.a, 0.0);
    let c = select(vec3<f32>(0.0), px.rgb / max(px.a, EPS), px.a > EPS);
    let key_col = u.c0.xyz;
    let match_mode = u.p0.x;
    let tolerance = u.p0.y;
    let softness = u.p0.z;
    let keep = u.p0.w;

    var d = 0.0;
    if (match_mode > 0.5 && match_mode < 1.5) {
        let hc = lck_hsl(c);
        let hk = lck_hsl(key_col);
        if (hc.y < 0.02) {
            d = 1.0;
        } else {
            let dd = abs(hc.x - hk.x);
            d = min(dd, 1.0 - dd) * 2.0;
        }
    } else if (match_mode > 1.5) {
        let sc = c.r + c.g + c.b;
        let sk = key_col.r + key_col.g + key_col.b;
        let pc = select(vec2<f32>(c.r / max(sc, EPS), c.g / max(sc, EPS)), vec2<f32>(1.0 / 3.0), sc <= EPS);
        let pk = select(vec2<f32>(key_col.r / max(sk, EPS), key_col.g / max(sk, EPS)), vec2<f32>(1.0 / 3.0), sk <= EPS);
        d = length(pc - pk) / 1.41421356;
    } else {
        d = length(c - key_col) / 1.73205081;
    }

    var v = 0.0;
    if (softness > EPS) {
        v = clamp((d - tolerance) / softness, 0.0, 1.0);
    } else {
        v = select(0.0, 1.0, d > tolerance);
    }
    if (keep > 0.5) {
        v = 1.0 - v;
    }
    if (u.mode >= 2u) {
        let m = clamp(v * a0, 0.0, 1.0);
        return vec4<f32>(m, m, m, 1.0);
    }
    return px * v;
}
"#;

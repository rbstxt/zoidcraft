/// Magic Looks (`magiclooks` / `looks`, flat-slider fallback when `looksInstances` is empty).
/// Full 29-tool `looksInstances` chain execution uses `SHADER_MAGIC_LOOKS_TOOL` via
/// `EffectRegistry::apply_magic_looks_chain`.
pub const SHADER_MAGIC_LOOKS: &str = r#"
@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let ca = u.p2.z * 0.008;
    let center_vec = in_v.v_uv - vec2<f32>(0.5);
    let tex_r = sample_diffuse(clamp(in_v.v_uv + center_vec * ca, vec2<f32>(0.0), vec2<f32>(1.0)));
    let tex_g = sample_diffuse(in_v.v_uv);
    let tex_b = sample_diffuse(clamp(in_v.v_uv - center_vec * ca, vec2<f32>(0.0), vec2<f32>(1.0)));
    let alpha = max(tex_r.a, max(tex_g.a, tex_b.a));
    var rgb = select(
        vec3<f32>(0.0),
        clamp(vec3<f32>(tex_r.r, tex_g.g, tex_b.b) / max(alpha, EPS), vec3<f32>(0.0), vec3<f32>(1.0)),
        alpha > EPS,
    );

    rgb = rgb * exp2(u.p0.x);
    let temp = u.p1.x * 0.15;
    let tint = u.p1.y * 0.15;
    rgb = rgb * vec3<f32>(1.0 + temp, 1.0 - tint, 1.0 - temp);

    rgb = (rgb - vec3<f32>(0.5)) * u.p0.y + vec3<f32>(0.5);
    let lum = luma601(clamp(rgb, vec3<f32>(0.0), vec3<f32>(4.0)));
    rgb = mix(vec3<f32>(lum), rgb, u.p0.z);

    let balance = clamp(u.p1.z, 0.0, 1.0);
    let tone_w = smoothstep(0.15, 0.85, clamp(lum + (balance - 0.5) * 0.5, 0.0, 1.0));
    let split = mix(u.c0.xyz, u.c1.xyz, tone_w);
    rgb = rgb * split;

    // Genuine multi-ring radial Gaussian diffusion blur blended softly over highlights
    let diff_amt = clamp(u.p0.w, 0.0, 2.0);
    if (diff_amt > 1e-4) {
        let inv_res = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
        let scale_ref = clamp(min(u.resolution.x, u.resolution.y) / 720.0, 0.25, 2.5);
        let diff_rad = clamp((3.5 + diff_amt * 14.0) * scale_ref, 2.0, 36.0);
        let wb_mul = vec3<f32>(1.0 + temp, 1.0 - tint, 1.0 - temp);
        let exp_mul = exp2(u.p0.x);

        var diff_acc = clamp(rgb, vec3<f32>(0.0), vec3<f32>(4.0));
        var diff_wsum = 1.0;

        // Ring 1: 8 taps at 0.45 * radius
        let w1 = exp(-0.5 * (0.45 / 0.52) * (0.45 / 0.52));
        for (var k: i32 = 0; k < 8; k = k + 1) {
            let ang = f32(k) * (TAU / 8.0);
            let suv = clamp(in_v.v_uv + vec2<f32>(cos(ang), sin(ang)) * (diff_rad * 0.45) * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
            let tap = unpremultiply(sample_diffuse(suv)) * exp_mul * wb_mul;
            diff_acc = diff_acc + tap * w1;
            diff_wsum = diff_wsum + w1;
        }
        // Ring 2: 12 taps at 1.0 * radius
        let w2 = exp(-0.5 * (1.0 / 0.52) * (1.0 / 0.52));
        for (var k: i32 = 0; k < 12; k = k + 1) {
            let ang = f32(k) * (TAU / 12.0) + (PI / 12.0);
            let suv = clamp(in_v.v_uv + vec2<f32>(cos(ang), sin(ang)) * diff_rad * inv_res, vec2<f32>(0.0), vec2<f32>(1.0));
            let tap = unpremultiply(sample_diffuse(suv)) * exp_mul * wb_mul;
            diff_acc = diff_acc + tap * w2;
            diff_wsum = diff_wsum + w2;
        }

        let diff_rgb = clamp(diff_acc / max(diff_wsum, EPS), vec3<f32>(0.0), vec3<f32>(1.0));
        let hl_mask = smoothstep(0.25, 0.95, luma601(diff_rgb));
        let bloom = diff_rgb * (0.35 + 0.65 * hl_mask);
        let base_c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let scr = vec3<f32>(1.0) - (vec3<f32>(1.0) - base_c) * (vec3<f32>(1.0) - bloom);
        let sl = vec3<f32>(
            soft_light_ch(base_c.r, diff_rgb.r),
            soft_light_ch(base_c.g, diff_rgb.g),
            soft_light_ch(base_c.b, diff_rgb.b),
        );
        let glow_blend = mix(sl, scr, 0.65);
        rgb = mix(rgb, glow_blend, clamp(diff_amt * 0.65, 0.0, 0.92));
    }

    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let v_dist = length(center_vec * vec2<f32>(aspect, 1.0));
    let vig_r = max(u.p2.y, 0.05);
    let vig = 1.0 - clamp(u.p2.x, 0.0, 1.0) * smoothstep(vig_r * 0.5, vig_r + 0.5, v_dist);
    rgb = rgb * vig;

    let g_noise = (hash13(vec3<f32>(floor(in_v.v_uv * u.resolution), u.frame)) - 0.5) * u.p2.w * 0.25;
    rgb = rgb + vec3<f32>(g_noise);

    let graded = premultiply(rgb, alpha);
    return mix(tex_g, graded, clamp(u.p1.w, 0.0, 1.0));
}
"#;

/// S_Glow (`sglow` / `sglow-hq-v2-preview`).
/// Ports Zoidium `plugins/sglow-hq-v2-preview/effects/sglow-hq-v2-preview.js`:
/// - `pass_idx == 0u`: Chroma-preserving bright threshold extract (with 9-tap tent or sharp mode) -> `Rgba16Float`
/// - `pass_idx == 1u`: 9-tap tent downsample with edgeMode (Transparent/Reflect) -> `Rgba16Float`
/// - `pass_idx == 2u`: AE Match 3-box separable filter (`i = -32..=32`, independent RGB widths `uR0`, `uR1`, `uFrac`) -> `Rgba16Float`
/// - `pass_idx == 3u`: Legacy 19-tap Gaussian blur (`sigma = 3.0`, `uAxisScale`) -> `Rgba16Float`
/// - `pass_idx == 4u`: Weighted per-channel RGB additive mip accumulation -> `Rgba16Float`
/// - `pass_idx == 5u`: Final HDR composite with 8-octave 3D Simplex `recoveredAtmosphere`,
///   `show == 1` unblurred threshold, `combine4`, `lightBackground`, `glowUnderSource`,
///   `sourceOpacity`, `affectAlpha`, `opacity` mode, and sub-LSB deband dither.
pub const SHADER_SGLOW: &str = r#"
pub(crate) fn sglow_mirror_uv(p: vec2<f32>) -> vec2<f32> {
    let x = p - 2.0 * floor(p * 0.5);
    return vec2<f32>(1.0) - abs(x - vec2<f32>(1.0));
}

pub(crate) fn sglow_bright(
    c_in: vec4<f32>,
    threshold: f32,
    threshold_add: vec3<f32>,
    from_alpha: f32,
    opacity_mode: f32,
) -> vec3<f32> {
    var c = c_in;
    if (opacity_mode < 0.5) {
        c.a = 1.0;
    }
    let s = mix(c.rgb, vec3<f32>(c.a), clamp(from_alpha, 0.0, 1.0));
    let t = vec3<f32>(threshold) + threshold_add;
    let q = max(s - t, vec3<f32>(0.0));
    let sum_s = max(s.r, 0.0) + max(s.g, 0.0) + max(s.b, 0.0);
    let lowest = min(t.r, min(t.g, t.b));
    let gain = min(1.0, (q.r + q.g + q.b) / (max(1.0 - lowest, 0.0078125) * max(sum_s, 1.0e-20)));
    return s * gain;
}

pub(crate) fn sglow_take_rgb(p_in: vec2<f32>, edge_mode: f32) -> vec3<f32> {
    let oob = p_in.x < 0.0 || p_in.y < 0.0 || p_in.x > 1.0 || p_in.y > 1.0;
    if (edge_mode < 0.5 && oob) {
        return vec3<f32>(0.0);
    }
    let p = select(p_in, sglow_mirror_uv(p_in), edge_mode > 0.5);
    return sample_diffuse(clamp(p, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
}

pub(crate) fn sglow_sample_bright(
    p_in: vec2<f32>,
    edge_mode: f32,
    threshold: f32,
    threshold_add: vec3<f32>,
    from_alpha: f32,
    opacity_mode: f32,
) -> vec3<f32> {
    let oob = p_in.x < 0.0 || p_in.y < 0.0 || p_in.x > 1.0 || p_in.y > 1.0;
    if (edge_mode < 0.5 && oob) {
        return vec3<f32>(0.0);
    }
    let p = select(p_in, sglow_mirror_uv(p_in), edge_mode > 0.5);
    let c = sample_diffuse(clamp(p, vec2<f32>(0.0), vec2<f32>(1.0)));
    return sglow_bright(c, threshold, threshold_add, from_alpha, opacity_mode);
}

pub(crate) fn sglow_discrete_box(x: f32, r: vec3<f32>) -> vec3<f32> {
    let low = floor(max(r, vec3<f32>(0.0)));
    let frac_r = clamp(r - low, vec3<f32>(0.0), vec3<f32>(1.0));
    let ax = vec3<f32>(abs(x));
    let a = step(ax, low + vec3<f32>(0.0001)) / (2.0 * low + vec3<f32>(1.0));
    let b = step(ax, low + vec3<f32>(1.0001)) / (2.0 * low + vec3<f32>(3.0));
    return mix(a, b, frac_r);
}

pub(crate) fn sglow_mod289_v3(x: vec3<f32>) -> vec3<f32> {
    return x - floor(x / 289.0) * 289.0;
}

pub(crate) fn sglow_mod289_v4(x: vec4<f32>) -> vec4<f32> {
    return x - floor(x / 289.0) * 289.0;
}

pub(crate) fn sglow_permute(x: vec4<f32>) -> vec4<f32> {
    return sglow_mod289_v4((x * 34.0 + vec4<f32>(1.0)) * x);
}

pub(crate) fn sglow_simplex3(v: vec3<f32>) -> f32 {
    let c_vec = vec2<f32>(1.0 / 6.0, 1.0 / 3.0);
    var i = floor(v + vec3<f32>(dot(v, c_vec.yyy)));
    let x0 = v - i + vec3<f32>(dot(i, c_vec.xxx));
    let g = step(x0.yzx, x0.xyz);
    let l = vec3<f32>(1.0) - g;
    let i1 = min(g, l.zxy);
    let i2 = max(g, l.zxy);
    let x1 = x0 - i1 + c_vec.xxx;
    let x2 = x0 - i2 + c_vec.yyy;
    let x3 = x0 - vec3<f32>(0.5);
    i = sglow_mod289_v3(i);
    let p = sglow_permute(
        sglow_permute(
            sglow_permute(vec4<f32>(i.z) + vec4<f32>(0.0, i1.z, i2.z, 1.0))
            + vec4<f32>(i.y) + vec4<f32>(0.0, i1.y, i2.y, 1.0)
        )
        + vec4<f32>(i.x) + vec4<f32>(0.0, i1.x, i2.x, 1.0)
    );
    let j = p - 49.0 * floor(p / 49.0);
    let x_ = floor(j / 7.0);
    let y_ = floor(j - 7.0 * x_);
    let x = (x_ * 2.0 + vec4<f32>(0.5)) / 7.0 - vec4<f32>(1.0);
    let y = (y_ * 2.0 + vec4<f32>(0.5)) / 7.0 - vec4<f32>(1.0);
    let h = vec4<f32>(1.0) - abs(x) - abs(y);
    let b0 = vec4<f32>(x.xy, y.xy);
    let b1 = vec4<f32>(x.zw, y.zw);
    let s0 = floor(b0) * 2.0 + vec4<f32>(1.0);
    let s1 = floor(b1) * 2.0 + vec4<f32>(1.0);
    let sh = -step(h, vec4<f32>(0.0));
    let a0 = b0.xzyw + s0.xzyw * sh.xxyy;
    let a1 = b1.xzyw + s1.xzyw * sh.zzww;
    var p0 = vec3<f32>(a0.xy, h.x);
    var p1 = vec3<f32>(a0.zw, h.y);
    var p2 = vec3<f32>(a1.xy, h.z);
    var p3 = vec3<f32>(a1.zw, h.w);
    let norm = inverseSqrt(vec4<f32>(dot(p0, p0), dot(p1, p1), dot(p2, p2), dot(p3, p3)));
    p0 = p0 * norm.x;
    p1 = p1 * norm.y;
    p2 = p2 * norm.z;
    p3 = p3 * norm.w;
    var m = max(vec4<f32>(0.6) - vec4<f32>(dot(x0, x0), dot(x1, x1), dot(x2, x2), dot(x3, x3)), vec4<f32>(0.0));
    m = m * m;
    return 42.0 * dot(m * m, vec4<f32>(dot(p0, x0), dot(p1, x1), dot(p2, x2), dot(p3, x3)));
}

pub(crate) fn sglow_atmosphere(uv: vec2<f32>, amp: f32, freq: f32, detail: f32, seed: f32, speed: f32, t_sec: f32, model: f32) -> f32 {
    if (abs(amp) < 1e-5) {
        return 1.0;
    }
    let res = max(u.resolution, vec2<f32>(1.0));
    let xy = 2.8 * (uv - vec2<f32>(0.5)) * vec2<f32>(1.0, res.y / res.x);
    let freq_mul = select(select(1.0, 0.65, model > 0.5 && model < 1.5), 2.5, model >= 1.5);
    var q = vec3<f32>(freq * freq_mul * xy, 0.1 * speed * (t_sec + 1.0)) + seed * vec3<f32>(17.17, 41.73, 93.31);
    var value = 0.0;
    var weight = 1.0;
    var energy = 0.0;
    let det = clamp(detail, 0.0, 1.0);
    if (model > 0.5 && model < 1.5) {
        // Legacy Clouds: 4-octave billowy fBM
        for (var octave: i32 = 0; octave < 4; octave = octave + 1) {
            value = value + weight * (abs(sglow_simplex3(q)) * 2.0 - 1.0);
            energy = energy + weight * weight;
            q = q * 2.0;
            weight = weight * (det * 0.85);
        }
    } else if (model >= 1.5) {
        // Fine Dust: 6-octave high-frequency particulate noise
        for (var octave: i32 = 0; octave < 6; octave = octave + 1) {
            let n = sglow_simplex3(q);
            value = value + weight * (n * n * sign(n));
            energy = energy + weight * weight;
            q = q * 2.25;
            weight = weight * min(det * 1.15, 0.98);
        }
    } else {
        // Standard 8-octave 3D Simplex atmosphere
        for (var octave: i32 = 0; octave < 8; octave = octave + 1) {
            value = value + weight * sglow_simplex3(q);
            energy = energy + weight * weight;
            q = q * 2.0;
            weight = weight * det;
        }
    }
    let noise = value / sqrt(max(energy, 1e-6)) - 0.07 * det;
    return 1.0 - amp * noise;
}

pub(crate) fn sglow_screen1(x: f32, y: f32) -> f32 {
    return x + y - x * y;
}

pub(crate) fn sglow_combine4(g: vec4<f32>, b: vec4<f32>, mode: u32) -> vec4<f32> {
    if (mode == 0u) {
        return g * b;
    }
    if (mode == 1u) {
        return g + b;
    }
    if (mode == 2u) {
        return g + b - min(g, vec4<f32>(1.0)) * min(b, vec4<f32>(1.0));
    }
    if (mode == 3u) {
        return vec4<f32>(abs(g.rgb - b.rgb), sglow_screen1(g.a, b.a));
    }
    let b_str = unpremultiply(b);
    let ga = clamp(g.a, 0.0, 1.0);
    let g_str = select(vec3<f32>(0.0), clamp(g.rgb / max(ga, EPS), vec3<f32>(0.0), vec3<f32>(1.0)), ga > EPS);
    let ov_rgb = mix(2.0 * g_str * b_str, vec3<f32>(1.0) - 2.0 * (vec3<f32>(1.0) - g_str) * (vec3<f32>(1.0) - b_str), step(vec3<f32>(0.5), b_str));
    let out_rgb = (1.0 - b.a) * g.rgb + (1.0 - ga) * b.rgb + b.a * ga * ov_rgb;
    let out_a = clamp(ga + b.a * (1.0 - ga), 0.0, 1.0);
    return vec4<f32>(out_rgb, out_a);
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    if (u.pass_idx == 0u) {
        let thresh = u.p0.x;
        let from_a = u.p0.y;
        let op_mode = u.p0.z;
        let edge_m = u.p0.w;
        let t_add = u.c1.xyz;
        if (u.p1.z > 0.5) {
            return vec4<f32>(sglow_sample_bright(in_v.v_uv, edge_m, thresh, t_add, from_a, op_mode), 1.0);
        }
        let d = u.p1.xy;
        var c = sglow_sample_bright(in_v.v_uv, edge_m, thresh, t_add, from_a, op_mode) * 4.0;
        c = c + (
            sglow_sample_bright(in_v.v_uv + vec2<f32>(-d.x, 0.0), edge_m, thresh, t_add, from_a, op_mode)
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(d.x, 0.0), edge_m, thresh, t_add, from_a, op_mode)
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(0.0, -d.y), edge_m, thresh, t_add, from_a, op_mode)
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(0.0, d.y), edge_m, thresh, t_add, from_a, op_mode)
        ) * 2.0;
        c = c
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(-d.x, -d.y), edge_m, thresh, t_add, from_a, op_mode)
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(d.x, -d.y), edge_m, thresh, t_add, from_a, op_mode)
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(-d.x, d.y), edge_m, thresh, t_add, from_a, op_mode)
            + sglow_sample_bright(in_v.v_uv + vec2<f32>(d.x, d.y), edge_m, thresh, t_add, from_a, op_mode);
        return vec4<f32>(c / 16.0, 1.0);
    }

    if (u.pass_idx == 1u) {
        let d = u.p0.xy;
        let edge_m = u.p0.z;
        var c = sglow_take_rgb(in_v.v_uv, edge_m) * 4.0;
        c = c + (
            sglow_take_rgb(in_v.v_uv + vec2<f32>(-d.x, 0.0), edge_m)
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(d.x, 0.0), edge_m)
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(0.0, -d.y), edge_m)
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(0.0, d.y), edge_m)
        ) * 2.0;
        c = c
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(-d.x, -d.y), edge_m)
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(d.x, -d.y), edge_m)
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(-d.x, d.y), edge_m)
            + sglow_take_rgb(in_v.v_uv + vec2<f32>(d.x, d.y), edge_m);
        return vec4<f32>(c / 16.0, 1.0);
    }

    if (u.pass_idx == 2u) {
        let step_uv = u.p0.xy;
        let edge_m = u.p0.z;
        let max_r = u.p0.w;
        var color = vec3<f32>(0.0);
        for (var i: i32 = -32; i <= 32; i = i + 1) {
            let off = f32(i);
            if (abs(off) > max_r) {
                continue;
            }
            let weight = mix(sglow_discrete_box(off, u.p1.xyz), sglow_discrete_box(off, u.p2.xyz), u.p3.xyz);
            if (max(weight.r, max(weight.g, weight.b)) < 1e-6) {
                continue;
            }
            color = color + sglow_take_rgb(in_v.v_uv + step_uv * off, edge_m) * weight;
        }
        return vec4<f32>(color, 1.0);
    }

    if (u.pass_idx == 3u) {
        let step_uv = u.p0.xy;
        let axis_scale = u.p0.z;
        let edge_m = u.p0.w;
        if (axis_scale < 0.0001) {
            return vec4<f32>(sglow_take_rgb(in_v.v_uv, edge_m), 1.0);
        }
        let inv_2s2 = 0.5 / 9.0;
        var sum = 1.0;
        var c = sglow_take_rgb(in_v.v_uv, edge_m);
        for (var i: i32 = 1; i <= 9; i = i + 1) {
            let x = f32(i);
            let w = exp(-x * x * inv_2s2);
            let d = step_uv * (x * axis_scale);
            c = c + (sglow_take_rgb(in_v.v_uv + d, edge_m) + sglow_take_rgb(in_v.v_uv - d, edge_m)) * w;
            sum = sum + 2.0 * w;
        }
        return vec4<f32>(c / sum, 1.0);
    }

    if (u.pass_idx == 4u) {
        let mip = sample_diffuse(in_v.v_uv).rgb;
        return vec4<f32>(mip * u.p0.xyz, 1.0);
    }

    var source = sample_diffuse(in_v.v_uv);
    let op_mode = u.p2.z;
    if (op_mode < 0.5) {
        source.a = 1.0;
    }
    let atmo = sglow_atmosphere(in_v.v_uv, u.p1.x, u.p1.y, u.p3.x, u.p1.z, u.p3.y, u.p1.w, u.p3.w);

    if ((u.flags & 1u) != 0u) {
        let t_emit = sglow_bright(sample_diffuse(in_v.v_uv), u.p2.x, u.c1.xyz, u.p2.y, op_mode);
        return vec4<f32>(clamp(t_emit * atmo, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }

    var rgb = vec3<f32>(0.0);
    if ((u.flags & 2u) != 0u) {
        rgb = sglow_bright(sample_diffuse(in_v.v_uv), u.p2.x, u.c1.xyz, u.p2.y, op_mode);
    } else if ((u.flags & 4u) != 0u) {
        let fine = sample_aux(in_v.v_uv).rgb;
        let coarse = sample_aux2(in_v.v_uv).rgb;
        rgb = mix(fine, coarse, clamp(u.p3.z, 0.0, 1.0));
    } else {
        rgb = sample_aux(in_v.v_uv).rgb;
    }

    let bright = max(u.p0.x, 0.0);
    rgb = rgb * bright * u.c0.xyz * atmo;
    let light = clamp(u.p2.w, 0.0, 1.0);
    rgb = rgb * mix(vec3<f32>(1.0), 2.0 * source.rgb, light);
    rgb = max(rgb, vec3<f32>(0.0));
    // Softly cut off negligible far-field glow haze so transparent corners stay strictly alpha = 0.
    let raw_peak = max(rgb.r, max(rgb.g, rgb.b));
    let tail_gate = smoothstep(0.005, 0.018, raw_peak);
    rgb = rgb * tail_gate;
    let coverage_raw = clamp(max(rgb.r, max(rgb.g, rgb.b)), 0.0, 1.0);
    let keep_glow = coverage_raw >= 0.004;
    let coverage = select(0.0, coverage_raw, keep_glow);
    rgb = select(vec3<f32>(0.0), rgb, keep_glow);
    let affect = clamp(u.p0.w, 0.0, 1.0);
    let source_opacity = clamp(u.p0.y, 0.0, 1.0);
    let preserve = 1.0 - affect;
    let glow = vec4<f32>(rgb, clamp(coverage * max(u.p0.w, 1.0), 0.0, 1.0));
    let s = source * mix(source_opacity, 1.0, preserve);
    let normal = mix(sglow_combine4(glow, s, u.mode), s + glow, light);
    let back = mix(sglow_combine4(glow, vec4<f32>(0.0), u.mode), glow, light);
    let under = s + back * (1.0 - s.a);
    var result = mix(normal, under, sglow_screen1(clamp(u.p0.z, 0.0, 1.0), light));

    let alpha = mix(s.a, result.a, affect);
    let scale_a = select(0.0, alpha / max(result.a, 1e-6), result.a > 1e-6);
    result = vec4<f32>(result.rgb * scale_a, alpha) * mix(1.0, source_opacity, preserve);

    if (op_mode < 0.5) {
        result.a = 1.0;
    }
    if (op_mode > 1.5) {
        result = vec4<f32>(result.rgb * result.a, result.a);
    }
    if ((u.flags & 8u) != 0u && max(result.r, max(result.g, result.b)) > 0.0) {
        let d_noise = fract(52.9829189 * fract(dot(in_v.clip_pos.xy, vec2<f32>(0.06711056, 0.00583715)))) - 0.5;
        result = vec4<f32>(max(vec3<f32>(0.0), result.rgb + vec3<f32>(d_noise * clamp(result.a, 0.0, 1.0) / 255.0)), result.a);
    }
    let out_a = clamp(result.a, 0.0, 1.0);
    return vec4<f32>(clamp(result.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

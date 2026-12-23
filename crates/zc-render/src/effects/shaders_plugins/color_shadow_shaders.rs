/// Color Curves (`colorcurves`, Native FX).
/// Evaluates baked 1D RGBA LUT in `t_aux` (composite + per-channel R/G/B + optional Alpha).
/// `p0.x = lutSize`, `p0.y = mixAmount`, `flags bit 0 = affectAlpha`, `bit 1 = hasLut`.
pub const SHADER_COLOR_CURVES: &str = r#"
@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let texel = sample_diffuse(in_v.v_uv);
    if ((u.flags & 2u) == 0u) {
        return texel;
    }
    let rgb = unpremultiply(texel);
    let n = max(u.p0.x, 2.0);
    let ur = (0.5 + clamp(rgb.r, 0.0, 1.0) * (n - 1.0)) / n;
    let ug = (0.5 + clamp(rgb.g, 0.0, 1.0) * (n - 1.0)) / n;
    let ub = (0.5 + clamp(rgb.b, 0.0, 1.0) * (n - 1.0)) / n;
    let ua = (0.5 + clamp(texel.a, 0.0, 1.0) * (n - 1.0)) / n;

    let cr = textureSampleLevel(t_aux, s_linear, vec2<f32>(ur, 0.5), 0.0).r;
    let cg = textureSampleLevel(t_aux, s_linear, vec2<f32>(ug, 0.5), 0.0).g;
    let cb = textureSampleLevel(t_aux, s_linear, vec2<f32>(ub, 0.5), 0.0).b;
    let ca = textureSampleLevel(t_aux, s_linear, vec2<f32>(ua, 0.5), 0.0).a;

    let mix_amt = clamp(u.p0.y, 0.0, 1.0);
    let out_rgb = mix(rgb, vec3<f32>(cr, cg, cb), mix_amt);
    let out_a = select(texel.a, mix(texel.a, ca, mix_amt), (u.flags & 1u) != 0u);
    return premultiply(out_rgb, out_a);
}
"#;

/// Radial Blur Spin (`radialblurspin`, Native FX).
/// Matches `plugins/native-fx/shaders/fx_radialblurspin.glsl`:
/// 24 symmetric `±rot` samples, `centerOffset = 0.5 + center * 0.45`, `angleStep = density * 0.2 / 24`,
/// exponential `decay`, exact `CONSTANT_BRIGHTNESS` vs `overbright` (`0.25` base + vignette + `smoothstep`).
/// `p0 = [center.x, center.y, density, dither]`, `p1 = [decay, weight, 0, 0]`, `flags bit 0 = overbright`.
pub const SHADER_RADIAL_BLUR_SPIN: &str = r#"
pub(crate) fn rbs_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(41.0, 289.0))) * 45758.5453);
}

@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    const SAMPLES: i32 = 24;
    let center_offset = u.p0.xy;
    let density = u.p0.z;
    let dither = u.p0.w;
    let decay = u.p1.x;
    let weight = u.p1.y;
    let overbright = (u.flags & 1u) != 0u;

    var tuv = in_v.v_uv - center_offset;
    let angle_step = density * 0.2 / f32(SAMPLES);

    let noise = rbs_hash(floor(in_v.v_uv * u.resolution));
    let angle_off = angle_step * (noise * 2.0 - 1.0) * dither;
    tuv = rot2(tuv, angle_off);

    var color = select(
        vec4<f32>(0.0),
        sample_diffuse(clamp(tuv + center_offset, vec2<f32>(0.0), vec2<f32>(1.0))) * 0.25,
        overbright,
    );
    var wt = select(weight, 1.0, !overbright && abs(weight) < EPS);
    var sum = 0.0;
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let c = cos(angle_step);
    let s = sin(angle_step);

    var tuv_pos = tuv;
    var tuv_neg = tuv;

    color = color + sample_diffuse(clamp(tuv + center_offset, vec2<f32>(0.0), vec2<f32>(1.0))) * wt;
    sum = sum + wt;
    wt = wt * decay;

    for (var i: i32 = 0; i < SAMPLES / 2; i = i + 1) {
        let p_asp = vec2<f32>(tuv_pos.x * aspect, tuv_pos.y);
        let p_rot = vec2<f32>(p_asp.x * c - p_asp.y * s, p_asp.x * s + p_asp.y * c);
        tuv_pos = vec2<f32>(p_rot.x / aspect, p_rot.y);
        color = color + sample_diffuse(clamp(tuv_pos + center_offset, vec2<f32>(0.0), vec2<f32>(1.0))) * wt;
        sum = sum + wt;

        let n_asp = vec2<f32>(tuv_neg.x * aspect, tuv_neg.y);
        let n_rot = vec2<f32>(n_asp.x * c + n_asp.y * s, -n_asp.x * s + n_asp.y * c);
        tuv_neg = vec2<f32>(n_rot.x / aspect, n_rot.y);
        color = color + sample_diffuse(clamp(tuv_neg + center_offset, vec2<f32>(0.0), vec2<f32>(1.0))) * wt;
        sum = sum + wt;
        wt = wt * decay;
    }

    if (!overbright) {
        return color / max(sum, EPS);
    }
    let vignetted = color * (1.0 - dot(tuv, tuv) * 0.75);
    return smoothstep(vec4<f32>(0.0), vec4<f32>(1.0), vignetted);
}
"#;

/// Drop Shadow (`dropshadow`, Native FX).
/// Matches `plugins/native-fx/effects/dropshadow.js`:
/// - `pass_idx == 0u`: Extract offset alpha & colorize (`c0.xyz = color`, `p0 = [off_x_px, off_y_px, opacity, 0]`).
/// - `pass_idx == 1u`: CM3 21-tap box blur (`i = -10..=10`, `delta = blur / 10`), run 3x H+V.
/// - `pass_idx == 2u`: Composite blurred shadow (`t_aux`) behind source (`t_diffuse`), or shadow-only (`flags bit 0`).
pub const SHADER_DROP_SHADOW: &str = r#"
@fragment
pub(crate) fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    if (u.pass_idx == 0u) {
        let off_uv = u.p0.xy / max(u.resolution, vec2<f32>(1.0));
        let src = sample_diffuse_clamped_zero(in_v.v_uv - off_uv);
        let a = clamp(src.a * u.p0.z, 0.0, 1.0);
        return vec4<f32>(u.c0.xyz * a, a);
    }
    if (u.pass_idx == 1u) {
        let step_uv = u.p0.xy * u.p0.z;
        var acc = vec4<f32>(0.0);
        var total = 0.0;
        for (var i: i32 = -10; i <= 10; i = i + 1) {
            let pix = in_v.v_uv + step_uv * f32(i);
            let use_tap = step(0.0, pix.x) * (1.0 - step(1.0, pix.x))
                        * step(0.0, pix.y) * (1.0 - step(1.0, pix.y));
            let safe_uv = clamp(pix, vec2<f32>(0.0), vec2<f32>(1.0));
            acc = acc + sample_diffuse(safe_uv) * use_tap;
            total = total + use_tap;
        }
        return acc / max(total, 1.0);
    }
    let src = sample_diffuse(in_v.v_uv);
    let shadow = sample_aux(in_v.v_uv);
    if ((u.flags & 1u) != 0u) {
        return shadow;
    }
    return vec4<f32>(
        src.rgb + shadow.rgb * (1.0 - src.a),
        src.a + shadow.a * (1.0 - src.a),
    );
}
"#;

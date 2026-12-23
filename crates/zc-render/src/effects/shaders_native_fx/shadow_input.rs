/// Radial Shadow (`radialshadow`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_radialshadow.glsl` + `radialshadow.js`:
/// Projects alpha radially away from `lightSource`, with `projectionDistance`,
/// 5x5 binomial softness blur, Regular/Glass Edge render modes, `colorInfluence`, and `shadowOnly`.
/// `c0.xyz = shadowColor`,
/// `p0 = [lightSource.x, lightSource.y, projectionDistance, softPx]`,
/// `p1 = [shadowAlpha, colorInfluence, 0, 0]`,
/// `u.mode = renderMode (0=Regular, 1=Glass Edge)`, `flags bit 0 = shadowOnly`.
pub const SHADER_RADIAL_SHADOW: &str = r#"
fn rs_sample_top(luv: vec2<f32>) -> vec4<f32> {
    let in_b = luv.x >= 0.0 && luv.x <= 1.0 && luv.y >= 0.0 && luv.y <= 1.0;
    let c = textureSampleLevel(t_diffuse, s_linear, clamp(luv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    return select(vec4<f32>(0.0), c, in_b);
}

fn rs_shadow_at(luv: vec2<f32>) -> vec4<f32> {
    let k = 1.0 + max(u.p0.z, 0.0) / 100.0;
    let light_src = u.p0.xy;
    let suv = light_src + (luv - light_src) / k;
    let s = rs_sample_top(suv);
    let sa = s.a;
    let sc = select(vec3<f32>(0.0), s.rgb / max(sa, EPS), sa > EPS);
    var a = sa;
    if (u.mode >= 1u) {
        a = clamp(sa * (1.0 - sa) * 4.0, 0.0, 1.0);
    }
    a = clamp(a * u.p1.x, 0.0, 1.0);
    let c = u.c0.xyz + (sc - u.c0.xyz) * clamp(u.p1.y, 0.0, 1.0);
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let luv = in_v.v_tex_uv;
    let soft_px = u.p0.w;
    var shadow = vec4<f32>(0.0);
    if (soft_px <= 0.0) {
        shadow = rs_shadow_at(luv);
    } else {
        // 25-tap jittered golden-angle Poisson/Vogel disk blur for ghost-free soft shadows.
        let res = max(u.resolution, vec2<f32>(1.0));
        let inv_res = vec2<f32>(1.0) / res;
        let jitter = hash12(floor(luv * res) + vec2<f32>(u.frame * 0.37, 13.7)) * TAU;
        let max_r = soft_px * 0.45;
        var sum = vec4<f32>(0.0);
        var wsum = 0.0;
        for (var i: i32 = 0; i < 25; i = i + 1) {
            let fi = f32(i);
            let r_norm = sqrt((fi + 0.5) / 25.0);
            let ang = fi * 2.39996323 + jitter;
            let off_uv = vec2<f32>(cos(ang), sin(ang)) * (r_norm * max_r) * inv_res;
            let w = exp(-2.2 * r_norm * r_norm);
            sum = sum + rs_shadow_at(luv + off_uv) * w;
            wsum = wsum + w;
        }
        shadow = sum / max(wsum, EPS);
    }

    if ((u.flags & 1u) != 0u) {
        return shadow;
    }
    let original = rs_sample_top(luv);
    let out_c = original + shadow * (1.0 - original.a);
    let out_a = clamp(out_c.a, 0.0, 1.0);
    return vec4<f32>(clamp(out_c.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

/// Layer Input Displacement (`layerinputdisplacement`).
/// Matches Zoidium `plugins/layer-input/layer-input-displacement.glsl` +
/// `layer-input-displacement-effect.js`:
/// Displaces `t_diffuse` using `t_aux` (another layer/track/image texture) transformed
/// via `u.m0`/`u.m1`, with `displacementOffset`, `uDisplacement`, `vDisplacement`, `amount`, and `wrap`.
/// `u.mode = wrap (0=clamp, 1=tile, 2=reflect)`, `flags bit 0 = has_aux`.
/// `p0 = [dispOff.x, dispOff.y, amount, 0]`, `p2.xyz = uDisplacement`, `p3.xyz = vDisplacement`.
pub const SHADER_LAYER_INPUT_DISPLACEMENT: &str = r#"
@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    if ((u.flags & 1u) == 0u) {
        return sample_diffuse(in_v.v_uv);
    }
    let map_uv = fract(apply_uv_transform(in_v.v_uv));
    let m = sample_aux_repeat(map_uv);
    let m_rgb = select(
        m.rgb,
        clamp(m.rgb / max(m.a, EPS), vec3<f32>(0.0), vec3<f32>(1.0)),
        m.a > EPS && m.a < 0.999,
    );
    let disp = u.p0.z * vec2<f32>(
        dot(m_rgb, u.p2.xyz),
        dot(m_rgb, u.p3.xyz),
    );
    let warped = wrap_uv(in_v.v_uv - disp - u.p0.xy, u.mode);
    return sample_diffuse(warped);
}
"#;

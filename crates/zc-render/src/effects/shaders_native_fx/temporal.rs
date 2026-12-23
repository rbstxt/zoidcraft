/// Time Displacement (`timedisplacement`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_timedisplacement.glsl`:
/// - `u.mode == 0u`: Multi-slice gather pass (`t_diffuse = tAcc`, `t_aux = tSlice`,
///   `t_aux2 = tMap` when `flags bit 1 != 0`, else `t_diffuse`).
///   `p0 = [slice_idx, num_slices, map_scale_x, map_scale_y]`,
///   `p1 = [map_offset_x, map_offset_y, max_displacement, stretch_map]`.
/// - `u.mode == 1u`: Standalone fallback / 2-frame blend when invoked directly
///   without a multi-slice loop (`t_aux` = optional displacement map or second frame).
pub const SHADER_TIME_DISPLACEMENT: &str = r#"
fn td_luma709(c: vec3<f32>) -> f32 {
    return 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let has_slice = (u.flags & 1u) != 0u;
    let has_map = (u.flags & 2u) != 0u;
    let num_slices = max(i32(round(u.p0.y)), 2);
    let map_scale = vec2<f32>(
        select(u.p0.z, 1.0, abs(u.p0.z) < 1e-5),
        select(u.p0.w, 1.0, abs(u.p0.w) < 1e-5),
    );
    let map_uv = clamp(in_v.v_uv * map_scale + u.p1.xy, vec2<f32>(0.0), vec2<f32>(1.0));
    let map_px = select(sample_diffuse(map_uv), sample_aux2(map_uv), has_map);
    let luma = select(0.5, td_luma709(clamp(map_px.rgb / max(map_px.a, EPS), vec3<f32>(0.0), vec3<f32>(1.0))), map_px.a > EPS);

    if (u.mode == 0u && has_slice) {
        let target_slice = i32(round(u.p0.x));
        let picked = clamp(i32(floor(luma * f32(num_slices - 1) + 0.5)), 0, num_slices - 1);
        if (picked == target_slice) {
            return sample_aux(in_v.v_uv);
        }
        return sample_diffuse(in_v.v_uv);
    }

    let base = sample_diffuse(in_v.v_uv);
    if (!has_slice) {
        return base;
    }
    let slice_tex = sample_aux(in_v.v_uv);
    let quant = floor(luma * f32(num_slices - 1) + 0.5) / f32(num_slices - 1);
    return mix(base, slice_tex, clamp(quant, 0.0, 1.0));
}
"#;

/// CC Wide Time (`ccwidetime`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_ccwidetime.glsl`:
/// Weighted-accumulation pass folding one temporal tap (`t_aux`) into running
/// accumulator (`t_diffuse`).
/// `p0 = [weight, forwardSteps, backwardSteps, 0]`,
/// `flags bit 0 = has_aux`, `bit 1 = uInit`, `bit 2 = uAccumulate (nativeMotionBlur)`.
pub const SHADER_CC_WIDE_TIME: &str = r#"
@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let has_aux = (u.flags & 1u) != 0u;
    let is_init = (u.flags & 2u) != 0u;
    let is_accum = (u.flags & 4u) != 0u;
    let wt = max(u.p0.x, 0.0);

    if (!has_aux) {
        let cur = sample_diffuse(in_v.v_uv);
        if (is_init && !is_accum) {
            return cur * wt;
        }
        return cur;
    }

    let tap = sample_aux(in_v.v_uv);
    if (is_init) {
        if (is_accum) {
            return tap;
        }
        return tap * wt;
    }

    let acc = sample_diffuse(in_v.v_uv);
    if (is_accum) {
        let out_a = min(1.0, acc.a + tap.a);
        return vec4<f32>(clamp(acc.rgb + tap.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }
    let blended = acc + tap * wt;
    let out_a = clamp(blended.a, 0.0, 1.0);
    return vec4<f32>(clamp(blended.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

/// Time Difference (`timedifference`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_timedifference.glsl`:
/// Computes difference between current frame (`t_diffuse`) and offset frame (`t_aux`)
/// with contrast gain `1 + contrast / 25`, optional absolute difference, and all 9 alpha modes.
/// `p0 = [gain, offset, contrast, 0]`, `u.mode = alphaChannel (0..=8)`,
/// `flags bit 0 = has_aux`, `bit 1 = absoluteDifference`.
pub const SHADER_TIME_DIFFERENCE: &str = r#"
@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let has_aux = (u.flags & 1u) != 0u;
    let abs_diff = (u.flags & 2u) != 0u;
    let gain = max(u.p0.x, 0.0);

    let cur_raw = sample_diffuse(in_v.v_uv);
    let oth_raw = select(cur_raw, sample_aux(in_v.v_uv), has_aux);
    let cur_a = max(cur_raw.a, 0.0);
    let oth_a = max(oth_raw.a, 0.0);
    let cur_rgb = select(vec3<f32>(0.0), cur_raw.rgb / max(cur_a, EPS), cur_a > EPS);
    let oth_rgb = select(vec3<f32>(0.0), oth_raw.rgb / max(oth_a, EPS), oth_a > EPS);

    let diff = cur_rgb - oth_rgb;
    var rgb = select(
        clamp(vec3<f32>(0.5) + diff * (0.5 * gain), vec3<f32>(0.0), vec3<f32>(1.0)),
        clamp(abs(diff) * gain, vec3<f32>(0.0), vec3<f32>(1.0)),
        abs_diff,
    );

    let brightest = max(max(rgb.r, rgb.g), rgb.b);
    let darkest = min(min(rgb.r, rgb.g), rgb.b);
    let lightness = (brightest + darkest) * 0.5;

    var alpha = cur_a;
    switch (u.mode) {
        case 1u: {
            alpha = oth_a;
        }
        case 2u: {
            alpha = (cur_a + oth_a) * 0.5;
        }
        case 3u: {
            alpha = max(cur_a, oth_a);
        }
        case 4u: {
            alpha = 1.0;
        }
        case 5u: {
            alpha = lightness;
        }
        case 6u: {
            alpha = brightest;
        }
        case 7u: {
            alpha = abs(cur_a - oth_a) * gain;
        }
        case 8u: {
            alpha = clamp(abs(cur_a - oth_a) * gain, 0.0, 1.0);
            rgb = vec3<f32>(1.0);
        }
        default: {
            alpha = cur_a;
        }
    }
    alpha = clamp(alpha, 0.0, 1.0);
    return vec4<f32>(rgb * alpha, alpha);
}
"#;

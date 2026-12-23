/// Radio Waves (`radiowaves`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_radiowaves.glsl` + `fxgen-math.js`:
/// Evaluates up to 24 newest analytic waves closed-form in time (no particle history),
/// with dihedral-folded regular polygon & star SDFs, drift, spin, reflection,
/// fade-in/out, width lerp, and all 7 stroke profiles.
/// `p0 = [producerX, producerY, frequency, expansion]`,
/// `p1 = [orientationRad, directionRad, velocity, spinRad]`,
/// `p2 = [lifespan, startWidth, endWidth, fadeIn]`,
/// `p3 = [fadeOut, opacity, sides (0=circle), starK]`,
/// `p4 = [timeSec, profile (0..6), 0, 0]`,
/// `c0 = [r, g, b, a]`, `flags bit 0 = compositeOriginal`, `bit 1 = reflection`.
pub const SHADER_RADIO_WAVES: &str = r#"
fn rw_reflect(val: f32, hi: f32) -> f32 {
    if (hi <= 0.0) {
        return 0.0;
    }
    let span2 = 2.0 * hi;
    let m = val - span2 * floor(val / span2);
    return select(m, span2 - m, m > hi);
}

fn rw_seg_dist(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let e = b - a;
    let t = clamp(dot(p - a, e) / max(dot(e, e), 1e-12), 0.0, 1.0);
    return length(p - (a + e * t));
}

fn rw_poly_sd(dp: vec2<f32>, radius: f32, sides: f32, star_k: f32, rot: f32) -> f32 {
    let r = length(dp);
    if (r < 1e-6) {
        return -radius;
    }
    let an = PI / sides;
    let theta = atan2(dp.y, dp.x) - rot + PI * 0.5;
    let two_an = 2.0 * an;
    let shifted = theta + an;
    let a = (shifted - two_an * floor(shifted / two_an)) - an;
    let v = vec2<f32>(r * cos(a), abs(r * sin(a)));
    let v0 = vec2<f32>(radius, 0.0);
    let v1 = select(
        vec2<f32>(radius * cos(two_an), radius * sin(two_an)),
        vec2<f32>(star_k * radius * cos(an), star_k * radius * sin(an)),
        star_k > 0.0,
    );
    let d = min(rw_seg_dist(v, v0, v1), rw_seg_dist(vec2<f32>(v.x, -v.y), v0, v1));
    let e = v1 - v0;
    let w = v - v0;
    let cross_v = e.x * w.y - e.y * w.x;
    return select(d, -d, cross_v > 0.0);
}

fn rw_profile(u_val: f32, kind: i32) -> f32 {
    let c = clamp(u_val, -1.0, 1.0);
    var out: f32 = 1.0;
    switch (kind) {
        case 1: {
            out = (1.0 - c) * 0.5;
        }
        case 2: {
            out = (1.0 + c) * 0.5;
        }
        case 3: {
            out = 1.0 - abs(c);
        }
        case 4: {
            out = cos(c * (PI * 0.5));
        }
        case 5: {
            out = select(1.0, 1.0 + c, c < 0.0);
        }
        case 6: {
            out = select(1.0, 1.0 - c, c > 0.0);
        }
        default: {
            out = 1.0;
        }
    }
    return out;
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let p = vec2<f32>(in_v.v_uv.x * res.x, (1.0 - in_v.v_uv.y) * res.y);
    let composite_orig = (u.flags & 1u) != 0u;
    let do_reflect = (u.flags & 2u) != 0u;

    var out_c = select(vec4<f32>(0.0), sample_diffuse(in_v.v_uv), composite_orig);

    let t = max(u.p4.x, 0.0);
    let freq = max(u.p0.z, 0.01);
    let expansion = u.p0.w;
    let rot0 = u.p1.x;
    let dir_rad = u.p1.y;
    let vel = u.p1.z;
    let spin_rad = u.p1.w;
    let life = max(u.p2.x, 0.01);
    let sw = u.p2.y;
    let ew = u.p2.z;
    let fade_in = max(u.p2.w, 0.0);
    let fade_out = max(u.p3.x, 0.0);
    let opacity = clamp(u.p3.y, 0.0, 1.0);
    let sides = u.p3.z;
    let star_k = u.p3.w;
    let prof_kind = i32(round(u.p4.y));

    let k_hi = i32(floor(t * freq));
    let k_lo = max(0, k_hi - 23);
    let cx0 = u.p0.x * res.x;
    let cy0 = u.p0.y * res.y;
    let sin_d = sin(dir_rad);
    let cos_d = cos(dir_rad);

    for (var idx: i32 = 0; idx < 24; idx = idx + 1) {
        let k = k_lo + idx;
        if (k > k_hi) {
            break;
        }
        let born = f32(k) / freq;
        let age = t - born;
        if (age < 0.0 || age >= life) {
            continue;
        }
        var cx = cx0 + sin_d * vel * age;
        var cy = cy0 - cos_d * vel * age;
        if (do_reflect) {
            cx = rw_reflect(cx, res.x);
            cy = rw_reflect(cy, res.y);
        }
        let radius = expansion * age;
        let hw = max((sw + (ew - sw) * (age / life)) * 0.5, 0.25);
        let rot = rot0 + spin_rad * age;
        let fi = select(1.0, min(1.0, age / fade_in), fade_in > 0.0);
        let fo = select(1.0, min(1.0, (life - age) / fade_out), fade_out > 0.0);
        let fade = fi * fo;

        let dp = p - vec2<f32>(cx, cy);
        let d = select(rw_poly_sd(dp, radius, sides, star_k, rot), length(dp) - radius, sides < 0.5);
        let cov = clamp((hw - abs(d)) + 0.5, 0.0, 1.0);
        if (cov <= 0.0) {
            continue;
        }
        let a = clamp(cov * rw_profile(d / hw, prof_kind) * fade * opacity * u.c0.a, 0.0, 1.0);
        if (a <= 0.0) {
            continue;
        }
        let src = vec4<f32>(u.c0.xyz * a, a);
        out_c = src + out_c * (1.0 - src.a);
    }
    let out_a = clamp(out_c.a, 0.0, 1.0);
    return vec4<f32>(clamp(out_c.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

/// Beam (`beam`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_beam.glsl` + `beam.js`:
/// Analytic 2D laser/beam with Length/Time segment window, 3D perspective thickness lerp,
/// inside/outside color gradient, and softness falloff.
/// `p0 = [startX, startY, endX, endY]`,
/// `p1 = [t0, t1, length01, softness01]`,
/// `p2 = [startThick, endThick, 0, 0]`,
/// `c0.xyz = insideColor`, `c1.xyz = outsideColor`,
/// `flags bit 0 = compositeOriginal`, `bit 1 = perspective`.
pub const SHADER_BEAM: &str = r#"
fn beam_zss(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / max(e1 - e0, 1e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let p = vec2<f32>(in_v.v_uv.x * res.x, (1.0 - in_v.v_uv.y) * res.y);
    let s = u.p0.xy * res;
    let e = u.p0.zw * res;
    let d = e - s;
    let l2 = max(dot(d, d), 1e-9);
    let tc = clamp(dot(p - s, d) / l2, u.p1.x, u.p1.y);
    let q = s + d * tc;
    let dist = length(p - q);

    let persp = (u.flags & 2u) != 0u;
    let span = u.p1.y - u.p1.x;
    let tk = select(tc, (tc - u.p1.x) / max(span, 1e-9), !persp && span >= 1e-9);
    let hw = max((u.p2.x + (u.p2.y - u.p2.x) * tk) * 0.5, 0.25);
    let tt = dist / hw;

    var a = 0.0;
    if (u.p1.z > 0.0) {
        if (u.p1.w > 1e-3) {
            a = 1.0 - beam_zss(1.0 - u.p1.w, 1.0, tt);
        } else {
            a = clamp(hw - dist + 0.5, 0.0, 1.0);
        }
    }
    let cc = u.c0.xyz + (u.c1.xyz - u.c0.xyz) * beam_zss(0.0, 1.0, tt);
    let beam = vec4<f32>(clamp(cc, vec3<f32>(0.0), vec3<f32>(1.0)) * a, clamp(a, 0.0, 1.0));

    if ((u.flags & 1u) != 0u) {
        let base = sample_diffuse(in_v.v_uv);
        let out_c = beam + base * (1.0 - beam.a);
        let out_a = clamp(out_c.a, 0.0, 1.0);
        return vec4<f32>(clamp(out_c.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
    }
    return beam;
}
"#;

/// Text-field composite shader shared by `numbers` and `timecode`.
/// Matches Zoidium `plugins/native-fx/shaders/fx_textfield.glsl`:
/// Reads a tightly-cropped CPU-rasterized coverage texture from `t_aux`
/// (`R = fill coverage`, `G = stroke-ring coverage`), composites an optional solid box
/// (`u.p1 = [box_x0, box_x1, box_y0, box_y1]`, `u.c2 = boxColor`), and overlays fill/stroke.
/// `p0 = [tex_x0, tex_y0, tex_w, tex_h]` (in y-down buffer pixels),
/// `c0 = fillColor (straight RGBA)`, `c1 = strokeColor (straight RGBA)`,
/// `u.mode = displayOptions (0=fill, 1=stroke, 2=fill over stroke, 3=stroke over fill)`,
/// `flags bit 0 = compositeOriginal`, `bit 1 = boxOn`, `bit 2 = hasTextTex`.
pub const SHADER_TEXT_FIELD: &str = r#"
fn tf_over(dst: vec4<f32>, src: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn tf_tint(c: vec4<f32>, a0: f32) -> vec4<f32> {
    let a = clamp(a0 * c.a, 0.0, 1.0);
    return vec4<f32>(c.rgb * a, a);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let fx = in_v.v_uv.x * res.x;
    let fy = (1.0 - in_v.v_uv.y) * res.y;
    let composite_orig = (u.flags & 1u) != 0u;
    let box_on = (u.flags & 2u) != 0u;
    let has_tex = (u.flags & 4u) != 0u;

    var out_c = select(vec4<f32>(0.0), sample_diffuse(in_v.v_uv), composite_orig);

    if (box_on) {
        let cy = clamp(fy - u.p1.z + 0.5, 0.0, 1.0) * clamp(u.p1.w - fy + 0.5, 0.0, 1.0);
        if (cy > 0.0) {
            let cx = clamp(fx - u.p1.x + 0.5, 0.0, 1.0) * clamp(u.p1.y - fx + 0.5, 0.0, 1.0);
            let k = cx * cy * u.c2.a;
            if (k > 0.0) {
                out_c = tf_over(out_c, vec4<f32>(u.c2.rgb * k, k));
            }
        }
    }

    if (has_tex && u.p0.z > 0.5 && u.p0.w > 0.5) {
        let local = vec2<f32>((fx - u.p0.x) / u.p0.z, (fy - u.p0.y) / u.p0.w);
        if (local.x >= 0.0 && local.x <= 1.0 && local.y >= 0.0 && local.y <= 1.0) {
            // t_aux is uploaded top-down (row 0 = top), so sample directly with `local`.
            let cov = textureSampleLevel(t_aux, s_linear, local, 0.0).rg;
            let fill = tf_tint(u.c0, cov.x);
            let stroke = tf_tint(u.c1, cov.y);
            switch (u.mode) {
                case 1u: {
                    out_c = tf_over(out_c, stroke);
                }
                case 2u: {
                    out_c = tf_over(tf_over(out_c, stroke), fill);
                }
                case 3u: {
                    out_c = tf_over(tf_over(out_c, fill), stroke);
                }
                default: {
                    out_c = tf_over(out_c, fill);
                }
            }
        }
    }

    let out_a = clamp(out_c.a, 0.0, 1.0);
    return vec4<f32>(clamp(out_c.rgb, vec3<f32>(0.0), vec3<f32>(out_a)), out_a);
}
"#;

/// Dedicated single-tool GPU shader for Magic Looks multi-pass chain execution (`magiclooks_tool`).
/// Executes any of the 29 Zoidium Magic Looks tools (`u.mode = 0..=28`) in HDR straight RGB
/// (`flags bit 0 = input_straight`, `flags bit 1 = output_straight`, `flags bit 2 = has_aux_tex`),
/// plus helper passes (`u.pass_idx == 1u`: separable Gaussian glow for Diffusion;
/// `u.pass_idx == 2u`: multi-point star/anamorphic directional streak pass;
/// `u.pass_idx == 3u`: final premultiply clamp pass).
pub const SHADER_MAGIC_LOOKS_TOOL: &str = r#"
fn ml_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn ml_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let l = ml_luma(c);
    return vec3<f32>(l) + (c - vec3<f32>(l)) * s;
}

fn ml_contrast(c: vec3<f32>, k: f32, p: f32) -> vec3<f32> {
    return vec3<f32>(p) + (c - vec3<f32>(p)) * (1.0 + k);
}

fn ml_exposure(c: vec3<f32>, e: f32) -> vec3<f32> {
    return c * exp2(e);
}

fn ml_pow_v(x: vec3<f32>, e: vec3<f32>) -> vec3<f32> {
    return pow(max(x, vec3<f32>(1e-6)), max(e, vec3<f32>(1e-3)));
}

fn ml_smooth(a: f32, b: f32, x: f32) -> f32 {
    let d = b - a;
    if (abs(d) < 1e-6) {
        return select(0.0, 1.0, x >= b);
    }
    let t = clamp((x - a) / d, 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn ml_hue_of(c0: vec3<f32>) -> f32 {
    let c = clamp(c0, vec3<f32>(0.0), vec3<f32>(1.0));
    let mx = max(max(c.r, c.g), c.b);
    let mn = min(min(c.r, c.g), c.b);
    let d = mx - mn;
    if (d < 1e-6) {
        return 0.0;
    }
    var h = 0.0;
    if (mx == c.r) {
        let m = (c.g - c.b) / d;
        h = 60.0 * (m - 6.0 * floor(m / 6.0));
    } else if (mx == c.g) {
        h = 60.0 * ((c.b - c.r) / d + 2.0);
    } else {
        h = 60.0 * ((c.r - c.g) / d + 4.0);
    }
    if (h < 0.0) {
        h = h + 360.0;
    }
    return h;
}

fn ml_circ_dist(a: f32, b: f32) -> f32 {
    let ad = abs(a - b);
    let d = ad - 360.0 * floor(ad / 360.0);
    return select(d, 360.0 - d, d > 180.0);
}

fn ml_zones(l: f32, t0: f32, t1: f32, t2: f32) -> vec3<f32> {
    let lo = min(min(t0, t1), t2);
    let hi = max(max(t0, t1), t2);
    let md = t0 + t1 + t2 - lo - hi;
    let sh = 1.0 - ml_smooth(lo, md, l);
    let hh = ml_smooth(md, hi, l);
    let mm = clamp(1.0 - sh - hh, 0.0, 1.0);
    return vec3<f32>(sh, mm, hh);
}

fn ml_tap(uv: vec2<f32>, in_straight: bool) -> vec3<f32> {
    let t = sample_diffuse(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    if (t.a <= 1e-6) {
        return vec3<f32>(0.0);
    }
    return select(t.rgb / t.a, t.rgb, in_straight);
}

fn ml_box(uv: vec2<f32>, r: f32, diag: bool, in_straight: bool) -> vec3<f32> {
    let tx = vec2<f32>(r) / max(u.resolution, vec2<f32>(1.0));
    var acc = ml_tap(uv, in_straight)
        + ml_tap(uv + vec2<f32>(tx.x, 0.0), in_straight)
        + ml_tap(uv - vec2<f32>(tx.x, 0.0), in_straight)
        + ml_tap(uv + vec2<f32>(0.0, tx.y), in_straight)
        + ml_tap(uv - vec2<f32>(0.0, tx.y), in_straight);
    var n = 5.0;
    if (diag) {
        let d = tx * 0.70710678;
        acc = acc
            + ml_tap(uv + vec2<f32>(d.x, d.y), in_straight)
            + ml_tap(uv + vec2<f32>(-d.x, d.y), in_straight)
            + ml_tap(uv + vec2<f32>(d.x, -d.y), in_straight)
            + ml_tap(uv + vec2<f32>(-d.x, -d.y), in_straight);
        n = 9.0;
    }
    return acc / n;
}

fn ml_gaussian_13(uv: vec2<f32>, r: f32, in_straight: bool) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
    var acc = ml_tap(uv, in_straight);
    var wsum = 1.0;
    // Inner diamond ring (4 taps at 0.5*r)
    let r1 = r * 0.5;
    let w1 = exp(-0.5 * (0.5 / 0.55) * (0.5 / 0.55));
    for (var k: i32 = 0; k < 4; k = k + 1) {
        let ang = f32(k) * (PI * 0.5);
        let off = vec2<f32>(cos(ang), sin(ang)) * r1 * inv_res;
        acc = acc + ml_tap(uv + off, in_straight) * w1;
        wsum = wsum + w1;
    }
    // Outer ring (8 taps at 1.0*r)
    let w2 = exp(-0.5 * (1.0 / 0.55) * (1.0 / 0.55));
    for (var k: i32 = 0; k < 8; k = k + 1) {
        let ang = f32(k) * (TAU / 8.0) + (PI / 8.0);
        let off = vec2<f32>(cos(ang), sin(ang)) * r * inv_res;
        acc = acc + ml_tap(uv + off, in_straight) * w2;
        wsum = wsum + w2;
    }
    return acc / max(wsum, EPS);
}

fn ml_gaussian_disk(uv: vec2<f32>, r: f32, rings: i32, in_straight: bool) -> vec3<f32> {
    let inv_res = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
    var acc = ml_tap(uv, in_straight);
    var wsum = 1.0;
    if (rings >= 3) {
        // 3 concentric rings: 1 + 8 + 12 + 16 = 37 weighted Gaussian taps.
        let w1 = exp(-0.5 * (0.35 / 0.52) * (0.35 / 0.52));
        for (var k: i32 = 0; k < 8; k = k + 1) {
            let ang = f32(k) * (TAU / 8.0);
            acc = acc + ml_tap(uv + vec2<f32>(cos(ang), sin(ang)) * (r * 0.35) * inv_res, in_straight) * w1;
            wsum = wsum + w1;
        }
        let w2 = exp(-0.5 * (0.68 / 0.52) * (0.68 / 0.52));
        for (var k: i32 = 0; k < 12; k = k + 1) {
            let ang = f32(k) * (TAU / 12.0) + (PI / 12.0);
            acc = acc + ml_tap(uv + vec2<f32>(cos(ang), sin(ang)) * (r * 0.68) * inv_res, in_straight) * w2;
            wsum = wsum + w2;
        }
        let w3 = exp(-0.5 * (1.0 / 0.52) * (1.0 / 0.52));
        for (var k: i32 = 0; k < 16; k = k + 1) {
            let ang = f32(k) * (TAU / 16.0) + (PI / 16.0);
            acc = acc + ml_tap(uv + vec2<f32>(cos(ang), sin(ang)) * r * inv_res, in_straight) * w3;
            wsum = wsum + w3;
        }
    } else {
        // 2 concentric rings: 1 + 8 + 16 = 25 weighted Gaussian taps.
        let w1 = exp(-0.5 * (0.48 / 0.55) * (0.48 / 0.55));
        for (var k: i32 = 0; k < 8; k = k + 1) {
            let ang = f32(k) * (TAU / 8.0);
            acc = acc + ml_tap(uv + vec2<f32>(cos(ang), sin(ang)) * (r * 0.48) * inv_res, in_straight) * w1;
            wsum = wsum + w1;
        }
        let w2 = exp(-0.5 * (1.0 / 0.55) * (1.0 / 0.55));
        for (var k: i32 = 0; k < 16; k = k + 1) {
            let ang = f32(k) * (TAU / 16.0) + (PI / 16.0);
            acc = acc + ml_tap(uv + vec2<f32>(cos(ang), sin(ang)) * r * inv_res, in_straight) * w2;
            wsum = wsum + w2;
        }
    }
    return acc / max(wsum, EPS);
}

fn ml_gaussian_line(uv: vec2<f32>, r: f32, dir: vec2<f32>, falloff: f32, in_straight: bool) -> vec3<f32> {
    let tx = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
    let sigma = mix(1.25, 0.42, clamp(falloff, 0.0, 1.0));
    let inv2s2 = 0.5 / (sigma * sigma);
    var acc = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var i: i32 = -8; i <= 8; i = i + 1) {
        let t = f32(i) / 8.0;
        let w = exp(-(t * t) * inv2s2);
        acc = acc + ml_tap(uv + dir * (r * t) * tx, in_straight) * w;
        wsum = wsum + w;
    }
    return acc / max(wsum, EPS);
}

fn ml_line(uv: vec2<f32>, r: f32, dir: vec2<f32>, half_n: i32, in_straight: bool) -> vec3<f32> {
    let tx = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
    let div = max(f32(half_n), 1.0);
    var acc = vec3<f32>(0.0);
    var n = 0.0;
    for (var i: i32 = -6; i <= 6; i = i + 1) {
        if (i < -half_n || i > half_n) {
            continue;
        }
        let fi = f32(i);
        acc = acc + ml_tap(uv + dir * (r * fi / div) * tx, in_straight);
        n = n + 1.0;
    }
    return acc / max(n, 1.0);
}

fn ml_lut_uv(x: f32) -> vec2<f32> {
    return vec2<f32>((clamp(x, 0.0, 1.0) * 255.0 + 0.5) / 256.0, 0.5);
}

fn ml_sample_cube3d(rgb: vec3<f32>, size_f: f32) -> vec3<f32> {
    let n = max(size_f, 2.0);
    let scaled = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * (n - 1.0);
    let b0 = floor(scaled.b);
    let b1 = min(b0 + 1.0, n - 1.0);
    let bf = scaled.b - b0;
    let total_w = n * n;
    let u0 = (b0 * n + scaled.r + 0.5) / total_w;
    let u1 = (b1 * n + scaled.r + 0.5) / total_w;
    let v = (scaled.g + 0.5) / n;
    let c0 = textureSampleLevel(t_aux, s_linear, vec2<f32>(u0, v), 0.0).rgb;
    let c1 = textureSampleLevel(t_aux, s_linear, vec2<f32>(u1, v), 0.0).rgb;
    return mix(c0, c1, bf);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let in_straight = (u.flags & 1u) != 0u;
    let out_straight = (u.flags & 2u) != 0u;
    let has_aux = (u.flags & 4u) != 0u;

    // Pass 1: Separable 1D Gaussian blur for Diffusion multi-pass glow.
    // p0 = [step_x, step_y, sigma_px, 0]
    if (u.pass_idx == 1u) {
        let step_uv = u.p0.xy;
        let sigma = max(u.p0.z, 0.75);
        let inv2s2 = 0.5 / (sigma * sigma);
        var acc = vec4<f32>(0.0);
        var wsum = 0.0;
        for (var i: i32 = -8; i <= 8; i = i + 1) {
            let fi = f32(i);
            let w = exp(-fi * fi * inv2s2);
            let suv = clamp(in_v.v_uv + step_uv * fi, vec2<f32>(0.0), vec2<f32>(1.0));
            let s = sample_diffuse(suv);
            let rgb = select(select(vec3<f32>(0.0), s.rgb / max(s.a, EPS), s.a > EPS), s.rgb, in_straight);
            acc = acc + vec4<f32>(rgb, s.a) * w;
            wsum = wsum + w;
        }
        return acc / max(wsum, EPS);
    }

    // Pass 2: Directional streak pass (used by Star Filter and Anamorphic Flare).
    // p0 = [dir_x, dir_y, radius_px, threshold]
    if (u.pass_idx == 2u) {
        let dir = u.p0.xy;
        let rad = max(u.p0.z, 1.0);
        let thresh = u.p0.w;
        let tx = vec2<f32>(1.0) / max(u.resolution, vec2<f32>(1.0));
        var acc = vec3<f32>(0.0);
        var wsum = 0.0;
        for (var i: i32 = -12; i <= 12; i = i + 1) {
            let fi = f32(i) / 12.0;
            let w = exp(-abs(fi) * 2.4);
            let s = ml_tap(in_v.v_uv + dir * (rad * fi) * tx, in_straight);
            let lum = ml_luma(s);
            let gate = clamp((lum - thresh) / max(1.0 - thresh, 1e-3), 0.0, 1.0);
            acc = acc + s * gate * w;
            wsum = wsum + w;
        }
        let streak = acc / max(wsum, EPS);
        return vec4<f32>(streak, 1.0);
    }

    // Pass 3: Final straight-to-premultiplied conversion pass.
    if (u.pass_idx == 3u) {
        let s = sample_diffuse(in_v.v_uv);
        let a = clamp(s.a, 0.0, 1.0);
        let c = clamp(select(select(vec3<f32>(0.0), s.rgb / max(a, EPS), a > EPS), s.rgb, in_straight), vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(c * a, a);
    }

    var uv = in_v.v_uv;
    // Tool 24: lens-distortion resamples UV before reading.
    if (u.mode == 24u) {
        let off = uv - vec2<f32>(0.5);
        let r2 = dot(off, off);
        let dist_k = u.p0.x;
        let flat_k = u.p0.y;
        let fx = 1.0 + dist_k * r2 * 4.0;
        let fy = 1.0 + dist_k * r2 * 4.0 * flat_k;
        uv = vec2<f32>(0.5 + off.x * fx, 0.5 + off.y * fy);
    }

    let src = sample_diffuse(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    let a = clamp(src.a, 0.0, 1.0);
    var c = select(vec3<f32>(0.0), select(src.rgb / max(a, EPS), src.rgb, in_straight), a > EPS);

    switch (u.mode) {
        case 0u: {
            // color-contrast: p0=[pivot, exposure, contrast], c0=contrastTint
            c = ml_exposure(ml_contrast(c, u.p0.z, u.p0.x) * u.c0.xyz, u.p0.y);
        }
        case 1u: {
            // hsl-colors: p0=sat0..3, p1=sat4..7, p2=light0..3, p3=light4..7
            let h = ml_hue_of(c);
            let g0 = exp(-pow(ml_circ_dist(h, 0.0) / 28.0, 2.0));
            let g1 = exp(-pow(ml_circ_dist(h, 30.0) / 28.0, 2.0));
            let g2 = exp(-pow(ml_circ_dist(h, 60.0) / 28.0, 2.0));
            let g3 = exp(-pow(ml_circ_dist(h, 120.0) / 28.0, 2.0));
            let g4 = exp(-pow(ml_circ_dist(h, 180.0) / 28.0, 2.0));
            let g5 = exp(-pow(ml_circ_dist(h, 240.0) / 28.0, 2.0));
            let g6 = exp(-pow(ml_circ_dist(h, 270.0) / 28.0, 2.0));
            let g7 = exp(-pow(ml_circ_dist(h, 300.0) / 28.0, 2.0));
            let sat_s = 1.0
                + u.p0.x * g0 + u.p0.y * g1 + u.p0.z * g2 + u.p0.w * g3
                + u.p1.x * g4 + u.p1.y * g5 + u.p1.z * g6 + u.p1.w * g7;
            let lite = (
                u.p2.x * g0 + u.p2.y * g1 + u.p2.z * g2 + u.p2.w * g3
                + u.p3.x * g4 + u.p3.y * g5 + u.p3.z * g6 + u.p3.w * g7
            ) * 0.5;
            c = ml_sat(c, max(sat_s, 0.0)) + vec3<f32>(lite);
        }
        case 2u: {
            // color-ranges: p0=[strength, highlight, midtone, shadow], p1.x=showThreshold
            // c0=highlightTint, c1=midtoneTint, c2=shadowTint
            let zw = ml_zones(ml_luma(c), u.p0.w, u.p0.z, u.p0.y);
            if (u.p1.x > 0.5) {
                c = zw;
            } else {
                let m = mix(vec3<f32>(1.0), u.c0.xyz, zw.z)
                    * mix(vec3<f32>(1.0), u.c1.xyz, zw.y)
                    * mix(vec3<f32>(1.0), u.c2.xyz, zw.x);
                c = c * (vec3<f32>(1.0) + (m - vec3<f32>(1.0)) * clamp(u.p0.x, 0.0, 2.0));
            }
        }
        case 3u: {
            // crush: p0=[gamma, exposure], c0=colorTint
            c = ml_exposure(ml_pow_v(c, vec3<f32>(u.p0.x)) * u.c0.xyz, u.p0.y);
        }
        case 4u: {
            // contrast: p0=[contrast, pivot, exposure]
            c = ml_exposure(ml_contrast(c, u.p0.x, u.p0.y), u.p0.z);
        }
        case 5u: {
            // color-reversal: p0=[strength, exposure]
            c = ml_exposure(mix(c, vec3<f32>(1.0) - c, clamp(u.p0.x, 0.0, 1.0)), u.p0.y);
        }
        case 6u: {
            // three-strip: p0=[strength, exposure]
            let r = vec3<f32>(
                c.r * 0.88 + c.g * 0.08 + c.b * 0.04,
                c.r * 0.06 + c.g * 0.82 + c.b * 0.12,
                c.r * 0.08 + c.g * 0.10 + c.b * 0.82,
            );
            c = ml_exposure(mix(c, r, clamp(u.p0.x, -1.0, 1.0)), u.p0.y);
        }
        case 7u: {
            // lift-gamma-gain: p0=[gammaSpace, strength, exposure], c0=lift, c1=gamma, c2=gain
            let gsp = max(u.p0.x, 0.5);
            var r = ml_pow_v(c, vec3<f32>(gsp / 2.2));
            r = r + (u.c0.xyz - vec3<f32>(1.0));
            r = r * u.c2.xyz;
            r = ml_pow_v(r, vec3<f32>(1.0) / max(u.c1.xyz, vec3<f32>(1e-3)));
            r = ml_pow_v(r, vec3<f32>(2.2 / gsp));
            c = ml_exposure(mix(c, r, clamp(u.p0.y, 0.0, 1.0)), u.p0.z);
        }
        case 8u: {
            // ranged-saturation: p0=[satHi, satMid, satSh, exp], p1=[thHi, thMid, thSh, showTh], c0=balance
            let zw = ml_zones(ml_luma(c), u.p1.z, u.p1.y, u.p1.x);
            let ss = zw.x * u.p0.z + zw.y * u.p0.y + zw.z * u.p0.x;
            var r = ml_sat(c, ss) * u.c0.xyz;
            if (u.p1.w > 0.5) {
                r = zw;
            }
            c = ml_exposure(r, u.p0.w);
        }
        case 9u: {
            // warm-cool: p0=[warmCool, tint, exposure]
            let r = c + vec3<f32>(
                u.p0.x * 0.28 + u.p0.y * 0.18,
                u.p0.x * 0.12 - u.p0.y * 0.18,
                -u.p0.x * 0.28 + u.p0.y * 0.18,
            );
            c = ml_exposure(r, u.p0.z);
        }
        case 10u: {
            // four-way: p0=[exposure, contrast, strength, preview], c0=shadows, c1=midtones, c2=highlights, c3=global
            let lw = ml_luma(c);
            let fsh = 1.0 - ml_smooth(0.2, 0.5, lw);
            let fhi = ml_smooth(0.5, 0.8, lw);
            let fmid = clamp(1.0 - fsh - fhi, 0.0, 1.0);
            if (u.p0.w > 0.5) {
                c = vec3<f32>(fsh, fmid, fhi);
            } else {
                let s4 = clamp(u.p0.z, 0.0, 1.0);
                let m = (vec3<f32>(1.0) + (u.c0.xyz - vec3<f32>(1.0)) * fsh * s4)
                    * (vec3<f32>(1.0) + (u.c1.xyz - vec3<f32>(1.0)) * fmid * s4)
                    * (vec3<f32>(1.0) + (u.c2.xyz - vec3<f32>(1.0)) * fhi * s4)
                    * (vec3<f32>(1.0) + (u.c3.xyz - vec3<f32>(1.0)) * s4);
                c = ml_exposure(ml_contrast(c * m, u.p0.y, 0.18), u.p0.x);
            }
        }
        case 11u: {
            // mojo: p0=[mojo, punch, bleach, fade], p1=[blueSq, skinSq, exposure, coolWarm],
            // p2=[greenMag, skinYP, strength, 0]
            var r = ml_sat(c, 1.0 + u.p0.y * 1.5);
            let rl = ml_luma(r);
            r = mix(r, vec3<f32>(rl + 0.08), clamp(u.p0.z * 0.6, 0.0, 1.0));
            r = r * (1.0 - u.p0.w * 0.4) + vec3<f32>(u.p0.w * 0.12);
            r = r + vec3<f32>(u.p1.w * 0.25, u.p1.w * 0.08, -u.p1.w * 0.25);
            r = r + vec3<f32>(-u.p2.x * 0.2, u.p2.x * 0.25, -u.p2.x * 0.2);
            let hue = ml_hue_of(r);
            let w_blue = exp(-pow(ml_circ_dist(hue, 240.0) / 25.0, 2.0));
            let w_skin = exp(-pow(ml_circ_dist(hue, 25.0) / 20.0, 2.0));
            r = ml_sat(r, 1.0 - u.p1.x * 0.5 * w_blue);
            r = ml_sat(r, 1.0 - u.p1.y * 0.5 * w_skin);
            r = r + vec3<f32>(u.p2.y * 0.15, u.p2.y * 0.02, -u.p2.y * 0.12) * w_skin;
            r = ml_exposure(r, u.p1.z);
            c = mix(c, r, clamp(u.p0.x, 0.0, 1.0) * clamp(u.p2.z, 0.0, 1.0));
        }
        case 12u: {
            // auto-shoulder: p0=[strength]
            let v = max(c, vec3<f32>(0.0));
            let r = v / (v + vec3<f32>(0.18)) * 1.18;
            c = mix(c, r, clamp(u.p0.x, 0.0, 1.0));
        }
        case 13u: {
            // curves: 1D RGBA LUT in t_aux, or parametric sliders p0=[shadowLift, midGamma, highlightGain]
            if (has_aux) {
                c = vec3<f32>(
                    textureSampleLevel(t_aux, s_linear, ml_lut_uv(c.r), 0.0).r,
                    textureSampleLevel(t_aux, s_linear, ml_lut_uv(c.g), 0.0).g,
                    textureSampleLevel(t_aux, s_linear, ml_lut_uv(c.b), 0.0).b,
                );
            } else {
                let lifted = clamp(c + vec3<f32>(u.p0.x) * (vec3<f32>(1.0) - c), vec3<f32>(0.0), vec3<f32>(1.0));
                let gamma_c = ml_pow_v(lifted, vec3<f32>(1.0 / max(u.p0.y, 0.05)));
                c = clamp(gamma_c * max(u.p0.z, 0.0), vec3<f32>(0.0), vec3<f32>(1.0));
            }
        }
        case 14u: {
            // s-curve: 1D luminance LUT in t_aux (R channel), or parametric sliders p0=[strength, pivot]
            if (has_aux) {
                c = vec3<f32>(
                    textureSampleLevel(t_aux, s_linear, ml_lut_uv(c.r), 0.0).r,
                    textureSampleLevel(t_aux, s_linear, ml_lut_uv(c.g), 0.0).r,
                    textureSampleLevel(t_aux, s_linear, ml_lut_uv(c.b), 0.0).r,
                );
            } else {
                let st = clamp(u.p0.x, -1.0, 1.0);
                let pv = clamp(u.p0.y, 0.05, 0.95);
                let s_shaped = clamp(c + st * 0.35 * sin((c - vec3<f32>(pv)) * PI * 2.0) * (c * (vec3<f32>(1.0) - c) * 4.0), vec3<f32>(0.0), vec3<f32>(1.0));
                c = s_shaped;
            }
        }
        case 15u: {
            // lut: p0=[lutMode, strength, gamma, cubeSize]
            if (u.p0.x >= 0.5) {
                var r = c;
                if (u.p0.z > 0.5 && u.p0.z < 1.5) {
                    r = ml_pow_v(r, vec3<f32>(2.2));
                }
                if (u.p0.x < 1.5) {
                    r = r * vec3<f32>(1.1, 1.0, 0.88) + vec3<f32>(0.035, 0.012, -0.02);
                } else if (u.p0.x < 2.5) {
                    r = r * vec3<f32>(0.9, 0.97, 1.1) + vec3<f32>(-0.02, 0.0, 0.03);
                } else if (u.p0.x < 3.5) {
                    r = ml_contrast(ml_sat(r, 0.2), 0.35, 0.18);
                } else if (has_aux && u.p0.w > 1.5) {
                    r = ml_sample_cube3d(r, u.p0.w);
                }
                if (u.p0.z > 1.5) {
                    r = ml_pow_v(r, vec3<f32>(1.0 / 2.2));
                }
                c = mix(c, r, clamp(u.p0.y, 0.0, 1.0));
            }
        }
        case 16u: {
            // lightflex: p0=[boost, exposure], c0=colorTint
            let lfl = ml_luma(c);
            let r = c + u.c0.xyz * (u.p0.x * 0.045 * (1.0 - lfl));
            c = ml_exposure(r, u.p0.y);
        }
        case 17u: {
            // deflare: p0=[strength, exposure]
            let lum = ml_luma(c);
            let dff = ml_smooth(0.55, 0.95, lum) * clamp(u.p0.x, 0.0, 1.0);
            let r = mix(c, vec3<f32>(lum), dff * 0.7) + vec3<f32>(dff * 0.05);
            c = ml_exposure(r, u.p0.y);
        }
        case 18u: {
            // vignette: p0=[centerX, centerY, radius, aspect], p1=[spread, falloff, strength, exposure], c0=colorTint
            let vc = vec2<f32>(0.5 + u.p0.x * 0.5, 0.5 + u.p0.y * 0.5);
            let vd = vec2<f32>((uv.x - vc.x) * u.p0.w, uv.y - vc.y);
            let dd = length(vd);
            let inner = u.p0.z * (1.0 - u.p1.x * 0.85);
            let vm = ml_smooth(inner, max(u.p0.z, inner + 1e-4), dd);
            let vf = pow(vm, max(u.p1.y * 2.0 + 0.3, 0.05)) * clamp(u.p1.z, 0.0, 1.0);
            c = ml_exposure(c * (1.0 - vf) * mix(vec3<f32>(1.0), u.c0.xyz, vf), u.p1.w);
        }
        case 19u: {
            // haze-flare: p0=[spillage, softness, reach, exposure], p1=[reflExp, reflection, matteSize, matteShade], c0=tint
            let hr = 1.5 + u.p0.y * 16.0;
            let glow = ml_gaussian_disk(uv, hr, 3, in_straight);
            let hazed = glow * u.c0.xyz + vec3<f32>(0.02);
            let hbox = max(abs(uv.x - 0.5), abs(uv.y - 0.5)) * 2.0;
            let hout = ml_smooth(u.p1.z, u.p1.z + 0.08, hbox);
            let spill = clamp(u.p0.x, 0.0, 1.0) * (1.0 - hout * u.p1.w * 0.85);
            var r = mix(c, hazed, spill);
            if (u.p1.y > 1e-4 && abs(u.p1.x) > 1e-5) {
                let hs = ml_gaussian_line(uv, max(2.0, u.p0.z * u.resolution.x * 0.04), vec2<f32>(1.0, 0.0), 0.45, in_straight);
                r = r + hs * u.c0.xyz * (u.p1.x * u.p1.y * 0.15);
            }
            c = ml_exposure(r, u.p0.w);
        }
        case 20u: {
            // pop: p0=[pop, size, preserveDetail] — 13-tap Gaussian local contrast / unsharp mask
            if (abs(u.p0.x) > 1e-5) {
                let pr = 1.25 + u.p0.y * 4.0;
                let pd = c - ml_gaussian_13(uv, pr, in_straight);
                let pkeep = 1.0 - u.p0.z * ml_smooth(0.0, 0.25, length(pd));
                c = c + pd * u.p0.x * pkeep;
            }
        }
        case 21u: {
            // diffusion: p0=[size, grade, glow, highlightsOnly], p1=[highlightBias, exposure], c0=colorTint
            // Reads real multi-pass Gaussian blurred glow from `t_aux` when `has_aux` is true!
            if (abs(u.p0.z) > 1e-5) {
                let dr = (1.0 + u.p0.x * 10.0) * (0.5 + u.p0.y * 0.15);
                let dg = select(ml_box(uv, dr, true, in_straight), sample_aux(uv).rgb, has_aux);
                let dl = ml_luma(c);
                let dmask = ml_smooth(
                    u.p0.w * 0.7,
                    min(1.0, u.p0.w * 0.7 + 0.25),
                    dl + u.p1.x * 0.15,
                );
                c = c + dg * u.c0.xyz * (u.p0.z * dmask * (0.35 + u.p0.y * 0.08));
            }
            c = ml_exposure(c, u.p1.y);
        }
        case 22u: {
            // star-filter: p0=[size, boost, threshold, showThreshold], p1=[angleDeg], c0=colorTint
            // Reads precomputed dual-axis streak passes from `t_aux` + `t_aux2` when `has_aux` is true!
            if (abs(u.p0.y) < 1e-5) {
                if (u.p0.w > 0.5) {
                    c = vec3<f32>(0.0);
                }
            } else {
                var sm = 0.0;
                if (has_aux) {
                    let s1 = sample_aux(uv).rgb;
                    let s2 = sample_aux2(uv).rgb;
                    sm = clamp(max(ml_luma(s1), ml_luma(s2)) * 1.5, 0.0, 1.0);
                } else {
                    let sar = u.p1.x * (PI / 180.0);
                    let sr = 2.0 + u.p0.x * 40.0;
                    let s1 = ml_line(uv, sr, vec2<f32>(cos(sar), sin(sar)), 2, in_straight);
                    let s2 = ml_line(uv, sr, vec2<f32>(-sin(sar), cos(sar)), 2, in_straight);
                    let sl = max(ml_luma(s1), ml_luma(s2));
                    sm = clamp((sl - u.p0.z) / max(1.0 - u.p0.z, 1e-3), 0.0, 1.0);
                }
                if (u.p0.w > 0.5) {
                    c = vec3<f32>(sm);
                } else {
                    c = c + u.c0.xyz * (sm * u.p0.y * 0.3);
                }
            }
        }
        case 23u: {
            // anamorphic-flare: p0=[size, boost, threshold, showThreshold], p1=[reflection, reflectionBoost], c0=colorTint
            if (abs(u.p0.y) < 1e-5) {
                if (u.p0.w > 0.5) {
                    c = vec3<f32>(0.0);
                }
            } else {
                var am = 0.0;
                if (has_aux) {
                    am = clamp(ml_luma(sample_aux(uv).rgb) * 1.5, 0.0, 1.0);
                } else {
                    let ar = max(1.0, u.p0.x * 20.0);
                    let ag = ml_line(uv, ar, vec2<f32>(1.0, 0.0), 4, in_straight);
                    let al = ml_luma(ag);
                    am = clamp((al - u.p0.z) / max(1.0 - u.p0.z, 1e-3), 0.0, 1.0);
                }
                if (u.p0.w > 0.5) {
                    c = vec3<f32>(am);
                } else {
                    c = c + u.c0.xyz * (am * u.p0.y * 0.35);
                    if (u.p1.x > 1e-4) {
                        let flip = ml_tap(vec2<f32>(1.0 - uv.x, uv.y), in_straight);
                        c = c + flip * u.c0.xyz * (max(u.p1.y, 0.0) * clamp(u.p1.x, 0.0, 1.0) * 0.15);
                    }
                }
            }
        }
        case 24u: {
            // lens-distortion already applied to `uv` above.
        }
        case 25u: {
            // shutter-streak: p0=[size, boost, falloff] — 17-tap directional Gaussian streak
            let smix = clamp(u.p0.y * 0.5, 0.0, 1.0);
            if (smix > 0.0) {
                let shr = max(1.0, u.p0.x * u.resolution.x * 0.025);
                let f = clamp(u.p0.z, 0.0, 1.0);
                let streaked = ml_gaussian_line(uv, shr, vec2<f32>(1.0, 0.0), f, in_straight);
                c = mix(c, streaked, smix);
            }
        }
        case 26u: {
            // edge-softness: p0=[blurSize, quality, centerX, centerY], p1=[radius, aspect, spread]
            // Multi-ring Gaussian disk blur (25..37 weighted taps); `quality` controls ring density,
            // never stretching radius into ghost artifacts.
            if (u.p0.x > 1e-5) {
                let ec = vec2<f32>(0.5 + u.p0.z * 0.5, 0.5 + u.p0.w * 0.5);
                let ed = vec2<f32>((uv.x - ec.x) * u.p1.y, uv.y - ec.y);
                let eout = ml_smooth(u.p1.x, u.p1.x + u.p1.z + 1e-4, length(ed));
                let ebr = clamp(u.p0.x * 240.0, 0.5, 48.0);
                let rings = select(2, 3, u.p0.y >= 2.5);
                let eb = ml_gaussian_disk(uv, ebr, rings, in_straight);
                c = mix(c, eb, eout * clamp(u.p0.x * 40.0, 0.0, 1.0));
            }
        }
        case 27u: {
            // chromatic-aberration: p0=[redCyan, greenMagenta, blueYellow]
            if (abs(u.p0.x) > 1e-5 || abs(u.p0.y) > 1e-5 || abs(u.p0.z) > 1e-5) {
                let co = uv - vec2<f32>(0.5);
                c = vec3<f32>(
                    ml_tap(uv + co * u.p0.x * 0.02, in_straight).r,
                    ml_tap(uv + co * u.p0.y * 0.02, in_straight).g,
                    ml_tap(uv - co * u.p0.z * 0.02, in_straight).b,
                );
            }
        }
        case 28u: {
            // telecine-net: p0=[size, strength, exposure]
            if (abs(u.p0.y) > 1e-5) {
                let tf = max(u.p0.x, 0.004);
                let tu = uv.x / tf;
                let tv = uv.y / tf;
                let fu = fract(tu);
                let fv = fract(tv);
                let tdu = min(fu, 1.0 - fu);
                let tdv = min(fv, 1.0 - fv);
                let tnet = max(1.0 - ml_smooth(0.0, 0.03, tdu), 1.0 - ml_smooth(0.0, 0.03, tdv));
                c = c * (1.0 - tnet * u.p0.y * 0.6);
            }
            c = ml_exposure(c, u.p0.z);
        }
        default: {}
    }

    if (out_straight) {
        return vec4<f32>(select(vec3<f32>(0.0), c, a > EPS), a);
    }
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
}
"#;

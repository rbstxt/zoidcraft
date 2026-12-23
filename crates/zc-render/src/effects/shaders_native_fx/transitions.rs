/// CC Page Turn (`ccpageturn`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_ccpageturn.glsl` + `ccpageturn.js`:
/// Analytic 3D cylindrical page-curl fold with specular sheen on the curl crest,
/// mirrored or paper-colored backside, fold position/direction/radius, and render modes.
/// `p0 = [foldPos.x, foldPos.y, foldDirDeg, foldRadiusPx]`,
/// `p1 = [lightDirDeg, backOpacity01, backSource (0=mirrored,1=paper), 0]`,
/// `c0.xyz = paperColor`, `u.mode = renderMode (0=front&back, 1=back, 2=front)`.
pub const SHADER_CC_PAGE_TURN: &str = r#"
fn pt_sample_top(luv: vec2<f32>) -> vec4<f32> {
    let in_b = luv.x >= 0.0 && luv.x <= 1.0 && luv.y >= 0.0 && luv.y <= 1.0;
    let c = textureSampleLevel(t_diffuse, s_linear, clamp(luv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    return select(vec4<f32>(0.0), c, in_b);
}

struct PtEval {
    color: vec4<f32>,
    ok: bool,
};

fn pt_eval_candidate(
    u_arc: f32,
    is_back: bool,
    shade: f32,
    spec: f32,
    s: vec2<f32>,
    n: vec2<f32>,
    d: f32,
    aspect: f32,
) -> PtEval {
    let show_front = u.mode == 0u || u.mode >= 2u;
    let show_back = u.mode < 2u;
    if ((is_back && !show_back) || (!is_back && !show_front)) {
        return PtEval(vec4<f32>(0.0), false);
    }
    let sq = s + (u_arc - d) * n;
    let luv = vec2<f32>(sq.x / max(aspect, EPS), sq.y);
    let v = pt_sample_top(luv);
    if (v.a <= 1e-4) {
        return PtEval(vec4<f32>(0.0), false);
    }
    var c = select(vec3<f32>(0.0), v.rgb / max(v.a, EPS), v.a > EPS);
    if (is_back) {
        let back_op = clamp(u.p1.y, 0.0, 1.0);
        if (u.p1.z > 0.5) {
            c = u.c0.xyz;
        } else {
            c = mix(u.c0.xyz, c, back_op);
        }
    }
    let lit = clamp(c * shade + vec3<f32>(spec), vec3<f32>(0.0), vec3<f32>(1.0));
    return PtEval(vec4<f32>(lit * v.a, v.a), true);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let res = max(u.resolution, vec2<f32>(1.0));
    let aspect = res.x / res.y;
    let ar = vec2<f32>(aspect, 1.0);
    // Match fx_ccpageturn.glsl top-down UV convention via in_v.v_tex_uv.
    let s = in_v.v_tex_uv * ar;
    let sf = u.p0.xy * ar;
    let phi = u.p0.z * (PI / 180.0);
    let n = vec2<f32>(-sin(phi), cos(phi));
    let lam = u.p1.x * (PI / 180.0);
    let ldot = n.x * sin(lam) - n.y * cos(lam);
    let r = max(u.p0.w / res.y, 0.5 / res.y);
    let d = dot(s - sf, n);
    if (d > r) {
        return vec4<f32>(0.0);
    }

    var u1 = 0.0;
    var sh1 = 0.9;
    var sp1 = 0.0;
    var u2 = 0.0;
    var sh2 = 1.0;
    if (d <= 0.0) {
        u1 = PI * r - d;
        sh1 = 0.9;
        sp1 = 0.0;
        u2 = d;
        sh2 = 1.0;
    } else {
        let a = asin(clamp(d / r, -1.0, 1.0));
        u1 = PI * r - r * a;
        sh1 = 0.6 + 0.4 * cos(a);
        // Subtle specular sheen along the cylindrical curl crest.
        let crest = max(cos(a) * (0.5 + 0.5 * ldot), 0.0);
        sp1 = pow(crest, 10.0) * 0.14;
        let psi = a / (PI * 0.5);
        u2 = r * a;
        sh2 = 1.0 - 0.4 * psi * (0.5 + 0.5 * ldot);
    }

    let e1 = pt_eval_candidate(u1, true, sh1, sp1, s, n, d, aspect);
    if (e1.ok) {
        return e1.color;
    }
    let e2 = pt_eval_candidate(u2, false, sh2, 0.0, s, n, d, aspect);
    if (e2.ok) {
        return e2.color;
    }
    return vec4<f32>(0.0);
}
"#;

/// Card Wipe (`cardwipe`).
/// Matches Zoidium `plugins/native-fx/shaders/fx_cardwipe.glsl` + `fxtrans-math.js`:
/// Exact per-card perspective inverse-projection with deterministic integer hash
/// randomness, all 9 flip orders (including Gradient luma), flip axis/direction,
/// card scale, camera depth, lighting, and solid/transparent backside.
/// `p0 = [rows, columns, cardScale, completion01]`,
/// `p1 = [transitionWidth01, flipAxis, flipDirection, flipOrder]`,
/// `p2 = [timingRandomness, cameraDist, lightIntensity, ambient]`,
/// `c0.xyz = backColor`, `u.mode = backMode (0=color, 1=transparent)`, `u.extra = foldedSeed`.
pub const SHADER_CARD_WIPE: &str = r#"
fn cw_hash01(x: u32, y: u32, seed: u32) -> f32 {
    var h: u32 = (x * 0x8da6b343u) ^ (y * 0xd8163841u) ^ (seed * 0xcb1ab31fu);
    h = h ^ (h >> 13u);
    h = h * 0x5bd1e995u;
    h = h ^ (h >> 15u);
    return f32(h & 0x00ffffffu) / 16777216.0;
}

fn cw_sample_top(luv: vec2<f32>) -> vec4<f32> {
    let in_b = luv.x >= 0.0 && luv.x <= 1.0 && luv.y >= 0.0 && luv.y <= 1.0;
    let c = textureSampleLevel(t_diffuse, s_linear, clamp(luv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    return select(vec4<f32>(0.0), c, in_b);
}

@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let luv_top = in_v.v_tex_uv;
    let rows = max(u.p0.x, 1.0);
    let cols = max(u.p0.y, 1.0);
    let grid = vec2<f32>(cols, rows);
    let id = min(floor(luv_top * grid), grid - vec2<f32>(1.0));
    let cc = (id + vec2<f32>(0.5)) / grid;

    let nx = select(0.0, id.x / max(cols - 1.0, 1.0), cols > 1.5);
    let ny = select(0.0, id.y / max(rows - 1.0, 1.0), rows > 1.5);
    let order = i32(round(u.p1.w));
    var o = nx;
    switch (order) {
        case 1: {
            o = 1.0 - nx;
        }
        case 2: {
            o = ny;
        }
        case 3: {
            o = 1.0 - ny;
        }
        case 4: {
            o = (nx + ny) * 0.5;
        }
        case 5: {
            o = (1.0 - nx + ny) * 0.5;
        }
        case 6: {
            o = (nx + 1.0 - ny) * 0.5;
        }
        case 7: {
            o = 1.0 - (nx + ny) * 0.5;
        }
        case 8: {
            let g = cw_sample_top(cc);
            let sc = select(vec3<f32>(0.0), g.rgb / max(g.a, EPS), g.a > EPS);
            o = clamp(0.2126 * sc.r + 0.7152 * sc.g + 0.0722 * sc.b, 0.0, 1.0);
        }
        default: {
            o = nx;
        }
    }

    let ci = u32(id.x);
    let cj = u32(id.y);
    let cell = cj * u32(cols) + ci;
    let seed = u.extra;
    let rnd_axis = cw_hash01(cell, cj, seed ^ 0x55u);
    let rnd_dir = cw_hash01(cell, cj, seed ^ 0x99u);
    let rnd_jit = cw_hash01(cell, cj, seed ^ 0x7177u);

    o = o + (rnd_jit - o) * clamp(u.p2.x, 0.0, 1.0);
    let tw = clamp(u.p1.x, 0.01, 1.0);
    let p = clamp((u.p0.w - o * (1.0 - tw)) / tw, 0.0, 1.0);
    if (p <= 0.0) {
        return cw_sample_top(luv_top);
    }

    let flip_axis = u.p1.y;
    let around_x = select(select(rnd_axis < 0.5, false, flip_axis < 1.5), true, flip_axis < 0.5);
    let flip_dir = u.p1.z;
    let sgn = select(select(select(1.0, -1.0, rnd_dir < 0.5), -1.0, flip_dir < 1.5), 1.0, flip_dir < 0.5);

    let ang = p * PI * sgn;
    let cos_a = cos(ang);
    let sin_a = sin(ang);
    if (abs(cos_a) < 0.004) {
        return vec4<f32>(0.0);
    }
    let front = cos_a >= 0.0;
    let res = max(u.resolution, vec2<f32>(1.0));
    let aspect = res.x / res.y;
    let rel = vec2<f32>((luv_top.x - cc.x) * aspect, luv_top.y - cc.y);
    let half_card = vec2<f32>(0.5 * aspect / cols, 0.5 / rows);
    let dist_cam = max(u.p2.y, 1.0);

    let axis_coord = select(rel.x, rel.y, around_x);
    let denom = cos_a * dist_cam - axis_coord * sin_a;
    if (abs(denom) < 1e-6) {
        return vec4<f32>(0.0);
    }
    var lx = 0.0;
    var ly = 0.0;
    if (around_x) {
        ly = rel.y * dist_cam / denom;
        let depth = dist_cam - ly * sin_a;
        lx = select(0.0, rel.x * depth / dist_cam, abs(depth) > 1e-6);
    } else {
        lx = rel.x * dist_cam / denom;
        let depth = dist_cam - lx * sin_a;
        ly = select(0.0, rel.y * depth / dist_cam, abs(depth) > 1e-6);
    }

    let card_sc = max(u.p0.z, 0.01);
    let pic = max(card_sc, 1.0);
    let ext = half_card * min(card_sc, 1.0);
    if (abs(lx) > ext.x + 1e-4 || abs(ly) > ext.y + 1e-4) {
        return vec4<f32>(0.0);
    }

    let light_i = max(u.p2.z, 0.0);
    let amb = max(u.p2.w, 0.0);
    let bright = light_i * (amb + (1.0 - amb) * (0.3 + 0.7 * abs(cos_a)));
    if (!front) {
        if (u.mode >= 1u) {
            return vec4<f32>(0.0);
        }
        return vec4<f32>(clamp(u.c0.xyz * bright, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    }
    let src_local = vec2<f32>(lx, ly) / pic;
    let src_uv = cc + vec2<f32>(src_local.x / max(aspect, EPS), src_local.y);
    let texel = cw_sample_top(src_uv);
    return vec4<f32>(clamp(texel.rgb * bright, vec3<f32>(0.0), vec3<f32>(texel.a)), texel.a);
}
"#;

/// CC Pixel Polly fullscreen fallback shader (`ccpixelpolly`).
/// Note: `EffectRegistry::run_effect` executes the exact 3D projected triangle mesh
/// pipeline (`SHADER_POLLY_MESH`) matching `ccpixelpolly.js` + `fxtrans-math.js`.
/// This fullscreen shader provides clean registration & passthrough/grid shatter fallback.
pub const SHADER_CC_PIXEL_POLLY: &str = r#"
@fragment
fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {
    let t = u.p0.x;
    if (t <= 0.0) {
        return sample_diffuse(in_v.v_uv);
    }
    let res = max(u.resolution, vec2<f32>(1.0));
    let g = max(u.p0.y, 2.0);
    let cell = floor(in_v.v_uv * res / g);
    let h = hash22(cell + vec2<f32>(u.p1.w, u.p1.w * 1.37));
    let off = (h - vec2<f32>(0.5)) * (u.p0.z * 0.002 * t) + vec2<f32>(0.0, -0.25 * u.p0.w * t * t);
    return sample_diffuse_clamped_zero(in_v.v_uv - off);
}
"#;

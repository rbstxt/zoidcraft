pub(crate) const OPTICAL_FLARE_WGSL: &str = r#"
const PI: f32 = 3.14159265359;
const MAX_OPTICAL_FLARE_ELEMENTS: u32 = 24u;

struct OpticalFlareUniforms {
    pos_depth_aspect: vec4<f32>,
    resolution_inv: vec4<f32>,
    color_brightness: vec4<f32>,
    center_aspect_rotation: vec4<f32>,
    scale_evolution_time: vec4<f32>,
    flicker_mode_count: vec4<f32>,
    occlusion_legacy: vec4<f32>,
    elements_a: array<vec4<f32>, 24>,
    elements_b: array<vec4<f32>, 24>,
    elements_c: array<vec4<f32>, 24>,
    elements_d: array<vec4<f32>, 24>,
    elements_color: array<vec4<f32>, 24>,
};

@group(0) @binding(0) var<uniform> u_flare: OpticalFlareUniforms;
@group(0) @binding(1) var t_depth: texture_2d<f32>;
@group(0) @binding(2) var s_depth: sampler;

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    return vec4<f32>(pos[vid], 0.0, 1.0);
}

fn hash11(p_in: f32) -> f32 {
    var p = fract(p_in * 0.1031);
    p = p * (p + 33.33);
    p = p * (p + p);
    return fract(p);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f0 = fract(p);
    let f = f0 * f0 * (vec2<f32>(3.0) - 2.0 * f0);
    let a = hash11(i.x + i.y * 57.0);
    let b = hash11(i.x + 1.0 + i.y * 57.0);
    let c = hash11(i.x + (i.y + 1.0) * 57.0);
    let d = hash11(i.x + 1.0 + (i.y + 1.0) * 57.0);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn poly_dist(p: vec2<f32>, sides: f32) -> f32 {
    let l = length(p);
    if (l < 0.00001) {
        return 0.0;
    }
    let ang = atan2(p.y, p.x);
    let seg = 2.0 * PI / sides;
    return cos(floor(0.5 + ang / seg) * seg - ang) * l;
}

fn matte_shape_dist(shape: i32, p: vec2<f32>) -> f32 {
    if (shape == 1) {
        return length(p);
    }
    if (shape == 2) {
        return max(abs(p.x), abs(p.y));
    }
    if (shape == 3) {
        return poly_dist(p, 6.0);
    }
    if (shape == 4) {
        return poly_dist(p, 3.0);
    }
    if (shape == 5) {
        let l = length(p);
        if (l < 0.00001) {
            return 0.0;
        }
        let ang = atan2(p.y, p.x);
        let spike = pow(abs(cos(2.5 * ang)), 2.0);
        return poly_dist(p, 5.0) * (1.0 + 1.6 * spike);
    }
    return 1000000.0;
}

fn lens_texture(mode: i32, q: vec2<f32>, falloff: f32, illumination: f32) -> vec3<f32> {
    let ill = max(illumination, 0.01);
    let r = length(q) / ill;
    if (mode == 0) {
        return vec3<f32>(1.0);
    }
    if (mode == 1) {
        return vec3<f32>(smoothstep(1.0, 0.0, r));
    }
    if (mode == 2) {
        return vec3<f32>(smoothstep(1.0, 0.1, poly_dist(q, 6.0) / ill));
    }
    if (mode == 3) {
        return vec3<f32>(exp(-pow((r - 0.75) * (5.0 * max(falloff, 0.05)), 2.0)));
    }
    if (mode == 4) {
        let st = vec2<f32>(q.x / ill * 0.25, q.y / ill * 3.0);
        return vec3<f32>(exp(-st.x * st.x * 2.0) * exp(-st.y * st.y * 2.0));
    }
    if (mode == 5) {
        if (length(q) < 0.00001) {
            return vec3<f32>(1.0);
        }
        let ang = atan2(q.y, q.x);
        let spikes = pow(abs(cos(ang * 5.0)), 8.0);
        return vec3<f32>((spikes + 0.25) * exp(-r * 2.0));
    }
    if (mode == 6) {
        var dots = 0.0;
        for (var k = 0; k < 5; k = k + 1) {
            let fk = f32(k);
            let o = vec2<f32>(sin(fk * 2.4) * 0.7, cos(fk * 1.7) * 0.7);
            dots = dots + exp(-pow(length(q - o) * 4.0, 2.0));
        }
        return vec3<f32>(dots);
    }
    // Custom image modes 7-9 are treated as neutral until image bindings are added;
    // procedural modes 0-6 are exact Zoidium ports.
    return vec3<f32>(1.0);
}

fn depth_vis_tap(uv: vec2<f32>, src_depth: f32) -> f32 {
    let d = textureSampleLevel(t_depth, s_depth, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).x;
    return smoothstep(-0.0002, 0.0008, d - src_depth);
}

@fragment
fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> @location(0) vec4<f32> {
    let inv_res = u_flare.resolution_inv.zw;
    let src_ndc = u_flare.pos_depth_aspect.xy;
    let src_depth = u_flare.pos_depth_aspect.z;
    let aspect = max(u_flare.pos_depth_aspect.w, 0.0001);

    // 9-tap soft weighted depth-occlusion disk around the flare source. Sampling is
    // unconditional for uniform control flow and uses textureSampleLevel on the
    // non-filtering float binding for OpenGL/GLES backend safety.
    let src_uv = vec2<f32>(src_ndc.x * 0.5 + 0.5, 0.5 - src_ndc.y * 0.5);
    let r_in = inv_res * 1.5;
    let r_out = inv_res * 2.5;
    let v_center = depth_vis_tap(src_uv, src_depth);
    let v_in =
        depth_vis_tap(src_uv + vec2<f32>( r_in.x,  0.0), src_depth) +
        depth_vis_tap(src_uv + vec2<f32>(-r_in.x,  0.0), src_depth) +
        depth_vis_tap(src_uv + vec2<f32>( 0.0,  r_in.y), src_depth) +
        depth_vis_tap(src_uv + vec2<f32>( 0.0, -r_in.y), src_depth);
    let v_out =
        depth_vis_tap(src_uv + vec2<f32>( r_out.x,  r_out.y), src_depth) +
        depth_vis_tap(src_uv + vec2<f32>(-r_out.x,  r_out.y), src_depth) +
        depth_vis_tap(src_uv + vec2<f32>( r_out.x, -r_out.y), src_depth) +
        depth_vis_tap(src_uv + vec2<f32>(-r_out.x, -r_out.y), src_depth);
    let vis_weighted = v_center * 0.20 + v_in * 0.12 + v_out * 0.08;

    let edge = max(abs(src_ndc.x), abs(src_ndc.y));
    let edge_fade = 1.0 - smoothstep(1.0, 1.35, edge);
    let in_frustum = src_depth >= 0.0 && src_depth <= 1.0 && edge_fade > 0.001;
    let occ_enabled = u_flare.occlusion_legacy.x > 0.5;
    let raw_vis = select(1.0, vis_weighted, occ_enabled);
    let occlusion_vis = select(0.0, raw_vis * edge_fade, in_frustum);
    if (occlusion_vis <= 0.001) {
        return vec4<f32>(0.0);
    }

    let frag_ndc = vec2<f32>(
        frag_pos.x * inv_res.x * 2.0 - 1.0,
        1.0 - frag_pos.y * inv_res.y * 2.0,
    );
    let p = vec2<f32>(frag_ndc.x * aspect, frag_ndc.y);
    let source = vec2<f32>(src_ndc.x * aspect, src_ndc.y);
    let center = u_flare.center_aspect_rotation.xy;
    var axis = center - source;
    var axis_len = length(axis);
    let legacy_compat = u_flare.occlusion_legacy.y < 0.0;
    if (axis_len < 0.000001) {
        axis = select(vec2<f32>(0.7071, -0.7071), vec2<f32>(1.0, 0.0), legacy_compat);
        axis_len = 0.0;
    }
    // Source and centre coincide: non-glow elements fade out instead of stacking
    // into a white blob (Zoidium `optflares-shaders.js`). The synthesized legacy
    // compatibility stack keeps ZoidCraft's historical always-visible streaks.
    let zoidium_axis_fade = smoothstep(0.0, 0.02, axis_len);
    let axis_fade = select(zoidium_axis_fade, 1.0, legacy_compat);
    let base_angle = atan2(axis.y, axis.x) + u_flare.center_aspect_rotation.w;
    let dir = vec2<f32>(cos(base_angle), sin(base_angle));
    let base_size = 0.3 * max(u_flare.scale_evolution_time.x, 0.001);
    let quality = mix(1.0, 2.0, clamp(u_flare.scale_evolution_time.w, 0.0, 1.0));
    let time = u_flare.scale_evolution_time.z;
    let global_aspect = max(u_flare.center_aspect_rotation.z, 0.01);
    let evolution = u_flare.scale_evolution_time.y;
    let element_count = u_flare.flicker_mode_count.w;

    var col = vec3<f32>(0.0);
    for (var i = 0u; i < MAX_OPTICAL_FLARE_ELEMENTS; i = i + 1u) {
        if (f32(i) >= element_count) {
            break;
        }
        let a = u_flare.elements_a[i];
        let b = u_flare.elements_b[i];
        let cdata = u_flare.elements_c[i];
        let ddata = u_flare.elements_d[i];
        if (ddata.w < 0.5) {
            continue;
        }

        let seed = a.z;
        let opacity = a.w;
        let elem_aspect = max(a.y, 0.01);
        let rotation = b.x + evolution;
        let animate = b.z;
        let distance = b.y;
        let tex_mode = i32(b.w + 0.5);
        let matte_shape = i32(ddata.x + 0.5);
        let blend = i32(ddata.y + 0.5);
        let etype = i32(ddata.z + 0.5);

        let anchor = source + dir * (axis_len * distance);
        let dr = p - anchor;
        let ca = cos(rotation);
        let sa = sin(rotation);
        let rot = vec2<f32>(ca * dr.x + sa * dr.y, -sa * dr.x + ca * dr.y);
        let size = max(base_size * a.x, 0.001);
        let q = vec2<f32>(rot.x / (size * elem_aspect * global_aspect), rot.y / size);
        var c = vec3<f32>(0.0);
        let ecol = u_flare.elements_color[i].rgb;

        if (etype == 0) {
            // Glow.
            let r = length(q);
            let core = exp(-r * r * 90.0);
            let mid = exp(-r * r * 14.0);
            let halo = exp(-r * r * 3.0);
            c = ecol * (core * 1.5 + mid * 0.7 + halo * 0.55);
        } else if (etype == 1) {
            // Multi Iris: seven independently jittered ghosts distributed around this
            // element's own axis distance.
            for (var j = 0; j < 7; j = j + 1) {
                let fj = f32(j);
                let t = distance + (fj - 3.0) * 0.13 * (0.7 + 0.6 * hash11(seed + fj * 3.7));
                let a2 = source + dir * (axis_len * t);
                let d2 = p - a2;
                let r2 = vec2<f32>(ca * d2.x + sa * d2.y, -sa * d2.x + ca * d2.y);
                let sc = max(size * (0.09 + 0.36 * exp(-fj * 0.24)), 0.001);
                let q2 = r2 / sc;
                let rr = length(q2);
                let pd = poly_dist(q2, 6.0);
                let core2 = exp(-rr * rr * 16.0);
                let edge2 = exp(-pow((pd - 0.92) * 6.0, 2.0)) * 0.4;
                let halo2 = exp(-rr * rr * 2.0) * 0.34;
                let mc = mix(vec3<f32>(1.0), ecol, 0.65) * (0.75 + 0.25 * hash11(seed + fj * 5.1));
                c = c + mc * (core2 * 1.8 + edge2 + halo2);
            }
        } else if (etype == 2) {
            // Iris.
            let pd = poly_dist(q, 6.0);
            let soft = smoothstep(1.55, 0.35, pd);
            let rim = exp(-pow((pd - 1.0) * 4.0, 2.0)) * 0.35;
            c = ecol * (soft * 0.32 + rim * 0.18);
        } else if (etype == 3) {
            // Anamorphic streak, independently rotated around its own anchor.
            let streak_angle = base_angle + rotation;
            let cs = cos(streak_angle);
            let ss = sin(streak_angle);
            let sqv = vec2<f32>(cs * dr.x + ss * dr.y, -ss * dr.x + cs * dr.y);
            let qs = vec2<f32>(sqv.x / (size * elem_aspect * global_aspect), sqv.y / size);
            let core = exp(-qs.y * qs.y * 70.0) * exp(-qs.x * qs.x * 1.05);
            let halo = exp(-qs.y * qs.y * 10.0) * exp(-qs.x * qs.x * 0.45);
            let hot = exp(-(qs.x * qs.x + qs.y * qs.y) * 50.0);
            c = ecol * (core * 1.7 + halo * 0.55 + hot * 1.2);
        } else if (etype == 4) {
            // Shimmer.
            let r = length(q);
            if (r > 0.00001) {
                let ang = atan2(q.y, q.x);
                let a1 = pow(abs(cos(ang * 13.0 + seed * 17.0)), 26.0 / quality);
                let a2 = pow(abs(cos(ang * 27.0 - seed * 23.0)), 42.0 / quality);
                let a3 = pow(abs(cos(ang * 41.0 + seed * 31.0)), 64.0 / quality);
                let rays = (a1 + a2 * 0.7 + a3 * 0.5) * exp(-r * 1.35);
                let core = exp(-r * r * 30.0) * 0.9 + exp(-r * r * 4.0) * 0.35;
                c = ecol * (rays * 1.6 + core);
            }
        } else if (etype == 5) {
            // Glint.
            let r = length(q);
            if (r > 0.00001) {
                let ang = atan2(q.y, q.x);
                let long_rays = pow(abs(cos(2.0 * ang + seed * 6.0)), 90.0 / quality);
                let short_rays = pow(abs(cos(4.0 * ang + seed * 6.0 + 0.6)), 150.0 / quality);
                let rays = (long_rays + short_rays * 0.55) * exp(-r * 1.1);
                let core = exp(-r * r * 55.0) * 1.2 + exp(-r * r * 10.0) * 0.45;
                c = ecol * (rays * 1.8 + core);
            }
        } else if (etype == 6) {
            // Spike Ball.
            let r = length(q);
            if (r > 0.00001) {
                let ang = atan2(q.y, q.x);
                let s1 = pow(abs(cos(ang * 11.0 + seed * 13.0)), 60.0 / quality);
                let s2 = pow(abs(cos(ang * 19.0 - seed * 7.0 + 1.7)), 85.0 / quality);
                let s3 = pow(abs(cos(ang * 29.0 + seed * 29.0 + 3.1)), 110.0 / quality);
                let rays = (s1 + s2 * 0.7 + s3 * 0.45) * exp(-r * (1.1 + 0.5 * abs(sin(ang * 7.0 + seed * 11.0))));
                let core = exp(-r * r * 40.0) * 0.9 + exp(-r * r * 6.0) * 0.3;
                c = ecol * (rays * 1.7 + core);
            }
        } else if (etype == 7) {
            // Sparkle field.
            for (var j = 0; j < 36; j = j + 1) {
                let fj = f32(j);
                let h1 = hash11(seed * 0.37 + fj * 1.37);
                let h2 = hash11(seed * 0.71 + fj * 2.71);
                let h3 = hash11(seed * 0.53 + fj * 3.93);
                let rad = sqrt(h1) * 1.6;
                let pa = h2 * 6.2831;
                let p2 = vec2<f32>(cos(pa), sin(pa)) * rad;
                let d2 = (q - p2) / (0.025 + 0.085 * h3);
                let dd = dot(d2, d2);
                var tw = 0.8;
                if (animate > 0.5) {
                    tw = 0.45 + 0.55 * sin(time * (1.0 + 3.0 * h3) + h2 * 20.0);
                }
                let cross1 = exp(-abs(d2.x) * 2.5) * exp(-abs(d2.y) * 0.5);
                let cross2 = exp(-abs(d2.y) * 2.5) * exp(-abs(d2.x) * 0.5);
                c = c + ecol * (exp(-dd * 1.4) * (0.35 + 0.5 * tw) + (cross1 + cross2) * 0.18 * tw);
            }
            c = c * 1.5;
        } else if (etype == 8) {
            // Chromatic ring.
            let r = length(q);
            let rr = exp(-pow((r - 0.786) * 24.0, 2.0));
            let gg = exp(-pow((r - 0.8) * 26.0, 2.0));
            let bb = exp(-pow((r - 0.814) * 24.0, 2.0));
            let ring_glow = exp(-pow((r - 0.8) * 6.0, 2.0)) * 0.22;
            c = ecol * (gg * 1.35 + ring_glow) + vec3<f32>(rr, gg, bb) * 0.24;
        } else if (etype == 9) {
            // Iridescent hoop.
            let r = length(q);
            var ang = 0.0;
            if (r > 0.00001) {
                ang = atan2(q.y, q.x);
            }
            let rainbow = vec3<f32>(0.55) + vec3<f32>(0.45) * cos(vec3<f32>(ang, ang + 2.09, ang + 4.18) + vec3<f32>(time * 0.4 * animate));
            let band = exp(-pow((r - 0.88) * 6.0, 2.0));
            let inner = exp(-pow((r - 0.79) * 10.0, 2.0)) * 0.55;
            let bright = 0.85 + 0.15 * sin(ang * 3.0 + seed);
            c = rainbow * (band + inner) * bright * 1.25;
        } else if (etype == 10) {
            // Caustic aperture disc.
            let r = length(q);
            if (r < 1.2) {
                var ang = 0.0;
                if (r > 0.00001) {
                    ang = atan2(q.y, q.x);
                }
                let disc = smoothstep(1.05, 0.9, r);
                let star = pow(abs(cos(2.0 * ang + seed * 3.0)), 6.0);
                let blades = pow(abs(cos(3.0 * ang - seed * 2.0 + 0.7)), 10.0);
                let pattern = 0.34 + 0.26 * star + 0.12 * blades;
                let rim = exp(-pow((r - 0.92) * 9.0, 2.0)) * 0.5;
                c = ecol * (disc * pattern + rim);
            }
        } else {
            // Lens Orbs.
            for (var j = 0; j < 10; j = j + 1) {
                let fj = f32(j);
                let h1 = hash11(seed * 0.43 + fj * 1.71);
                let h2 = hash11(seed * 0.67 + fj * 2.33);
                let h3 = hash11(seed * 0.91 + fj * 3.17);
                let rad = sqrt(h1) * 1.15;
                let pa = h2 * 6.2831;
                let p2 = vec2<f32>(cos(pa), sin(pa)) * rad;
                let orb_r = 0.28 + 0.5 * h3;
                let d2 = length(q - p2) / orb_r;
                let bokeh = smoothstep(1.0, 0.8, d2) * (0.3 + 0.35 * h2);
                let orb_rim = exp(-pow((d2 - 0.92) * 9.0, 2.0)) * 0.14;
                c = c + ecol * (bokeh + orb_rim);
            }
            c = c * 1.3;
        }

        c = c * lens_texture(tex_mode, q, cdata.y, cdata.x * 0.01);
        if (matte_shape > 0) {
            let md = matte_shape_dist(matte_shape, q);
            let start = cdata.z * 0.01;
            let fade = max(cdata.w, 0.001) * 0.01;
            c = c * (1.0 - smoothstep(start, start + fade, md));
        }
        if (etype != 0) {
            c = c * axis_fade;
        }
        c = c * opacity;

        if (blend == 0) {
            col = col + c;
        } else if (blend == 1) {
            col = vec3<f32>(1.0) - (vec3<f32>(1.0) - col) * (vec3<f32>(1.0) - clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
        } else {
            let alpha = clamp(max(max(c.r, c.g), c.b), 0.0, 1.0);
            col = c + col * (1.0 - alpha);
        }
    }

    let flicker_amount = clamp(u_flare.flicker_mode_count.x, 0.0, 1.0);
    let flicker_speed = max(u_flare.flicker_mode_count.y, 0.001);
    let flick = 1.0 - flicker_amount * (0.5 + 0.5 * sin(time * flicker_speed * 6.2831 + vnoise(vec2<f32>(time * 3.0, 0.0)) * 6.0));
    col = col * clamp(flick, 0.0, 1.0);

    let tint = u_flare.color_brightness.rgb;
    let color_mode = u_flare.flicker_mode_count.z;
    if (color_mode > 1.5) {
        col = vec3<f32>(dot(col, vec3<f32>(0.299, 0.587, 0.114))) * tint;
    } else if (color_mode < 0.5) {
        col = col * tint;
    }
    col = col * (u_flare.color_brightness.w * occlusion_vis);
    return vec4<f32>(col, 1.0);
}
"#;

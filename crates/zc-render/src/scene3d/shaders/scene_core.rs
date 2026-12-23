pub(crate) const SHADOW_WGSL: &str = r#"
struct ShadowUniforms {
    light_view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    slot_filter: vec4<u32>,
};

@group(0) @binding(0)
var<uniform> u_shadow: ShadowUniforms;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) material_slot: u32,
};

@vertex
fn vs_shadow(v: VertexIn) -> @builtin(position) vec4<f32> {
    if (u_shadow.slot_filter.x != 0xffffffffu && v.material_slot != u_shadow.slot_filter.x) {
        return vec4<f32>(0.0, 0.0, 2.0, 1.0);
    }
    let world_pos = u_shadow.model * vec4<f32>(v.position, 1.0);
    return u_shadow.light_view_proj * world_pos;
}
"#;

pub(crate) const SCENE3D_WGSL: &str = r#"
const PI: f32 = 3.14159265359;
const RECIPROCAL_PI: f32 = 0.31830988618;
const RECIPROCAL_PI2: f32 = 0.15915494309;
const IES_ATLAS_ROWS: f32 = 512.0;

struct LightGpu {
    color_intensity: vec4<f32>,
    ground_kind: vec4<f32>,
    position_distance: vec4<f32>,
    direction_cos_outer: vec4<f32>,
    cos_inner_decay_penumbra: vec4<f32>,
};

struct SceneUniforms {
    view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    shadow_view_projs: array<mat4x4<f32>, 4>,
    camera_pos_light_count: vec4<f32>,
    shadow_params: vec4<f32>,
    shadow_biases: vec4<f32>,
    point_shadow_params: array<vec4<f32>, 2>,
    lights: array<LightGpu, 8>,
};

struct ObjectUniforms {
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    base_color_opacity: vec4<f32>,
    emissive_intensity: vec4<f32>,
    pbr_params: vec4<f32>,
    specular_refl: vec4<f32>,
    uv_transform_a: vec4<f32>,
    uv_transform_b: vec4<f32>,
    extra_params: vec4<f32>,
    flags: vec4<u32>,
    ao_color_intensity: vec4<f32>,
    ao_cel_params: vec4<f32>,
    fresnel_color_power: vec4<f32>,
    fresnel_ramp_proj: vec4<f32>,
    proj_scale_translate: vec4<f32>,
    env_color_top: vec4<f32>,
    env_color_bottom: vec4<f32>,
    ramp_stops: array<vec4<f32>, 4>,
};

@group(0) @binding(0) var<uniform> u_scene: SceneUniforms;
@group(0) @binding(1) var shadow_maps_2d: texture_depth_2d_array;
@group(0) @binding(2) var point_shadow_maps: texture_depth_2d_array;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;
@group(0) @binding(4) var ies_atlas: texture_2d<f32>;
@group(0) @binding(5) var ies_sampler: sampler;
@group(0) @binding(6) var ltc1_tex: texture_2d<f32>;
@group(0) @binding(7) var ltc2_tex: texture_2d<f32>;
@group(0) @binding(8) var ltc_sampler: sampler;

@group(1) @binding(0) var<uniform> u_obj: ObjectUniforms;
@group(1) @binding(1) var albedo_tex: texture_2d<f32>;
@group(1) @binding(2) var normal_tex: texture_2d<f32>;
@group(1) @binding(3) var matcap_tex: texture_2d<f32>;
@group(1) @binding(4) var mat_sampler: sampler;
@group(1) @binding(5) var emissive_tex: texture_2d<f32>;
@group(1) @binding(6) var roughness_tex: texture_2d<f32>;
@group(1) @binding(7) var metalness_tex: texture_2d<f32>;
@group(1) @binding(8) var alpha_tex: texture_2d<f32>;
@group(1) @binding(9) var env_tex: texture_2d<f32>;
@group(1) @binding(10) var clamp_sampler: sampler;
@group(1) @binding(11) var ao_tex: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) material_slot: u32,
    @location(5) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) @interpolate(flat) material_slot: u32,
    @location(5) local_pos: vec3<f32>,
    @location(6) local_normal: vec3<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let world_pos = u_obj.model * vec4<f32>(v.position, 1.0);
    out.clip_pos = u_scene.view_proj * world_pos;
    out.world_pos = world_pos.xyz;
    let n_raw = (u_obj.normal_matrix * vec4<f32>(v.normal, 0.0)).xyz;
    let n_len = length(n_raw);
    out.world_normal = select(vec3<f32>(0.0, 1.0, 0.0), n_raw / n_len, n_len > 1e-6);
    out.uv = v.uv;
    out.color = v.color;
    out.material_slot = v.material_slot;
    out.local_pos = v.position;
    out.local_normal = v.normal;
    return out;
}

fn project_uv(mesh_uv: vec2<f32>, local_pos: vec3<f32>, local_normal: vec3<f32>, proj_mode: u32) -> vec2<f32> {
    if (proj_mode == 0u) {
        return mesh_uv;
    }
    let ps = u_obj.proj_scale_translate.xy;
    let pt = u_obj.proj_scale_translate.zw;
    let cs = u_obj.fresnel_ramp_proj.z;
    let sn = u_obj.fresnel_ramp_proj.w;
    let scaled = vec3<f32>(
        local_pos.x * ps.x + pt.x,
        local_pos.y * ps.y + pt.y,
        local_pos.z * ps.x,
    );
    let p = vec3<f32>(
        cs * scaled.x + sn * scaled.z,
        scaled.y,
        -sn * scaled.x + cs * scaled.z,
    );
    if (proj_mode == 1u) {
        // Spherical projection matching Zoidium `surface-shader.js`
        let radius = max(length(p), 1e-4);
        return vec2<f32>(
            atan2(p.x, p.z) * RECIPROCAL_PI2 + 0.5,
            asin(clamp(p.y / radius, -1.0, 1.0)) * RECIPROCAL_PI + 0.5,
        );
    }
    if (proj_mode == 2u) {
        // Cylindrical projection matching Zoidium `surface-shader.js`
        return vec2<f32>(
            atan2(p.x, p.z) * RECIPROCAL_PI2 + 0.5,
            p.y * 0.5 + 0.5,
        );
    }
    // Cubic / triplanar projection matching Zoidium `surface-shader.js`
    let abs_n = abs(safe_normalize(local_normal, vec3<f32>(0.0, 1.0, 0.0)));
    if (abs_n.x >= abs_n.y && abs_n.x >= abs_n.z) {
        return vec2<f32>(p.z, p.y);
    }
    if (abs_n.y >= abs_n.z) {
        return vec2<f32>(p.x, p.z);
    }
    return vec2<f32>(p.x, p.y);
}

fn transform_uv(uv: vec2<f32>) -> vec2<f32> {
    let o = u_obj.uv_transform_a.xy;
    let s = u_obj.uv_transform_a.zw;
    let c = u_obj.uv_transform_b.xy;
    let cs = u_obj.uv_transform_b.z;
    let sn = u_obj.uv_transform_b.w;
    let du = uv.x - c.x;
    let dv = uv.y - c.y;
    let u = s.x * cs * du + s.x * sn * dv + c.x + o.x;
    let v = -s.y * sn * du + s.y * cs * dv + c.y + o.y;
    return vec2<f32>(u, v);
}

fn hash31(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q = q + vec3<f32>(dot(q, q.yzx + vec3<f32>(33.33)));
    return fract((q.x + q.y) * q.z);
}

// Quintic-interpolated 3D value noise with analytical spatial derivative `(value, d/dx, d/dy, d/dz)`.
fn noise3d_deriv(p: vec3<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);

    let a = hash31(i + vec3<f32>(0.0, 0.0, 0.0));
    let b = hash31(i + vec3<f32>(1.0, 0.0, 0.0));
    let c = hash31(i + vec3<f32>(0.0, 1.0, 0.0));
    let d = hash31(i + vec3<f32>(1.0, 1.0, 0.0));
    let e = hash31(i + vec3<f32>(0.0, 0.0, 1.0));
    let g = hash31(i + vec3<f32>(1.0, 0.0, 1.0));
    let h = hash31(i + vec3<f32>(0.0, 1.0, 1.0));
    let k = hash31(i + vec3<f32>(1.0, 1.0, 1.0));

    let k0 = a;
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + h;
    let k6 = a - b - e + g;
    let k7 = -a + b + c - d + e - g - h + k;

    let val = k0 + k1 * u.x + k2 * u.y + k3 * u.z
        + k4 * u.x * u.y + k5 * u.y * u.z + k6 * u.z * u.x
        + k7 * u.x * u.y * u.z;
    let grad = du * vec3<f32>(
        k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z,
        k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x,
        k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y,
    );
    return vec4<f32>(val, grad);
}

fn evaluate_ramp_4(t_in: f32) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let s0 = u_obj.ramp_stops[0];
    let s1 = u_obj.ramp_stops[1];
    let s2 = u_obj.ramp_stops[2];
    let s3 = u_obj.ramp_stops[3];
    if (t <= s0.w) {
        return s0.rgb;
    }
    if (t <= s1.w) {
        let f = clamp((t - s0.w) / max(s1.w - s0.w, 1e-5), 0.0, 1.0);
        return mix(s0.rgb, s1.rgb, f);
    }
    if (t <= s2.w) {
        let f = clamp((t - s1.w) / max(s2.w - s1.w, 1e-5), 0.0, 1.0);
        return mix(s1.rgb, s2.rgb, f);
    }
    if (t <= s3.w) {
        let f = clamp((t - s2.w) / max(s3.w - s2.w, 1e-5), 0.0, 1.0);
        return mix(s2.rgb, s3.rgb, f);
    }
    return s3.rgb;
}

fn shadow_bias_for_slot(slot: u32) -> f32 {
    if (slot == 0u) { return u_scene.shadow_biases.x; }
    if (slot == 1u) { return u_scene.shadow_biases.y; }
    if (slot == 2u) { return u_scene.shadow_biases.z; }
    return u_scene.shadow_biases.w;
}

fn sample_shadow_2d_pcf(slot: u32, world_pos: vec3<f32>, n_dot_l: f32) -> f32 {
    let enabled = ((u_obj.flags.x & 16u) != 0u);
    if (!enabled || slot >= 4u) {
        return 1.0;
    }
    let light_clip = u_scene.shadow_view_projs[slot] * vec4<f32>(world_pos, 1.0);
    let inv_w = select(1.0, 1.0 / light_clip.w, abs(light_clip.w) > 1e-6);
    let ndc = light_clip.xyz * inv_w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let in_bounds = uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    if (!in_bounds) {
        return 1.0;
    }
    let slope = clamp(1.0 - max(n_dot_l, 0.0), 0.0, 1.0);
    let bias = max(shadow_bias_for_slot(slot), 0.0025) + slope * 0.005;
    let depth = clamp(ndc.z - bias, 0.0, 1.0);
    let texel = u_scene.shadow_params.z;

    var sum = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let sample_uv = clamp(uv + vec2<f32>(f32(dx), f32(dy)) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
            sum = sum + textureSampleCompareLevel(shadow_maps_2d, shadow_sampler, sample_uv, i32(slot), depth);
        }
    }
    return sum / 9.0;
}

fn sample_point_shadow_pcf(pslot: u32, light_pos: vec3<f32>, world_pos: vec3<f32>, n_dot_l: f32) -> f32 {
    let enabled = ((u_obj.flags.x & 16u) != 0u);
    if (!enabled || pslot >= 2u) {
        return 1.0;
    }
    let d = world_pos - light_pos;
    let ad = abs(d);
    let params = u_scene.point_shadow_params[pslot];
    let near = params.x;
    let far = params.y;
    let slope = clamp(1.0 - max(n_dot_l, 0.0), 0.0, 1.0);
    let bias = max(params.z, 0.0025) + slope * 0.005;
    let texel = params.w;

    var face: i32 = 0;
    var vx: f32 = 0.0;
    var vy: f32 = 0.0;
    var z_fwd: f32 = 1.0;

    if (ad.x >= ad.y && ad.x >= ad.z) {
        if (d.x >= 0.0) {
            face = 0; // +X: s=+Z, u=+Y
            vx = d.z;
            vy = d.y;
            z_fwd = d.x;
        } else {
            face = 1; // -X: s=-Z, u=+Y
            vx = -d.z;
            vy = d.y;
            z_fwd = -d.x;
        }
    } else if (ad.y >= ad.x && ad.y >= ad.z) {
        if (d.y >= 0.0) {
            face = 2; // +Y: s=+X, u=+Z
            vx = d.x;
            vy = d.z;
            z_fwd = d.y;
        } else {
            face = 3; // -Y: s=+X, u=-Z
            vx = d.x;
            vy = -d.z;
            z_fwd = -d.y;
        }
    } else {
        if (d.z >= 0.0) {
            face = 4; // +Z: s=-X, u=+Y
            vx = -d.x;
            vy = d.y;
            z_fwd = d.z;
        } else {
            face = 5; // -Z: s=+X, u=+Y
            vx = d.x;
            vy = d.y;
            z_fwd = -d.z;
        }
    }

    if (z_fwd <= near || z_fwd >= far) {
        return 1.0;
    }

    let ndc_x = vx / z_fwd;
    let ndc_y = vy / z_fwd;
    let uv = vec2<f32>(ndc_x * 0.5 + 0.5, 0.5 - ndc_y * 0.5);
    let ndc_z = (far * (z_fwd - near)) / (z_fwd * (far - near));
    let depth = clamp(ndc_z - bias, 0.0, 1.0);
    let layer = i32(pslot) * 6 + face;

    var sum = 0.0;
    for (var dy: i32 = -1; dy <= 1; dy = dy + 1) {
        for (var dx: i32 = -1; dx <= 1; dx = dx + 1) {
            let sample_uv = clamp(uv + vec2<f32>(f32(dx), f32(dy)) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
            sum = sum + textureSampleCompareLevel(point_shadow_maps, shadow_sampler, sample_uv, layer, depth);
        }
    }
    return sum / 9.0;
}

// Three.js r91 F_Schlick (spherical Gaussian approximation)
fn fresnel_schlick_three(specular_color: vec3<f32>, dot_lh: f32) -> vec3<f32> {
    let fresnel = exp2((-5.55473 * dot_lh - 6.98316) * dot_lh);
    return (vec3<f32>(1.0) - specular_color) * fresnel + specular_color;
}

// Three.js r91 G_GGX_SmithCorrelated (includes 1 / (4 * dotNL * dotNV))
fn g_ggx_smith_correlated(alpha: f32, dot_nl: f32, dot_nv: f32) -> f32 {
    let a2 = alpha * alpha;
    let gv = dot_nl * sqrt(a2 + (1.0 - a2) * dot_nv * dot_nv);
    let gl = dot_nv * sqrt(a2 + (1.0 - a2) * dot_nl * dot_nl);
    return 0.5 / max(gv + gl, 1e-6);
}

// Three.js r91 D_GGX
fn d_ggx(alpha: f32, dot_nh: f32) -> f32 {
    let a2 = alpha * alpha;
    let denom = dot_nh * dot_nh * (a2 - 1.0) + 1.0;
    return RECIPROCAL_PI * a2 / max(denom * denom, 1e-6);
}

// Three.js r91 BRDF_Specular_GGX_Environment
fn brdf_specular_ggx_env(dot_nv: f32, specular_color: vec3<f32>, roughness: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * dot_nv)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return specular_color * ab.x + vec3<f32>(ab.y);
}

fn srgb_to_linear_ch(c: f32) -> f32 {
    let x = max(c, 0.0);
    if (x <= 0.04045) {
        return x / 12.92;
    }
    return pow((x + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_to_linear_ch(c.r),
        srgb_to_linear_ch(c.g),
        srgb_to_linear_ch(c.b),
    );
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    if (x <= 0.0031308) {
        return x * 12.92;
    }
    return 1.055 * pow(x, 1.0 / 2.4) - 0.055;
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        linear_to_srgb_ch(c.r),
        linear_to_srgb_ch(c.g),
        linear_to_srgb_ch(c.b),
    );
}


// Linearly Transformed Cosine rectangular-light evaluation, ported from
// Three.js r91 / Heitz-Dupuy-Hill-Neubelt. The LUT x coordinate uses
// sqrt(roughness), matching the r91 tables bundled by Zoidium.
fn ltc_uv(n: vec3<f32>, v: vec3<f32>, roughness: f32) -> vec2<f32> {
    let lut_scale = 63.0 / 64.0;
    let lut_bias = 0.5 / 64.0;
    let theta = acos(clamp(dot(n, v), -1.0, 1.0));
    return vec2<f32>(
        sqrt(clamp(roughness, 0.0, 1.0)),
        clamp(theta / (0.5 * PI), 0.0, 1.0),
    ) * lut_scale + vec2<f32>(lut_bias, lut_bias);
}

fn ltc_clipped_sphere_form_factor(f: vec3<f32>) -> f32 {
    let l = length(f);
    return max((l * l + f.z) / (l + 1.0), 0.0);
}

fn ltc_edge_vector_form_factor(v1: vec3<f32>, v2: vec3<f32>) -> vec3<f32> {
    let x = dot(v1, v2);
    let y = abs(x);
    let a = 0.86267 + (0.49788 + 0.01436 * y) * y;
    let b = 3.45068 + (4.18814 + y) * y;
    let vv = a / b;
    let theta_sintheta = select(
        0.5 * inverseSqrt(max(1.0 - x * x, 1e-7)) - vv,
        vv,
        x > 0.0,
    );
    return cross(v1, v2) * theta_sintheta;
}

fn ltc_evaluate(
    n: vec3<f32>,
    v: vec3<f32>,
    p: vec3<f32>,
    m_inv: mat3x3<f32>,
    r0: vec3<f32>,
    r1: vec3<f32>,
    r2: vec3<f32>,
    r3: vec3<f32>,
) -> f32 {
    // Bail on the emitting plane's back side; rectCoords are counterclockwise.
    let light_normal = cross(r1 - r0, r3 - r0);
    if (dot(light_normal, p - r0) < 0.0) {
        return 0.0;
    }

    var t1 = v - n * dot(v, n);
    if (dot(t1, t1) < 1e-8) {
        let tangent_seed = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
        t1 = cross(tangent_seed, n);
    }
    t1 = normalize(t1);
    let t2 = -cross(n, t1);
    let basis = mat3x3<f32>(t1, t2, n);
    let mat = m_inv * transpose(basis);

    var c0 = normalize(mat * (r0 - p));
    var c1 = normalize(mat * (r1 - p));
    var c2 = normalize(mat * (r2 - p));
    var c3 = normalize(mat * (r3 - p));

    var vector_form_factor = vec3<f32>(0.0);
    vector_form_factor = vector_form_factor + ltc_edge_vector_form_factor(c0, c1);
    vector_form_factor = vector_form_factor + ltc_edge_vector_form_factor(c1, c2);
    vector_form_factor = vector_form_factor + ltc_edge_vector_form_factor(c2, c3);
    vector_form_factor = vector_form_factor + ltc_edge_vector_form_factor(c3, c0);
    return ltc_clipped_sphere_form_factor(vector_form_factor);
}

fn ltc_identity() -> mat3x3<f32> {
    return mat3x3<f32>(
        vec3<f32>(1.0, 0.0, 0.0),
        vec3<f32>(0.0, 1.0, 0.0),
        vec3<f32>(0.0, 0.0, 1.0),
    );
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let len = length(v);
    return select(fallback, v / len, len > 1e-6);
}

fn eval_fallback_matcap(vn: vec3<f32>) -> vec3<f32> {
    // Smooth analytical studio clay sphere shading calibrated so front-facing
    // view normal (0, 0, 1) evaluates to ~0.50 while curved geometry shows full
    // key diffuse, hemisphere fill, specular highlight, and grazing rim.
    let l_key = normalize(vec3<f32>(-0.55, 0.68, 0.48));
    let h_key = normalize(l_key + vec3<f32>(0.0, 0.0, 1.0));
    let diff_key = max(dot(vn, l_key), 0.0);
    let hemi = vn.y * 0.5 + 0.5;
    let spec = pow(max(dot(vn, h_key), 0.0), 32.0) * 0.35;
    let rim = pow(1.0 - max(vn.z, 0.0), 3.0) * 0.22;
    let shade = clamp(0.08 + 0.55 * diff_key + 0.305 * hemi + spec + rim, 0.0, 1.0);
    return vec3<f32>(shade);
}

@fragment
fn fs_main(fin: VertexOut, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let uv_projection = u_obj.flags.w & 255u;
    let ramp_source = (u_obj.flags.w >> 8u) & 255u;
    let base_uv = project_uv(fin.uv, fin.local_pos, fin.local_normal, uv_projection);
    let uv = transform_uv(base_uv);
    // Flip V: zc-scene meshes emit OpenGL bottom-up UVs (v=0 bottom, v=1 top),
    // while images upload top-down (v=0 top).
    let sample_uv = vec2<f32>(uv.x, 1.0 - uv.y);

    // Unconditional texture & derivative evaluation for uniform control flow.
    // OpenGL bottom-up `uv` is used for cotangent derivatives so the bitangent aligns with +Y.
    let albedo_sample = textureSample(albedo_tex, mat_sampler, sample_uv);
    let normal_sample = textureSample(normal_tex, mat_sampler, sample_uv);
    let emissive_sample = textureSample(emissive_tex, mat_sampler, sample_uv);
    let roughness_sample = textureSample(roughness_tex, mat_sampler, sample_uv);
    let metalness_sample = textureSample(metalness_tex, mat_sampler, sample_uv);
    let alpha_sample = textureSample(alpha_tex, mat_sampler, sample_uv);
    let ao_sample = textureSample(ao_tex, mat_sampler, sample_uv);
    let dpdx_pos = dpdx(fin.world_pos);
    let dpdy_pos = dpdy(fin.world_pos);
    let dpdx_uv = dpdx(uv);
    let dpdy_uv = dpdy(uv);
    let local_fw = length(fwidth(fin.local_pos));

    let has_albedo = (u_obj.flags.x & 1u) != 0u;
    let has_normal = (u_obj.flags.x & 2u) != 0u;
    let has_matcap = (u_obj.flags.x & 4u) != 0u;
    let flat_shading = (u_obj.flags.x & 8u) != 0u;
    let neg_scale = (u_obj.flags.x & 32u) != 0u;
    let has_emissive_map = (u_obj.flags.x & 64u) != 0u;
    let has_roughness_map = (u_obj.flags.x & 128u) != 0u;
    let has_metalness_map = (u_obj.flags.x & 256u) != 0u;
    let has_alpha_map = (u_obj.flags.x & 512u) != 0u;
    let has_env_map = (u_obj.flags.x & 1024u) != 0u;
    let albedo_premul = (u_obj.flags.x & 2048u) != 0u;
    let use_vertex_color = (u_obj.flags.x & 4096u) != 0u;
    let has_ao_map = (u_obj.flags.x & 8192u) != 0u;
    let ao_enabled = (u_obj.flags.x & 16384u) != 0u;
    let cel_enabled = (u_obj.flags.x & 32768u) != 0u;
    let fresnel_enabled = (u_obj.flags.x & 65536u) != 0u;
    let ramp_enabled = (u_obj.flags.x & 131072u) != 0u;
    let bump_noise_enabled = (u_obj.flags.x & 262144u) != 0u;
    let reflection_enabled = (u_obj.flags.x & 524288u) != 0u;
    let shading_mode = u_obj.flags.y;
    let slot_filter = u_obj.flags.z;

    let albedo_unpremul = select(
        vec3<f32>(0.0),
        albedo_sample.rgb / max(albedo_sample.a, 1e-6),
        albedo_sample.a > 1e-6,
    );
    let albedo_tex_rgb = select(albedo_sample.rgb, albedo_unpremul, albedo_premul);
    let albedo_straight = select(vec3<f32>(1.0), albedo_tex_rgb, has_albedo);
    let tex_alpha = select(1.0, albedo_sample.a, has_albedo);
    let alpha_map_factor = select(1.0, alpha_sample.g, has_alpha_map);
    let vcol_rgb = select(vec3<f32>(1.0), fin.color.rgb, use_vertex_color);
    let vcol_a = select(1.0, fin.color.a, use_vertex_color);
    var albedo = u_obj.base_color_opacity.rgb * albedo_straight * vcol_rgb;
    let final_alpha = clamp(u_obj.base_color_opacity.w * tex_alpha * alpha_map_factor * vcol_a, 0.0, 1.0);

    var n = safe_normalize(fin.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let effective_front = select(is_front, !is_front, neg_scale);
    let face_dir = select(-1.0, 1.0, effective_front);
    if (!effective_front) {
        n = -n;
    }
    // WebGPU framebuffer Y increases downward, so cross(dpdy_pos, dpdx_pos) points toward the camera.
    let flat_cross = cross(dpdy_pos, dpdx_pos);
    let flat_n = safe_normalize(flat_cross, n);
    n = select(n, flat_n, flat_shading);

    // Three.js perturbNormal2Arb with shared invmax (preserves anisotropic UV ratio)
    // and face_dir sign on normal_scale.
    if (has_normal) {
        let det = dpdx_uv.x * dpdy_uv.y - dpdx_uv.y * dpdy_uv.x;
        let det_sign = select(-1.0, 1.0, det >= 0.0);
        let s_vec = (dpdx_pos * dpdy_uv.y - dpdy_pos * dpdx_uv.y) * det_sign;
        let t_vec = (-dpdx_pos * dpdy_uv.x + dpdy_pos * dpdx_uv.x) * det_sign;
        let max_len2 = max(dot(s_vec, s_vec), dot(t_vec, t_vec));
        if (abs(det) > 1e-8 && max_len2 > 1e-12) {
            let invmax = inverseSqrt(max_len2);
            let s_n = s_vec * invmax;
            let t_n = t_vec * invmax;
            let ns = u_obj.pbr_params.w * face_dir;
            let map_n = (normal_sample.xyz * 2.0 - vec3<f32>(1.0)) * vec3<f32>(ns, ns, 1.0);
            n = safe_normalize(s_n * map_n.x + t_n * map_n.y + n * map_n.z, n);
        }
    }

    // Material+ 3D procedural gradient-noise normal perturbation with Nyquist anti-aliasing
    // and normalized derivative scaling so high scales/strengths yield smooth bump relief
    // instead of blown-out specular static.
    if (bump_noise_enabled) {
        let b_scale = u_obj.extra_params.z;
        let b_strength = u_obj.extra_params.y;
        let freq = b_scale * 0.125;
        let p_noise = fin.local_pos * freq;
        let fw1 = local_fw * freq;
        // Material+ Bump MIP Falloff (flag bit 20, default on): fade noise octaves out with
        // pixel footprint. With falloff off the full-frequency noise persists into the distance.
        let mip_falloff = (u_obj.flags.x & 1048576u) != 0u;
        let aa1 = select(1.0, 1.0 - smoothstep(0.35, 1.25, fw1), mip_falloff);
        let aa2 = select(1.0, 1.0 - smoothstep(0.35, 1.25, fw1 * 2.03), mip_falloff);
        let nd1 = noise3d_deriv(p_noise);
        let nd2 = noise3d_deriv(p_noise * 2.03 + vec3<f32>(17.3, 9.2, 5.7));
        let grad_local = nd1.yzw * (0.35 * aa1) + nd2.yzw * (0.175 * aa2);
        let grad_world = (u_obj.normal_matrix * vec4<f32>(grad_local, 0.0)).xyz;
        let surf_grad = grad_world - n * dot(grad_world, n);
        let sg_len = length(surf_grad);
        let clamped_sg = select(surf_grad, surf_grad * (1.5 / sg_len), sg_len > 1.5);
        n = safe_normalize(n - clamped_sg * b_strength, n);
    }

    // View-space spherical Matcap projection matching Zoidium `matcap.frag.glsl:14-20`.
    let view_pos = (u_scene.view * vec4<f32>(fin.world_pos, 1.0)).xyz;
    let view_dir_vs = safe_normalize(-view_pos, vec3<f32>(0.0, 0.0, 1.0));
    let view_n = safe_normalize((u_scene.view * vec4<f32>(n, 0.0)).xyz, vec3<f32>(0.0, 0.0, 1.0));
    let mc_x = safe_normalize(vec3<f32>(view_dir_vs.z, 0.0, -view_dir_vs.x), vec3<f32>(1.0, 0.0, 0.0));
    let mc_y = cross(view_dir_vs, mc_x);
    let mc_uv_gl = clamp(
        vec2<f32>(dot(mc_x, view_n), dot(mc_y, view_n)) * 0.495 + vec2<f32>(0.5),
        vec2<f32>(0.001),
        vec2<f32>(0.999),
    );
    let matcap_sample = textureSample(matcap_tex, clamp_sampler, vec2<f32>(mc_uv_gl.x, 1.0 - mc_uv_gl.y));

    // Equirectangular environment reflection lookup (unconditional for uniform control flow).
    let v_dir = safe_normalize(u_scene.camera_pos_light_count.xyz - fin.world_pos, vec3<f32>(0.0, 0.0, 1.0));
    let refl_raw = safe_normalize(reflect(-v_dir, n), n);
    let env_rot = u_obj.extra_params.w;
    let er_c = cos(env_rot);
    let er_s = sin(env_rot);
    let refl_dir = vec3<f32>(
        er_c * refl_raw.x - er_s * refl_raw.z,
        refl_raw.y,
        er_s * refl_raw.x + er_c * refl_raw.z,
    );
    let env_u = atan2(refl_dir.z, refl_dir.x) * RECIPROCAL_PI2 + 0.5;
    let env_v = 1.0 - (asin(clamp(refl_dir.y, -1.0, 1.0)) * RECIPROCAL_PI + 0.5);

    // Per-face material_slot filter and alpha test cutoff (strictly after all textureSample/derivative calls).
    if (slot_filter != 0xffffffffu && fin.material_slot != slot_filter) {
        discard;
    }
    let alpha_test = u_obj.extra_params.x;
    if (alpha_test > 0.0 && final_alpha < alpha_test) {
        discard;
    }

    // Material+ inline 4-stop Color Ramp (pre-lighting for non-luminance sources or unlit modes;
    // luminance mode `ramp_source == 0` on lit shaders evaluates post-lighting on shaded luminance).
    let post_lit_ramp = ramp_enabled && ramp_source == 0u && shading_mode != 0u && shading_mode != 4u;
    if (ramp_enabled && !post_lit_ramp) {
        var ramp_t = clamp(dot(albedo, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0);
        if (ramp_source == 1u) {
            ramp_t = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
        } else if (ramp_source == 2u) {
            ramp_t = clamp(1.0 - max(dot(n, v_dir), 0.0), 0.0, 1.0);
        } else if (ramp_source == 3u) {
            ramp_t = clamp(uv.x, 0.0, 1.0);
        } else if (ramp_source == 4u) {
            ramp_t = clamp(uv.y, 0.0, 1.0);
        }
        let ramp_col = evaluate_ramp_4(ramp_t);
        albedo = mix(albedo, ramp_col, clamp(u_obj.fresnel_ramp_proj.y, 0.0, 1.0));
    }

    // Material+ Fresnel Rim tinting matching Zoidium `surface-shader.js:155-159`.
    if (fresnel_enabled) {
        let fresnel_base = clamp(1.0 - max(dot(n, v_dir), 0.0), 0.0, 1.0);
        let fresnel_w = clamp(
            pow(fresnel_base, max(u_obj.fresnel_color_power.w, 0.01)) * u_obj.fresnel_ramp_proj.x,
            0.0,
            1.0,
        );
        albedo = mix(albedo, u_obj.fresnel_color_power.rgb, fresnel_w);
    }

    let emissive_map_rgb = select(vec3<f32>(1.0), emissive_sample.rgb, has_emissive_map);
    let emissive_raw = u_obj.emissive_intensity.rgb * u_obj.emissive_intensity.w * emissive_map_rgb;

    if (shading_mode == 0u) {
        // Basic / Unlit (verbatim sRGB)
        let rgb = clamp(albedo + emissive_raw, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(rgb * final_alpha, final_alpha);
    }

    if (shading_mode == 4u) {
        // Matcap: smooth analytical studio clay fallback when no texture is bound.
        let fallback_mc = vec4<f32>(eval_fallback_matcap(view_n), 1.0);
        let mc = select(fallback_mc, matcap_sample, has_matcap);
        let mc_alpha = clamp(mc.a * u_obj.base_color_opacity.w * alpha_map_factor * vcol_a, 0.0, 1.0);
        let rgb = clamp(u_obj.base_color_opacity.rgb * vcol_rgb * mc.rgb + emissive_raw, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(rgb * mc_alpha, mc_alpha);
    }

    // Three.js r91 evaluates lit materials directly in sRGB when gammaInput/gammaOutput are false.
    // Opt-in linear lighting is supported via `u_scene.shadow_params.w > 0.5`.
    let use_linear = u_scene.shadow_params.w > 0.5;
    let albedo_c = select(albedo, srgb_to_linear(albedo), use_linear);
    let emissive_c = select(emissive_raw, srgb_to_linear(emissive_raw), use_linear);
    let specular_c = select(u_obj.specular_refl.rgb, srgb_to_linear(u_obj.specular_refl.rgb), use_linear);

    let n_dot_v = max(dot(n, v_dir), 1e-4);
    let roughness = clamp(u_obj.pbr_params.x * select(1.0, roughness_sample.g, has_roughness_map), 0.04, 1.0);
    let metalness = clamp(u_obj.pbr_params.y * select(1.0, metalness_sample.b, has_metalness_map), 0.0, 1.0);
    let shininess = u_obj.pbr_params.z;

    let diffuse_albedo = select(albedo_c, albedo_c * (1.0 - metalness), shading_mode == 1u);
    let f0 = mix(vec3<f32>(0.04), albedo_c, metalness);

    var direct_diff_acc = vec3<f32>(0.0);
    var indirect_diff_acc = vec3<f32>(0.0);
    var direct_spec_acc = vec3<f32>(0.0);
    var indirect_spec_acc = vec3<f32>(0.0);
    var direct_metal_irradiance_acc = vec3<f32>(0.0);
    let light_count = u32(clamp(u_scene.camera_pos_light_count.w, 0.0, 8.0));

    for (var i: u32 = 0u; i < light_count; i = i + 1u) {
        let light = u_scene.lights[i];
        let kind = u32(light.ground_kind.w + 0.5);
        let base_light_rgb = select(light.color_intensity.rgb, srgb_to_linear(light.color_intensity.rgb), use_linear);
        let l_color = base_light_rgb * light.color_intensity.w;

        if (kind == 5u) {
            // Ambient: Three.js multiplies ambient by PI, cancelled by BRDF_Diffuse_Lambert (1/PI).
            indirect_diff_acc = indirect_diff_acc + diffuse_albedo * l_color;
            continue;
        }
        if (kind == 4u) {
            // Hemisphere: uses normalize(light.position) as sky direction per Three.js r91.
            let hemi_dir = safe_normalize(light.position_distance.xyz, vec3<f32>(0.0, 1.0, 0.0));
            let hemi_t = dot(n, hemi_dir) * 0.5 + 0.5;
            let ground_rgb = select(light.ground_kind.rgb, srgb_to_linear(light.ground_kind.rgb), use_linear);
            let hemi_col = mix(ground_rgb, base_light_rgb, hemi_t) * light.color_intensity.w;
            indirect_diff_acc = indirect_diff_acc + diffuse_albedo * hemi_col;
            continue;
        }

        var l_dir = vec3<f32>(0.0, 1.0, 0.0);
        var spec_l_dir = vec3<f32>(0.0, 1.0, 0.0);
        var area_alpha_boost = 0.0;
        var area_spec_norm = 1.0;
        var atten = 1.0;
        var vis = 1.0;
        let shadow_slot = light.cos_inner_decay_penumbra.w;

        if (kind == 6u || kind == 8u) {
            // Rectangular Area / Portal Light: exact Linearly Transformed Cosine
            // integration over the oriented rectangle. Portal lights use the same
            // emitter integral as Zoidium; their sky/sun color is resolved upstream.
            let light_pos = light.position_distance.xyz;
            let n_l = safe_normalize(light.direction_cos_outer.xyz, vec3<f32>(0.0, -1.0, 0.0));
            let u_raw = light.ground_kind.xyz;
            let u_ortho = u_raw - n_l * dot(u_raw, n_l);
            let u_l = safe_normalize(u_ortho, vec3<f32>(1.0, 0.0, 0.0));
            let v_l = safe_normalize(cross(n_l, u_l), vec3<f32>(0.0, 1.0, 0.0));
            let hw = max(light.direction_cos_outer.w, 0.05);
            let hh = max(light.cos_inner_decay_penumbra.x, 0.05);
            let half_width = u_l * hw;
            let half_height = v_l * hh;

            // Counterclockwise rectangle, identical to Three.js r91.
            let r0 = light_pos - half_width - half_height;
            let r1 = light_pos + half_width - half_height;
            let r2 = light_pos + half_width + half_height;
            let r3 = light_pos - half_width + half_height;

            var rect_vis = 1.0;
            let center_dir = safe_normalize(light_pos - fin.world_pos, n_l);
            let n_dot_center = max(dot(n, center_dir), 0.0);
            if (n_dot_center > 0.0 && shadow_slot >= 0.0 && shadow_slot < 4.0) {
                rect_vis = sample_shadow_2d_pcf(u32(shadow_slot + 0.5), fin.world_pos, n_dot_center);
            }
            if (rect_vis <= 0.0) {
                continue;
            }

            let diffuse_ltc = ltc_evaluate(n, v_dir, fin.world_pos, ltc_identity(), r0, r1, r2, r3);
            if (diffuse_ltc > 0.0) {
                direct_diff_acc = direct_diff_acc + l_color * diffuse_albedo * (diffuse_ltc * rect_vis);
                direct_metal_irradiance_acc = direct_metal_irradiance_acc + l_color * (diffuse_ltc * rect_vis);
            }

            if (shading_mode == 1u || shading_mode == 2u) {
                let uv = ltc_uv(n, v_dir, roughness);
                // Explicit level: implicit derivatives inside the light loop make
                // the DX12 compiler unroll the whole loop.
                let t1 = textureSampleLevel(ltc1_tex, ltc_sampler, uv, 0.0);
                let t2 = textureSampleLevel(ltc2_tex, ltc_sampler, uv, 0.0);
                let m_inv = mat3x3<f32>(
                    vec3<f32>(t1.x, 0.0, t1.y),
                    vec3<f32>(0.0, 1.0, 0.0),
                    vec3<f32>(t1.z, 0.0, t1.w),
                );
                let specular_ltc = ltc_evaluate(n, v_dir, fin.world_pos, m_inv, r0, r1, r2, r3);
                let specular_color = select(specular_c, f0, shading_mode == 1u);
                // LTC Fresnel approximation by Stephen Hill.
                let fresnel = specular_color * t2.x + (vec3<f32>(1.0) - specular_color) * t2.y;
                direct_spec_acc = direct_spec_acc + l_color * fresnel * (specular_ltc * rect_vis);
            }
            continue;
        } else if (kind == 7u) {
            // IES Photometric Light: sample the light's 128x64 slice of the shared
            // photometric atlas. This is Zoidium's angular mapping exactly: vertical
            // is the angle away from the beam forward axis, horizontal is measured
            // around a deterministic up/right frame and wraps over 360 degrees.
            let to_light = light.position_distance.xyz - fin.world_pos;
            let dist = max(length(to_light), 1e-4);
            l_dir = to_light / dist;
            spec_l_dir = l_dir;

            let cutoff_dist = light.position_distance.w;
            let decay = max(light.cos_inner_decay_penumbra.y, 0.0);
            if (cutoff_dist > 0.0 && decay > 0.0) {
                let ratio = clamp(1.0 - dist / cutoff_dist, 0.0, 1.0);
                atten = select(pow(ratio, decay), 0.0, ratio <= 0.0);
            }

            let ies_fwd = safe_normalize(light.direction_cos_outer.xyz, vec3<f32>(0.0, -1.0, 0.0));
            let ray = -l_dir;
            var up = vec3<f32>(0.0, 1.0, 0.0);
            if (abs(ies_fwd.y) > 0.99) {
                up = vec3<f32>(0.0, 0.0, 1.0);
            }
            let right = safe_normalize(cross(ies_fwd, up), vec3<f32>(1.0, 0.0, 0.0));
            up = safe_normalize(cross(right, ies_fwd), vec3<f32>(0.0, 1.0, 0.0));
            let vertical = acos(clamp(dot(ray, ies_fwd), -1.0, 1.0)) / PI;
            let horizontal = fract(atan2(dot(ray, up), dot(ray, right)) * RECIPROCAL_PI2 + 1.0);
            let slot = clamp(light.cos_inner_decay_penumbra.x, 0.0, 7.0);
            let ies_uv = vec2<f32>(
                (vertical * 127.0 + 0.5) / 128.0,
                (slot * 64.0 + horizontal * 63.0 + 0.5) / IES_ATLAS_ROWS,
            );
            let candela = textureSampleLevel(ies_atlas, ies_sampler, ies_uv, 0.0).r;
            atten = atten * candela;
            if (atten <= 0.0) {
                continue;
            }

            let n_dot_l_sh = max(dot(n, l_dir), 0.0);
            if (n_dot_l_sh > 0.0 && shadow_slot >= 0.0 && shadow_slot < 4.0) {
                vis = sample_shadow_2d_pcf(u32(shadow_slot + 0.5), fin.world_pos, n_dot_l_sh);
            }
        } else if (kind == 3u) {
            // Directional: rays travel along direction_cos_outer.xyz
            l_dir = safe_normalize(-light.direction_cos_outer.xyz, vec3<f32>(0.0, 1.0, 0.0));
            spec_l_dir = l_dir;
            let n_dot_l_sh = max(dot(n, l_dir), 0.0);
            if (n_dot_l_sh > 0.0 && shadow_slot >= 0.0 && shadow_slot < 4.0) {
                vis = sample_shadow_2d_pcf(u32(shadow_slot + 0.5), fin.world_pos, n_dot_l_sh);
            }
        } else {
            let to_light = light.position_distance.xyz - fin.world_pos;
            let dist = max(length(to_light), 1e-4);
            l_dir = to_light / dist;
            spec_l_dir = l_dir;

            // Three.js r91 punctualLightIntensityToIrradianceFactor:
            // when cutoff_dist == 0.0, decay is forced to 0 -> atten = 1.0 (no distance falloff).
            let cutoff_dist = light.position_distance.w;
            let decay = max(light.cos_inner_decay_penumbra.y, 0.0);
            if (cutoff_dist > 0.0 && decay > 0.0) {
                let ratio = clamp(1.0 - dist / cutoff_dist, 0.0, 1.0);
                atten = select(pow(ratio, decay), 0.0, ratio <= 0.0);
            }

            let n_dot_l_sh = max(dot(n, l_dir), 0.0);
            if (kind == 1u) {
                // Spot cone with strict outer cutoff and penumbra smoothstep falloff (Three.js r91).
                let spot_dir = safe_normalize(light.direction_cos_outer.xyz, vec3<f32>(0.0, -1.0, 0.0));
                let theta = dot(-l_dir, spot_dir);
                let cos_outer = light.direction_cos_outer.w;
                let cos_inner = light.cos_inner_decay_penumbra.x;
                if (theta <= cos_outer) {
                    atten = 0.0;
                } else {
                    let cone = select(
                        1.0,
                        smoothstep(cos_outer, cos_inner, theta),
                        cos_inner > cos_outer + 1e-5,
                    );
                    atten = atten * cone;
                }
                if (atten <= 0.0) {
                    continue;
                }
                if (n_dot_l_sh > 0.0 && shadow_slot >= 0.0 && shadow_slot < 4.0) {
                    vis = sample_shadow_2d_pcf(u32(shadow_slot + 0.5), fin.world_pos, n_dot_l_sh);
                }
            } else if (kind == 2u) {
                if (n_dot_l_sh > 0.0 && shadow_slot >= 100.0 && shadow_slot < 102.0) {
                    vis = sample_point_shadow_pcf(u32(shadow_slot - 100.0 + 0.5), light.position_distance.xyz, fin.world_pos, n_dot_l_sh);
                }
            }
        }

        let n_dot_l = max(dot(n, l_dir), 0.0);
        if (n_dot_l <= 0.0 || atten <= 0.0) {
            continue;
        }
        let h_dir = safe_normalize(v_dir + spec_l_dir, n);
        let n_dot_h = max(dot(n, h_dir), 0.0);
        let l_dot_h = max(dot(spec_l_dir, h_dir), 0.0);

        // Three.js r91 legacy light mode (`#ifndef PHYSICALLY_CORRECT_LIGHTS`): irradiance = dotNL * lightColor * PI.
        let irradiance = l_color * atten * vis * n_dot_l * PI;

        if (shading_mode == 1u) {
            // Standard Metallic-Roughness PBR (Three.js r91 RE_Direct_Physical)
            let alpha = clamp(roughness * roughness + area_alpha_boost, 0.04, 1.0);
            let f = fresnel_schlick_three(f0, l_dot_h);
            let g = g_ggx_smith_correlated(alpha, n_dot_l, n_dot_v);
            let d = d_ggx(alpha, n_dot_h);
            direct_spec_acc = direct_spec_acc + irradiance * (f * g * d * area_spec_norm);
            direct_diff_acc = direct_diff_acc + irradiance * (RECIPROCAL_PI * diffuse_albedo);
            direct_metal_irradiance_acc = direct_metal_irradiance_acc + l_color * (atten * vis * n_dot_l);
        } else if (shading_mode == 2u) {
            // Blinn-Phong (Three.js r91 RE_Direct_BlinnPhong + BRDF_Specular_BlinnPhong)
            direct_diff_acc = direct_diff_acc + irradiance * (RECIPROCAL_PI * diffuse_albedo);
            let f = fresnel_schlick_three(specular_c, l_dot_h);
            let d_bp = RECIPROCAL_PI * (shininess * 0.5 + 1.0) * pow(n_dot_h, shininess);
            direct_spec_acc = direct_spec_acc + irradiance * (f * 0.25 * d_bp * area_spec_norm);
        } else {
            // Lambert
            direct_diff_acc = direct_diff_acc + irradiance * (RECIPROCAL_PI * diffuse_albedo);
        }
    }

    // Environment-map IBL reflection for StandardPbr: uses equirectangular env_tex when bound
    // (explicit env map or dynamically captured reflection-only / both scene cubemap),
    // procedural hemisphere sky/ground gradient when `reflection_enabled == true` with no env_tex,
    // or strictly direct-irradiance-weighted metallic multi-scatter so areas outside spot cones,
    // in shadow, or facing away from lights stay completely dark (no fake omnidirectional skybox).
    if (shading_mode == 1u && (has_env_map || reflection_enabled)) {
        var env_rgb = vec3<f32>(0.0);
        if (has_env_map) {
            let blur_r = roughness * roughness * 0.045;
            let e0 = textureSampleLevel(env_tex, clamp_sampler, vec2<f32>(fract(env_u), clamp(env_v, 0.002, 0.998)), 0.0).rgb;
            let e1 = textureSampleLevel(env_tex, clamp_sampler, vec2<f32>(fract(env_u + blur_r), clamp(env_v, 0.002, 0.998)), 0.0).rgb;
            let e2 = textureSampleLevel(env_tex, clamp_sampler, vec2<f32>(fract(env_u - blur_r), clamp(env_v, 0.002, 0.998)), 0.0).rgb;
            let e3 = textureSampleLevel(env_tex, clamp_sampler, vec2<f32>(fract(env_u), clamp(env_v + blur_r, 0.002, 0.998)), 0.0).rgb;
            let e4 = textureSampleLevel(env_tex, clamp_sampler, vec2<f32>(fract(env_u), clamp(env_v - blur_r, 0.002, 0.998)), 0.0).rgb;
            let env_raw = select(e0, (e0 * 2.0 + e1 + e2 + e3 + e4) * (1.0 / 6.0), blur_r > 0.002);
            env_rgb = select(env_raw, srgb_to_linear(env_raw), use_linear);
        } else {
            let h_t = smoothstep(0.0, 1.0, clamp(refl_dir.y * 0.5 + 0.5, 0.0, 1.0));
            let top_c = select(u_obj.env_color_top.rgb, srgb_to_linear(u_obj.env_color_top.rgb), use_linear);
            let bot_c = select(u_obj.env_color_bottom.rgb, srgb_to_linear(u_obj.env_color_bottom.rgb), use_linear);
            let horizon_band = exp(-abs(refl_dir.y) * mix(6.0, 1.5, roughness)) * 0.25;
            env_rgb = mix(bot_c, top_c, h_t) + top_c * horizon_band;
        }
        let env_brdf = brdf_specular_ggx_env(n_dot_v, f0, roughness);
        indirect_spec_acc = indirect_spec_acc + env_rgb * u_obj.specular_refl.w * env_brdf;
    } else if (shading_mode == 1u && metalness > 0.01) {
        let env_brdf = brdf_specular_ggx_env(n_dot_v, f0, roughness);
        direct_spec_acc = direct_spec_acc + direct_metal_irradiance_acc * (0.30 * metalness) * env_brdf;
    }

    // Material+ Ambient Occlusion modulation matching Zoidium `surface-shader.js:203-222`.
    if (ao_enabled && has_ao_map) {
        let ao_int = clamp(u_obj.ao_color_intensity.w, 0.0, 1.0);
        let ao_dist = max(u_obj.ao_cel_params.x, 0.001);
        let ao_raw = pow(clamp(ao_sample.r, 0.0, 1.0), ao_dist);
        let ao_fac = mix(1.0, ao_raw, ao_int);
        let ao_col_c = select(u_obj.ao_color_intensity.rgb, srgb_to_linear(u_obj.ao_color_intensity.rgb), use_linear);
        indirect_diff_acc = indirect_diff_acc * mix(vec3<f32>(1.0), ao_col_c, ao_int) * ao_fac;
        indirect_spec_acc = indirect_spec_acc * ao_fac;
    }

    // Material+ quantized Cel Shading matching Zoidium `surface-shader.js:224-239`.
    if (cel_enabled) {
        let luma_w = vec3<f32>(0.299, 0.587, 0.114);
        let cel_diff = dot(direct_diff_acc + indirect_diff_acc, luma_w);
        let cel_spec = dot(direct_spec_acc + indirect_spec_acc, luma_w);
        let diff_levels = max(u_obj.ao_cel_params.y, 1.0);
        let spec_levels = max(u_obj.ao_cel_params.w, 1.0);
        let smooth_k = clamp(u_obj.ao_cel_params.z, 0.0, 1.0);
        var diff_q = floor(cel_diff * diff_levels + 0.5) / diff_levels;
        var spec_q = floor(cel_spec * spec_levels + 0.5) / spec_levels;
        diff_q = mix(diff_q, cel_diff, smooth_k);
        spec_q = mix(spec_q, cel_spec, smooth_k);
        let diff_scale = select(1.0, diff_q / max(cel_diff, 1e-4), cel_diff > 1e-4);
        let spec_scale = select(1.0, spec_q / max(cel_spec, 1e-4), cel_spec > 1e-4);
        direct_diff_acc = direct_diff_acc * diff_scale;
        indirect_diff_acc = indirect_diff_acc * diff_scale;
        direct_spec_acc = direct_spec_acc * spec_scale;
        indirect_spec_acc = indirect_spec_acc * spec_scale;
    }

    let lit = emissive_c + direct_diff_acc + indirect_diff_acc + direct_spec_acc + indirect_spec_acc;
    var lit_clamped = clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0));
    let has_emission = u_obj.emissive_intensity.w > 0.0 && any(u_obj.emissive_intensity.rgb > vec3<f32>(0.0));
    let has_light_source = light_count > 0u || has_env_map || reflection_enabled || has_emission;
    if (post_lit_ramp && has_light_source) {
        let shaded_luma = clamp(dot(lit_clamped, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0);
        let ramp_col_raw = evaluate_ramp_4(shaded_luma);
        let ramp_col_c = select(ramp_col_raw, srgb_to_linear(ramp_col_raw), use_linear);
        lit_clamped = mix(lit_clamped, ramp_col_c, clamp(u_obj.fresnel_ramp_proj.y, 0.0, 1.0));
    }
    let rgb = select(lit_clamped, linear_to_srgb(lit_clamped), use_linear);
    return vec4<f32>(rgb * final_alpha, final_alpha);
}
"#;

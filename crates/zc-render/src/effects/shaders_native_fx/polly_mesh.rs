/// Dedicated vertex + fragment WGSL shader for `ccpixelpolly` 3D shattered-polygon mesh rendering.
/// Matches `ccpixelpolly.js` `POLLY_VERT` + `POLLY_FRAG` verbatim.
pub const SHADER_POLLY_MESH_WGSL: &str = r#"
struct PollyUniforms {
    resolution: vec2<f32>,
    time: f32,
    frame: f32,
    mode: u32,
    flags: u32,
    pass_idx: u32,
    extra: u32,
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    p3: vec4<f32>,
    p4: vec4<f32>,
    p5: vec4<f32>,
    p6: vec4<f32>,
    p7: vec4<f32>,
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
    m0: vec4<f32>,
    m1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: PollyUniforms;
@group(0) @binding(1) var s_linear: sampler;
@group(0) @binding(2) var t_diffuse: texture_2d<f32>;
@group(0) @binding(3) var t_aux: texture_2d<f32>;
@group(0) @binding(4) var t_aux2: texture_2d<f32>;
@group(0) @binding(5) var s_repeat: sampler;

struct PollyVsIn {
    @location(0) pos: vec2<f32>,
    @location(1) luv: vec2<f32>,
    @location(2) cuv: vec2<f32>,
    @location(3) shade: f32,
};

struct PollyVsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) v_luv: vec2<f32>,
    @location(1) v_cuv: vec2<f32>,
    @location(2) v_shade: f32,
};

@vertex
fn vs_main(v: PollyVsIn) -> PollyVsOut {
    var out_v: PollyVsOut;
    out_v.clip_pos = vec4<f32>(v.pos.x, v.pos.y, 0.0, 1.0);
    out_v.v_luv = v.luv;
    out_v.v_cuv = v.cuv;
    out_v.v_shade = v.shade;
    return out_v;
}

@fragment
fn fs_main(in_v: PollyVsOut) -> @location(0) vec4<f32> {
    if (in_v.v_luv.x < 0.0 || in_v.v_luv.x > 1.0 || in_v.v_luv.y < 0.0 || in_v.v_luv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    let flat_mode = (u.flags & 1u) != 0u;
    if (flat_mode) {
        if (in_v.v_cuv.x < 0.0 || in_v.v_cuv.x > 1.0 || in_v.v_cuv.y < 0.0 || in_v.v_cuv.y > 1.0) {
            return vec4<f32>(0.0);
        }
        let c = textureSampleLevel(t_diffuse, s_linear, clamp(in_v.v_cuv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
        if (c.a <= 1e-4) {
            return vec4<f32>(0.0);
        }
        let rgb = clamp((c.rgb / c.a) * in_v.v_shade, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(rgb * c.a, c.a);
    }
    let texel = textureSampleLevel(t_diffuse, s_linear, clamp(in_v.v_luv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    return vec4<f32>(clamp(texel.rgb * in_v.v_shade, vec3<f32>(0.0), vec3<f32>(texel.a)), texel.a);
}
"#;

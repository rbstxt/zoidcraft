pub(crate) const CUBE_TO_EQUIRECT_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var face_px: texture_2d<f32>;
@group(0) @binding(1) var face_nx: texture_2d<f32>;
@group(0) @binding(2) var face_py: texture_2d<f32>;
@group(0) @binding(3) var face_ny: texture_2d<f32>;
@group(0) @binding(4) var face_pz: texture_2d<f32>;
@group(0) @binding(5) var face_nz: texture_2d<f32>;
@group(0) @binding(6) var env_sampler: sampler;

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    let clip = p[vid];
    out.pos = vec4<f32>(clip, 0.0, 1.0);
    out.uv = vec2<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
    return out;
}

@fragment
fn fs_main(fin: VsOut) -> @location(0) vec4<f32> {
    let phi = (fin.uv.x - 0.5) * 6.28318530718;
    let theta = (0.5 - fin.uv.y) * 3.14159265359;
    let cos_t = cos(theta);
    let d = vec3<f32>(cos_t * cos(phi), sin(theta), cos_t * sin(phi));
    let ad = abs(d);

    var col = vec3<f32>(0.0);
    if (ad.x >= ad.y && ad.x >= ad.z) {
        if (d.x >= 0.0) {
            let z_fwd = max(d.x, 1e-5);
            let uv = vec2<f32>((d.z / z_fwd) * 0.5 + 0.5, 0.5 - (d.y / z_fwd) * 0.5);
            col = textureSampleLevel(face_px, env_sampler, uv, 0.0).rgb;
        } else {
            let z_fwd = max(-d.x, 1e-5);
            let uv = vec2<f32>((-d.z / z_fwd) * 0.5 + 0.5, 0.5 - (d.y / z_fwd) * 0.5);
            col = textureSampleLevel(face_nx, env_sampler, uv, 0.0).rgb;
        }
    } else if (ad.y >= ad.x && ad.y >= ad.z) {
        if (d.y >= 0.0) {
            let z_fwd = max(d.y, 1e-5);
            let uv = vec2<f32>((d.x / z_fwd) * 0.5 + 0.5, 0.5 - (d.z / z_fwd) * 0.5);
            col = textureSampleLevel(face_py, env_sampler, uv, 0.0).rgb;
        } else {
            let z_fwd = max(-d.y, 1e-5);
            let uv = vec2<f32>((d.x / z_fwd) * 0.5 + 0.5, 0.5 - (-d.z / z_fwd) * 0.5);
            col = textureSampleLevel(face_ny, env_sampler, uv, 0.0).rgb;
        }
    } else {
        if (d.z >= 0.0) {
            let z_fwd = max(d.z, 1e-5);
            let uv = vec2<f32>((-d.x / z_fwd) * 0.5 + 0.5, 0.5 - (d.y / z_fwd) * 0.5);
            col = textureSampleLevel(face_pz, env_sampler, uv, 0.0).rgb;
        } else {
            let z_fwd = max(-d.z, 1e-5);
            let uv = vec2<f32>((d.x / z_fwd) * 0.5 + 0.5, 0.5 - (d.y / z_fwd) * 0.5);
            col = textureSampleLevel(face_nz, env_sampler, uv, 0.0).rgb;
        }
    }
    return vec4<f32>(col, 1.0);
}
"#;

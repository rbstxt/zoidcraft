pub(crate) const LINES_WGSL: &str = r#"
struct LinesUniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> u_lines: LinesUniforms;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip_pos = u_lines.view_proj * vec4<f32>(v.position, 1.0);
    out.color = v.color;
    return out;
}

@fragment
fn fs_main(fin: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(fin.color.rgb * fin.color.a, fin.color.a);
}
"#;

pub(crate) const PARTICLE_WGSL: &str = r#"
struct ParticleUniforms {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    resolution_flags: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_part: ParticleUniforms;
@group(0) @binding(1) var sprite_tex: texture_2d<f32>;
@group(0) @binding(2) var sprite_sampler: sampler;

struct InstanceIn {
    @location(0) inst_pos: vec3<f32>,
    @location(1) inst_size: f32,
    @location(2) inst_rot: f32,
    @location(3) inst_color: vec4<f32>,
    @location(4) inst_end_pos: vec3<f32>,
    @location(5) inst_params: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) beam_mode: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceIn) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );

    // CM3 gl_PointSize = scale * resolution.x * 50.0 / length(mvPosition.xyz)
    let mv_pos = u_part.view * vec4<f32>(inst.inst_pos, 1.0);
    let clip_center = u_part.proj * mv_pos;
    let dist = max(length(mv_pos.xyz), 1e-4);
    let res = max(u_part.resolution_flags.xy, vec2<f32>(1.0));
    let point_px = inst.inst_size * res.x * 50.0 / dist;

    let local = corners[vid];
    var out: VertexOut;
    if (inst.inst_params.x > 0.5) {
        let end_mv = u_part.view * vec4<f32>(inst.inst_end_pos, 1.0);
        let end_clip_raw = u_part.proj * end_mv;

        // Clip the beam segment against the homogeneous near plane before the
        // perspective divide. Dividing by a negative w for an endpoint behind
        // the camera otherwise mirrors the line across the screen.
        var a_clip = clip_center;
        var b_clip = end_clip_raw;
        let a_clipped = a_clip.z < 0.0;
        let b_clipped = b_clip.z < 0.0;
        var beam_visible = true;
        if (a_clipped && b_clipped) {
            beam_visible = false;
        } else if (a_clipped) {
            let t = -a_clip.z / (b_clip.z - a_clip.z);
            a_clip = mix(a_clip, b_clip, vec4<f32>(t));
        } else if (b_clipped) {
            let t = -b_clip.z / (a_clip.z - b_clip.z);
            b_clip = mix(b_clip, a_clip, vec4<f32>(t));
        }

        if (!beam_visible) {
            out.clip_pos = vec4<f32>(0.0, 0.0, 0.0, 1.0);
            out.uv = vec2<f32>(0.0);
        } else {
            let a_ndc = a_clip.xy / max(a_clip.w, 1e-5);
            let b_ndc = b_clip.xy / max(b_clip.w, 1e-5);
            var line_dir = b_ndc - a_ndc;
            let line_len = length(line_dir);
            if (line_len > 1e-6) {
                line_dir = line_dir / line_len;
            } else {
                line_dir = vec2<f32>(1.0, 0.0);
            }
            let line_normal = vec2<f32>(-line_dir.y, line_dir.x);
            let use_end = local.x > 0.0;
            var base_clip = a_clip;
            var base_mv = mv_pos;
            var base_ndc = a_ndc;
            if (use_end) {
                base_clip = b_clip;
                base_mv = end_mv;
                base_ndc = b_ndc;
            }
            let base_dist = max(length(base_mv.xyz), 1e-4);
            let width_px = inst.inst_size * res.x * 50.0 / base_dist;
            let beam_offset = line_normal * local.y * (width_px * 2.0 / res);
            out.clip_pos = vec4<f32>(
                (base_ndc + beam_offset) * base_clip.w,
                base_clip.z,
                base_clip.w,
            );
            out.uv = vec2<f32>(local.x + 0.5, local.y + 0.5);
        }
    } else {
        // Negate rotation so +angle spins visually clockwise, matching CM3 fragment UV rotation by -vAngle.
        let c = cos(-inst.inst_rot);
        let s = sin(-inst.inst_rot);
        let rotated = vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
        let ndc_offset = rotated * (point_px * 2.0 / res);
        out.clip_pos = vec4<f32>(
            clip_center.x + ndc_offset.x * clip_center.w,
            clip_center.y + ndc_offset.y * clip_center.w,
            clip_center.z,
            clip_center.w,
        );
        out.uv = uvs[vid];
    }
    out.color = inst.inst_color;
    out.beam_mode = inst.inst_params.x;
    return out;
}

@fragment
fn fs_main(fin: VertexOut) -> @location(0) vec4<f32> {
    let raw_tex = textureSample(sprite_tex, sprite_sampler, fin.uv);
    // Avoid double-premultiplication: if sprite is straight-alpha, premultiply once;
    // if already premultiplied (default upload path), multiply directly with premultiplied fin.color.
    let straight_sprite = u_part.resolution_flags.z > 0.5;
    let tex = select(raw_tex, vec4<f32>(raw_tex.rgb * raw_tex.a, raw_tex.a), straight_sprite);
    if (fin.beam_mode > 0.5) {
        return fin.color;
    }
    return tex * fin.color;
}
"#;

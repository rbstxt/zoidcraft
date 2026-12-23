/// Parses `layout(location = N) in <glsl_ty> <name>;` inputs from `zc-shader`'s emitted
/// GLSL 450 source and generates a matching WGSL vertex shader for 3D custom GLSL materials.
pub(crate) fn build_glsl_custom_3d_vertex_wgsl(glsl450_source: &str) -> String {
    let mut fields = String::new();
    let mut assigns = String::new();

    for line in glsl450_source.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("layout(location = ") else {
            continue;
        };
        let Some((loc_str, after_loc)) = rest.split_once(") in ") else {
            continue;
        };
        let Ok(loc) = loc_str.trim().parse::<u32>() else {
            continue;
        };
        let decl = after_loc.trim_end_matches(';').trim();
        let mut parts = decl.split_whitespace();
        let Some(glsl_ty) = parts.next() else {
            continue;
        };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        // Skip array varyings (rare in 3D materials) gracefully
        if raw_name.contains('[') {
            continue;
        }
        let name = raw_name.trim();
        let (wgsl_ty, zero_expr) = match glsl_ty {
            "float" => ("f32", "0.0"),
            "vec2" => ("vec2<f32>", "vec2<f32>(0.0, 0.0)"),
            "vec3" => ("vec3<f32>", "vec3<f32>(0.0, 0.0, 0.0)"),
            "vec4" => ("vec4<f32>", "vec4<f32>(0.0, 0.0, 0.0, 1.0)"),
            _ => continue,
        };
        let field_name = format!("out_{loc}");
        fields.push_str(&format!("    @location({loc}) {field_name}: {wgsl_ty},\n"));

        let low = name.to_ascii_lowercase();
        let expr: &str = match (glsl_ty, low.as_str()) {
            ("vec2", "vuv" | "vuvscaled" | "uv" | "vtexcoord" | "texcoord") => "v.uv",
            ("vec3", "vnormal" | "vworldnormal" | "normal" | "worldnormal") => "world_n",
            ("vec3", "vlocalnormal" | "localnormal") => "v.normal",
            ("vec3", "vposition" | "vworldposition" | "vpos" | "vworldpos" | "worldpos") => {
                "world_pos.xyz"
            }
            ("vec4", "vposition" | "vworldposition" | "vpos" | "vworldpos" | "worldpos") => {
                "world_pos"
            }
            ("vec3", "vlocalposition" | "vlocalpos" | "localpos") => "v.position",
            ("vec4", "vlocalposition" | "vlocalpos" | "localpos") => "vec4<f32>(v.position, 1.0)",
            ("vec3", "vviewposition" | "vviewdir" | "viewdir") => {
                "u_xform.camera_pos_pad.xyz - world_pos.xyz"
            }
            ("vec4", "vcolor" | "vvertexcolor" | "color") => "v.color",
            ("vec3", "vcolor" | "vvertexcolor" | "color") => "v.color.rgb",
            _ => zero_expr,
        };
        assigns.push_str(&format!("    out.{field_name} = {expr};\n"));
    }

    format!(
        r#"struct GlslCustom3DTransformUniforms {{
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    camera_pos_pad: vec4<f32>,
}};

@group(1) @binding(0) var<uniform> u_xform: GlslCustom3DTransformUniforms;

struct VertexIn {{
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) material_slot: u32,
    @location(5) color: vec4<f32>,
}};

struct VertexOut {{
    @builtin(position) clip_pos: vec4<f32>,
{fields}}};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {{
    var out: VertexOut;
    let world_pos = u_xform.model * vec4<f32>(v.position, 1.0);
    out.clip_pos = u_xform.view_proj * world_pos;
    let n_raw = (u_xform.normal_matrix * vec4<f32>(v.normal, 0.0)).xyz;
    let n_len = length(n_raw);
    let world_n = select(vec3<f32>(0.0, 1.0, 0.0), n_raw / n_len, n_len > 1e-6);
{assigns}    return out;
}}
"#
    )
}

pub(crate) const CUSTOM_MATERIAL_3D_PRELUDE: &str = r#"
struct CustomShader3DUniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    normal_matrix: mat4x4<f32>,
    camera_pos_time: vec4<f32>,
    params_a: vec4<f32>,
    params_b: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_custom: CustomShader3DUniforms;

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
};

@vertex
fn vs_main(v: VertexIn) -> VertexOut {
    var out: VertexOut;
    let world_pos = u_custom.model * vec4<f32>(v.position, 1.0);
    out.clip_pos = u_custom.view_proj * world_pos;
    out.world_pos = world_pos.xyz;
    let n_raw = (u_custom.normal_matrix * vec4<f32>(v.normal, 0.0)).xyz;
    let n_len = length(n_raw);
    out.world_normal = select(vec3<f32>(0.0, 1.0, 0.0), n_raw / n_len, n_len > 1e-6);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}
"#;

pub(crate) const CUSTOM_MATERIAL_3D_EPILOGUE: &str = r#"
@fragment
fn fs_main(fin: VertexOut) -> @location(0) vec4<f32> {
    let n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(fin.world_normal), length(fin.world_normal) > 1e-6);
    let c = custom_material_fs(
        fin.world_pos,
        n,
        fin.uv,
        fin.color,
        u_custom.camera_pos_time.xyz,
        u_custom.camera_pos_time.w,
        u_custom.params_a,
        u_custom.params_b,
    );
    let a = clamp(c.a, 0.0, 1.0);
    return vec4<f32>(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * a, a);
}
"#;

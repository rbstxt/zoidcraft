use super::*;

/// Normalizes whitespace in custom property names to underscores matching CM3 `fixPropertyName`.
pub(crate) fn fix_property_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect()
}

/// Sanitizes a Sequence Control name for Expressions+ GLSL `ctl_<Name>` uniforms (`[^A-Za-z0-9_]` -> `_`).
pub(crate) fn sanitize_ctl_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub(crate) fn expr_value_to_uniform(
    val: &ExprValue,
    declared_ty: Option<UniformType>,
) -> Option<UniformValue> {
    match val {
        ExprValue::Number(n) => Some(UniformValue::Float(*n as f32)),
        ExprValue::Bool(b) => Some(UniformValue::Bool(*b)),
        ExprValue::Array(arr) => {
            let nums: Vec<f32> = arr
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                .collect();
            match nums.len() {
                0 => None,
                1 => Some(UniformValue::Float(nums[0])),
                2 => Some(UniformValue::Vec2([nums[0], nums[1]])),
                3 => {
                    if declared_ty == Some(UniformType::Vec4) {
                        Some(UniformValue::Vec4([nums[0], nums[1], nums[2], 1.0]))
                    } else {
                        Some(UniformValue::Vec3([nums[0], nums[1], nums[2]]))
                    }
                }
                _ => Some(UniformValue::Vec4([nums[0], nums[1], nums[2], nums[3]])),
            }
        }
        _ => None,
    }
}

/// Strips `/* ... */` and `// ...` comments while preserving line breaks and token boundaries
/// so identifier and `uniform` declaration scans never match commented-out code.
pub(crate) fn strip_glsl_comments_for_scan(source: &str) -> String {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    let mut in_block = false;
    while i < len {
        if in_block {
            if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                in_block = false;
                out.push(' ');
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            in_block = true;
            out.push(' ');
            i += 2;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let ch = source[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Returns `true` if the comment-stripped GLSL source declares `uniform ... <ident>`.
pub(crate) fn shader_declares_uniform(cleaned_shader: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    for raw_stmt in cleaned_shader.split(';') {
        let mut stmt = String::new();
        for line in raw_stmt.lines() {
            if !line.trim_start().starts_with('#') {
                stmt.push_str(line);
                stmt.push(' ');
            }
        }
        let tokens: Vec<&str> = stmt.split_whitespace().collect();
        if tokens.len() < 3 || tokens[0] != "uniform" {
            continue;
        }
        let mut idx = 1;
        while idx < tokens.len() && matches!(tokens[idx], "lowp" | "mediump" | "highp" | "const") {
            idx += 1;
        }
        if idx + 1 >= tokens.len() {
            continue;
        }
        let names_part = tokens[idx + 1..].join(" ");
        for decl in names_part.split(',') {
            let name = decl
                .split('=')
                .next()
                .unwrap_or("")
                .split('[')
                .next()
                .unwrap_or("")
                .trim();
            if name == ident {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if the comment-stripped GLSL source declares `uniform [prec] sampler2D <ident>`.
pub(crate) fn shader_declares_sampler2d(cleaned_shader: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    for raw_stmt in cleaned_shader.split(';') {
        let mut stmt = String::new();
        for line in raw_stmt.lines() {
            if !line.trim_start().starts_with('#') {
                stmt.push_str(line);
                stmt.push(' ');
            }
        }
        let tokens: Vec<&str> = stmt.split_whitespace().collect();
        let Some(u_idx) = tokens.iter().position(|&t| t == "uniform") else {
            continue;
        };
        let mut idx = u_idx + 1;
        while idx < tokens.len() && matches!(tokens[idx], "lowp" | "mediump" | "highp" | "const") {
            idx += 1;
        }
        if idx + 1 >= tokens.len() || tokens[idx] != "sampler2D" {
            continue;
        }
        let names_part = tokens[idx + 1..].join(" ");
        for decl in names_part.split(',') {
            let name = decl
                .split('=')
                .next()
                .unwrap_or("")
                .split('[')
                .next()
                .unwrap_or("")
                .trim();
            if name == ident {
                return true;
            }
        }
    }
    false
}

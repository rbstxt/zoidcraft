use super::*;

pub(crate) fn build_shape_mesh_cpu(shape: &Shape3DKind, env: &EvalEnv<'_>) -> MeshData {
    match shape {
        Shape3DKind::Box { size } => build_box(size[0] as f32, size[1] as f32, size[2] as f32),
        Shape3DKind::Cylinder {
            top_radius,
            bottom_radius,
            height,
            detail,
            open_ended,
        } => build_cylinder(
            *top_radius as f32,
            *bottom_radius as f32,
            *height as f32,
            *detail,
            *open_ended,
        ),
        Shape3DKind::Rectangle { size } => build_rectangle(size[0] as f32, size[1] as f32),
        Shape3DKind::Circle { radius, detail } => build_circle(*radius as f32, *detail),
        Shape3DKind::Sphere {
            radius,
            width_segments,
            height_segments,
        } => build_sphere(*radius as f32, *width_segments, *height_segments),
        Shape3DKind::Donut {
            radius,
            tube,
            radial_segments,
            tubular_segments,
        } => build_donut(
            *radius as f32,
            *tube as f32,
            *radial_segments,
            *tubular_segments,
        ),
        Shape3DKind::Wire {
            size,
            thickness,
            loops,
            inner_segments,
            outer_segments,
        } => build_wire_in_bounds(
            Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32),
            *thickness as f32,
            *loops,
            *inner_segments,
            *outer_segments,
        ),
        Shape3DKind::Cone {
            radius,
            top_radius,
            height,
            detail,
            open_ended,
            shading,
        } => {
            let mut m = build_cylinder(
                *top_radius as f32,
                *radius as f32,
                *height as f32,
                *detail,
                *open_ended,
            );
            if *shading == 1 {
                zc_scene::apply_flat_normals(&mut m);
            }
            m
        }
        Shape3DKind::RoundedBox {
            size,
            radius,
            segments,
            corner_radius,
            corner_segments,
            bevel_size,
            bevel_segments,
            shading,
        } => zc_scene::build_rounded_box_ext(
            size[0] as f32,
            size[1] as f32,
            size[2] as f32,
            corner_radius.unwrap_or(*radius) as f32,
            corner_segments.unwrap_or(*segments),
            bevel_size.unwrap_or(*radius) as f32,
            bevel_segments.unwrap_or(*segments),
            *shading == 0,
        ),
        Shape3DKind::Tetrahedron {
            radius,
            detail,
            shading,
        } => {
            let mut m = build_tetrahedron(*radius as f32, *detail);
            if *shading == 1 {
                zc_scene::apply_flat_normals(&mut m);
            }
            m
        }
        Shape3DKind::Octahedron {
            radius,
            detail,
            shading,
        } => {
            let mut m = build_octahedron(*radius as f32, *detail);
            if *shading == 1 {
                zc_scene::apply_flat_normals(&mut m);
            }
            m
        }
        Shape3DKind::Dodecahedron {
            radius,
            detail,
            shading,
        } => {
            let mut m = build_dodecahedron(*radius as f32, *detail);
            if *shading == 1 {
                zc_scene::apply_flat_normals(&mut m);
            }
            m
        }
        Shape3DKind::Icosahedron {
            radius,
            detail,
            shading,
        } => {
            let mut m = build_icosahedron(*radius as f32, *detail);
            if *shading == 1 {
                zc_scene::apply_flat_normals(&mut m);
            }
            m
        }
        Shape3DKind::Capsule {
            radius,
            length,
            cap_segments,
            radial_segments,
            shading,
        } => {
            let mut m = build_capsule(
                *radius as f32,
                *length as f32,
                *cap_segments,
                *radial_segments,
            );
            if *shading == 1 {
                zc_scene::apply_flat_normals(&mut m);
            }
            m
        }
        Shape3DKind::Tube {
            outer_radius,
            inner_radius,
            height,
            radial_segments,
            open_ended,
            shading,
        } => zc_scene::build_tube(
            *outer_radius as f32,
            *inner_radius as f32,
            *height as f32,
            *radial_segments,
            !*open_ended,
            *shading == 0,
        ),
        Shape3DKind::Gear {
            teeth,
            inner_radius,
            outer_radius,
            thickness,
            tooth_width,
            bevel_size,
            bevel_segments,
            shading,
        } => zc_scene::build_gear(
            *teeth,
            *inner_radius as f32,
            *outer_radius as f32,
            *thickness as f32,
            *tooth_width as f32,
            *bevel_size as f32,
            *bevel_segments,
            *shading == 0,
        ),
        Shape3DKind::Helix {
            radius,
            height,
            turns,
            tube_radius,
            path_segments,
            radial_segments,
            shading,
        } => zc_scene::build_helix(
            *radius as f32,
            *height as f32,
            *turns as f32,
            *tube_radius as f32,
            *path_segments,
            *radial_segments,
            *shading == 0,
        ),
        Shape3DKind::Spline {
            points,
            interpolation,
            closed,
            start,
            end,
            thickness,
            thickness_map,
            gradient_space,
            tension,
            path_segments,
            radial_segments,
            caps,
            cap_style,
            shading,
            ..
        } => {
            let pts: Vec<[f32; 3]> = points
                .iter()
                .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
                .collect();
            let thickness_stops: Vec<(f32, f32)> = if thickness_map.len() >= 2 {
                thickness_map
                    .iter()
                    .map(|st| {
                        let pos = (st.position as f32).clamp(0.0, 1.0);
                        let mul = parse_css_stop_luma(&st.color);
                        (pos, mul)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let interp_code = match interpolation.to_ascii_lowercase().as_str() {
                "linear" | "0" => 0,
                "akima" | "2" => 2,
                "bspline" | "b-spline" | "3" => 3,
                _ => 1,
            };
            let gradient_space_mode = match gradient_space.to_ascii_lowercase().as_str() {
                "trimmed" | "1" => zc_scene::SplineGradientSpace::Trimmed,
                _ => zc_scene::SplineGradientSpace::Curve,
            };
            let caps_mode = match caps.to_ascii_lowercase().as_str() {
                "none" | "off" | "0" | "false" => zc_scene::SplineCaps::None,
                "start" | "2" => zc_scene::SplineCaps::Start,
                "end" | "3" => zc_scene::SplineCaps::End,
                _ => zc_scene::SplineCaps::Both,
            };
            let cap_style_code = match cap_style.to_ascii_lowercase().as_str() {
                "hemisphere" | "round" | "sphere" | "1" => 1,
                _ => 0,
            };
            zc_scene::build_spline(
                &pts,
                interp_code,
                *closed,
                *start as f32,
                *end as f32,
                *thickness as f32,
                &thickness_stops,
                gradient_space_mode,
                *tension as f32,
                *path_segments,
                *radial_segments,
                caps_mode,
                cap_style_code,
                *shading == 0,
            )
        }
        Shape3DKind::TorusKnot {
            radius,
            tube,
            tubular_segments,
            radial_segments,
            p,
            q,
        } => build_torus_knot(
            *radius as f32,
            *tube as f32,
            *tubular_segments,
            *radial_segments,
            *p,
            *q,
        ),
        Shape3DKind::CustomGeometry { asset_id } => asset_id
            .as_deref()
            .and_then(|id| load_obj_from_project(env.project, id))
            .unwrap_or_else(|| build_box(10.0, 10.0, 10.0)),
        // Plugin geometry is built through the engine's provider (see `plugin_geometry.rs`);
        // this provider-free fallback only serves paths that cannot draw it anyway.
        Shape3DKind::PluginGeometry { .. } => MeshData::empty(),
    }
}

pub(crate) fn parse_css_stop_luma(color: &str) -> f32 {
    let s = color.trim();
    if let Ok(v) = s.parse::<f32>() {
        return v.max(0.0);
    }
    if let Some(inner) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let mut parts = inner
            .split(',')
            .filter_map(|p| p.trim().parse::<f32>().ok());
        if let (Some(r), Some(g), Some(b)) = (parts.next(), parts.next(), parts.next()) {
            let scale = if r > 1.5 || g > 1.5 || b > 1.5 {
                1.0 / 255.0
            } else {
                1.0
            };
            return (0.299 * r + 0.587 * g + 0.114 * b) * scale;
        }
    }
    if let Some(hex) = s.strip_prefix('#')
        && hex.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        )
    {
        return (0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)) / 255.0;
    }
    1.0
}

pub(crate) fn parse_preserved_bool_flag(val: Option<&serde_json::Value>, default: bool) -> bool {
    match val {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_f64().is_some_and(|v| v.abs() > 1e-6),
        Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "on" | "yes" => true,
            "0" | "false" | "off" | "no" => false,
            _ => default,
        },
        Some(serde_json::Value::Object(map)) => map
            .get("value")
            .or_else(|| map.get("v"))
            .map_or(default, |v| parse_preserved_bool_flag(Some(v), default)),
        _ => default,
    }
}

use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_string_typed_object3d(
    type_str: &str,
    obj: &Map<String, Value>,
    props: Option<&Map<String, Value>>,
    raw_val: &Value,
    plugin_object_type: &mut Option<String>,
    material_slots: &mut BTreeMap<String, MaterialSpec>,
    extra_preserved: &mut BTreeMap<String, Value>,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> (&'static str, [f64; 3], Object3DKind) {
    let normalized_owned: String = if let Some(rest) = type_str.strip_prefix("zoidcraft:") {
        format!("zoidium:{rest}")
    } else if let Some(rest) = type_str.strip_prefix("zoidium:effector-plus/") {
        format!("zoidium:repeater/{rest}")
    } else if let Some(rest) = type_str.strip_prefix("effector-plus/") {
        format!("zoidium:repeater/{rest}")
    } else {
        type_str.to_owned()
    };
    let type_str = normalized_owned.as_str();
    match type_str {
        "zoidium:camera-plus/camera" | "zoidium:camera-plus/camera_plus" => {
            plugins.insert("camera-plus".to_owned());
            *plugin_object_type = Some("zoidium:camera-plus/camera".to_owned());
            let cam = parse_camera_data(props, 1, plugins);
            (
                "Camera+",
                [0.0, 0.0, 80.0],
                Object3DKind::Camera(Box::new(cam)),
            )
        }
        // --- Geometry+ (8 primitives) ---
        "zoidium:geometry-plus/rounded-box" | "zoidium:geometry-plus/rounded_box" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some("zoidium:geometry-plus/rounded-box".to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let size = props
                .and_then(|p| prop_track_vec3(p, "size"))
                .unwrap_or([40.0, 24.0, 6.0]);
            let radius = props
                .and_then(|p| prop_track_f64(p, "cornerRadius"))
                .unwrap_or(3.0);
            let segments = props
                .and_then(|p| prop_track_f64(p, "cornerSegments"))
                .map_or(6, |v| v.round().max(1.0) as u32);
            let bevel_size = props
                .and_then(|p| prop_track_f64(p, "bevelSize"))
                .or(Some(0.6));
            let bevel_segments = props
                .and_then(|p| prop_track_f64(p, "bevelSegments"))
                .map(|v| v.round().max(0.0) as u32)
                .or(Some(2));
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Rounded Box",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::RoundedBox {
                    size,
                    radius,
                    segments,
                    corner_radius: Some(radius),
                    corner_segments: Some(segments),
                    bevel_size,
                    bevel_segments,
                    shading,
                }),
            )
        }
        "zoidium:geometry-plus/polyhedron" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let shape_idx = props
                .and_then(|p| p.get("shape"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            let radius = props
                .and_then(|p| prop_track_f64(p, "radius"))
                .unwrap_or(12.0);
            let detail = props
                .and_then(|p| prop_track_f64(p, "detail"))
                .map_or(0, |v| v.round().max(0.0) as u32);
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            // Zoidium order: 0=tetrahedron, 1=octahedron, 2=icosahedron, 3=dodecahedron.
            let shape = match shape_idx {
                1 => Shape3DKind::Octahedron {
                    radius,
                    detail,
                    shading,
                },
                2 => Shape3DKind::Icosahedron {
                    radius,
                    detail,
                    shading,
                },
                3 => Shape3DKind::Dodecahedron {
                    radius,
                    detail,
                    shading,
                },
                _ => Shape3DKind::Tetrahedron {
                    radius,
                    detail,
                    shading,
                },
            };
            ("Polyhedron", [0.0, 0.0, 0.0], Object3DKind::Shape3D(shape))
        }
        "zoidium:geometry-plus/cone" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let top_radius = props
                .and_then(|p| prop_track_f64(p, "topRadius"))
                .unwrap_or(0.0);
            let radius = props
                .and_then(|p| prop_track_f64(p, "bottomRadius"))
                .unwrap_or(16.0);
            let height = props
                .and_then(|p| prop_track_f64(p, "height"))
                .unwrap_or(32.0);
            let detail = props
                .and_then(|p| prop_track_f64(p, "segments"))
                .map_or(24, |v| v.round().max(3.0) as u32);
            // Zoidium Cone `endCaps`: 0 = closed, 1 = open (opposite of CM3 Cylinder!).
            let end_caps = props
                .and_then(|p| p.get("endCaps"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Cone",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::Cone {
                    radius,
                    height,
                    detail,
                    open_ended: end_caps != 0,
                    top_radius,
                    shading,
                }),
            )
        }
        "zoidium:geometry-plus/capsule" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let radius = props
                .and_then(|p| prop_track_f64(p, "radius"))
                .unwrap_or(8.0);
            let total_height = props
                .and_then(|p| prop_track_f64(p, "height"))
                .unwrap_or(32.0);
            let length = (total_height - 2.0 * radius).max(0.0);
            let cap_segments = props
                .and_then(|p| prop_track_f64(p, "segments"))
                .map_or(8, |v| v.round().max(1.0) as u32);
            let radial_segments = props
                .and_then(|p| prop_track_f64(p, "radialSegments"))
                .map_or(16, |v| v.round().max(3.0) as u32);
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Capsule",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::Capsule {
                    radius,
                    length,
                    cap_segments,
                    radial_segments,
                    shading,
                }),
            )
        }
        "zoidium:geometry-plus/torus-knot" | "zoidium:geometry-plus/torus_knot" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some("zoidium:geometry-plus/torus-knot".to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let radius = props
                .and_then(|p| prop_track_f64(p, "radius"))
                .unwrap_or(5.0);
            let tube = props.and_then(|p| prop_track_f64(p, "tube")).unwrap_or(1.5);
            let tubular_segments = props
                .and_then(|p| prop_track_f64(p, "tubularSegments"))
                .map_or(64, |v| v.round().max(3.0) as u32);
            let radial_segments = props
                .and_then(|p| prop_track_f64(p, "radialSegments"))
                .map_or(12, |v| v.round().max(3.0) as u32);
            let p_param = props
                .and_then(|p| prop_track_f64(p, "p"))
                .map_or(2, |v| v.round().max(1.0) as u32);
            let q_param = props
                .and_then(|p| prop_track_f64(p, "q"))
                .map_or(3, |v| v.round().max(1.0) as u32);
            (
                "Torus Knot",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::TorusKnot {
                    radius,
                    tube,
                    tubular_segments,
                    radial_segments,
                    p: p_param,
                    q: q_param,
                }),
            )
        }
        "zoidium:geometry-plus/tube" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let outer_radius = props
                .and_then(|p| prop_track_f64(p, "outerRadius"))
                .unwrap_or(12.0);
            let inner_radius = props
                .and_then(|p| prop_track_f64(p, "innerRadius"))
                .unwrap_or(8.0);
            let height = props
                .and_then(|p| prop_track_f64(p, "height"))
                .unwrap_or(24.0);
            let radial_segments = props
                .and_then(|p| prop_track_f64(p, "radialSegments"))
                .map_or(24, |v| v.round().max(3.0) as u32);
            let end_caps = props
                .and_then(|p| p.get("endCaps"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Tube",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::Tube {
                    outer_radius,
                    inner_radius,
                    height,
                    radial_segments,
                    open_ended: end_caps != 0,
                    shading,
                }),
            )
        }
        "zoidium:geometry-plus/gear" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let teeth = props
                .and_then(|p| prop_track_f64(p, "teeth"))
                .map_or(12, |v| v.round().clamp(3.0, 64.0) as u32);
            let inner_radius = props
                .and_then(|p| prop_track_f64(p, "innerRadius"))
                .unwrap_or(10.0);
            let outer_radius = props
                .and_then(|p| prop_track_f64(p, "outerRadius"))
                .unwrap_or(16.0);
            let thickness = props
                .and_then(|p| prop_track_f64(p, "thickness"))
                .unwrap_or(6.0);
            let tooth_width = props
                .and_then(|p| prop_track_f64(p, "toothWidth"))
                .unwrap_or(0.55);
            let bevel_size = props
                .and_then(|p| prop_track_f64(p, "bevelSize"))
                .unwrap_or(0.3);
            let bevel_segments = props
                .and_then(|p| prop_track_f64(p, "bevelSegments"))
                .map_or(2, |v| v.round().max(0.0) as u32);
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Gear",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::Gear {
                    teeth,
                    inner_radius,
                    outer_radius,
                    thickness,
                    tooth_width,
                    bevel_size,
                    bevel_segments,
                    shading,
                }),
            )
        }
        "zoidium:geometry-plus/helix" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let radius = props
                .and_then(|p| prop_track_f64(p, "radius"))
                .unwrap_or(14.0);
            let height = props
                .and_then(|p| prop_track_f64(p, "height"))
                .unwrap_or(32.0);
            let turns = props
                .and_then(|p| prop_track_f64(p, "turns"))
                .unwrap_or(3.0);
            let tube_radius = props
                .and_then(|p| prop_track_f64(p, "tubeRadius"))
                .unwrap_or(2.0);
            let path_segments = props
                .and_then(|p| prop_track_f64(p, "pathSegments"))
                .map_or(64, |v| v.round().max(8.0) as u32);
            let radial_segments = props
                .and_then(|p| prop_track_f64(p, "radialSegments"))
                .map_or(8, |v| v.round().max(3.0) as u32);
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Helix",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::Helix {
                    radius,
                    height,
                    turns,
                    tube_radius,
                    path_segments,
                    radial_segments,
                    shading,
                }),
            )
        }
        "zoidium:geometry-plus/spline" => {
            plugins.insert("geometry-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            preserve_animated_geometry_props(props, extra_preserved);
            let default_pts: [[f64; 3]; 3] =
                [[-20.0, 0.0, 0.0], [0.0, 20.0, 0.0], [20.0, 0.0, 0.0]];
            let point_count = props
                .and_then(|p| prop_track_f64(p, "points"))
                .map_or(3, |v| v.round().clamp(2.0, 32.0) as usize);
            let mut points = Vec::with_capacity(point_count);
            for idx in 1..=point_count {
                let fallback = default_pts.get(idx - 1).copied().unwrap_or([0.0, 0.0, 0.0]);
                let pt = props
                    .and_then(|p| prop_track_vec3(p, &format!("point{idx}")))
                    .unwrap_or(fallback);
                points.push(pt);
            }
            let interpolation = props
                .and_then(|p| prop_str_or_number(p, "interpolation"))
                .unwrap_or_else(|| "Cubic".to_owned());
            let closed = props
                .and_then(|p| p.get("closed"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0)
                != 0;
            let start = props
                .and_then(|p| prop_track_f64(p, "start"))
                .unwrap_or(0.0);
            let end = props.and_then(|p| prop_track_f64(p, "end")).unwrap_or(1.0);
            let thickness = props
                .and_then(|p| prop_track_f64(p, "thickness"))
                .unwrap_or(2.0);
            let thickness_map = props
                .and_then(|p| p.get("thicknessMap"))
                .map(parse_gradient_stops)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(GradientStop::white_default);
            let gradient_space = props
                .and_then(|p| prop_str_or_number(p, "gradientSpace"))
                .unwrap_or_else(|| "Curve".to_owned());
            let tension = props
                .and_then(|p| prop_track_f64(p, "tension"))
                .unwrap_or(1.0);
            let path_segments = props
                .and_then(|p| prop_track_f64(p, "pathSegments"))
                .map_or(16, |v| v.round().max(1.0) as u32);
            let radial_segments = props
                .and_then(|p| prop_track_f64(p, "radialSegments"))
                .map_or(8, |v| v.round().max(3.0) as u32);
            let caps = props
                .and_then(|p| prop_str_or_number(p, "caps"))
                .unwrap_or_else(|| "Both".to_owned());
            let cap_style = props
                .and_then(|p| prop_str_or_number(p, "capStyle"))
                .unwrap_or_else(|| "Flat".to_owned());
            let shading = props
                .and_then(|p| p.get("shading"))
                .and_then(prop_track_u32_val)
                .unwrap_or(0);
            (
                "Spline",
                [0.0, 0.0, 0.0],
                Object3DKind::Shape3D(Shape3DKind::Spline {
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
                }),
            )
        }
        // --- ExpressText+ (12 container/effector classes) ---
        "zoidium:expresstext-plus/expresstext"
        | "zoidium:expresstext-plus/shake"
        | "zoidium:expresstext-plus/plain"
        | "zoidium:expresstext-plus/random"
        | "zoidium:expresstext-plus/formula"
        | "zoidium:expresstext-plus/delay"
        | "zoidium:expresstext-plus/spline"
        | "zoidium:expresstext-plus/orbit"
        | "zoidium:expresstext-plus/repeater"
        | "zoidium:expresstext-plus/twist"
        | "zoidium:expresstext-plus/wrap"
        | "zoidium:expresstext-plus/voronoi" => {
            plugins.insert("expresstext-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            // The container keeps its effectors as sections of its custom properties.
            let mut children = express_sections(obj);
            let custom_properties = if children.is_empty() {
                parse_custom_properties_from_maps(obj, props)
            } else {
                Vec::new()
            };
            if let Some(arr) = obj
                .get("objects")
                .and_then(Value::as_array)
                .or_else(|| obj.get("children").and_then(Value::as_array))
            {
                for child in arr {
                    children.push(parse_object3d(child, plugins, warnings));
                }
            }
            // A container saved before the Letters setting existed numbers across its texts.
            if type_str == "zoidium:expresstext-plus/expresstext"
                && !children.is_empty()
                && !obj.get("expressProperties").is_some_and(|ep| {
                    ep.get("lettersMode").is_some() || ep.get("lettersVersion").is_some()
                })
            {
                extra_preserved.insert("property.lettersMode".to_owned(), Value::from(1));
            }
            if let Some(ep) = obj.get("expressProperties") {
                extra_preserved.insert("expressProperties".to_owned(), ep.clone());
            }
            if let Some(lm) = obj.get("lettersMode") {
                extra_preserved.insert("lettersMode".to_owned(), lm.clone());
            }
            let label = match type_str {
                "zoidium:expresstext-plus/expresstext" => "ExpressText+",
                "zoidium:expresstext-plus/shake" => "Shake",
                "zoidium:expresstext-plus/plain" => "Plain",
                "zoidium:expresstext-plus/random" => "Random",
                "zoidium:expresstext-plus/formula" => "Formula",
                "zoidium:expresstext-plus/delay" => "Delay",
                "zoidium:expresstext-plus/spline" => "Spline",
                "zoidium:expresstext-plus/orbit" => "Orbit",
                "zoidium:expresstext-plus/repeater" => "Repeater",
                "zoidium:expresstext-plus/twist" => "Twist",
                "zoidium:expresstext-plus/wrap" => "Wrap",
                "zoidium:expresstext-plus/voronoi" => "Voronoi",
                _ => "ExpressText+",
            };
            (
                label,
                [0.0, 0.0, 0.0],
                Object3DKind::Group {
                    reflection_visibility: 0,
                    custom_properties,
                    children,
                },
            )
        }
        // --- Optical Flares ---
        "zoidium:optical-flares/flare"
        | "zoidium:optical-flares/optical-flare"
        | "zoidium:optical-flares/optflares" => {
            plugins.insert("optical-flares".to_owned());
            *plugin_object_type = Some("zoidium:optical-flares/flare".to_owned());
            (
                "Optical Flares",
                [0.0, 0.0, 0.0],
                Object3DKind::Dummy {
                    original_type: Some(type_str.to_owned()),
                    payload: raw_val.clone(),
                },
            )
        }
        // --- Text+ (7 parent group classes) ---
        "zoidium:text-plus/text-plus"
        | "zoidium:text-plus/gradient-transform"
        | "zoidium:text-plus/character-shake"
        | "zoidium:text-plus/selected-transform"
        | "zoidium:text-plus/selected-shake"
        | "zoidium:text-plus/random-scatter"
        | "zoidium:text-plus/character-material" => {
            plugins.insert("text-plus".to_owned());
            *plugin_object_type = Some(type_str.to_owned());
            let custom_properties = parse_custom_properties_from_maps(obj, props);
            let mut children = Vec::new();
            if let Some(arr) = obj
                .get("objects")
                .and_then(Value::as_array)
                .or_else(|| obj.get("children").and_then(Value::as_array))
            {
                for child in arr {
                    children.push(parse_object3d(child, plugins, warnings));
                }
            }
            if let Some(fm) = obj.get("frontMaterial").filter(|v| !v.is_null()) {
                let (mat, _) = parse_material(fm, plugins);
                material_slots.insert("front".to_owned(), mat);
            }
            if let Some(sm) = obj.get("sideMaterial").filter(|v| !v.is_null()) {
                let (mat, _) = parse_material(sm, plugins);
                material_slots.insert("side".to_owned(), mat);
            }
            let label = match type_str {
                "zoidium:text-plus/text-plus" => "Character Transform",
                "zoidium:text-plus/gradient-transform" => "Gradient Transform",
                "zoidium:text-plus/character-shake" => "Character Shake",
                "zoidium:text-plus/selected-transform" => "Selected Character Transform",
                "zoidium:text-plus/selected-shake" => "Selected Character Shake",
                "zoidium:text-plus/random-scatter" => "Random Scatter",
                "zoidium:text-plus/character-material" => "Character Material",
                _ => "Text+",
            };
            (
                label,
                [0.0, 0.0, 0.0],
                Object3DKind::Group {
                    reflection_visibility: 0,
                    custom_properties,
                    children,
                },
            )
        }
        // --- Repeater & Effector+ (12 parent group classes) ---
        "zoidium:repeater/repeater"
        | "zoidium:repeater/linear-repeater"
        | "zoidium:repeater/random-repeater"
        | "zoidium:repeater/echo-repeater"
        | "zoidium:repeater/radial"
        | "zoidium:repeater/radial-repeater"
        | "zoidium:repeater/grid"
        | "zoidium:repeater/grid-repeater"
        | "zoidium:repeater/twist"
        | "zoidium:repeater/warp"
        | "zoidium:repeater/shear"
        | "zoidium:repeater/voronoi-fracture"
        | "zoidium:repeater/plain"
        | "zoidium:repeater/delay" => {
            plugins.insert("repeater".to_owned());
            let canonical_type = match type_str {
                "zoidium:repeater/radial-repeater" => "zoidium:repeater/radial",
                "zoidium:repeater/grid-repeater" => "zoidium:repeater/grid",
                other => other,
            };
            *plugin_object_type = Some(canonical_type.to_owned());
            // Zoidium project-compatibility.js:52-55: twist & warp default zoidiumSubdivisionMode to "legacy" when omitted.
            if matches!(type_str, "zoidium:repeater/twist" | "zoidium:repeater/warp")
                && !obj.contains_key("zoidiumSubdivisionMode")
            {
                extra_preserved.insert(
                    "zoidiumSubdivisionMode".to_owned(),
                    Value::String("legacy".to_owned()),
                );
            }
            let custom_properties = parse_custom_properties_from_maps(obj, props);
            let mut children = Vec::new();
            if let Some(arr) = obj
                .get("objects")
                .and_then(Value::as_array)
                .or_else(|| obj.get("children").and_then(Value::as_array))
            {
                for child in arr {
                    children.push(parse_object3d(child, plugins, warnings));
                }
            }
            let label = match canonical_type {
                "zoidium:repeater/radial" => "Radial Repeater",
                "zoidium:repeater/grid" => "Grid Repeater",
                "zoidium:repeater/twist" => "Twist",
                "zoidium:repeater/warp" => "Warp",
                "zoidium:repeater/shear" => "Shear",
                "zoidium:repeater/voronoi-fracture" => "Voronoi Fracture",
                "zoidium:repeater/plain" => "Plain Effector",
                "zoidium:repeater/delay" => "Delay Effector",
                _ => "Repeater",
            };
            (
                label,
                [0.0, 0.0, 0.0],
                Object3DKind::Group {
                    reflection_visibility: 0,
                    custom_properties,
                    children,
                },
            )
        }
        // --- Trapcode Suite (8 lights + 3 other 3D objects, accepting both `trapcode-suite/` and `trapcode/`) ---
        s if s.starts_with("zoidium:trapcode-suite/") || s.starts_with("zoidium:trapcode/") => {
            plugins.insert("trapcode-suite".to_owned());
            *plugin_object_type = Some(s.to_owned());
            let sub = s
                .strip_prefix("zoidium:trapcode-suite/")
                .or_else(|| s.strip_prefix("zoidium:trapcode/"))
                .unwrap_or(s);
            let light_sub_type = match sub {
                "spot-light" => Some((1u32, "Spot Light")),
                "point-light" => Some((2, "Point Light")),
                "infinite-light" => Some((3, "Infinite Light")),
                "hemisphere-light" => Some((4, "Hemisphere Light")),
                "sun-light" => Some((3, "Sun Light")),
                "area-light" => Some((2, "Area Light")),
                "ies-light" => Some((2, "IES Light")),
                "portal-light" => Some((2, "Portal Light")),
                _ => None,
            };
            if let Some((lt, name)) = light_sub_type {
                let mut light = parse_light_data(props, lt);
                if let Some(p) = props {
                    if let Some(sky) = p.get("skyColor") {
                        light.color =
                            parse_property_track(sky, PropertyValue::Color([1.0, 1.0, 1.0]));
                    }
                    if let Some(d) = prop_track_f64(p, "distance") {
                        light.distance = d;
                    }
                    if let Some(d) = prop_track_f64(p, "decay") {
                        light.decay = d;
                    }
                    if let Some(pen) = prop_track_f64(p, "penumbra") {
                        light.penumbra = pen;
                    }
                }
                (name, [0.0, 10.0, 0.0], Object3DKind::Light(Box::new(light)))
            } else if obj
                .get("objects")
                .and_then(Value::as_array)
                .or_else(|| obj.get("children").and_then(Value::as_array))
                .is_some()
            {
                let custom_properties = parse_custom_properties_from_maps(obj, props);
                let mut children = Vec::new();
                if let Some(arr) = obj
                    .get("objects")
                    .and_then(Value::as_array)
                    .or_else(|| obj.get("children").and_then(Value::as_array))
                {
                    for child in arr {
                        children.push(parse_object3d(child, plugins, warnings));
                    }
                }
                let label = match sub {
                    "particular" => "Particular",
                    "form" => "Form",
                    "plexus" => "Plexus",
                    _ => "Plugin Group",
                };
                (
                    label,
                    [0.0, 0.0, 0.0],
                    Object3DKind::Group {
                        reflection_visibility: 0,
                        custom_properties,
                        children,
                    },
                )
            } else {
                let label = match sub {
                    "particular" => "Particular",
                    "form" => "Form",
                    "plexus" => "Plexus",
                    _ => "3D Object",
                };
                (
                    label,
                    [0.0, 0.0, 0.0],
                    Object3DKind::Dummy {
                        original_type: Some(s.to_owned()),
                        payload: raw_val.clone(),
                    },
                )
            }
        }
        // --- Light+ & Portal Light (`zoidium:light-plus/*` or bare Portal Light alias) ---
        s if s.starts_with("zoidium:light-plus/")
            || s.eq_ignore_ascii_case("portal-light")
            || s.eq_ignore_ascii_case("portal_light")
            || s.eq_ignore_ascii_case("portal light") =>
        {
            plugins.insert("light-plus".to_owned());
            let sub_raw = s
                .strip_prefix("zoidium:light-plus/")
                .unwrap_or("portal-light");
            let sub = sub_raw.trim().to_ascii_lowercase().replace(['_', ' '], "-");
            let canonical = format!("zoidium:light-plus/{sub}");
            *plugin_object_type = Some(canonical.clone());
            extra_preserved.insert("type".to_owned(), Value::String(canonical));
            let (lt, name) = match sub.as_str() {
                "spot-light" | "spot" => (1u32, "Spot Light"),
                "point-light" | "point" => (2, "Point Light"),
                "infinite-light" | "directional-light" => (3, "Infinite Light"),
                "hemisphere-light" => (4, "Hemisphere Light"),
                "ambient-light" => (5, "Ambient Light"),
                "sun-light" => (3, "Sun Light"),
                "area-light" => (2, "Area Light"),
                "ies-light" => (2, "IES Light"),
                "portal-light" => (2, "Portal Light"),
                _ => (2, "Light"),
            };
            let mut light = parse_light_data(props, lt);
            if let Some(p) = props {
                if let Some(sky) = p.get("skyColor") {
                    light.color = parse_property_track(sky, PropertyValue::Color([1.0, 1.0, 1.0]));
                }
                if let Some(d) = prop_track_f64(p, "distance") {
                    light.distance = d;
                }
                if let Some(d) = prop_track_f64(p, "decay") {
                    light.decay = d;
                }
                if let Some(pen) = prop_track_f64(p, "penumbra") {
                    light.penumbra = pen;
                }
            }
            (name, [0.0, 10.0, 0.0], Object3DKind::Light(Box::new(light)))
        }
        // --- Particles / Particle+ ---
        s if s.starts_with("zoidium:particles-plus/") || s.eq_ignore_ascii_case("particles") => {
            if s.starts_with("zoidium:particles-plus/")
                || props.is_some_and(|p| p.contains_key("turbulence") || p.contains_key("drag"))
                || obj.contains_key("turbulence")
                || obj.contains_key("drag")
            {
                plugins.insert("particles-plus".to_owned());
            }
            if s.starts_with("zoidium:particles-plus/") {
                *plugin_object_type = Some(s.to_owned());
            }
            let mut particles = parse_particles_data(props);
            particles.sprite_preset = obj
                .get("_zoidiumParticlesPlusSprite")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(ToOwned::to_owned);
            (
                "Particles",
                [0.0, 0.0, 0.0],
                Object3DKind::Particles(Box::new(particles)),
            )
        }
        other => {
            if let Some((plugin_id, _)) = other
                .strip_prefix("zoidium:")
                .and_then(|r| r.split_once('/'))
                .filter(|(p, b)| !p.is_empty() && !b.is_empty())
            {
                plugins.insert(plugin_id.to_owned());
            }
            if let Some(arr) = obj
                .get("objects")
                .and_then(Value::as_array)
                .or_else(|| obj.get("children").and_then(Value::as_array))
            {
                *plugin_object_type = Some(other.to_owned());
                let custom_properties = parse_custom_properties_from_maps(obj, props);
                let mut children = Vec::new();
                for child in arr {
                    children.push(parse_object3d(child, plugins, warnings));
                }
                warnings.push(format!(
                    "preserved unknown container 3D object type {other:?} as Group"
                ));
                (
                    "Plugin Group",
                    [0.0, 0.0, 0.0],
                    Object3DKind::Group {
                        reflection_visibility: 0,
                        custom_properties,
                        children,
                    },
                )
            } else {
                warnings.push(format!(
                    "preserved unknown 3D object type {other:?} as Dummy"
                ));
                (
                    "3D Object",
                    [0.0, 0.0, 0.0],
                    Object3DKind::Dummy {
                        original_type: Some(other.to_owned()),
                        payload: raw_val.clone(),
                    },
                )
            }
        }
    }
}

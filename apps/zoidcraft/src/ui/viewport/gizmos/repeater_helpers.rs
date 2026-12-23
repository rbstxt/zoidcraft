use super::*;

pub(crate) const MAX_REPEATER_HELPER_POINTS: usize = zc_scene::MAX_REPEATS as usize;

pub(crate) const COLOR_REPEATER_POINT_FILL: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);

pub(crate) const COLOR_REPEATER_POINT_OUTLINE: Color32 = Color32::from_rgb(0xe0, 0xf2, 0xfe);

pub(crate) const REPEATER_POINT_RADIUS_PX: f32 = 3.5;

/// Repeater variant supported by the editor-only copy-origin helper overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeaterHelperKind {
    Step,
    Linear,
    Radial,
    Grid,
    Random,
    Echo,
}

/// Detects whether a 3D object kind is one of the 6 Repeater classes.
#[must_use]
pub(crate) fn detect_repeater_helper_kind(kind: &str) -> Option<RepeaterHelperKind> {
    let mut normalized = kind.trim().to_ascii_lowercase().replace('_', "-");
    if let Some(rest) = normalized.strip_prefix("zoidcraft:") {
        normalized = format!("zoidium:{rest}");
    }
    if let Some(rest) = normalized.strip_prefix("zoidium:effector-plus/") {
        normalized = format!("zoidium:repeater/{rest}");
    } else if let Some(rest) = normalized.strip_prefix("effector-plus/") {
        normalized = format!("zoidium:repeater/{rest}");
    } else if let Some(rest) = normalized.strip_prefix("repeater/") {
        normalized = format!("zoidium:repeater/{rest}");
    }
    match normalized.as_str() {
        "zoidium:repeater/repeater" | "repeater" | "step-repeater" => {
            Some(RepeaterHelperKind::Step)
        }
        "zoidium:repeater/linear-repeater" | "linear-repeater" => Some(RepeaterHelperKind::Linear),
        "zoidium:repeater/radial"
        | "zoidium:repeater/radial-repeater"
        | "radial-repeater"
        | "radial" => Some(RepeaterHelperKind::Radial),
        "zoidium:repeater/grid" | "zoidium:repeater/grid-repeater" | "grid-repeater" | "grid" => {
            Some(RepeaterHelperKind::Grid)
        }
        "zoidium:repeater/random-repeater" | "random-repeater" => Some(RepeaterHelperKind::Random),
        "zoidium:repeater/echo-repeater" | "echo-repeater" => Some(RepeaterHelperKind::Echo),
        _ => None,
    }
}

pub(crate) fn eval_prop_str_from_keys(
    props: &BTreeMap<String, SessionProperty>,
    keys: &[&str],
    local_frame: f64,
) -> Option<String> {
    for &key in keys {
        if let Some(prop) = props.get(key) {
            let val = if prop.keyframes.is_empty() {
                &prop.default_value
            } else if !prop.animated
                || prop.keyframes.len() == 1
                || local_frame <= prop.keyframes[0].frame
            {
                &prop.keyframes[0].value
            } else {
                let idx = prop
                    .keyframes
                    .partition_point(|k| k.frame <= local_frame)
                    .saturating_sub(1);
                &prop.keyframes[idx].value
            };
            if let Some(s) = val.as_str() {
                return Some(s.to_owned());
            }
        }
    }
    None
}

pub(crate) fn eval_prop_bool_from_keys(
    props: &BTreeMap<String, SessionProperty>,
    keys: &[&str],
    local_frame: f64,
    default: bool,
) -> bool {
    if let Some(s) = eval_prop_str_from_keys(props, keys, local_frame) {
        return match s.trim().to_ascii_lowercase().as_str() {
            "0" | "false" | "no" | "off" => false,
            "1" | "true" | "yes" | "on" => true,
            _ => default,
        };
    }
    let (v, _, found) =
        eval_prop_from_keys_scalar(props, keys, local_frame, if default { 1.0 } else { 0.0 });
    if found { v >= 0.5 } else { default }
}

pub(crate) fn eval_prop_u32_from_keys(
    props: &BTreeMap<String, SessionProperty>,
    keys: &[&str],
    local_frame: f64,
    default: u32,
) -> u32 {
    let (v, _, _) = eval_prop_from_keys_scalar(props, keys, local_frame, f64::from(default));
    if v.is_finite() {
        v.round().clamp(0.0, f64::from(u32::MAX)) as u32
    } else {
        default
    }
}

pub(crate) fn eval_prop_i32_from_keys(
    props: &BTreeMap<String, SessionProperty>,
    keys: &[&str],
    local_frame: f64,
    default: i32,
) -> i32 {
    let (v, _, _) = eval_prop_from_keys_scalar(props, keys, local_frame, f64::from(default));
    if v.is_finite() {
        v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        default
    }
}

pub(crate) fn eval_prop_vec3_or_scalar(
    props: &BTreeMap<String, SessionProperty>,
    keys: &[&str],
    local_frame: f64,
    default: Vec3,
) -> Vec3 {
    for &key in keys {
        if let Some(prop) = props.get(key) {
            let sample = if prop.keyframes.is_empty() {
                &prop.default_value
            } else {
                &prop.keyframes[0].value
            };
            if sample.is_array() {
                return eval_prop_vec3(prop, local_frame, default);
            }
            if sample.is_number() {
                let s = eval_prop_scalar(prop, local_frame, f64::from(default.x)) as f32;
                return Vec3::splat(s);
            }
        }
    }
    default
}

/// Computes every repeater copy's local-space origin (up to 128 copies, matching `MAX_REPEATS`).
#[must_use]
pub(crate) fn compute_repeater_copy_origins_local(
    obj: &SessionObject3D,
    local_frame: f64,
) -> Vec<Vec3> {
    let Some(base_kind) = detect_repeater_helper_kind(&obj.kind) else {
        return Vec::new();
    };
    let props = &obj.properties;
    let kind = match base_kind {
        RepeaterHelperKind::Radial | RepeaterHelperKind::Grid => base_kind,
        other => match eval_prop_str_from_keys(props, &["mode", "repeaterMode"], local_frame)
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("linear" | "1") => RepeaterHelperKind::Linear,
            Some("random" | "2") => RepeaterHelperKind::Random,
            Some("echo" | "3") => RepeaterHelperKind::Echo,
            Some("step" | "0") => RepeaterHelperKind::Step,
            _ => other,
        },
    };

    match kind {
        RepeaterHelperKind::Step => {
            let count =
                eval_prop_u32_from_keys(props, &["count", "copies", "repeats"], local_frame, 5)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let step = eval_prop_from_keys_vec3(
                props,
                &[
                    "positionStep",
                    "position_step",
                    "offsetPosition",
                    "offset_position",
                    "offset",
                    "positionOffset",
                ],
                local_frame,
                Vec3::new(10.0, 0.0, 0.0),
            );
            (0..count).map(|i| step * (i as f32)).collect()
        }
        RepeaterHelperKind::Linear => {
            let count =
                eval_prop_u32_from_keys(props, &["count", "copies", "repeats"], local_frame, 5)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let end_pos = eval_prop_from_keys_vec3(
                props,
                &[
                    "positionEnd",
                    "position_end",
                    "endPosition",
                    "offsetPosition",
                    "offset_position",
                    "offset",
                ],
                local_frame,
                Vec3::new(40.0, 0.0, 0.0),
            );
            (0..count)
                .map(|i| {
                    let amount = if count > 1 {
                        i as f32 / (count - 1) as f32
                    } else {
                        0.0
                    };
                    end_pos * amount
                })
                .collect()
        }
        RepeaterHelperKind::Radial => {
            let count =
                eval_prop_u32_from_keys(props, &["count", "copies", "repeats"], local_frame, 8)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let radius = eval_prop_from_keys_scalar(props, &["radius"], local_frame, 28.0).0 as f32;
            let has_sweep = props.contains_key("sweep");
            let has_end_angle = props.contains_key("endAngle") || props.contains_key("end_angle");
            let raw_start =
                eval_prop_from_keys_scalar(props, &["startAngle", "start_angle"], local_frame, 0.0)
                    .0 as f32;

            let (start_rad, span_rad) = if has_sweep && !has_end_angle {
                let raw_sweep = eval_prop_from_keys_scalar(
                    props,
                    &["sweep"],
                    local_frame,
                    f64::from(std::f32::consts::TAU),
                )
                .0 as f32;
                let degrees_mode = raw_sweep.abs() > std::f32::consts::TAU * 2.0 + 1e-3;
                if degrees_mode {
                    (raw_start.to_radians(), raw_sweep.to_radians())
                } else {
                    (raw_start, raw_sweep)
                }
            } else if has_end_angle {
                let raw_end = eval_prop_from_keys_scalar(
                    props,
                    &["endAngle", "end_angle"],
                    local_frame,
                    360.0,
                )
                .0 as f32;
                let s_rad = raw_start.to_radians();
                (s_rad, raw_end.to_radians() - s_rad)
            } else {
                let s_rad = if raw_start.abs() > std::f32::consts::TAU + 1e-3 {
                    raw_start.to_radians()
                } else {
                    raw_start
                };
                (s_rad, std::f32::consts::TAU)
            };

            // Plane indices match Zoidium: 0 = XY, 1 = XZ, 2 = YZ.
            // Axis indices match ZoidCraft defaults: 0 = X (YZ plane), 1 = Y (XZ plane), 2 = Z (XY plane).
            let plane = if props.contains_key("plane") {
                if let Some(s) = eval_prop_str_from_keys(props, &["plane"], local_frame) {
                    match s.trim().to_ascii_lowercase().as_str() {
                        "xy" | "0" => 0u32,
                        "yz" | "2" => 2u32,
                        _ => 1u32,
                    }
                } else {
                    eval_prop_u32_from_keys(props, &["plane"], local_frame, 1).min(2)
                }
            } else if props.contains_key("axis") {
                if let Some(s) = eval_prop_str_from_keys(props, &["axis"], local_frame) {
                    match s.trim().to_ascii_lowercase().as_str() {
                        "x" | "0" => 2u32,
                        "y" | "1" => 1u32,
                        _ => 0u32,
                    }
                } else {
                    match eval_prop_u32_from_keys(props, &["axis"], local_frame, 2) {
                        0 => 2u32,
                        1 => 1u32,
                        _ => 0u32,
                    }
                }
            } else {
                0u32
            };

            let full_circle = (span_rad.abs() - std::f32::consts::TAU).abs() < 1e-3;
            (0..count)
                .map(|i| {
                    let t = if count <= 1 {
                        0.0
                    } else if full_circle {
                        i as f32 / count as f32
                    } else {
                        i as f32 / (count - 1) as f32
                    };
                    let angle = start_rad + span_rad * t;
                    let (s, c) = angle.sin_cos();
                    match plane {
                        0 => Vec3::new(c * radius, s * radius, 0.0),
                        2 => Vec3::new(0.0, c * radius, s * radius),
                        _ => Vec3::new(c * radius, 0.0, s * radius),
                    }
                })
                .collect()
        }
        RepeaterHelperKind::Grid => {
            let nx =
                eval_prop_u32_from_keys(props, &["countX", "count_x", "xCount"], local_frame, 3)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let ny =
                eval_prop_u32_from_keys(props, &["countY", "count_y", "yCount"], local_frame, 3)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let nz =
                eval_prop_u32_from_keys(props, &["countZ", "count_z", "zCount"], local_frame, 1)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let spacing_v = eval_prop_vec3_or_scalar(
                props,
                &["spacing", "gridSpacing", "step"],
                local_frame,
                Vec3::splat(16.0),
            );
            let sp_x = eval_prop_from_keys_scalar(
                props,
                &["spacingX", "spacing_x"],
                local_frame,
                f64::from(spacing_v.x),
            )
            .0 as f32;
            let sp_y = eval_prop_from_keys_scalar(
                props,
                &["spacingY", "spacing_y"],
                local_frame,
                f64::from(spacing_v.y),
            )
            .0 as f32;
            let sp_z = eval_prop_from_keys_scalar(
                props,
                &["spacingZ", "spacing_z"],
                local_frame,
                f64::from(spacing_v.z),
            )
            .0 as f32;
            let centered = eval_prop_bool_from_keys(props, &["centered"], local_frame, true);
            let center_x = if centered {
                (nx as f32 - 1.0) * 0.5
            } else {
                0.0
            };
            let center_y = if centered {
                (ny as f32 - 1.0) * 0.5
            } else {
                0.0
            };
            let center_z = if centered {
                (nz as f32 - 1.0) * 0.5
            } else {
                0.0
            };

            let total_cap = (nx as usize)
                .saturating_mul(ny as usize)
                .saturating_mul(nz as usize)
                .min(MAX_REPEATER_HELPER_POINTS);
            let mut out = Vec::with_capacity(total_cap);
            'grid: for iz in 0..nz {
                let oz = (iz as f32 - center_z) * sp_z;
                for iy in 0..ny {
                    let oy = (iy as f32 - center_y) * sp_y;
                    for ix in 0..nx {
                        if out.len() >= total_cap {
                            break 'grid;
                        }
                        let ox = (ix as f32 - center_x) * sp_x;
                        out.push(Vec3::new(ox, oy, oz));
                    }
                }
            }
            out
        }
        RepeaterHelperKind::Random => {
            let count =
                eval_prop_u32_from_keys(props, &["count", "copies", "repeats"], local_frame, 5)
                    .clamp(1, zc_scene::MAX_REPEATS);
            let position_min = eval_prop_from_keys_vec3(
                props,
                &["positionMin", "position_min"],
                local_frame,
                Vec3::splat(-10.0),
            );
            let position_max = eval_prop_from_keys_vec3(
                props,
                &["positionMax", "position_max"],
                local_frame,
                Vec3::splat(10.0),
            );
            let seed = eval_prop_i32_from_keys(props, &["seed"], local_frame, 1);
            let params = zc_scene::RepeaterParams {
                mode: zc_scene::RepeaterMode::Random,
                count,
                position_min,
                position_max,
                seed,
                ..zc_scene::RepeaterParams::default()
            };
            (0..count)
                .map(|i| zc_scene::repeater_instance_transform(&params, i).position)
                .collect()
        }
        RepeaterHelperKind::Echo => {
            let count =
                eval_prop_u32_from_keys(props, &["count", "copies", "repeats"], local_frame, 5)
                    .clamp(1, zc_scene::MAX_REPEATS);
            vec![Vec3::ZERO; count as usize]
        }
    }
}

/// Computes every repeater copy's world-space origin by transforming local copy origins
/// through the repeater's world matrix.
#[must_use]
pub(crate) fn compute_repeater_copy_origins_world(
    obj: &SessionObject3D,
    world: Mat4,
    local_frame: f64,
) -> Vec<Vec3> {
    compute_repeater_copy_origins_local(obj, local_frame)
        .into_iter()
        .map(|p| world.transform_point3(p))
        .collect()
}

pub(crate) fn paint_repeater_helper_points(
    painter: &egui::Painter,
    cam: &ResolvedCamera3D,
    canvas_rect: Rect,
    visible_canvas: Rect,
    world_points: &[Vec3],
) {
    let bounds = visible_canvas.expand(8.0);
    let halo_col = Color32::from_rgba_unmultiplied(11, 18, 32, 185);
    let outline_col = Color32::from_rgba_unmultiplied(
        COLOR_REPEATER_POINT_OUTLINE.r(),
        COLOR_REPEATER_POINT_OUTLINE.g(),
        COLOR_REPEATER_POINT_OUTLINE.b(),
        235,
    );
    let fill_col = Color32::from_rgba_unmultiplied(
        COLOR_REPEATER_POINT_FILL.r(),
        COLOR_REPEATER_POINT_FILL.g(),
        COLOR_REPEATER_POINT_FILL.b(),
        245,
    );
    for &wp in world_points.iter().take(MAX_REPEATER_HELPER_POINTS) {
        if let Some(sp) = cam.project_world_point(wp, canvas_rect)
            && bounds.contains(sp)
        {
            painter.circle_filled(sp, REPEATER_POINT_RADIUS_PX + 1.1, halo_col);
            painter.circle(
                sp,
                REPEATER_POINT_RADIUS_PX,
                fill_col,
                Stroke::new(1.0, outline_col),
            );
        }
    }
}

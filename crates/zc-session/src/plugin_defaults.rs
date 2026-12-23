use std::collections::BTreeMap;

use serde_json::{Value, json};
use zc_expr::expresstext::{EffectorKind, EtInput, LETTERS_MODE_KEY, ROTATION_ORDER_KEY};

use crate::{SessionKeyframe, SessionProperty, SessionValueKind, property_track_to_session};

/// Canonical 200x200 centered rectangle path commands for newly created `Shape2D` layers
/// (matching CM3/OpenType `{ commands: [...] }` consumed by `zc_render::engine`).
#[must_use]
pub(crate) fn default_shape2d_rectangle_path() -> Value {
    json!({
        "commands": [
            { "type": "M", "x": -100.0, "y": -100.0 },
            { "type": "L", "x": 100.0, "y": -100.0 },
            { "type": "L", "x": 100.0, "y": 100.0 },
            { "type": "L", "x": -100.0, "y": 100.0 },
            { "type": "Z" }
        ]
    })
}

/// Returns `true` for all 9 Repeater & Effector+ classes (hyphenated or underscored).
#[must_use]
pub(crate) fn is_3d_repeater_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase();
    low.starts_with("zoidium:repeater/") || low.starts_with("zoidcraft:repeater/")
}

/// Returns `true` for all 7 Text+ 3D modifier group classes (hyphenated or underscored).
#[must_use]
pub(crate) fn is_3d_text_plus_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase();
    low.starts_with("zoidium:text-plus/")
        || low.starts_with("zoidcraft:text-plus/")
        || low.starts_with("zoidium:text_plus/")
}

/// Returns `true` for all 12 ExpressText+ 3D container/effector classes (hyphenated or underscored).
#[must_use]
pub(crate) fn is_3d_expresstext_plus_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase();
    low.starts_with("zoidium:expresstext-plus/")
        || low.starts_with("zoidcraft:expresstext-plus/")
        || low.starts_with("zoidium:expresstext_plus/")
}

/// Returns `true` for Optical Flares 3D object kinds (canonical or alias).
#[must_use]
pub(crate) fn is_3d_optical_flare_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    low.starts_with("zoidium:optical-flares/") || low.starts_with("zoidcraft:optical-flares/")
}

/// Returns `true` for Trapcode Suite / Trapcode 3D object kinds.
#[must_use]
pub(crate) fn is_3d_trapcode_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    low.starts_with("zoidium:trapcode-suite/")
        || low.starts_with("zoidium:trapcode/")
        || low.starts_with("zoidcraft:trapcode-suite/")
        || low.starts_with("zoidcraft:trapcode/")
}

/// Returns `true` for Light+ 3D light object kinds.
#[must_use]
pub(crate) fn is_3d_light_plus_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    low.starts_with("zoidium:light-plus/") || low.starts_with("zoidcraft:light-plus/")
}

/// Returns `true` for Camera+ 3D camera object kinds.
#[must_use]
pub(crate) fn is_3d_camera_plus_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    matches!(
        low.as_str(),
        "zoidium:camera-plus/camera"
            | "zoidium:camera-plus/camera-plus"
            | "zoidcraft:camera-plus/camera"
            | "zoidcraft:camera-plus/camera-plus"
    )
}

/// Returns `true` for any 3D object kind that acts as a parent container (`Object3DKind::Group`).
#[must_use]
pub(crate) fn is_3d_container_kind(kind: &str) -> bool {
    kind == "group"
        || is_3d_repeater_kind(kind)
        || is_3d_text_plus_kind(kind)
        || is_3d_expresstext_plus_kind(kind)
}

/// Returns `true` for Geometry+ custom procedural shapes stored via preserved plugin properties
/// (`lathe`, `superquadric`).
#[must_use]
pub(crate) fn is_3d_geometry_plus_custom_kind(kind: &str) -> bool {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    matches!(
        low.as_str(),
        "zoidium:geometry-plus/lathe"
            | "zoidcraft:geometry-plus/lathe"
            | "zoidium:geometry-plus/superquadric"
            | "zoidcraft:geometry-plus/superquadric"
    )
}

/// Returns `true` for plugin 3D objects whose custom parameters live in `Object3D.preserved["property.*"]`.
#[must_use]
pub(crate) fn uses_preserved_plugin_properties(kind: &str) -> bool {
    is_3d_repeater_kind(kind)
        || is_3d_text_plus_kind(kind)
        || is_3d_expresstext_plus_kind(kind)
        || is_3d_optical_flare_kind(kind)
        || is_3d_trapcode_kind(kind)
        || is_3d_geometry_plus_custom_kind(kind)
}

/// Normalizes a 3D plugin object kind to its canonical hyphenated Zoidium ID while
/// accepting underscore and legacy aliases gracefully.
///
/// For Geometry+ polyhedron sub-aliases (`tetrahedron`, `octahedron`, `icosahedron`, `dodecahedron`),
/// returns `(canonical_kind, Some(shape_index))` where `0=tetra, 1=octa, 2=icosa, 3=dodeca`.
#[must_use]
/// True when a 3D object kind string names an API-1 plugin geometry contribution
/// (`plugin-id/contribution-id`). Zoidium built-ins always carry a `:` namespace prefix,
/// so they can never collide with this rule.
pub(crate) fn is_plugin_geometry_object_kind(kind: &str) -> bool {
    if kind.contains(':') {
        return false;
    }
    let Some((ns, sub)) = kind.split_once('/') else {
        return false;
    };
    zc_plugin::is_valid_plugin_id(ns) && zc_plugin::is_valid_contribution_id(sub)
}

/// Resolves a bare `plugin-id/contribution-id` effect kind to the API-1 audio contribution
/// of an enabled plugin, if one exists.
pub fn find_plugin_audio_contribution<'a>(
    plugins: &'a zc_plugin::PluginRegistry,
    kind: &str,
) -> Option<(
    &'a zc_plugin::LoadedApiPlugin,
    &'a zc_plugin::AudioContribution,
)> {
    let bare = kind
        .strip_prefix("zoidium:")
        .or_else(|| kind.strip_prefix("zoidcraft:"))
        .unwrap_or(kind);
    let (plugin_id, contribution) = bare.split_once('/')?;
    if !plugins.is_enabled(plugin_id) {
        return None;
    }
    let plugin = plugins.api_plugin(plugin_id)?;
    let audio = plugin
        .manifest
        .contributes
        .audio
        .iter()
        .find(|a| a.id == contribution)?;
    Some((plugin, audio))
}

pub(crate) fn canonicalize_object_3d_kind(raw: &str) -> (String, Option<u32>) {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();

    if let Some(rest) = lower
        .strip_prefix("zoidium:")
        .or_else(|| lower.strip_prefix("zoidcraft:"))
        && let Some((ns_raw, sub_raw)) = rest.split_once('/')
    {
        let ns = ns_raw.replace('_', "-");
        let sub = sub_raw.replace('_', "-");
        match ns.as_str() {
            "repeater" => {
                let canonical_sub = match sub.as_str() {
                    "repeater" | "step-repeater" => "repeater",
                    "linear-repeater" | "linear" => "linear-repeater",
                    "random-repeater" | "random" => "random-repeater",
                    "echo-repeater" | "echo" => "echo-repeater",
                    "radial" | "radial-repeater" => "radial",
                    "grid" | "grid-repeater" => "grid",
                    "twist" => "twist",
                    "warp" => "warp",
                    "shear" => "shear",
                    "voronoi-fracture" | "fracture" => "voronoi-fracture",
                    "plain" | "plain-effector" => "plain",
                    "delay" | "delay-effector" => "delay",
                    other => return (format!("zoidium:repeater/{other}"), None),
                };
                return (format!("zoidium:repeater/{canonical_sub}"), None);
            }
            "geometry-plus" => match sub.as_str() {
                "rounded-box" => return ("zoidium:geometry-plus/rounded-box".to_owned(), None),
                "polyhedron" => return ("zoidium:geometry-plus/polyhedron".to_owned(), None),
                "tetrahedron" => return ("zoidium:geometry-plus/polyhedron".to_owned(), Some(0)),
                "octahedron" => return ("zoidium:geometry-plus/polyhedron".to_owned(), Some(1)),
                "icosahedron" => return ("zoidium:geometry-plus/polyhedron".to_owned(), Some(2)),
                "dodecahedron" => return ("zoidium:geometry-plus/polyhedron".to_owned(), Some(3)),
                "cone" => return ("zoidium:geometry-plus/cone".to_owned(), None),
                "capsule" => return ("zoidium:geometry-plus/capsule".to_owned(), None),
                "tube" => return ("zoidium:geometry-plus/tube".to_owned(), None),
                "gear" => return ("zoidium:geometry-plus/gear".to_owned(), None),
                "helix" => return ("zoidium:geometry-plus/helix".to_owned(), None),
                "spline" => return ("zoidium:geometry-plus/spline".to_owned(), None),
                "torus-knot" => return ("zoidium:geometry-plus/torus-knot".to_owned(), None),
                "lathe" => return ("zoidium:geometry-plus/lathe".to_owned(), None),
                "superquadric" => return ("zoidium:geometry-plus/superquadric".to_owned(), None),
                other => return (format!("zoidium:geometry-plus/{other}"), None),
            },
            "camera-plus" => match sub.as_str() {
                "camera" | "camera-plus" => {
                    return ("zoidium:camera-plus/camera".to_owned(), None);
                }
                other => return (format!("zoidium:camera-plus/{other}"), None),
            },
            "text-plus" => {
                let canonical_sub = match sub.as_str() {
                    "text-plus" | "container" => "text-plus",
                    "gradient-transform" => "gradient-transform",
                    "character-shake" => "character-shake",
                    "selected-transform" => "selected-transform",
                    "selected-shake" => "selected-shake",
                    "random-scatter" => "random-scatter",
                    "character-material" => "character-material",
                    other => return (format!("zoidium:text-plus/{other}"), None),
                };
                return (format!("zoidium:text-plus/{canonical_sub}"), None);
            }
            "expresstext-plus" => {
                let canonical_sub = match sub.as_str() {
                    "expresstext" | "expresstext-plus" => "expresstext",
                    "shake" => "shake",
                    "plain" => "plain",
                    "random" => "random",
                    "formula" => "formula",
                    "delay" => "delay",
                    "spline" => "spline",
                    "orbit" => "orbit",
                    "repeater" => "repeater",
                    "twist" => "twist",
                    "wrap" | "warp" => "wrap",
                    "voronoi" | "voronoi-fracture" => "voronoi",
                    other => return (format!("zoidium:expresstext-plus/{other}"), None),
                };
                return (format!("zoidium:expresstext-plus/{canonical_sub}"), None);
            }
            "optical-flares" => {
                return ("zoidium:optical-flares/flare".to_owned(), None);
            }
            "trapcode" | "trapcode-suite" => {
                let canonical_ns = if ns == "trapcode" {
                    "trapcode-suite"
                } else {
                    ns.as_str()
                };
                return (format!("zoidium:{canonical_ns}/{sub}"), None);
            }
            "light-plus" => {
                return (format!("zoidium:light-plus/{sub}"), None);
            }
            _ => return (format!("zoidium:{ns}/{sub}"), None),
        }
    }

    if lower == "text3d" {
        return ("text_3d".to_owned(), None);
    }

    match lower.as_str() {
        "radial-repeater" | "radial_repeater" => {
            return ("zoidium:repeater/radial".to_owned(), None);
        }
        "grid-repeater" | "grid_repeater" => {
            return ("zoidium:repeater/grid".to_owned(), None);
        }
        "light" => return ("light".to_owned(), None),
        "spotlight" | "spot-light" | "spot_light" => return ("spot_light".to_owned(), None),
        "pointlight" | "point-light" | "point_light" => return ("point_light".to_owned(), None),
        "directionallight" | "directional-light" | "directional_light" => {
            return ("directional_light".to_owned(), None);
        }
        "hemispherelight" | "hemisphere-light" | "hemisphere_light" => {
            return ("hemisphere_light".to_owned(), None);
        }
        "ambientlight" | "ambient-light" | "ambient_light" => {
            return ("ambient_light".to_owned(), None);
        }
        _ => {}
    }

    (trimmed.to_owned(), None)
}

/// Resolves the `LightKind` for a Trapcode or Light+ light subtype, or `None` if not a light.
#[must_use]
pub(crate) fn plugin_light_kind(kind: &str) -> Option<zc_project::LightKind> {
    let low = kind.trim().to_ascii_lowercase().replace('_', "-");
    if let Some(sub) = low
        .strip_prefix("zoidium:trapcode-suite/")
        .or_else(|| low.strip_prefix("zoidium:trapcode/"))
    {
        return match sub {
            "spot-light" => Some(zc_project::LightKind::Spot),
            "point-light" | "area-light" | "ies-light" | "portal-light" => {
                Some(zc_project::LightKind::Point)
            }
            "infinite-light" | "sun-light" | "directional-light" => {
                Some(zc_project::LightKind::Directional)
            }
            "hemisphere-light" => Some(zc_project::LightKind::Hemisphere),
            "ambient-light" => Some(zc_project::LightKind::Ambient),
            _ => None,
        };
    }
    if let Some(sub) = low.strip_prefix("zoidium:light-plus/") {
        return Some(match sub {
            "point-light" | "point" | "area-light" | "ies-light" | "portal-light" => {
                zc_project::LightKind::Point
            }
            "directional-light" | "directional" | "sun-light" | "infinite-light" => {
                zc_project::LightKind::Directional
            }
            "hemisphere-light" | "hemisphere" => zc_project::LightKind::Hemisphere,
            "ambient-light" | "ambient" => zc_project::LightKind::Ambient,
            _ => zc_project::LightKind::Spot,
        });
    }
    None
}

/// Default starter `ParticlesData` with crisp, non-whiteout particle sizing and emission.
#[must_use]
pub(crate) fn default_particles_data() -> zc_project::ParticlesData {
    zc_project::ParticlesData {
        time: zc_project::PropertyTrack::number_with_expr(0.0, "time"),
        color: vec![
            zc_project::GradientStop {
                position: 0.0,
                color: "rgba(255,255,255,1.0)".to_owned(),
            },
            zc_project::GradientStop {
                position: 1.0,
                color: "rgba(255,255,255,0.0)".to_owned(),
            },
        ],
        size: vec![
            zc_project::GradientStop {
                position: 0.0,
                color: "rgba(14,14,14,1.0)".to_owned(),
            },
            zc_project::GradientStop {
                position: 1.0,
                color: "rgba(4,4,4,1.0)".to_owned(),
            },
        ],
        number: 400,
        rate: 200.0,
        lifetime: 3.0,
        pdist: 0,
        ipos: [0.0, 0.0, 0.0],
        pspread: [20.0, 20.0, 20.0],
        iradius: 0.0,
        rspread: 0.0,
        vdist: 0,
        ivel: [0.0, 0.0, 0.0],
        vspread: [100.0, 100.0, 100.0],
        irvel: 0.0,
        rvspread: 0.0,
        accel: [0.0, 0.0, 0.0],
        iang: 0.0,
        aspread: 0.0,
        angvel: 0.0,
        avspread: 0.0,
        blending: 0,
        texture: None,
        sprite_preset: Some("circle_soft".to_owned()),
    }
}

/// Inserts all 10 standard Effector+ field defaults into a session object's property map.
pub(crate) fn insert_default_field_properties(props: &mut BTreeMap<String, SessionProperty>) {
    props.insert(
        "field".to_owned(),
        SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
    );
    props.insert(
        "fieldPosition".to_owned(),
        SessionProperty::static_value_with_kind(json!([0.0, 0.0, 0.0]), SessionValueKind::Vec3),
    );
    props.insert(
        "fieldRotation".to_owned(),
        SessionProperty::static_value_with_kind(json!([0.0, 0.0, 0.0]), SessionValueKind::Vec3),
    );
    props.insert(
        "fieldScale".to_owned(),
        SessionProperty::static_value_with_kind(
            json!([100.0, 100.0, 100.0]),
            SessionValueKind::Vec3,
        ),
    );
    props.insert(
        "fieldFalloff".to_owned(),
        SessionProperty::static_value(json!(100.0)),
    );
    props.insert(
        "fieldCurve".to_owned(),
        SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
    );
    props.insert(
        "fieldInvert".to_owned(),
        SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
    );
    props.insert(
        "fieldSweep".to_owned(),
        SessionProperty::static_value(json!(100.0)),
    );
    props.insert(
        "fieldNoiseScale".to_owned(),
        SessionProperty::static_value(json!(100.0)),
    );
    props.insert(
        "fieldNoiseEvolution".to_owned(),
        SessionProperty::static_value(json!(0.0)),
    );
    props.insert(
        "fieldNoiseSpeed".to_owned(),
        SessionProperty::static_value(json!(0.0)),
    );
}

/// Inserts default properties for all 9 Repeater & Effector+ classes (never adding PBR material).
pub(crate) fn insert_default_repeater_properties(
    canonical_kind: &str,
    props: &mut BTreeMap<String, SessionProperty>,
) {
    match canonical_kind {
        "zoidium:repeater/repeater" => {
            props.insert("count".to_owned(), SessionProperty::static_value(json!(5)));
            props.insert(
                "positionStep".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([10.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationStep".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleStep".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:repeater/linear-repeater" => {
            props.insert("count".to_owned(), SessionProperty::static_value(json!(5)));
            props.insert(
                "positionEnd".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([40.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationEnd".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleEnd".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:repeater/random-repeater" => {
            props.insert("count".to_owned(), SessionProperty::static_value(json!(5)));
            props.insert("seed".to_owned(), SessionProperty::static_value(json!(1)));
            props.insert(
                "positionMin".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([-10.0, -10.0, -10.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "positionMax".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([10.0, 10.0, 10.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationMin".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationMax".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleMin".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleMax".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:repeater/echo-repeater" => {
            props.insert("count".to_owned(), SessionProperty::static_value(json!(5)));
            props.insert(
                "delay".to_owned(),
                SessionProperty::static_value(json!(5.0)),
            );
        }
        "zoidium:repeater/radial" => {
            props.insert("count".to_owned(), SessionProperty::static_value(json!(8)));
            props.insert(
                "radius".to_owned(),
                SessionProperty::static_value(json!(28.0)),
            );
            props.insert(
                "startAngle".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "endAngle".to_owned(),
                SessionProperty::static_value(json!(360.0)),
            );
            props.insert(
                "alignToCircle".to_owned(),
                SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
            );
            props.insert(
                "axis".to_owned(),
                SessionProperty::static_value_with_kind(json!(2), SessionValueKind::Option),
            );
        }
        "zoidium:repeater/grid" => {
            props.insert("countX".to_owned(), SessionProperty::static_value(json!(3)));
            props.insert("countY".to_owned(), SessionProperty::static_value(json!(3)));
            props.insert("countZ".to_owned(), SessionProperty::static_value(json!(1)));
            props.insert(
                "spacing".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([16.0, 16.0, 16.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:repeater/twist" => {
            props.insert(
                "angle".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "axis".to_owned(),
                SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
            );
            props.insert(
                "offset".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "subdivision".to_owned(),
                SessionProperty::static_value(json!(1)),
            );
            insert_default_field_properties(props);
        }
        "zoidium:repeater/warp" => {
            props.insert(
                "amount".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "axis".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "offset".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "subdivision".to_owned(),
                SessionProperty::static_value(json!(4)),
            );
            insert_default_field_properties(props);
        }
        "zoidium:repeater/shear" => {
            props.insert(
                "axis".to_owned(),
                SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
            );
            props.insert(
                "direction".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "subdivision".to_owned(),
                SessionProperty::static_value(json!(4)),
            );
            props.insert(
                "amount".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "pivot".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            insert_default_field_properties(props);
        }
        "zoidium:repeater/voronoi-fracture" => {
            props.insert(
                "fractureMode".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "characters".to_owned(),
                SessionProperty::static_value_with_kind(json!(""), SessionValueKind::Text),
            );
            props.insert(
                "invertCharacters".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert("cells".to_owned(), SessionProperty::static_value(json!(24)));
            props.insert("seed".to_owned(), SessionProperty::static_value(json!(1)));
            props.insert(
                "closed".to_owned(),
                SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
            );
            props.insert(
                "distribution".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "cellScale".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([100.0, 100.0, 100.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "distance".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "scatter".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "offset".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert("spin".to_owned(), SessionProperty::static_value(json!(0.0)));
            props.insert(
                "fragmentDirection".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "fragmentRotation".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "fragmentScale".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "gravity".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "randomness".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "colors".to_owned(),
                SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
            );
            insert_default_field_properties(props);
        }
        "zoidium:repeater/plain" => {
            props.insert(
                "positionOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "uniformScale".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            insert_default_field_properties(props);
        }
        "zoidium:repeater/delay" => {
            props.insert(
                "mode".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "strength".to_owned(),
                SessionProperty::static_value(json!(75.0)),
            );
            props.insert(
                "window".to_owned(),
                SessionProperty::static_value(json!(12)),
            );
            props.insert(
                "springDamping".to_owned(),
                SessionProperty::static_value(json!(3.0)),
            );
            props.insert(
                "springCycles".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
        }
        _ => {}
    }
}

/// Inserts default properties for all 7 Text+ 3D modifier groups (never adding PBR material).
pub(crate) fn insert_default_text_plus_properties(
    canonical_kind: &str,
    props: &mut BTreeMap<String, SessionProperty>,
) {
    match canonical_kind {
        "zoidium:text-plus/text-plus" => {
            props.insert(
                "strength".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
            props.insert(
                "positionOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:text-plus/gradient-transform" => {
            props.insert(
                "strength".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
            props.insert(
                "reverse".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "startPosition".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "endPosition".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "startRotation".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "endRotation".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "startScale".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "endScale".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:text-plus/character-shake" => {
            props.insert(
                "shakeAmplitude".to_owned(),
                SessionProperty::static_value(json!(0.25)),
            );
            props.insert(
                "shakePeriod".to_owned(),
                SessionProperty::static_value(json!(24.0)),
            );
            props.insert(
                "shakePhase".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "shakeAxis".to_owned(),
                SessionProperty::static_value(json!(2)),
            );
            props.insert(
                "shakeDelayPerCharacter".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "shakeDelayOrder".to_owned(),
                SessionProperty::static_value(json!(0)),
            );
            props.insert(
                "shakeRandomSeed".to_owned(),
                SessionProperty::static_value(json!(1)),
            );
        }
        "zoidium:text-plus/selected-transform" => {
            props.insert(
                "strength".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
            props.insert(
                "characterNumbers".to_owned(),
                SessionProperty::static_value_with_kind(json!("1"), SessionValueKind::Text),
            );
            props.insert(
                "positionOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:text-plus/selected-shake" => {
            props.insert(
                "characterNumbers".to_owned(),
                SessionProperty::static_value_with_kind(json!("1"), SessionValueKind::Text),
            );
            props.insert(
                "shakeAmplitude".to_owned(),
                SessionProperty::static_value(json!(0.25)),
            );
            props.insert(
                "shakePeriod".to_owned(),
                SessionProperty::static_value(json!(24.0)),
            );
            props.insert(
                "shakePhase".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "shakeAxis".to_owned(),
                SessionProperty::static_value(json!(2)),
            );
            props.insert(
                "shakeDelayPerCharacter".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "shakeDelayOrder".to_owned(),
                SessionProperty::static_value(json!(0)),
            );
            props.insert(
                "shakeRandomSeed".to_owned(),
                SessionProperty::static_value(json!(1)),
            );
        }
        "zoidium:text-plus/random-scatter" => {
            props.insert(
                "strength".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
            props.insert("seed".to_owned(), SessionProperty::static_value(json!(1)));
            props.insert(
                "positionRange".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "rotationRange".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "scaleRange".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
        }
        "zoidium:text-plus/character-material" => {
            // Empty means every character.
            props.insert(
                "characterNumbers".to_owned(),
                SessionProperty::static_value_with_kind(json!(""), SessionValueKind::Text),
            );
            props.insert(
                "bevelMaterial".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
        }
        _ => {}
    }
}

/// Inserts default properties for Optical Flares 3D object.
pub(crate) fn insert_default_optical_flare_properties(
    props: &mut BTreeMap<String, SessionProperty>,
) {
    props.insert(
        "flareColor".to_owned(),
        SessionProperty::static_value_with_kind(json!([1.0, 0.92, 0.8]), SessionValueKind::Color),
    );
    props.insert(
        "brightness".to_owned(),
        SessionProperty::static_value(json!(1.0)),
    );
    props.insert("size".to_owned(), SessionProperty::static_value(json!(1.0)));
    props.insert(
        "anamorphic".to_owned(),
        SessionProperty::static_value(json!(0.5)),
    );
    props.insert("ghosts".to_owned(), SessionProperty::static_value(json!(4)));
    props.insert(
        "starburstRays".to_owned(),
        SessionProperty::static_value(json!(8)),
    );
    props.insert(
        "ringIntensity".to_owned(),
        SessionProperty::static_value(json!(0.4)),
    );
    props.insert(
        "occlusion".to_owned(),
        SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
    );
    props.insert(
        "angle".to_owned(),
        SessionProperty::static_value(json!(0.0)),
    );
}

/// Inserts default properties for Trapcode Suite Particular / Form / Plexus objects.
pub(crate) fn insert_default_trapcode_properties(
    canonical_kind: &str,
    props: &mut BTreeMap<String, SessionProperty>,
) {
    let sub = canonical_kind
        .strip_prefix("zoidium:trapcode-suite/")
        .or_else(|| canonical_kind.strip_prefix("zoidium:trapcode/"))
        .unwrap_or("");
    match sub {
        "particular" => {
            props.insert(
                "emitterType".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "emitterBehavior".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "particlesPerSec".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "burstCount".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "burstInterval".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
            props.insert(
                "emitterSize".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "direction".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "directionSpread".to_owned(),
                SessionProperty::static_value(json!(20.0)),
            );
            props.insert(
                "velocity".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "velocityRandom".to_owned(),
                SessionProperty::static_value(json!(20.0)),
            );
            props.insert("life".to_owned(), SessionProperty::static_value(json!(3.0)));
            props.insert(
                "lifeRandom".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "particleType".to_owned(),
                SessionProperty::static_value_with_kind(json!(1), SessionValueKind::Option),
            );
            props.insert("size".to_owned(), SessionProperty::static_value(json!(5.0)));
            props.insert(
                "sizeRandom".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "color".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Color,
                ),
            );
            props.insert(
                "opacity".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "gravity".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "velocityDistribution".to_owned(),
                SessionProperty::static_value(json!(0.5)),
            );
            props.insert(
                "mass".to_owned(),
                SessionProperty::static_value(json!(10.0)),
            );
            props.insert(
                "massRandom".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert("drag".to_owned(), SessionProperty::static_value(json!(0.0)));
            props.insert(
                "airResistanceRandom".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "windX".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "windY".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "windZ".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "airDensity".to_owned(),
                SessionProperty::static_value(json!(1.0)),
            );
            props.insert(
                "turbulenceEnabled".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "turbulenceAffectPosition".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "turbulenceScale".to_owned(),
                SessionProperty::static_value(json!(10.0)),
            );
            props.insert(
                "fluidEnabled".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "fluidForceType".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "buoyancy".to_owned(),
                SessionProperty::static_value(json!(5.0)),
            );
            props.insert(
                "fluidSwirlEnabled".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "fluidSwirlScale".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "fluidSwirlStrength".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "fluidSeed".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "vortexStrength".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "vortexCoreSize".to_owned(),
                SessionProperty::static_value(json!(50.0)),
            );
            props.insert(
                "fluidVortexTilt".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "fluidVortexRotate".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "fluidOffset".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "fluidViscosity".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "fluidTimeScale".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "gravityDirection".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 1.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "randomSeed".to_owned(),
                SessionProperty::static_value(json!(100000)),
            );
        }
        "form" => {
            props.insert(
                "baseFormType".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "baseFormSize".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([500.0, 500.0, 500.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "baseSizeMode".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "modelAsset".to_owned(),
                SessionProperty::static_value_with_kind(Value::Null, SessionValueKind::Asset),
            );
            props.insert(
                "modelScale".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "maskAsset".to_owned(),
                SessionProperty::static_value_with_kind(Value::Null, SessionValueKind::Asset),
            );
            props.insert(
                "particlesX".to_owned(),
                SessionProperty::static_value(json!(70)),
            );
            props.insert(
                "particlesY".to_owned(),
                SessionProperty::static_value(json!(70)),
            );
            props.insert(
                "particlesZ".to_owned(),
                SessionProperty::static_value(json!(3)),
            );
            props.insert(
                "stringEnabled".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert("size".to_owned(), SessionProperty::static_value(json!(2.0)));
            props.insert(
                "color".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Color,
                ),
            );
            props.insert(
                "opacity".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "disperse".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "twist".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "displace".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "fScale".to_owned(),
                SessionProperty::static_value(json!(10.0)),
            );
            props.insert(
                "complexity".to_owned(),
                SessionProperty::static_value(json!(3)),
            );
            props.insert(
                "strength".to_owned(),
                SessionProperty::static_value(json!(0.0)),
            );
            props.insert(
                "radius".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "blending".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert("seed".to_owned(), SessionProperty::static_value(json!(1)));
        }
        "plexus" => {
            props.insert(
                "primitiveShape".to_owned(),
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option),
            );
            props.insert(
                "geometryType".to_owned(),
                SessionProperty::static_value_with_kind(json!(3), SessionValueKind::Option),
            );
            props.insert(
                "geometryPosition".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([0.0, 0.0, 0.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "pathTurns".to_owned(),
                SessionProperty::static_value(json!(3.0)),
            );
            props.insert(
                "imageLayer".to_owned(),
                SessionProperty::static_value_with_kind(Value::Null, SessionValueKind::Asset),
            );
            props.insert(
                "objFile".to_owned(),
                SessionProperty::static_value_with_kind(Value::Null, SessionValueKind::Asset),
            );
            props.insert(
                "primitiveCount".to_owned(),
                SessionProperty::static_value(json!(200)),
            );
            props.insert(
                "primitiveSize".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([500.0, 500.0, 500.0]),
                    SessionValueKind::Vec3,
                ),
            );
            props.insert(
                "maxDistance".to_owned(),
                SessionProperty::static_value(json!(200.0)),
            );
            props.insert(
                "maxConnections".to_owned(),
                SessionProperty::static_value(json!(5)),
            );
            props.insert("size".to_owned(), SessionProperty::static_value(json!(4.0)));
            props.insert(
                "lineColor".to_owned(),
                SessionProperty::static_value_with_kind(
                    json!([1.0, 1.0, 1.0]),
                    SessionValueKind::Color,
                ),
            );
            props.insert(
                "opacity".to_owned(),
                SessionProperty::static_value(json!(100.0)),
            );
            props.insert(
                "randomSeed".to_owned(),
                SessionProperty::static_value(json!(0)),
            );
        }
        _ => {}
    }
}

/// Inserts default properties for ExpressText+ container/effector classes: the container gets
/// its settings, an effector gets every row of its parameter table.
pub(crate) fn insert_default_expresstext_properties(
    canonical_kind: &str,
    props: &mut BTreeMap<String, SessionProperty>,
) {
    let mut insert = |key: &str, value: Value, kind: SessionValueKind| {
        props.insert(
            key.to_owned(),
            SessionProperty::static_value_with_kind(value, kind),
        );
    };
    let Some(kind) = canonical_kind
        .strip_prefix("zoidium:expresstext-plus/")
        .and_then(EffectorKind::from_name)
    else {
        insert(LETTERS_MODE_KEY, json!(0), SessionValueKind::Option);
        insert(ROTATION_ORDER_KEY, json!("XYZ"), SessionValueKind::Text);
        return;
    };

    for param in kind.params() {
        let [x, ..] = param.default;
        let (value, value_kind) = match param.input {
            EtInput::Toggle | EtInput::Choice(_) => (json!(x as i64), SessionValueKind::Option),
            EtInput::Number(..) | EtInput::Degrees => (json!(x), SessionValueKind::Number),
            EtInput::Vector | EtInput::Rotation | EtInput::Scale => {
                (json!(param.default), SessionValueKind::Vec3)
            }
            EtInput::Text(text) => (json!(text), SessionValueKind::Text),
        };
        insert(param.key, value, value_kind);
    }

    // A new effector starts with a visible effect.
    let vec = SessionValueKind::Vec3;
    let number = SessionValueKind::Number;
    let option = SessionValueKind::Option;
    match kind {
        EffectorKind::Shake => {
            insert("shakePosition", json!([2.0, 4.0, 0.0]), vec);
            insert("shakeRotation", json!([0.0, 0.0, 0.15]), vec);
            insert("shakeFrequency", json!(2.0), number);
        }
        EffectorKind::Plain => {
            insert("plainPosition", json!([0.0, 6.0, 0.0]), vec);
            insert("plainRotation", json!([0.0, 0.25, 0.0]), vec);
            insert("plainScale", json!([1.15, 1.15, 1.15]), vec);
        }
        EffectorKind::Random => {
            insert("randomMode", json!(2), option);
            insert("randomPositionMin", json!([-6.0, -6.0, -3.0]), vec);
            insert("randomPositionMax", json!([6.0, 6.0, 3.0]), vec);
            insert("randomRotationMin", json!([-0.25, -0.25, -0.25]), vec);
            insert("randomRotationMax", json!([0.25, 0.25, 0.25]), vec);
            insert("randomAnimationSpeed", json!(100.0), number);
        }
        EffectorKind::Formula => {
            insert("formulaPosition", json!([0.0, 10.0, 0.0]), vec);
            insert(
                "formulaExpression",
                json!("sin(u*360*f+t*90)"),
                SessionValueKind::Text,
            );
        }
        EffectorKind::Delay => insert("delayMode", json!(2), option),
        EffectorKind::Spline => insert("splinePath", json!(1), option),
        EffectorKind::Orbit => {
            insert(
                "orbitAngle",
                json!([0.0, std::f64::consts::FRAC_PI_4, 0.0]),
                vec,
            );
            insert("orbitRadius", json!(120.0), number);
        }
        EffectorKind::Repeater => insert("repeaterOffset", json!([10.0, 0.0, -5.0]), vec),
        EffectorKind::Twist => {
            insert("twistAngle", json!(std::f64::consts::FRAC_PI_3), number);
            insert("twistAxis", json!(2), option);
        }
        EffectorKind::Wrap => insert("wrapAmplitude", json!(8.0), number),
        EffectorKind::Voronoi => {
            insert("voronoiExplode", json!(6.0), number);
            insert("voronoiScatter", json!(2.5), number);
            insert("voronoiSpin", json!([0.5, 0.5, 0.5]), vec);
        }
    }
}

/// Known Material+ `PbrPlusMaterial.preserved` surface shader keys.
pub(crate) const PBR_PLUS_SURFACE_KEYS: &[&str] = &[
    "aoEnabled",
    "aoIntensity",
    "aoColor",
    "aoDistance",
    "celEnabled",
    "celSteps",
    "celSmoothness",
    "celSpecularSteps",
    "fresnelEnabled",
    "fresnelColor",
    "fresnelPower",
    "fresnelMixStrength",
    "rampEnabled",
    "rampFactor",
    "rampSource",
    "ramp",
    "rampColorA",
    "rampColorB",
    "bumpNoise",
    "bumpStrength",
    "bumpNoiseScale",
    "bumpMipFalloff",
    "projection",
    "projScale",
    "projTranslate",
    "projRotation",
    "envMap",
    "reflectionEnvColorTop",
    "reflectionEnvColorBottom",
    "reflectionEnvRotation",
];

/// Converts a JSON value stored under `Object3D.preserved["property.<key>"]` into a
/// `SessionProperty` (handling both plain JSON primitives/arrays and serialized `PropertyTrack`).
#[must_use]
pub(crate) fn preserved_value_to_session_property(val: &Value) -> SessionProperty {
    if val.is_object()
        && let Ok(track) = serde_json::from_value::<zc_project::PropertyTrack>(val.clone())
    {
        return property_track_to_session(&track);
    }
    SessionProperty {
        animated: false,
        expression: None,
        default_value: val.clone(),
        keyframes: vec![SessionKeyframe::new(0.0, val.clone(), 1)],
    }
}

/// Serializes a `SessionProperty` into a `Value` suitable for `Object3D.preserved["property.<key>"]`.
/// Static unanimated properties serialize cleanly as plain JSON values; animated or
/// expression-driven properties serialize as full `PropertyTrack` JSON objects understood
/// by both `zc-render` and `zc-project`.
#[must_use]
pub(crate) fn session_property_to_preserved_value(
    prop: &SessionProperty,
    to_track: impl FnOnce(&SessionProperty) -> zc_project::PropertyTrack,
) -> Value {
    if prop.animated || prop.expression.is_some() || prop.keyframes.len() > 1 {
        let track = to_track(prop);
        serde_json::to_value(track).unwrap_or_else(|_| prop.default_value.clone())
    } else {
        prop.keyframes
            .first()
            .map_or_else(|| prop.default_value.clone(), |kf| kf.value.clone())
    }
}

/// Inserts default properties for Geometry+ Lathe and Superquadric procedural shapes
/// without overwriting any already-loaded property values.
pub(crate) fn insert_default_geometry_plus_properties(
    canonical_kind: &str,
    props: &mut BTreeMap<String, SessionProperty>,
) {
    match canonical_kind {
        "zoidium:geometry-plus/lathe" => {
            props.entry("lathe.points".to_owned()).or_insert_with(|| {
                SessionProperty::static_value_with_kind(
                    json!([
                        [0.0, -10.0],
                        [6.0, -10.0],
                        [8.0, -4.0],
                        [4.0, 2.0],
                        [7.0, 10.0],
                        [0.0, 10.0]
                    ]),
                    SessionValueKind::Json,
                )
            });
            props
                .entry("lathe.segments".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(24)));
            props
                .entry("lathe.phiStart".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(0.0)));
            props
                .entry("lathe.phiLength".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(360.0)));
            props.entry("lathe.shading".to_owned()).or_insert_with(|| {
                SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option)
            });
        }
        "zoidium:geometry-plus/superquadric" => {
            props
                .entry("superquadric.radius".to_owned())
                .or_insert_with(|| {
                    SessionProperty::static_value_with_kind(
                        json!([10.0, 10.0, 10.0]),
                        SessionValueKind::Vec3,
                    )
                });
            props
                .entry("superquadric.eastWest".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(1.0)));
            props
                .entry("superquadric.northSouth".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(1.0)));
            props
                .entry("superquadric.uSegments".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(32)));
            props
                .entry("superquadric.vSegments".to_owned())
                .or_insert_with(|| SessionProperty::static_value(json!(24)));
            props
                .entry("superquadric.shading".to_owned())
                .or_insert_with(|| {
                    SessionProperty::static_value_with_kind(json!(0), SessionValueKind::Option)
                });
        }
        _ => {}
    }
}

/// Returns `true` if a `SessionObject3D.properties` key is a built-in core/material/constraint
/// key rather than a plugin `preserved["property.*"]` key.
#[must_use]
pub(crate) fn is_core_object_3d_property(key: &str) -> bool {
    matches!(
        key,
        "enabled"
            | "position"
            | "rotation"
            | "scale"
            | "eulerOrder"
            | "reflectionVisibility"
            | "zoidiumShadowMode"
            | "shadowMode"
    ) || key.starts_with("material.")
        || key.starts_with("frontMaterial.")
        || key.starts_with("sideMaterial.")
        || key.starts_with("constraint.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_plus_lathe_superquadric_and_voronoi_defaults_are_populated() {
        assert_eq!(
            canonicalize_object_3d_kind("zoidcraft:geometry-plus/lathe"),
            ("zoidium:geometry-plus/lathe".to_owned(), None)
        );
        assert_eq!(
            canonicalize_object_3d_kind("zoidium:geometry_plus/superquadric"),
            ("zoidium:geometry-plus/superquadric".to_owned(), None)
        );
        assert!(uses_preserved_plugin_properties(
            "zoidium:geometry-plus/lathe"
        ));
        assert!(uses_preserved_plugin_properties(
            "zoidium:geometry-plus/superquadric"
        ));

        let mut lathe_props = BTreeMap::new();
        insert_default_geometry_plus_properties("zoidium:geometry-plus/lathe", &mut lathe_props);
        assert!(lathe_props.contains_key("lathe.points"));
        assert_eq!(lathe_props["lathe.segments"].default_value, json!(24));
        assert_eq!(lathe_props["lathe.phiLength"].default_value, json!(360.0));

        let mut sq_props = BTreeMap::new();
        insert_default_geometry_plus_properties(
            "zoidium:geometry-plus/superquadric",
            &mut sq_props,
        );
        assert_eq!(
            sq_props["superquadric.radius"].default_value,
            json!([10.0, 10.0, 10.0])
        );
        assert_eq!(sq_props["superquadric.eastWest"].default_value, json!(1.0));
        assert_eq!(
            sq_props["superquadric.northSouth"].default_value,
            json!(1.0)
        );

        let mut voronoi_props = BTreeMap::new();
        insert_default_repeater_properties("zoidium:repeater/voronoi-fracture", &mut voronoi_props);
        assert_eq!(voronoi_props["fractureMode"].default_value, json!(0));
        assert_eq!(voronoi_props["fieldNoiseSpeed"].default_value, json!(0.0));
    }
}

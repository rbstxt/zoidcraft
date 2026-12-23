use super::*;

/// Default CM3 2D/3D font preset path.
pub const DEFAULT_FONT_PRESET: &str = "/assets/fonts/2d/bebas.ttf";

/// Default CM3 layer blend mode token.
pub const DEFAULT_BLENDING: &str = "BLEND_SRC_OVER";

/// Canonical CM3 `PZ.layer.blendModes` token table in exact CM3 index order (`0..=42`).
///
/// Note indices `23..=24` are `BLEND_INVERT`, `BLEND_INVERT_RGB`, followed by
/// `25..=34` = `BLEND_LINEARDODGE..BLEND_LUMINOSITY`, and `35..=42` = `BLEND_PLUS..BLEND_BLUE`.
pub const CM3_BLEND_MODE_TOKENS: [&str; 43] = [
    "BLEND_ZERO",
    "BLEND_SRC",
    "BLEND_DST",
    "BLEND_SRC_OVER",
    "BLEND_DST_OVER",
    "BLEND_SRC_IN",
    "BLEND_DST_IN",
    "BLEND_SRC_OUT",
    "BLEND_DST_OUT",
    "BLEND_SRC_ATOP",
    "BLEND_DST_ATOP",
    "BLEND_XOR",
    "BLEND_MULTIPLY",
    "BLEND_SCREEN",
    "BLEND_OVERLAY",
    "BLEND_DARKEN",
    "BLEND_LIGHTEN",
    "BLEND_COLORDODGE",
    "BLEND_COLORBURN",
    "BLEND_HARDLIGHT",
    "BLEND_SOFTLIGHT",
    "BLEND_DIFFERENCE",
    "BLEND_EXCLUSION",
    "BLEND_INVERT",
    "BLEND_INVERT_RGB",
    "BLEND_LINEARDODGE",
    "BLEND_LINEARBURN",
    "BLEND_VIVIDLIGHT",
    "BLEND_LINEARLIGHT",
    "BLEND_PINLIGHT",
    "BLEND_HARDMIX",
    "BLEND_HUE",
    "BLEND_SATURATION",
    "BLEND_COLOR",
    "BLEND_LUMINOSITY",
    "BLEND_PLUS",
    "BLEND_PLUS_DARKER",
    "BLEND_MINUS",
    "BLEND_CONTRAST",
    "BLEND_INVERT_OVG",
    "BLEND_RED",
    "BLEND_GREEN",
    "BLEND_BLUE",
];

/// Looks up a CM3 layer blend mode token by its exact `PZ.layer.blendModes` index (`0..43`).
#[must_use]
pub fn cm3_blend_mode_from_index(index: usize) -> Option<&'static str> {
    CM3_BLEND_MODE_TOKENS.get(index).copied()
}

/// Normalizes a blend mode token case-insensitively to its canonical uppercase CM3 token
/// when recognized, preserving unknown tokens verbatim.
#[must_use]
pub fn normalize_blend_mode_token(token: &str) -> String {
    let trimmed = token.trim();
    if let Some(canonical) = CM3_BLEND_MODE_TOKENS
        .iter()
        .find(|&&t| t.eq_ignore_ascii_case(trimmed))
    {
        return (*canonical).to_owned();
    }
    match trimmed.to_ascii_uppercase().as_str() {
        "BLEND_COLOR_DODGE" | "COLOR_DODGE" | "COLORDODGE" => "BLEND_COLORDODGE".to_owned(),
        "BLEND_COLOR_BURN" | "COLOR_BURN" | "COLORBURN" => "BLEND_COLORBURN".to_owned(),
        "BLEND_HARD_LIGHT" | "HARD_LIGHT" | "HARDLIGHT" => "BLEND_HARDLIGHT".to_owned(),
        "BLEND_SOFT_LIGHT" | "SOFT_LIGHT" | "SOFTLIGHT" => "BLEND_SOFTLIGHT".to_owned(),
        "BLEND_LINEAR_DODGE" | "LINEAR_DODGE" | "LINEARDODGE" => "BLEND_LINEARDODGE".to_owned(),
        "BLEND_LINEAR_BURN" | "LINEAR_BURN" | "LINEARBURN" => "BLEND_LINEARBURN".to_owned(),
        "BLEND_VIVID_LIGHT" | "VIVID_LIGHT" | "VIVIDLIGHT" => "BLEND_VIVIDLIGHT".to_owned(),
        "BLEND_LINEAR_LIGHT" | "LINEAR_LIGHT" | "LINEARLIGHT" => "BLEND_LINEARLIGHT".to_owned(),
        "BLEND_PIN_LIGHT" | "PIN_LIGHT" | "PINLIGHT" => "BLEND_PINLIGHT".to_owned(),
        "BLEND_HARD_MIX" | "HARD_MIX" | "HARDMIX" => "BLEND_HARDMIX".to_owned(),
        "BLEND_ADD" | "ADD" | "PLUS" => "BLEND_PLUS".to_owned(),
        "BLEND_ADD_DARKER" | "PLUS_DARKER" => "BLEND_PLUS_DARKER".to_owned(),
        "BLEND_SUBTRACT" | "SUBTRACT" | "MINUS" => "BLEND_MINUS".to_owned(),
        "NORMAL" | "SRC_OVER" => "BLEND_SRC_OVER".to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// Current `.zcraft` project document schema version.
pub const PROJECT_SCHEMA_VERSION: u32 = 1;

/// Compatibility mode controlling legacy CM3 behavior vs. ZoidCraft/Zoidium improved behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatMode {
    #[default]
    Current,
    Legacy,
}

impl CompatMode {
    #[must_use]
    pub fn from_token(token: &str) -> Self {
        if token.eq_ignore_ascii_case("legacy") {
            Self::Legacy
        } else {
            Self::Current
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Legacy => "legacy",
        }
    }
}

/// Intrinsic Euler rotation order matching CM3 / Three.js conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum EulerOrder {
    #[default]
    Xyz,
    Yzx,
    Zxy,
    Xzy,
    Yxz,
    Zyx,
}

impl EulerOrder {
    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        match token.to_ascii_uppercase().as_str() {
            "XYZ" => Some(Self::Xyz),
            "YZX" => Some(Self::Yzx),
            "ZXY" => Some(Self::Zxy),
            "XZY" => Some(Self::Xzy),
            "YXZ" => Some(Self::Yxz),
            "ZYX" => Some(Self::Zyx),
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Xyz => "XYZ",
            Self::Yzx => "YZX",
            Self::Zxy => "ZXY",
            Self::Xzy => "XZY",
            Self::Yxz => "YXZ",
            Self::Zyx => "ZYX",
        }
    }
}

/// Static evaluation behavior when a track has no active animation or extrapolates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaticBehavior {
    #[default]
    Constant,
    Linear,
}

/// Single color stop in a CM3/ZoidCraft gradient property.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    pub position: f64,
    pub color: String,
}

impl GradientStop {
    #[must_use]
    pub fn white_default() -> Vec<Self> {
        vec![Self {
            position: 0.0,
            color: "rgba(255,255,255,1.0)".to_owned(),
        }]
    }
}

/// Typed property value supporting all CM3 property types (`0..11`) and ZoidCraft extensions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PropertyValue {
    Number(f64),
    Vec2([f64; 2]),
    Vec3([f64; 3]),
    Vec4([f64; 4]),
    Color([f64; 3]),
    ColorRgba([f64; 4]),
    Gradient(Vec<GradientStop>),
    Option(u32),
    Text(String),
    Asset(Option<String>),
    List(String),
    Curve(serde_json::Value),
    Shader(String),
    Bool(bool),
    Json(serde_json::Value),
}

impl Default for PropertyValue {
    fn default() -> Self {
        Self::Number(0.0)
    }
}

impl PropertyValue {
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) => Some(*v),
            Self::Option(v) => Some(f64::from(*v)),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_vec2(&self) -> Option<[f64; 2]> {
        match self {
            Self::Vec2(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_vec3(&self) -> Option<[f64; 3]> {
        match self {
            Self::Vec3(v) | Self::Color(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_vec4(&self) -> Option<[f64; 4]> {
        match self {
            Self::Vec4(v) | Self::ColorRgba(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_option(&self) -> Option<u32> {
        match self {
            Self::Option(v) => Some(*v),
            Self::Number(v) if *v >= 0.0 => Some(*v as u32),
            Self::Bool(b) => Some(u32::from(*b)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) | Self::List(s) | Self::Shader(s) => Some(s.as_str()),
            Self::Asset(Some(s)) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// A single keyframe in a `PropertyTrack`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyKeyframe {
    pub frame: f64,
    pub value: PropertyValue,
    /// Raw CM3 tween bitfield (`low byte = easing index`, `high byte == 1 => cubic Bezier`).
    pub tween: u32,
    pub easing_index: u8,
    pub is_bezier: bool,
    /// `[in_handle, out_handle]` relative `(delta_frame, delta_value)`.
    pub control_points: [[f64; 2]; 2],
    #[serde(default = "default_true")]
    pub continuous_tangent: bool,
}

impl PropertyKeyframe {
    #[must_use]
    pub fn linear(frame: f64, value: PropertyValue) -> Self {
        Self {
            frame,
            value,
            tween: 1,
            easing_index: 1,
            is_bezier: false,
            control_points: [[-10.0, 0.0], [10.0, 0.0]],
            continuous_tangent: true,
        }
    }

    #[must_use]
    pub fn from_cm3_tween(
        frame: f64,
        value: PropertyValue,
        tween: u32,
        control_points: [[f64; 2]; 2],
        continuous_tangent: bool,
    ) -> Self {
        let easing_index = (tween & 0xFF) as u8;
        let is_bezier = easing_index != 0 && ((tween >> 8) & 1) == 1;
        Self {
            frame,
            value,
            tween,
            easing_index,
            is_bezier,
            control_points,
            continuous_tangent,
        }
    }
}

/// Keyframeable / expression-driven property track (supports both scalar and per-axis grouped vectors).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropertyTrack {
    #[serde(default)]
    pub animated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    #[serde(default)]
    pub static_behavior: StaticBehavior,
    pub value: PropertyValue,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<PropertyKeyframe>,
    /// Per-axis sub-tracks for vector/color group properties (e.g. X/Y/Z or R/G/B).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<PropertyTrack>,
}

impl Default for PropertyTrack {
    fn default() -> Self {
        Self::number(0.0)
    }
}

impl PropertyTrack {
    #[must_use]
    pub fn constant(value: PropertyValue) -> Self {
        Self {
            animated: false,
            expression: None,
            static_behavior: StaticBehavior::Constant,
            value,
            keyframes: Vec::new(),
            channels: Vec::new(),
        }
    }

    #[must_use]
    pub fn number(v: f64) -> Self {
        Self::constant(PropertyValue::Number(v))
    }

    #[must_use]
    pub fn number_with_expr(v: f64, expr: impl Into<String>) -> Self {
        let mut track = Self::number(v);
        track.animated = true;
        track.expression = Some(expr.into());
        track
    }

    #[must_use]
    pub fn vec2(v: [f64; 2]) -> Self {
        Self::constant(PropertyValue::Vec2(v))
    }

    #[must_use]
    pub fn vec3(v: [f64; 3]) -> Self {
        Self::constant(PropertyValue::Vec3(v))
    }

    #[must_use]
    pub fn vec4(v: [f64; 4]) -> Self {
        Self::constant(PropertyValue::Vec4(v))
    }

    #[must_use]
    pub fn color(rgb: [f64; 3]) -> Self {
        Self::constant(PropertyValue::Color(rgb))
    }

    #[must_use]
    pub fn option(index: u32) -> Self {
        Self::constant(PropertyValue::Option(index))
    }

    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self::constant(PropertyValue::Text(value.into()))
    }

    #[must_use]
    pub fn list(value: impl Into<String>) -> Self {
        Self::constant(PropertyValue::List(value.into()))
    }

    #[must_use]
    pub fn asset(asset_id: Option<String>) -> Self {
        Self::constant(PropertyValue::Asset(asset_id))
    }

    #[must_use]
    pub fn gradient(stops: Vec<GradientStop>) -> Self {
        Self::constant(PropertyValue::Gradient(stops))
    }

    /// Creates a CM3 default linear clip `time` curve mapping `[0, length_frames]` to `[0.0, length_frames / fps]`.
    #[must_use]
    pub fn linear_time_curve(length_frames: f64, fps: u32) -> Self {
        let rate = f64::from(fps.max(1));
        let duration_secs = length_frames / rate;
        Self {
            animated: false,
            expression: None,
            static_behavior: StaticBehavior::Linear,
            value: PropertyValue::Number(0.0),
            keyframes: vec![
                PropertyKeyframe::linear(0.0, PropertyValue::Number(0.0)),
                PropertyKeyframe::linear(length_frames, PropertyValue::Number(duration_secs)),
            ],
            channels: Vec::new(),
        }
    }
}

/// User-defined dynamic or static custom property (used on 3D Groups, Effect Groups, Custom Shaders).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomProperty {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prop_type: Option<u32>,
    pub track: PropertyTrack,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, serde_json::Value>,
}

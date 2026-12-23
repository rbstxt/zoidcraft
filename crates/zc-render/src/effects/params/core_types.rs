use super::*;

/// Typed effect parameter value.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectParamValue {
    Float(f32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    Int(i32),
    Bool(bool),
    String(String),
    Lut1D(Vec<[u8; 4]>),
    Lut3D { size: u32, data: Vec<u8> },
}

/// Evaluated parameter snapshot for a single post-processing effect invocation.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectParams {
    pub values: BTreeMap<String, EffectParamValue>,
    pub frame: f32,
    pub time: f32,
    pub resolution: [f32; 2],
}

impl EffectParams {
    /// Creates an empty parameter set for a frame at `resolution`, `time` (seconds), and `frame`.
    #[must_use]
    pub fn new(resolution: [f32; 2], time: f32, frame: f32) -> Self {
        Self {
            values: BTreeMap::new(),
            frame,
            time,
            resolution,
        }
    }

    /// Builder-style parameter insertion.
    #[must_use]
    pub fn with_param(mut self, key: impl Into<String>, value: EffectParamValue) -> Self {
        self.values.insert(key.into(), value);
        self
    }

    /// Inserts or updates a parameter value.
    pub fn set(&mut self, key: impl Into<String>, value: EffectParamValue) {
        self.values.insert(key.into(), value);
    }

    /// Returns whether the effect is enabled (defaults to `true` when omitted).
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.bool_or("enabled", true)
    }

    /// Reads a scalar float parameter with fallback default.
    #[must_use]
    pub fn float_or(&self, key: &str, default: f32) -> f32 {
        match self.values.get(key) {
            Some(EffectParamValue::Float(v)) => *v,
            Some(EffectParamValue::Int(v)) => *v as f32,
            Some(EffectParamValue::Bool(v)) => {
                if *v {
                    1.0
                } else {
                    0.0
                }
            }
            _ => default,
        }
    }

    /// Reads an integer parameter with fallback default.
    #[must_use]
    pub fn int_or(&self, key: &str, default: i32) -> i32 {
        match self.values.get(key) {
            Some(EffectParamValue::Int(v)) => *v,
            Some(EffectParamValue::Float(v)) => v.round() as i32,
            Some(EffectParamValue::Bool(v)) => i32::from(*v),
            _ => default,
        }
    }

    /// Reads a boolean parameter with fallback default.
    #[must_use]
    pub fn bool_or(&self, key: &str, default: bool) -> bool {
        match self.values.get(key) {
            Some(EffectParamValue::Bool(v)) => *v,
            Some(EffectParamValue::Int(v)) => *v != 0,
            Some(EffectParamValue::Float(v)) => v.abs() > BYPASS_EPS,
            _ => default,
        }
    }

    /// Reads a `Vec2` parameter with fallback default.
    #[must_use]
    pub fn vec2_or(&self, key: &str, default: [f32; 2]) -> [f32; 2] {
        match self.values.get(key) {
            Some(EffectParamValue::Vec2(v)) => *v,
            Some(EffectParamValue::Float(v)) => [*v, *v],
            _ => default,
        }
    }

    /// Reads a `Vec3` parameter with fallback default.
    #[must_use]
    pub fn vec3_or(&self, key: &str, default: [f32; 3]) -> [f32; 3] {
        match self.values.get(key) {
            Some(EffectParamValue::Vec3(v)) => *v,
            Some(EffectParamValue::Vec4(v)) => [v[0], v[1], v[2]],
            Some(EffectParamValue::Float(v)) => [*v, *v, *v],
            _ => default,
        }
    }

    /// Reads a `Vec4` parameter with fallback default.
    #[must_use]
    pub fn vec4_or(&self, key: &str, default: [f32; 4]) -> [f32; 4] {
        match self.values.get(key) {
            Some(EffectParamValue::Vec4(v)) => *v,
            Some(EffectParamValue::Vec3(v)) => [v[0], v[1], v[2], 1.0],
            _ => default,
        }
    }

    /// Reads a string parameter if present.
    #[must_use]
    pub fn string(&self, key: &str) -> Option<&str> {
        match self.values.get(key) {
            Some(EffectParamValue::String(s)) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Shared 256-byte uniform block matching WGSL `EffectUniforms` byte-for-byte.
#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Pod, Zeroable)]
pub struct EffectUniforms {
    pub resolution: [f32; 2],
    pub time: f32,
    pub frame: f32,
    pub mode: u32,
    pub flags: u32,
    pub pass: u32,
    pub extra: u32,
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub p2: [f32; 4],
    pub p3: [f32; 4],
    pub p4: [f32; 4],
    pub p5: [f32; 4],
    pub p6: [f32; 4],
    pub p7: [f32; 4],
    pub c0: [f32; 4],
    pub c1: [f32; 4],
    pub c2: [f32; 4],
    pub c3: [f32; 4],
    pub m0: [f32; 4],
    pub m1: [f32; 4],
}

pub(super) const _: () = assert!(size_of::<EffectUniforms>() == 256);

impl EffectUniforms {
    /// Initializes a zeroed uniform block populated with `resolution`, `time`, and `frame`.
    #[must_use]
    pub fn from_params(params: &EffectParams) -> Self {
        let mut u = Self::zeroed();
        u.resolution = [params.resolution[0].max(1.0), params.resolution[1].max(1.0)];
        u.time = params.time;
        u.frame = params.frame;
        u
    }
}

/// Input, output, and optional auxiliary texture views for an effect pass.
pub struct EffectTargets<'a> {
    pub input: &'a wgpu::TextureView,
    pub output: &'a wgpu::TextureView,
    pub aux: Option<&'a wgpu::TextureView>,
    pub aux2: Option<&'a wgpu::TextureView>,
}

/// Errors produced by effect lookup, validation, or execution.
#[derive(Debug, Error)]
pub enum EffectError {
    #[error("unknown effect id: `{0}`")]
    UnknownEffect(String),
    #[error("invalid render target dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("custom WGSL shader rejected: {0}")]
    CustomShaderInvalid(String),
    #[error("GPU readback failed: {0}")]
    GpuReadback(String),
}

/// Maps any of the 43 CM3 `PZ.layer.blendModes` names or indices to its WGSL blend mode code (`0..=42`).
#[must_use]
pub fn parse_blend_mode(value: Option<&EffectParamValue>) -> u32 {
    match value {
        Some(EffectParamValue::Int(i)) => (*i).clamp(0, 42) as u32,
        Some(EffectParamValue::Float(f)) => (f.round() as i32).clamp(0, 42) as u32,
        Some(EffectParamValue::String(s)) => match s.trim().to_ascii_uppercase().as_str() {
            "BLEND_SRC_OVER" | "SRC_OVER" | "NORMAL" => 0,
            "BLEND_MULTIPLY" | "MULTIPLY" => 1,
            "BLEND_SCREEN" | "SCREEN" => 2,
            "BLEND_OVERLAY" | "OVERLAY" => 3,
            "BLEND_DARKEN" | "DARKEN" => 4,
            "BLEND_LIGHTEN" | "LIGHTEN" => 5,
            "BLEND_COLORDODGE" | "BLEND_COLOR_DODGE" | "COLOR_DODGE" | "COLORDODGE" => 6,
            "BLEND_COLORBURN" | "BLEND_COLOR_BURN" | "COLOR_BURN" | "COLORBURN" => 7,
            "BLEND_HARDLIGHT" | "BLEND_HARD_LIGHT" | "HARD_LIGHT" | "HARDLIGHT" => 8,
            "BLEND_SOFTLIGHT" | "BLEND_SOFT_LIGHT" | "SOFT_LIGHT" | "SOFTLIGHT" => 9,
            "BLEND_DIFFERENCE" | "DIFFERENCE" => 10,
            "BLEND_EXCLUSION" | "EXCLUSION" => 11,
            "BLEND_HUE" | "HUE" => 12,
            "BLEND_SATURATION" | "SATURATION" => 13,
            "BLEND_COLOR" | "COLOR" => 14,
            "BLEND_LUMINOSITY" | "LUMINOSITY" => 15,
            "BLEND_PLUS" | "BLEND_ADD" | "ADD" | "PLUS" => 16,
            "BLEND_MINUS" | "BLEND_SUBTRACT" | "SUBTRACT" | "MINUS" => 17,
            "BLEND_LINEARDODGE" | "BLEND_LINEAR_DODGE" | "LINEARDODGE" | "LINEAR_DODGE" => 18,
            "BLEND_LINEARBURN" | "BLEND_LINEAR_BURN" | "LINEARBURN" | "LINEAR_BURN" => 19,
            "BLEND_VIVIDLIGHT" | "BLEND_VIVID_LIGHT" | "VIVIDLIGHT" | "VIVID_LIGHT" => 20,
            "BLEND_LINEARLIGHT" | "BLEND_LINEAR_LIGHT" | "LINEARLIGHT" | "LINEAR_LIGHT" => 21,
            "BLEND_PINLIGHT" | "BLEND_PIN_LIGHT" | "PINLIGHT" | "PIN_LIGHT" => 22,
            "BLEND_HARDMIX" | "BLEND_HARD_MIX" | "HARDMIX" | "HARD_MIX" => 23,
            "BLEND_INVERT" | "INVERT" => 24,
            "BLEND_INVERT_RGB" | "INVERT_RGB" => 25,
            "BLEND_PLUS_DARKER" | "PLUS_DARKER" => 26,
            "BLEND_CONTRAST" | "CONTRAST" => 27,
            "BLEND_INVERT_OVG" | "INVERT_OVG" => 28,
            "BLEND_RED" | "RED" => 29,
            "BLEND_GREEN" | "GREEN" => 30,
            "BLEND_BLUE" | "BLUE" => 31,
            "BLEND_ZERO" | "ZERO" => 32,
            "BLEND_SRC" | "SRC" => 33,
            "BLEND_DST" | "DST" => 34,
            "BLEND_DST_OVER" | "DST_OVER" => 35,
            "BLEND_SRC_IN" | "SRC_IN" => 36,
            "BLEND_DST_IN" | "DST_IN" => 37,
            "BLEND_SRC_OUT" | "SRC_OUT" => 38,
            "BLEND_DST_OUT" | "DST_OUT" => 39,
            "BLEND_SRC_ATOP" | "SRC_ATOP" => 40,
            "BLEND_DST_ATOP" | "DST_ATOP" => 41,
            "BLEND_XOR" | "XOR" => 42,
            _ => 0,
        },
        _ => 0,
    }
}

/// Evaluates Spec 04 §2.1 neutral auto-bypass rules.
///
/// Returns `true` when `enabled == false` OR the effect's documented neutral
/// parameter condition holds, allowing the compositor to skip the pass with
/// zero GPU copy.
#[must_use]
pub fn should_bypass(effect_id: &str, params: &EffectParams) -> bool {
    if !params.enabled() {
        return true;
    }
    match canonical_effect_id(effect_id) {
        "bloom" => params.float_or("amount", 1.0).abs() <= BYPASS_EPS,
        "boxblur" | "directionalblur" | "gaussianblur" => {
            params.float_or("delta", 1.0).abs() <= BYPASS_EPS
        }
        "colorize" | "edgedetection" => params.float_or("amount", 1.0).abs() <= BYPASS_EPS,
        "cubelut" => {
            !matches!(
                params.values.get("lut"),
                Some(EffectParamValue::Lut1D(entries)) if !entries.is_empty()
            ) && !matches!(
                params.values.get("lut"),
                Some(EffectParamValue::Lut3D { size, data }) if *size >= 2 && !data.is_empty()
            )
        }
        "fisheye" => params.float_or("amount", 25.0).abs() <= BYPASS_EPS,
        "glitch" => params.float_or("amount", 0.4).abs() <= BYPASS_EPS,
        "grayscale" => (params.float_or("saturation", 1.0) - 1.0).abs() <= BYPASS_EPS,
        "hueshift" => params.float_or("amount", 0.5).abs() <= BYPASS_EPS,
        "pixelated" => {
            let sz = params.vec2_or("size", [16.0, 9.0]);
            (sz[0] - 1.0).abs() <= BYPASS_EPS && (sz[1] - 1.0).abs() <= BYPASS_EPS
        }
        "pulse" => {
            let t = params.float_or("time", 0.0);
            let frac = t.rem_euclid(1.0);
            frac <= BYPASS_EPS || (1.0 - frac) <= BYPASS_EPS
        }
        "rgbshift" => params.float_or("amount", 10.0).abs() <= BYPASS_EPS,
        "scanlines" | "shutter" => params.float_or("opacity", 1.0).abs() <= BYPASS_EPS,
        "static" => params.float_or("amount", 0.5).abs() <= BYPASS_EPS,
        "swirl" => params.float_or("angle", 0.2).abs() <= BYPASS_EPS,
        "wavy" => params.float_or("amount", 3.0).abs() <= BYPASS_EPS,
        // Plugin neutral bypasses (radialblurspin does NOT bypass on density == 0 in Zoidium)
        "smartmotionblur" => {
            let amt = if params.values.contains_key("amount") {
                params.float_or("amount", 0.5)
            } else if params.values.contains_key("blurAmount") {
                params.float_or("blurAmount", 0.5)
            } else {
                params.float_or("strength", 0.5)
            };
            let sens = if params.values.contains_key("sensitivity") {
                params.float_or("sensitivity", 70.0)
            } else {
                params.float_or("motionSensitivity", 70.0)
            };
            amt.abs() <= BYPASS_EPS || sens.abs() <= BYPASS_EPS
        }
        _ => false,
    }
}

pub(crate) const ADDITIVE_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

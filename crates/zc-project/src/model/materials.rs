use super::*;

/// Unlit image texture material (`"texture"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// `0: clamp`, `1: tile`, `2: reflect`.
    pub wrap: u32,
    pub repeat: PropertyTrack,
    pub offset: PropertyTrack,
    pub center: PropertyTrack,
    pub rotation: PropertyTrack,
    /// `0: front`, `1: back`, `2: both`.
    pub side: u32,
}

impl Default for TextureMaterial {
    fn default() -> Self {
        Self {
            texture: None,
            wrap: 1,
            repeat: PropertyTrack::vec2([1.0, 1.0]),
            offset: PropertyTrack::vec2([0.0, 0.0]),
            center: PropertyTrack::vec2([0.0, 0.0]),
            rotation: PropertyTrack::number(0.0),
            side: 0,
        }
    }
}

/// Unlit video texture material (`"video"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<String>,
    pub start_offset: u32,
    pub media_offset: u32,
    pub color: PropertyTrack,
    pub transparent: bool,
    pub opacity: PropertyTrack,
    /// `0: none`, `1: normal`, `2: additive`, `3: subtractive`, `4: multiply`.
    pub blending: u32,
}

impl Default for VideoMaterial {
    fn default() -> Self {
        Self {
            video: None,
            start_offset: 0,
            media_offset: 0,
            color: PropertyTrack::color([1.0, 1.0, 1.0]),
            transparent: false,
            opacity: PropertyTrack::number(1.0),
            blending: 1,
        }
    }
}

/// CM3 standard metallic-roughness PBR material (`"custom"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomPbrMaterial {
    pub color: PropertyTrack,
    pub emissive: PropertyTrack,
    pub roughness: PropertyTrack,
    pub metalness: PropertyTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    pub transparent: bool,
    pub opacity: PropertyTrack,
    pub blending: u32,
    pub side: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<String>,
    pub normal_scale: f64,
    pub wrap: u32,
    pub repeat: PropertyTrack,
    pub offset: PropertyTrack,
    pub center: PropertyTrack,
    pub rotation: PropertyTrack,
    pub reflection: bool,
    /// True for Material+ `"uvcustom"` (normalized UVs); false for native CM3 `"custom"`.
    #[serde(default)]
    pub uv_normalized: bool,
}

impl Default for CustomPbrMaterial {
    fn default() -> Self {
        Self {
            color: PropertyTrack::color([1.0, 1.0, 1.0]),
            emissive: PropertyTrack::color([0.0, 0.0, 0.0]),
            roughness: PropertyTrack::number(0.5),
            metalness: PropertyTrack::number(0.5),
            texture: None,
            transparent: false,
            opacity: PropertyTrack::number(1.0),
            blending: 1,
            side: 0,
            normal_map: None,
            normal_scale: 1.0,
            wrap: 1,
            repeat: PropertyTrack::vec2([1.0, 1.0]),
            offset: PropertyTrack::vec2([0.0, 0.0]),
            center: PropertyTrack::vec2([0.0, 0.0]),
            rotation: PropertyTrack::number(0.0),
            reflection: false,
            uv_normalized: false,
        }
    }
}

/// Material+ extended PBR material (`PbrPlus`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbrPlusMaterial {
    pub base_color: PropertyTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_color_map: Option<String>,
    pub emissive: PropertyTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_map: Option<String>,
    pub roughness: PropertyTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness_map: Option<String>,
    pub metalness: PropertyTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metalness_map: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<String>,
    pub normal_scale: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha_map: Option<String>,
    pub opacity: PropertyTrack,
    pub transparent: bool,
    pub blending: u32,
    pub side: u32,
    pub wrap: u32,
    pub repeat: PropertyTrack,
    pub offset: PropertyTrack,
    pub center: PropertyTrack,
    pub rotation: PropertyTrack,
    pub reflection_intensity: f64,
    /// Optional animated `normalScale` track (preserves keyframes/expressions alongside `normal_scale`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_scale_track: Option<PropertyTrack>,
    /// Optional animated `reflectionIntensity` track (preserves keyframes/expressions alongside `reflection_intensity`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection_intensity_track: Option<PropertyTrack>,
    /// Dynamic emissive intensity multiplier (default `1.0`).
    #[serde(default = "default_opacity_one")]
    pub emissive_intensity: PropertyTrack,
    /// Alpha cutoff threshold (`0..1`, default `0.0`).
    #[serde(default)]
    pub alpha_test: f64,
    /// Environment reflection toggle (`reflection`, default `false`).
    #[serde(default)]
    pub reflection: bool,
    /// Ambient occlusion texture asset key (`aoTexture`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ao_texture: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl Default for PbrPlusMaterial {
    fn default() -> Self {
        Self {
            base_color: PropertyTrack::color([1.0, 1.0, 1.0]),
            base_color_map: None,
            emissive: PropertyTrack::color([0.0, 0.0, 0.0]),
            emissive_map: None,
            roughness: PropertyTrack::number(0.5),
            roughness_map: None,
            metalness: PropertyTrack::number(0.0),
            metalness_map: None,
            normal_map: None,
            normal_scale: 1.0,
            alpha_map: None,
            opacity: PropertyTrack::number(1.0),
            transparent: false,
            blending: 1,
            side: 0,
            wrap: 1,
            repeat: PropertyTrack::vec2([1.0, 1.0]),
            offset: PropertyTrack::vec2([0.0, 0.0]),
            center: PropertyTrack::vec2([0.0, 0.0]),
            rotation: PropertyTrack::number(0.0),
            reflection_intensity: 1.0,
            normal_scale_track: None,
            reflection_intensity_track: None,
            emissive_intensity: default_opacity_one(),
            alpha_test: 0.0,
            reflection: false,
            ao_texture: None,
            preserved: BTreeMap::new(),
        }
    }
}

/// Material+ Matcap material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatcapMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    pub color: PropertyTrack,
    pub brightness: PropertyTrack,
    pub opacity: PropertyTrack,
    pub transparent: bool,
    pub blending: u32,
    pub side: u32,
}

impl Default for MatcapMaterial {
    fn default() -> Self {
        Self {
            texture: None,
            color: PropertyTrack::color([1.0, 1.0, 1.0]),
            brightness: PropertyTrack::number(1.0),
            opacity: PropertyTrack::number(1.0),
            transparent: false,
            blending: 1,
            side: 0,
        }
    }
}

/// Material+ Image+ material (unlit image with animatable opacity and corrected UVs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImagePlusMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    pub opacity: PropertyTrack,
    pub transparent: bool,
    pub blending: u32,
    pub wrap: u32,
    pub repeat: PropertyTrack,
    pub offset: PropertyTrack,
    pub center: PropertyTrack,
    pub rotation: PropertyTrack,
    pub side: u32,
}

impl Default for ImagePlusMaterial {
    fn default() -> Self {
        Self {
            texture: None,
            opacity: PropertyTrack::number(1.0),
            transparent: false,
            blending: 1,
            wrap: 1,
            repeat: PropertyTrack::vec2([1.0, 1.0]),
            offset: PropertyTrack::vec2([0.0, 0.0]),
            center: PropertyTrack::vec2([0.0, 0.0]),
            rotation: PropertyTrack::number(0.0),
            side: 0,
        }
    }
}

/// 3D surface material specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MaterialSpec {
    SingleColor {
        color: PropertyTrack,
        #[serde(default = "default_side_both")]
        side: u32,
    },
    Texture(Box<TextureMaterial>),
    Video(Box<VideoMaterial>),
    /// CM3 `"custom"` metallic-roughness PBR material.
    CustomPbr(Box<CustomPbrMaterial>),
    CustomShader {
        frag_shader: String,
        #[serde(default)]
        custom_properties: Vec<CustomProperty>,
    },
    PbrPlus(Box<PbrPlusMaterial>),
    Matcap(Box<MatcapMaterial>),
    ImagePlus(Box<ImagePlusMaterial>),
    NodeMaterial {
        schema_version: u32,
        resolution: u32,
        graph: serde_json::Value,
    },
    Unknown {
        material_type: String,
        payload: serde_json::Value,
    },
}

impl MaterialSpec {
    #[must_use]
    pub fn single_color_default() -> Self {
        Self::SingleColor {
            color: PropertyTrack::color([1.0, 1.0, 1.0]),
            side: 2,
        }
    }
}

/// Post-processing effect instance attached to a layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectInstance {
    pub id: Uuid,
    pub name: String,
    pub kind: EffectKind,
    #[serde(default = "default_option_on")]
    pub enabled: PropertyTrack,
    #[serde(default)]
    pub params: BTreeMap<String, PropertyTrack>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Discriminated effect type.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectKind {
    /// One of the 44 standard CM3 effects by internal ID (e.g. `"bloom"`, `"wavy"`).
    Standard(String),
    /// CM3 type 1 (`effect.shader`): custom GLSL ES 1.00 fragment shader.
    CustomShader {
        frag_shader: String,
        custom_properties: Vec<CustomProperty>,
    },
    /// CM3 type 0 (`effect.group`): macro container holding child effects.
    EffectGroup {
        custom_properties: Vec<CustomProperty>,
        children: Vec<EffectInstance>,
    },
    /// Toggleable Zoidium native plugin or unknown external effect.
    Plugin {
        plugin_id: String,
        effect_id: String,
    },
}

impl Serialize for EffectKind {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        #[derive(Serialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum EffectKindSer<'a> {
            Standard {
                id: &'a str,
            },
            CustomShader {
                frag_shader: &'a str,
                custom_properties: &'a [CustomProperty],
            },
            EffectGroup {
                custom_properties: &'a [CustomProperty],
                children: &'a [EffectInstance],
            },
            Plugin {
                plugin_id: &'a str,
                effect_id: &'a str,
            },
        }

        let helper = match self {
            Self::Standard(id) => EffectKindSer::Standard { id },
            Self::CustomShader {
                frag_shader,
                custom_properties,
            } => EffectKindSer::CustomShader {
                frag_shader,
                custom_properties,
            },
            Self::EffectGroup {
                custom_properties,
                children,
            } => EffectKindSer::EffectGroup {
                custom_properties,
                children,
            },
            Self::Plugin {
                plugin_id,
                effect_id,
            } => EffectKindSer::Plugin {
                plugin_id,
                effect_id,
            },
        };
        helper.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for EffectKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum EffectKindDe {
            Standard {
                id: String,
            },
            CustomShader {
                frag_shader: String,
                #[serde(default)]
                custom_properties: Vec<CustomProperty>,
            },
            EffectGroup {
                #[serde(default)]
                custom_properties: Vec<CustomProperty>,
                #[serde(default)]
                children: Vec<EffectInstance>,
            },
            Plugin {
                plugin_id: String,
                effect_id: String,
            },
        }

        match EffectKindDe::deserialize(deserializer)? {
            EffectKindDe::Standard { id } => Ok(Self::Standard(id)),
            EffectKindDe::CustomShader {
                frag_shader,
                custom_properties,
            } => Ok(Self::CustomShader {
                frag_shader,
                custom_properties,
            }),
            EffectKindDe::EffectGroup {
                custom_properties,
                children,
            } => Ok(Self::EffectGroup {
                custom_properties,
                children,
            }),
            EffectKindDe::Plugin {
                plugin_id,
                effect_id,
            } => Ok(Self::Plugin {
                plugin_id,
                effect_id,
            }),
        }
    }
}

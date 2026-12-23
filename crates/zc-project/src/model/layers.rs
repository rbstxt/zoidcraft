use super::*;

/// 2D compositing layer node (covers CM3 types `0..8`, Camera+ layer, PrecompRef, and plugin layers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: Uuid,
    pub name: String,
    pub kind: LayerKind,
    #[serde(default = "default_resolution")]
    pub resolution: [u32; 2],
    #[serde(default = "default_vec2_zero")]
    pub position: PropertyTrack,
    #[serde(default = "default_vec2_one")]
    pub scale: PropertyTrack,
    #[serde(default)]
    pub rotation: PropertyTrack,
    #[serde(default = "default_vec2_zero")]
    pub anchor: PropertyTrack,
    #[serde(default = "default_opacity_one")]
    pub opacity: PropertyTrack,
    #[serde(default = "default_blending")]
    pub blending: String,
    #[serde(default)]
    pub effects: Vec<EffectInstance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl Layer {
    #[must_use]
    pub fn new(name: impl Into<String>, kind: LayerKind, resolution: [u32; 2]) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            kind,
            resolution,
            position: default_vec2_zero(),
            scale: default_vec2_one(),
            rotation: PropertyTrack::number(0.0),
            anchor: default_vec2_zero(),
            opacity: default_opacity_one(),
            blending: default_blending(),
            effects: Vec::new(),
            preserved: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn new_scene_3d(resolution: [u32; 2], objects: Vec<Object3D>) -> Self {
        Self::new(
            "Scene",
            LayerKind::Scene3D {
                objects,
                shadow_mode: CompatMode::Current,
            },
            resolution,
        )
    }
}

/// Discriminated layer content variant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayerKind {
    /// CM3 type 0 (`layer.texture`): decoded video texture from clip media.
    Video {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media: Option<String>,
    },
    /// CM3 type 1 (`layer.adjustment`): snapshots backdrop below and runs effects.
    Adjustment,
    /// CM3 type 2 (`layer.composite`): nested layer stack stored bottom-to-top (`0 -> M-1`).
    Composite {
        #[serde(default)]
        layers: Vec<Layer>,
    },
    /// CM3 type 3 (`layer.image`): static image asset.
    Image {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
    },
    /// CM3 type 4 (`layer.scene`): 3D scene graph rendered via active camera.
    Scene3D {
        #[serde(default)]
        objects: Vec<Object3D>,
        #[serde(default)]
        shadow_mode: CompatMode,
    },
    /// CM3 type 5 (`layer`): empty transparent generator host for shader effects.
    Generator,
    /// CM3 type 6 (`layer.shape`): 2D vector shape tree.
    Shape2D {
        #[serde(default)]
        shapes: Vec<Shape2DNode>,
    },
    /// CM3 type 7 (`layer.shape.text`): 2D outline text layer.
    Text2D {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        font: Option<String>,
        size: u32,
        #[serde(default)]
        shapes: Vec<Shape2DNode>,
    },
    /// CM3 type 8 (`layer.shape.preset`): built-in ellipse/rectangle preset.
    PresetShape2D {
        preset: PresetShapeKind,
        #[serde(default)]
        shapes: Vec<Shape2DNode>,
    },
    /// Camera+ timeline camera layer (type 9).
    CameraLayer { camera: Box<CameraData> },
    /// Precomp+ nested composition reference.
    PrecompRef { composition_id: Uuid },
    /// Unknown or disabled plugin layer preserved verbatim.
    Plugin {
        plugin_type: String,
        payload: serde_json::Value,
    },
}

/// Built-in 2D preset shape kinds (`layer.shape.preset`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetShapeKind {
    #[default]
    Ellipse,
    Rectangle,
}

/// 2D vector shape hierarchy node (`shape.group` = 0, `shape.path` = 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shape2DNode {
    pub id: Uuid,
    pub name: String,
    pub kind: Shape2DKind,
    #[serde(default = "default_vec2_zero")]
    pub position: PropertyTrack,
    #[serde(default)]
    pub rotation: PropertyTrack,
    #[serde(default = "default_vec2_one")]
    pub scale: PropertyTrack,
    #[serde(default)]
    pub operations: Vec<DrawOp>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

/// Variant of a `Shape2DNode`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Shape2DKind {
    Group {
        #[serde(default)]
        children: Vec<Shape2DNode>,
    },
    Path {
        path: serde_json::Value,
    },
}

/// 2D shape paint operation (`draw.fill` = 0, `draw.stroke` = 1).
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DrawOp {
    Fill {
        color: PropertyTrack,
    },
    Stroke {
        color: PropertyTrack,
        size: PropertyTrack,
        opacity: PropertyTrack,
    },
}

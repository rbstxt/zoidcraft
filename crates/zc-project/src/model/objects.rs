use super::*;

/// 3D scene graph object node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Object3D {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_option_on")]
    pub enabled: PropertyTrack,
    #[serde(default = "default_vec3_zero")]
    pub position: PropertyTrack,
    #[serde(default = "default_vec3_zero")]
    pub rotation: PropertyTrack,
    #[serde(default = "default_vec3_one")]
    pub scale: PropertyTrack,
    #[serde(default)]
    pub euler_order: EulerOrder,
    pub kind: Object3DKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialSpec>,
    /// Optional per-face material overrides (e.g. `"front"`, `"side"`, `"bevel"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub material_slots: BTreeMap<String, MaterialSpec>,
    #[serde(default)]
    pub constraints: ObjectConstraints,
    #[serde(default)]
    pub zoidium_uv_mode: CompatMode,
    #[serde(default)]
    pub zoidium_shadow_mode: CompatMode,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub preserved: BTreeMap<String, serde_json::Value>,
}

impl Object3D {
    #[must_use]
    pub fn new(name: impl Into<String>, kind: Object3DKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            enabled: default_option_on(),
            position: default_vec3_zero(),
            rotation: default_vec3_zero(),
            scale: default_vec3_one(),
            euler_order: EulerOrder::Xyz,
            kind,
            material: None,
            material_slots: BTreeMap::new(),
            constraints: ObjectConstraints::default(),
            zoidium_uv_mode: CompatMode::Current,
            zoidium_shadow_mode: CompatMode::Current,
            preserved: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn new_perspective_camera() -> Self {
        let mut obj = Self::new("Perspective Camera", Object3DKind::Camera(Box::default()));
        obj.position = PropertyTrack::vec3([0.0, 0.0, 80.0]);
        obj
    }

    #[must_use]
    pub fn new_spot_light() -> Self {
        let mut obj = Self::new("Light", Object3DKind::Light(Box::new(LightData::spot())));
        obj.position = PropertyTrack::vec3([25.0, 35.0, 55.0]);
        obj
    }

    #[must_use]
    pub fn new_text_3d(text: impl Into<String>) -> Self {
        let data = Text3DData {
            text: text.into(),
            ..Default::default()
        };
        let mut obj = Self::new("Text", Object3DKind::Text3D(Box::new(data)));
        obj.material = Some(MaterialSpec::single_color_default());
        obj
    }

    #[must_use]
    pub fn new_shape_3d(name: impl Into<String>, shape: Shape3DKind) -> Self {
        let mut obj = Self::new(name, Object3DKind::Shape3D(shape));
        obj.material = Some(MaterialSpec::single_color_default());
        obj
    }
}

/// Discriminated 3D object payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Object3DKind {
    Group {
        #[serde(default)]
        reflection_visibility: u32,
        #[serde(default)]
        custom_properties: Vec<CustomProperty>,
        #[serde(default)]
        children: Vec<Object3D>,
    },
    Text3D(Box<Text3DData>),
    Shape3D(Shape3DKind),
    Light(Box<LightData>),
    Camera(Box<CameraData>),
    Particles(Box<ParticlesData>),
    Model(Box<ModelData>),
    Dummy {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        original_type: Option<String>,
        payload: serde_json::Value,
    },
}

/// Alignment center-point mode for 3D Text (`positionMode` `0..=6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Text3DAlign {
    #[default]
    Center,
    Left,
    Right,
    Top,
    Bottom,
    Front,
    Back,
}

impl Text3DAlign {
    #[must_use]
    pub const fn from_cm3_id(id: u32) -> Self {
        match id {
            1 => Self::Left,
            2 => Self::Right,
            3 => Self::Top,
            4 => Self::Bottom,
            5 => Self::Front,
            6 => Self::Back,
            _ => Self::Center,
        }
    }
}

/// Extruded 3D text geometry parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Text3DData {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// `[height, thickness]` (CM3 default `[20, 3]`).
    pub size: [f64; 2],
    pub detail: u32,
    pub bevel: bool,
    /// Bevel Z depth (CM3 `bevelSize[0]`, default `0.1`).
    pub bevel_thickness: f64,
    /// Bevel XY outset (CM3 `bevelSize[1]`, default `0.5`).
    pub bevel_size: f64,
    #[serde(default)]
    pub position_mode: Text3DAlign,
    #[serde(default)]
    pub text_scale_mode: CompatMode,
    /// Text+ letter spacing (`-200..200`, default `0`).
    #[serde(default)]
    pub spacing: f64,
    /// Text+ dynamic character index offset (default `0`).
    #[serde(default)]
    pub character_index_offset: PropertyTrack,
    /// Text+ dynamic character count override (default `0`).
    #[serde(default)]
    pub character_count_override: PropertyTrack,
    /// Text+ bevel side (`0 = outside`, `1 = inside`, default `0`).
    #[serde(default)]
    pub bevel_side: u32,
    /// Text+ bevel segment detail (`1..100`, default `3`).
    #[serde(default = "default_bevel_detail")]
    pub bevel_detail: u32,
    /// Text+ bevel profile (`0 = flat`, `1 = round`, default `1`).
    #[serde(default = "default_bevel_profile")]
    pub bevel_profile: u32,
    /// Text+ bevel tension (`0..1`, default `0.5`).
    #[serde(default = "default_bevel_tension")]
    pub bevel_tension: f64,
}

impl Default for Text3DData {
    fn default() -> Self {
        Self {
            text: "text".to_owned(),
            font: Some(DEFAULT_FONT_PRESET.to_owned()),
            size: [20.0, 3.0],
            detail: 5,
            bevel: false,
            bevel_thickness: 0.1,
            bevel_size: 0.5,
            position_mode: Text3DAlign::Center,
            text_scale_mode: CompatMode::Current,
            spacing: 0.0,
            character_index_offset: PropertyTrack::number(0.0),
            character_count_override: PropertyTrack::number(0.0),
            bevel_side: 0,
            bevel_detail: default_bevel_detail(),
            bevel_profile: default_bevel_profile(),
            bevel_tension: default_bevel_tension(),
        }
    }
}

/// Procedural 3D primitive shapes (CM3 sub-types `1..7, 99` + Geometry+ primitives).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Shape3DKind {
    /// CM3 `objectType: 1`.
    Box { size: [f64; 3] },
    /// CM3 `objectType: 2`. Note CM3 inversion: `cylinder_openEnded == 0` => `open_ended = true`.
    Cylinder {
        top_radius: f64,
        bottom_radius: f64,
        height: f64,
        detail: u32,
        open_ended: bool,
    },
    /// CM3 `objectType: 3`.
    Rectangle { size: [f64; 2] },
    /// CM3 `objectType: 4`.
    Circle { radius: f64, detail: u32 },
    /// CM3 `objectType: 5`.
    Sphere {
        radius: f64,
        width_segments: u32,
        height_segments: u32,
    },
    /// CM3 `objectType: 6`.
    Donut {
        radius: f64,
        tube: f64,
        radial_segments: u32,
        tubular_segments: u32,
    },
    /// CM3 `objectType: 7`.
    Wire {
        size: [f64; 3],
        thickness: f64,
        loops: u32,
        inner_segments: u32,
        outer_segments: u32,
    },
    /// CM3 `objectType: 99`.
    CustomGeometry {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asset_id: Option<String>,
    },
    // --- Geometry+ / ZoidCraft native primitives ---
    Cone {
        radius: f64,
        height: f64,
        detail: u32,
        open_ended: bool,
        #[serde(default)]
        top_radius: f64,
        #[serde(default)]
        shading: u32,
    },
    RoundedBox {
        size: [f64; 3],
        radius: f64,
        segments: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner_radius: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner_segments: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bevel_size: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bevel_segments: Option<u32>,
        #[serde(default)]
        shading: u32,
    },
    Tetrahedron {
        radius: f64,
        detail: u32,
        #[serde(default)]
        shading: u32,
    },
    Octahedron {
        radius: f64,
        detail: u32,
        #[serde(default)]
        shading: u32,
    },
    Dodecahedron {
        radius: f64,
        detail: u32,
        #[serde(default)]
        shading: u32,
    },
    Icosahedron {
        radius: f64,
        detail: u32,
        #[serde(default)]
        shading: u32,
    },
    Capsule {
        radius: f64,
        length: f64,
        cap_segments: u32,
        radial_segments: u32,
        #[serde(default)]
        shading: u32,
    },
    TorusKnot {
        radius: f64,
        tube: f64,
        tubular_segments: u32,
        radial_segments: u32,
        p: u32,
        q: u32,
    },
    /// Geometry+ hollow cylinder (`zoidium:geometry-plus/tube`).
    Tube {
        #[serde(default = "default_tube_outer_radius")]
        outer_radius: f64,
        #[serde(default = "default_tube_inner_radius")]
        inner_radius: f64,
        #[serde(default = "default_tube_height")]
        height: f64,
        #[serde(default = "default_tube_radial_segments")]
        radial_segments: u32,
        #[serde(default)]
        open_ended: bool,
        #[serde(default)]
        shading: u32,
    },
    /// Geometry+ procedural gear (`zoidium:geometry-plus/gear`).
    Gear {
        #[serde(default = "default_gear_teeth")]
        teeth: u32,
        #[serde(default = "default_gear_inner_radius")]
        inner_radius: f64,
        #[serde(default = "default_gear_outer_radius")]
        outer_radius: f64,
        #[serde(default = "default_gear_thickness")]
        thickness: f64,
        #[serde(default = "default_gear_tooth_width")]
        tooth_width: f64,
        #[serde(default = "default_gear_bevel_size")]
        bevel_size: f64,
        #[serde(default = "default_gear_bevel_segments")]
        bevel_segments: u32,
        #[serde(default)]
        shading: u32,
    },
    /// Geometry+ helical tube (`zoidium:geometry-plus/helix`).
    Helix {
        #[serde(default = "default_helix_radius")]
        radius: f64,
        #[serde(default = "default_helix_height")]
        height: f64,
        #[serde(default = "default_helix_turns")]
        turns: f64,
        #[serde(default = "default_helix_tube_radius")]
        tube_radius: f64,
        #[serde(default = "default_helix_path_segments")]
        path_segments: u32,
        #[serde(default = "default_helix_radial_segments")]
        radial_segments: u32,
        #[serde(default)]
        shading: u32,
    },
    /// Geometry+ swept 3D spline tube (`zoidium:geometry-plus/spline`).
    Spline {
        #[serde(default = "default_spline_points")]
        points: Vec<[f64; 3]>,
        #[serde(default = "default_spline_interpolation")]
        interpolation: String,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        start: f64,
        #[serde(default = "default_one_f64")]
        end: f64,
        #[serde(default = "default_spline_thickness")]
        thickness: f64,
        #[serde(default = "default_gradient_white")]
        thickness_map: Vec<GradientStop>,
        #[serde(default = "default_spline_gradient_space")]
        gradient_space: String,
        #[serde(default = "default_one_f64")]
        tension: f64,
        #[serde(default = "default_spline_path_segments")]
        path_segments: u32,
        #[serde(default = "default_spline_radial_segments")]
        radial_segments: u32,
        #[serde(default = "default_spline_caps")]
        caps: String,
        #[serde(default = "default_spline_cap_style")]
        cap_style: String,
        #[serde(default)]
        shading: u32,
    },
    /// Geometry generated by an installed API-1 plugin module. `plugin` is the full
    /// contribution id `plugin-id/contribution-id`; `version` records the plugin version at
    /// authoring time and `properties` the authored, schema-coerced property values. When the
    /// plugin is missing the object keeps every value and renders nothing.
    PluginGeometry {
        plugin: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        version: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        properties: BTreeMap<String, serde_json::Value>,
    },
}

/// 3D light sub-type (CM3 `1..4` + ZoidCraft `Ambient`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightKind {
    #[default]
    Spot,
    Point,
    Directional,
    Hemisphere,
    Ambient,
}

/// 3D light parameters and shadow configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightData {
    pub kind: LightKind,
    pub color: PropertyTrack,
    pub ground_color: PropertyTrack,
    pub target: PropertyTrack,
    pub intensity: PropertyTrack,
    /// Spot cone angle in **degrees** (`[0, 90]`, default `60`).
    pub angle: PropertyTrack,
    pub penumbra: f64,
    pub decay: f64,
    pub distance: f64,
    pub cast_shadow: bool,
    pub shadow_map_size: u32,
    pub shadow_bias: f64,
}

impl LightData {
    #[must_use]
    pub fn spot() -> Self {
        Self {
            kind: LightKind::Spot,
            color: PropertyTrack::color([1.0, 1.0, 1.0]),
            ground_color: PropertyTrack::color([1.0, 1.0, 1.0]),
            target: PropertyTrack::vec3([0.0, 0.0, 0.0]),
            intensity: PropertyTrack::number(1.0),
            angle: PropertyTrack::number(60.0),
            penumbra: 0.5,
            decay: 1.0,
            distance: 0.0,
            cast_shadow: true,
            shadow_map_size: 1024,
            shadow_bias: 0.002,
        }
    }

    #[must_use]
    pub fn for_kind(kind: LightKind) -> Self {
        let mut data = Self::spot();
        data.kind = kind;
        data.cast_shadow = matches!(
            kind,
            LightKind::Spot | LightKind::Point | LightKind::Directional
        );
        data
    }
}

/// 3D camera projection type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraKind {
    #[default]
    Perspective,
    Orthographic,
}

/// CM3 deterministic 4-channel camera shake parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraShakeParams {
    /// `0` = rotate, `1` = move.
    pub mode: u32,
    pub amplitude: [f64; 4],
    pub frequency: [f64; 4],
    pub phase: [f64; 4],
    pub noise: [f64; 4],
    pub smooth: [f64; 4],
}

impl Default for CameraShakeParams {
    fn default() -> Self {
        Self {
            mode: 0,
            amplitude: [12.0, 12.0, 40.0, 20.0],
            frequency: [0.6, 0.8, 0.7, 0.9],
            phase: [0.0, 11.0, 20.0, 31.0],
            noise: [0.9, 0.9, 0.9, 0.55],
            smooth: [1.0, 1.0, 1.0, 1.0],
        }
    }
}

/// Camera+ Depth of Field parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraDofParams {
    pub enabled: bool,
    /// Optional animated `depthOfField.enabled` track (`Option(0|1)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_track: Option<PropertyTrack>,
    pub focus_distance: PropertyTrack,
    /// Camera+ aperture (`0..40`, default `3.0`).
    pub aperture: PropertyTrack,
    pub focus_area_width: PropertyTrack,
    /// Near blur level in percent (`0..400`, default `100.0`).
    pub near_blur: PropertyTrack,
    /// Far blur level in percent (`0..400`, default `100.0`).
    pub far_blur: PropertyTrack,
}

impl Default for CameraDofParams {
    fn default() -> Self {
        Self {
            enabled: false,
            enabled_track: None,
            focus_distance: PropertyTrack::number(80.0),
            aperture: PropertyTrack::number(3.0),
            focus_area_width: PropertyTrack::number(0.0),
            near_blur: PropertyTrack::number(100.0),
            far_blur: PropertyTrack::number(100.0),
        }
    }
}

/// Camera+ deterministic seeded Vibrate parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraVibrateParams {
    pub enabled: bool,
    pub seed: u32,
    pub position_amplitude: PropertyTrack,
    /// Rotation amplitude in **degrees** (`* PI / 180` at evaluation time).
    pub rotation_amplitude: PropertyTrack,
    pub frequency: PropertyTrack,
    #[serde(default)]
    pub regular_pulse: bool,
    #[serde(default)]
    pub relative: bool,
    #[serde(default)]
    pub enable_position: bool,
    #[serde(default)]
    pub enable_rotation: bool,
    #[serde(default = "default_vibrate_frequency")]
    pub position_frequency: PropertyTrack,
    #[serde(default = "default_vibrate_frequency")]
    pub rotation_frequency: PropertyTrack,
}

impl Default for CameraVibrateParams {
    fn default() -> Self {
        Self {
            enabled: true,
            seed: 0,
            position_amplitude: PropertyTrack::vec3([0.0, 0.0, 0.0]),
            rotation_amplitude: PropertyTrack::vec3([0.0, 0.0, 0.0]),
            frequency: default_vibrate_frequency(),
            regular_pulse: false,
            relative: false,
            enable_position: false,
            enable_rotation: false,
            position_frequency: default_vibrate_frequency(),
            rotation_frequency: default_vibrate_frequency(),
        }
    }
}

/// 3D Camera parameters (CM3 Perspective/Orthographic + Shake + Camera+ DOF/Vibrate).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraData {
    pub kind: CameraKind,
    /// Vertical field of view in degrees (default `60`).
    pub fov: PropertyTrack,
    pub near: f64,
    pub far: f64,
    pub zoom: PropertyTrack,
    pub shake_amplitude: PropertyTrack,
    pub shake_speed: PropertyTrack,
    pub shake: CameraShakeParams,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dof: Option<CameraDofParams>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrate: Option<CameraVibrateParams>,
    /// Camera+ active camera toggle (`active`, default `true`).
    #[serde(default = "default_true")]
    pub active: bool,
    /// Camera+ focal length in mm (`1..10000`, default `35.0`).
    #[serde(default = "default_focal_length")]
    pub focal_length: PropertyTrack,
    /// Camera+ horizontal film gate width in mm (default `36.0`).
    #[serde(default = "default_film_gate")]
    pub film_gate: f64,
    /// Camera+ horizontal film offset (`-1000..1000`, default `0.0`).
    #[serde(default)]
    pub film_offset_x: PropertyTrack,
    /// Camera+ vertical film offset (`-1000..1000`, default `0.0`).
    #[serde(default)]
    pub film_offset_y: PropertyTrack,
    /// Camera+ per-camera motion blur settings (`properties.motionBlur`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<CameraMotionBlurParams>,
}

impl Default for CameraData {
    fn default() -> Self {
        Self {
            kind: CameraKind::Perspective,
            fov: PropertyTrack::number(60.0),
            near: 0.1,
            far: 5000.0,
            zoom: PropertyTrack::number(1.0),
            shake_amplitude: PropertyTrack::number(0.0),
            shake_speed: PropertyTrack::number(30.0),
            shake: CameraShakeParams::default(),
            dof: None,
            vibrate: None,
            active: true,
            focal_length: default_focal_length(),
            film_gate: default_film_gate(),
            film_offset_x: PropertyTrack::number(0.0),
            film_offset_y: PropertyTrack::number(0.0),
            motion_blur: None,
        }
    }
}

/// CM3 stateless deterministic GPU particle emitter parameters (Spec 03 §3.8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticlesData {
    pub time: PropertyTrack,
    pub color: Vec<GradientStop>,
    pub size: Vec<GradientStop>,
    pub number: u32,
    pub rate: f64,
    pub lifetime: f64,
    /// `0: box`, `1: sphere`, `2: disk`.
    pub pdist: u32,
    pub ipos: [f64; 3],
    pub pspread: [f64; 3],
    pub iradius: f64,
    pub rspread: f64,
    /// `0: box`, `1: sphere`.
    pub vdist: u32,
    pub ivel: [f64; 3],
    pub vspread: [f64; 3],
    pub irvel: f64,
    pub rvspread: f64,
    pub accel: [f64; 3],
    /// Initial rotation in degrees.
    pub iang: f64,
    /// Rotation spread in degrees.
    pub aspread: f64,
    /// Angular velocity in degrees/sec.
    pub angvel: f64,
    /// Angular velocity spread in degrees/sec.
    pub avspread: f64,
    /// `0: normal`, `1: add`.
    pub blending: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Particles+ monochrome sprite preset ID (`_zoidiumParticlesPlusSprite`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite_preset: Option<String>,
}

impl Default for ParticlesData {
    fn default() -> Self {
        Self {
            time: PropertyTrack::number(0.0),
            color: GradientStop::white_default(),
            size: GradientStop::white_default(),
            number: 0,
            rate: 0.0,
            lifetime: 0.0,
            pdist: 0,
            ipos: [0.0, 0.0, 0.0],
            pspread: [1.0, 1.0, 1.0],
            iradius: 0.0,
            rspread: 0.0,
            vdist: 0,
            ivel: [0.0, 0.0, 0.0],
            vspread: [0.0, 0.0, 0.0],
            irvel: 0.0,
            rvspread: 0.0,
            accel: [0.0, 0.0, 0.0],
            iang: 0.0,
            aspread: 0.0,
            angvel: 0.0,
            avspread: 0.0,
            blending: 0,
            texture: None,
            sprite_preset: None,
        }
    }
}

/// Multi-mesh 3D model object (CM3 preset models `1, 2` and ZoidCraft OBJ/glTF assets).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModelData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_type: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_properties: BTreeMap<String, PropertyTrack>,
}

/// Zoidium 3D constraints attached to an `Object3D`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ObjectConstraints {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoidium_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_to: Option<TrackToConstraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<FollowConstraint>,
}

/// Track-To orientation constraint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackToConstraint {
    pub target_id: String,
    /// `0:+X, 1:+Y, 2:+Z, 3:-X, 4:-Y, 5:-Z`.
    pub track_axis: u32,
    /// `0:X, 1:Y, 2:Z`.
    pub up_axis: u32,
    pub influence: PropertyTrack,
}

/// Follow transform constraint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FollowConstraint {
    pub target_id: String,
    /// `0: world`, `1: local`.
    pub space: u32,
    pub follow_position: bool,
    pub follow_rotation: bool,
    pub follow_scale: bool,
    pub position_offset: PropertyTrack,
    pub rotation_offset: PropertyTrack,
    pub scale_offset: PropertyTrack,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_pose: Option<serde_json::Value>,
}

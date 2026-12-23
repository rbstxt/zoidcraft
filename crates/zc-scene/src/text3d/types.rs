use super::*;

/// Errors produced when parsing a font or tessellating 3D text geometry.
#[derive(Debug, Error)]
pub enum Text3DError {
    #[error("failed to parse font face: {0}")]
    FontParse(#[from] ttf_parser::FaceParsingError),
    #[error("failed to tessellate glyph outlines: {0}")]
    Tessellation(String),
}

/// CM3 3D Text center-point alignment modes (Spec 03 §3.4).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum TextAlignMode {
    #[default]
    Center = 0,
    Left = 1,
    Right = 2,
    Top = 3,
    Bottom = 4,
    Front = 5,
    Back = 6,
}

impl TextAlignMode {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Left,
            2 => Self::Right,
            3 => Self::Top,
            4 => Self::Bottom,
            5 => Self::Front,
            6 => Self::Back,
            _ => Self::Center,
        }
    }

    /// Computes the exact CM3 / Zoidium translation offset for raw mesh bounds `[b_min, b_max]`.
    ///
    /// Matches `PZ.object3d.text.center()` (`core-1.0.102.js`) and `getCenterOffset`
    /// (`plugins/text-plus/text-plus-utils.js:406-437`):
    /// - `Center (0)`: `-(min + max) / 2`
    /// - `Left   (1)`: `x = 0` (preserves pen origin / left sidebearing)
    /// - `Right  (2)`: `x = -(min.x + max.x)`
    /// - `Top    (3)`: `y = -(min.y + max.y)`
    /// - `Bottom (4)`: `y = 0` (preserves typography baseline for descenders)
    /// - `Front  (5)`: `z = -(min.z + max.z)`
    /// - `Back   (6)`: `z = 0`
    #[must_use]
    pub fn alignment_offset(self, b_min: Vec3, b_max: Vec3) -> Vec3 {
        let mut offset = -0.5 * (b_min + b_max);
        match self {
            Self::Center => {}
            Self::Left => offset.x = 0.0,
            Self::Right => offset.x *= 2.0,
            Self::Top => offset.y *= 2.0,
            Self::Bottom => offset.y = 0.0,
            Self::Front => offset.z *= 2.0,
            Self::Back => offset.z = 0.0,
        }
        offset
    }
}

/// Text3D bevel side (`bevelSide`: `0 = both`, `1 = front`, `2 = back`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum BevelSide {
    /// Bevel both front and back faces (`bevelSide = 0`).
    #[default]
    Both = 0,
    /// Bevel front face only (`bevelSide = 1`).
    Front = 1,
    /// Bevel back face only (`bevelSide = 2`).
    Back = 2,
}

impl BevelSide {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Front,
            2 => Self::Back,
            _ => Self::Both,
        }
    }
}

/// Zoidium Text+ bevel cap profile (`bevelProfile`: `0 = flat`, `1 = round`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum BevelProfile {
    Flat = 0,
    #[default]
    Round = 1,
}

impl BevelProfile {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            0 => Self::Flat,
            _ => Self::Round,
        }
    }
}

/// Zoidium `zoidiumTextScaleMode` (`plugins/text-plus/legacy-text-scale.js`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TextScaleMode {
    /// Neutralizes parent Text scale on the container and reapplies it to glyph layout & mesh
    /// so per-character rotations happen in unscaled space.
    #[default]
    Current,
    /// Keeps Text scale on the parent container (`splitState.textScale = [1, 1, 1]`).
    Legacy,
}

/// Extended Text+ bevel, kerning, line-height, and scale-compensation options.
#[derive(Clone, Debug, PartialEq)]
pub struct Text3DExtendedOptions {
    pub bevel_side: BevelSide,
    pub bevel_profile: BevelProfile,
    /// Bevel curve tension in `[0.0, 1.0]` (default `0.5` -> `pow = 1.0` standard quarter-circle).
    pub bevel_tension: f32,
    /// Applies TTF `kern` table pairs when `true`. Disabled by default for Three.js r91 / CM3 parity.
    pub kerning: bool,
    /// Computes line height from `(bbox.yMax - bbox.yMin + underlineThickness) * scale`
    /// matching Three.js r91 `Font.generateShapes` when `true` (default).
    pub use_font_line_height: bool,
    /// Controls Text+ per-character scale compensation (`zoidiumTextScaleMode`).
    pub text_scale_mode: TextScaleMode,
}

impl Default for Text3DExtendedOptions {
    fn default() -> Self {
        Self {
            bevel_side: BevelSide::Both,
            bevel_profile: BevelProfile::Round,
            bevel_tension: 0.5,
            kerning: false,
            use_font_line_height: true,
            text_scale_mode: TextScaleMode::Current,
        }
    }
}

/// Per-character 3D mesh and layout node for Zoidium Text+ split rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct Text3DCharacterMesh {
    pub character: char,
    pub index: usize,
    pub source_index: usize,
    pub layout_pos: Vec2,
    pub advance: f32,
    pub glyph_center: Vec3,
    pub anchor_pos: Vec3,
    pub mesh_offset: Vec3,
    pub mesh_scale: Vec3,
    /// Whole-word layout frame used by Material+ normalized UVs.
    pub uv_reference: UvReferenceFrame,
    pub mesh: MeshData,
}

/// UV unwrapping strategy for extruded 3D text (Spec 03 §3.4).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum UvMode {
    /// Uniform texel density normalized by cap height H, arc-length U on walls.
    #[default]
    Current,
    /// Legacy Three.js r91 `WorldUVGenerator` raw object-space coordinates.
    Legacy,
}

/// Configuration for 3D extruded & beveled text mesh generation.
#[derive(Clone, Debug, PartialEq)]
pub struct Text3DParams {
    pub text: String,
    pub height: f32,
    pub thickness: f32,
    pub curve_segments: u32,
    pub bevel_enabled: bool,
    pub bevel_thickness: f32,
    pub bevel_size: f32,
    pub bevel_segments: u32,
    pub align: TextAlignMode,
    pub uv_mode: UvMode,
    pub letter_spacing: f32,
    pub line_height: f32,
}

impl Default for Text3DParams {
    fn default() -> Self {
        Self {
            text: String::from("text"),
            height: 20.0,
            thickness: 3.0,
            curve_segments: 5,
            bevel_enabled: false,
            bevel_thickness: 0.1,
            bevel_size: 0.5,
            bevel_segments: 3,
            align: TextAlignMode::Center,
            uv_mode: UvMode::Current,
            letter_spacing: 0.0,
            line_height: 1.2,
        }
    }
}

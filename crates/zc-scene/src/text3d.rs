use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::hash::Hash;
use std::sync::{Arc, Mutex, OnceLock};

use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use thiserror::Error;
use ttf_parser::{Face, GlyphId, OutlineBuilder};
use zc_geom::{Aabb3, Vec2, Vec3};

use crate::mesh::{MeshData, UvReferenceFrame, Vertex3D};

const MAX_FONT_CACHE_ENTRIES: usize = 2_048;

/// Fast content fingerprint for font byte slices used to key glyph outline and tessellation caches.
/// Hashes all bytes for fonts <= 64 KiB; for larger fonts (e.g. CJK), hashes the length,
/// table directory, and 128 strided 32-byte windows (~4 KiB total).
fn font_fingerprint(bytes: &[u8]) -> (u64, usize) {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    #[inline]
    fn mix_slice(mut h: u64, slice: &[u8]) -> u64 {
        let (chunks, rem) = slice.as_chunks::<8>();
        for &chunk in chunks {
            let word = u64::from_le_bytes(chunk);
            h ^= word;
            h = h.wrapping_mul(FNV_PRIME);
        }
        for &b in rem {
            h ^= u64::from(b);
            h = h.wrapping_mul(FNV_PRIME);
        }
        h
    }

    let len = bytes.len();
    let mut h = FNV_OFFSET ^ (len as u64);
    h = h.wrapping_mul(FNV_PRIME);
    if len <= 65_536 {
        h = mix_slice(h, bytes);
    } else {
        let dir_len = if len >= 12 {
            let num_tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
            (12 + num_tables.saturating_mul(16)).min(4_096).min(len)
        } else {
            len
        };
        h = mix_slice(h, &bytes[..dir_len]);
        const WINDOWS: usize = 128;
        const WIN_LEN: usize = 32;
        let span = len - WIN_LEN;
        for i in 0..WINDOWS {
            let off = (i * span) / (WINDOWS - 1);
            h = mix_slice(h, &bytes[off..off + WIN_LEN]);
        }
    }
    (h, len)
}

struct BoundedCache<K, V> {
    map: HashMap<K, V>,
    max_entries: usize,
}

impl<K: Eq + Hash, V: Clone> BoundedCache<K, V> {
    fn new(max_entries: usize) -> Self {
        Self {
            map: HashMap::with_capacity(max_entries.min(256)),
            max_entries,
        }
    }

    fn get(&self, key: &K) -> Option<V> {
        self.map.get(key).cloned()
    }

    fn insert(&mut self, key: K, val: V) {
        if self.map.len() >= self.max_entries {
            self.map.clear();
        }
        self.map.insert(key, val);
    }
}

/// Cached unit-height (`1.0 / upem`) 3D glyph contours and pre-tessellated CCW cap triangles.
struct CachedGlyph3D {
    contours: Vec<Vec<Vec2>>,
    cap_vertices: Vec<[f32; 2]>,
    cap_indices: Vec<u32>,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

struct CachedFallbackGlyph3D {
    glyph: Arc<CachedGlyph3D>,
    advance_norm: f32,
}

type Glyph3DCacheKey = (u64, usize, u16, u32);
type FallbackGlyphKey = (char, u32);
type Outline2DCacheKey = (u64, usize, char, u32);
type Bezier2DCacheKey = (u64, usize, char);
type Kern2DCacheKey = (u64, usize, char, char);

fn glyph_3d_cache() -> &'static Mutex<BoundedCache<Glyph3DCacheKey, Arc<CachedGlyph3D>>> {
    static CACHE: OnceLock<Mutex<BoundedCache<Glyph3DCacheKey, Arc<CachedGlyph3D>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

fn fallback_glyph_cache()
-> &'static Mutex<BoundedCache<FallbackGlyphKey, Arc<CachedFallbackGlyph3D>>> {
    static CACHE: OnceLock<Mutex<BoundedCache<FallbackGlyphKey, Arc<CachedFallbackGlyph3D>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(512)))
}

fn outline_2d_cache() -> &'static Mutex<BoundedCache<Outline2DCacheKey, Option<Arc<GlyphOutline2D>>>>
{
    static CACHE: OnceLock<Mutex<BoundedCache<Outline2DCacheKey, Option<Arc<GlyphOutline2D>>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

fn bezier_2d_cache()
-> &'static Mutex<BoundedCache<Bezier2DCacheKey, Option<Arc<GlyphBezierOutline2D>>>> {
    static CACHE: OnceLock<
        Mutex<BoundedCache<Bezier2DCacheKey, Option<Arc<GlyphBezierOutline2D>>>>,
    > = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

fn kern_2d_cache() -> &'static Mutex<BoundedCache<Kern2DCacheKey, (f64, bool)>> {
    static CACHE: OnceLock<Mutex<BoundedCache<Kern2DCacheKey, (f64, bool)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

fn tessellate_contours_ccw(
    contours: &[Vec<Vec2>],
    tolerance: f32,
    tessellator: &mut FillTessellator,
) -> Result<(Vec<[f32; 2]>, Vec<u32>), Text3DError> {
    if contours.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut path_builder = Path::builder();
    for contour in contours {
        if let Some((&first, rest)) = contour.split_first() {
            path_builder.begin(point(first.x, first.y));
            for &p in rest {
                path_builder.line_to(point(p.x, p.y));
            }
            path_builder.end(true);
        }
    }
    let path = path_builder.build();

    let mut cap_geo: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
    let fill_options = FillOptions::default()
        .with_fill_rule(FillRule::NonZero)
        .with_tolerance(tolerance);
    tessellator
        .tessellate_path(
            &path,
            &fill_options,
            &mut BuffersBuilder::new(&mut cap_geo, |v: FillVertex| {
                let p = v.position();
                [p.x, p.y]
            }),
        )
        .map_err(|e| Text3DError::Tessellation(format!("{e:?}")))?;

    for tri in cap_geo.indices.as_chunks_mut::<3>().0 {
        let p0 = cap_geo.vertices[tri[0] as usize];
        let p1 = cap_geo.vertices[tri[1] as usize];
        let p2 = cap_geo.vertices[tri[2] as usize];
        let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
        if area2 < 0.0 {
            tri.swap(1, 2);
        }
    }
    Ok((cap_geo.vertices, cap_geo.indices))
}

fn build_cached_glyph_3d_from_contours(
    contours: Vec<Vec<Vec2>>,
    tessellator: &mut FillTessellator,
) -> Result<Arc<CachedGlyph3D>, Text3DError> {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for contour in &contours {
        for &p in contour {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }
    let (cap_vertices, cap_indices) = tessellate_contours_ccw(&contours, 5e-4, tessellator)?;
    Ok(Arc::new(CachedGlyph3D {
        contours,
        cap_vertices,
        cap_indices,
        min_x,
        max_x,
        min_y,
        max_y,
    }))
}

fn get_or_build_glyph_3d(
    fp: (u64, usize),
    face: &Face<'_>,
    gid: GlyphId,
    curve_segments: u32,
    tessellator: &mut FillTessellator,
) -> Result<Arc<CachedGlyph3D>, Text3DError> {
    let segs = curve_segments.max(1);
    let key = (fp.0, fp.1, gid.0, segs);
    if let Some(hit) = glyph_3d_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return Ok(hit);
    }
    let unit_scale = 1.0 / f32::from(face.units_per_em().max(1));
    let mut collector = GlyphContourCollector::new(unit_scale, Vec2::ZERO, segs);
    face.outline_glyph(gid, &mut collector);
    collector.finish_current();
    let oriented = clean_and_orient_contours_tol(&collector.contours, 1e-14, 1e-12);
    let entry = build_cached_glyph_3d_from_contours(oriented, tessellator)?;
    glyph_3d_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, Arc::clone(&entry));
    Ok(entry)
}

fn get_or_build_fallback_glyph_3d(
    ch: char,
    curve_segments: u32,
    tessellator: &mut FillTessellator,
) -> Arc<CachedFallbackGlyph3D> {
    let segs = curve_segments.clamp(4, 16);
    let key = (ch, segs);
    if let Some(hit) = fallback_glyph_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return hit;
    }
    let (raw_contours, advance_norm) = fallback_glyph_contours(ch, segs);
    let mut contours = Vec::with_capacity(raw_contours.len());
    for (loop_pts, is_hole) in raw_contours {
        if let Some(mut cleaned) = clean_contour_points_tol(&loop_pts, 1e-14, 1e-12) {
            let area = signed_area_2d(&cleaned);
            if (!is_hole && area < 0.0) || (is_hole && area > 0.0) {
                cleaned.reverse();
            }
            contours.push(cleaned);
        }
    }
    let glyph = build_cached_glyph_3d_from_contours(contours, tessellator).unwrap_or_else(|_| {
        Arc::new(CachedGlyph3D {
            contours: Vec::new(),
            cap_vertices: Vec::new(),
            cap_indices: Vec::new(),
            min_x: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            min_y: f32::INFINITY,
            max_y: f32::NEG_INFINITY,
        })
    });
    let entry = Arc::new(CachedFallbackGlyph3D {
        glyph,
        advance_norm,
    });
    fallback_glyph_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, Arc::clone(&entry));
    entry
}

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

/// Collects glyph outline curves from `ttf-parser` into sampled 2D polygon contours.
struct GlyphContourCollector {
    contours: Vec<Vec<Vec2>>,
    current: Vec<Vec2>,
    cursor: Vec2,
    scale: f32,
    offset: Vec2,
    curve_segments: u32,
}

impl GlyphContourCollector {
    fn new(scale: f32, offset: Vec2, curve_segments: u32) -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
            cursor: Vec2::ZERO,
            scale,
            offset,
            curve_segments: curve_segments.max(1),
        }
    }

    fn transform(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(
            x * self.scale + self.offset.x,
            y * self.scale + self.offset.y,
        )
    }

    fn finish_current(&mut self) {
        if self.current.len() >= 3 {
            self.contours.push(std::mem::take(&mut self.current));
        } else {
            self.current.clear();
        }
    }
}

impl OutlineBuilder for GlyphContourCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_current();
        let p = self.transform(x, y);
        self.cursor = p;
        self.current.push(p);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.transform(x, y);
        if p.distance_squared(self.cursor) > 1e-14 {
            self.current.push(p);
            self.cursor = p;
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.cursor;
        let p1 = self.transform(x1, y1);
        let p2 = self.transform(x, y);
        let segs = self.curve_segments;
        for step in 1..=segs {
            let t = step as f32 / segs as f32;
            let omt = 1.0 - t;
            let p = p0 * (omt * omt) + p1 * (2.0 * omt * t) + p2 * (t * t);
            if p.distance_squared(self.cursor) > 1e-14 {
                self.current.push(p);
                self.cursor = p;
            }
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.cursor;
        let p1 = self.transform(x1, y1);
        let p2 = self.transform(x2, y2);
        let p3 = self.transform(x, y);
        let segs = self.curve_segments;
        for step in 1..=segs {
            let t = step as f32 / segs as f32;
            let omt = 1.0 - t;
            let p = p0 * (omt * omt * omt)
                + p1 * (3.0 * omt * omt * t)
                + p2 * (3.0 * omt * t * t)
                + p3 * (t * t * t);
            if p.distance_squared(self.cursor) > 1e-14 {
                self.current.push(p);
                self.cursor = p;
            }
        }
    }

    fn close(&mut self) {
        self.finish_current();
    }
}

/// Computes Three.js r91 / Zoidium font line height:
/// `(boundingBox.yMax - boundingBox.yMin + underlineThickness) * scale`.
fn compute_font_line_step(
    face: &Face<'_>,
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> f32 {
    let h = params.height.max(1e-3);
    let fallback = h * params.line_height.max(0.1);
    if !options.use_font_line_height {
        return fallback;
    }
    let upem = f32::from(face.units_per_em().max(1));
    let scale = h / upem;
    let bbox = face.global_bounding_box();
    let underline = face.underline_metrics().map_or(0, |m| m.thickness);
    let raw_line = (f32::from(bbox.y_max) - f32::from(bbox.y_min) + f32::from(underline)) * scale;
    if raw_line > 1e-4 {
        // Default `params.line_height` is 1.2 -> multiplier 1.0 gives exact Three.js r91 lineHeight.
        raw_line * (params.line_height.max(0.1) / 1.2)
    } else {
        fallback
    }
}

/// Returns `true` if `font_bytes` cannot be parsed or lacks a glyph for any non-whitespace
/// character in `text` (useful to lazily load an OS CJK/Unicode fallback font only when needed).
#[must_use]
pub fn font_has_missing_glyphs(font_bytes: &[u8], text: &str) -> bool {
    let Ok(face) = Face::parse(font_bytes, 0) else {
        return true;
    };
    text.chars()
        .filter(|&ch| !matches!(ch, '\n' | '\r' | ' ' | '\t'))
        .any(|ch| face.glyph_index(ch).is_none())
}

#[inline]
fn line_horizontal_offset(align: TextAlignMode, line_width: f32, max_line_width: f32) -> f32 {
    let extra = (max_line_width - line_width).max(0.0);
    match align {
        TextAlignMode::Left => 0.0,
        TextAlignMode::Right => extra,
        TextAlignMode::Center
        | TextAlignMode::Top
        | TextAlignMode::Bottom
        | TextAlignMode::Front
        | TextAlignMode::Back => extra * 0.5,
    }
}

/// Builds a 3D extruded & beveled text mesh from TTF/OTF font bytes using CM3-compatible defaults
/// (no TTF kerning, font bbox + underline line height, exact CM3 `positionMode` alignment).
pub fn build_text3d_mesh(
    font_bytes: &[u8],
    params: &Text3DParams,
) -> Result<MeshData, Text3DError> {
    build_text3d_mesh_with_options(font_bytes, params, &Text3DExtendedOptions::default())
}

/// Builds a 3D extruded & beveled text mesh from TTF/OTF font bytes with full Zoidium Text+ options
/// (`bevelSide`, `bevelProfile`, `bevelTension`, `kerning`, `use_font_line_height`).
pub fn build_text3d_mesh_with_options(
    font_bytes: &[u8],
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> Result<MeshData, Text3DError> {
    build_text3d_mesh_with_fallback(font_bytes, None, params, options)
}

/// Builds a 3D extruded & beveled text mesh with per-glyph fallback to `fallback_font_bytes`
/// (for CJK/Unicode characters missing from the primary font) and per-line multiline alignment.
pub fn build_text3d_mesh_with_fallback(
    font_bytes: &[u8],
    fallback_font_bytes: Option<&[u8]>,
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> Result<MeshData, Text3DError> {
    let face = Face::parse(font_bytes, 0)?;
    if params.text.is_empty() {
        return Ok(MeshData::empty());
    }
    let fb_face = fallback_font_bytes.and_then(|b| Face::parse(b, 0).ok());

    let height = params.height.max(1e-3);
    let upem = f32::from(face.units_per_em().max(1));
    let scale = height / upem;
    let fb_scale = fb_face
        .as_ref()
        .map_or(scale, |fb| height / f32::from(fb.units_per_em().max(1)));
    let primary_fp = font_fingerprint(font_bytes);
    let fb_fp = fallback_font_bytes.map(font_fingerprint);
    let line_step = compute_font_line_step(&face, params, options);
    let space_advance = face
        .glyph_index(' ')
        .and_then(|gid| face.glyph_hor_advance(gid))
        .map_or(params.height * 0.35, |a| f32::from(a) * scale);

    struct PlacedGlyph {
        glyph: Arc<CachedGlyph3D>,
        offset: Vec2,
    }
    struct LinePlacement {
        glyphs: Vec<PlacedGlyph>,
        width: f32,
        min_y: f32,
        max_y: f32,
        has_x_overlap: bool,
    }

    let mut tessellator = FillTessellator::new();
    let mut lines: Vec<LinePlacement> = Vec::new();
    let mut cur_glyphs: Vec<PlacedGlyph> = Vec::new();
    let mut cur_line_max_x = f32::NEG_INFINITY;
    let mut cur_line_min_y = f32::INFINITY;
    let mut cur_line_max_y = f32::NEG_INFINITY;
    let mut cur_has_x_overlap = false;
    let mut pen_x = 0.0_f32;
    let mut pen_y = 0.0_f32;
    let mut line_has_chars = false;
    let mut prev_primary_glyph = None;

    for ch in params.text.chars() {
        if ch == '\n' {
            let line_w = if line_has_chars {
                (pen_x - params.letter_spacing).max(0.0)
            } else {
                0.0
            };
            lines.push(LinePlacement {
                glyphs: std::mem::take(&mut cur_glyphs),
                width: line_w,
                min_y: cur_line_min_y,
                max_y: cur_line_max_y,
                has_x_overlap: cur_has_x_overlap,
            });
            cur_line_max_x = f32::NEG_INFINITY;
            cur_line_min_y = f32::INFINITY;
            cur_line_max_y = f32::NEG_INFINITY;
            cur_has_x_overlap = false;
            pen_x = 0.0;
            pen_y -= line_step;
            line_has_chars = false;
            prev_primary_glyph = None;
            continue;
        }
        if ch == '\r' {
            continue;
        }
        if ch == ' ' {
            pen_x += space_advance + params.letter_spacing;
            line_has_chars = true;
            prev_primary_glyph = face.glyph_index(' ');
            continue;
        }

        let resolved = if let Some(gid) = face.glyph_index(ch) {
            Some((&face, primary_fp, gid, scale, true))
        } else if let Some(fb) = fb_face.as_ref()
            && let Some(gid) = fb.glyph_index(ch)
        {
            Some((fb, fb_fp.unwrap_or(primary_fp), gid, fb_scale, false))
        } else if let Some(gid) = face.glyph_index('?') {
            Some((&face, primary_fp, gid, scale, true))
        } else if let Some(fb) = fb_face.as_ref()
            && let Some(gid) = fb.glyph_index('?')
        {
            Some((fb, fb_fp.unwrap_or(primary_fp), gid, fb_scale, false))
        } else {
            None
        };

        let Some((glyph_face, glyph_fp, gid, glyph_scale, is_primary)) = resolved else {
            pen_x += space_advance + params.letter_spacing;
            line_has_chars = true;
            prev_primary_glyph = None;
            continue;
        };

        if options.kerning
            && is_primary
            && let Some(prev) = prev_primary_glyph
            && let Some(kern) = face.tables().kern
        {
            for subtable in kern.subtables {
                if subtable.horizontal
                    && !subtable.variable
                    && let Some(k) = subtable.glyphs_kerning(prev, gid)
                {
                    pen_x += f32::from(k) * scale;
                    break;
                }
            }
        }

        let cached = get_or_build_glyph_3d(
            glyph_fp,
            glyph_face,
            gid,
            params.curve_segments,
            &mut tessellator,
        )?;
        if !cached.contours.is_empty() {
            let gx_min = cached.min_x * height + pen_x;
            let gx_max = cached.max_x * height + pen_x;
            let gy_min = cached.min_y * height + pen_y;
            let gy_max = cached.max_y * height + pen_y;
            if gx_min <= cur_line_max_x + 1e-4 {
                cur_has_x_overlap = true;
            }
            cur_line_max_x = cur_line_max_x.max(gx_max);
            cur_line_min_y = cur_line_min_y.min(gy_min);
            cur_line_max_y = cur_line_max_y.max(gy_max);
            cur_glyphs.push(PlacedGlyph {
                glyph: cached,
                offset: Vec2::new(pen_x, pen_y),
            });
        }

        let advance = glyph_face
            .glyph_hor_advance(gid)
            .map_or(params.height * 0.55, |a| f32::from(a) * glyph_scale);
        pen_x += advance + params.letter_spacing;
        line_has_chars = true;
        prev_primary_glyph = if is_primary { Some(gid) } else { None };
    }

    let final_line_w = if line_has_chars {
        (pen_x - params.letter_spacing).max(0.0)
    } else {
        0.0
    };
    lines.push(LinePlacement {
        glyphs: cur_glyphs,
        width: final_line_w,
        min_y: cur_line_min_y,
        max_y: cur_line_max_y,
        has_x_overlap: cur_has_x_overlap,
    });

    let max_line_w = lines.iter().map(|l| l.width).fold(0.0_f32, f32::max);
    let mut any_overlap = false;
    let mut prev_min_y = f32::INFINITY;
    let mut runs: Vec<(Arc<CachedGlyph3D>, Vec2)> = Vec::new();
    for line in lines {
        if line.glyphs.is_empty() {
            continue;
        }
        if line.has_x_overlap || line.max_y >= prev_min_y - 1e-4 {
            any_overlap = true;
        }
        prev_min_y = prev_min_y.min(line.min_y);
        let dx = line_horizontal_offset(params.align, line.width, max_line_w);
        for g in line.glyphs {
            runs.push((g.glyph, Vec2::new(g.offset.x + dx, g.offset.y)));
        }
    }

    if !any_overlap {
        return Ok(extrude_cached_glyph_runs(
            &runs, height, params, options, true,
        ));
    }

    let mut all_contours: Vec<Vec<Vec2>> = Vec::new();
    for (glyph, off) in &runs {
        for c in &glyph.contours {
            all_contours.push(c.iter().map(|&p| p * height + *off).collect());
        }
    }
    extrude_oriented_contours_with_options(&all_contours, params, options, true, &mut tessellator)
}

/// Applies the Text+ whole-word layout offset to legacy WorldUVGenerator-style UVs.
///
/// Glyphs are extruded at the local origin, while CM3 extrudes the whole word in layout space.
/// Top/bottom caps shift in X/Y. A side wall shifts only along the horizontal contour axis
/// selected by the wall's first edge, matching Three.js `WorldUVGenerator`.
fn apply_legacy_text_uv_offset(mesh: &mut MeshData, offset: Vec2) {
    if offset.length_squared() <= 1e-12 {
        return;
    }
    let wall_start = mesh
        .vertices
        .iter()
        .position(|v| v.material_slot == 1)
        .unwrap_or(mesh.vertices.len());
    for v in &mut mesh.vertices[..wall_start] {
        v.uv[0] += offset.x;
        v.uv[1] += offset.y;
    }
    for quad in mesh.vertices[wall_start..].chunks_mut(4) {
        if quad.len() < 4 {
            continue;
        }
        let a = quad[0].position;
        let b = quad[1].position;
        let vertical = (a[0] - b[0]).abs() < (a[1] - b[1]).abs();
        let shift = if vertical { offset.y } else { offset.x };
        for v in quad {
            v.uv[0] += shift;
        }
    }
}

/// Builds per-character 3D meshes and layout transforms matching Zoidium Text+
/// (`plugins/text-plus/text-plus-geometry.js:336-535` & `legacy-text-scale.js`).
///
/// Honors `options.text_scale_mode`:
/// - [`TextScaleMode::Current`]: neutralizes parent `text_scale` and applies it to `anchor_pos`,
///   `mesh_offset`, and `mesh_scale` so per-character rotations happen in unscaled space.
/// - [`TextScaleMode::Legacy`]: keeps `mesh_scale = Vec3::ONE` and leaves `text_scale` on the parent.
pub fn build_text3d_character_meshes(
    font_bytes: &[u8],
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    text_scale: Vec3,
) -> Result<Vec<Text3DCharacterMesh>, Text3DError> {
    build_text3d_character_meshes_with_fallback(font_bytes, None, params, options, text_scale)
}

/// Builds per-character 3D meshes with optional per-glyph CJK/Unicode fallback font
/// and per-line multiline alignment.
pub fn build_text3d_character_meshes_with_fallback(
    font_bytes: &[u8],
    fallback_font_bytes: Option<&[u8]>,
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    text_scale: Vec3,
) -> Result<Vec<Text3DCharacterMesh>, Text3DError> {
    let face = Face::parse(font_bytes, 0)?;
    if params.text.is_empty() {
        return Ok(Vec::new());
    }
    let fb_face = fallback_font_bytes.and_then(|b| Face::parse(b, 0).ok());

    let height = params.height.max(1e-3);
    let upem = f32::from(face.units_per_em().max(1));
    let scale = height / upem;
    let fb_scale = fb_face
        .as_ref()
        .map_or(scale, |fb| height / f32::from(fb.units_per_em().max(1)));
    let line_step = compute_font_line_step(&face, params, options);
    let space_advance = face
        .glyph_index(' ')
        .and_then(|gid| face.glyph_hor_advance(gid))
        .map_or(params.height * 0.35, |a| f32::from(a) * scale);

    struct PendingChar {
        ch: char,
        index: usize,
        source_index: usize,
        line_idx: usize,
        layout_pos: Vec2,
        advance: f32,
        mesh: MeshData,
    }

    let mut pending: Vec<PendingChar> = Vec::with_capacity(params.text.len());
    let mut line_widths: Vec<f32> = Vec::new();
    let mut tessellator = FillTessellator::new();
    let primary_fp = font_fingerprint(font_bytes);
    let fb_fp = fallback_font_bytes.map(font_fingerprint);
    let mut char_mesh_cache: HashMap<(bool, u16), MeshData> = HashMap::new();

    let mut pen_x = 0.0_f32;
    let mut pen_y = 0.0_f32;
    let mut line_idx = 0usize;
    let mut line_has_chars = false;
    let mut prev_primary_glyph = None;

    for (source_index, ch) in params.text.chars().enumerate() {
        if ch == '\n' {
            let line_w = if line_has_chars {
                (pen_x - params.letter_spacing).max(0.0)
            } else {
                0.0
            };
            line_widths.push(line_w);
            line_idx += 1;
            pen_x = 0.0;
            pen_y -= line_step;
            line_has_chars = false;
            prev_primary_glyph = None;
            continue;
        }
        if ch == '\r' {
            continue;
        }

        let (resolved, advance) = if ch == ' ' {
            (
                face.glyph_index(' ').map(|gid| (&face, gid, scale, true)),
                space_advance,
            )
        } else {
            let res = if let Some(gid) = face.glyph_index(ch) {
                Some((&face, gid, scale, true))
            } else if let Some(fb) = fb_face.as_ref()
                && let Some(gid) = fb.glyph_index(ch)
            {
                Some((fb, gid, fb_scale, false))
            } else if let Some(gid) = face.glyph_index('?') {
                Some((&face, gid, scale, true))
            } else if let Some(fb) = fb_face.as_ref()
                && let Some(gid) = fb.glyph_index('?')
            {
                Some((fb, gid, fb_scale, false))
            } else {
                None
            };
            let adv = res
                .and_then(|(f, gid, sc, _)| f.glyph_hor_advance(gid).map(|a| f32::from(a) * sc))
                .unwrap_or(0.0);
            (res, adv)
        };

        if options.kerning
            && let Some((_, gid, _, true)) = resolved
            && let Some(prev) = prev_primary_glyph
            && let Some(kern) = face.tables().kern
        {
            for subtable in kern.subtables {
                if subtable.horizontal
                    && !subtable.variable
                    && let Some(k) = subtable.glyphs_kerning(prev, gid)
                {
                    pen_x += f32::from(k) * scale;
                    break;
                }
            }
        }

        let mesh = if ch != ' '
            && let Some((glyph_face, gid, _glyph_scale, is_primary)) = resolved
        {
            let local_key = (is_primary, gid.0);
            if let Some(cached_mesh) = char_mesh_cache.get(&local_key) {
                cached_mesh.clone()
            } else {
                let glyph_fp = if is_primary {
                    primary_fp
                } else {
                    fb_fp.unwrap_or(primary_fp)
                };
                let cached = get_or_build_glyph_3d(
                    glyph_fp,
                    glyph_face,
                    gid,
                    params.curve_segments,
                    &mut tessellator,
                )?;
                let built = if cached.contours.is_empty() {
                    MeshData::empty()
                } else {
                    extrude_cached_glyph_runs(
                        &[(cached, Vec2::ZERO)],
                        height,
                        params,
                        options,
                        false,
                    )
                };
                char_mesh_cache.insert(local_key, built.clone());
                built
            }
        } else {
            MeshData::empty()
        };

        let idx = pending.len();
        pending.push(PendingChar {
            ch,
            index: idx,
            source_index,
            line_idx,
            layout_pos: Vec2::new(pen_x, pen_y),
            advance,
            mesh,
        });

        pen_x += advance + params.letter_spacing;
        line_has_chars = true;
        prev_primary_glyph = match resolved {
            Some((_, gid, _, true)) => Some(gid),
            _ => None,
        };
    }

    let final_line_w = if line_has_chars {
        (pen_x - params.letter_spacing).max(0.0)
    } else {
        0.0
    };
    line_widths.push(final_line_w);

    let max_line_w = line_widths.iter().copied().fold(0.0_f32, f32::max);
    let mut total_min = Vec3::splat(f32::INFINITY);
    let mut total_max = Vec3::splat(f32::NEG_INFINITY);
    let mut has_bounds = false;
    for item in &mut pending {
        let lw = line_widths.get(item.line_idx).copied().unwrap_or(0.0);
        item.layout_pos.x += line_horizontal_offset(params.align, lw, max_line_w);
        if !item.mesh.vertices.is_empty() {
            let shift = Vec3::new(item.layout_pos.x, item.layout_pos.y, 0.0);
            total_min = total_min.min(item.mesh.bounds.min + shift);
            total_max = total_max.max(item.mesh.bounds.max + shift);
            has_bounds = true;
        }
    }

    let center_offset = if has_bounds {
        params.align.alignment_offset(total_min, total_max)
    } else {
        Vec3::ZERO
    };
    let uv_bounds = if has_bounds {
        Aabb3::new(total_min, total_max)
    } else {
        Aabb3::EMPTY
    };

    let eff_scale = match options.text_scale_mode {
        TextScaleMode::Current => text_scale,
        TextScaleMode::Legacy => Vec3::ONE,
    };

    let mut out = Vec::with_capacity(pending.len());
    for item in pending {
        let glyph_center = if !item.mesh.vertices.is_empty() {
            0.5 * (item.mesh.bounds.min + item.mesh.bounds.max)
        } else {
            Vec3::new(item.advance * 0.5, 0.0, 0.0)
        };
        let mut mesh = item.mesh;
        if params.uv_mode == UvMode::Legacy {
            apply_legacy_text_uv_offset(&mut mesh, item.layout_pos);
        }
        let uv_reference = UvReferenceFrame {
            offset: item.layout_pos,
            bounds: uv_bounds,
        };
        let anchor_unscaled = Vec3::new(
            item.layout_pos.x + glyph_center.x + center_offset.x,
            item.layout_pos.y + glyph_center.y + center_offset.y,
            glyph_center.z + center_offset.z,
        );
        out.push(Text3DCharacterMesh {
            character: item.ch,
            index: item.index,
            source_index: item.source_index,
            layout_pos: item.layout_pos,
            advance: item.advance,
            glyph_center,
            anchor_pos: anchor_unscaled * eff_scale,
            mesh_offset: -glyph_center * eff_scale,
            mesh_scale: eff_scale,
            uv_reference,
            mesh,
        });
    }

    Ok(out)
}

/// Builds a 3D extruded & beveled text mesh using the built-in geometric vector fallback font.
///
/// Covers all printable ASCII (`0x20..=0x7E`) so 3D Text always renders crisp extruded geometry
/// even when no external TTF/OTF font asset is loaded.
#[must_use]
pub fn build_fallback_text_mesh(params: &Text3DParams) -> MeshData {
    build_fallback_text_mesh_with_options(params, &Text3DExtendedOptions::default())
}

/// Builds a 3D extruded & beveled text mesh using the built-in fallback font and extended bevel options.
#[must_use]
pub fn build_fallback_text_mesh_with_options(
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> MeshData {
    if params.text.is_empty() {
        return MeshData::empty();
    }

    let h = params.height.max(1e-3);
    let line_step = h * params.line_height.max(0.1);
    let mut tessellator = FillTessellator::new();
    struct FallbackLine {
        glyphs: Vec<(Arc<CachedGlyph3D>, Vec2)>,
        width: f32,
        min_y: f32,
        max_y: f32,
        has_x_overlap: bool,
    }
    let mut lines: Vec<FallbackLine> = Vec::new();
    let mut cur_glyphs: Vec<(Arc<CachedGlyph3D>, Vec2)> = Vec::new();
    let mut cur_line_max_x = f32::NEG_INFINITY;
    let mut cur_line_min_y = f32::INFINITY;
    let mut cur_line_max_y = f32::NEG_INFINITY;
    let mut cur_has_x_overlap = false;
    let mut pen_x = 0.0_f32;
    let mut pen_y = 0.0_f32;
    let mut line_has_chars = false;

    for ch in params.text.chars() {
        if ch == '\n' {
            let lw = if line_has_chars {
                (pen_x - params.letter_spacing).max(0.0)
            } else {
                0.0
            };
            lines.push(FallbackLine {
                glyphs: std::mem::take(&mut cur_glyphs),
                width: lw,
                min_y: cur_line_min_y,
                max_y: cur_line_max_y,
                has_x_overlap: cur_has_x_overlap,
            });
            cur_line_max_x = f32::NEG_INFINITY;
            cur_line_min_y = f32::INFINITY;
            cur_line_max_y = f32::NEG_INFINITY;
            cur_has_x_overlap = false;
            pen_x = 0.0;
            pen_y -= line_step;
            line_has_chars = false;
            continue;
        }
        if ch == '\r' {
            continue;
        }
        let cached = get_or_build_fallback_glyph_3d(ch, params.curve_segments, &mut tessellator);
        if !cached.glyph.contours.is_empty() {
            let gx_min = cached.glyph.min_x * h + pen_x;
            let gx_max = cached.glyph.max_x * h + pen_x;
            let gy_min = cached.glyph.min_y * h + pen_y;
            let gy_max = cached.glyph.max_y * h + pen_y;
            if gx_min <= cur_line_max_x + 1e-4 {
                cur_has_x_overlap = true;
            }
            cur_line_max_x = cur_line_max_x.max(gx_max);
            cur_line_min_y = cur_line_min_y.min(gy_min);
            cur_line_max_y = cur_line_max_y.max(gy_max);
            cur_glyphs.push((Arc::clone(&cached.glyph), Vec2::new(pen_x, pen_y)));
        }
        pen_x += cached.advance_norm * h + params.letter_spacing;
        line_has_chars = true;
    }

    let final_lw = if line_has_chars {
        (pen_x - params.letter_spacing).max(0.0)
    } else {
        0.0
    };
    lines.push(FallbackLine {
        glyphs: cur_glyphs,
        width: final_lw,
        min_y: cur_line_min_y,
        max_y: cur_line_max_y,
        has_x_overlap: cur_has_x_overlap,
    });

    let max_lw = lines.iter().map(|l| l.width).fold(0.0_f32, f32::max);
    let mut any_overlap = false;
    let mut prev_min_y = f32::INFINITY;
    let mut runs: Vec<(Arc<CachedGlyph3D>, Vec2)> = Vec::new();
    for line in lines {
        if line.glyphs.is_empty() {
            continue;
        }
        if line.has_x_overlap || line.max_y >= prev_min_y - 1e-4 {
            any_overlap = true;
        }
        prev_min_y = prev_min_y.min(line.min_y);
        let dx = line_horizontal_offset(params.align, line.width, max_lw);
        for (glyph, off) in line.glyphs {
            runs.push((glyph, Vec2::new(off.x + dx, off.y)));
        }
    }

    if !any_overlap {
        return extrude_cached_glyph_runs(&runs, h, params, options, true);
    }

    let mut contours: Vec<Vec<Vec2>> = Vec::new();
    for (glyph, off) in &runs {
        for c in &glyph.contours {
            contours.push(c.iter().map(|&p| p * h + *off).collect());
        }
    }
    extrude_oriented_contours_with_options(&contours, params, options, true, &mut tessellator)
        .unwrap_or_else(|_| MeshData::empty())
}

/// Extrudes and optionally bevels a set of closed 2D contours into a `MeshData`.
///
/// Front and back caps are tagged with `material_slot = 0`; extruded side walls and bevels
/// are tagged with `material_slot = 1`.
pub fn extrude_contours(
    raw_contours: &[Vec<Vec2>],
    params: &Text3DParams,
) -> Result<MeshData, Text3DError> {
    extrude_contours_with_options(raw_contours, params, &Text3DExtendedOptions::default())
}

/// Extrudes and optionally bevels closed 2D contours with extended Zoidium Text+ bevel options.
pub fn extrude_contours_with_options(
    raw_contours: &[Vec<Vec2>],
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> Result<MeshData, Text3DError> {
    let cleaned = clean_and_orient_contours(raw_contours);
    let mut tessellator = FillTessellator::new();
    extrude_oriented_contours_with_options(&cleaned, params, options, true, &mut tessellator)
}

fn build_loft_rings(
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> (f32, f32, Vec<(f32, f32)>) {
    let thickness = params.thickness.max(0.0);
    let use_bevel =
        params.bevel_enabled && params.bevel_thickness > 1e-5 && params.bevel_size > 1e-5;
    let bevel_t = if use_bevel {
        params.bevel_thickness
    } else {
        0.0
    };
    let bevel_s = if use_bevel { params.bevel_size } else { 0.0 };
    let bevel_front = use_bevel && matches!(options.bevel_side, BevelSide::Both | BevelSide::Front);
    let bevel_back = use_bevel && matches!(options.bevel_side, BevelSide::Both | BevelSide::Back);
    let bevel_round = options.bevel_profile == BevelProfile::Round;
    let bevel_tension = options.bevel_tension.clamp(0.0, 1.0);
    // Smooth curve exponent in [0.5, 2.0] so bevel_tension = 1.0 stays smooth instead of
    // collapsing into a 90° staircase.
    let bevel_profile_pow = 2.0_f32.powf((bevel_tension - 0.5) * 2.0);

    let z_back = if bevel_back { -bevel_t } else { 0.0 };
    let z_front = if bevel_front {
        thickness + bevel_t
    } else {
        thickness
    };

    let mut rings: Vec<(f32, f32)> = Vec::with_capacity(if use_bevel {
        params.bevel_segments.max(1) as usize * 2 + 4
    } else {
        2
    });
    let push_ring = |rings: &mut Vec<(f32, f32)>, ring: (f32, f32)| {
        if let Some(&last) = rings.last()
            && (last.0 - ring.0).abs() < 1e-6
            && (last.1 - ring.1).abs() < 1e-6
        {
            return;
        }
        rings.push(ring);
    };

    if use_bevel {
        let steps = params.bevel_segments.max(1);
        let eval_bevel_step = |r: u32| -> (f32, f32) {
            let w_raw = r as f32 / steps as f32;
            let w = if bevel_round {
                w_raw.powf(bevel_profile_pow)
            } else {
                w_raw
            };
            let fa = if bevel_round {
                bevel_t * (w * FRAC_PI_2).cos()
            } else {
                bevel_t * (1.0 - w)
            };
            let u_out = if bevel_round {
                bevel_s * (w * FRAC_PI_2).sin()
            } else {
                bevel_s * w
            };
            (u_out, fa)
        };

        if bevel_back {
            for r in 0..steps {
                let (u_out, fa) = eval_bevel_step(r);
                push_ring(&mut rings, (u_out, -fa));
            }
        } else {
            push_ring(&mut rings, (0.0, 0.0));
        }

        push_ring(&mut rings, (bevel_s, 0.0));
        if thickness > 1e-6 {
            push_ring(&mut rings, (bevel_s, thickness));
        }

        if bevel_front {
            for r in (0..steps).rev() {
                let (u_out, fa) = eval_bevel_step(r);
                push_ring(&mut rings, (u_out, thickness + fa));
            }
        } else {
            push_ring(&mut rings, (0.0, thickness));
        }
    } else if thickness > 1e-6 {
        rings.push((0.0, 0.0));
        rings.push((0.0, thickness));
    }

    (z_back, z_front, rings)
}

fn extrude_cached_glyph_runs(
    runs: &[(Arc<CachedGlyph3D>, Vec2)],
    scale: f32,
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    apply_alignment: bool,
) -> MeshData {
    if runs.is_empty() {
        return MeshData::empty();
    }

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut total_cap_verts = 0_usize;
    let mut total_cap_indices = 0_usize;
    let mut total_contour_pts = 0_usize;
    for (glyph, off) in runs {
        if glyph.contours.is_empty() {
            continue;
        }
        min_x = min_x.min(glyph.min_x * scale + off.x);
        max_x = max_x.max(glyph.max_x * scale + off.x);
        min_y = min_y.min(glyph.min_y * scale + off.y);
        max_y = max_y.max(glyph.max_y * scale + off.y);
        total_cap_verts += glyph.cap_vertices.len();
        total_cap_indices += glyph.cap_indices.len();
        total_contour_pts += glyph.contours.iter().map(Vec::len).sum::<usize>();
    }
    if !min_x.is_finite() {
        return MeshData::empty();
    }

    let (z_back, z_front, rings) = build_loft_rings(params, options);
    let height_scale = {
        let span_y = max_y - min_y;
        if span_y > 1e-6 { span_y } else { 1.0 }
    };
    let inv_height_scale = 1.0 / height_scale;
    let wall_ring_pairs = rings.len().saturating_sub(1);
    let mut vertices =
        Vec::with_capacity(total_cap_verts * 2 + total_contour_pts * wall_ring_pairs * 4);
    let mut indices =
        Vec::with_capacity(total_cap_indices * 2 + total_contour_pts * wall_ring_pairs * 6);

    let cap_uv = |x: f32, y: f32| -> [f32; 2] {
        match params.uv_mode {
            UvMode::Current => [
                (x - min_x) * inv_height_scale,
                (y - min_y) * inv_height_scale,
            ],
            UvMode::Legacy => [x, y],
        }
    };

    for (glyph, off) in runs {
        if glyph.cap_vertices.is_empty() || glyph.cap_indices.is_empty() {
            continue;
        }
        let front_base = vertices.len() as u32;
        for &[ux, uy] in &glyph.cap_vertices {
            let x = ux * scale + off.x;
            let y = uy * scale + off.y;
            vertices.push(Vertex3D::new(
                [x, y, z_front],
                [0.0, 0.0, 1.0],
                cap_uv(x, y),
                0,
            ));
        }
        let back_base = vertices.len() as u32;
        for &[ux, uy] in &glyph.cap_vertices {
            let x = ux * scale + off.x;
            let y = uy * scale + off.y;
            vertices.push(Vertex3D::new(
                [x, y, z_back],
                [0.0, 0.0, -1.0],
                cap_uv(x, y),
                0,
            ));
        }
        for tri in glyph.cap_indices.as_chunks::<3>().0 {
            indices.extend_from_slice(&[
                front_base + tri[0],
                front_base + tri[1],
                front_base + tri[2],
                back_base + tri[0],
                back_base + tri[2],
                back_base + tri[1],
            ]);
        }
    }

    if rings.len() >= 2 {
        let mut scratch_contour: Vec<Vec2> = Vec::with_capacity(64);
        for (glyph, off) in runs {
            for contour in &glyph.contours {
                scratch_contour.clear();
                scratch_contour.extend(contour.iter().map(|&p| p * scale + *off));
                emit_contour_walls(
                    &scratch_contour,
                    &rings,
                    z_back,
                    height_scale,
                    params.uv_mode,
                    &mut vertices,
                    &mut indices,
                );
            }
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    if apply_alignment {
        let offset = params
            .align
            .alignment_offset(mesh.bounds.min, mesh.bounds.max);
        mesh.translate(offset);
    }
    mesh
}

fn extrude_oriented_contours_with_options(
    cleaned: &[Vec<Vec2>],
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    apply_alignment: bool,
    tessellator: &mut FillTessellator,
) -> Result<MeshData, Text3DError> {
    if cleaned.is_empty() {
        return Ok(MeshData::empty());
    }

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for contour in cleaned {
        for &p in contour {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }

    let (z_back, z_front, rings) = build_loft_rings(params, options);
    let height_scale = {
        let span_y = max_y - min_y;
        if span_y > 1e-6 { span_y } else { 1.0 }
    };
    let inv_height_scale = 1.0 / height_scale;

    // Always tessellate caps from the clean, un-shifted glyph contours so narrow strokes
    // and inner holes (`A`, `B`, `G`, `&`, `8`, `R`, `O`) never self-intersect or drop cap holes.
    let (cap_verts, cap_indices) = tessellate_contours_ccw(cleaned, 0.01, tessellator)?;

    let wall_ring_pairs = rings.len().saturating_sub(1);
    let total_contour_pts: usize = cleaned.iter().map(Vec::len).sum();
    let mut vertices =
        Vec::with_capacity(cap_verts.len() * 2 + total_contour_pts * wall_ring_pairs * 4);
    let mut indices =
        Vec::with_capacity(cap_indices.len() * 2 + total_contour_pts * wall_ring_pairs * 6);

    let cap_uv = |x: f32, y: f32| -> [f32; 2] {
        match params.uv_mode {
            UvMode::Current => [
                (x - min_x) * inv_height_scale,
                (y - min_y) * inv_height_scale,
            ],
            UvMode::Legacy => [x, y],
        }
    };

    let front_base = vertices.len() as u32;
    for &[x, y] in &cap_verts {
        vertices.push(Vertex3D::new(
            [x, y, z_front],
            [0.0, 0.0, 1.0],
            cap_uv(x, y),
            0,
        ));
    }
    let back_base = vertices.len() as u32;
    for &[x, y] in &cap_verts {
        vertices.push(Vertex3D::new(
            [x, y, z_back],
            [0.0, 0.0, -1.0],
            cap_uv(x, y),
            0,
        ));
    }
    for tri in cap_indices.as_chunks::<3>().0 {
        indices.extend_from_slice(&[
            front_base + tri[0],
            front_base + tri[1],
            front_base + tri[2],
            back_base + tri[0],
            back_base + tri[2],
            back_base + tri[1],
        ]);
    }

    // Side walls & bevel strips (material_slot = 1)
    if rings.len() >= 2 {
        for contour in cleaned {
            emit_contour_walls(
                contour,
                &rings,
                z_back,
                height_scale,
                params.uv_mode,
                &mut vertices,
                &mut indices,
            );
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    if apply_alignment {
        let offset = params
            .align
            .alignment_offset(mesh.bounds.min, mesh.bounds.max);
        mesh.translate(offset);
    }
    Ok(mesh)
}

fn emit_contour_walls(
    contour: &[Vec2],
    rings: &[(f32, f32)],
    z_min: f32,
    height_scale: f32,
    uv_mode: UvMode,
    vertices: &mut Vec<Vertex3D>,
    indices: &mut Vec<u32>,
) {
    let n = contour.len();
    if n < 3 {
        return;
    }

    // Outward 2D edge normals, edge lengths, and arc lengths.
    let mut edge_normals = Vec::with_capacity(n);
    let mut edge_lengths = Vec::with_capacity(n);
    let mut arc_lengths = Vec::with_capacity(n + 1);
    arc_lengths.push(0.0_f32);
    let mut acc = 0.0_f32;
    let mut c_min = Vec2::splat(f32::INFINITY);
    let mut c_max = Vec2::splat(f32::NEG_INFINITY);
    for i in 0..n {
        let a = contour[i];
        let b = contour[(i + 1) % n];
        c_min = c_min.min(a);
        c_max = c_max.max(a);
        let d = b - a;
        let len = d.length();
        acc += len;
        arc_lengths.push(acc);
        edge_lengths.push(len);
        let en = if len > 1e-8 {
            Vec2::new(d.y / len, -d.x / len)
        } else {
            Vec2::Y
        };
        edge_normals.push(en);
    }

    // Clamp hole-contour outset safely against narrow glyph counters (`A`, `B`, `O`, `R`, `8`, `&`)
    // so inward-moving hole bevels never invert or cross through the hole center.
    let max_ring_off = rings.iter().map(|r| r.0.abs()).fold(0.0_f32, f32::max);
    let contour_off_scale = if signed_area_2d(contour) < 0.0 && max_ring_off > 1e-6 {
        let c_span = (c_max.x - c_min.x).min(c_max.y - c_min.y).max(0.0);
        let safe_hole_off = c_span * 0.35;
        (safe_hole_off / max_ring_off).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let eff_max_off = max_ring_off * contour_off_scale;

    let mut miters = Vec::with_capacity(n);
    let mut smooth_n2d = Vec::with_capacity(n);
    let mut is_smooth = Vec::with_capacity(n);
    for i in 0..n {
        let prev_idx = (i + n - 1) % n;
        let prev_n = edge_normals[prev_idx];
        let next_n = edge_normals[i];
        let dot = prev_n.dot(next_n).clamp(-1.0, 1.0);
        let cross = prev_n.x * next_n.y - prev_n.y * next_n.x;
        let sum = prev_n + next_n;
        if sum.length_squared() > 1e-6 {
            let avg = sum.normalize();
            let cos_half = avg.dot(next_n).clamp(0.0, 1.0);
            // Clamp miter_limit <= 2.0 and smoothly damp acute tips (< 60°) so `A`/`V`/`W` never spike.
            let mut miter_scale = if cos_half > 0.5 {
                (1.0 / cos_half).min(2.0)
            } else {
                1.0 + (cos_half / 0.5) * 0.5
            };
            // On concave inner corners (`cross < 0`), bound the offset by local radius of curvature
            // so neighboring offset vertices never cross or form dark diagonal cracks.
            if cross < -1e-4 && eff_max_off > 1e-6 {
                let sin_half = (1.0 - cos_half * cos_half).max(0.0).sqrt();
                if sin_half > 1e-4 {
                    let min_edge = edge_lengths[prev_idx].min(edge_lengths[i]);
                    let safe_radius = 0.80 * min_edge / (2.0 * sin_half);
                    let max_scale = safe_radius / eff_max_off;
                    miter_scale = miter_scale.min(max_scale.max(0.0));
                }
            }
            miters.push(avg * miter_scale);
            smooth_n2d.push(avg);
            is_smooth.push(dot > 0.707);
        } else {
            // 180° hairpin vertex: keep bounded unit offset without spiking.
            let perp = Vec2::new(-next_n.y, next_n.x);
            miters.push(if eff_max_off > 1e-6 {
                perp * 0.25
            } else {
                next_n
            });
            smooth_n2d.push(next_n);
            is_smooth.push(false);
        }
    }

    let inv_height_scale = 1.0 / height_scale;
    let ring_pairs = rings.len().saturating_sub(1);
    vertices.reserve(ring_pairs * n * 4);
    indices.reserve(ring_pairs * n * 6);

    for ring_pair in rings.windows(2) {
        let (raw_off0, z0) = ring_pair[0];
        let (raw_off1, z1) = ring_pair[1];
        let off0 = raw_off0 * contour_off_scale;
        let off1 = raw_off1 * contour_off_scale;
        let doff = off1 - off0;
        let dz = z1 - z0;
        let prof_len = (doff * doff + dz * dz).sqrt();
        if prof_len <= 1e-7 {
            continue;
        }
        let prof_out = dz / prof_len;
        let prof_z = -doff / prof_len;
        let cur_v0 = (z0 - z_min) * inv_height_scale;
        let cur_v1 = (z1 - z_min) * inv_height_scale;

        for i in 0..n {
            let i_next = (i + 1) % n;
            let a = contour[i];
            let b = contour[i_next];
            let ma = miters[i];
            let mb = miters[i_next];

            let p00 = Vec3::new(a.x + ma.x * off0, a.y + ma.y * off0, z0);
            let p10 = Vec3::new(b.x + mb.x * off0, b.y + mb.y * off0, z0);
            let p11 = Vec3::new(b.x + mb.x * off1, b.y + mb.y * off1, z1);
            let p01 = Vec3::new(a.x + ma.x * off1, a.y + ma.y * off1, z1);

            let na2 = if is_smooth[i] {
                smooth_n2d[i]
            } else {
                edge_normals[i]
            };
            let nb2 = if is_smooth[i_next] {
                smooth_n2d[i_next]
            } else {
                edge_normals[i]
            };

            let na = Vec3::new(na2.x * prof_out, na2.y * prof_out, prof_z).normalize_or_zero();
            let nb = Vec3::new(nb2.x * prof_out, nb2.y * prof_out, prof_z).normalize_or_zero();
            let na_arr = if na.length_squared() > 1e-12 {
                na.to_array()
            } else {
                [edge_normals[i].x, edge_normals[i].y, 0.0]
            };
            let nb_arr = if nb.length_squared() > 1e-12 {
                nb.to_array()
            } else {
                [edge_normals[i].x, edge_normals[i].y, 0.0]
            };

            let (uv00, uv10, uv11, uv01) = match uv_mode {
                UvMode::Current => {
                    let u0 = arc_lengths[i] * inv_height_scale;
                    let u1 = arc_lengths[i + 1] * inv_height_scale;
                    ([u0, cur_v0], [u1, cur_v0], [u1, cur_v1], [u0, cur_v1])
                }
                UvMode::Legacy => {
                    let vertical = (p00.x - p10.x).abs() < (p00.y - p10.y).abs();
                    let u0 = if vertical { p00.y } else { p00.x };
                    let u1 = if vertical { p10.y } else { p10.x };
                    let v0 = 1.0 - z0;
                    let v1 = 1.0 - z1;
                    ([u0, v0], [u1, v0], [u1, v1], [u0, v1])
                }
            };

            let base = vertices.len() as u32;
            vertices.push(Vertex3D::new(p00.to_array(), na_arr, uv00, 1));
            vertices.push(Vertex3D::new(p10.to_array(), nb_arr, uv10, 1));
            vertices.push(Vertex3D::new(p11.to_array(), nb_arr, uv11, 1));
            vertices.push(Vertex3D::new(p01.to_array(), na_arr, uv01, 1));
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
}

fn clean_contour_points_tol(raw: &[Vec2], dist_sq_eps: f32, area_eps: f32) -> Option<Vec<Vec2>> {
    let mut pts: Vec<Vec2> = Vec::with_capacity(raw.len());
    for &p in raw {
        if let Some(&last) = pts.last()
            && p.distance_squared(last) <= dist_sq_eps
        {
            continue;
        }
        pts.push(p);
    }
    while pts.len() >= 2 && pts[0].distance_squared(*pts.last().unwrap_or(&pts[0])) <= dist_sq_eps {
        pts.pop();
    }
    if pts.len() >= 3 && signed_area_2d(&pts).abs() > area_eps {
        Some(pts)
    } else {
        None
    }
}

/// Removes degenerate vertices/loops and normalizes winding: outer contours CCW, holes CW.
fn clean_and_orient_contours(raw_contours: &[Vec<Vec2>]) -> Vec<Vec<Vec2>> {
    clean_and_orient_contours_tol(raw_contours, 1e-10, 1e-8)
}

fn clean_and_orient_contours_tol(
    raw_contours: &[Vec<Vec2>],
    dist_sq_eps: f32,
    area_eps: f32,
) -> Vec<Vec<Vec2>> {
    let mut cleaned: Vec<Vec<Vec2>> = raw_contours
        .iter()
        .filter_map(|raw| clean_contour_points_tol(raw, dist_sq_eps, area_eps))
        .collect();

    let count = cleaned.len();
    if count == 0 {
        return cleaned;
    }
    if count == 1 {
        if signed_area_2d(&cleaned[0]) < 0.0 {
            cleaned[0].reverse();
        }
        return cleaned;
    }

    let areas: Vec<f32> = cleaned.iter().map(|c| signed_area_2d(c)).collect();
    let abs_areas: Vec<f32> = areas.iter().map(|a| a.abs()).collect();
    let aabbs: Vec<(Vec2, Vec2)> = cleaned
        .iter()
        .map(|c| {
            let mut min = Vec2::splat(f32::INFINITY);
            let mut max = Vec2::splat(f32::NEG_INFINITY);
            for &p in c {
                min = min.min(p);
                max = max.max(p);
            }
            (min, max)
        })
        .collect();
    let interior_pts: Vec<Vec2> = cleaned
        .iter()
        .map(|c| strictly_interior_point_2d(c))
        .collect();
    let mut depths = vec![0_usize; count];
    for i in 0..count {
        let pt = interior_pts[i];
        let (min_i, max_i) = aabbs[i];
        let mut depth = 0_usize;
        for (j, other) in cleaned.iter().enumerate() {
            if i != j && abs_areas[j] > abs_areas[i] {
                let (min_j, max_j) = aabbs[j];
                if pt.x < min_j.x
                    || pt.x > max_j.x
                    || pt.y < min_j.y
                    || pt.y > max_j.y
                    || max_i.x < min_j.x
                    || min_i.x > max_j.x
                    || max_i.y < min_j.y
                    || min_i.y > max_j.y
                {
                    continue;
                }
                if point_in_polygon_2d(pt, other) {
                    depth += 1;
                }
            }
        }
        depths[i] = depth;
    }

    for ((contour, area), depth) in cleaned.iter_mut().zip(areas).zip(depths) {
        let should_be_ccw = depth.is_multiple_of(2);
        if (should_be_ccw && area < 0.0) || (!should_be_ccw && area > 0.0) {
            contour.reverse();
        }
    }

    cleaned
}

fn cross_2d(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn point_in_oriented_tri_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2, sign: f32) -> bool {
    let c1 = cross_2d(a, b, p) * sign;
    let c2 = cross_2d(b, c, p) * sign;
    let c3 = cross_2d(c, a, p) * sign;
    c1 >= -1e-6 && c2 >= -1e-6 && c3 >= -1e-6
}

/// Computes a point guaranteed to lie strictly inside a simple 2D polygon by finding
/// a valid convex ear triangle and returning its centroid (with a best-ear and
/// convex-bisector fallback for thin/degenerate contours).
fn strictly_interior_point_2d(poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    if n < 3 {
        return poly.first().copied().unwrap_or(Vec2::ZERO);
    }

    let area = signed_area_2d(poly);
    let sign = if area >= 0.0 { 1.0_f32 } else { -1.0_f32 };
    let good_ear_area2 = (area.abs() * 1e-3).max(1e-5);

    let mut best_ear: Option<(f32, Vec2)> = None;

    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let a = poly[prev];
        let b = poly[i];
        let c = poly[next];
        let oriented_area2 = cross_2d(a, b, c) * sign;
        if oriented_area2 <= 1e-8 {
            continue;
        }

        let tri_min_x = a.x.min(b.x).min(c.x) - 1e-5;
        let tri_max_x = a.x.max(b.x).max(c.x) + 1e-5;
        let tri_min_y = a.y.min(b.y).min(c.y) - 1e-5;
        let tri_max_y = a.y.max(b.y).max(c.y) + 1e-5;

        let mut has_intruder = false;
        for (k, &p) in poly.iter().enumerate() {
            if k == prev || k == i || k == next {
                continue;
            }
            if p.x < tri_min_x || p.x > tri_max_x || p.y < tri_min_y || p.y > tri_max_y {
                continue;
            }
            if p.distance_squared(a) <= 1e-10
                || p.distance_squared(b) <= 1e-10
                || p.distance_squared(c) <= 1e-10
            {
                continue;
            }
            if point_in_oriented_tri_2d(p, a, b, c, sign) {
                has_intruder = true;
                break;
            }
        }

        if !has_intruder {
            let centroid = (a + b + c) / 3.0;
            if oriented_area2 >= good_ear_area2 {
                return centroid;
            }
            if best_ear.is_none_or(|(best_a, _)| oriented_area2 > best_a) {
                best_ear = Some((oriented_area2, centroid));
            }
        }
    }

    if let Some((_, pt)) = best_ear {
        return pt;
    }

    // Fallback for degenerate/self-intersecting contours with no valid ear:
    // locate the largest convex corner and return the midpoint to its closest intruder.
    let mut best_convex_fallback: Option<(f32, Vec2)> = None;
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let a = poly[prev];
        let b = poly[i];
        let c = poly[next];
        let oriented_area2 = cross_2d(a, b, c) * sign;
        if oriented_area2 <= 1e-8 {
            continue;
        }
        let mut closest_intruder: Option<(f32, Vec2)> = None;
        for (k, &p) in poly.iter().enumerate() {
            if k == prev || k == i || k == next {
                continue;
            }
            if p.distance_squared(a) <= 1e-10
                || p.distance_squared(b) <= 1e-10
                || p.distance_squared(c) <= 1e-10
            {
                continue;
            }
            if point_in_oriented_tri_2d(p, a, b, c, sign) {
                let d2 = b.distance_squared(p);
                if closest_intruder.is_none_or(|(best_d2, _)| d2 < best_d2) {
                    closest_intruder = Some((d2, p));
                }
            }
        }
        if let Some((_, q)) = closest_intruder {
            let mid = (b + q) * 0.5;
            if best_convex_fallback.is_none_or(|(best_a, _)| oriented_area2 > best_a) {
                best_convex_fallback = Some((oriented_area2, mid));
            }
        }
    }
    if let Some((_, pt)) = best_convex_fallback {
        return pt;
    }

    let sum = poly.iter().copied().fold(Vec2::ZERO, |acc, p| acc + p);
    sum / n as f32
}

fn signed_area_2d(pts: &[Vec2]) -> f32 {
    let n = pts.len();
    let mut sum = 0.0_f32;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a.x * b.y - b.x * a.y;
    }
    0.5 * sum
}

fn point_in_polygon_2d(p: Vec2, poly: &[Vec2]) -> bool {
    let n = poly.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        let crosses_y = (pi.y > p.y) != (pj.y > p.y);
        if crosses_y {
            let x_int = (pj.x - pi.x) * (p.y - pi.y) / (pj.y - pi.y) + pi.x;
            if p.x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

// ---------------------------------------------------------------------------
// Built-in Geometric Vector Fallback Font (Printable ASCII 0x20..=0x7E)
// ---------------------------------------------------------------------------

fn stroke_polyline(pts: &[(f32, f32)], half_w: f32) -> Vec<Vec2> {
    let mut vecs: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &(x, y) in pts {
        let p = Vec2::new(x, y);
        if vecs
            .last()
            .is_none_or(|&last| p.distance_squared(last) > 1e-8)
        {
            vecs.push(p);
        }
    }
    let n = vecs.len();
    if n < 2 {
        return Vec::new();
    }

    let mut seg_left = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let d = (vecs[i + 1] - vecs[i]).normalize_or_zero();
        seg_left.push(Vec2::new(-d.y, d.x));
    }

    let mut left_side = Vec::with_capacity(n);
    let mut right_side = Vec::with_capacity(n);

    for i in 0..n {
        let offset = if i == 0 {
            seg_left[0] * half_w
        } else if i == n - 1 {
            seg_left[n - 2] * half_w
        } else {
            let n0 = seg_left[i - 1];
            let n1 = seg_left[i];
            let sum = n0 + n1;
            if sum.length_squared() > 1e-6 {
                let avg = sum.normalize();
                let scale = (1.0 / avg.dot(n1).max(0.45)).min(2.0);
                avg * (half_w * scale)
            } else {
                n1 * half_w
            }
        };
        left_side.push(vecs[i] + offset);
        right_side.push(vecs[i] - offset);
    }

    let mut poly = Vec::with_capacity(n * 2);
    poly.extend(right_side);
    poly.extend(left_side.into_iter().rev());
    if signed_area_2d(&poly) < 0.0 {
        poly.reverse();
    }
    poly
}

fn closed_ring_glyph(pts: &[(f32, f32)], half_w: f32) -> Vec<(Vec<Vec2>, bool)> {
    let mut ring: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &(x, y) in pts {
        let p = Vec2::new(x, y);
        if ring
            .last()
            .is_none_or(|&last| p.distance_squared(last) > 1e-8)
        {
            ring.push(p);
        }
    }
    while ring.len() >= 2 && ring[0].distance_squared(*ring.last().unwrap_or(&ring[0])) <= 1e-8 {
        ring.pop();
    }
    let n = ring.len();
    if n < 3 {
        return Vec::new();
    }
    if signed_area_2d(&ring) < 0.0 {
        ring.reverse();
    }

    let mut edge_out = Vec::with_capacity(n);
    for i in 0..n {
        let d = (ring[(i + 1) % n] - ring[i]).normalize_or_zero();
        edge_out.push(Vec2::new(d.y, -d.x));
    }

    let mut outer = Vec::with_capacity(n);
    let mut inner = Vec::with_capacity(n);
    for i in 0..n {
        let n0 = edge_out[(i + n - 1) % n];
        let n1 = edge_out[i];
        let sum = n0 + n1;
        let miter = if sum.length_squared() > 1e-6 {
            let avg = sum.normalize();
            let scale = (1.0 / avg.dot(n1).max(0.45)).min(2.0);
            avg * (half_w * scale)
        } else {
            n1 * half_w
        };
        outer.push(ring[i] + miter);
        inner.push(ring[i] - miter);
    }
    if signed_area_2d(&outer) < 0.0 {
        outer.reverse();
    }
    inner.reverse();
    if signed_area_2d(&inner) > 0.0 {
        inner.reverse();
    }
    vec![(outer, false), (inner, true)]
}

fn arc_points(
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    start_rad: f32,
    end_rad: f32,
    segs: usize,
) -> Vec<(f32, f32)> {
    let steps = segs.max(2);
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let a = start_rad + (end_rad - start_rad) * t;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

fn ellipse_points(cx: f32, cy: f32, rx: f32, ry: f32, segs: usize) -> Vec<(f32, f32)> {
    (0..segs)
        .map(|i| {
            let a = (i as f32 / segs as f32) * TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

fn dot_contour(cx: f32, cy: f32, r: f32, segs: usize) -> (Vec<Vec2>, bool) {
    let n = segs.max(8);
    let pts = (0..n)
        .map(|i| {
            let a = (i as f32 / n as f32) * TAU;
            Vec2::new(cx + r * a.cos(), cy + r * a.sin())
        })
        .collect();
    (pts, false)
}

fn push_stroke(out: &mut Vec<(Vec<Vec2>, bool)>, pts: &[(f32, f32)], hw: f32) {
    let p = stroke_polyline(pts, hw);
    if p.len() >= 3 {
        out.push((p, false));
    }
}

fn push_strokes(out: &mut Vec<(Vec<Vec2>, bool)>, strokes: &[&[(f32, f32)]], hw: f32) {
    for s in strokes {
        push_stroke(out, s, hw);
    }
}

fn fallback_glyph_contours(ch: char, curve_segments: u32) -> (Vec<(Vec<Vec2>, bool)>, f32) {
    let hw = 0.068_f32;
    let base_segs = (curve_segments as usize).clamp(4, 16);
    let quarter_segs = base_segs.max(8);
    let semi_segs = (base_segs * 2).max(12);
    let open_segs = (base_segs * 4).clamp(20, 48);
    let full_segs = (base_segs * 4).clamp(24, 64);
    let small_segs = (base_segs * 3).clamp(16, 40);
    let dot_segs = (base_segs * 3).clamp(16, 32);

    let mut out: Vec<(Vec<Vec2>, bool)> = Vec::new();
    let mut stroke_polys: Vec<(Vec<Vec2>, bool)> = Vec::new();

    let adv = match ch {
        ' ' => return (out, 0.36),
        'A' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.06, 0.0), (0.31, 0.96), (0.56, 0.0)],
                    &[(0.15, 0.32), (0.47, 0.32)],
                ],
                hw,
            );
            0.66
        }
        'B' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.04), (0.08, 0.96)], hw);
            let mut top_bowl = vec![(0.08, 0.96), (0.28, 0.96)];
            top_bowl.extend(arc_points(
                0.28, 0.73, 0.22, 0.23, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            top_bowl.push((0.08, 0.50));
            push_stroke(&mut stroke_polys, &top_bowl, hw);

            let mut bot_bowl = vec![(0.08, 0.50), (0.30, 0.50)];
            bot_bowl.extend(arc_points(
                0.30, 0.27, 0.24, 0.23, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            bot_bowl.push((0.08, 0.04));
            push_stroke(&mut stroke_polys, &bot_bowl, hw);
            0.66
        }
        'C' => {
            let pts = arc_points(0.33, 0.50, 0.25, 0.44, 0.18 * PI, 1.82 * PI, open_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.66
        }
        'D' => {
            let mut pts = vec![(0.09, 0.07), (0.26, 0.07)];
            pts.extend(arc_points(
                0.26, 0.50, 0.25, 0.43, -FRAC_PI_2, FRAC_PI_2, semi_segs,
            ));
            pts.push((0.09, 0.93));
            out.extend(closed_ring_glyph(&pts, hw));
            0.66
        }
        'E' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.52, 0.94), (0.10, 0.94), (0.10, 0.06), (0.52, 0.06)],
                    &[(0.10, 0.50), (0.44, 0.50)],
                ],
                hw,
            );
            0.62
        }
        'F' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.52, 0.94), (0.10, 0.94), (0.10, 0.0)],
                    &[(0.10, 0.50), (0.44, 0.50)],
                ],
                hw,
            );
            0.60
        }
        'G' => {
            let pts = arc_points(0.33, 0.50, 0.25, 0.44, 0.18 * PI, 1.84 * PI, open_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            push_stroke(
                &mut stroke_polys,
                &[(0.54, 0.18), (0.54, 0.46), (0.32, 0.46)],
                hw,
            );
            0.66
        }
        'H' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.10, 0.0), (0.10, 1.0)],
                    &[(0.52, 0.0), (0.52, 1.0)],
                    &[(0.10, 0.50), (0.52, 0.50)],
                ],
                hw,
            );
            0.66
        }
        'I' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.20, 0.0), (0.20, 1.0)],
                    &[(0.06, 0.94), (0.34, 0.94)],
                    &[(0.06, 0.06), (0.34, 0.06)],
                ],
                hw,
            );
            0.44
        }
        'J' => {
            let mut pts = vec![(0.46, 1.0), (0.46, 0.26)];
            pts.extend(arc_points(0.26, 0.26, 0.20, 0.20, 0.0, -PI, semi_segs));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.58
        }
        'K' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.10, 0.0), (0.10, 1.0)],
                    &[(0.54, 1.0), (0.12, 0.46), (0.56, 0.0)],
                ],
                hw,
            );
            0.66
        }
        'L' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.10, 1.0), (0.10, 0.06), (0.52, 0.06)]],
                hw,
            );
            0.60
        }
        'M' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.08, 0.0),
                    (0.08, 0.96),
                    (0.36, 0.34),
                    (0.64, 0.96),
                    (0.64, 0.0),
                ]],
                hw,
            );
            0.76
        }
        'N' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.10, 0.0), (0.10, 0.96), (0.52, 0.04), (0.52, 1.0)]],
                hw,
            );
            0.66
        }
        'O' => {
            let pts = ellipse_points(0.32, 0.50, 0.24, 0.44, full_segs);
            out.extend(closed_ring_glyph(&pts, hw));
            0.68
        }
        'P' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.94)], hw);
            let mut bowl = vec![(0.10, 0.94), (0.30, 0.94)];
            bowl.extend(arc_points(
                0.30, 0.70, 0.22, 0.24, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            bowl.push((0.10, 0.46));
            push_stroke(&mut stroke_polys, &bowl, hw);
            0.64
        }
        'Q' => {
            let pts = ellipse_points(0.32, 0.50, 0.24, 0.44, full_segs);
            out.extend(closed_ring_glyph(&pts, hw));
            push_stroke(&mut stroke_polys, &[(0.38, 0.24), (0.58, 0.0)], hw);
            0.68
        }
        'R' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.94)], hw);
            let mut bowl = vec![(0.10, 0.94), (0.30, 0.94)];
            bowl.extend(arc_points(
                0.30, 0.71, 0.22, 0.23, FRAC_PI_2, -FRAC_PI_2, semi_segs,
            ));
            bowl.push((0.10, 0.48));
            push_stroke(&mut stroke_polys, &bowl, hw);
            push_stroke(&mut stroke_polys, &[(0.34, 0.48), (0.54, 0.0)], hw);
            0.66
        }
        'S' => {
            let mut pts = arc_points(0.30, 0.72, 0.22, 0.22, 0.15 * PI, 1.5 * PI, semi_segs);
            pts.extend(arc_points(
                0.30,
                0.28,
                0.22,
                0.22,
                0.5 * PI,
                -0.85 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.64
        }
        'T' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.04, 0.94), (0.56, 0.94)], &[(0.30, 0.94), (0.30, 0.0)]],
                hw,
            );
            0.62
        }
        'U' => {
            let mut pts = vec![(0.10, 1.0), (0.10, 0.28)];
            pts.extend(arc_points(0.32, 0.28, 0.22, 0.22, PI, TAU, semi_segs));
            pts.push((0.54, 1.0));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.66
        }
        'V' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 1.0), (0.31, 0.04), (0.56, 1.0)]],
                hw,
            );
            0.66
        }
        'W' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.06, 1.0),
                    (0.18, 0.04),
                    (0.36, 0.62),
                    (0.54, 0.04),
                    (0.66, 1.0),
                ]],
                hw,
            );
            0.76
        }
        'X' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.0), (0.54, 1.0)], &[(0.06, 1.0), (0.54, 0.0)]],
                hw,
            );
            0.64
        }
        'Y' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.06, 1.0), (0.30, 0.50), (0.54, 1.0)],
                    &[(0.30, 0.50), (0.30, 0.0)],
                ],
                hw,
            );
            0.64
        }
        'Z' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.94), (0.54, 0.94), (0.06, 0.06), (0.54, 0.06)]],
                hw,
            );
            0.64
        }
        // Lowercase a-z
        'a' => {
            let mut s1 = arc_points(0.29, 0.49, 0.19, 0.19, 0.85 * PI, 0.0, quarter_segs);
            s1.push((0.48, 0.0));
            push_stroke(&mut stroke_polys, &s1, hw);

            let mut s2 = vec![(0.48, 0.36), (0.24, 0.36)];
            s2.extend(arc_points(
                0.24,
                0.205,
                0.16,
                0.155,
                FRAC_PI_2,
                1.5 * PI,
                quarter_segs,
            ));
            s2.push((0.48, 0.05));
            push_stroke(&mut stroke_polys, &s2, hw);
            0.60
        }
        'b' => {
            let pts = ellipse_points(0.29, 0.34, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 1.0)], hw);
            0.60
        }
        'c' => {
            let pts = arc_points(0.29, 0.355, 0.21, 0.30, 0.20 * PI, 1.80 * PI, open_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.56
        }
        'd' => {
            let pts = ellipse_points(0.28, 0.34, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.47, 0.0), (0.47, 1.0)], hw);
            0.60
        }
        'e' => {
            let bowl = arc_points(0.28, 0.355, 0.20, 0.295, 0.0, 1.78 * PI, open_segs);
            push_stroke(&mut stroke_polys, &bowl, hw);
            push_stroke(
                &mut stroke_polys,
                &[(0.08, 0.355), (0.48 + hw * 0.9, 0.355)],
                hw,
            );
            0.58
        }
        'f' => {
            let mut stem = arc_points(0.34, 0.81, 0.14, 0.14, 0.40 * PI, PI, quarter_segs);
            stem.push((0.20, 0.0));
            push_stroke(&mut stroke_polys, &stem, hw);
            push_stroke(&mut stroke_polys, &[(0.06, 0.64), (0.38, 0.64)], hw);
            0.46
        }
        'g' => {
            let pts = ellipse_points(0.28, 0.36, 0.19, 0.28, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            let mut tail = vec![(0.47, 0.66), (0.47, -0.06)];
            tail.extend(arc_points(
                0.32,
                -0.06,
                0.15,
                0.14,
                0.0,
                -0.85 * PI,
                quarter_segs,
            ));
            push_stroke(&mut stroke_polys, &tail, hw);
            0.60
        }
        'h' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 1.0)], hw);
            let mut arch = arc_points(0.29, 0.46, 0.19, 0.20, PI, 0.0, semi_segs);
            arch.push((0.48, 0.0));
            push_stroke(&mut stroke_polys, &arch, hw);
            0.60
        }
        'i' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.0), (0.16, 0.66)], hw);
            out.push(dot_contour(0.16, 0.88, 0.07, dot_segs));
            0.34
        }
        'j' => {
            let mut stem = vec![(0.24, 0.66), (0.24, -0.06)];
            stem.extend(arc_points(
                0.10,
                -0.06,
                0.14,
                0.14,
                0.0,
                -0.65 * PI,
                quarter_segs,
            ));
            push_stroke(&mut stroke_polys, &stem, hw);
            out.push(dot_contour(0.24, 0.88, 0.07, dot_segs));
            0.38
        }
        'k' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.10, 0.0), (0.10, 1.0)],
                    &[(0.48, 0.66), (0.12, 0.30), (0.50, 0.0)],
                ],
                hw,
            );
            0.58
        }
        'l' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.0), (0.16, 1.0)], hw);
            0.34
        }
        'm' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.0), (0.08, 0.68)], hw);
            let mut arch1 = arc_points(0.23, 0.50, 0.15, 0.16, PI, 0.0, quarter_segs);
            arch1.push((0.38, 0.0));
            push_stroke(&mut stroke_polys, &arch1, hw);
            let mut arch2 = arc_points(0.53, 0.50, 0.15, 0.16, PI, 0.0, quarter_segs);
            arch2.push((0.68, 0.0));
            push_stroke(&mut stroke_polys, &arch2, hw);
            0.78
        }
        'n' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.68)], hw);
            let mut arch = arc_points(0.29, 0.46, 0.19, 0.20, PI, 0.0, semi_segs);
            arch.push((0.48, 0.0));
            push_stroke(&mut stroke_polys, &arch, hw);
            0.60
        }
        'o' => {
            let pts = ellipse_points(0.29, 0.36, 0.21, 0.30, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            0.60
        }
        'p' => {
            let pts = ellipse_points(0.29, 0.36, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.10, -0.22), (0.10, 0.68)], hw);
            0.60
        }
        'q' => {
            let pts = ellipse_points(0.28, 0.36, 0.19, 0.29, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            push_stroke(&mut stroke_polys, &[(0.47, -0.22), (0.47, 0.68)], hw);
            0.60
        }
        'r' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.0), (0.10, 0.68)], hw);
            let arch = arc_points(0.29, 0.47, 0.19, 0.19, PI, 0.35 * PI, quarter_segs);
            push_stroke(&mut stroke_polys, &arch, hw);
            0.46
        }
        's' => {
            let mut pts = arc_points(0.27, 0.505, 0.19, 0.155, 0.15 * PI, 1.5 * PI, semi_segs);
            pts.extend(arc_points(
                0.27,
                0.20,
                0.19,
                0.15,
                0.5 * PI,
                -0.85 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.56
        }
        't' => {
            let mut stem = vec![(0.20, 0.90), (0.20, 0.20)];
            stem.extend(arc_points(
                0.34,
                0.20,
                0.14,
                0.14,
                PI,
                1.5 * PI,
                quarter_segs,
            ));
            stem.push((0.42, 0.06));
            push_stroke(&mut stroke_polys, &stem, hw);
            push_stroke(&mut stroke_polys, &[(0.06, 0.64), (0.38, 0.64)], hw);
            0.46
        }
        'u' => {
            let mut bowl = vec![(0.10, 0.68), (0.10, 0.25)];
            bowl.extend(arc_points(0.29, 0.25, 0.19, 0.19, PI, TAU, semi_segs));
            push_stroke(&mut stroke_polys, &bowl, hw);
            push_stroke(&mut stroke_polys, &[(0.48, 0.68), (0.48, 0.0)], hw);
            0.60
        }
        'v' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.68), (0.28, 0.04), (0.50, 0.68)]],
                hw,
            );
            0.58
        }
        'w' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.06, 0.68),
                    (0.18, 0.04),
                    (0.34, 0.48),
                    (0.50, 0.04),
                    (0.62, 0.68),
                ]],
                hw,
            );
            0.70
        }
        'x' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.0), (0.48, 0.68)], &[(0.06, 0.68), (0.48, 0.0)]],
                hw,
            );
            0.56
        }
        'y' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.06, 0.68), (0.28, 0.10)],
                    &[(0.50, 0.68), (0.18, -0.22)],
                ],
                hw,
            );
            0.58
        }
        'z' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.64), (0.48, 0.64), (0.06, 0.06), (0.48, 0.06)]],
                hw,
            );
            0.56
        }
        // Digits 0-9
        '0' => {
            let pts = ellipse_points(0.30, 0.50, 0.22, 0.44, full_segs);
            out.extend(closed_ring_glyph(&pts, hw));
            push_stroke(&mut stroke_polys, &[(0.16, 0.24), (0.44, 0.76)], hw);
            0.64
        }
        '1' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.12, 0.78), (0.28, 0.94), (0.28, 0.0)],
                    &[(0.10, 0.06), (0.46, 0.06)],
                ],
                hw,
            );
            0.56
        }
        '2' => {
            let mut pts = arc_points(0.30, 0.74, 0.21, 0.20, 0.92 * PI, -0.08 * PI, semi_segs);
            pts.push((0.08, 0.06));
            pts.push((0.54, 0.06));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.64
        }
        '3' => {
            let top = arc_points(0.29, 0.73, 0.21, 0.21, 0.85 * PI, -0.5 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &top, hw);
            let bot = arc_points(0.30, 0.29, 0.23, 0.23, 0.5 * PI, -0.85 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &bot, hw);
            0.64
        }
        '4' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.42, 0.0), (0.42, 0.96), (0.06, 0.34), (0.56, 0.34)]],
                hw,
            );
            0.64
        }
        '5' => {
            let mut pts = vec![(0.50, 0.94), (0.10, 0.94), (0.10, 0.54), (0.28, 0.54)];
            pts.extend(arc_points(
                0.28,
                0.30,
                0.23,
                0.24,
                0.5 * PI,
                -0.82 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &pts, hw);
            0.64
        }
        '6' => {
            let pts = ellipse_points(0.30, 0.28, 0.21, 0.23, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            let mut upper = arc_points(0.34, 0.58, 0.24, 0.36, 0.32 * PI, PI, semi_segs);
            upper.push((0.10, 0.28));
            push_stroke(&mut stroke_polys, &upper, hw);
            0.64
        }
        '7' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.94), (0.54, 0.94), (0.22, 0.0)]],
                hw,
            );
            0.62
        }
        '8' => {
            let top = ellipse_points(0.30, 0.72, 0.19, 0.21, full_segs);
            let bot = ellipse_points(0.30, 0.28, 0.21, 0.23, full_segs);
            out.extend(closed_ring_glyph(&top, hw * 0.88));
            out.extend(closed_ring_glyph(&bot, hw * 0.88));
            0.64
        }
        '9' => {
            let pts = ellipse_points(0.30, 0.70, 0.21, 0.23, full_segs);
            out.extend(closed_ring_glyph(&pts, hw * 0.92));
            let mut lower = vec![(0.51, 0.70)];
            lower.extend(arc_points(
                0.27,
                0.42,
                0.24,
                0.36,
                0.0,
                -0.68 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &lower, hw);
            0.64
        }
        // Punctuation & symbols
        '!' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.30), (0.16, 0.96)], hw);
            out.push(dot_contour(0.16, 0.09, 0.075, dot_segs));
            0.34
        }
        '"' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.12, 0.68), (0.12, 0.98)], &[(0.32, 0.68), (0.32, 0.98)]],
                hw,
            );
            0.46
        }
        '#' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.18, 0.06), (0.26, 0.94)],
                    &[(0.42, 0.06), (0.50, 0.94)],
                    &[(0.06, 0.34), (0.60, 0.34)],
                    &[(0.08, 0.66), (0.62, 0.66)],
                ],
                hw,
            );
            0.68
        }
        '$' => {
            let mut s_pts = arc_points(0.29, 0.70, 0.21, 0.20, 0.15 * PI, 1.5 * PI, semi_segs);
            s_pts.extend(arc_points(
                0.29,
                0.30,
                0.21,
                0.20,
                0.5 * PI,
                -0.85 * PI,
                semi_segs,
            ));
            push_stroke(&mut stroke_polys, &s_pts, hw);
            push_stroke(&mut stroke_polys, &[(0.29, 0.0), (0.29, 1.0)], hw);
            0.62
        }
        '%' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.06), (0.56, 0.94)], hw);
            out.extend(closed_ring_glyph(
                &ellipse_points(0.16, 0.80, 0.10, 0.12, small_segs),
                hw * 0.7,
            ));
            out.extend(closed_ring_glyph(
                &ellipse_points(0.48, 0.20, 0.10, 0.12, small_segs),
                hw * 0.7,
            ));
            0.68
        }
        '&' => {
            push_strokes(
                &mut stroke_polys,
                &[&[
                    (0.54, 0.04),
                    (0.14, 0.64),
                    (0.14, 0.84),
                    (0.28, 0.94),
                    (0.42, 0.84),
                    (0.42, 0.68),
                    (0.08, 0.32),
                    (0.08, 0.16),
                    (0.22, 0.05),
                    (0.40, 0.05),
                    (0.54, 0.36),
                ]],
                hw,
            );
            0.64
        }
        '\'' => {
            push_stroke(&mut stroke_polys, &[(0.14, 0.68), (0.14, 0.98)], hw);
            0.30
        }
        '(' => {
            let pts = arc_points(0.56, 0.50, 0.42, 0.62, 0.72 * PI, 1.28 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.40
        }
        ')' => {
            let pts = arc_points(-0.14, 0.50, 0.42, 0.62, 0.28 * PI, -0.28 * PI, semi_segs);
            push_stroke(&mut stroke_polys, &pts, hw);
            0.40
        }
        '*' => {
            push_strokes(
                &mut stroke_polys,
                &[
                    &[(0.28, 0.36), (0.28, 0.92)],
                    &[(0.06, 0.50), (0.50, 0.78)],
                    &[(0.06, 0.78), (0.50, 0.50)],
                ],
                hw,
            );
            0.58
        }
        '+' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.50), (0.52, 0.50)], &[(0.29, 0.24), (0.29, 0.76)]],
                hw,
            );
            0.60
        }
        ',' => {
            push_stroke(&mut stroke_polys, &[(0.18, 0.14), (0.10, -0.10)], hw);
            0.32
        }
        '-' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.48), (0.44, 0.48)], hw);
            0.52
        }
        '.' => {
            out.push(dot_contour(0.16, 0.09, 0.08, dot_segs));
            0.32
        }
        '/' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.0), (0.46, 0.98)], hw);
            0.54
        }
        ':' => {
            out.push(dot_contour(0.16, 0.12, 0.075, dot_segs));
            out.push(dot_contour(0.16, 0.58, 0.075, dot_segs));
            0.34
        }
        ';' => {
            out.push(dot_contour(0.16, 0.58, 0.075, dot_segs));
            push_stroke(&mut stroke_polys, &[(0.18, 0.14), (0.10, -0.10)], hw);
            0.34
        }
        '<' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.48, 0.80), (0.10, 0.50), (0.48, 0.20)],
                hw,
            );
            0.58
        }
        '=' => {
            push_strokes(
                &mut stroke_polys,
                &[&[(0.06, 0.62), (0.50, 0.62)], &[(0.06, 0.36), (0.50, 0.36)]],
                hw,
            );
            0.58
        }
        '>' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.10, 0.80), (0.48, 0.50), (0.10, 0.20)],
                hw,
            );
            0.58
        }
        '?' => {
            let mut pts = arc_points(0.29, 0.74, 0.20, 0.20, 0.92 * PI, -0.25 * PI, semi_segs);
            pts.push((0.30, 0.46));
            pts.push((0.30, 0.30));
            push_stroke(&mut stroke_polys, &pts, hw);
            out.push(dot_contour(0.30, 0.09, 0.075, dot_segs));
            0.60
        }
        '@' => {
            let inner = ellipse_points(0.35, 0.48, 0.13, 0.17, small_segs);
            out.extend(closed_ring_glyph(&inner, hw * 0.75));
            let mut outer_c = vec![(0.50, 0.30), (0.50, 0.62)];
            outer_c.extend(arc_points(
                0.33,
                0.48,
                0.26,
                0.40,
                0.12 * PI,
                1.72 * PI,
                open_segs,
            ));
            push_stroke(&mut stroke_polys, &outer_c, hw);
            0.68
        }
        '[' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.34, 0.96), (0.14, 0.96), (0.14, 0.04), (0.34, 0.04)],
                hw,
            );
            0.42
        }
        '\\' => {
            push_stroke(&mut stroke_polys, &[(0.08, 0.98), (0.46, 0.0)], hw);
            0.54
        }
        ']' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.10, 0.96), (0.30, 0.96), (0.30, 0.04), (0.10, 0.04)],
                hw,
            );
            0.42
        }
        '^' => {
            push_stroke(
                &mut stroke_polys,
                &[(0.08, 0.66), (0.28, 0.96), (0.48, 0.66)],
                hw,
            );
            0.58
        }
        '_' => {
            push_stroke(&mut stroke_polys, &[(0.04, 0.04), (0.56, 0.04)], hw);
            0.60
        }
        '`' => {
            push_stroke(&mut stroke_polys, &[(0.10, 0.96), (0.24, 0.76)], hw);
            0.36
        }
        '{' => {
            push_stroke(
                &mut stroke_polys,
                &[
                    (0.36, 0.96),
                    (0.22, 0.92),
                    (0.20, 0.58),
                    (0.10, 0.50),
                    (0.20, 0.42),
                    (0.22, 0.08),
                    (0.36, 0.04),
                ],
                hw,
            );
            0.46
        }
        '|' => {
            push_stroke(&mut stroke_polys, &[(0.16, 0.0), (0.16, 1.0)], hw);
            0.34
        }
        '}' => {
            push_stroke(
                &mut stroke_polys,
                &[
                    (0.10, 0.96),
                    (0.24, 0.92),
                    (0.26, 0.58),
                    (0.36, 0.50),
                    (0.26, 0.42),
                    (0.24, 0.08),
                    (0.10, 0.04),
                ],
                hw,
            );
            0.46
        }
        '~' => {
            let pts: Vec<(f32, f32)> = (0..=semi_segs)
                .map(|i| {
                    let t = i as f32 / semi_segs as f32;
                    (0.06 + 0.46 * t, 0.48 + 0.11 * (t * TAU).sin())
                })
                .collect();
            push_stroke(&mut stroke_polys, &pts, hw);
            0.60
        }
        _ => {
            // Fallback tofu box for non-ASCII characters
            let pts = [(0.10, 0.10), (0.50, 0.10), (0.50, 0.90), (0.10, 0.90)];
            out.extend(closed_ring_glyph(&pts, hw * 0.85));
            0.62
        }
    };

    out.extend(stroke_polys);
    (out, adv)
}

// ---------------------------------------------------------------------------
// 2D TrueType / OpenType Glyph Outline Extraction (for Shape+ & 2D vector text)
// ---------------------------------------------------------------------------

/// Extracted 2D glyph outline in Y-up coordinates scaled to `font_size` units,
/// with origin at the glyph's baseline left.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphOutline2D {
    pub contours: Vec<Vec<[f64; 2]>>,
    pub advance: f64,
}

/// Extracted 2D glyph outline as exact cubic Bezier contours (`[x, y, in_x, in_y, out_x, out_y]`)
/// in Y-up coordinates scaled to `font_size` units, with origin at the glyph's baseline left.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphBezierOutline2D {
    pub contours: Vec<Vec<[f64; 6]>>,
    pub advance: f64,
}

#[inline]
fn pt2_dist_sq(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

#[inline]
fn push_pt_dedup(pts: &mut Vec<[f64; 2]>, p: [f64; 2]) {
    if let Some(&last) = pts.last()
        && pt2_dist_sq(last, p) <= 1e-12
    {
        return;
    }
    pts.push(p);
}

fn subdivide_quad_2d(
    p0: [f64; 2],
    p1: [f64; 2],
    p2: [f64; 2],
    tol_sq: f64,
    depth: u8,
    out: &mut Vec<[f64; 2]>,
) {
    let mx = 0.5 * (p0[0] + p2[0]);
    let my = 0.5 * (p0[1] + p2[1]);
    let dx = 0.5 * (p1[0] - mx);
    let dy = 0.5 * (p1[1] - my);
    if depth >= 8 || (dx * dx + dy * dy) <= tol_sq {
        push_pt_dedup(out, p2);
        return;
    }
    let q0 = [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])];
    let q1 = [0.5 * (p1[0] + p2[0]), 0.5 * (p1[1] + p2[1])];
    let mid = [0.5 * (q0[0] + q1[0]), 0.5 * (q0[1] + q1[1])];
    subdivide_quad_2d(p0, q0, mid, tol_sq, depth + 1, out);
    subdivide_quad_2d(mid, q1, p2, tol_sq, depth + 1, out);
}

fn subdivide_cubic_2d(
    p0: [f64; 2],
    p1: [f64; 2],
    p2: [f64; 2],
    p3: [f64; 2],
    tol_sq: f64,
    depth: u8,
    out: &mut Vec<[f64; 2]>,
) {
    let ux = 3.0 * p1[0] - 2.0 * p0[0] - p3[0];
    let uy = 3.0 * p1[1] - 2.0 * p0[1] - p3[1];
    let vx = 3.0 * p2[0] - p0[0] - 2.0 * p3[0];
    let vy = 3.0 * p2[1] - p0[1] - 2.0 * p3[1];
    if depth >= 8 || (ux * ux).max(vx * vx) + (uy * uy).max(vy * vy) <= 16.0 * tol_sq {
        push_pt_dedup(out, p3);
        return;
    }
    let p01 = [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])];
    let p12 = [0.5 * (p1[0] + p2[0]), 0.5 * (p1[1] + p2[1])];
    let p23 = [0.5 * (p2[0] + p3[0]), 0.5 * (p2[1] + p3[1])];
    let p012 = [0.5 * (p01[0] + p12[0]), 0.5 * (p01[1] + p12[1])];
    let p123 = [0.5 * (p12[0] + p23[0]), 0.5 * (p12[1] + p23[1])];
    let mid = [0.5 * (p012[0] + p123[0]), 0.5 * (p012[1] + p123[1])];
    subdivide_cubic_2d(p0, p01, p012, mid, tol_sq, depth + 1, out);
    subdivide_cubic_2d(mid, p123, p23, p3, tol_sq, depth + 1, out);
}

struct GlyphOutline2DCollector {
    contours: Vec<Vec<[f64; 2]>>,
    current: Vec<[f64; 2]>,
    cursor: [f64; 2],
    scale: f64,
    tol_sq: f64,
}

impl GlyphOutline2DCollector {
    #[inline]
    fn map(&self, x: f32, y: f32) -> [f64; 2] {
        [f64::from(x) * self.scale, f64::from(y) * self.scale]
    }

    fn finish_current(&mut self) {
        while self.current.len() >= 2
            && pt2_dist_sq(
                self.current[0],
                *self.current.last().unwrap_or(&self.current[0]),
            ) <= 1e-12
        {
            self.current.pop();
        }
        if self.current.len() >= 3 {
            self.contours.push(std::mem::take(&mut self.current));
        } else {
            self.current.clear();
        }
    }
}

impl OutlineBuilder for GlyphOutline2DCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_current();
        let p = self.map(x, y);
        self.cursor = p;
        self.current.push(p);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        push_pt_dedup(&mut self.current, p);
        self.cursor = p;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.cursor;
        let p1 = self.map(x1, y1);
        let p2 = self.map(x, y);
        subdivide_quad_2d(p0, p1, p2, self.tol_sq, 0, &mut self.current);
        self.cursor = p2;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.cursor;
        let p1 = self.map(x1, y1);
        let p2 = self.map(x2, y2);
        let p3 = self.map(x, y);
        subdivide_cubic_2d(p0, p1, p2, p3, self.tol_sq, 0, &mut self.current);
        self.cursor = p3;
    }

    fn close(&mut self) {
        self.finish_current();
    }
}

struct GlyphBezier2DCollector {
    contours: Vec<Vec<[f64; 6]>>,
    current: Vec<[f64; 6]>,
    cursor: [f64; 2],
    scale: f64,
}

impl GlyphBezier2DCollector {
    fn new(scale: f64) -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
            cursor: [0.0, 0.0],
            scale,
        }
    }

    #[inline]
    fn map(&self, x: f32, y: f32) -> [f64; 2] {
        [f64::from(x) * self.scale, f64::from(y) * self.scale]
    }

    fn finish_current(&mut self) {
        if self.current.len() > 1 {
            let first = self.current[0];
            let last = *self.current.last().unwrap_or(&first);
            if pt2_dist_sq([first[0], first[1]], [last[0], last[1]]) <= 1e-12 {
                let popped = self.current.pop().unwrap_or(first);
                self.current[0][2] = popped[2];
                self.current[0][3] = popped[3];
            }
        }
        if self.current.len() >= 2 {
            self.contours.push(std::mem::take(&mut self.current));
        } else {
            self.current.clear();
        }
    }
}

impl OutlineBuilder for GlyphBezier2DCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish_current();
        let p = self.map(x, y);
        self.cursor = p;
        self.current.push([p[0], p[1], 0.0, 0.0, 0.0, 0.0]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        if pt2_dist_sq(self.cursor, p) > 1e-12 {
            self.current.push([p[0], p[1], 0.0, 0.0, 0.0, 0.0]);
            self.cursor = p;
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.cursor;
        let q = self.map(x1, y1);
        let p2 = self.map(x, y);
        if let Some(prev) = self.current.last_mut() {
            prev[4] = (q[0] - p0[0]) * (2.0 / 3.0);
            prev[5] = (q[1] - p0[1]) * (2.0 / 3.0);
        }
        let in_x = (q[0] - p2[0]) * (2.0 / 3.0);
        let in_y = (q[1] - p2[1]) * (2.0 / 3.0);
        self.current.push([p2[0], p2[1], in_x, in_y, 0.0, 0.0]);
        self.cursor = p2;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let p0 = self.cursor;
        let c1 = self.map(x1, y1);
        let c2 = self.map(x2, y2);
        let p3 = self.map(x, y);
        if let Some(prev) = self.current.last_mut() {
            prev[4] = c1[0] - p0[0];
            prev[5] = c1[1] - p0[1];
        }
        let in_x = c2[0] - p3[0];
        let in_y = c2[1] - p3[1];
        self.current.push([p3[0], p3[1], in_x, in_y, 0.0, 0.0]);
        self.cursor = p3;
    }

    fn close(&mut self) {
        self.finish_current();
    }
}

/// Extracts a single glyph's 2D vector outline from TrueType or OpenType (CFF) font bytes.
///
/// Coordinates are Y-up in `font_size` units with origin at the glyph's baseline left.
/// Quadratic and cubic Bezier curves are adaptively subdivided into smooth polylines while
/// preserving native contour winding and exact horizontal advance. Returns `None` if the font
/// cannot be parsed, `font_size <= 0`, or the glyph is absent (or maps to `.notdef` / gid 0).
#[must_use]
pub fn extract_glyph_outline_2d(
    font_bytes: &[u8],
    ch: char,
    font_size: f64,
) -> Option<GlyphOutline2D> {
    if !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }
    let tol_unit = (font_size * 0.002).clamp(1e-3, 0.25) / font_size;
    let tol_bucket = (tol_unit * 1e6).round().clamp(1.0, u32::MAX as f64) as u32;
    let (fp, len) = font_fingerprint(font_bytes);
    let key = (fp, len, ch, tol_bucket);

    let unit_outline = if let Some(cached) = outline_2d_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        cached?
    } else {
        let computed = (|| {
            let face = Face::parse(font_bytes, 0).ok()?;
            let gid = face.glyph_index(ch).filter(|g| g.0 != 0)?;
            let upem = f64::from(face.units_per_em().max(1));
            let unit_scale = 1.0 / upem;
            let advance = face
                .glyph_hor_advance(gid)
                .map_or(0.5, |a| f64::from(a) * unit_scale);

            let mut collector = GlyphOutline2DCollector {
                contours: Vec::new(),
                current: Vec::new(),
                cursor: [0.0, 0.0],
                scale: unit_scale,
                tol_sq: tol_unit * tol_unit,
            };
            face.outline_glyph(gid, &mut collector);
            collector.finish_current();

            Some(Arc::new(GlyphOutline2D {
                contours: collector.contours,
                advance,
            }))
        })();
        outline_2d_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, computed.clone());
        computed?
    };

    let contours = unit_outline
        .contours
        .iter()
        .map(|c| {
            c.iter()
                .map(|&[x, y]| [x * font_size, y * font_size])
                .collect()
        })
        .collect();
    Some(GlyphOutline2D {
        contours,
        advance: unit_outline.advance * font_size,
    })
}

/// Extracts a 2D glyph outline trying `primary` first (requiring glyph id != 0), then `fallback`.
///
/// Enables mixed-script typography (e.g., Latin primary + CJK fallback) with real font outlines.
#[must_use]
pub fn extract_glyph_outline_2d_with_fallback(
    primary: Option<&[u8]>,
    fallback: Option<&[u8]>,
    ch: char,
    font_size: f64,
) -> Option<GlyphOutline2D> {
    if let Some(bytes) = primary
        && let Some(outline) = extract_glyph_outline_2d(bytes, ch, font_size)
    {
        return Some(outline);
    }
    if let Some(bytes) = fallback {
        return extract_glyph_outline_2d(bytes, ch, font_size);
    }
    None
}

/// Extracts a single glyph's exact cubic Bezier contours (`[x, y, in_x, in_y, out_x, out_y]`)
/// in Y-up `font_size` units, elevating TrueType quadratic curves losslessly to cubics.
#[must_use]
pub fn extract_glyph_bezier_outline_2d(
    font_bytes: &[u8],
    ch: char,
    font_size: f64,
) -> Option<GlyphBezierOutline2D> {
    if !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }
    let (fp, len) = font_fingerprint(font_bytes);
    let key = (fp, len, ch);

    let unit_outline = if let Some(cached) = bezier_2d_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        cached?
    } else {
        let computed = (|| {
            let face = Face::parse(font_bytes, 0).ok()?;
            let gid = face.glyph_index(ch).filter(|g| g.0 != 0)?;
            let upem = f64::from(face.units_per_em().max(1));
            let unit_scale = 1.0 / upem;
            let advance = face
                .glyph_hor_advance(gid)
                .map_or(0.5, |a| f64::from(a) * unit_scale);

            let mut collector = GlyphBezier2DCollector::new(unit_scale);
            face.outline_glyph(gid, &mut collector);
            collector.finish_current();

            Some(Arc::new(GlyphBezierOutline2D {
                contours: collector.contours,
                advance,
            }))
        })();
        bezier_2d_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, computed.clone());
        computed?
    };

    let contours = unit_outline
        .contours
        .iter()
        .map(|c| {
            c.iter()
                .map(|&[x, y, ix, iy, ox, oy]| {
                    [
                        x * font_size,
                        y * font_size,
                        ix * font_size,
                        iy * font_size,
                        ox * font_size,
                        oy * font_size,
                    ]
                })
                .collect()
        })
        .collect();
    Some(GlyphBezierOutline2D {
        contours,
        advance: unit_outline.advance * font_size,
    })
}

/// Extracts exact cubic Bezier glyph contours trying `primary` first (glyph id != 0), then `fallback`.
#[must_use]
pub fn extract_glyph_bezier_outline_2d_with_fallback(
    primary: Option<&[u8]>,
    fallback: Option<&[u8]>,
    ch: char,
    font_size: f64,
) -> Option<GlyphBezierOutline2D> {
    if let Some(bytes) = primary
        && let Some(outline) = extract_glyph_bezier_outline_2d(bytes, ch, font_size)
    {
        return Some(outline);
    }
    if let Some(bytes) = fallback {
        return extract_glyph_bezier_outline_2d(bytes, ch, font_size);
    }
    None
}

fn font_kerning_unit(font_bytes: &[u8], prev: char, curr: char) -> (f64, bool) {
    let (fp, len) = font_fingerprint(font_bytes);
    let key = (fp, len, prev, curr);
    if let Some(hit) = kern_2d_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return hit;
    }
    let entry = (|| {
        let Ok(face) = Face::parse(font_bytes, 0) else {
            return (0.0, false);
        };
        let (Some(g0), Some(g1)) = (
            face.glyph_index(prev).filter(|g| g.0 != 0),
            face.glyph_index(curr).filter(|g| g.0 != 0),
        ) else {
            return (0.0, false);
        };
        let Some(kern) = face.tables().kern else {
            return (0.0, true);
        };
        let inv_upem = 1.0 / f64::from(face.units_per_em().max(1));
        for subtable in kern.subtables {
            if subtable.horizontal
                && !subtable.variable
                && let Some(k) = subtable.glyphs_kerning(g0, g1)
            {
                return (f64::from(k) * inv_upem, true);
            }
        }
        (0.0, true)
    })();
    kern_2d_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, entry);
    entry
}

/// Returns horizontal kerning adjustment in `font_size` units between `prev` and `curr`
/// from the font's `kern` table, or `0.0` if unavailable.
#[must_use]
pub fn font_kerning_2d(font_bytes: &[u8], prev: char, curr: char, font_size: f64) -> f64 {
    if !font_size.is_finite() || font_size <= 0.0 {
        return 0.0;
    }
    font_kerning_unit(font_bytes, prev, curr).0 * font_size
}

/// Returns horizontal kerning between `prev` and `curr` using whichever font (primary, else
/// fallback) resolves both characters.
#[must_use]
pub fn font_kerning_2d_with_fallback(
    primary: Option<&[u8]>,
    fallback: Option<&[u8]>,
    prev: char,
    curr: char,
    font_size: f64,
) -> f64 {
    if !font_size.is_finite() || font_size <= 0.0 {
        return 0.0;
    }
    if let Some(bytes) = primary {
        let (k_unit, both_present) = font_kerning_unit(bytes, prev, curr);
        if k_unit != 0.0 || both_present {
            return k_unit * font_size;
        }
    }
    if let Some(bytes) = fallback {
        return font_kerning_unit(bytes, prev, curr).0 * font_size;
    }
    0.0
}

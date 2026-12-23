mod extrusion;
mod fallback_font;
mod fallback_strokes;
mod glyph_cache;
mod glyph_meshing;
mod outline2d;
mod types;
use extrusion::{
    clean_and_orient_contours_tol, clean_contour_points_tol, extrude_cached_glyph_runs,
    extrude_oriented_contours_with_options, signed_area_2d,
};
pub use extrusion::{extrude_contours, extrude_contours_with_options};
use fallback_font::fallback_glyph_contours;
use fallback_strokes::{
    arc_points, closed_ring_glyph, dot_contour, ellipse_points, push_stroke, push_strokes,
};
use glyph_cache::{
    CachedGlyph3D, bezier_2d_cache, font_fingerprint, get_or_build_fallback_glyph_3d,
    get_or_build_glyph_3d, kern_2d_cache, outline_2d_cache, tessellate_contours_ccw,
};
use glyph_meshing::GlyphContourCollector;
pub use glyph_meshing::{
    build_fallback_text_mesh, build_fallback_text_mesh_with_options, build_text3d_character_meshes,
    build_text3d_character_meshes_with_fallback, build_text3d_mesh,
    build_text3d_mesh_with_fallback, build_text3d_mesh_with_options, font_has_missing_glyphs,
};
pub use outline2d::{
    GlyphBezierOutline2D, GlyphOutline2D, extract_glyph_bezier_outline_2d,
    extract_glyph_bezier_outline_2d_with_fallback, extract_glyph_outline_2d,
    extract_glyph_outline_2d_with_fallback, font_kerning_2d, font_kerning_2d_with_fallback,
};
pub use types::{
    BevelProfile, BevelSide, Text3DCharacterMesh, Text3DError, Text3DExtendedOptions, Text3DParams,
    TextAlignMode, TextScaleMode, UvMode,
};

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

// ---------------------------------------------------------------------------
// 2D TrueType / OpenType Glyph Outline Extraction (for Shape+ & 2D vector text)
// ---------------------------------------------------------------------------

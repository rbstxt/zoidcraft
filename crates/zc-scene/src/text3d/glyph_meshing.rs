use super::*;

/// Collects glyph outline curves from `ttf-parser` into sampled 2D polygon contours.
pub(crate) struct GlyphContourCollector {
    pub(crate) contours: Vec<Vec<Vec2>>,
    pub(crate) current: Vec<Vec2>,
    pub(crate) cursor: Vec2,
    pub(crate) scale: f32,
    pub(crate) offset: Vec2,
    pub(crate) curve_segments: u32,
}

impl GlyphContourCollector {
    pub(crate) fn new(scale: f32, offset: Vec2, curve_segments: u32) -> Self {
        Self {
            contours: Vec::new(),
            current: Vec::new(),
            cursor: Vec2::ZERO,
            scale,
            offset,
            curve_segments: curve_segments.max(1),
        }
    }

    pub(crate) fn transform(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(
            x * self.scale + self.offset.x,
            y * self.scale + self.offset.y,
        )
    }

    pub(crate) fn finish_current(&mut self) {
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
pub(crate) fn compute_font_line_step(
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
pub(crate) fn line_horizontal_offset(
    align: TextAlignMode,
    line_width: f32,
    max_line_width: f32,
) -> f32 {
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
pub(crate) fn apply_legacy_text_uv_offset(mesh: &mut MeshData, offset: Vec2) {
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

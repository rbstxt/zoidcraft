use super::*;

pub(super) const MAX_FONT_CACHE_ENTRIES: usize = 2_048;

/// Fast content fingerprint for font byte slices used to key glyph outline and tessellation caches.
/// Hashes all bytes for fonts <= 64 KiB; for larger fonts (e.g. CJK), hashes the length,
/// table directory, and 128 strided 32-byte windows (~4 KiB total).
pub(super) fn font_fingerprint(bytes: &[u8]) -> (u64, usize) {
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

pub(super) struct BoundedCache<K, V> {
    pub(super) map: HashMap<K, V>,
    pub(super) max_entries: usize,
}

impl<K: Eq + Hash, V: Clone> BoundedCache<K, V> {
    pub(super) fn new(max_entries: usize) -> Self {
        Self {
            map: HashMap::with_capacity(max_entries.min(256)),
            max_entries,
        }
    }

    pub(super) fn get(&self, key: &K) -> Option<V> {
        self.map.get(key).cloned()
    }

    pub(super) fn insert(&mut self, key: K, val: V) {
        if self.map.len() >= self.max_entries {
            self.map.clear();
        }
        self.map.insert(key, val);
    }
}

/// Cached unit-height (`1.0 / upem`) 3D glyph contours and pre-tessellated CCW cap triangles.
pub(super) struct CachedGlyph3D {
    pub(super) contours: Vec<Vec<Vec2>>,
    pub(super) cap_vertices: Vec<[f32; 2]>,
    pub(super) cap_indices: Vec<u32>,
    pub(super) min_x: f32,
    pub(super) max_x: f32,
    pub(super) min_y: f32,
    pub(super) max_y: f32,
}

pub(super) struct CachedFallbackGlyph3D {
    pub(super) glyph: Arc<CachedGlyph3D>,
    pub(super) advance_norm: f32,
}

pub(super) type Glyph3DCacheKey = (u64, usize, u16, u32);

pub(super) type FallbackGlyphKey = (char, u32);

pub(super) type Outline2DCacheKey = (u64, usize, char, u32);

pub(super) type Bezier2DCacheKey = (u64, usize, char);

pub(super) type Kern2DCacheKey = (u64, usize, char, char);

pub(super) fn glyph_3d_cache() -> &'static Mutex<BoundedCache<Glyph3DCacheKey, Arc<CachedGlyph3D>>>
{
    static CACHE: OnceLock<Mutex<BoundedCache<Glyph3DCacheKey, Arc<CachedGlyph3D>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

pub(super) fn fallback_glyph_cache()
-> &'static Mutex<BoundedCache<FallbackGlyphKey, Arc<CachedFallbackGlyph3D>>> {
    static CACHE: OnceLock<Mutex<BoundedCache<FallbackGlyphKey, Arc<CachedFallbackGlyph3D>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(512)))
}

pub(super) fn outline_2d_cache()
-> &'static Mutex<BoundedCache<Outline2DCacheKey, Option<Arc<GlyphOutline2D>>>> {
    static CACHE: OnceLock<Mutex<BoundedCache<Outline2DCacheKey, Option<Arc<GlyphOutline2D>>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

pub(super) fn bezier_2d_cache()
-> &'static Mutex<BoundedCache<Bezier2DCacheKey, Option<Arc<GlyphBezierOutline2D>>>> {
    static CACHE: OnceLock<
        Mutex<BoundedCache<Bezier2DCacheKey, Option<Arc<GlyphBezierOutline2D>>>>,
    > = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

pub(super) fn kern_2d_cache() -> &'static Mutex<BoundedCache<Kern2DCacheKey, (f64, bool)>> {
    static CACHE: OnceLock<Mutex<BoundedCache<Kern2DCacheKey, (f64, bool)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedCache::new(MAX_FONT_CACHE_ENTRIES)))
}

pub(super) fn tessellate_contours_ccw(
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

pub(super) fn build_cached_glyph_3d_from_contours(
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

pub(super) fn get_or_build_glyph_3d(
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

pub(super) fn get_or_build_fallback_glyph_3d(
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

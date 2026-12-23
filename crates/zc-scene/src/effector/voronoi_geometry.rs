use super::*;

pub(crate) const MAX_VORONOI_OUTPUT_TRIS: usize = 1_600_000;

pub(crate) const MAX_CAP_CONTOUR_VERTS: usize = 4_096;

/// Zoidium Voronoi Fracture site distribution (`scene-effectors.js:384`, `effector-fracture.js:588-613`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum FractureDistribution {
    #[default]
    Uniform = 0,
    Surface = 1,
    Center = 2,
    Edges = 3,
}

impl FractureDistribution {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Surface,
            2 => Self::Center,
            3 => Self::Edges,
            _ => Self::Uniform,
        }
    }
}

/// Full Zoidium Voronoi Fracture parameters (`scene-effectors.js:381-461`, `effector-fracture.js:557-921`).
#[derive(Clone, Debug, PartialEq)]
pub struct VoronoiFractureParams {
    pub cells: u32,
    pub seed: i32,
    /// When `true` (default), caps interior Voronoi cuts (`material_slot = 1`).
    pub closed: bool,
    pub distribution: FractureDistribution,
    /// Anisotropic Voronoi metric scale in percent (default `[100, 100, 100]`).
    pub cell_scale: Vec3,
    /// Radial outward explosion distance.
    pub distance: f32,
    /// Seeded random scatter magnitude.
    pub scatter: f32,
    /// Fragment shrink percentage (`0..100`, default `0`).
    pub offset: f32,
    /// Seeded Rodrigues spin angle in **radians**.
    pub spin_rad: f32,
    /// Explicit directional translation offset.
    pub direction: Vec3,
    /// Explicit XYZ Euler fragment rotation in **degrees**.
    pub rotation_deg: Vec3,
    /// Fragment scale percentage (`0..1000`, default `100`).
    pub fragment_scale: f32,
    /// Quadratic gravity drop along `-Y`.
    pub gravity: f32,
    /// Per-fragment motion variation randomness (`0..100`, default `0`).
    pub randomness: f32,
    /// When `true` (Zoidium `colors == 1`), populates `MeshData::colors` per fragment via
    /// [`voronoi_piece_color`].
    pub random_colors: bool,
    pub field: Option<EffectorField>,
}

impl Default for VoronoiFractureParams {
    fn default() -> Self {
        Self {
            cells: 24,
            seed: 1,
            closed: true,
            distribution: FractureDistribution::Uniform,
            cell_scale: Vec3::splat(100.0),
            distance: 0.0,
            scatter: 0.0,
            offset: 0.0,
            spin_rad: 0.0,
            direction: Vec3::ZERO,
            rotation_deg: Vec3::ZERO,
            fragment_scale: 100.0,
            gravity: 0.0,
            randomness: 0.0,
            random_colors: false,
            field: None,
        }
    }
}

pub(crate) fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [f32; 3] {
    if s <= 0.0 {
        let v = l as f32;
        return [v, v, v];
    }
    let hue2rgb = |p: f64, q: f64, mut t: f64| -> f64 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * t;
        }
        if t < 0.5 {
            return q;
        }
        if t < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        p
    };
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    [
        hue2rgb(p, q, h + 1.0 / 3.0) as f32,
        hue2rgb(p, q, h) as f32,
        hue2rgb(p, q, h - 1.0 / 3.0) as f32,
    ]
}

/// Exact Zoidium `pieceColor(seed, piece)` HSL fragment color (`effector-fracture.js:521-526`).
#[must_use]
pub fn voronoi_piece_color(seed: i32, piece: i32) -> [f32; 3] {
    let hue = effector_hash01(seed, piece, 40);
    let saturation = 0.45 + 0.2 * effector_hash01(seed, piece, 41);
    let lightness = 0.55 + 0.15 * effector_hash01(seed, piece, 42);
    hsl_to_rgb(hue, saturation, lightness)
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct ClipVert {
    pub(crate) pos: Vec3,
    pub(crate) normal: Vec3,
    pub(crate) uv: [f32; 2],
    pub(crate) material_slot: u32,
}

impl ClipVert {
    pub(crate) fn from_vertex(v: Vertex3D) -> Self {
        Self {
            pos: Vec3::from_array(v.position),
            normal: Vec3::from_array(v.normal),
            uv: v.uv,
            material_slot: v.material_slot,
        }
    }

    pub(crate) fn lerp(a: Self, b: Self, t: f32) -> Self {
        let n = a.normal.lerp(b.normal, t);
        let unit = if n.length_squared() > 1e-12 {
            n.normalize()
        } else {
            a.normal
        };
        Self {
            pos: a.pos.lerp(b.pos, t),
            normal: unit,
            uv: [
                a.uv[0] + (b.uv[0] - a.uv[0]) * t,
                a.uv[1] + (b.uv[1] - a.uv[1]) * t,
            ],
            material_slot: a.material_slot,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClipOutcome {
    AllIn,
    AllOut,
    Clipped,
}

/// Clips a convex polygon against half-space `(p - origin).dot(inward_normal) >= 0`.
/// Populates `out` and appends every boundary edge `(a, b)` of the clipped polygon lying on the
/// bisector plane (`|dist| <= 4 * eps`), matching Zoidium `effector-fracture.js:657-662` so
/// vertices or edges lying directly on the plane never drop cap segments.
pub(crate) fn clip_polygon_halfspace(
    poly: &[ClipVert],
    plane_origin: Vec3,
    inward_normal: Vec3,
    plane_eps: f32,
    dists: &mut Vec<f32>,
    out: &mut Vec<ClipVert>,
    cut_segments: &mut Vec<(Vec3, Vec3)>,
) -> ClipOutcome {
    let n = poly.len();
    if n < 3 {
        return ClipOutcome::AllOut;
    }

    let eps = plane_eps.max(1e-6);
    dists.clear();
    let mut all_in = true;
    let mut all_out = true;
    for v in poly {
        let d = (v.pos - plane_origin).dot(inward_normal);
        if d < -eps {
            all_in = false;
        } else {
            all_out = false;
        }
        dists.push(d);
    }

    if all_out {
        return ClipOutcome::AllOut;
    }
    if all_in {
        // Still record any boundary edge lying directly on the cut plane so planar faces
        // touching the bisector do not leave open gaps in the cap loop.
        let on_plane_eps = eps * 4.0;
        for i in 0..n {
            let j = (i + 1) % n;
            if dists[i].abs() <= on_plane_eps && dists[j].abs() <= on_plane_eps {
                let a = poly[i].pos;
                let b = poly[j].pos;
                if a.distance_squared(b) > (eps * eps).max(1e-12) {
                    cut_segments.push((a, b));
                }
            }
        }
        return ClipOutcome::AllIn;
    }

    out.clear();
    let dedup_eps2 = (eps * eps).max(1e-12);
    let push_dedup = |dst: &mut Vec<ClipVert>, v: ClipVert| {
        if dst
            .last()
            .is_none_or(|prev| prev.pos.distance_squared(v.pos) > dedup_eps2)
        {
            dst.push(v);
        }
    };

    for i in 0..n {
        let j = (i + 1) % n;
        let vi = poly[i];
        let vj = poly[j];
        let di = dists[i];
        let dj = dists[j];
        let in_i = di >= -eps;
        let in_j = dj >= -eps;

        if in_i {
            push_dedup(out, vi);
        }
        if in_i != in_j {
            let denom = di - dj;
            let t = if denom.abs() > 1e-12 {
                (di / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let hit = ClipVert::lerp(vi, vj, t);
            push_dedup(out, hit);
        }
    }

    while out.len() >= 2 && out[0].pos.distance_squared(out[out.len() - 1].pos) <= dedup_eps2 {
        out.pop();
    }

    if out.len() >= 3 {
        let on_plane_eps = eps * 4.0;
        let m = out.len();
        for i in 0..m {
            let j = (i + 1) % m;
            let a = out[i].pos;
            let b = out[j].pos;
            let da = (a - plane_origin).dot(inward_normal);
            let db = (b - plane_origin).dot(inward_normal);
            if da.abs() <= on_plane_eps
                && db.abs() <= on_plane_eps
                && a.distance_squared(b) > dedup_eps2
            {
                cut_segments.push((a, b));
            }
        }
        ClipOutcome::Clipped
    } else {
        ClipOutcome::AllOut
    }
}

pub(crate) struct PolyPool {
    pub(crate) verts: Vec<ClipVert>,
    pub(crate) spans: Vec<(usize, usize)>,
}

impl PolyPool {
    pub(crate) fn with_capacity(vert_cap: usize, poly_cap: usize) -> Self {
        Self {
            verts: Vec::with_capacity(vert_cap),
            spans: Vec::with_capacity(poly_cap),
        }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.verts.clear();
        self.spans.clear();
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    #[inline]
    pub(crate) fn push_slice(&mut self, poly: &[ClipVert]) {
        let start = self.verts.len();
        self.verts.extend_from_slice(poly);
        self.spans.push((start, self.verts.len()));
    }

    #[inline]
    pub(crate) fn push_tri(&mut self, tri: [ClipVert; 3]) {
        let start = self.verts.len();
        self.verts.extend_from_slice(&tri);
        self.spans.push((start, start + 3));
    }
}

pub(crate) type CapEdgeRecord = ((usize, usize), usize, (usize, usize));

pub(crate) struct CapScratch {
    pub(crate) tessellator: FillTessellator,
    pub(crate) cap_geo: VertexBuffers<[f32; 2], u32>,
    pub(crate) points: Vec<Vec2>,
    pub(crate) buckets: FxHashMap<(i64, i64), Vec<usize>>,
    pub(crate) edges: Vec<CapEdgeRecord>,
    pub(crate) segments_2d: Vec<(Vec2, Vec2)>,
    pub(crate) endpoint_grid: FxHashMap<(i64, i64), Vec<usize>>,
    pub(crate) used: Vec<bool>,
    pub(crate) loops: Vec<Vec<Vec2>>,
}

impl CapScratch {
    pub(crate) fn new() -> Self {
        Self {
            tessellator: FillTessellator::new(),
            cap_geo: VertexBuffers::new(),
            points: Vec::new(),
            buckets: FxHashMap::with_hasher(FxBuildHasher),
            edges: Vec::new(),
            segments_2d: Vec::new(),
            endpoint_grid: FxHashMap::with_hasher(FxBuildHasher),
            used: Vec::new(),
            loops: Vec::new(),
        }
    }
}

#[inline]
pub(crate) fn cap_grid_key(p: Vec2, inv_cell: f32) -> (i64, i64) {
    (
        (p.x * inv_cell).floor() as i64,
        (p.y * inv_cell).floor() as i64,
    )
}

pub(crate) fn extend_cap_chain(
    chain: &mut Vec<Vec2>,
    segments_2d: &[(Vec2, Vec2)],
    used: &mut [bool],
    endpoint_grid: &FxHashMap<(i64, i64), Vec<usize>>,
    inv_cell: f32,
    snap_eps2: f32,
) -> bool {
    loop {
        let head = chain[0];
        let tail = *chain.last().unwrap_or(&head);
        if chain.len() >= 3 && tail.distance_squared(head) <= snap_eps2 {
            chain.pop();
            return true;
        }
        let (gx, gy) = cap_grid_key(tail, inv_cell);
        let mut best: Option<(usize, Vec2, f32)> = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if let Some(bucket) = endpoint_grid.get(&(gx + dx, gy + dy)) {
                    for &idx in bucket {
                        if used[idx] {
                            continue;
                        }
                        let (a, b) = segments_2d[idx];
                        let da = a.distance_squared(tail);
                        if da <= snap_eps2 && best.is_none_or(|(_, _, bd)| da < bd) {
                            best = Some((idx, b, da));
                        }
                        let db = b.distance_squared(tail);
                        if db <= snap_eps2 && best.is_none_or(|(_, _, bd)| db < bd) {
                            best = Some((idx, a, db));
                        }
                    }
                }
            }
        }
        if let Some((idx, pt, _)) = best {
            used[idx] = true;
            if pt.distance_squared(tail) > 1e-10 {
                chain.push(pt);
            }
            if chain.len() >= MAX_CAP_CONTOUR_VERTS {
                return false;
            }
        } else {
            return false;
        }
    }
}

/// Builds planar inner cap triangles on a Voronoi bisector plane (`material_slot = 1`)
/// using `lyon_tessellation::FillRule::EvenOdd` so hollow/non-convex cuts preserve interior holes,
/// canceling shared interior edges (`effector-fracture.js:334-343`) and using extent-relative
/// welding before chaining closed loops.
pub(crate) fn build_planar_cap_polys(
    segments: &[(Vec3, Vec3)],
    plane_origin: Vec3,
    inward_normal: Vec3,
    weld_eps: f32,
    cell_pool: &mut PolyPool,
    scratch: &mut CapScratch,
) {
    if segments.len() < 3 {
        return;
    }

    let cap_normal = -inward_normal;
    let ref_axis = if cap_normal.x.abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let tangent_u = cap_normal.cross(ref_axis).normalize_or_zero();
    let tangent_v = cap_normal.cross(tangent_u).normalize_or_zero();

    let weld = weld_eps.clamp(1e-6, 1e-2);
    let weld2 = weld * weld;
    let inv_cell = 1.0 / weld;

    // Weld 2D endpoints using neighbor buckets and cancel duplicate undirected edges
    // (exact match to Zoidium `cutLoops`, `effector-fracture.js:300-343`).
    scratch.points.clear();
    scratch.buckets.clear();
    scratch.edges.clear();

    for (seq, &(a, b)) in segments.iter().take(MAX_CAP_CONTOUR_VERTS).enumerate() {
        let da = a - plane_origin;
        let db = b - plane_origin;
        let p0 = Vec2::new(da.dot(tangent_u), da.dot(tangent_v));
        let p1 = Vec2::new(db.dot(tangent_u), db.dot(tangent_v));
        if !p0.x.is_finite() || !p0.y.is_finite() || !p1.x.is_finite() || !p1.y.is_finite() {
            continue;
        }
        let mut weld_pt = |p: Vec2| -> usize {
            let (gx, gy) = cap_grid_key(p, inv_cell);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if let Some(list) = scratch.buckets.get(&(gx + dx, gy + dy)) {
                        for &id in list {
                            if scratch.points[id].distance_squared(p) <= weld2 {
                                return id;
                            }
                        }
                    }
                }
            }
            let id = scratch.points.len();
            scratch.points.push(p);
            scratch.buckets.entry((gx, gy)).or_default().push(id);
            id
        };
        let i = weld_pt(p0);
        let j = weld_pt(p1);
        if i == j {
            continue;
        }
        let key = if i < j { (i, j) } else { (j, i) };
        scratch.edges.push((key, seq, (i, j)));
    }

    // Cancel pairs of duplicate undirected edges in sorted key order (matches BTreeMap toggle).
    scratch.edges.sort_unstable_by_key(|&(k, seq, _)| (k, seq));
    scratch.segments_2d.clear();
    let mut e_idx = 0_usize;
    while e_idx < scratch.edges.len() {
        let key = scratch.edges[e_idx].0;
        let mut end = e_idx + 1;
        while end < scratch.edges.len() && scratch.edges[end].0 == key {
            end += 1;
        }
        if !(end - e_idx).is_multiple_of(2) {
            let (i, j) = scratch.edges[end - 1].2;
            scratch
                .segments_2d
                .push((scratch.points[i], scratch.points[j]));
        }
        e_idx = end;
    }

    if scratch.segments_2d.len() < 3 {
        return;
    }

    let snap_eps2 = (weld * 4.0).powi(2).max(1e-8);
    let snap_inv_cell = 1.0 / snap_eps2.sqrt();
    scratch.endpoint_grid.clear();
    for (idx, &(a, b)) in scratch.segments_2d.iter().enumerate() {
        let ka = cap_grid_key(a, snap_inv_cell);
        let kb = cap_grid_key(b, snap_inv_cell);
        scratch.endpoint_grid.entry(ka).or_default().push(idx);
        if kb != ka {
            scratch.endpoint_grid.entry(kb).or_default().push(idx);
        }
    }

    scratch.used.clear();
    scratch.used.resize(scratch.segments_2d.len(), false);
    scratch.loops.clear();

    for start_idx in (0..scratch.segments_2d.len()).rev() {
        if scratch.used[start_idx] {
            continue;
        }
        scratch.used[start_idx] = true;
        let (start, next) = scratch.segments_2d[start_idx];
        let mut chain = vec![start, next];
        if !extend_cap_chain(
            &mut chain,
            &scratch.segments_2d,
            &mut scratch.used,
            &scratch.endpoint_grid,
            snap_inv_cell,
            snap_eps2,
        ) {
            chain.reverse();
            extend_cap_chain(
                &mut chain,
                &scratch.segments_2d,
                &mut scratch.used,
                &scratch.endpoint_grid,
                snap_inv_cell,
                snap_eps2,
            );
        }
        if chain.len() >= 3 && polygon_area_2d(&chain).abs() > 1e-8 {
            scratch.loops.push(chain);
        }
    }

    if scratch.loops.is_empty() {
        return;
    }

    let mut path_builder = Path::builder();
    for contour in &scratch.loops {
        if let Some((&first, rest)) = contour.split_first() {
            path_builder.begin(point(first.x, first.y));
            for &p in rest {
                path_builder.line_to(point(p.x, p.y));
            }
            path_builder.end(true);
        }
    }
    let path = path_builder.build();

    scratch.cap_geo.vertices.clear();
    scratch.cap_geo.indices.clear();
    let options = FillOptions::default()
        .with_fill_rule(FillRule::EvenOdd)
        .with_tolerance(0.01);
    if scratch
        .tessellator
        .tessellate_path(
            &path,
            &options,
            &mut BuffersBuilder::new(&mut scratch.cap_geo, |v: FillVertex| {
                let p = v.position();
                [p.x, p.y]
            }),
        )
        .is_err()
        || scratch.cap_geo.vertices.is_empty()
        || scratch.cap_geo.indices.len() < 3
    {
        return;
    }

    let mut min_uv = Vec2::splat(f32::INFINITY);
    let mut max_uv = Vec2::splat(f32::NEG_INFINITY);
    for &[x, y] in &scratch.cap_geo.vertices {
        let p = Vec2::new(x, y);
        min_uv = min_uv.min(p);
        max_uv = max_uv.max(p);
    }
    let span = (max_uv - min_uv).max(Vec2::splat(1e-5));
    let inv_span = Vec2::new(1.0 / span.x, 1.0 / span.y);

    let make_vert = |p2: [f32; 2]| -> ClipVert {
        let pos = plane_origin + tangent_u * p2[0] + tangent_v * p2[1];
        let uv = [
            (p2[0] - min_uv.x) * inv_span.x,
            (p2[1] - min_uv.y) * inv_span.y,
        ];
        ClipVert {
            pos,
            normal: cap_normal,
            uv,
            material_slot: 1,
        }
    };

    for tri in scratch.cap_geo.indices.as_chunks::<3>().0 {
        let p0 = scratch.cap_geo.vertices[tri[0] as usize];
        let p1 = scratch.cap_geo.vertices[tri[1] as usize];
        let p2 = scratch.cap_geo.vertices[tri[2] as usize];
        let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0]);
        if area2.abs() <= 1e-10 {
            continue;
        }
        let ordered = if area2 >= 0.0 {
            [make_vert(p0), make_vert(p1), make_vert(p2)]
        } else {
            [make_vert(p0), make_vert(p2), make_vert(p1)]
        };
        cell_pool.push_tri(ordered);
    }
}

pub(crate) fn polygon_area_2d(poly: &[Vec2]) -> f32 {
    let n = poly.len();
    let mut sum = 0.0_f32;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        sum += a.x * b.y - b.x * a.y;
    }
    0.5 * sum
}

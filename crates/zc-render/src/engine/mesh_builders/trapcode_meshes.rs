use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum TrapcodeKind {
    Particular,
    Form,
    Plexus,
}

/// Extended Trapcode Suite classification including `3D Stroke`/`Ribbon` and `Lux` volumetric beams.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrapcodeExtendedKind {
    Particular,
    Form,
    Plexus,
    Stroke,
    Lux,
}

pub(crate) fn detect_trapcode_extended_kind(obj: &Object3D) -> Option<TrapcodeExtendedKind> {
    let raw = obj
        .preserved
        .get("zoidiumPluginObjectType")
        .and_then(serde_json::Value::as_str)
        .or(match &obj.kind {
            Object3DKind::Dummy { original_type, .. } => original_type.as_deref(),
            _ => None,
        })
        .or_else(|| {
            obj.preserved
                .get("type")
                .and_then(serde_json::Value::as_str)
        });
    if let Some(s) = raw {
        let low = s.trim().to_ascii_lowercase().replace('_', "-");
        if low.contains("particular") || low.contains("particles-3d") {
            return Some(TrapcodeExtendedKind::Particular);
        }
        if (low.contains("trapcode") && low.contains("form")) || low == "form" {
            return Some(TrapcodeExtendedKind::Form);
        }
        if low.contains("plexus") {
            return Some(TrapcodeExtendedKind::Plexus);
        }
        if low.contains("3d-stroke")
            || low.contains("stroke")
            || (low.contains("trapcode") && low.contains("ribbon"))
            || low == "ribbon"
        {
            return Some(TrapcodeExtendedKind::Stroke);
        }
        if low.contains("trapcode")
            && (low.contains("lux")
                || low.contains("ies-light")
                || low.contains("studio-light")
                || low.contains("portal-light"))
            || low == "lux"
            || low == "studio-lights"
        {
            return Some(TrapcodeExtendedKind::Lux);
        }
    }
    // Zoidium `plugins/trapcode-suite/manifest.json` numeric object3d types:
    // 10 = Particular, 11 = Form, 12 = Plexus.
    let numeric_type = obj
        .preserved
        .get("type")
        .and_then(serde_json::Value::as_u64)
        .or_else(|| match &obj.kind {
            Object3DKind::Dummy { payload, .. } => {
                payload.get("type").and_then(serde_json::Value::as_u64)
            }
            _ => None,
        });
    match numeric_type {
        Some(10) => Some(TrapcodeExtendedKind::Particular),
        Some(11) => Some(TrapcodeExtendedKind::Form),
        Some(12) => Some(TrapcodeExtendedKind::Plexus),
        _ => None,
    }
}

#[allow(dead_code)]
pub(crate) fn detect_trapcode_kind(obj: &Object3D) -> Option<TrapcodeKind> {
    match detect_trapcode_extended_kind(obj)? {
        TrapcodeExtendedKind::Particular | TrapcodeExtendedKind::Lux => {
            Some(TrapcodeKind::Particular)
        }
        TrapcodeExtendedKind::Form => Some(TrapcodeKind::Form),
        TrapcodeExtendedKind::Plexus | TrapcodeExtendedKind::Stroke => Some(TrapcodeKind::Plexus),
    }
}

/// Deterministic 3D lattice hash matching Zoidium `form-grid.js` (`formHash3`).
pub(crate) fn form_hash3(ix: i32, iy: i32, iz: i32, seed: f32) -> f32 {
    let n = ix as f32 * 127.1 + iy as f32 * 311.7 + iz as f32 * 74.7 + seed * 19.19;
    (n.sin() * 43_758.547).fract().abs()
}

/// Quintic-smooth 3D value noise in `[-1.0, 1.0]` matching Zoidium `form-grid.js:smoothNoise`.
pub(crate) fn form_smooth_noise(x: f32, y: f32, z: f32, seed: f32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let zi = z.floor() as i32;
    let xf = x - xi as f32;
    let yf = y - yi as f32;
    let zf = z - zi as f32;
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = yf * yf * (3.0 - 2.0 * yf);
    let w = zf * zf * (3.0 - 2.0 * zf);

    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c000 = form_hash3(xi, yi, zi, seed);
    let c100 = form_hash3(xi + 1, yi, zi, seed);
    let c010 = form_hash3(xi, yi + 1, zi, seed);
    let c110 = form_hash3(xi + 1, yi + 1, zi, seed);
    let c001 = form_hash3(xi, yi, zi + 1, seed);
    let c101 = form_hash3(xi + 1, yi, zi + 1, seed);
    let c011 = form_hash3(xi, yi + 1, zi + 1, seed);
    let c111 = form_hash3(xi + 1, yi + 1, zi + 1, seed);

    let x00 = lerp(c000, c100, u);
    let x10 = lerp(c010, c110, u);
    let x01 = lerp(c001, c101, u);
    let x11 = lerp(c011, c111, u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w) * 2.0 - 1.0
}

/// Multi-octave 3D fBm matching Zoidium `form-grid.js:74-108`.
pub(crate) fn form_fbm(x: f32, y: f32, z: f32, octaves: u32, evolution: f32, seed: f32) -> f32 {
    let mut amp = 1.0_f32;
    let mut freq = 1.0_f32;
    let mut sum = 0.0_f32;
    let mut norm = 0.0_f32;
    let count = octaves.clamp(1, 6);
    for o in 0..count {
        let n = form_smooth_noise(
            x * freq + evolution * 0.45,
            y * freq + evolution * 0.35,
            z * freq + evolution * 0.25,
            seed + (o as f32) * 17.3,
        );
        sum += n * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 1.65;
    }
    if norm > 1e-6 { sum / norm } else { 0.0 }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_crossed_beam(
    vertices: &mut Vec<Vertex3D>,
    colors: &mut Vec<[f32; 4]>,
    indices: &mut Vec<u32>,
    a: Vec3,
    b: Vec3,
    half_width: f32,
    col_a: [f32; 4],
    col_b: [f32; 4],
) {
    let diff = b - a;
    let len2 = diff.length_squared();
    if len2 <= 1e-6 {
        return;
    }
    let dir = diff / len2.sqrt();
    let up = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let right = dir.cross(up).normalize_or_zero() * half_width;
    let ortho = dir.cross(right).normalize_or_zero() * half_width;
    for side_vec in [right, ortho] {
        let normal = dir.cross(side_vec).normalize_or_zero().to_array();
        let base_v = vertices.len() as u32;
        let corners = [a - side_vec, a + side_vec, b + side_vec, b - side_vec];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let vcols = [col_a, col_a, col_b, col_b];
        for ((c, uv), vc) in corners.into_iter().zip(uvs).zip(vcols) {
            vertices.push(Vertex3D::new(c.to_array(), normal, uv, 0));
            colors.push(vc);
        }
        indices.extend_from_slice(&[
            base_v,
            base_v + 1,
            base_v + 2,
            base_v,
            base_v + 2,
            base_v + 3,
        ]);
    }
}

/// Builds a swept tapered 3D Stroke / Ribbon tube along an animated 3D spline path
/// with parallel-transport Bishop framing and per-vertex luminous gradient colors.
#[allow(dead_code)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_trapcode_stroke_mesh(
    segments: u32,
    radial_segments: u32,
    radius: f32,
    thickness: f32,
    turns: f32,
    start_frac: f32,
    end_frac: f32,
    taper: bool,
    time: f32,
) -> MeshData {
    let segs = segments.clamp(8, 192);
    let rad_segs = radial_segments.clamp(4, 24);
    let r = radius.max(0.5);
    let base_tube = thickness.clamp(0.05, 8.0);
    let s0 = start_frac.clamp(0.0, 0.99);
    let s1 = end_frac.clamp(s0 + 0.01, 1.0);
    let turns_f = turns.max(0.25);

    let sample_pt = |u: f32| -> Vec3 {
        let ang = u * TAU * turns_f + time * 0.9;
        let swell = 0.75 + 0.25 * (u * TAU * 2.0 + time * 1.4).sin();
        Vec3::new(
            ang.cos() * r * swell,
            (u - 0.5) * r * 1.6 + (u * TAU + time).sin() * r * 0.15,
            ang.sin() * r * swell,
        )
    };

    let mut pts = Vec::with_capacity((segs + 1) as usize);
    let mut tangents = Vec::with_capacity((segs + 1) as usize);
    let du = 1e-3_f32;
    for i in 0..=segs {
        let f = i as f32 / segs as f32;
        let u = s0 + (s1 - s0) * f;
        pts.push(sample_pt(u));
        let prev = sample_pt(u - du);
        let next = sample_pt(u + du);
        tangents.push((next - prev).normalize_or_zero());
    }

    let t0 = tangents[0];
    let init_up = if t0.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let mut normal = t0.cross(init_up).normalize_or_zero();

    let mut vertices = Vec::with_capacity(((segs + 1) * (rad_segs + 1)) as usize);
    let mut colors = Vec::with_capacity(((segs + 1) * (rad_segs + 1)) as usize);
    let mut indices = Vec::with_capacity((segs * rad_segs * 6) as usize);

    for i in 0..=segs {
        let f = i as f32 / segs as f32;
        let t_curr = tangents[i as usize];
        if i > 0 {
            let t_prev = tangents[(i - 1) as usize];
            let axis = t_prev.cross(t_curr);
            let axis_len = axis.length();
            if axis_len > 1e-6 {
                let k = axis / axis_len;
                let angle = t_prev.dot(t_curr).clamp(-1.0, 1.0).acos();
                let (sa, ca) = angle.sin_cos();
                normal = normal * ca + k.cross(normal) * sa + k * k.dot(normal) * (1.0 - ca);
            }
            normal = (normal - t_curr * normal.dot(t_curr)).normalize_or_zero();
        }
        let binormal = t_curr.cross(normal).normalize_or_zero();
        let profile = if taper {
            (f * PI).sin().powf(0.45).max(0.08)
        } else {
            1.0
        };
        let tube_r = base_tube * profile;
        let lum = (0.55 + 0.45 * profile).clamp(0.4, 1.0);
        let vcol = [lum, lum, (lum * 1.05).min(1.0), 1.0];

        for j in 0..=rad_segs {
            let vf = j as f32 / rad_segs as f32;
            let v_ang = vf * TAU;
            let dir = (v_ang.cos() * normal + v_ang.sin() * binormal).normalize_or_zero();
            let pos = pts[i as usize] + dir * tube_r;
            vertices.push(Vertex3D::new(pos.to_array(), dir.to_array(), [f, vf], 0));
            colors.push(vcol);
        }
    }

    let stride = rad_segs + 1;
    for i in 0..segs {
        for j in 0..rad_segs {
            let a = i * stride + j;
            let b = (i + 1) * stride + j;
            let c = (i + 1) * stride + j + 1;
            let d = i * stride + j + 1;
            indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }

    MeshData::with_colors(vertices, indices, colors)
}

/// Builds a volumetric Lux / Studio Light beam cone + luminous core mesh with smooth
/// axial intensity falloff encoded in per-vertex RGBA colors.
#[allow(dead_code)]
pub(crate) fn build_trapcode_lux_mesh(
    length: f32,
    cone_angle_deg: f32,
    radial_segments: u32,
    core_radius: f32,
) -> MeshData {
    let len = length.max(1.0);
    let half_ang = (cone_angle_deg.clamp(4.0, 82.0) * 0.5).to_radians();
    let far_r = len * half_ang.tan();
    let segs = radial_segments.clamp(12, 48);
    let rings = 6u32;

    let mut vertices = Vec::new();
    let mut colors = Vec::new();
    let mut indices = Vec::new();

    // Inner bright beam + outer soft volumetric falloff shell.
    for (r_scale, alpha_scale) in [(0.48_f32, 0.85_f32), (1.0_f32, 0.42_f32)] {
        let base_v = vertices.len() as u32;
        for ri in 0..=rings {
            let t = ri as f32 / rings as f32;
            let y = -t * len;
            let rad = (core_radius * 0.25 + t * far_r) * r_scale;
            let falloff = (1.0 - t).powf(1.65) * alpha_scale;
            let vcol = [falloff, falloff, falloff, falloff];
            for si in 0..=segs {
                let sf = si as f32 / segs as f32;
                let ang = sf * TAU;
                let nx = ang.cos();
                let nz = ang.sin();
                let pos = [nx * rad, y, nz * rad];
                let normal = Vec3::new(nx, half_ang.sin(), nz)
                    .normalize_or_zero()
                    .to_array();
                vertices.push(Vertex3D::new(pos, normal, [sf, t], 0));
                colors.push(vcol);
            }
        }
        let stride = segs + 1;
        for ri in 0..rings {
            for si in 0..segs {
                let a = base_v + ri * stride + si;
                let b = base_v + (ri + 1) * stride + si;
                let c = base_v + (ri + 1) * stride + si + 1;
                let d = base_v + ri * stride + si + 1;
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
    }

    // Bright emitter bulb core at local origin.
    let bulb = build_octahedron(core_radius.clamp(0.2, 6.0), 1);
    let base_v = vertices.len() as u32;
    for v in &bulb.vertices {
        vertices.push(*v);
        colors.push([1.0, 1.0, 1.0, 0.95]);
    }
    for &idx in &bulb.indices {
        indices.push(base_v + idx);
    }

    MeshData::with_colors(vertices, indices, colors)
}

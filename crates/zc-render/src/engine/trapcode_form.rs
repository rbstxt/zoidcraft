use super::*;

/// Maximum total particles in one Form lattice (`form.js:maxPoints`).
pub(super) const FORM_MAX_POINTS: usize = 200_000;

/// Reference grid-count reduction: X/Y/Z have no small per-axis caps; an
/// oversized lattice is scaled uniformly until the total fits `FORM_MAX_POINTS`.
pub(super) fn form_grid_counts(x: u32, y: u32, z: u32) -> [u32; 3] {
    let mut cx = x.max(1);
    let mut cy = y.max(1);
    let mut cz = z.max(1);
    let total = |a: u32, b: u32, c: u32| (a as u128) * (b as u128) * (c as u128);
    let initial = total(cx, cy, cz);
    if initial > FORM_MAX_POINTS as u128 {
        let factor = ((FORM_MAX_POINTS as f64) / (initial as f64)).cbrt();
        cx = ((cx as f64 * factor).round() as u32).max(1);
        cy = ((cy as f64 * factor).round() as u32).max(1);
        cz = ((cz as f64 * factor).round() as u32).max(1);
        while total(cx, cy, cz) > FORM_MAX_POINTS as u128 {
            if cx >= cy && cx >= cz && cx > 1 {
                cx -= 1;
            } else if cy >= cz && cy > 1 {
                cy -= 1;
            } else if cz > 1 {
                cz -= 1;
            } else {
                break;
            }
        }
    }
    [cx, cy, cz]
}

#[allow(clippy::inconsistent_digit_grouping, clippy::excessive_precision)]
fn form_sample_rand(seed: f32) -> f32 {
    ((seed * 12.9898).sin() * 43_758.5453).abs() % 1.0
}

fn form_box_point(x: u32, y: u32, z: u32, counts: [u32; 3], size: [f32; 3]) -> Vec3 {
    let coord = |i: u32, count: u32, extent: f32| {
        if count > 1 {
            (i as f32 / (count - 1) as f32 - 0.5) * extent
        } else {
            0.0
        }
    };
    Vec3::new(
        coord(x, counts[0], size[0]),
        coord(y, counts[1], size[1]),
        coord(z, counts[2], size[2]),
    )
}

fn form_base_point(
    x: u32,
    y: u32,
    z: u32,
    counts: [u32; 3],
    size: [f32; 3],
    per_axis: bool,
    shape: u32,
) -> Vec3 {
    match shape {
        1 => {
            let idx = z * counts[0] * counts[1] + y * counts[0] + x;
            let total = counts[0] * counts[1] * counts[2];
            let phi = (1.0 - (2.0 * (idx as f32 + 0.5)) / total as f32).acos();
            let theta = PI * (1.0 + 5.0_f32.sqrt()) * idx as f32;
            let radius = (size[0] + size[1] + size[2]) / 6.0;
            let stretch = per_axis && (size[0] != size[1] || size[1] != size[2]);
            let rx = if stretch { size[0] * 0.5 } else { radius };
            let ry = if stretch { size[1] * 0.5 } else { radius };
            let rz = if stretch { size[2] * 0.5 } else { radius };
            let (sphi, cphi) = phi.sin_cos();
            let (stheta, ctheta) = theta.sin_cos();
            Vec3::new(sphi * ctheta * rx, cphi * ry, sphi * stheta * rz)
        }
        2 => {
            let u = if counts[0] > 1 {
                x as f32 / (counts[0] - 1) as f32
            } else {
                0.5
            };
            let v = if counts[1] > 1 {
                y as f32 / (counts[1] - 1) as f32
            } else {
                0.5
            };
            let w = if counts[2] > 1 {
                z as f32 / (counts[2] - 1) as f32
            } else {
                0.5
            };
            let phi = v * PI;
            let theta = u * TAU;
            let shell = 0.6 + 0.4 * w;
            let radius = ((size[0] + size[1] + size[2]) / 6.0) * shell;
            let stretch = per_axis && (size[0] != size[1] || size[1] != size[2]);
            let rx = if stretch {
                size[0] * 0.5 * shell
            } else {
                radius
            };
            let ry = if stretch {
                size[1] * 0.5 * shell
            } else {
                radius
            };
            let rz = if stretch {
                size[2] * 0.5 * shell
            } else {
                radius
            };
            let (sphi, cphi) = phi.sin_cos();
            let (stheta, ctheta) = theta.sin_cos();
            Vec3::new(sphi * ctheta * rx, cphi * ry, sphi * stheta * rz)
        }
        3 => {
            let angle = (x as f32 / counts[0] as f32) * TAU;
            let radius = (size[0] + size[2]) * 0.25;
            let stretch = per_axis && size[0] != size[2];
            let rx = if stretch { size[0] * 0.5 } else { radius };
            let rz = if stretch { size[2] * 0.5 } else { radius };
            let height = if counts[1] > 1 {
                (y as f32 / (counts[1] - 1) as f32 - 0.5) * size[1]
            } else {
                0.0
            };
            let (s, c) = angle.sin_cos();
            Vec3::new(c * rx, height, s * rz)
        }
        4 => {
            let angle = (y as f32 / counts[1] as f32) * TAU;
            let ring = if counts[0] > 1 {
                x as f32 / (counts[0] - 1) as f32
            } else {
                0.0
            };
            let radius = ((size[0] + size[1]) * 0.25) * ring;
            let stretch = per_axis && size[0] != size[1];
            let rx = if stretch {
                size[0] * 0.5 * ring
            } else {
                radius
            };
            let ry = if stretch {
                size[1] * 0.5 * ring
            } else {
                radius
            };
            let depth = if counts[2] > 1 {
                (z as f32 / (counts[2] - 1) as f32 - 0.5) * size[2]
            } else {
                0.0
            };
            let (s, c) = angle.sin_cos();
            Vec3::new(c * rx, s * ry, depth)
        }
        5 => {
            let p = form_box_point(x, y, 0, counts, size);
            Vec3::new(p.x, p.y, 0.0)
        }
        _ => form_box_point(x, y, z, counts, size),
    }
}

/// Optional decoded-asset inputs for Form model and text/mask base types.
#[derive(Clone, Copy)]
pub(super) struct FormAssetSource<'a> {
    pub project: Option<&'a Project>,
    pub model_asset: Option<&'a str>,
    pub model_scale: f32,
    pub mask_asset: Option<&'a str>,
}

impl Default for FormAssetSource<'_> {
    fn default() -> Self {
        Self {
            project: None,
            model_asset: None,
            model_scale: 100.0,
            mask_asset: None,
        }
    }
}

/// Cached static base lattice plus reusable deformed-position buffers.
#[derive(Default)]
pub(super) struct FormWorkspace {
    base_signature: Option<u64>,
    evaluation_signature: Option<u64>,
    base_positions: Vec<Vec3>,
    pub positions: Vec<Vec3>,
    pub intensities: Vec<f32>,
    pub(super) last_used: u64,
    rebuilds: usize,
    evaluations: usize,
}

#[derive(Clone, Copy)]
struct FormEvalConsts {
    nx: usize,
    ny: usize,
    nz: usize,
    seed_f: f32,
    f_scale: f32,
    evol: f32,
    twist_rad: f32,
    max_span: f32,
}

impl FormEvalConsts {
    fn new(counts: [u32; 3], params: FormDeformParams) -> Self {
        Self {
            nx: counts[0].max(1) as usize,
            ny: counts[1].max(1) as usize,
            nz: counts[2].max(1) as usize,
            seed_f: params.seed as f32 * 0.713,
            f_scale: (params.fractal_scale * 0.055).max(0.002),
            evol: params.time * 0.85,
            twist_rad: params.twist_deg.to_radians(),
            max_span: params.size[0]
                .max(params.size[1])
                .max(params.size[2])
                .max(1.0),
        }
    }
}

fn evaluate_form_point(
    point: &mut Vec3,
    idx: usize,
    params: FormDeformParams,
    constants: &FormEvalConsts,
) -> f32 {
    let iz = idx / (constants.nx * constants.ny);
    let fz = if constants.nz <= 1 {
        0.0
    } else {
        (iz as f32 / (constants.nz - 1) as f32) - 0.5
    };

    if params.disperse.abs() > 1e-5 {
        let r1 = form_hash3(idx as i32, 0, params.seed, constants.seed_f) - 0.5;
        let r2 = form_hash3(idx as i32, 1, params.seed, constants.seed_f) - 0.5;
        let r3 = form_hash3(idx as i32, 2, params.seed, constants.seed_f) - 0.5;
        *point += Vec3::new(r1, r2, r3) * params.disperse;
    }

    let mut disp_mag = 0.0_f32;
    if params.displace.abs() > 1e-5 {
        let nx0 = point.x * constants.f_scale;
        let ny0 = point.y * constants.f_scale;
        let nz0 = point.z * constants.f_scale;
        let dx = form_fbm(
            nx0,
            ny0,
            nz0,
            params.fractal_octaves,
            constants.evol,
            constants.seed_f,
        );
        let dy = form_fbm(
            nx0 + 31.7,
            ny0 + 17.3,
            nz0 + 11.1,
            params.fractal_octaves,
            constants.evol,
            constants.seed_f + 3.1,
        );
        let dz = form_fbm(
            nx0 + 57.3,
            ny0 + 43.7,
            nz0 + 23.9,
            params.fractal_octaves,
            constants.evol,
            constants.seed_f + 6.7,
        );
        disp_mag = (dx.abs() + dy.abs() + dz.abs()) / 3.0;
        *point += Vec3::new(dx, dy, dz) * params.displace;
    }

    if constants.twist_rad.abs() > 1e-5 {
        let ang = (point.y / constants.max_span) * constants.twist_rad;
        let (sa, ca) = ang.sin_cos();
        let tx = point.x * ca - point.z * sa;
        let tz = point.x * sa + point.z * ca;
        point.x = tx;
        point.z = tz;
    }

    if params.sphere_strength.abs() > 1e-5 && params.sphere_radius > 1e-4 {
        let dist = point.length();
        let sr = params.sphere_radius;
        let influence = if dist <= sr {
            1.0
        } else {
            (1.0 - (dist - sr) / (sr * 0.5).max(1e-4)).clamp(0.0, 1.0)
        };
        if influence > 0.0 {
            let dir = if dist > 1e-4 { *point / dist } else { Vec3::Y };
            *point += dir * (params.sphere_strength * influence * sr);
        }
    }

    let depth_shade = (0.72 + 0.28 * (fz + 0.5)).clamp(0.65, 1.0);
    let crest = (0.85 + 0.25 * disp_mag).clamp(0.75, 1.0);
    (depth_shade * crest).clamp(0.65, 1.0)
}

fn form_evaluation_signature(
    base_signature: Option<u64>,
    counts: [u32; 3],
    params: FormDeformParams,
) -> u64 {
    let mut h = fnv1a_hash64(b"trapcode_form_eval_v1");
    h = hash_u64(h, base_signature.unwrap_or(0));
    for count in counts {
        h = hash_u64(h, u64::from(count));
    }
    // Time only feeds fractal evolution. Folding it away when displacement is
    // off lets a truly static Form reuse its evaluation across frames.
    let effective_time = if params.displace.abs() > 1e-5 {
        params.time
    } else {
        0.0
    };
    for value in [
        params.size[0],
        params.size[1],
        params.size[2],
        params.displace,
        params.disperse,
        params.twist_deg,
        params.fractal_scale,
        params.sphere_strength,
        params.sphere_radius,
        effective_time,
    ] {
        h = hash_u64(h, u64::from(value.to_bits()));
    }
    h = hash_u64(h, u64::from(params.fractal_octaves));
    hash_u64(h, params.seed as u64)
}

impl FormWorkspace {
    /// Fills the static lattice only when its signature changes. Deformation and
    /// animation never invalidate the base grid by themselves.
    #[cfg(test)]
    pub fn ensure_base(
        &mut self,
        signature: u64,
        counts: [u32; 3],
        size: [f32; 3],
        per_axis: bool,
        shape: u32,
    ) {
        self.ensure_base_with_assets(
            signature,
            counts,
            size,
            per_axis,
            shape,
            FormAssetSource::default(),
        );
    }

    /// Fills the static lattice, sampling a 3D model or mask image for reference
    /// base types 6 and 7 when the corresponding asset is available.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_base_with_assets(
        &mut self,
        signature: u64,
        counts: [u32; 3],
        size: [f32; 3],
        per_axis: bool,
        shape: u32,
        assets: FormAssetSource<'_>,
    ) {
        if self.base_signature == Some(signature)
            && self.base_positions.len()
                == counts[0] as usize * counts[1] as usize * counts[2] as usize
        {
            return;
        }
        let total = counts[0] as usize * counts[1] as usize * counts[2] as usize;
        self.base_positions.clear();
        self.base_positions.reserve(total);
        if shape == 6 {
            let vertices = assets.project.and_then(|project| {
                assets
                    .model_asset
                    .filter(|id| !id.is_empty())
                    .and_then(|id| load_trapcode_geometry_positions(project, id))
            });
            if let Some(vertices) = vertices.filter(|v| !v.is_empty()) {
                let scale = assets.model_scale / 100.0;
                for i in 0..total {
                    let vi = (i * 7) % vertices.len();
                    self.base_positions.push(vertices[vi] * scale);
                }
            } else {
                for i in 0..total {
                    let f = i as f32;
                    self.base_positions.push(Vec3::new(
                        (form_sample_rand(f * 3.0) - 0.5) * size[0],
                        (form_sample_rand(f * 3.0 + 1.0) - 0.5) * size[1],
                        (form_sample_rand(f * 3.0 + 2.0) - 0.5) * size[2],
                    ));
                }
            }
        } else if shape == 7 {
            let sample = assets.project.and_then(|project| {
                assets
                    .mask_asset
                    .filter(|id| !id.is_empty())
                    .and_then(|id| decode_trapcode_image_sample(project, id, 256))
            });
            if let Some(sample) = sample {
                self.base_positions
                    .extend(sample_trapcode_image_positions(total, size, &sample));
                self.base_positions.resize(total, Vec3::ZERO);
            } else {
                for i in 0..total {
                    let f = i as f32;
                    self.base_positions.push(Vec3::new(
                        (form_sample_rand(f * 3.0) - 0.5) * size[0],
                        (form_sample_rand(f * 3.0 + 1.0) - 0.5) * size[1],
                        0.0,
                    ));
                }
            }
        } else {
            for z in 0..counts[2] {
                for y in 0..counts[1] {
                    for x in 0..counts[0] {
                        self.base_positions
                            .push(form_base_point(x, y, z, counts, size, per_axis, shape));
                    }
                }
            }
        }
        self.base_signature = Some(signature);
        self.rebuilds += 1;
    }

    /// Applies the animated disperse/fractal/twist/spherical deformation into
    /// reusable buffers. The base lattice itself is not rebuilt here.
    pub fn evaluate_positions(&mut self, counts: [u32; 3], params: FormDeformParams) {
        let evaluation_signature = form_evaluation_signature(self.base_signature, counts, params);
        if self.evaluation_signature == Some(evaluation_signature)
            && self.positions.len() == self.base_positions.len()
            && self.intensities.len() == self.base_positions.len()
        {
            return;
        }
        if self.positions.len() != self.base_positions.len() {
            self.positions.resize(self.base_positions.len(), Vec3::ZERO);
        }
        if self.intensities.len() != self.base_positions.len() {
            self.intensities.resize(self.base_positions.len(), 1.0);
        }
        self.positions.copy_from_slice(&self.base_positions);

        let constants = FormEvalConsts::new(counts, params);
        let len = self.positions.len();
        #[cfg(target_arch = "wasm32")]
        let parallel = false;
        #[cfg(not(target_arch = "wasm32"))]
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8);
        #[cfg(not(target_arch = "wasm32"))]
        let parallel = len >= 2048 && workers > 1;
        #[cfg(not(target_arch = "wasm32"))]
        {
            if parallel {
                let chunk_len = len.div_ceil(workers);
                let constants_ref = &constants;
                std::thread::scope(|scope| {
                    let mut position_chunks = self.positions.chunks_mut(chunk_len);
                    let mut intensity_chunks = self.intensities.chunks_mut(chunk_len);
                    let mut start = 0usize;
                    while let (Some(position_chunk), Some(intensity_chunk)) =
                        (position_chunks.next(), intensity_chunks.next())
                    {
                        let chunk_start = start;
                        start += chunk_len;
                        scope.spawn(move || {
                            for (local, (point, intensity)) in position_chunk
                                .iter_mut()
                                .zip(intensity_chunk.iter_mut())
                                .enumerate()
                            {
                                *intensity = evaluate_form_point(
                                    point,
                                    chunk_start + local,
                                    params,
                                    constants_ref,
                                );
                            }
                        });
                    }
                });
            }
        }
        if !parallel {
            for (idx, point) in self.positions.iter_mut().enumerate() {
                self.intensities[idx] = evaluate_form_point(point, idx, params, &constants);
            }
        }
        self.evaluation_signature = Some(evaluation_signature);
        self.evaluations += 1;
    }

    #[cfg(test)]
    pub fn base_rebuilds(&self) -> usize {
        self.rebuilds
    }

    #[cfg(test)]
    pub fn base_point(&self, index: usize) -> Vec3 {
        self.base_positions[index]
    }

    #[cfg(test)]
    pub fn evaluation_runs(&self) -> usize {
        self.evaluations
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FormDeformParams {
    pub size: [f32; 3],
    pub displace: f32,
    pub disperse: f32,
    pub twist_deg: f32,
    pub fractal_scale: f32,
    pub fractal_octaves: u32,
    pub sphere_strength: f32,
    pub sphere_radius: f32,
    pub time: f32,
    pub seed: i32,
}

/// Builds only the optional lattice strings; particles themselves are rendered
/// through the instanced point-sprite pass rather than expanded mesh nodes.
pub(super) fn build_form_strings_mesh(
    positions: &[Vec3],
    intensities: &[f32],
    counts: [u32; 3],
    particle_size: f32,
) -> MeshData {
    let nx = counts[0].max(1);
    let ny = counts[1].max(1);
    let nz = counts[2].max(1);
    let total = nx as usize * ny as usize * nz as usize;
    if positions.len() != total || intensities.len() != total || total < 2 {
        return MeshData::empty();
    }
    let mut vertices = Vec::new();
    let mut colors = Vec::new();
    let mut indices = Vec::new();
    let string_w = (particle_size * 0.55 * 0.22).clamp(0.03, 0.4);
    let id = |x: u32, y: u32, z: u32| (z * nx * ny + y * nx + x) as usize;
    for iz in 0..nz {
        for iy in 0..ny {
            for ix in 0..nx {
                let a_idx = id(ix, iy, iz);
                let pa = positions[a_idx];
                let la = intensities[a_idx];
                let ca = [la * 0.85, la * 0.85, (la * 0.9).min(1.0), 0.85];
                if ix + 1 < nx {
                    let b_idx = id(ix + 1, iy, iz);
                    let lb = intensities[b_idx];
                    push_crossed_beam(
                        &mut vertices,
                        &mut colors,
                        &mut indices,
                        pa,
                        positions[b_idx],
                        string_w,
                        ca,
                        [lb, lb, (lb * 1.04).min(1.0), 1.0],
                    );
                }
                if iy + 1 < ny {
                    let b_idx = id(ix, iy + 1, iz);
                    let lb = intensities[b_idx];
                    push_crossed_beam(
                        &mut vertices,
                        &mut colors,
                        &mut indices,
                        pa,
                        positions[b_idx],
                        string_w,
                        ca,
                        [lb, lb, (lb * 1.04).min(1.0), 1.0],
                    );
                }
            }
        }
    }
    MeshData::with_colors(vertices, indices, colors)
}

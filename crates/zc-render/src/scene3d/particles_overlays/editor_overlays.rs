use super::*;

pub(crate) fn build_editor_grid_and_axes() -> Vec<LineVertex> {
    // Exact Zoidium 3D editor grid: THREE.GridHelper(200, 10, 0xcccccc, 0x333333).
    let mut verts = Vec::with_capacity(11 * 4);
    let half = 100.0_f32;
    let center_color = [0.8, 0.8, 0.8, 1.0]; // #cccccc
    let grid_color = [0.2, 0.2, 0.2, 1.0]; // #333333

    for i in -5..=5 {
        let k = (i as f32) * 20.0;
        let color = if i == 0 { center_color } else { grid_color };
        // Line parallel to X
        verts.push(LineVertex {
            position: [-half, 0.0, k],
            color,
        });
        verts.push(LineVertex {
            position: [half, 0.0, k],
            color,
        });
        // Line parallel to Z
        verts.push(LineVertex {
            position: [k, 0.0, -half],
            color,
        });
        verts.push(LineVertex {
            position: [k, 0.0, half],
            color,
        });
    }

    verts
}

pub(crate) fn push_line_seg(out: &mut Vec<LineVertex>, a: [f32; 3], b: [f32; 3], color: [f32; 4]) {
    out.push(LineVertex { position: a, color });
    out.push(LineVertex { position: b, color });
}

pub(crate) fn push_octahedron_wireframe(
    out: &mut Vec<LineVertex>,
    center: [f32; 3],
    r: f32,
    top_c: [f32; 4],
    bot_c: [f32; 4],
) {
    let px = [center[0] + r, center[1], center[2]];
    let nx = [center[0] - r, center[1], center[2]];
    let py = [center[0], center[1] + r, center[2]];
    let ny = [center[0], center[1] - r, center[2]];
    let pz = [center[0], center[1], center[2] + r];
    let nz = [center[0], center[1], center[2] - r];

    // Equator
    push_line_seg(out, px, pz, top_c);
    push_line_seg(out, pz, nx, top_c);
    push_line_seg(out, nx, nz, top_c);
    push_line_seg(out, nz, px, top_c);
    // Upper pyramid
    push_line_seg(out, py, px, top_c);
    push_line_seg(out, py, nx, top_c);
    push_line_seg(out, py, pz, top_c);
    push_line_seg(out, py, nz, top_c);
    // Lower pyramid
    push_line_seg(out, ny, px, bot_c);
    push_line_seg(out, ny, nx, bot_c);
    push_line_seg(out, ny, pz, bot_c);
    push_line_seg(out, ny, nz, bot_c);
}

/// Builds Zoidium / Three.js `CameraHelper`-style frustum wireframe lines in world space.
///
/// Pass `fov_deg > 0.0` for a perspective camera (vertical FOV in degrees) or `fov_deg <= 0.0`
/// for an orthographic camera box. `world` is the column-major object-to-world matrix.
pub fn build_camera_helper_lines(
    fov_deg: f32,
    aspect: f32,
    near: f32,
    far: f32,
    world: [[f32; 4]; 4],
) -> Vec<LineVertex> {
    let aspect = aspect.clamp(0.1, 10.0);
    let near_d = near.clamp(0.5, 20.0);
    // Clamp visual far distance so default far=5000 frustums stay readable over the 200x200 grid.
    let far_d = far.clamp(near_d + 4.0, 50.0);

    let (nh, nw, fh, fw) = if fov_deg > 0.0 {
        let half_tan = (fov_deg.clamp(1.0, 175.0) * 0.5).to_radians().tan();
        let nh = near_d * half_tan;
        let nw = nh * aspect;
        let fh = far_d * half_tan;
        let fw = fh * aspect;
        (nh, nw, fh, fw)
    } else {
        let h = 10.0_f32;
        let w = h * aspect;
        (h, w, h, w)
    };

    let xf = |p: [f32; 3]| mat4_transform_point(world, p);

    let origin = xf([0.0, 0.0, 0.0]);
    let n_bl = xf([-nw, -nh, -near_d]);
    let n_br = xf([nw, -nh, -near_d]);
    let n_tr = xf([nw, nh, -near_d]);
    let n_tl = xf([-nw, nh, -near_d]);

    let f_bl = xf([-fw, -fh, -far_d]);
    let f_br = xf([fw, -fh, -far_d]);
    let f_tr = xf([fw, fh, -far_d]);
    let f_tl = xf([-fw, fh, -far_d]);

    let u_l = xf([-fw * 0.35, fh * 1.08, -far_d]);
    let u_r = xf([fw * 0.35, fh * 1.08, -far_d]);
    let u_top = xf([0.0, fh * 1.38, -far_d]);
    let f_center = xf([0.0, 0.0, -far_d]);

    let frustum_color = [1.0, 0.667, 0.0, 1.0]; // #ffaa00
    let cone_color = [0.902, 0.722, 0.0, 1.0]; // #e6b800
    let up_color = [0.0, 0.667, 1.0, 1.0]; // #00aaff

    let mut verts = Vec::with_capacity(40);

    // Near plane rectangle
    push_line_seg(&mut verts, n_bl, n_br, frustum_color);
    push_line_seg(&mut verts, n_br, n_tr, frustum_color);
    push_line_seg(&mut verts, n_tr, n_tl, frustum_color);
    push_line_seg(&mut verts, n_tl, n_bl, frustum_color);

    // Far plane rectangle
    push_line_seg(&mut verts, f_bl, f_br, frustum_color);
    push_line_seg(&mut verts, f_br, f_tr, frustum_color);
    push_line_seg(&mut verts, f_tr, f_tl, frustum_color);
    push_line_seg(&mut verts, f_tl, f_bl, frustum_color);

    // Frustum side edges
    push_line_seg(&mut verts, n_bl, f_bl, frustum_color);
    push_line_seg(&mut verts, n_br, f_br, frustum_color);
    push_line_seg(&mut verts, n_tr, f_tr, frustum_color);
    push_line_seg(&mut verts, n_tl, f_tl, frustum_color);

    // Cone edges from camera eye to near corners
    push_line_seg(&mut verts, origin, n_bl, cone_color);
    push_line_seg(&mut verts, origin, n_br, cone_color);
    push_line_seg(&mut verts, origin, n_tr, cone_color);
    push_line_seg(&mut verts, origin, n_tl, cone_color);

    // Up-direction indicator triangle
    push_line_seg(&mut verts, u_l, u_r, up_color);
    push_line_seg(&mut verts, u_r, u_top, up_color);
    push_line_seg(&mut verts, u_top, u_l, up_color);

    // Center view axis ray
    push_line_seg(&mut verts, origin, f_center, cone_color);

    verts
}

/// Builds Zoidium / Three.js `LightHelper`-style wireframe lines in world space.
pub fn build_light_helper_lines(
    kind: LightKind,
    position: [f32; 3],
    target: [f32; 3],
    angle_deg: f32,
    color: [f32; 3],
    ground_color: [f32; 3],
) -> Vec<LineVertex> {
    let mut verts = Vec::new();
    let visible_color = {
        let lum = 0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2];
        if lum < 0.15 {
            [1.0, 0.85, 0.25, 1.0]
        } else {
            [
                color[0].clamp(0.0, 1.0),
                color[1].clamp(0.0, 1.0),
                color[2].clamp(0.0, 1.0),
                1.0,
            ]
        }
    };

    let add_pt = |a: [f32; 3], b: [f32; 3], s: f32| -> [f32; 3] {
        [a[0] + b[0] * s, a[1] + b[1] * s, a[2] + b[2] * s]
    };

    let build_basis = |dir: [f32; 3]| -> ([f32; 3], [f32; 3]) {
        let up_ref = if dir[1].abs() > 0.98 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = vec3_normalize(vec3_cross(dir, up_ref));
        let up = vec3_normalize(vec3_cross(right, dir));
        (right, up)
    };

    match kind {
        LightKind::Spot => {
            let delta = [
                target[0] - position[0],
                target[1] - position[1],
                target[2] - position[2],
            ];
            let raw_dist = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
            let dir = vec3_normalize(delta);
            let cone_len = if raw_dist > 1e-3 {
                raw_dist.clamp(10.0, 60.0)
            } else {
                25.0
            };
            let cone_radius = cone_len * angle_deg.clamp(1.0, 85.0).to_radians().tan();
            let (right, up) = build_basis(dir);
            let base_center = add_pt(position, dir, cone_len);

            push_octahedron_wireframe(&mut verts, position, 1.8, visible_color, visible_color);
            push_line_seg(&mut verts, position, base_center, [1.0, 0.85, 0.25, 0.8]);

            let segs = 24usize;
            for i in 0..segs {
                let a0 = (i as f32) / (segs as f32) * (2.0 * PI);
                let a1 = ((i + 1) as f32) / (segs as f32) * (2.0 * PI);
                let p0 = add_pt(
                    add_pt(base_center, right, cone_radius * a0.cos()),
                    up,
                    cone_radius * a0.sin(),
                );
                let p1 = add_pt(
                    add_pt(base_center, right, cone_radius * a1.cos()),
                    up,
                    cone_radius * a1.sin(),
                );
                push_line_seg(&mut verts, p0, p1, visible_color);
                if i % 3 == 0 {
                    push_line_seg(&mut verts, position, p0, visible_color);
                }
            }
        }
        LightKind::Point => {
            let r = 3.5_f32;
            push_octahedron_wireframe(&mut verts, position, r, visible_color, visible_color);
            let ray = r * 1.85;
            for axis in [
                [1.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ] {
                let p0 = add_pt(position, axis, r * 1.15);
                let p1 = add_pt(position, axis, ray);
                push_line_seg(&mut verts, p0, p1, visible_color);
            }
        }
        LightKind::Directional => {
            let delta = [
                target[0] - position[0],
                target[1] - position[1],
                target[2] - position[2],
            ];
            let raw_dist = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
            let dir = vec3_normalize(delta);
            let (right, up) = build_basis(dir);
            let half = 5.0_f32;
            let ray_len = if raw_dist > 1e-3 {
                raw_dist.clamp(12.0, 50.0)
            } else {
                25.0
            };

            let c0 = add_pt(add_pt(position, right, -half), up, -half);
            let c1 = add_pt(add_pt(position, right, half), up, -half);
            let c2 = add_pt(add_pt(position, right, half), up, half);
            let c3 = add_pt(add_pt(position, right, -half), up, half);

            push_line_seg(&mut verts, c0, c1, visible_color);
            push_line_seg(&mut verts, c1, c2, visible_color);
            push_line_seg(&mut verts, c2, c3, visible_color);
            push_line_seg(&mut verts, c3, c0, visible_color);

            for corner in [c0, c1, c2, c3] {
                push_line_seg(
                    &mut verts,
                    corner,
                    add_pt(corner, dir, ray_len),
                    visible_color,
                );
            }
            push_line_seg(
                &mut verts,
                position,
                add_pt(position, dir, ray_len),
                [1.0, 0.85, 0.25, 0.9],
            );
        }
        LightKind::Hemisphere => {
            let bot_color = {
                let lum =
                    0.2126 * ground_color[0] + 0.7152 * ground_color[1] + 0.0722 * ground_color[2];
                if lum < 0.15 {
                    [0.55, 0.55, 0.6, 1.0]
                } else {
                    [
                        ground_color[0].clamp(0.0, 1.0),
                        ground_color[1].clamp(0.0, 1.0),
                        ground_color[2].clamp(0.0, 1.0),
                        1.0,
                    ]
                }
            };
            push_octahedron_wireframe(&mut verts, position, 5.0, visible_color, bot_color);
        }
        LightKind::Ambient => {
            push_octahedron_wireframe(&mut verts, position, 4.0, visible_color, visible_color);
        }
    }

    verts
}

pub(crate) fn build_aabb_wireframe(min: [f32; 3], max: [f32; 3]) -> Vec<LineVertex> {
    let c = [1.0, 0.78, 0.2, 0.95];
    // Slightly inflate the AABB around its center to avoid Z-fighting with coplanar box faces.
    let center = [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ];
    let half = [
        (0.5 * (max[0] - min[0])).max(1e-4) * 1.002,
        (0.5 * (max[1] - min[1])).max(1e-4) * 1.002,
        (0.5 * (max[2] - min[2])).max(1e-4) * 1.002,
    ];
    let min = [
        center[0] - half[0],
        center[1] - half[1],
        center[2] - half[2],
    ];
    let max = [
        center[0] + half[0],
        center[1] + half[1],
        center[2] + half[2],
    ];
    let p = [
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    let mut verts = Vec::with_capacity(edges.len() * 2);
    for (a, b) in edges {
        verts.push(LineVertex {
            position: p[a],
            color: c,
        });
        verts.push(LineVertex {
            position: p[b],
            color: c,
        });
    }
    verts
}

/// Builds a centered unit box mesh (`[-0.5, +0.5]^3`) with outward normals and UVs.
pub fn create_unit_box_mesh(ctx: &GpuContext) -> GpuMesh {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        // +Z front
        (
            [0.0, 0.0, 1.0],
            [
                [-0.5, -0.5, 0.5],
                [0.5, -0.5, 0.5],
                [0.5, 0.5, 0.5],
                [-0.5, 0.5, 0.5],
            ],
        ),
        // -Z back
        (
            [0.0, 0.0, -1.0],
            [
                [0.5, -0.5, -0.5],
                [-0.5, -0.5, -0.5],
                [-0.5, 0.5, -0.5],
                [0.5, 0.5, -0.5],
            ],
        ),
        // +X right
        (
            [1.0, 0.0, 0.0],
            [
                [0.5, -0.5, 0.5],
                [0.5, -0.5, -0.5],
                [0.5, 0.5, -0.5],
                [0.5, 0.5, 0.5],
            ],
        ),
        // -X left
        (
            [-1.0, 0.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [-0.5, -0.5, 0.5],
                [-0.5, 0.5, 0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        // +Y top
        (
            [0.0, 1.0, 0.0],
            [
                [-0.5, 0.5, 0.5],
                [0.5, 0.5, 0.5],
                [0.5, 0.5, -0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        // -Y bottom
        (
            [0.0, -1.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, -0.5],
                [0.5, -0.5, 0.5],
                [-0.5, -0.5, 0.5],
            ],
        ),
    ];
    // OpenGL bottom-up UVs (v=0 bottom, v=1 top), unified with zc-scene meshes.
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);

    for (face_idx, (normal, corners)) in faces.iter().enumerate() {
        let base = (face_idx * 4) as u32;
        for (corner, uv) in corners.iter().zip(uvs.iter()) {
            vertices.push(MeshVertex {
                position: *corner,
                normal: *normal,
                uv: *uv,
                material_slot: 0,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    GpuMesh::from_slices(ctx, &vertices, &indices, Some("zc-render unit box"))
}

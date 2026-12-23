use super::*;

pub(super) fn set_slot(mesh: &mut MeshData, slot: u32) {
    for v in &mut mesh.vertices {
        v.material_slot = slot;
    }
}

pub(super) fn add_box_part(
    dst: &mut MeshData,
    size: Vec3,
    translation: Vec3,
    rot_xyz: Vec3,
    slot: u32,
) {
    let mut part = build_box(size.x, size.y, size.z);
    set_slot(&mut part, slot);
    let m = Mat4::from_translation(translation)
        * Mat4::from_rotation_x(rot_xyz.x)
        * Mat4::from_rotation_y(rot_xyz.y)
        * Mat4::from_rotation_z(rot_xyz.z);
    part.apply_matrix(m);
    dst.merge(&part);
}

pub(super) fn add_cyl_part(
    dst: &mut MeshData,
    radii: (f32, f32),
    height: f32,
    segs: u32,
    translation: Vec3,
    rot_xyz: Vec3,
    slot: u32,
) {
    let mut part = build_cylinder(radii.0, radii.1, height, segs, false);
    set_slot(&mut part, slot);
    let m = Mat4::from_translation(translation)
        * Mat4::from_rotation_x(rot_xyz.x)
        * Mat4::from_rotation_y(rot_xyz.y)
        * Mat4::from_rotation_z(rot_xyz.z);
    part.apply_matrix(m);
    dst.merge(&part);
}

/// Builds a detailed stylized procedural rifle silhouette (CM3 preset model 1).
pub(super) fn build_rifle_preset() -> MeshData {
    let mut mesh = MeshData::empty();

    // 1. Main receiver body & upper Picatinny rail
    add_box_part(
        &mut mesh,
        Vec3::new(14.0, 3.2, 2.2),
        Vec3::new(0.0, 0.4, 0.0),
        Vec3::ZERO,
        0,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(13.0, 0.5, 1.3),
        Vec3::new(0.2, 2.2, 0.0),
        Vec3::ZERO,
        1,
    );
    // Lower receiver / magazine well
    add_box_part(
        &mut mesh,
        Vec3::new(10.0, 2.0, 2.0),
        Vec3::new(-0.5, -1.5, 0.0),
        Vec3::ZERO,
        0,
    );

    // 2. Forend / handguard (octagonal-ish upper & lower shrouds)
    add_box_part(
        &mut mesh,
        Vec3::new(13.0, 2.5, 2.0),
        Vec3::new(13.5, 0.5, 0.0),
        Vec3::ZERO,
        0,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(12.2, 0.45, 1.2),
        Vec3::new(13.5, 1.9, 0.0),
        Vec3::ZERO,
        1,
    );

    // 3. Long cylindrical barrel + gas block + muzzle brake (aligned along +X via -90 deg Z)
    add_cyl_part(
        &mut mesh,
        (0.52, 0.56),
        19.0,
        14,
        Vec3::new(22.0, 0.75, 0.0),
        Vec3::new(0.0, 0.0, -FRAC_PI_2),
        1,
    );
    // Gas tube above barrel
    add_cyl_part(
        &mut mesh,
        (0.22, 0.22),
        11.0,
        10,
        Vec3::new(18.0, 1.45, 0.0),
        Vec3::new(0.0, 0.0, -FRAC_PI_2),
        1,
    );
    // Muzzle brake / flash hider collar
    add_cyl_part(
        &mut mesh,
        (0.82, 0.72),
        2.6,
        12,
        Vec3::new(32.3, 0.75, 0.0),
        Vec3::new(0.0, 0.0, -FRAC_PI_2),
        1,
    );

    // 4. Shoulder stock + angled lower comb + buttplate pad
    add_box_part(
        &mut mesh,
        Vec3::new(13.5, 2.2, 1.8),
        Vec3::new(-13.2, -0.2, 0.0),
        Vec3::new(0.0, 0.0, 0.06),
        2,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(12.0, 2.8, 1.6),
        Vec3::new(-14.2, -2.1, 0.0),
        Vec3::new(0.0, 0.0, 0.18),
        2,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(1.2, 6.2, 1.9),
        Vec3::new(-20.2, -1.7, 0.0),
        Vec3::ZERO,
        1,
    );

    // 5. Angled pistol grip
    add_box_part(
        &mut mesh,
        Vec3::new(2.2, 6.4, 1.7),
        Vec3::new(-5.4, -5.0, 0.0),
        Vec3::new(0.0, 0.0, -0.32),
        2,
    );

    // 6. Curved two-segment box magazine
    add_box_part(
        &mut mesh,
        Vec3::new(3.2, 5.2, 1.6),
        Vec3::new(3.2, -4.6, 0.0),
        Vec3::new(0.0, 0.0, 0.14),
        1,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(3.0, 4.4, 1.55),
        Vec3::new(4.1, -8.8, 0.0),
        Vec3::new(0.0, 0.0, 0.28),
        1,
    );

    // 7. Trigger guard + trigger blade
    add_box_part(
        &mut mesh,
        Vec3::new(4.2, 0.4, 0.9),
        Vec3::new(-1.8, -4.2, 0.0),
        Vec3::ZERO,
        1,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(0.5, 1.5, 0.4),
        Vec3::new(-2.2, -3.1, 0.0),
        Vec3::new(0.0, 0.0, -0.22),
        1,
    );

    // 8. Sights & compact optic scope on rail
    add_box_part(
        &mut mesh,
        Vec3::new(1.2, 1.6, 1.0),
        Vec3::new(-5.0, 3.1, 0.0),
        Vec3::ZERO,
        1,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(0.9, 2.2, 0.8),
        Vec3::new(24.5, 2.1, 0.0),
        Vec3::ZERO,
        1,
    );
    // Scope mounts + optic tube
    add_box_part(
        &mut mesh,
        Vec3::new(1.0, 1.3, 1.1),
        Vec3::new(-1.0, 3.0, 0.0),
        Vec3::ZERO,
        1,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(1.0, 1.3, 1.1),
        Vec3::new(3.6, 3.0, 0.0),
        Vec3::ZERO,
        1,
    );
    add_cyl_part(
        &mut mesh,
        (1.1, 0.95),
        8.6,
        14,
        Vec3::new(1.4, 4.2, 0.0),
        Vec3::new(0.0, 0.0, -FRAC_PI_2),
        1,
    );

    mesh.center_at_origin();
    mesh
}

/// Builds a detailed Mystery Box chest (CM3 preset model 2) with base trim bands and an
/// articulated lid rotated by `lid_rotation_rad` around the back top hinge edge.
pub(super) fn build_mystery_box_preset(lid_rotation_rad: f32) -> MeshData {
    let mut mesh = MeshData::empty();

    let w = 24.0_f32;
    let base_h = 10.0_f32;
    let d = 12.0_f32;
    let split_y = 2.0_f32; // Hinge Y height
    let base_center_y = split_y - base_h * 0.5;
    let hinge = Vec3::new(0.0, split_y, -d * 0.5);

    // 1. Chest base walls (hollow rim look via 4 walls + floor so interior is visible when open)
    let wall_t = 1.2_f32;
    // Floor
    add_box_part(
        &mut mesh,
        Vec3::new(w, wall_t, d),
        Vec3::new(0.0, split_y - base_h + wall_t * 0.5, 0.0),
        Vec3::ZERO,
        0,
    );
    // Front & back walls
    add_box_part(
        &mut mesh,
        Vec3::new(w, base_h, wall_t),
        Vec3::new(0.0, base_center_y, d * 0.5 - wall_t * 0.5),
        Vec3::ZERO,
        0,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(w, base_h, wall_t),
        Vec3::new(0.0, base_center_y, -d * 0.5 + wall_t * 0.5),
        Vec3::ZERO,
        0,
    );
    // Left & right walls
    add_box_part(
        &mut mesh,
        Vec3::new(wall_t, base_h, d - 2.0 * wall_t),
        Vec3::new(-w * 0.5 + wall_t * 0.5, base_center_y, 0.0),
        Vec3::ZERO,
        0,
    );
    add_box_part(
        &mut mesh,
        Vec3::new(wall_t, base_h, d - 2.0 * wall_t),
        Vec3::new(w * 0.5 - wall_t * 0.5, base_center_y, 0.0),
        Vec3::ZERO,
        0,
    );
    // Interior glowing bed pad (slot 2)
    add_box_part(
        &mut mesh,
        Vec3::new(w - 2.6, 0.8, d - 2.6),
        Vec3::new(0.0, split_y - base_h + wall_t + 0.4, 0.0),
        Vec3::ZERO,
        2,
    );

    // 2. Metal corner brackets, horizontal trim bands & front lock plate (slot 1)
    for sx in [-1.0_f32, 1.0_f32] {
        for sz in [-1.0_f32, 1.0_f32] {
            add_box_part(
                &mut mesh,
                Vec3::new(1.4, base_h + 0.3, 1.4),
                Vec3::new(sx * (w * 0.5 - 0.3), base_center_y, sz * (d * 0.5 - 0.3)),
                Vec3::ZERO,
                1,
            );
        }
    }
    // Lower & upper perimeter metal bands on front/back
    for band_y in [split_y - base_h + 1.1, split_y - 0.7] {
        add_box_part(
            &mut mesh,
            Vec3::new(w + 0.5, 1.0, 0.5),
            Vec3::new(0.0, band_y, d * 0.5 + 0.1),
            Vec3::ZERO,
            1,
        );
        add_box_part(
            &mut mesh,
            Vec3::new(w + 0.5, 1.0, 0.5),
            Vec3::new(0.0, band_y, -d * 0.5 - 0.1),
            Vec3::ZERO,
            1,
        );
    }
    // Front lock escutcheon plate
    add_box_part(
        &mut mesh,
        Vec3::new(3.4, 3.2, 0.7),
        Vec3::new(0.0, split_y - 1.8, d * 0.5 + 0.25),
        Vec3::ZERO,
        1,
    );
    // Rear hinge barrels
    for hx in [-7.0_f32, 7.0_f32] {
        add_cyl_part(
            &mut mesh,
            (0.55, 0.55),
            2.6,
            10,
            Vec3::new(hx, split_y, -d * 0.5 - 0.2),
            Vec3::new(0.0, 0.0, FRAC_PI_2),
            1,
        );
    }

    // 3. Articulated hinged lid (built closed, then rotated around back hinge edge)
    let mut lid = MeshData::empty();
    let lid_w = w + 0.4;
    let lid_d = d + 0.4;
    // Lower lid rim
    add_box_part(
        &mut lid,
        Vec3::new(lid_w, 2.2, lid_d),
        Vec3::new(0.0, split_y + 1.1, 0.0),
        Vec3::ZERO,
        0,
    );
    // Stepped arched upper crown
    add_box_part(
        &mut lid,
        Vec3::new(lid_w - 0.6, 1.8, lid_d - 2.2),
        Vec3::new(0.0, split_y + 3.0, 0.0),
        Vec3::ZERO,
        0,
    );
    add_box_part(
        &mut lid,
        Vec3::new(lid_w - 1.2, 1.2, lid_d - 4.8),
        Vec3::new(0.0, split_y + 4.4, 0.0),
        Vec3::ZERO,
        0,
    );
    // Metal straps over lid crown (left, center-left, center-right, right)
    for sx in [-w * 0.48, -w * 0.22, w * 0.22, w * 0.48] {
        add_box_part(
            &mut lid,
            Vec3::new(1.1, 2.4, lid_d + 0.35),
            Vec3::new(sx, split_y + 1.15, 0.0),
            Vec3::ZERO,
            1,
        );
        add_box_part(
            &mut lid,
            Vec3::new(1.1, 2.0, lid_d - 1.8),
            Vec3::new(sx, split_y + 3.05, 0.0),
            Vec3::ZERO,
            1,
        );
        add_box_part(
            &mut lid,
            Vec3::new(1.1, 1.35, lid_d - 4.4),
            Vec3::new(sx, split_y + 4.45, 0.0),
            Vec3::ZERO,
            1,
        );
    }
    // Front lid latch clasp
    add_box_part(
        &mut lid,
        Vec3::new(2.2, 2.0, 0.8),
        Vec3::new(0.0, split_y + 0.7, lid_d * 0.5 + 0.2),
        Vec3::ZERO,
        1,
    );

    if lid_rotation_rad.is_finite() && lid_rotation_rad.abs() > 1e-7 {
        // Negative X rotation lifts the +Z front edge UP around the -Z back hinge.
        let hinge_xf = Mat4::from_translation(hinge)
            * Mat4::from_rotation_x(-lid_rotation_rad)
            * Mat4::from_translation(-hinge);
        lid.apply_matrix(hinge_xf);
    }

    mesh.merge(&lid);
    mesh
}

/// Builds a CM3 preset 3D model mesh.
///
/// - `preset_type == 1`: Stylized multi-part rifle prop silhouette.
/// - `preset_type == 2`: Mystery Box chest with articulated lid rotated by `lid_rotation_rad`
///   around its back top hinge edge.
/// - Any other value: 10×10×10 fallback box.
#[must_use]
pub fn build_preset_model(preset_type: u32, lid_rotation_rad: f32) -> MeshData {
    match preset_type {
        1 => build_rifle_preset(),
        2 => build_mystery_box_preset(lid_rotation_rad),
        _ => build_box(10.0, 10.0, 10.0),
    }
}

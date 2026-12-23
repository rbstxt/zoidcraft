//! Clean-room 3D scene geometry, extruded 3D text, stateless GPU particles,
//! procedural camera shake/DOF, Wavefront OBJ & glTF/GLB loaders, and Effector deformers
//! for ZoidCraft.

#![forbid(unsafe_code)]

pub mod camera;
pub mod effector;
pub mod gltf_loader;
pub mod mesh;
pub mod obj_loader;
pub mod particles;
pub mod primitives;
pub mod text3d;

pub(crate) mod fxhash {
    use std::collections::HashMap;
    use std::hash::{BuildHasher, Hasher};

    pub(crate) type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;

    #[derive(Copy, Clone, Default)]
    pub(crate) struct FxBuildHasher;

    impl BuildHasher for FxBuildHasher {
        type Hasher = FxHasher;

        #[inline]
        fn build_hasher(&self) -> FxHasher {
            FxHasher(0)
        }
    }

    pub(crate) struct FxHasher(u64);

    impl FxHasher {
        const K: u64 = 0x517c_c1b7_2722_0a95;

        #[inline]
        fn mix(&mut self, word: u64) {
            self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::K);
        }
    }

    impl Hasher for FxHasher {
        #[inline]
        fn write(&mut self, bytes: &[u8]) {
            let (chunks, rem) = bytes.as_chunks::<8>();
            for &chunk in chunks {
                self.mix(u64::from_ne_bytes(chunk));
            }
            if !rem.is_empty() {
                let mut tail = [0_u8; 8];
                tail[..rem.len()].copy_from_slice(rem);
                self.mix(u64::from_ne_bytes(tail));
            }
        }

        #[inline]
        fn write_u8(&mut self, i: u8) {
            self.mix(u64::from(i));
        }

        #[inline]
        fn write_u16(&mut self, i: u16) {
            self.mix(u64::from(i));
        }

        #[inline]
        fn write_u32(&mut self, i: u32) {
            self.mix(u64::from(i));
        }

        #[inline]
        fn write_u64(&mut self, i: u64) {
            self.mix(i);
        }

        #[inline]
        fn write_usize(&mut self, i: usize) {
            self.mix(i as u64);
        }

        #[inline]
        fn write_i32(&mut self, i: i32) {
            self.mix(i as u64);
        }

        #[inline]
        fn write_i64(&mut self, i: i64) {
            self.mix(i as u64);
        }

        #[inline]
        fn finish(&self) -> u64 {
            self.0
        }
    }
}

pub use camera::{
    CameraPlusDofParams, CameraPlusFilmParams, CameraPlusVibrateFullParams,
    CameraPlusVibrateOffset, CameraPlusVibrateParams, CameraProjection, CameraShakeMode,
    CameraShakeParams, apply_camera_vibrate, evaluate_camera_shake, evaluate_camera_shake_channels,
    evaluate_camera_vibrate, evaluate_camera_vibrate_full, shake_noise, shake_wave,
    vibrate_hash_noise, vibrate_sample_noise,
};
pub use effector::{
    DeformAxis, DeformerFrame, DelayMode, DelayParams, EffectorField, EffectorFieldType,
    FieldFalloffCurve, FractureDistribution, MAX_REPEATS, PlainParams, PreparedEffectorField,
    RepeaterMode, RepeaterParams, RepeaterTransform, SPRING_CYCLES, SPRING_DAMPING,
    SPRING_MIN_TOTAL, ShearParams, TwistParams, VoronoiFractureParams, VoronoiFractureStage,
    WarpAxis, WarpParams, apply_delay, apply_plain, apply_repeater, apply_repeater_with_params,
    apply_shear_with_params, apply_twist, apply_twist_with_params, apply_voronoi_fracture,
    apply_voronoi_fracture_with_params, apply_voronoi_fragment_motion, apply_warp,
    apply_warp_with_params, build_voronoi_fracture_stage, compute_deformer_frame,
    compute_shared_deformer_bounds, connected_pieces, delay_weight, effector_hash_unit_vector,
    effector_hash01, evaluate_field, generate_voronoi_sites, parse_character_ranges,
    prepare_field_for_bounds, prepare_field_from_positions, repeater_echo_frames,
    repeater_instance_transform, rotate_xyz_deg, voronoi_piece_color,
};
pub use gltf_loader::{GltfLoadError, parse_glb, parse_gltf, parse_gltf_or_glb};
pub use mesh::{
    MAX_SMOOTH_TRIANGLES, MeshData, UvReferenceFrame, Vertex3D, budget_subdivision, build_box,
    build_capsule, build_circle, build_cylinder, build_dodecahedron, build_donut,
    build_icosahedron, build_octahedron, build_rectangle, build_rounded_box, build_sphere,
    build_tetrahedron, build_wire, build_wire_in_bounds, compute_bounds, subdivide_mesh,
    subdivision_polygons,
};
pub use obj_loader::{ObjLoadError, parse_obj};
pub use particles::{
    ALL_PARTICLE_SPRITE_NAMES, CM3_GRADIENT_LUT_SIZE, GradientStop, ParticleBlending,
    ParticleInstance, ParticleSpriteKind, ParticleSystemParams, PositionDistribution,
    VelocityDistribution, all_particle_sprite_names, bake_cm3_gradient_lut_rgba8,
    bake_gradient_lut, cm3_quad_rotation_rad, cm3_rotate_point_sprite_uv,
    compose_particle_fragment_premul, evaluate_particle, evaluate_particle_cm3_lut,
    evaluate_particles, evaluate_particles_cm3_lut, generate_particle_sprite,
    generate_particle_sprite_by_name, particle_hash, perspective_point_size,
    sample_cm3_gradient_lut, sample_gradient,
};
pub use primitives::{
    SplineCaps, SplineGradientSpace, apply_flat_normals, apply_normalized_uv_layout,
    apply_normalized_uv_layout_with_reference, build_gear, build_helix, build_preset_model,
    build_rounded_box_ext, build_spline, build_tube,
};
pub use text3d::{
    BevelProfile, BevelSide, GlyphBezierOutline2D, GlyphOutline2D, Text3DCharacterMesh,
    Text3DError, Text3DExtendedOptions, Text3DParams, TextAlignMode, TextScaleMode, UvMode,
    build_fallback_text_mesh, build_fallback_text_mesh_with_options, build_text3d_character_meshes,
    build_text3d_character_meshes_with_fallback, build_text3d_mesh,
    build_text3d_mesh_with_fallback, build_text3d_mesh_with_options,
    extract_glyph_bezier_outline_2d, extract_glyph_bezier_outline_2d_with_fallback,
    extract_glyph_outline_2d, extract_glyph_outline_2d_with_fallback, extrude_contours,
    extrude_contours_with_options, font_has_missing_glyphs, font_kerning_2d,
    font_kerning_2d_with_fallback,
};

#[cfg(test)]
mod tests;

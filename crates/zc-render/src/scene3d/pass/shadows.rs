use super::*;

#[derive(Clone, Copy)]
pub(crate) enum ShadowLightKey {
    Matrix([[f32; 4]; 4]),
    Point {
        position: [f32; 3],
        near: f32,
        far: f32,
    },
}

pub(crate) fn hash_mat4(
    hasher: &mut std::collections::hash_map::DefaultHasher,
    matrix: &[[f32; 4]; 4],
) {
    for row in matrix {
        for value in row {
            std::hash::Hash::hash(&value.to_bits(), hasher);
        }
    }
}

/// Exact identity of everything a shadow depth pass rasterizes. Camera motion, light colors,
/// materials and receiver settings are deliberately absent: they do not alter the depth map.
pub(crate) fn shadow_pass_fingerprint(
    meshes: &[MeshDrawCall<'_>],
    compat_mode: CompatMode,
    light: ShadowLightKey,
) -> u64 {
    use std::hash::Hasher;

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&compat_mode, &mut hasher);
    match light {
        ShadowLightKey::Matrix(matrix) => {
            std::hash::Hash::hash(&0_u8, &mut hasher);
            hash_mat4(&mut hasher, &matrix);
        }
        ShadowLightKey::Point {
            position,
            near,
            far,
        } => {
            std::hash::Hash::hash(&1_u8, &mut hasher);
            for value in position {
                std::hash::Hash::hash(&value.to_bits(), &mut hasher);
            }
            std::hash::Hash::hash(&near.to_bits(), &mut hasher);
            std::hash::Hash::hash(&far.to_bits(), &mut hasher);
        }
    }
    let mut caster_count = 0_u32;
    for draw in meshes {
        if !draw.cast_shadow || draw.mesh.index_count == 0 {
            continue;
        }
        caster_count += 1;
        std::hash::Hash::hash(&draw.mesh.mesh_id, &mut hasher);
        std::hash::Hash::hash(&draw.mesh.index_count, &mut hasher);
        std::hash::Hash::hash(&draw.material.material_slot_filter, &mut hasher);
        hash_mat4(&mut hasher, &draw.model);
    }
    std::hash::Hash::hash(&caster_count, &mut hasher);
    hasher.finish()
}

impl Scene3DRenderer {
    /// Returns the currently allocated 2D directional/spot shadow map resolution (in pixels).
    pub fn shadow_map_size(&self) -> u32 {
        self.shadow_map_size_2d
    }

    /// Dynamically resizes the 2D directional/spot shadow map texture array AND the omni
    /// PointLight cube-face shadow array (`0` resets to [`SHADOW_MAP_SIZE`] / [`POINT_SHADOW_MAP_SIZE`];
    /// values are safely clamped to `[256, min(4096, max_texture_dimension_2d)]` for 2D and
    /// `[256, min(2048, max_texture_dimension_2d)]` per cube face for point lights).
    pub fn set_shadow_map_size(&mut self, ctx: &GpuContext, requested_size: u32) {
        let target_2d = clamp_shadow_map_size(
            ctx,
            if requested_size == 0 {
                SHADOW_MAP_SIZE
            } else {
                requested_size
            },
        );
        let target_point = clamp_shadow_map_size(
            ctx,
            if requested_size == 0 {
                POINT_SHADOW_MAP_SIZE
            } else {
                requested_size
            },
        )
        .min(2048);

        if target_2d != self.shadow_map_size_2d {
            let (tex, array_view, layer_views) = create_depth_array_texture(
                ctx,
                target_2d,
                MAX_SHADOW_MAPS_2D as u32,
                "zc-render 2d shadow map array",
            );
            self._shadow_maps_2d_tex = tex;
            self.shadow_maps_2d_array_view = array_view;
            self.shadow_maps_2d_layer_views = layer_views;
            self.shadow_map_size_2d = target_2d;
            self.shadow_initialized = false;
        }

        if target_point != self.point_shadow_map_size {
            let (tex, array_view, layer_views) = create_depth_array_texture(
                ctx,
                target_point,
                (MAX_POINT_SHADOW_LIGHTS * 6) as u32,
                "zc-render point shadow map array",
            );
            self._point_shadow_maps_tex = tex;
            self.point_shadow_maps_array_view = array_view;
            self.point_shadow_maps_layer_views = layer_views;
            self.point_shadow_map_size = target_point;
            self.shadow_initialized = false;
        }
    }
}

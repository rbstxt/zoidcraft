use super::*;

pub(super) struct PendingEffectedMesh {
    pub(super) node_idx: usize,
    pub(super) object_id: Uuid,
    pub(super) base_mesh: MeshData,
    pub(super) world: Mat4,
    pub(super) effector_chain: Vec<usize>,
    pub(super) mat_eval: EvaluatedMaterial,
    pub(super) slot_mats: HashMap<u32, EvaluatedMaterial>,
    pub(super) cast_shadow: bool,
    pub(super) receive_shadow: bool,
    pub(super) is_voronoi: bool,
    pub(super) salt: u64,
    pub(super) reflection_visibility: u32,
    pub(super) char_ctx: Option<CharacterFractureContext>,
}

#[derive(Clone)]
pub(super) struct CachedMeshHandle {
    pub(super) mesh: Arc<GpuMesh>,
    pub(super) bounds: Aabb3,
    pub(super) has_vertex_colors: bool,
    pub(super) material_slots: Vec<u32>,
}

pub(super) struct PreparedMeshSpec {
    pub(super) object_id: Uuid,
    pub(super) world_aabb: ([f32; 3], [f32; 3]),
    pub(super) mesh: Arc<GpuMesh>,
    pub(super) model: [[f32; 4]; 4],
    pub(super) normal_matrix: [[f32; 4]; 4],
    pub(super) material: MaterialParams,
    pub(super) albedo: Option<Arc<RenderTarget>>,
    pub(super) normal: Option<Arc<RenderTarget>>,
    pub(super) matcap: Option<Arc<RenderTarget>>,
    pub(super) emissive_map: Option<Arc<RenderTarget>>,
    pub(super) roughness_map: Option<Arc<RenderTarget>>,
    pub(super) metalness_map: Option<Arc<RenderTarget>>,
    pub(super) alpha_map: Option<Arc<RenderTarget>>,
    pub(super) ao_map: Option<Arc<RenderTarget>>,
    pub(super) env_map: Option<Arc<RenderTarget>>,
    pub(super) cast_shadow: bool,
    pub(super) receive_shadow: bool,
}

pub(super) struct PreparedCustomMaterialMesh {
    pub(super) mesh: Arc<GpuMesh>,
    pub(super) model: [[f32; 4]; 4],
    pub(super) normal_matrix: [[f32; 4]; 4],
    pub(super) side: CullSide,
    pub(super) blend: MaterialBlend,
    pub(super) shader_key: String,
    pub(super) is_glsl: bool,
    pub(super) params_a: [f32; 4],
    pub(super) params_b: [f32; 4],
    pub(super) glsl_uniforms: BTreeMap<String, UniformValue>,
}

/// Direction from a Trapcode light position to its Target property. Zoidium
/// aims at that property even when it is the unanimated default origin; only a
/// coincident target uses the caller's emission-axis fallback.
pub(super) fn target_light_direction(position: Vec3, target: Vec3, coincident: Vec3) -> Vec3 {
    (target - position).normalize_or(coincident)
}

/// Width axis of a RectAreaLight after Zoidium's `lookAt(target)` orientation.
/// In Three.js r91 a non-camera object's local +Z axis points at the target,
/// so `x = normalize(cross(up, direction))`; when the axis is vertical its
/// tiny singularity epsilon still resolves to world X.
pub(super) fn rectangular_light_width_axis(direction: Vec3) -> Vec3 {
    let z = direction.normalize_or(Vec3::Z);
    let mut x = Vec3::Y.cross(z);
    if x.length_squared() < 1e-8 {
        let mut perturbed = z;
        perturbed.z += 0.0001;
        x = Vec3::Y.cross(perturbed.normalize_or(Vec3::Z));
    }
    x.normalize_or(Vec3::X)
}

pub(super) fn kelvin_to_rgb(kelvin: f32) -> [f32; 3] {
    let temp = (kelvin.clamp(1000.0, 40_000.0)) / 100.0;
    let r = if temp <= 66.0 {
        1.0
    } else {
        (329.698_73 * (temp - 60.0).powf(-0.133_204_76) / 255.0).clamp(0.0, 1.0)
    };
    let g = if temp <= 66.0 {
        ((99.470_8 * temp.ln() - 161.119_57) / 255.0).clamp(0.0, 1.0)
    } else {
        (288.122_16 * (temp - 60.0).powf(-0.075_514_85) / 255.0).clamp(0.0, 1.0)
    };
    let b = if temp >= 66.0 {
        1.0
    } else if temp <= 19.0 {
        0.0
    } else {
        ((138.517_73 * (temp - 10.0).ln() - 305.044_8) / 255.0).clamp(0.0, 1.0)
    };
    [r, g, b]
}

pub(super) struct CollectedOpticalFlare {
    pub(super) world_pos: Vec3,
    pub(super) color: [f32; 3],
    pub(super) brightness: f32,
    pub(super) scale: f32,
    pub(super) anamorphic: f32,
    pub(super) ghosts: u32,
    pub(super) starburst_rays: u32,
    pub(super) ring_intensity: f32,
    pub(super) occlusion_enabled: bool,
    pub(super) rotation_rad: f32,
    pub(super) center_layout: [f32; 2],
    pub(super) global_aspect_ratio: f32,
    pub(super) evolution_rad: f32,
    pub(super) time_seconds: f32,
    pub(super) flicker_amount: f32,
    pub(super) flicker_speed: f32,
    pub(super) gpu_quality: f32,
    pub(super) color_mode: u32,
    pub(super) element_count: u32,
    pub(super) elements: [OpticalFlareElement; MAX_OPTICAL_FLARE_ELEMENTS],
}

pub(super) fn transform_aabb_world(bounds: Aabb3, world: Mat4) -> ([f32; 3], [f32; 3]) {
    if !bounds.min.x.is_finite() || !bounds.max.x.is_finite() {
        let p = world.w_axis.truncate().to_array();
        return (p, p);
    }
    let xs = [bounds.min.x, bounds.max.x];
    let ys = [bounds.min.y, bounds.max.y];
    let zs = [bounds.min.z, bounds.max.z];
    let mut wmin = Vec3::splat(f32::INFINITY);
    let mut wmax = Vec3::splat(f32::NEG_INFINITY);
    for &x in &xs {
        for &y in &ys {
            for &z in &zs {
                let p = world.transform_point3(Vec3::new(x, y, z));
                wmin = wmin.min(p);
                wmax = wmax.max(p);
            }
        }
    }
    (wmin.to_array(), wmax.to_array())
}

pub(super) struct PreparedParticlesSpec {
    pub(super) instances: Vec<RenderParticleInstance>,
    pub(super) sprite: Option<Arc<RenderTarget>>,
    pub(super) blend: ParticleBlend,
}

#[derive(Clone, Default)]
pub(super) struct EvaluatedMaterial {
    pub(super) params: MaterialParams,
    pub(super) albedo: Option<Arc<RenderTarget>>,
    pub(super) normal: Option<Arc<RenderTarget>>,
    pub(super) matcap: Option<Arc<RenderTarget>>,
    pub(super) emissive_map: Option<Arc<RenderTarget>>,
    pub(super) roughness_map: Option<Arc<RenderTarget>>,
    pub(super) metalness_map: Option<Arc<RenderTarget>>,
    pub(super) alpha_map: Option<Arc<RenderTarget>>,
    pub(super) ao_map: Option<Arc<RenderTarget>>,
    pub(super) env_map: Option<Arc<RenderTarget>>,
    pub(super) custom_shader_key: Option<String>,
    pub(super) custom_shader_is_glsl: bool,
    pub(super) custom_params_a: [f32; 4],
    pub(super) custom_params_b: [f32; 4],
    pub(super) custom_glsl_uniforms: BTreeMap<String, UniformValue>,
    pub(super) custom_glsl_textures: BTreeMap<String, Arc<RenderTarget>>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum OpticalFlareSourceMode {
    World3D,
    Screen2D { uv: [f32; 2] },
    TrackLight { light_index: usize },
}

pub(super) struct CollectedCameraHelper {
    pub(super) object_id: Uuid,
    pub(super) fov_deg: f32,
    pub(super) aspect: f32,
    pub(super) near: f32,
    pub(super) far: f32,
    pub(super) world: [[f32; 4]; 4],
}

pub(super) struct CollectedLightHelper {
    pub(super) object_id: Uuid,
    pub(super) kind: RenderLightKind,
    pub(super) position: [f32; 3],
    pub(super) target: [f32; 3],
    pub(super) angle_deg: f32,
    pub(super) color: [f32; 3],
    pub(super) ground_color: [f32; 3],
}

pub(super) struct CollectedScene3D {
    pub(super) camera: Option<CameraParams>,
    pub(super) camera_is_active: bool,
    pub(super) camera_is_camera_plus: bool,
    pub(super) dof: Option<DofPassParams>,
    pub(super) max_shadow_map_size: u32,
    pub(super) lights: Vec<SceneLight>,
    pub(super) meshes: Vec<PreparedMeshSpec>,
    pub(super) mesh_reflection_visibility: Vec<u32>,
    pub(super) custom_material_meshes: Vec<PreparedCustomMaterialMesh>,
    pub(super) custom_mesh_textures: Vec<BTreeMap<String, Arc<RenderTarget>>>,
    pub(super) custom_mesh_reflection_visibility: Vec<u32>,
    pub(super) optical_flares: Vec<CollectedOpticalFlare>,
    pub(super) optical_flare_modes: Vec<OpticalFlareSourceMode>,
    pub(super) particles: Vec<PreparedParticlesSpec>,
    pub(super) particle_reflection_visibility: Vec<u32>,
    pub(super) camera_helpers: Vec<CollectedCameraHelper>,
    pub(super) light_helpers: Vec<CollectedLightHelper>,
    pub(super) viewport_dims: [f32; 2],
}

impl Default for CollectedScene3D {
    fn default() -> Self {
        Self {
            camera: None,
            camera_is_active: false,
            camera_is_camera_plus: false,
            dof: None,
            max_shadow_map_size: 0,
            lights: Vec::new(),
            meshes: Vec::new(),
            mesh_reflection_visibility: Vec::new(),
            custom_material_meshes: Vec::new(),
            custom_mesh_textures: Vec::new(),
            custom_mesh_reflection_visibility: Vec::new(),
            optical_flares: Vec::new(),
            optical_flare_modes: Vec::new(),
            particles: Vec::new(),
            particle_reflection_visibility: Vec::new(),
            camera_helpers: Vec::new(),
            light_helpers: Vec::new(),
            viewport_dims: [1920.0, 1080.0],
        }
    }
}

/// Pushes a prepared 3D mesh via `push_prepared_mesh_ex` while keeping
/// `out.custom_mesh_textures` in exact lockstep with `out.custom_material_meshes`.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_prepared_mesh_3d(
    out: &mut CollectedScene3D,
    object_id: Uuid,
    cached: &CachedMeshHandle,
    world: Mat4,
    mat_eval: &EvaluatedMaterial,
    slot_mats: &HashMap<u32, EvaluatedMaterial>,
    cast_shadow: bool,
    receive_shadow: bool,
    is_voronoi: bool,
) {
    let custom_before = out.custom_material_meshes.len();
    push_prepared_mesh_ex(
        out,
        object_id,
        cached,
        world,
        mat_eval,
        slot_mats,
        cast_shadow,
        receive_shadow,
        is_voronoi,
    );
    let added = out
        .custom_material_meshes
        .len()
        .saturating_sub(custom_before);
    if added == 0 {
        return;
    }
    if mat_eval.custom_shader_key.is_some() {
        out.custom_mesh_textures
            .push(mat_eval.custom_glsl_textures.clone());
    } else if cached.material_slots.len() > 1 {
        for &slot in &cached.material_slots {
            let effective = slot_mats.get(&slot).unwrap_or(mat_eval);
            if effective.custom_shader_key.is_some() {
                out.custom_mesh_textures
                    .push(effective.custom_glsl_textures.clone());
            }
        }
    }
    if out.custom_mesh_textures.len() != out.custom_material_meshes.len() {
        out.custom_mesh_textures
            .resize_with(out.custom_material_meshes.len(), BTreeMap::new);
    }
}

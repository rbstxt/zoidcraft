use super::*;

pub(crate) struct PendingEffectedMesh {
    pub(crate) node_idx: usize,
    pub(crate) object_id: Uuid,
    pub(crate) base_mesh: MeshData,
    pub(crate) world: Mat4,
    pub(crate) effector_chain: Vec<usize>,
    pub(crate) mat_eval: EvaluatedMaterial,
    pub(crate) slot_mats: HashMap<u32, EvaluatedMaterial>,
    pub(crate) cast_shadow: bool,
    pub(crate) receive_shadow: bool,
    pub(crate) is_voronoi: bool,
    pub(crate) salt: u64,
    pub(crate) reflection_visibility: u32,
    pub(crate) char_ctx: Option<CharacterFractureContext>,
}

#[derive(Clone)]
pub(crate) struct CachedMeshHandle {
    pub(crate) mesh: Arc<GpuMesh>,
    pub(crate) bounds: Aabb3,
    pub(crate) has_vertex_colors: bool,
    pub(crate) material_slots: Vec<u32>,
}

pub(crate) struct PreparedMeshSpec {
    pub(crate) object_id: Uuid,
    pub(crate) world_aabb: ([f32; 3], [f32; 3]),
    pub(crate) mesh: Arc<GpuMesh>,
    pub(crate) model: [[f32; 4]; 4],
    pub(crate) normal_matrix: [[f32; 4]; 4],
    pub(crate) material: MaterialParams,
    pub(crate) albedo: Option<Arc<RenderTarget>>,
    pub(crate) normal: Option<Arc<RenderTarget>>,
    pub(crate) matcap: Option<Arc<RenderTarget>>,
    pub(crate) emissive_map: Option<Arc<RenderTarget>>,
    pub(crate) roughness_map: Option<Arc<RenderTarget>>,
    pub(crate) metalness_map: Option<Arc<RenderTarget>>,
    pub(crate) alpha_map: Option<Arc<RenderTarget>>,
    pub(crate) ao_map: Option<Arc<RenderTarget>>,
    pub(crate) env_map: Option<Arc<RenderTarget>>,
    pub(crate) cast_shadow: bool,
    pub(crate) receive_shadow: bool,
}

pub(crate) struct PreparedCustomMaterialMesh {
    pub(crate) mesh: Arc<GpuMesh>,
    pub(crate) model: [[f32; 4]; 4],
    pub(crate) normal_matrix: [[f32; 4]; 4],
    pub(crate) side: CullSide,
    pub(crate) blend: MaterialBlend,
    pub(crate) shader_key: String,
    pub(crate) is_glsl: bool,
    pub(crate) params_a: [f32; 4],
    pub(crate) params_b: [f32; 4],
    pub(crate) glsl_uniforms: BTreeMap<String, UniformValue>,
}

/// Direction from a Trapcode light position to its Target property. Zoidium
/// aims at that property even when it is the unanimated default origin; only a
/// coincident target uses the caller's emission-axis fallback.
pub(crate) fn target_light_direction(position: Vec3, target: Vec3, coincident: Vec3) -> Vec3 {
    (target - position).normalize_or(coincident)
}

/// Width axis of a RectAreaLight after Zoidium's `lookAt(target)` orientation.
/// In Three.js r91 a non-camera object's local +Z axis points at the target,
/// so `x = normalize(cross(up, direction))`; when the axis is vertical its
/// tiny singularity epsilon still resolves to world X.
pub(crate) fn rectangular_light_width_axis(direction: Vec3) -> Vec3 {
    let z = direction.normalize_or(Vec3::Z);
    let mut x = Vec3::Y.cross(z);
    if x.length_squared() < 1e-8 {
        let mut perturbed = z;
        perturbed.z += 0.0001;
        x = Vec3::Y.cross(perturbed.normalize_or(Vec3::Z));
    }
    x.normalize_or(Vec3::X)
}

pub(crate) fn kelvin_to_rgb(kelvin: f32) -> [f32; 3] {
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

pub(crate) struct CollectedOpticalFlare {
    pub(crate) world_pos: Vec3,
    pub(crate) color: [f32; 3],
    pub(crate) brightness: f32,
    pub(crate) scale: f32,
    pub(crate) anamorphic: f32,
    pub(crate) ghosts: u32,
    pub(crate) starburst_rays: u32,
    pub(crate) ring_intensity: f32,
    pub(crate) occlusion_enabled: bool,
    pub(crate) rotation_rad: f32,
    pub(crate) center_layout: [f32; 2],
    pub(crate) global_aspect_ratio: f32,
    pub(crate) evolution_rad: f32,
    pub(crate) time_seconds: f32,
    pub(crate) flicker_amount: f32,
    pub(crate) flicker_speed: f32,
    pub(crate) gpu_quality: f32,
    pub(crate) color_mode: u32,
    pub(crate) element_count: u32,
    pub(crate) elements: [OpticalFlareElement; MAX_OPTICAL_FLARE_ELEMENTS],
}

pub(crate) fn transform_aabb_world(bounds: Aabb3, world: Mat4) -> ([f32; 3], [f32; 3]) {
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

pub(crate) struct PreparedParticlesSpec {
    pub(crate) instances: Vec<RenderParticleInstance>,
    pub(crate) sprite: Option<Arc<RenderTarget>>,
    pub(crate) blend: ParticleBlend,
}

#[derive(Clone, Default)]
pub(crate) struct EvaluatedMaterial {
    pub(crate) params: MaterialParams,
    pub(crate) albedo: Option<Arc<RenderTarget>>,
    pub(crate) normal: Option<Arc<RenderTarget>>,
    pub(crate) matcap: Option<Arc<RenderTarget>>,
    pub(crate) emissive_map: Option<Arc<RenderTarget>>,
    pub(crate) roughness_map: Option<Arc<RenderTarget>>,
    pub(crate) metalness_map: Option<Arc<RenderTarget>>,
    pub(crate) alpha_map: Option<Arc<RenderTarget>>,
    pub(crate) ao_map: Option<Arc<RenderTarget>>,
    pub(crate) env_map: Option<Arc<RenderTarget>>,
    pub(crate) custom_shader_key: Option<String>,
    pub(crate) custom_shader_is_glsl: bool,
    pub(crate) custom_params_a: [f32; 4],
    pub(crate) custom_params_b: [f32; 4],
    pub(crate) custom_glsl_uniforms: BTreeMap<String, UniformValue>,
    pub(crate) custom_glsl_textures: BTreeMap<String, Arc<RenderTarget>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum OpticalFlareSourceMode {
    World3D,
    Screen2D { uv: [f32; 2] },
    TrackLight { light_index: usize },
}

pub(crate) struct CollectedCameraHelper {
    pub(crate) object_id: Uuid,
    pub(crate) fov_deg: f32,
    pub(crate) aspect: f32,
    pub(crate) near: f32,
    pub(crate) far: f32,
    pub(crate) world: [[f32; 4]; 4],
}

pub(crate) struct CollectedLightHelper {
    pub(crate) object_id: Uuid,
    pub(crate) kind: RenderLightKind,
    pub(crate) position: [f32; 3],
    pub(crate) target: [f32; 3],
    pub(crate) angle_deg: f32,
    pub(crate) color: [f32; 3],
    pub(crate) ground_color: [f32; 3],
}

pub(crate) struct CollectedScene3D {
    pub(crate) camera: Option<CameraParams>,
    pub(crate) camera_is_active: bool,
    pub(crate) camera_is_camera_plus: bool,
    pub(crate) dof: Option<DofPassParams>,
    pub(crate) max_shadow_map_size: u32,
    pub(crate) lights: Vec<SceneLight>,
    pub(crate) meshes: Vec<PreparedMeshSpec>,
    pub(crate) mesh_reflection_visibility: Vec<u32>,
    pub(crate) custom_material_meshes: Vec<PreparedCustomMaterialMesh>,
    pub(crate) custom_mesh_textures: Vec<BTreeMap<String, Arc<RenderTarget>>>,
    pub(crate) custom_mesh_reflection_visibility: Vec<u32>,
    pub(crate) optical_flares: Vec<CollectedOpticalFlare>,
    pub(crate) optical_flare_modes: Vec<OpticalFlareSourceMode>,
    pub(crate) particles: Vec<PreparedParticlesSpec>,
    pub(crate) particle_reflection_visibility: Vec<u32>,
    pub(crate) camera_helpers: Vec<CollectedCameraHelper>,
    pub(crate) light_helpers: Vec<CollectedLightHelper>,
    pub(crate) viewport_dims: [f32; 2],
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
pub(crate) fn push_prepared_mesh_3d(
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

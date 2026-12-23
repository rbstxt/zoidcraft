use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SceneEffectorKind {
    Repeater(RepeaterMode),
    RadialRepeater,
    GridRepeater,
    Twist,
    Warp,
    Shear,
    Plain,
    Delay,
    VoronoiFracture,
}

pub(super) fn detect_scene_effector_kind(obj: &Object3D) -> Option<SceneEffectorKind> {
    let raw = obj
        .preserved
        .get("zoidiumPluginObjectType")
        .and_then(serde_json::Value::as_str)
        .or_else(|| {
            obj.preserved
                .get("effectorType")
                .and_then(serde_json::Value::as_str)
        })
        .or_else(|| {
            obj.preserved
                .get("type")
                .and_then(serde_json::Value::as_str)
        })
        .or(match &obj.kind {
            Object3DKind::Dummy { original_type, .. } => original_type.as_deref(),
            _ => None,
        })?;
    let mut normalized = raw.trim().to_ascii_lowercase().replace('_', "-");
    if let Some(rest) = normalized.strip_prefix("zoidcraft:") {
        normalized = format!("zoidium:{rest}");
    }
    if let Some(rest) = normalized.strip_prefix("zoidium:effector-plus/") {
        normalized = format!("zoidium:repeater/{rest}");
    } else if let Some(rest) = normalized.strip_prefix("effector-plus/") {
        normalized = format!("zoidium:repeater/{rest}");
    }
    match normalized.as_str() {
        "zoidium:repeater/repeater" | "repeater" | "step-repeater" => {
            Some(SceneEffectorKind::Repeater(RepeaterMode::Step))
        }
        "zoidium:repeater/linear-repeater" | "linear-repeater" => {
            Some(SceneEffectorKind::Repeater(RepeaterMode::Linear))
        }
        "zoidium:repeater/random-repeater" | "random-repeater" => {
            Some(SceneEffectorKind::Repeater(RepeaterMode::Random))
        }
        "zoidium:repeater/echo-repeater" | "echo-repeater" => {
            Some(SceneEffectorKind::Repeater(RepeaterMode::Echo))
        }
        "zoidium:repeater/radial"
        | "zoidium:repeater/radial-repeater"
        | "radial-repeater"
        | "radial" => Some(SceneEffectorKind::RadialRepeater),
        "zoidium:repeater/grid" | "zoidium:repeater/grid-repeater" | "grid-repeater" | "grid" => {
            Some(SceneEffectorKind::GridRepeater)
        }
        "zoidium:repeater/twist" | "twist" | "7" => Some(SceneEffectorKind::Twist),
        "zoidium:repeater/warp" | "zoidium:repeater/bend" | "warp" | "bend" | "8" => {
            Some(SceneEffectorKind::Warp)
        }
        "zoidium:repeater/shear" | "shear" => Some(SceneEffectorKind::Shear),
        "zoidium:repeater/voronoi-fracture" | "voronoi-fracture" | "fracture" | "9" => {
            Some(SceneEffectorKind::VoronoiFracture)
        }
        "zoidium:repeater/plain" | "plain" | "plain-effector" => Some(SceneEffectorKind::Plain),
        "zoidium:repeater/delay" | "delay" | "delay-effector" => Some(SceneEffectorKind::Delay),
        _ => None,
    }
}

pub(super) fn collect_node_effector_chain(
    eval_graph: &EvaluatedSceneGraph3D<'_>,
    node_idx: usize,
    effector_kinds: &[Option<SceneEffectorKind>],
    has_mesh_descendant: &[bool],
) -> Vec<usize> {
    let mut chain = Vec::new();
    let push_unique = |chain: &mut Vec<usize>, idx: usize| {
        if !chain.contains(&idx) {
            chain.push(idx);
        }
    };
    let collect_sibling_deformers =
        |chain: &mut Vec<usize>, target_idx: usize, shared_parent: Option<usize>| {
            for (s_idx, s_node) in eval_graph.nodes.iter().enumerate() {
                if s_idx != target_idx
                    && s_node.parent == shared_parent
                    && s_node.render_enabled
                    && effector_kinds[s_idx].is_some()
                    && !has_mesh_descendant[s_idx]
                {
                    push_unique(chain, s_idx);
                }
            }
        };

    let parent = eval_graph.nodes[node_idx].parent;
    // 1. Sibling childless deformers sharing the same parent (C4D / sibling convention).
    collect_sibling_deformers(&mut chain, node_idx, parent);

    // 2. Walk the FULL ancestor chain innermost -> outermost, skipping through plain `Group`
    //    containers so `Effector -> Group -> Text/Shape/Model` AND
    //    `Parent -> [Effector, Group -> Text/Shape/Model]` both apply identically to direct children.
    let mut cur = parent;
    let mut guard = 0usize;
    while let Some(anc) = cur {
        if guard >= 256 {
            break;
        }
        let anc_node = &eval_graph.nodes[anc];
        if anc_node.render_enabled {
            if effector_kinds[anc].is_some() {
                push_unique(&mut chain, anc);
            } else if matches!(anc_node.obj.kind, Object3DKind::Group { .. }) {
                collect_sibling_deformers(&mut chain, anc, anc_node.parent);
            }
        }
        cur = anc_node.parent;
        guard += 1;
    }
    chain
}

pub(super) struct DeformedInstance {
    pub(super) mesh: Arc<MeshData>,
    pub(super) world: Mat4,
}

/// Precomputed shared AABB in an effector's local space across all affected descendant meshes.
#[derive(Debug, Clone, Copy)]
pub(super) struct SharedEffectorBounds {
    pub(super) bounds: Aabb3,
    /// Number of distinct scene object nodes (`Object3D`) sharing this effector.
    pub(super) distinct_nodes: usize,
    /// Total number of mesh entries (including split `Text3D` characters) sharing this effector.
    pub(super) mesh_count: usize,
}

/// Character-level Voronoi fracture behavior when a `Text3D` object is inside a Voronoi Fracture effector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VoronoiCharacterMode {
    /// Whole-volume fracture (or Zoidium `characters` / `invertCharacters` range filtering).
    Volume,
    /// Each character glyph moves as one intact piece with character-aligned piece index,
    /// exploding from the shared text center with staggered displacement/rotation and shared field.
    WholeCharacter,
    /// Each character glyph is fractured into `cells` shards with a character-aligned seed
    /// (`seed + char_index`) while sharing the whole-text field bounds.
    PerCharacterSubdivide,
}

/// Resolved per-effector character configuration for a `VoronoiFracture` node.
#[derive(Debug, Clone)]
pub(super) struct VoronoiCharacterConfig {
    pub(super) effector_idx: usize,
    pub(super) characters_spec: String,
    pub(super) invert_characters: bool,
}

/// Character identity metadata attached when evaluating a split `Text3D` glyph mesh.
#[derive(Debug, Clone, Copy)]
pub(super) struct CharacterFractureContext {
    /// 0-based local character index (`ch.index`: spaces count, newlines do not).
    pub(super) char_index: usize,
}

pub(super) fn parse_voronoi_character_mode(
    obj: &Object3D,
    env: &EvalEnv<'_>,
) -> VoronoiCharacterMode {
    if let Some(s) = eval_obj_str(
        obj,
        &[
            "fractureMode",
            "characterMode",
            "fracture_mode",
            "character_mode",
        ],
        env,
    ) {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "character" | "characters" | "whole-character" | "by-character" | "piece"
            | "pieces" | "1" => return VoronoiCharacterMode::WholeCharacter,
            "per-character" | "split-characters" | "subdivide-characters" | "2" => {
                return VoronoiCharacterMode::PerCharacterSubdivide;
            }
            "volume" | "mesh" | "whole" | "0" => return VoronoiCharacterMode::Volume,
            _ => {}
        }
    } else if let Some(track) = lookup_obj_prop_value(
        obj,
        &[
            "fractureMode",
            "characterMode",
            "fracture_mode",
            "character_mode",
        ],
    ) && let Some(n) = eval_property_track(&track, env).as_f64()
    {
        return match n.round() as i32 {
            1 => VoronoiCharacterMode::WholeCharacter,
            2 => VoronoiCharacterMode::PerCharacterSubdivide,
            _ => VoronoiCharacterMode::Volume,
        };
    }

    if eval_obj_bool(obj, &["byCharacter", "by_character"], false, env) {
        return VoronoiCharacterMode::WholeCharacter;
    }
    if eval_obj_bool(
        obj,
        &[
            "perCharacter",
            "per_character",
            "splitCharacters",
            "split_characters",
        ],
        false,
        env,
    ) {
        return VoronoiCharacterMode::PerCharacterSubdivide;
    }
    VoronoiCharacterMode::Volume
}

pub(super) fn parse_voronoi_character_config(
    obj: &Object3D,
    effector_idx: usize,
    env: &EvalEnv<'_>,
) -> Option<VoronoiCharacterConfig> {
    let characters_spec = eval_obj_str(
        obj,
        &["characters", "characterRanges", "character_ranges"],
        env,
    )
    .unwrap_or_default();
    let invert_characters =
        eval_obj_bool(obj, &["invertCharacters", "invert_characters"], false, env);
    let mode = parse_voronoi_character_mode(obj, env);
    // Matches Zoidium `effector-fracture-characters.js`: empty `characters` uses the whole-text
    // path even if `invertCharacters` is enabled, unless an explicit character fracture mode is set.
    if !characters_spec.trim().is_empty() || mode != VoronoiCharacterMode::Volume {
        Some(VoronoiCharacterConfig {
            effector_idx,
            characters_spec,
            invert_characters,
        })
    } else {
        None
    }
}

pub(super) fn union_aabb(a: Option<Aabb3>, b: Option<Aabb3>) -> Option<Aabb3> {
    match (a, b) {
        (Some(x), Some(y)) => Some(Aabb3 {
            min: x.min.min(y.min),
            max: x.max.max(y.max),
        }),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

pub(super) fn accumulate_effector_bounds(
    eval_graph: &EvaluatedSceneGraph3D<'_>,
    node_idx: usize,
    mesh: &MeshData,
    mesh_world: Mat4,
    effector_chain: &[usize],
    effector_kinds: &[Option<SceneEffectorKind>],
    acc: &mut HashMap<Uuid, (Aabb3, HashSet<usize>, usize)>,
) {
    if mesh.vertices.is_empty() {
        return;
    }
    for &e_idx in effector_chain {
        let Some(kind) = effector_kinds[e_idx] else {
            continue;
        };
        if !matches!(
            kind,
            SceneEffectorKind::Twist
                | SceneEffectorKind::Warp
                | SceneEffectorKind::Shear
                | SceneEffectorKind::Plain
                | SceneEffectorKind::VoronoiFracture
        ) {
            continue;
        }
        let e_node = &eval_graph.nodes[e_idx];
        let Some(df) = compute_deformer_frame(e_node.world_mat, mesh_world) else {
            continue;
        };
        let local_aabb = if df.identity {
            mesh.bounds
        } else {
            let mut min = Vec3::splat(f32::INFINITY);
            let mut max = Vec3::splat(f32::NEG_INFINITY);
            let mut any = false;
            for v in &mesh.vertices {
                let p = df.forward.transform_point3(Vec3::from_array(v.position));
                if p.is_finite() {
                    min = min.min(p);
                    max = max.max(p);
                    any = true;
                }
            }
            if !any {
                continue;
            }
            Aabb3 { min, max }
        };
        acc.entry(e_node.obj.id)
            .and_modify(|(b, nodes, count)| {
                b.min = b.min.min(local_aabb.min);
                b.max = b.max.max(local_aabb.max);
                nodes.insert(node_idx);
                *count += 1;
            })
            .or_insert_with(|| {
                let mut nodes = HashSet::new();
                nodes.insert(node_idx);
                (local_aabb, nodes, 1)
            });
    }
}

pub(super) fn transform_mesh_by_mat4(mesh: &MeshData, pos_mat: Mat4, normal_mat: Mat4) -> MeshData {
    let mut vertices = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let pos = pos_mat
            .transform_point3(Vec3::from_array(v.position))
            .to_array();
        let n_in = Vec3::from_array(v.normal);
        let n_tx = normal_mat.transform_vector3(n_in);
        let normal = if n_tx.length_squared() > 1e-12 {
            n_tx.normalize().to_array()
        } else {
            v.normal
        };
        vertices.push(Vertex3D::new(pos, normal, v.uv, v.material_slot));
    }
    MeshData::with_colors(vertices, mesh.indices.clone(), mesh.colors.clone())
}

/// Builds a single-piece [`VoronoiFractureStage`] representing one intact character glyph
/// indexed by `char_index`, anchored around `shared_center` so `apply_voronoi_fragment_motion`
/// displaces, scatters, spins, scales, and colors each character with full Zoidium math.
pub(super) fn build_whole_character_voronoi_stage(
    mesh: &MeshData,
    char_index: usize,
    shared_center: Vec3,
    seed: i32,
    closed: bool,
) -> VoronoiFractureStage {
    let piece_count = char_index + 1;
    let mut sum = [0.0_f64; 3];
    for v in &mesh.vertices {
        sum[0] += f64::from(v.position[0]);
        sum[1] += f64::from(v.position[1]);
        sum[2] += f64::from(v.position[2]);
    }
    let centroid = if mesh.vertices.is_empty() {
        0.5 * (mesh.bounds.min + mesh.bounds.max)
    } else {
        let denom = mesh.vertices.len() as f64;
        Vec3::new(
            (sum[0] / denom) as f32,
            (sum[1] / denom) as f32,
            (sum[2] / denom) as f32,
        )
    };
    let mut piece_centroids = vec![Vec3::ZERO; piece_count];
    piece_centroids[char_index] = centroid;
    let c = voronoi_piece_color(seed, char_index as i32);
    let random_vertex_colors = vec![[c[0], c[1], c[2], 1.0]; mesh.vertices.len()];
    VoronoiFractureStage {
        rest_mesh: mesh.clone(),
        piece_ids: vec![char_index as u32; mesh.vertices.len()],
        piece_centroids,
        center: shared_center,
        seed,
        cells: piece_count as u32,
        closed,
        random_vertex_colors,
    }
}

pub(super) fn get_or_build_voronoi_stage(
    mesh: &MeshData,
    params: &VoronoiFractureParams,
    voronoi_cache: &mut HashMap<u64, CachedVoronoiStage>,
    cache_tick: &mut u64,
) -> Arc<VoronoiFractureStage> {
    let topo_key = hash_voronoi_topology_key(mesh, params);
    *cache_tick = cache_tick.wrapping_add(1);
    let tick = *cache_tick;
    if let Some(entry) = voronoi_cache.get_mut(&topo_key) {
        entry.last_used = tick;
        return Arc::clone(&entry.stage);
    }
    let built = Arc::new(build_voronoi_fracture_stage(mesh, params));
    if voronoi_cache.len() >= 64
        && let Some((&oldest_key, _)) = voronoi_cache.iter().min_by_key(|(_, v)| v.last_used)
    {
        voronoi_cache.remove(&oldest_key);
    }
    voronoi_cache.insert(
        topo_key,
        CachedVoronoiStage {
            stage: Arc::clone(&built),
            last_used: tick,
        },
    );
    built
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_voronoi_to_instance(
    mesh: &MeshData,
    params: &VoronoiFractureParams,
    char_mode: VoronoiCharacterMode,
    char_ctx: Option<CharacterFractureContext>,
    field_shared_bounds: Option<Aabb3>,
    use_unified_grid: bool,
    df: Option<&DeformerFrame>,
    voronoi_cache: &mut HashMap<u64, CachedVoronoiStage>,
    cache_tick: &mut u64,
) -> MeshData {
    let Some(frame) = df else {
        return mesh.clone();
    };

    // Mode 1: Whole-character fracture on split Text3D glyphs.
    if char_mode == VoronoiCharacterMode::WholeCharacter
        && let Some(ctx) = char_ctx
    {
        let eff_mesh = if frame.identity {
            mesh.clone()
        } else {
            transform_mesh_by_mat4(mesh, frame.forward, frame.inverse.transpose())
        };
        let eff_bounds = field_shared_bounds.unwrap_or(eff_mesh.bounds);
        let shared_center = 0.5 * (eff_bounds.min + eff_bounds.max);
        let stage = build_whole_character_voronoi_stage(
            &eff_mesh,
            ctx.char_index,
            shared_center,
            params.seed,
            params.closed,
        );
        let deformed_eff = apply_voronoi_fragment_motion(&stage, params, Some(eff_bounds), None);
        return if frame.identity {
            deformed_eff
        } else {
            transform_mesh_by_mat4(&deformed_eff, frame.inverse, frame.forward.transpose())
        };
    }

    // Mode 2: Per-character Voronoi subdivision with character-aligned seed and shared field bounds.
    if char_mode == VoronoiCharacterMode::PerCharacterSubdivide
        && let Some(ctx) = char_ctx
    {
        let mut char_params = params.clone();
        char_params.seed = params.seed.wrapping_add(ctx.char_index as i32);
        let stage = get_or_build_voronoi_stage(mesh, &char_params, voronoi_cache, cache_tick);
        return apply_voronoi_fragment_motion(&stage, &char_params, field_shared_bounds, df);
    }

    // Mode 3: Multi-child unified Voronoi volume (e.g. `Voronoi -> Group -> [Obj1, Obj2]` or
    // repeated instances): transform into effector space and override `bounds = shared_bounds` so
    // sibling meshes share the exact same Voronoi cell grid, bisector planes, and explosion center.
    if use_unified_grid && let Some(unified_bounds) = field_shared_bounds {
        let mut eff_mesh = if frame.identity {
            mesh.clone()
        } else {
            transform_mesh_by_mat4(mesh, frame.forward, frame.inverse.transpose())
        };
        eff_mesh.bounds = unified_bounds;
        let stage = get_or_build_voronoi_stage(&eff_mesh, params, voronoi_cache, cache_tick);
        let deformed_eff =
            apply_voronoi_fragment_motion(&stage, params, Some(unified_bounds), None);
        return if frame.identity {
            deformed_eff
        } else {
            transform_mesh_by_mat4(&deformed_eff, frame.inverse, frame.forward.transpose())
        };
    }

    // Mode 4: Single-mesh volume fracture (or single-Text3D `characters` selection with shared field bounds).
    let stage = get_or_build_voronoi_stage(mesh, params, voronoi_cache, cache_tick);
    apply_voronoi_fragment_motion(&stage, params, field_shared_bounds, df)
}

pub(super) fn env_at_frame<'a>(env: &EvalEnv<'a>, target_frame: f64) -> EvalEnv<'a> {
    // History reaches back into the frames a split or trim removed from the clip start.
    let clamped = target_frame.max(env.history_min_frame());
    let delta = clamped - env.frame;
    EvalEnv {
        frame: clamped,
        abs_frame: (env.abs_frame + delta).max(0.0),
        time: (env.time + delta / env.fps.max(1.0)).max(0.0),
        ..env.clone()
    }
}

pub(super) fn hash_voronoi_topology_key(mesh: &MeshData, params: &VoronoiFractureParams) -> u64 {
    let mut h = fnv1a_hash64(b"voronoi_stage_v2");
    h = hash_u64(h, mesh.vertices.len() as u64);
    h = hash_u64(h, mesh.indices.len() as u64);
    h = hash_u64(h, u64::from(params.cells));
    h = hash_u64(h, params.seed as u64);
    h = hash_u64(h, u64::from(params.closed));
    h = hash_u64(h, u64::from(params.distribution as u32));
    h = hash_u64(h, u64::from(params.cell_scale.x.to_bits()));
    h = hash_u64(h, u64::from(params.cell_scale.y.to_bits()));
    h = hash_u64(h, u64::from(params.cell_scale.z.to_bits()));
    h = hash_u64(h, u64::from(mesh.bounds.min.x.to_bits()));
    h = hash_u64(h, u64::from(mesh.bounds.min.y.to_bits()));
    h = hash_u64(h, u64::from(mesh.bounds.min.z.to_bits()));
    h = hash_u64(h, u64::from(mesh.bounds.max.x.to_bits()));
    h = hash_u64(h, u64::from(mesh.bounds.max.y.to_bits()));
    h = hash_u64(h, u64::from(mesh.bounds.max.z.to_bits()));
    let stride = (mesh.vertices.len() / 64).max(1);
    for v in mesh.vertices.iter().step_by(stride) {
        h = hash_u64(h, u64::from(v.position[0].to_bits()));
        h = hash_u64(h, u64::from(v.position[1].to_bits()));
        h = hash_u64(h, u64::from(v.position[2].to_bits()));
        h = hash_u64(h, u64::from(v.material_slot));
    }
    h
}

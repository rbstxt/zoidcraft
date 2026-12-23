//! ExpressText+ on 3D Text: which effector layers act on a text, how its letters are numbered,
//! and the Voronoi shatter of one letter.

use super::*;

/// One effector acting on a text.
pub(super) struct EtLayer {
    pub(super) kind: ExpressTextEffectorKind,
    /// Parsed `expressProperties` section, read when `tracks` has no row for a key.
    base: Option<ExpressEffectorConfig>,
    /// Live rows of the object that owns the effector (keyframes and expressions included).
    tracks: BTreeMap<String, PropertyTrack>,
    /// Belongs to the container (not stacked above the text), so its Field is placed in the
    /// container's space.
    section: bool,
}

/// Everything above (and on) one text that ExpressText+ reads.
pub(super) struct ExpressTextSetup {
    /// Evaluation order: outermost owner first, a container's effectors in child order.
    pub(super) layers: Vec<EtLayer>,
    letters_mode: ExpressTextLettersMode,
    pub(super) rotation_order: GeomEulerOrder,
    /// Innermost ExpressText+ container above the text.
    container: Option<usize>,
}

impl Default for ExpressTextSetup {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            letters_mode: ExpressTextLettersMode::PerText,
            rotation_order: GeomEulerOrder::XYZ,
            container: None,
        }
    }
}

/// The letter numbering one text evaluates in.
pub(super) struct LetterRun {
    /// Number of the text's first letter.
    pub(super) offset: usize,
    pub(super) list: ExpressTextLetterList,
    pub(super) aux: ExpressTextEvalAux,
    /// Text space to container space, when the run spans several texts.
    field_from_local: Option<Mat4>,
    /// Center of the run's letters in text space.
    center: Option<[f64; 3]>,
}

pub(super) struct SceneEtPropReader<'a> {
    env: &'a EvalEnv<'a>,
    layer: &'a EtLayer,
    run: &'a LetterRun,
}

impl EtPropReader for SceneEtPropReader<'_> {
    fn read(&self, key: &str, frame: f64) -> Option<EtValue> {
        let Some(track) = self.layer.tracks.get(key) else {
            return self.layer.base.as_ref()?.read(key, frame);
        };
        match eval_property_track(track, &env_at_frame(self.env, frame)) {
            PropertyValue::Number(n) => Some(EtValue::Number(n)),
            PropertyValue::Option(o) => Some(EtValue::Number(f64::from(o))),
            PropertyValue::Bool(b) => Some(EtValue::Number(if b { 1.0 } else { 0.0 })),
            PropertyValue::Vec3(v) | PropertyValue::Color(v) => Some(EtValue::Vec3(v)),
            PropertyValue::Text(s) | PropertyValue::List(s) => Some(EtValue::Text(s)),
            _ => None,
        }
    }

    fn is_static(&self, key: &str) -> bool {
        match self.layer.tracks.get(key) {
            Some(t) => !t.animated && t.expression.is_none() && t.channels.is_empty(),
            None => self.layer.base.as_ref().is_none_or(|b| b.is_static(key)),
        }
    }

    fn field_point(&self, base: [f64; 3]) -> [f64; 3] {
        match self.run.field_from_local {
            Some(m) if self.layer.section => {
                let p =
                    m.transform_point3(Vec3::new(base[0] as f32, base[1] as f32, base[2] as f32));
                [f64::from(p.x), f64::from(p.y), f64::from(p.z)]
            }
            _ => base,
        }
    }

    fn text_center(&self) -> Option<[f64; 3]> {
        self.run.center
    }
}

impl EtLayer {
    pub(super) fn reader<'a>(
        &'a self,
        env: &'a EvalEnv<'a>,
        run: &'a LetterRun,
    ) -> SceneEtPropReader<'a> {
        SceneEtPropReader {
            env,
            layer: self,
            run,
        }
    }
}

/// The part after `expresstext-plus/` of an object's plugin type (`"shake"`, `"expresstext"`).
fn express_sub_type(obj: &Object3D) -> Option<&str> {
    let ty = obj.preserved.get("zoidiumPluginObjectType")?.as_str()?;
    let (space, sub) = ty.split_once('/')?;
    (space.ends_with("expresstext-plus") || space.ends_with("expresstext_plus")).then_some(sub)
}

fn effector_kind(obj: &Object3D) -> Option<ExpressTextEffectorKind> {
    ExpressTextEffectorKind::from_name(express_sub_type(obj)?)
}

fn object_tracks(obj: &Object3D) -> BTreeMap<String, PropertyTrack> {
    let mut out = BTreeMap::new();
    if let Object3DKind::Group {
        custom_properties, ..
    } = &obj.kind
    {
        for cp in custom_properties {
            out.insert(cp.name.clone(), cp.track.clone());
        }
    }
    for (k, v) in &obj.preserved {
        if let Some(name) = k.strip_prefix("property.") {
            out.entry(name.to_owned())
                .or_insert_with(|| json_to_property_track(v, PropertyValue::Number(0.0)));
        }
    }
    out
}

fn express_config(obj: &Object3D) -> Option<ExpressTextConfig> {
    parse_express_text_config(obj.preserved.get("expressProperties")?).ok()
}

fn effector_layer(obj: &Object3D, kind: ExpressTextEffectorKind, section: bool) -> EtLayer {
    EtLayer {
        kind,
        base: express_config(obj).and_then(|c| c.effectors.into_iter().find(|e| e.kind == kind)),
        tracks: object_tracks(obj),
        section,
    }
}

fn parse_letters_mode(value: &PropertyValue) -> Option<ExpressTextLettersMode> {
    match value {
        PropertyValue::Number(n) => Some(ExpressTextLettersMode::from_raw(*n)),
        PropertyValue::Option(o) => Some(ExpressTextLettersMode::from_raw(f64::from(*o))),
        PropertyValue::Text(s) | PropertyValue::List(s) => {
            let low = s.trim().to_ascii_lowercase();
            if low.contains("across") || low == "1" {
                Some(ExpressTextLettersMode::AcrossTexts)
            } else if low.contains("per") || low == "0" {
                Some(ExpressTextLettersMode::PerText)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_rotation_order(value: &PropertyValue) -> Option<GeomEulerOrder> {
    match value {
        PropertyValue::Text(s) | PropertyValue::List(s) if !s.trim().is_empty() => {
            Some(parse_geom_euler_order(s))
        }
        PropertyValue::Option(o) => Some(parse_geom_euler_order(&o.to_string())),
        PropertyValue::Number(n) => Some(parse_geom_euler_order(&(n.round() as i64).to_string())),
        _ => None,
    }
}

/// Layers and container settings of an object that is not itself an effector: a container, a
/// plain group or a text carrying `expressProperties`.
fn push_owner(obj: &Object3D, env: &EvalEnv<'_>, section: bool, setup: &mut ExpressTextSetup) {
    let config = express_config(obj);
    let tracks = object_tracks(obj);
    let row = |key: &str| tracks.get(key).map(|t| eval_property_track(t, env));

    // `section` is true for an ExpressText+ container, the only owner of the Letters setting.
    if section
        && let Some(mode) = row(LETTERS_MODE_KEY)
            .as_ref()
            .and_then(parse_letters_mode)
            .or_else(|| config.as_ref().map(|c| c.letters_mode))
    {
        setup.letters_mode = mode;
    }
    let saved_order = config.as_ref().filter(|c| c.rotation_order != "XYZ");
    if let Some(order) = row(ROTATION_ORDER_KEY)
        .as_ref()
        .and_then(parse_rotation_order)
        .or_else(|| saved_order.map(|c| parse_geom_euler_order(&c.rotation_order)))
    {
        setup.rotation_order = order;
    }

    for effector in config.into_iter().flat_map(|c| c.effectors) {
        let kind = effector.kind;
        setup.layers.push(EtLayer {
            kind,
            tracks: tracks
                .iter()
                .filter(|(k, _)| ExpressTextEffectorKind::from_property_key(k) == Some(kind))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            base: Some(effector),
            section,
        });
    }
}

fn holds_text(graph: &EvaluatedSceneGraph3D<'_>, idx: usize) -> bool {
    matches!(graph.nodes[idx].obj.kind, Object3DKind::Text3D(_))
        || graph.nodes[idx]
            .children
            .iter()
            .any(|&c| holds_text(graph, c))
}

pub(super) fn collect_express_text(
    graph: &EvaluatedSceneGraph3D<'_>,
    node_idx: usize,
    env: &EvalEnv<'_>,
) -> ExpressTextSetup {
    let mut path = vec![node_idx];
    while let Some(parent) = graph.nodes[path[path.len() - 1]].parent {
        if path.len() > 256 {
            break;
        }
        path.push(parent);
    }

    let mut setup = ExpressTextSetup::default();
    for &idx in path.iter().rev() {
        let node = &graph.nodes[idx];
        if !node.render_enabled {
            continue;
        }
        if let Some(kind) = effector_kind(node.obj) {
            setup.layers.push(effector_layer(node.obj, kind, false));
            continue;
        }
        let container = express_sub_type(node.obj).is_some();
        push_owner(
            node.obj,
            &env.with_object(node.obj.id),
            container,
            &mut setup,
        );
        if !container {
            continue;
        }
        setup.container = Some(idx);
        // Effector children of the container that do not themselves hold texts.
        for &c in &node.children {
            if graph.nodes[c].render_enabled
                && let Some(kind) = effector_kind(graph.nodes[c].obj)
                && !holds_text(graph, c)
            {
                setup
                    .layers
                    .push(effector_layer(graph.nodes[c].obj, kind, true));
            }
        }
    }

    // Older projects set only `randomAnimationSpeed` and expect it to animate.
    for layer in &mut setup.layers {
        if layer.kind != ExpressTextEffectorKind::Random
            || layer.tracks.contains_key("randomMode")
            || layer
                .base
                .as_ref()
                .is_some_and(|b| b.tracks.contains_key("randomMode"))
        {
            continue;
        }
        let speed = match layer.tracks.get("randomAnimationSpeed") {
            Some(t) => eval_f64(t, env),
            None => layer
                .base
                .as_ref()
                .and_then(|b| b.read("randomAnimationSpeed", env.frame))
                .map_or(0.0, |v| v.as_number(0.0)),
        };
        if speed > 0.0 {
            layer
                .tracks
                .insert("randomMode".to_owned(), PropertyTrack::number(2.0));
        }
    }
    setup
}

/// Space the letter anchors of the text at `idx` live in: its parent, position and rotation.
/// `TextScaleMode::Current` has the scale baked into the anchors already.
pub(super) fn text_frame(
    graph: &EvaluatedSceneGraph3D<'_>,
    idx: usize,
    root_world: Mat4,
    mode: TextScaleMode,
) -> Mat4 {
    let node = &graph.nodes[idx];
    match mode {
        TextScaleMode::Current => {
            node.parent.map_or(root_world, |p| graph.nodes[p].world_mat)
                * Mat4::from_scale_rotation_translation(Vec3::ONE, node.local_rot, node.local_pos)
        }
        TextScaleMode::Legacy => node.world_mat,
    }
}

fn point(v: Vec3) -> [f64; 3] {
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}

impl ProjectRenderEngine {
    /// Numbers the letters of the text at `node_idx`. Across texts counts every letter under the
    /// container in outliner order.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn express_letter_run(
        &mut self,
        graph: &EvaluatedSceneGraph3D<'_>,
        setup: &ExpressTextSetup,
        node_idx: usize,
        frame: Mat4,
        root_world: Mat4,
        letters: &[zc_scene::Text3DCharacterMesh],
        env: &EvalEnv<'_>,
    ) -> LetterRun {
        let across = (setup.letters_mode == ExpressTextLettersMode::AcrossTexts)
            .then_some(setup.container)
            .flatten();
        let mut offset = 0;
        let mut texts = 1;
        let mut world: Vec<Vec3> = Vec::new();
        match across {
            None => world.extend(letters.iter().map(|l| frame.transform_point3(l.anchor_pos))),
            Some(container) => {
                texts = 0;
                let mut stack: Vec<usize> = graph.nodes[container]
                    .children
                    .iter()
                    .rev()
                    .copied()
                    .collect();
                while let Some(idx) = stack.pop() {
                    let node = &graph.nodes[idx];
                    if !node.render_enabled {
                        continue;
                    }
                    stack.extend(node.children.iter().rev().copied());
                    let Object3DKind::Text3D(data) = &node.obj.kind else {
                        continue;
                    };
                    let before = world.len();
                    if idx == node_idx {
                        offset = before;
                        world.extend(letters.iter().map(|l| frame.transform_point3(l.anchor_pos)));
                    } else {
                        let (params, options) = build_text3d_params_and_options(data, node.obj);
                        let other = self.get_or_build_text_character_meshes(
                            env.project,
                            env.plugins,
                            data.font.as_deref(),
                            &params,
                            &options,
                            node.local_scale,
                        );
                        let m = text_frame(graph, idx, root_world, options.text_scale_mode);
                        world.extend(other.iter().map(|l| m.transform_point3(l.anchor_pos)));
                    }
                    texts += usize::from(world.len() > before);
                }
            }
        }

        let inverse = frame.inverse();
        let local = |p: Vec3| {
            if inverse.is_finite() {
                inverse.transform_point3(p)
            } else {
                Vec3::ZERO
            }
        };
        let (lo, hi) = world.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), &p| (lo.min(local(p)), hi.max(local(p))),
        );
        let total = world.len();
        LetterRun {
            offset,
            list: ExpressTextLetterList {
                total,
                order: (0..total).collect(),
            },
            aux: ExpressTextEvalAux {
                rate: env.fps.max(1.0),
                extent: (total > 0).then(|| (f64::from(lo.x), f64::from(hi.x))),
                bases: Some(world.iter().map(|&p| point(p)).collect()),
                self_world: decompose_mat4_trs(frame).map(|(p, q, s)| {
                    let e = zc_geom::quat_to_euler(q, GeomEulerOrder::XYZ);
                    ExpressTextTransform {
                        position: point(p),
                        rotation: point(Vec3::new(e.x, e.y, e.z)),
                        scale: point(s),
                    }
                }),
            },
            field_from_local: across.filter(|_| texts > 1).and_then(|container| {
                let m = graph.nodes[container].world_mat.inverse() * frame;
                m.is_finite().then_some(m)
            }),
            center: (total > 0).then(|| point((lo + hi) * 0.5)),
        }
    }
}

/// Identifies a shattered letter's mesh, so it is rebuilt only when the shatter changes.
pub(super) fn hash_shatter(h: u64, p: &VoronoiGlyphParams) -> u64 {
    let h = hash_u64(hash_u64(h, p.cells as u64), p.letter_index as u64);
    [
        p.seed,
        p.scatter,
        p.distance,
        p.spin[0],
        p.spin[1],
        p.spin[2],
        p.gravity,
        p.randomness,
        p.scale,
        p.weight,
    ]
    .into_iter()
    .fold(h, hash_f64)
}

/// Breaks one letter's mesh into Voronoi pieces. Each triangle keeps its UVs and its material
/// slot (front, side or back face).
pub(super) fn shatter_letter(mesh: &MeshData, params: &VoronoiGlyphParams) -> MeshData {
    let triangles = mesh.indices.as_chunks::<3>().0;
    let mut positions = Vec::with_capacity(triangles.len() * 9);
    let mut normals = Vec::with_capacity(triangles.len() * 9);
    let mut uvs = Vec::with_capacity(triangles.len() * 6);
    for tri in triangles {
        for &i in tri {
            let v = mesh.vertices[i as usize];
            positions.extend_from_slice(&v.position);
            normals.extend_from_slice(&v.normal);
            uvs.extend_from_slice(&v.uv);
        }
    }

    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    for chunk in shatter_glyph_triangles(&positions, &normals, &uvs, None, params) {
        let posed = apply_chunk_pose_to_positions(&chunk);
        let turn = euler_to_quat(
            Vec3::new(
                chunk.rotation[0] as f32,
                chunk.rotation[1] as f32,
                chunk.rotation[2] as f32,
            ),
            GeomEulerOrder::XYZ,
        );
        for (t, &source) in chunk.source_triangles.iter().enumerate() {
            let slot = mesh.vertices[triangles[source][0] as usize].material_slot;
            for corner in 0..3 {
                let at = t * 9 + corner * 3;
                let uv = t * 6 + corner * 2;
                let normal = turn * Vec3::from_slice(&chunk.normals[at..at + 3]);
                vertices.push(Vertex3D::new(
                    [posed[at], posed[at + 1], posed[at + 2]],
                    normal.normalize_or_zero().to_array(),
                    [chunk.uvs[uv], chunk.uvs[uv + 1]],
                    slot,
                ));
            }
        }
    }
    let indices = (0..vertices.len() as u32).collect();
    MeshData::new(vertices, indices)
}

use super::*;

pub(crate) fn build_text3d_params_and_options(
    data: &zc_project::Text3DData,
    obj: &Object3D,
) -> (Text3DParams, Text3DExtendedOptions) {
    let params = Text3DParams {
        text: data.text.clone(),
        height: data.size[0].max(0.1) as f32,
        thickness: data.size[1].max(0.0) as f32,
        curve_segments: data.detail.max(1),
        bevel_enabled: data.bevel,
        bevel_thickness: data.bevel_thickness as f32,
        bevel_size: data.bevel_size as f32,
        bevel_segments: data.bevel_detail.max(1),
        align: map_text_align(data.position_mode),
        uv_mode: match obj.zoidium_uv_mode {
            ProjectCompatMode::Current => UvMode::Current,
            ProjectCompatMode::Legacy => UvMode::Legacy,
        },
        letter_spacing: data.spacing as f32,
        line_height: 1.2,
    };
    let kerning = parse_preserved_bool_flag(
        obj.preserved
            .get("kerning")
            .or_else(|| obj.preserved.get("property.kerning")),
        false,
    );
    let options = Text3DExtendedOptions {
        bevel_side: BevelSide::from_u32(data.bevel_side),
        bevel_profile: BevelProfile::from_u32(data.bevel_profile),
        bevel_tension: (data.bevel_tension as f32).clamp(0.0, 1.0),
        kerning,
        use_font_line_height: true,
        text_scale_mode: match data.text_scale_mode {
            ProjectCompatMode::Current => TextScaleMode::Current,
            ProjectCompatMode::Legacy => TextScaleMode::Legacy,
        },
    };
    (params, options)
}

pub(crate) fn build_text3d_mesh_cpu(
    obj: &Object3D,
    data: &zc_project::Text3DData,
    env: &EvalEnv<'_>,
) -> MeshData {
    let (params, options) = build_text3d_params_and_options(data, obj);
    let resolved = resolve_font_bytes(env.project, env.plugins, data.font.as_deref());
    let primary_bytes = resolved
        .as_ref()
        .map_or(DEFAULT_TTF_FONT_BYTES, ResolvedFont::as_slice);
    let cjk_fallback = if font_has_missing_glyphs(primary_bytes, &params.text) {
        resolve_system_cjk_fallback_font()
    } else {
        None
    };
    let fallback_slice = cjk_fallback.as_deref();
    build_text3d_mesh_with_fallback(primary_bytes, fallback_slice, &params, &options)
        .ok()
        .filter(|m| !m.indices.is_empty())
        .or_else(|| {
            build_text3d_mesh_with_fallback(
                DEFAULT_TTF_FONT_BYTES,
                fallback_slice,
                &params,
                &options,
            )
            .ok()
            .filter(|m| !m.indices.is_empty())
        })
        .unwrap_or_else(|| build_fallback_text_mesh_with_options(&params, &options))
}

/// Gives a glyph's bevel faces the front material, as Character Material's "Bevel: Front" does.
/// The walls span `0..=depth`; bevel faces leave that range or lie flat.
pub(crate) fn paint_bevel_as_front(mesh: &mut MeshData, depth: f32) {
    const EPSILON: f32 = 1.0e-5;
    for t in 0..mesh.indices.len() / 3 {
        let corners = [0, 1, 2].map(|c| mesh.vertices[mesh.indices[t * 3 + c] as usize]);
        if corners[0].material_slot != 1 {
            continue;
        }
        let lo = corners
            .iter()
            .fold(f32::INFINITY, |a, v| a.min(v.position[2]));
        let hi = corners
            .iter()
            .fold(f32::NEG_INFINITY, |a, v| a.max(v.position[2]));
        if hi - lo <= EPSILON || lo < -EPSILON || hi > depth + EPSILON {
            // The walls may share these vertices, so the bevel gets its own.
            for (c, mut vertex) in corners.into_iter().enumerate() {
                vertex.material_slot = 0;
                mesh.indices[t * 3 + c] = mesh.vertices.len() as u32;
                mesh.vertices.push(vertex);
            }
        }
    }
}

/// For each letter of a 3D Text, whitespace left out: where a text of that one letter with the
/// same settings has to sit, in the text's space, to draw the letter where the whole text does.
#[must_use]
pub fn text3d_letter_positions(
    project: &Project,
    plugins: &zc_plugin::PluginRegistry,
    obj: &Object3D,
) -> Vec<(char, [f64; 3])> {
    let Object3DKind::Text3D(data) = &obj.kind else {
        return Vec::new();
    };
    let (mut params, options) = build_text3d_params_and_options(data, obj);
    let build = |params: &Text3DParams| {
        let font = data.font.as_deref();
        build_text3d_character_meshes_with_fallback(
            project,
            plugins,
            font,
            params,
            &options,
            Vec3::ONE,
        )
    };
    let letters = build(&params);
    let mut alone: HashMap<char, Vec3> = HashMap::new();
    letters
        .iter()
        .filter(|l| !l.character.is_whitespace())
        .map(|l| {
            let single = *alone.entry(l.character).or_insert_with(|| {
                params.text = l.character.to_string();
                build(&params).first().map_or(Vec3::ZERO, |m| m.anchor_pos)
            });
            let at = l.anchor_pos - single;
            (
                l.character,
                [f64::from(at.x), f64::from(at.y), f64::from(at.z)],
            )
        })
        .collect()
}

pub(crate) fn build_text3d_character_meshes_with_fallback(
    project: &Project,
    plugins: &zc_plugin::PluginRegistry,
    font: Option<&str>,
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    text_scale: Vec3,
) -> Vec<zc_scene::Text3DCharacterMesh> {
    let resolved = resolve_font_bytes(project, plugins, font);
    let primary_bytes = resolved
        .as_ref()
        .map_or(DEFAULT_TTF_FONT_BYTES, ResolvedFont::as_slice);
    let cjk_fallback = if font_has_missing_glyphs(primary_bytes, &params.text) {
        resolve_system_cjk_fallback_font()
    } else {
        None
    };
    let fallback_slice = cjk_fallback.as_deref();
    zc_scene::build_text3d_character_meshes_with_fallback(
        primary_bytes,
        fallback_slice,
        params,
        options,
        text_scale,
    )
    .ok()
    .filter(|v| !v.is_empty())
    .or_else(|| {
        zc_scene::build_text3d_character_meshes_with_fallback(
            DEFAULT_TTF_FONT_BYTES,
            fallback_slice,
            params,
            options,
            text_scale,
        )
        .ok()
        .filter(|v| !v.is_empty())
    })
    .unwrap_or_default()
}

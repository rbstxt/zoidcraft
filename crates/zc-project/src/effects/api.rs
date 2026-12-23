use super::*;

/// Returns the static catalog of all 44 standard CM3 effects.
#[must_use]
pub const fn standard_effect_catalog() -> &'static [EffectDescriptor] {
    &STANDARD_EFFECTS
}

/// Returns the static catalog of Zoidium plugin effects.
#[must_use]
pub const fn zoidium_effect_catalog() -> &'static [EffectDescriptor] {
    &ZOIDIUM_EFFECTS
}

fn canonical_standard_effect_id(lower: &str) -> &str {
    match lower {
        "chromaticaberration" | "chromatic_aberration" | "chromatic-aberration" => "rgbshift",
        _ => lower,
    }
}

fn canonical_zoidium_effect_id(lower: &str) -> &str {
    match lower {
        "looks" | "vignette" => "magiclooks",
        "sglow-hq-v2-preview" => "sglow",
        "zsmb" => "smart-motion-blur-lite",
        "layer_input" => "layerinput",
        "node-effect" => "nodeeffect",
        _ => lower,
    }
}

/// Looks up an effect descriptor by ID across standard CM3 and Zoidium plugin catalogs.
#[must_use]
pub fn find_effect_descriptor(id: &str) -> Option<&'static EffectDescriptor> {
    let lower = id.to_ascii_lowercase();
    let std_canonical = canonical_standard_effect_id(&lower);
    let canonical = canonical_zoidium_effect_id(&lower);
    STANDARD_EFFECTS
        .iter()
        .chain(ZOIDIUM_EFFECTS.iter())
        .find(|desc| desc.id == lower || desc.id == std_canonical || desc.id == canonical)
}

/// Instantiates a standard CM3 effect with exact Spec 04 default parameters.
#[must_use]
pub fn create_standard_effect(id: &str) -> Option<EffectInstance> {
    let lower = id.to_ascii_lowercase();
    let canonical = canonical_standard_effect_id(&lower);
    let desc = STANDARD_EFFECTS.iter().find(|d| d.id == canonical)?;
    let params = default_standard_params(desc.id)?;
    Some(EffectInstance {
        id: Uuid::new_v4(),
        name: desc.display_name.to_owned(),
        kind: EffectKind::Standard(desc.id.to_owned()),
        enabled: PropertyTrack::option(1),
        params,
        preserved: BTreeMap::new(),
    })
}

/// Instantiates a Zoidium native plugin effect with Spec 04 default parameters.
#[must_use]
pub fn create_zoidium_effect(id: &str) -> Option<EffectInstance> {
    let lower = id.to_ascii_lowercase();
    let canonical = canonical_zoidium_effect_id(&lower);
    let desc = ZOIDIUM_EFFECTS.iter().find(|d| d.id == canonical)?;
    let mut params = default_zoidium_params(desc.id)?;
    let name = if lower == "vignette" {
        params.insert("vignetteStrength".into(), PropertyTrack::number(0.65));
        "Vignette".to_owned()
    } else {
        desc.display_name.to_owned()
    };
    Some(EffectInstance {
        id: Uuid::new_v4(),
        name,
        kind: EffectKind::Plugin {
            plugin_id: desc.plugin_id.unwrap_or("zoidium").to_owned(),
            effect_id: desc.id.to_owned(),
        },
        enabled: PropertyTrack::option(1),
        params,
        preserved: BTreeMap::new(),
    })
}

fn canonical_zoidium_effect_id_ci(id: &str) -> &str {
    if id.eq_ignore_ascii_case("looks") || id.eq_ignore_ascii_case("vignette") {
        "magiclooks"
    } else if id.eq_ignore_ascii_case("sglow-hq-v2-preview") {
        "sglow"
    } else if id.eq_ignore_ascii_case("zsmb") {
        "smart-motion-blur-lite"
    } else if id.eq_ignore_ascii_case("layer_input") {
        "layerinput"
    } else if id.eq_ignore_ascii_case("node-effect") {
        "nodeeffect"
    } else {
        id
    }
}

fn is_standard_effect_id_ci(id: &str) -> bool {
    let canonical = if id.eq_ignore_ascii_case("chromaticaberration")
        || id.eq_ignore_ascii_case("chromatic_aberration")
        || id.eq_ignore_ascii_case("chromatic-aberration")
    {
        "rgbshift"
    } else {
        id
    };
    STANDARD_EFFECTS
        .iter()
        .any(|d| d.id.eq_ignore_ascii_case(canonical))
}

/// Returns the owning Zoidium plugin ID for `id` with zero heap allocations,
/// matching the plugin resolution of [`create_effect_by_id`].
///
/// Accepts both bare IDs (e.g. `"vhs"`, `"vignette"`) and namespaced IDs
/// (e.g. `"zoidium:openzoid-legacy/vhs"`). Returns `None` for standard CM3 effects
/// and unknown effect IDs.
#[must_use]
pub fn zoidium_effect_plugin_id(id: &str) -> Option<&'static str> {
    let bare = if let Some(rest) = id.strip_prefix("zoidium:") {
        rest.split_once('/').map_or(rest, |(_, e)| e)
    } else {
        if is_standard_effect_id_ci(id) {
            return None;
        }
        id
    };
    let canonical = canonical_zoidium_effect_id_ci(bare);
    let desc = ZOIDIUM_EFFECTS
        .iter()
        .find(|d| d.id.eq_ignore_ascii_case(canonical))?;
    Some(desc.plugin_id.unwrap_or("zoidium"))
}

/// Instantiates either a standard CM3 effect or a Zoidium plugin effect by ID.
/// Accepts both bare IDs (e.g. `"vhs"`) and namespaced IDs (e.g. `"zoidium:native-fx/vhs"`).
#[must_use]
pub fn create_effect_by_id(id: &str) -> Option<EffectInstance> {
    if let Some(rest) = id.strip_prefix("zoidium:") {
        let bare = rest.split_once('/').map_or(rest, |(_, e)| e);
        return create_zoidium_effect(bare);
    }
    create_standard_effect(id).or_else(|| create_zoidium_effect(id))
}

/// Instantiates a CM3 Custom Shader effect (`type: 1`).
#[must_use]
pub fn create_custom_shader(
    name: impl Into<String>,
    frag_shader: impl Into<String>,
) -> EffectInstance {
    EffectInstance {
        id: Uuid::new_v4(),
        name: name.into(),
        kind: EffectKind::CustomShader {
            frag_shader: frag_shader.into(),
            custom_properties: Vec::new(),
        },
        enabled: PropertyTrack::option(1),
        params: BTreeMap::new(),
        preserved: BTreeMap::new(),
    }
}

/// Instantiates a CM3 Effect Group (`type: 0`).
#[must_use]
pub fn create_effect_group(name: impl Into<String>) -> EffectInstance {
    EffectInstance {
        id: Uuid::new_v4(),
        name: name.into(),
        kind: EffectKind::EffectGroup {
            custom_properties: Vec::new(),
            children: Vec::new(),
        },
        enabled: PropertyTrack::option(1),
        params: BTreeMap::new(),
        preserved: BTreeMap::new(),
    }
}

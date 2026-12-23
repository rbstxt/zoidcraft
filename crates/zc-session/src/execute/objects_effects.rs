use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use zc_plugin::catalog::ShaderPackParamKind;

use crate::Session;
use crate::commands::Command;
use crate::document::{
    SessionDocument, SessionEffect, SessionError, SessionObject3D, SessionProperty,
    SessionValueKind, TrackKind, is_valid_namespaced_plugin_effect_id, track_locked_error,
};
use crate::plugin_defaults::{
    canonicalize_object_3d_kind, default_particles_data, insert_default_expresstext_properties,
    insert_default_geometry_plus_properties, insert_default_optical_flare_properties,
    insert_default_repeater_properties, insert_default_text_plus_properties,
    insert_default_trapcode_properties, is_3d_camera_plus_kind, is_3d_container_kind,
    is_3d_expresstext_plus_kind, is_3d_optical_flare_kind, is_3d_repeater_kind,
    is_3d_text_plus_kind, is_3d_trapcode_kind, plugin_light_kind,
};
use crate::property_conv::property_track_to_session;
use crate::sync_from_project::{effect_kind_to_session_id, effect_to_session};
use crate::sync_objects_to_project::unique_object_3d_name;

type EffectPropertyMetaMap = BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>>;

struct BuiltSessionEffect {
    effect: SessionEffect,
    pack_meta: Vec<(String, BTreeMap<String, Value>)>,
    extra_meta: EffectPropertyMetaMap,
    group_children: BTreeMap<String, Vec<SessionEffect>>,
    required_plugin: Option<String>,
    extra_required_plugins: BTreeSet<String>,
}

fn reassign_effect_instance_ids(
    fx: &mut zc_project::EffectInstance,
    alloc_id: &mut impl FnMut() -> zc_project::Uuid,
) {
    fx.id = alloc_id();
    if let zc_project::EffectKind::EffectGroup { children, .. } = &mut fx.kind {
        for child in children {
            reassign_effect_instance_ids(child, alloc_id);
        }
    }
}

fn effect_instance_subtree_depth(fx: &zc_project::EffectInstance) -> usize {
    match &fx.kind {
        zc_project::EffectKind::EffectGroup { children, .. } => children
            .iter()
            .map(|c| 1 + effect_instance_subtree_depth(c))
            .max()
            .unwrap_or(0),
        _ => 0,
    }
}

impl Session {
    fn build_session_effect(
        &mut self,
        kind: String,
        name: Option<String>,
        base_group_depth: usize,
    ) -> Result<BuiltSessionEffect, SessionError> {
        let kind_trimmed = kind.trim();
        let is_custom_shader = kind_trimmed.eq_ignore_ascii_case("customshader");
        let is_effect_group = kind_trimmed.eq_ignore_ascii_case("group")
            || kind_trimmed.eq_ignore_ascii_case("effectgroup")
            || kind_trimmed.eq_ignore_ascii_case("effect_group");
        let imported_fx = if is_custom_shader || is_effect_group {
            None
        } else {
            self.plugins.find_imported_effect(kind_trimmed).cloned()
        };
        if let Some(pack_fx) = imported_fx {
            let (mut instance, mut extra_plugins, _) =
                zc_project::parse_effect_preset_json(&pack_fx.preset_json);
            reassign_effect_instance_ids(&mut instance, &mut || {
                crate::parse_uuid_or_new(&self.alloc_uuid_id())
            });
            instance.name = name.unwrap_or_else(|| pack_fx.name.clone());
            instance.preserved.insert(
                "zoidcraftPackPlugin".to_owned(),
                Value::String(pack_fx.plugin_id.clone()),
            );
            let mut group_children = BTreeMap::new();
            let mut extra_meta = BTreeMap::new();
            let session_fx = effect_to_session(&instance, &mut group_children, &mut extra_meta, 0);
            extra_plugins.remove(&pack_fx.plugin_id);
            return Ok(BuiltSessionEffect {
                effect: session_fx,
                pack_meta: Vec::new(),
                extra_meta,
                group_children,
                required_plugin: Some(pack_fx.plugin_id),
                extra_required_plugins: extra_plugins,
            });
        }
        let imported_group = if is_custom_shader || is_effect_group {
            None
        } else {
            self.plugins.find_imported_group(kind_trimmed).cloned()
        };
        if let Some(pack_group) = imported_group {
            let (mut instance, mut extra_plugins, _) =
                zc_project::parse_effect_preset_json(&pack_group.preset_json);
            let subtree_depth = effect_instance_subtree_depth(&instance);
            if base_group_depth.saturating_add(subtree_depth) >= 16 {
                return Err(SessionError::InvalidOperation(
                    "Effect Group nesting limit reached".to_owned(),
                ));
            }
            reassign_effect_instance_ids(&mut instance, &mut || {
                crate::parse_uuid_or_new(&self.alloc_uuid_id())
            });
            instance.name = name.unwrap_or_else(|| pack_group.name.clone());
            instance.preserved.insert(
                "zoidcraftPackPlugin".to_owned(),
                Value::String(pack_group.plugin_id.clone()),
            );
            let mut group_children = BTreeMap::new();
            let mut extra_meta = BTreeMap::new();
            let session_fx = effect_to_session(&instance, &mut group_children, &mut extra_meta, 0);
            extra_plugins.remove(&pack_group.plugin_id);
            return Ok(BuiltSessionEffect {
                effect: session_fx,
                pack_meta: Vec::new(),
                extra_meta,
                group_children,
                required_plugin: Some(pack_group.plugin_id),
                extra_required_plugins: extra_plugins,
            });
        }
        let api_effect_preset = if is_custom_shader || is_effect_group {
            None
        } else {
            self.plugins
                .find_api_preset(kind_trimmed, zc_plugin::manifest::PresetKind::Effects)
                .map(|(plugin, preset)| (plugin.manifest.id.clone(), (*preset).clone()))
        };
        if let Some((plugin_id, preset)) = api_effect_preset {
            let Some(preset_json) = preset.json.clone() else {
                return Err(SessionError::InvalidOperation(format!(
                    "effect preset '{}' has no JSON data",
                    preset.id
                )));
            };
            let (mut instance, mut extra_plugins, _) =
                zc_project::parse_effect_preset_json(&preset_json);
            let subtree_depth = effect_instance_subtree_depth(&instance);
            if base_group_depth.saturating_add(subtree_depth) >= 16 {
                return Err(SessionError::InvalidOperation(
                    "Effect Group nesting limit reached".to_owned(),
                ));
            }
            reassign_effect_instance_ids(&mut instance, &mut || {
                crate::parse_uuid_or_new(&self.alloc_uuid_id())
            });
            instance.name = name.unwrap_or_else(|| preset.name.clone());
            instance.preserved.insert(
                "zoidcraftPackPlugin".to_owned(),
                Value::String(plugin_id.clone()),
            );
            let mut group_children = BTreeMap::new();
            let mut extra_meta = BTreeMap::new();
            let session_fx = effect_to_session(&instance, &mut group_children, &mut extra_meta, 0);
            extra_plugins.remove(&plugin_id);
            return Ok(BuiltSessionEffect {
                effect: session_fx,
                pack_meta: Vec::new(),
                extra_meta,
                group_children,
                required_plugin: Some(plugin_id),
                extra_required_plugins: extra_plugins,
            });
        }
        let shader_pack_fx = if is_custom_shader || is_effect_group {
            None
        } else {
            self.plugins.find_shader_pack_effect(kind_trimmed)
        };
        let template = if is_custom_shader || is_effect_group || shader_pack_fx.is_some() {
            None
        } else {
            zc_project::create_effect_by_id(kind_trimmed)
        };
        if !is_custom_shader
            && !is_effect_group
            && shader_pack_fx.is_none()
            && template.is_none()
            && !is_valid_namespaced_plugin_effect_id(kind_trimmed)
        {
            return Err(SessionError::InvalidOperation(format!(
                "unknown effect kind '{kind}'"
            )));
        }
        let new_fx_id = self.alloc_uuid_id();
        let fx_name = name.unwrap_or_else(|| {
            if let Some(pack_fx) = shader_pack_fx {
                pack_fx.name.to_owned()
            } else if is_custom_shader {
                "Custom Shader".to_owned()
            } else if is_effect_group {
                "Effect Group".to_owned()
            } else {
                zc_project::find_effect_descriptor(
                    kind_trimmed
                        .strip_prefix("zoidium:")
                        .or_else(|| kind_trimmed.strip_prefix("zoidcraft:"))
                        .and_then(|rest| rest.split_once('/').map(|(_, e)| e))
                        .unwrap_or(kind_trimmed),
                )
                .map_or_else(|| kind_trimmed.to_owned(), |d| d.display_name.to_owned())
            }
        });
        let mut resolved_kind = if is_custom_shader || shader_pack_fx.is_some() {
            "customshader".to_owned()
        } else if is_effect_group {
            "effectgroup".to_owned()
        } else {
            kind_trimmed.to_owned()
        };
        let mut properties = BTreeMap::new();
        let mut pack_meta: Vec<(String, BTreeMap<String, Value>)> = Vec::new();
        properties.insert(
            "enabled".to_string(),
            SessionProperty::static_value(json!(1)),
        );
        if let Some(pack_fx) = shader_pack_fx {
            properties.insert(
                "fragShader".to_string(),
                SessionProperty::static_value_with_kind(
                    json!(pack_fx.frag_shader),
                    SessionValueKind::Text,
                ),
            );
            for param in pack_fx.params {
                let (val_kind, shader_kind_str) = match param.kind {
                    ShaderPackParamKind::Float => (SessionValueKind::Number, "slider"),
                    ShaderPackParamKind::Int => (SessionValueKind::Number, "int"),
                    ShaderPackParamKind::Bool => (SessionValueKind::Bool, "toggle"),
                    ShaderPackParamKind::Vec2 => (SessionValueKind::Vec2, "vec2"),
                    ShaderPackParamKind::Vec3 => (SessionValueKind::Vec3, "vec3"),
                    ShaderPackParamKind::Vec4 => (SessionValueKind::Vec4, "vec4"),
                    ShaderPackParamKind::Color => (SessionValueKind::Color, "color"),
                    ShaderPackParamKind::Angle => (SessionValueKind::Number, "angle"),
                    ShaderPackParamKind::Option => (SessionValueKind::Option, "dropdown"),
                };
                let mut prop =
                    SessionProperty::static_value_with_kind(param.default.to_json(), val_kind);
                prop.expression = param.expression.map(str::to_owned);
                properties.insert(param.name.to_owned(), prop);

                let mut z_shader = serde_json::Map::new();
                z_shader.insert("kind".to_owned(), json!(shader_kind_str));
                z_shader.insert("label".to_owned(), json!(param.label));
                if let Some(min) = param.min {
                    z_shader.insert("min".to_owned(), json!(min));
                }
                if let Some(max) = param.max {
                    z_shader.insert("max".to_owned(), json!(max));
                    if param.kind == ShaderPackParamKind::Option
                        && max.is_finite()
                        && (1.0..=16.0).contains(&max)
                    {
                        let count = max.round() as usize + 1;
                        let opt_items: Vec<String> =
                            (0..count).map(|i| format!("Mode {i}")).collect();
                        z_shader.insert("items".to_owned(), json!(opt_items));
                    }
                }
                let mut meta = BTreeMap::new();
                meta.insert("label".to_owned(), json!(param.label));
                meta.insert(
                    "type".to_owned(),
                    json!({
                        "dynamic": true,
                        "zoidiumShader": Value::Object(z_shader),
                    }),
                );
                pack_meta.push((param.name.to_owned(), meta));
            }
        } else if is_custom_shader {
            let default_frag = "uniform sampler2D tDiffuse;\nvarying vec2 vUv;\n\nvoid main() {\n    gl_FragColor = texture2D(tDiffuse, vUv);\n}\n";
            properties.insert(
                "fragShader".to_string(),
                SessionProperty::static_value_with_kind(
                    json!(default_frag),
                    SessionValueKind::Text,
                ),
            );
        } else if let Some(template) = template {
            resolved_kind = effect_kind_to_session_id(&template.kind);
            for (k, tr) in &template.params {
                properties.insert(k.clone(), property_track_to_session(tr));
            }
        }
        let required_plugin: Option<String> = if let Some(pack_fx) = shader_pack_fx {
            Some(pack_fx.plugin_id.to_owned())
        } else if let Some(rest) = resolved_kind
            .strip_prefix("zoidium:")
            .or_else(|| resolved_kind.strip_prefix("zoidcraft:"))
        {
            rest.split_once('/')
                .map(|(p, _)| p.to_owned())
                .filter(|p| !p.is_empty())
        } else {
            zc_project::find_effect_descriptor(&resolved_kind)
                .and_then(|d| d.plugin_id)
                .map(str::to_owned)
        };
        Ok(BuiltSessionEffect {
            effect: SessionEffect {
                id: new_fx_id,
                kind: resolved_kind,
                name: fx_name,
                source_id: None,
                pack_plugin_id: shader_pack_fx.map(|p| p.plugin_id.to_owned()),
                properties,
            },
            pack_meta,
            extra_meta: BTreeMap::new(),
            group_children: BTreeMap::new(),
            required_plugin,
            extra_required_plugins: BTreeSet::new(),
        })
    }

    pub(super) fn exec_scene_or_effect(&mut self, command: Command) -> Result<Value, SessionError> {
        match command {
            // --- Scene & Effects ---
            Command::AddObject3D {
                clip_id,
                parent_id,
                kind,
                name,
            } => {
                {
                    let (track, clip_idx) = self
                        .document
                        .find_clip_mut(&clip_id)
                        .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                    if track.locked {
                        return Err(track_locked_error(&track.name, &track.id));
                    }
                    if track.kind != TrackKind::Video || track.clips[clip_idx].kind != "scene" {
                        return Err(SessionError::InvalidOperation(format!(
                            "cannot add 3D object to non-scene clip '{clip_id}' of kind '{}'",
                            track.clips[clip_idx].kind
                        )));
                    }
                    let clip = &track.clips[clip_idx];
                    if let Some(pid) = parent_id.as_deref() {
                        let parent =
                            clip.objects_3d
                                .iter()
                                .find(|o| o.id == pid)
                                .ok_or_else(|| {
                                    SessionError::NotFound(format!(
                                        "parent 3D object '{pid}' in clip '{clip_id}'"
                                    ))
                                })?;
                        if !is_3d_container_kind(&parent.kind) {
                            return Err(SessionError::InvalidOperation(format!(
                                "cannot parent 3D object under non-group object '{pid}' of kind '{}'",
                                parent.kind
                            )));
                        }
                    }
                }
                let (canonical_kind, poly_shape_opt) = canonicalize_object_3d_kind(&kind);
                let new_obj_id = self.alloc_uuid_id();
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                let clip = &mut track.clips[clip_idx];
                let base_name = name.unwrap_or_else(|| canonical_kind.clone());
                let obj_name = unique_object_3d_name(&clip.objects_3d, &base_name);
                let mut properties = BTreeMap::new();
                properties.insert(
                    "position".to_string(),
                    SessionProperty::static_value(json!([0.0, 0.0, 0.0])),
                );
                properties.insert(
                    "rotation".to_string(),
                    SessionProperty::static_value(json!([0.0, 0.0, 0.0])),
                );
                properties.insert(
                    "scale".to_string(),
                    SessionProperty::static_value(json!([1.0, 1.0, 1.0])),
                );
                properties.insert(
                    "enabled".to_string(),
                    SessionProperty::static_value(json!(1)),
                );
                match canonical_kind.as_str() {
                    "text" | "text_3d" => {
                        properties.insert(
                            "text".to_string(),
                            SessionProperty::static_value_with_kind(
                                json!("text"),
                                SessionValueKind::Text,
                            ),
                        );
                        properties.insert(
                            "height".to_string(),
                            SessionProperty::static_value(json!(20.0)),
                        );
                        properties.insert(
                            "thickness".to_string(),
                            SessionProperty::static_value(json!(3.0)),
                        );
                        properties.insert(
                            "bevelEnabled".to_string(),
                            SessionProperty::static_value(json!(0)),
                        );
                        properties.insert(
                            "material.type".to_string(),
                            SessionProperty::static_value(json!(0)),
                        );
                        properties.insert(
                            "material.color".to_string(),
                            SessionProperty::static_value(json!([1.0, 1.0, 1.0])),
                        );
                        properties.insert(
                            "material.roughness".to_string(),
                            SessionProperty::static_value(json!(0.5)),
                        );
                        properties.insert(
                            "material.metalness".to_string(),
                            SessionProperty::static_value(json!(0.0)),
                        );
                        properties.insert(
                            "material.opacity".to_string(),
                            SessionProperty::static_value(json!(1.0)),
                        );
                    }
                    k if is_3d_repeater_kind(k) => {
                        insert_default_repeater_properties(k, &mut properties);
                    }
                    k if is_3d_text_plus_kind(k) => {
                        insert_default_text_plus_properties(k, &mut properties);
                    }
                    k if is_3d_expresstext_plus_kind(k) => {
                        insert_default_expresstext_properties(k, &mut properties);
                    }
                    k if is_3d_optical_flare_kind(k) => {
                        insert_default_optical_flare_properties(&mut properties);
                    }
                    k if plugin_light_kind(k).is_some() || k.contains("light") => {
                        let lkind = if let Some(pk) = plugin_light_kind(k) {
                            match pk {
                                zc_project::LightKind::Spot => 0,
                                zc_project::LightKind::Point => 1,
                                zc_project::LightKind::Directional => 2,
                                zc_project::LightKind::Hemisphere => 3,
                                zc_project::LightKind::Ambient => 4,
                            }
                        } else {
                            match k {
                                "point_light" => 1,
                                "directional_light" => 2,
                                "hemisphere_light" => 3,
                                "ambient_light" => 4,
                                _ => 0,
                            }
                        };
                        if matches!(lkind, 0..=2) {
                            properties.insert(
                                "position".to_string(),
                                SessionProperty::static_value_with_kind(
                                    json!([25.0, 35.0, 55.0]),
                                    SessionValueKind::Vec3,
                                ),
                            );
                        }
                        if matches!(lkind, 0 | 2) {
                            properties.insert(
                                "target".to_string(),
                                SessionProperty::static_value_with_kind(
                                    json!([0.0, 0.0, 0.0]),
                                    SessionValueKind::Vec3,
                                ),
                            );
                        }
                        properties.insert(
                            "light.kind".to_string(),
                            SessionProperty::static_value(json!(lkind)),
                        );
                        properties.insert(
                            "color".to_string(),
                            SessionProperty::static_value(json!([1.0, 1.0, 1.0])),
                        );
                        properties.insert(
                            "intensity".to_string(),
                            SessionProperty::static_value(json!(1.0)),
                        );
                        properties.insert(
                            "distance".to_string(),
                            SessionProperty::static_value(json!(0.0)),
                        );
                        properties.insert(
                            "castShadow".to_string(),
                            SessionProperty::static_value(json!(u32::from(matches!(lkind, 0..=2)))),
                        );
                        properties.insert(
                            "shadowMapSize".to_string(),
                            SessionProperty::static_value(json!(1024)),
                        );
                        properties.insert(
                            "shadowBias".to_string(),
                            SessionProperty::static_value(json!(0.002)),
                        );
                    }
                    k if is_3d_trapcode_kind(k) => {
                        insert_default_trapcode_properties(k, &mut properties);
                    }
                    k if is_3d_camera_plus_kind(k) || k.contains("camera") => {
                        properties.insert(
                            "position".to_string(),
                            SessionProperty::static_value(json!([0.0, 0.0, 80.0])),
                        );
                        properties.insert(
                            "fov".to_string(),
                            SessionProperty::static_value(json!(60.0)),
                        );
                        properties.insert(
                            "near".to_string(),
                            SessionProperty::static_value(json!(0.1)),
                        );
                        properties.insert(
                            "far".to_string(),
                            SessionProperty::static_value(json!(5000.0)),
                        );
                        properties.insert(
                            "zoom".to_string(),
                            SessionProperty::static_value(json!(1.0)),
                        );
                        if is_3d_camera_plus_kind(k) {
                            properties.insert(
                                "active".to_string(),
                                SessionProperty::static_value_with_kind(
                                    json!(1),
                                    SessionValueKind::Option,
                                ),
                            );
                            properties.insert(
                                "focalLength".to_string(),
                                SessionProperty::static_value(json!(35.0)),
                            );
                            properties.insert(
                                "filmGate".to_string(),
                                SessionProperty::static_value(json!(36.0)),
                            );
                            properties.insert(
                                "filmOffsetX".to_string(),
                                SessionProperty::static_value(json!(0.0)),
                            );
                            properties.insert(
                                "filmOffsetY".to_string(),
                                SessionProperty::static_value(json!(0.0)),
                            );
                        }
                    }
                    "particles" => {
                        let p = default_particles_data();
                        properties.insert(
                            "particles.time".to_string(),
                            property_track_to_session(&p.time),
                        );
                        properties.insert(
                            "particles.color".to_string(),
                            SessionProperty::static_value_with_kind(
                                json!(
                                    serde_json::to_string(&p.color)
                                        .unwrap_or_else(|_| "[]".to_owned())
                                ),
                                SessionValueKind::Text,
                            ),
                        );
                        properties.insert(
                            "particles.size".to_string(),
                            SessionProperty::static_value_with_kind(
                                json!(
                                    serde_json::to_string(&p.size)
                                        .unwrap_or_else(|_| "[]".to_owned())
                                ),
                                SessionValueKind::Text,
                            ),
                        );
                        properties.insert(
                            "particles.number".to_string(),
                            SessionProperty::static_value(json!(p.number)),
                        );
                        properties.insert(
                            "particles.rate".to_string(),
                            SessionProperty::static_value(json!(p.rate)),
                        );
                        properties.insert(
                            "particles.lifetime".to_string(),
                            SessionProperty::static_value(json!(p.lifetime)),
                        );
                        properties.insert(
                            "particles.pspread".to_string(),
                            SessionProperty::static_value_with_kind(
                                json!(p.pspread),
                                SessionValueKind::Vec3,
                            ),
                        );
                        properties.insert(
                            "particles.vspread".to_string(),
                            SessionProperty::static_value_with_kind(
                                json!(p.vspread),
                                SessionValueKind::Vec3,
                            ),
                        );
                        properties.insert(
                            "particles.blending".to_string(),
                            SessionProperty::static_value_with_kind(
                                json!(p.blending),
                                SessionValueKind::Option,
                            ),
                        );
                        if let Some(preset) = p.sprite_preset {
                            properties.insert(
                                "particles.spritePreset".to_string(),
                                SessionProperty::static_value_with_kind(
                                    json!(preset),
                                    SessionValueKind::Text,
                                ),
                            );
                        }
                    }
                    "group" => {}
                    k if (k.starts_with("zoidium:") || k.starts_with("zoidcraft:"))
                        && !k.starts_with("zoidium:geometry-plus/") => {}
                    _ => {
                        match canonical_kind.as_str() {
                            "box" | "shape.box" => {
                                properties.insert(
                                    "box_size".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([10.0, 10.0, 10.0]),
                                        SessionValueKind::Vec3,
                                    ),
                                );
                            }
                            "sphere" | "shape.sphere" => {
                                properties.insert(
                                    "sphere_size".to_string(),
                                    SessionProperty::static_value(json!(5.0)),
                                );
                                properties.insert(
                                    "sphere_detail".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([24.0, 16.0]),
                                        SessionValueKind::Vec2,
                                    ),
                                );
                            }
                            "cylinder" | "shape.cylinder" => {
                                properties.insert(
                                    "cylinder_size".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([5.0, 5.0, 10.0]),
                                        SessionValueKind::Vec3,
                                    ),
                                );
                                properties.insert(
                                    "cylinder_detail".to_string(),
                                    SessionProperty::static_value(json!(24)),
                                );
                                // CM3 polarity: 0 => open_ended = true, 1 => closed (open_ended = false).
                                properties.insert(
                                    "cylinder_openEnded".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!(1),
                                        SessionValueKind::Option,
                                    ),
                                );
                            }
                            "rectangle" | "shape.rectangle" => {
                                properties.insert(
                                    "rect_size".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([10.0, 10.0]),
                                        SessionValueKind::Vec2,
                                    ),
                                );
                            }
                            "circle" | "shape.circle" => {
                                properties.insert(
                                    "circle_size".to_string(),
                                    SessionProperty::static_value(json!(5.0)),
                                );
                                properties.insert(
                                    "circle_detail".to_string(),
                                    SessionProperty::static_value(json!(32)),
                                );
                            }
                            "donut" | "shape.donut" => {
                                properties.insert(
                                    "donut_size".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([5.0, 2.0]),
                                        SessionValueKind::Vec2,
                                    ),
                                );
                                properties.insert(
                                    "donut_detail".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([16.0, 32.0]),
                                        SessionValueKind::Vec2,
                                    ),
                                );
                            }
                            "wire" | "shape.wire" => {
                                properties.insert(
                                    "path_size".to_string(),
                                    SessionProperty::static_value_with_kind(
                                        json!([10.0, 10.0, 10.0]),
                                        SessionValueKind::Vec3,
                                    ),
                                );
                                properties.insert(
                                    "path_thickness".to_string(),
                                    SessionProperty::static_value(json!(0.6)),
                                );
                                properties.insert(
                                    "path_loops".to_string(),
                                    SessionProperty::static_value(json!(3)),
                                );
                                properties.insert(
                                    "path_detail".to_string(),
                                    SessionProperty::static_value(json!(24)),
                                );
                                properties.insert(
                                    "path_innerDetail".to_string(),
                                    SessionProperty::static_value(json!(12)),
                                );
                            }
                            _ => {}
                        }
                        insert_default_geometry_plus_properties(&canonical_kind, &mut properties);
                        if let Some(shape_idx) = poly_shape_opt {
                            properties.insert(
                                "polyhedron.shape".to_string(),
                                SessionProperty::static_value_with_kind(
                                    json!(shape_idx),
                                    SessionValueKind::Option,
                                ),
                            );
                        }
                        properties.insert(
                            "material.type".to_string(),
                            SessionProperty::static_value(json!(3)),
                        );
                        properties.insert(
                            "material.color".to_string(),
                            SessionProperty::static_value(json!([1.0, 1.0, 1.0])),
                        );
                        properties.insert(
                            "material.roughness".to_string(),
                            SessionProperty::static_value(json!(0.5)),
                        );
                        properties.insert(
                            "material.metalness".to_string(),
                            SessionProperty::static_value(json!(0.2)),
                        );
                        properties.insert(
                            "material.opacity".to_string(),
                            SessionProperty::static_value(json!(1.0)),
                        );
                    }
                }

                clip.objects_3d.push(SessionObject3D {
                    id: new_obj_id.clone(),
                    parent_id: parent_id.clone(),
                    kind: canonical_kind.clone(),
                    name: obj_name.clone(),
                    source_id: None,
                    properties,
                });
                Ok(json!({
                    "clip_id": clip_id,
                    "object_id": new_obj_id,
                    "parent_id": parent_id,
                    "kind": canonical_kind,
                    "name": obj_name,
                }))
            }
            Command::DeleteObject3D { clip_id, object_id } => {
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                if track.locked {
                    return Err(track_locked_error(&track.name, &track.id));
                }
                let clip = &mut track.clips[clip_idx];
                if !clip.objects_3d.iter().any(|o| o.id == object_id) {
                    return Err(SessionError::NotFound(format!(
                        "3D object '{object_id}' in clip '{clip_id}'"
                    )));
                }

                // Collect target and all descendants.
                let mut to_remove = BTreeSet::new();
                to_remove.insert(object_id.clone());
                loop {
                    let prev_len = to_remove.len();
                    for obj in &clip.objects_3d {
                        if let Some(pid) = obj.parent_id.as_ref()
                            && to_remove.contains(pid)
                        {
                            to_remove.insert(obj.id.clone());
                        }
                    }
                    if to_remove.len() == prev_len {
                        break;
                    }
                }

                clip.objects_3d.retain(|o| !to_remove.contains(&o.id));
                for removed_id in &to_remove {
                    self.selection.prune_object_3d(removed_id);
                }
                Ok(json!({
                    "clip_id": clip_id,
                    "deleted_object_ids": to_remove,
                }))
            }
            Command::DuplicateObject3D { clip_id, object_id } => {
                // Collect root object and all descendants in order, then allocate fresh UUIDs for all.
                let subtree_indices: Vec<usize> = {
                    let (track, clip_idx) = self
                        .document
                        .find_clip_mut(&clip_id)
                        .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                    if track.locked {
                        return Err(track_locked_error(&track.name, &track.id));
                    }
                    let clip = &track.clips[clip_idx];
                    if !clip.objects_3d.iter().any(|o| o.id == object_id) {
                        return Err(SessionError::NotFound(format!(
                            "3D object '{object_id}' in clip '{clip_id}'"
                        )));
                    }
                    let mut in_subtree = BTreeSet::new();
                    in_subtree.insert(object_id.clone());
                    loop {
                        let prev = in_subtree.len();
                        for obj in &clip.objects_3d {
                            if let Some(pid) = obj.parent_id.as_ref()
                                && in_subtree.contains(pid)
                            {
                                in_subtree.insert(obj.id.clone());
                            }
                        }
                        if in_subtree.len() == prev {
                            break;
                        }
                    }
                    clip.objects_3d
                        .iter()
                        .enumerate()
                        .filter_map(|(i, o)| in_subtree.contains(&o.id).then_some(i))
                        .collect()
                };

                let mut id_remap = BTreeMap::new();
                let mut cloned_nodes: Vec<SessionObject3D> =
                    Vec::with_capacity(subtree_indices.len());
                {
                    let (_, clip_idx) = self
                        .document
                        .find_clip_mut(&clip_id)
                        .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                    let clip =
                        &self
                            .document
                            .find_clip_location(&clip_id)
                            .map(|(k, ti, _)| match k {
                                TrackKind::Video => &self.document.video_tracks[ti].clips[clip_idx],
                                TrackKind::Audio => &self.document.audio_tracks[ti].clips[clip_idx],
                            });
                    if let Some(clip) = clip {
                        for &idx in &subtree_indices {
                            cloned_nodes.push(clip.objects_3d[idx].clone());
                        }
                    }
                }
                for node in &cloned_nodes {
                    let fresh = self.alloc_uuid_id();
                    id_remap.insert(node.id.clone(), fresh);
                }
                let new_obj_id = id_remap
                    .get(&object_id)
                    .cloned()
                    .unwrap_or_else(|| self.alloc_uuid_id());
                for node in &mut cloned_nodes {
                    let old_id = node.id.clone();
                    node.source_id = Some(old_id.clone());
                    if let Some(mapped) = id_remap.get(&old_id) {
                        node.id = mapped.clone();
                    }
                    if old_id != object_id
                        && let Some(pid) = node.parent_id.as_ref()
                        && let Some(mapped_p) = id_remap.get(pid)
                    {
                        node.parent_id = Some(mapped_p.clone());
                    }
                }
                let insert_pos = subtree_indices.last().map_or(0, |&last| last + 1);
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                let clip = &mut track.clips[clip_idx];
                let insert_at = insert_pos.min(clip.objects_3d.len());
                for (offset, node) in cloned_nodes.into_iter().enumerate() {
                    clip.objects_3d.insert(insert_at + offset, node);
                }
                Ok(json!({
                    "clip_id": clip_id,
                    "object_id": new_obj_id,
                    "source_object_id": object_id,
                }))
            }
            Command::ReorderObject3D {
                clip_id,
                object_id,
                parent_id,
                index,
            } => {
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                if track.locked {
                    return Err(track_locked_error(&track.name, &track.id));
                }
                let clip = &mut track.clips[clip_idx];
                let pos = clip
                    .objects_3d
                    .iter()
                    .position(|o| o.id == object_id)
                    .ok_or_else(|| {
                        SessionError::NotFound(format!(
                            "3D object '{object_id}' in clip '{clip_id}'"
                        ))
                    })?;

                // Spec 01 §4.7: reject dropping an ancestor into itself or any of its descendants,
                // and reject parenting under non-Group objects whose children cannot be persisted.
                if let Some(target_parent) = parent_id.as_deref() {
                    if target_parent == object_id {
                        return Err(SessionError::CycleDetected(format!(
                            "cannot parent 3D object '{object_id}' to itself"
                        )));
                    }
                    let parent = clip
                        .objects_3d
                        .iter()
                        .find(|o| o.id == target_parent)
                        .ok_or_else(|| {
                            SessionError::NotFound(format!(
                                "parent 3D object '{target_parent}' in clip '{clip_id}'"
                            ))
                        })?;
                    if !is_3d_container_kind(&parent.kind) {
                        return Err(SessionError::InvalidOperation(format!(
                            "cannot parent 3D object under non-group object '{target_parent}' of kind '{}'",
                            parent.kind
                        )));
                    }
                    let mut cursor = Some(target_parent.to_string());
                    let mut hops = 0_usize;
                    while let Some(curr) = cursor {
                        if curr == object_id {
                            return Err(SessionError::CycleDetected(format!(
                                "cannot move ancestor '{object_id}' into descendant '{target_parent}'"
                            )));
                        }
                        hops += 1;
                        if hops > clip.objects_3d.len() {
                            return Err(SessionError::CycleDetected(
                                "existing parent cycle encountered".to_string(),
                            ));
                        }
                        cursor = clip
                            .objects_3d
                            .iter()
                            .find(|o| o.id == curr)
                            .and_then(|o| o.parent_id.clone());
                    }
                }

                let mut obj = clip.objects_3d.remove(pos);
                obj.parent_id = parent_id.clone();
                let insert_at = index.min(clip.objects_3d.len());
                clip.objects_3d.insert(insert_at, obj);
                Ok(json!({
                    "clip_id": clip_id,
                    "object_id": object_id,
                    "parent_id": parent_id,
                    "index": insert_at,
                }))
            }
            Command::AddEffect {
                clip_id,
                kind,
                name,
            } => {
                {
                    let (track, _) = self
                        .document
                        .find_clip_mut(&clip_id)
                        .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                    if track.locked {
                        return Err(track_locked_error(&track.name, &track.id));
                    }
                    if track.kind != TrackKind::Video {
                        return Err(SessionError::InvalidOperation(format!(
                            "cannot add effect to audio clip '{clip_id}'"
                        )));
                    }
                }
                let built = self.build_session_effect(kind, name, 0)?;
                let new_fx_id = built.effect.id.clone();
                let resolved_kind = built.effect.kind.clone();
                let fx_name = built.effect.name.clone();
                {
                    let (track, clip_idx) = self
                        .document
                        .find_clip_mut(&clip_id)
                        .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                    let clip = &mut track.clips[clip_idx];
                    clip.effects.push(built.effect);
                }
                for (prop_name, meta) in built.pack_meta {
                    self.document
                        .set_property_metadata(new_fx_id.clone(), prop_name, meta);
                }
                for (target_id, props_map) in built.extra_meta {
                    for (prop_name, meta) in props_map {
                        self.document
                            .set_property_metadata(target_id.clone(), prop_name, meta);
                    }
                }
                for (parent_id, children) in built.group_children {
                    self.document
                        .effect_group_children
                        .insert(parent_id, children);
                }
                // Auto-enable required built-in plugin atomically inside this undo snapshot
                // (matching `clipboard.paste_pz_json`).
                if let Some(plugin_id) = built.required_plugin {
                    let _ = self.enable_plugin_requirement(&plugin_id);
                }
                for plugin_id in built.extra_required_plugins {
                    let _ = self.enable_plugin_requirement(&plugin_id);
                }
                Ok(json!({
                    "clip_id": clip_id,
                    "effect_id": new_fx_id,
                    "kind": resolved_kind,
                    "name": fx_name,
                }))
            }
            Command::AddEffectToGroup {
                clip_id,
                group_id,
                kind,
                name,
            } => {
                {
                    let (track, _) = self
                        .document
                        .find_clip_mut(&clip_id)
                        .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                    if track.locked {
                        return Err(track_locked_error(&track.name, &track.id));
                    }
                    if track.kind != TrackKind::Video {
                        return Err(SessionError::InvalidOperation(format!(
                            "cannot add effect to audio clip '{clip_id}'"
                        )));
                    }
                }
                if !document_clip_contains_effect(&self.document, &clip_id, &group_id) {
                    return Err(SessionError::NotFound(format!(
                        "effect group '{group_id}' in clip '{clip_id}'"
                    )));
                }
                let group = self
                    .document
                    .find_effect(&group_id)
                    .ok_or_else(|| SessionError::NotFound(format!("effect '{group_id}'")))?;
                if !matches!(
                    group.kind.as_str(),
                    "group" | "effectgroup" | "effect_group"
                ) {
                    return Err(SessionError::InvalidOperation(format!(
                        "effect '{group_id}' is not an Effect Group"
                    )));
                }
                let Some(group_depth) =
                    document_clip_effect_depth(&self.document, &clip_id, &group_id)
                else {
                    return Err(SessionError::InvalidOperation(
                        "Effect Group nesting limit reached".to_owned(),
                    ));
                };
                if group_depth >= 16 {
                    return Err(SessionError::InvalidOperation(
                        "Effect Group nesting limit reached".to_owned(),
                    ));
                }
                let built = self.build_session_effect(kind, name, group_depth + 1)?;
                let new_fx_id = built.effect.id.clone();
                let resolved_kind = built.effect.kind.clone();
                let fx_name = built.effect.name.clone();
                self.document
                    .effect_group_children
                    .entry(group_id.clone())
                    .or_default()
                    .push(built.effect);
                for (prop_name, meta) in built.pack_meta {
                    self.document
                        .set_property_metadata(new_fx_id.clone(), prop_name, meta);
                }
                for (target_id, props_map) in built.extra_meta {
                    for (prop_name, meta) in props_map {
                        self.document
                            .set_property_metadata(target_id.clone(), prop_name, meta);
                    }
                }
                for (parent_id, children) in built.group_children {
                    self.document
                        .effect_group_children
                        .insert(parent_id, children);
                }
                if let Some(plugin_id) = built.required_plugin {
                    let _ = self.enable_plugin_requirement(&plugin_id);
                }
                for plugin_id in built.extra_required_plugins {
                    let _ = self.enable_plugin_requirement(&plugin_id);
                }
                Ok(json!({
                    "clip_id": clip_id,
                    "group_id": group_id,
                    "effect_id": new_fx_id,
                    "kind": resolved_kind,
                    "name": fx_name,
                }))
            }
            Command::DeleteEffect { clip_id, effect_id } => {
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                if track.locked {
                    return Err(track_locked_error(&track.name, &track.id));
                }
                let clip = &mut track.clips[clip_idx];
                let pos = clip
                    .effects
                    .iter()
                    .position(|e| e.id == effect_id)
                    .ok_or_else(|| {
                        SessionError::NotFound(format!("effect '{effect_id}' in clip '{clip_id}'"))
                    })?;
                let removed = clip.effects.remove(pos);
                self.selection.prune_effect(&removed.id);
                Ok(json!({
                    "clip_id": clip_id,
                    "deleted_effect_id": removed.id,
                }))
            }
            Command::DuplicateEffect { clip_id, effect_id } => {
                let new_fx_id = self.alloc_uuid_id();
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                if track.locked {
                    return Err(track_locked_error(&track.name, &track.id));
                }
                let clip = &mut track.clips[clip_idx];
                let pos = clip
                    .effects
                    .iter()
                    .position(|e| e.id == effect_id)
                    .ok_or_else(|| {
                        SessionError::NotFound(format!("effect '{effect_id}' in clip '{clip_id}'"))
                    })?;
                let mut cloned = clip.effects[pos].clone();
                cloned.source_id = Some(cloned.id.clone());
                cloned.id = new_fx_id.clone();
                clip.effects.insert(pos + 1, cloned);
                Ok(json!({
                    "clip_id": clip_id,
                    "effect_id": new_fx_id,
                    "source_effect_id": effect_id,
                }))
            }
            Command::ReorderEffect {
                clip_id,
                effect_id,
                index,
            } => {
                let (track, clip_idx) = self
                    .document
                    .find_clip_mut(&clip_id)
                    .ok_or_else(|| SessionError::NotFound(format!("clip '{clip_id}'")))?;
                if track.locked {
                    return Err(track_locked_error(&track.name, &track.id));
                }
                let clip = &mut track.clips[clip_idx];
                let pos = clip
                    .effects
                    .iter()
                    .position(|e| e.id == effect_id)
                    .ok_or_else(|| {
                        SessionError::NotFound(format!("effect '{effect_id}' in clip '{clip_id}'"))
                    })?;
                let fx = clip.effects.remove(pos);
                let insert_at = index.min(clip.effects.len());
                clip.effects.insert(insert_at, fx);
                Ok(json!({
                    "clip_id": clip_id,
                    "effect_id": effect_id,
                    "index": insert_at,
                }))
            }
            Command::SetEffectsBypassed {
                clip_id,
                effect_ids,
                bypassed,
            } => {
                if effect_ids.is_empty() {
                    return Err(SessionError::InvalidArgument(
                        "effect_ids cannot be empty".to_owned(),
                    ));
                }
                let mut clip_found = false;
                let mut clip_locked: Option<(String, String)> = None;
                for track in &self.document.video_tracks {
                    if track.clips.iter().any(|clip| clip.id == clip_id) {
                        clip_found = true;
                        if track.locked {
                            clip_locked = Some((track.name.clone(), track.id.clone()));
                        }
                        break;
                    }
                }
                if !clip_found {
                    return Err(SessionError::NotFound(format!("clip '{clip_id}'")));
                }
                if let Some((track_name, track_id)) = clip_locked {
                    return Err(track_locked_error(&track_name, &track_id));
                }
                for effect_id in &effect_ids {
                    if !document_clip_contains_effect(&self.document, &clip_id, effect_id) {
                        return Err(SessionError::NotFound(format!(
                            "effect '{effect_id}' in clip '{clip_id}'"
                        )));
                    }
                }
                let mut uuids = Vec::with_capacity(effect_ids.len());
                for raw in &effect_ids {
                    uuids.push(zc_project::Uuid::parse_str(raw.trim()).map_err(|_| {
                        SessionError::InvalidArgument(format!(
                            "effect_id '{raw}' is not a valid UUID"
                        ))
                    })?);
                }
                let seq = self.active_sequence_mut();
                let mut changed = 0usize;
                for uuid in uuids {
                    if bypassed {
                        changed += usize::from(seq.bypassed_effects.insert(uuid));
                    } else {
                        changed += usize::from(seq.bypassed_effects.remove(&uuid));
                    }
                }
                self.playback.bump_epoch();
                Ok(json!({
                    "clip_id": clip_id,
                    "effect_ids": effect_ids,
                    "bypassed": bypassed,
                    "changed": changed,
                }))
            }
            _ => unreachable!("dispatched by execute_inner"),
        }
    }
}

fn session_effect_tree_contains(
    document: &SessionDocument,
    root_effect_id: &str,
    target_effect_id: &str,
    depth: usize,
) -> bool {
    if depth >= 16 {
        return false;
    }
    document
        .effect_children(root_effect_id)
        .iter()
        .any(|child| {
            child.id == target_effect_id
                || session_effect_tree_contains(document, &child.id, target_effect_id, depth + 1)
        })
}

fn session_effect_depth_in_tree(
    document: &SessionDocument,
    root_effect_id: &str,
    target_effect_id: &str,
    depth: usize,
) -> Option<usize> {
    if depth > 16 {
        return None;
    }
    for child in document.effect_children(root_effect_id) {
        if child.id == target_effect_id {
            return Some(depth);
        }
        if let Some(found) =
            session_effect_depth_in_tree(document, &child.id, target_effect_id, depth + 1)
        {
            return Some(found);
        }
    }
    None
}

fn document_clip_effect_depth(
    document: &SessionDocument,
    clip_id: &str,
    effect_id: &str,
) -> Option<usize> {
    for track in &document.video_tracks {
        for clip in &track.clips {
            if clip.id != clip_id {
                continue;
            }
            for fx in &clip.effects {
                if fx.id == effect_id {
                    return Some(0);
                }
                if let Some(depth) = session_effect_depth_in_tree(document, &fx.id, effect_id, 1) {
                    return Some(depth);
                }
            }
        }
    }
    None
}

fn document_clip_contains_effect(
    document: &SessionDocument,
    clip_id: &str,
    effect_id: &str,
) -> bool {
    document.video_tracks.iter().any(|track| {
        track.clips.iter().any(|clip| {
            clip.id == clip_id
                && clip.effects.iter().any(|fx| {
                    fx.id == effect_id
                        || session_effect_tree_contains(document, &fx.id, effect_id, 0)
                })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_object_3d_populates_geometry_plus_lathe_and_superquadric_defaults() {
        let mut session = Session::new();
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();

        let lathe_res = session
            .execute(Command::AddObject3D {
                clip_id: clip_id.clone(),
                parent_id: None,
                kind: "zoidium:geometry-plus/lathe".to_owned(),
                name: Some("Vase".to_owned()),
            })
            .expect("add lathe");
        let lathe_id = lathe_res["object_id"].as_str().expect("lathe id");

        let sq_res = session
            .execute(Command::AddObject3D {
                clip_id: clip_id.clone(),
                parent_id: None,
                kind: "zoidium:geometry-plus/superquadric".to_owned(),
                name: Some("Superball".to_owned()),
            })
            .expect("add superquadric");
        let sq_id = sq_res["object_id"].as_str().expect("sq id");

        let clip = &session.document().video_tracks[0].clips[0];
        let lathe = clip
            .objects_3d
            .iter()
            .find(|o| o.id == lathe_id)
            .expect("lathe object");
        assert!(lathe.properties.contains_key("lathe.points"));
        assert_eq!(lathe.properties["lathe.segments"].default_value, json!(24));
        assert_eq!(
            lathe.properties["lathe.phiLength"].default_value,
            json!(360.0)
        );
        assert!(lathe.properties.contains_key("material.color"));

        let sq = clip
            .objects_3d
            .iter()
            .find(|o| o.id == sq_id)
            .expect("superquadric object");
        assert_eq!(
            sq.properties["superquadric.radius"].default_value,
            json!([10.0, 10.0, 10.0])
        );
        assert_eq!(
            sq.properties["superquadric.eastWest"].default_value,
            json!(1.0)
        );
        assert_eq!(
            sq.properties["superquadric.northSouth"].default_value,
            json!(1.0)
        );
        assert!(sq.properties.contains_key("material.color"));
    }

    #[test]
    fn add_effect_instantiates_enabled_shader_pack_effect_with_glsl_params_and_metadata() {
        let mut session = Session::new();
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();

        // Disabled Shader Pack effect (bare ID) is rejected before enabling the pack.
        let disabled_err = session.execute(Command::AddEffect {
            clip_id: clip_id.clone(),
            kind: "afterclip-warp-wavy-extended".to_owned(),
            name: None,
        });
        assert!(
            disabled_err.is_err(),
            "bare Shader Pack ID must fail while its pack plugin is disabled"
        );

        // Enable `afterclip` and instantiate via namespaced ID.
        session
            .execute(Command::EnablePlugin {
                plugin_id: "afterclip".to_owned(),
            })
            .expect("enable afterclip");

        let res = session
            .execute(Command::AddEffect {
                clip_id: clip_id.clone(),
                kind: "zoidcraft:afterclip/afterclip-warp-wavy-extended".to_owned(),
                name: None,
            })
            .expect("add afterclip shader pack effect");
        assert_eq!(res["kind"], json!("customshader"));
        let fx_id = res["effect_id"].as_str().expect("effect id").to_owned();

        let fx = session.document().video_tracks[0].clips[0]
            .effects
            .iter()
            .find(|e| e.id == fx_id)
            .expect("created effect");
        assert_eq!(fx.kind, "customshader");
        let frag = fx.properties["fragShader"]
            .default_value
            .as_str()
            .expect("fragShader string");
        assert!(frag.contains("gl_FragColor"));
        assert_eq!(
            fx.properties["Time"].expression.as_deref(),
            Some("time"),
            "Shader Pack parameter expression must be populated"
        );
        let time_meta = session
            .document()
            .property_metadata(&fx_id, "Time")
            .expect("Time metadata");
        assert_eq!(time_meta["label"], json!("Time"));
        assert_eq!(time_meta["type"]["zoidiumShader"]["kind"], json!("slider"));
    }
}

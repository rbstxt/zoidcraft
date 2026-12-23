//! Application-facing plugin geometry provider: resolves API-1 geometry contributions from
//! the plugin registry snapshot of the frame being rendered, runs the sandboxed module through
//! `zc-plugin-host` and caches meshes keyed by
//! `(plugin id, version, function, properties, frame only with usesTime)`.
//!
//! One provider instance is shared across the preview worker, the export workers and the UI
//! thread of an application. Module execution never happens on the UI thread: the UI only
//! reads cache entries the render workers already produced (for error display).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use zc_plugin::{GeometryContribution, LoadedApiPlugin, PluginRegistry};
use zc_render::{PluginGeometryError, PluginGeometryProvider, mesh_data_from_plugin_geometry};
use zc_scene::MeshData;

use crate::ModuleRuntime;
use crate::plugin_modules::coerce_plugin_properties;

/// Maximum number of cached plugin geometry meshes (a few heavy meshes can be large).
const MAX_CACHED_PLUGIN_MESHES: usize = 64;

type MeshKey = (String, String, String, u64);

#[derive(Default)]
struct ProviderInner {
    runtime: ModuleRuntime,
    meshes: BTreeMap<MeshKey, MeshCacheEntry>,
    /// Most recent build failure per contribution id, for the object inspector.
    errors: BTreeMap<String, String>,
    tick: u64,
}

struct MeshCacheEntry {
    result: Result<Arc<MeshData>, String>,
    last_used: u64,
}

/// Shared plugin geometry provider installed on every render engine of the application.
#[derive(Default)]
pub struct PluginModuleGeometryProvider {
    inner: Mutex<ProviderInner>,
}

impl PluginModuleGeometryProvider {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Most recent module failure for one contribution, if any. Used only for display;
    /// never triggers a module run itself.
    #[must_use]
    pub fn last_error(&self, contribution_id: &str) -> Option<String> {
        self.inner.lock().ok()?.errors.get(contribution_id).cloned()
    }

    /// Snapshot of the most recent build failure per contribution id, for error display.
    #[must_use]
    pub fn errors_snapshot(&self) -> BTreeMap<String, String> {
        self.inner
            .lock()
            .map(|inner| inner.errors.clone())
            .unwrap_or_default()
    }

    /// Drops every cached mesh and module, e.g. when plugins are installed or removed.
    /// Version-keyed entries would expire on their own; this keeps memory bounded.
    pub fn clear(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.meshes.clear();
            inner.errors.clear();
        }
    }
}

fn resolve_geometry<'a>(
    plugins: &'a PluginRegistry,
    contribution_id: &str,
) -> Option<(&'a LoadedApiPlugin, &'a GeometryContribution)> {
    let (plugin_id, contribution) = contribution_id.split_once('/')?;
    if !plugins.is_enabled(plugin_id) {
        return None;
    }
    let plugin = plugins.api_plugin(plugin_id)?;
    let geometry = plugin
        .manifest
        .contributes
        .geometry
        .iter()
        .find(|g| g.id == contribution)?;
    Some((plugin, geometry))
}

fn fnv1a(parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

impl PluginGeometryProvider for PluginModuleGeometryProvider {
    fn plugin_geometry_code_salt(&self, plugins: &PluginRegistry, contribution_id: &str) -> u64 {
        let Some((plugin, geometry)) = resolve_geometry(plugins, contribution_id) else {
            return 0;
        };
        let call = &geometry.run;
        fnv1a(&[&plugin.manifest.version, &call.module, &call.function])
    }

    fn plugin_geometry_uses_time(&self, plugins: &PluginRegistry, contribution_id: &str) -> bool {
        resolve_geometry(plugins, contribution_id).is_some_and(|(_, geometry)| geometry.uses_time)
    }

    fn build_plugin_geometry(
        &self,
        plugins: &PluginRegistry,
        contribution_id: &str,
        properties: &BTreeMap<String, Value>,
        frame: f64,
        fps: f64,
    ) -> Result<Arc<MeshData>, PluginGeometryError> {
        let Some((plugin, geometry)) = resolve_geometry(plugins, contribution_id) else {
            return Err(PluginGeometryError::Missing);
        };
        let call = &geometry.run;

        // Schema coercion (defaults, clamping, wrong types) happens once per input here, so
        // sparsely stored objects behave exactly like fully populated ones.
        let coerced = coerce_plugin_properties(properties, &geometry.properties)
            .map_err(|err| PluginGeometryError::Failed(err.to_string()))?;
        let properties_json = serde_json::to_string(&coerced)
            .map_err(|err| PluginGeometryError::Failed(err.to_string()))?;
        let frame_key = if geometry.uses_time {
            frame.to_bits()
        } else {
            0
        };
        let key: MeshKey = (
            contribution_id.to_owned(),
            plugin.manifest.version.clone(),
            properties_json.clone(),
            frame_key,
        );

        let mut inner = self
            .inner
            .lock()
            .map_err(|_| PluginGeometryError::Failed("provider lock poisoned".to_owned()))?;
        inner.tick = inner.tick.wrapping_add(1);
        let tick = inner.tick;
        if let Some(entry) = inner.meshes.get_mut(&key) {
            entry.last_used = tick;
            return entry.result.clone().map_err(PluginGeometryError::Failed);
        }

        let result = build_mesh_uncached(
            &mut inner.runtime,
            plugin,
            &call.module,
            &call.function,
            &properties_json,
            frame,
            fps,
        );
        match &result {
            Ok(_) => {
                inner.errors.remove(contribution_id);
            }
            Err(message) => {
                inner
                    .errors
                    .insert(contribution_id.to_owned(), message.clone());
            }
        }
        let entry = MeshCacheEntry {
            result: result.clone(),
            last_used: tick,
        };
        inner.meshes.insert(key, entry);
        while inner.meshes.len() > MAX_CACHED_PLUGIN_MESHES {
            if let Some(oldest) = inner
                .meshes
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            {
                inner.meshes.remove(&oldest);
            } else {
                break;
            }
        }
        result.map_err(PluginGeometryError::Failed)
    }
}

fn build_mesh_uncached(
    runtime: &mut ModuleRuntime,
    plugin: &LoadedApiPlugin,
    module_name: &str,
    function: &str,
    properties_json: &str,
    frame: f64,
    fps: f64,
) -> Result<Arc<MeshData>, String> {
    let properties: Value = serde_json::from_str(properties_json)
        .map_err(|err| format!("property serialization failed: {err}"))?;
    let header = serde_json::json!({
        "properties": properties,
        "frame": frame,
        "fps": fps,
    });
    let module = runtime
        .module_for(plugin, module_name)
        .map_err(|err| err.to_string())?;
    let output = module
        .call(function, &header, &[], zc_plugin_host::Limits::default())
        .map_err(|err| err.to_string())?;
    let mesh = zc_plugin_host::decode_geometry_output(&output).map_err(|err| err.to_string())?;
    Ok(Arc::new(mesh_data_from_plugin_geometry(
        &mesh.positions,
        mesh.normals.as_deref(),
        mesh.uvs.as_deref(),
        mesh.colors.as_deref(),
        &mesh.indices,
    )))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use serde_json::json;
    use zc_plugin::{PluginValidationHooks, parse_api_plugin_files};
    use zc_plugin_host::encode_block;

    use super::*;

    /// Same fixed-output module pattern as the command/importer tests: copies a static
    /// output block into low memory so the input block can never clobber it.
    fn static_output_module(function: &str, encoded_output: &[u8]) -> Vec<u8> {
        let escaped: String = encoded_output
            .iter()
            .map(|byte| format!("\\{byte:02x}"))
            .collect();
        let len = encoded_output.len() as i32;
        let packed = ((1024_u64) << 32 | u64::from(len as u32)) as i64;
        wat::parse_str(format!(
            r#"(module
                (memory (export "memory") 4)
                (func (export "zc_alloc") (param i32) (result i32)
                    (i32.const 200000))
                (func (export "{function}") (param $ptr i32) (param $len i32) (result i64)
                    (local $i i32)
                    (block $done
                        (loop $copy
                            (br_if $done (i32.ge_u (local.get $i) (i32.const {len})))
                            (i32.store8
                                (i32.add (i32.const 1024) (local.get $i))
                                (i32.load8_u (i32.add (i32.const 65536) (local.get $i))))
                            (local.set $i (i32.add (local.get $i) (i32.const 1)))
                            (br $copy)))
                    (i64.const {packed}))
                (data (i32.const 65536) "{escaped}")
            )"#
        ))
        .expect("test WAT compiles")
    }

    /// Encodes the canonical triangle mesh output: 3 vertices, one triangle, no attributes.
    fn triangle_output_block() -> Vec<u8> {
        let mut data = Vec::new();
        for position in [[0.0f32, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]] {
            for component in position {
                data.extend_from_slice(&component.to_le_bytes());
            }
        }
        for index in [0u32, 1, 2] {
            data.extend_from_slice(&index.to_le_bytes());
        }
        encode_block(
            &json!({"vertices": 3, "indices": 3, "normals": 0, "uvs": 0, "colors": 0}),
            &data,
        )
        .expect("encode geometry block")
    }

    fn geometry_plugin_files(wasm_bytes: &[u8], uses_time: bool) -> BTreeMap<String, Arc<[u8]>> {
        let manifest = json!({
            "format":"zoidcraft-plugin","api":1,"id":"acme.geo","name":"Geo","version":"1.2.0","author":"A",
            "modules": { "main": "main.wasm" },
            "contributes": {
                "geometry": [{
                    "id": "triangle", "name": "Triangle",
                    "properties": [
                        { "id": "size", "name": "Size", "type": "number", "default": 5, "min": 1, "max": 50 }
                    ],
                    "run": { "module": "main", "function": "build" },
                    "usesTime": uses_time
                }]
            },
        });
        BTreeMap::from([
            (
                "plugin.json".to_owned(),
                Arc::from(serde_json::to_vec(&manifest).unwrap()),
            ),
            ("main.wasm".to_owned(), Arc::from(wasm_bytes)),
        ])
    }

    fn registry_with_geometry(uses_time: bool) -> PluginRegistry {
        let output = triangle_output_block();
        let wasm = static_output_module("build", &output);
        let files = geometry_plugin_files(&wasm, uses_time);
        let hooks = PluginValidationHooks::new(&|_| Ok(()));
        let prepared = parse_api_plugin_files(files, &hooks).expect("parse plugin");
        let mut registry = PluginRegistry::new();
        registry
            .install_api_plugin(prepared.plugin, true)
            .expect("install plugin");
        registry
    }

    #[test]
    fn provider_builds_caches_and_reports_missing_geometry() {
        let registry = registry_with_geometry(false);
        let provider = PluginModuleGeometryProvider::new();
        let properties = BTreeMap::new();

        let first = provider
            .build_plugin_geometry(&registry, "acme.geo/triangle", &properties, 0.0, 30.0)
            .expect("mesh builds");
        assert_eq!(first.vertices.len(), 3);
        assert_eq!(first.indices, vec![0, 1, 2]);
        // Missing normals are rebuilt flat so the mesh shades correctly.
        assert!(first.vertices.iter().all(|v| v.normal != [0.0; 3]));

        // Same input hits the cache and returns the same allocation.
        let second = provider
            .build_plugin_geometry(&registry, "acme.geo/triangle", &properties, 12.0, 30.0)
            .expect("cached mesh");
        assert!(
            Arc::ptr_eq(&first, &second),
            "usesTime=false ignores the frame"
        );

        // Missing plugins and missing contributions report Missing without caching.
        assert_eq!(
            provider.build_plugin_geometry(&registry, "acme.geo/absent", &properties, 0.0, 30.0),
            Err(PluginGeometryError::Missing)
        );
        assert_eq!(
            provider.build_plugin_geometry(
                &PluginRegistry::new(),
                "acme.geo/triangle",
                &properties,
                0.0,
                30.0
            ),
            Err(PluginGeometryError::Missing)
        );
    }

    #[test]
    fn provider_keys_the_frame_only_with_uses_time() {
        let registry = registry_with_geometry(true);
        let provider = PluginModuleGeometryProvider::new();
        let properties = BTreeMap::new();
        let a = provider
            .build_plugin_geometry(&registry, "acme.geo/triangle", &properties, 0.0, 30.0)
            .expect("frame 0");
        let b = provider
            .build_plugin_geometry(&registry, "acme.geo/triangle", &properties, 1.0, 30.0)
            .expect("frame 1");
        assert!(!Arc::ptr_eq(&a, &b), "usesTime=true keys the frame");
        let a2 = provider
            .build_plugin_geometry(&registry, "acme.geo/triangle", &properties, 0.0, 30.0)
            .expect("frame 0 cached");
        assert!(Arc::ptr_eq(&a, &a2));

        assert!(provider.plugin_geometry_uses_time(&registry, "acme.geo/triangle"));
        assert_ne!(
            provider.plugin_geometry_code_salt(&registry, "acme.geo/triangle"),
            0
        );
        assert_eq!(
            provider.plugin_geometry_code_salt(&PluginRegistry::new(), "acme.geo/triangle"),
            0
        );
    }

    #[test]
    fn provider_coerces_properties_with_the_schema() {
        let registry = registry_with_geometry(false);
        let provider = PluginModuleGeometryProvider::new();
        // Out-of-range values are clamped and wrong types fall back to defaults, so the
        // cache key of raw {size: 9999} equals the key of the clamped value.
        let mut raw = BTreeMap::new();
        raw.insert("size".to_owned(), json!(9999.0));
        let mesh = provider.build_plugin_geometry(&registry, "acme.geo/triangle", &raw, 0.0, 30.0);
        assert!(mesh.is_ok());
        let mut clamped = BTreeMap::new();
        clamped.insert("size".to_owned(), json!(50.0));
        let mesh2 = provider
            .build_plugin_geometry(&registry, "acme.geo/triangle", &clamped, 0.0, 30.0)
            .expect("clamped build");
        assert!(Arc::ptr_eq(&mesh.unwrap(), &mesh2));
    }
    fn install_geometry_plugin(session: &mut crate::Session, uses_time: bool) {
        let output = triangle_output_block();
        let wasm = static_output_module("build", &output);
        let files = geometry_plugin_files(&wasm, uses_time);
        let hooks = PluginValidationHooks::new(&|_| Ok(()));
        let prepared = parse_api_plugin_files(files, &hooks).expect("parse plugin");
        session
            .plugins
            .install_api_plugin(prepared.plugin, true)
            .expect("install plugin");
    }

    fn add_triangle(session: &mut crate::Session) -> (String, String) {
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();
        let object_id = session
            .execute(crate::Command::AddObject3D {
                clip_id: clip_id.clone(),
                parent_id: None,
                kind: "acme.geo/triangle".to_owned(),
                name: Some("Triangle".to_owned()),
            })
            .expect("add plugin geometry object")["object_id"]
            .as_str()
            .expect("object id")
            .to_owned();
        (clip_id, object_id)
    }

    fn project_objects(session: &crate::Session) -> &[zc_project::Object3D] {
        let zc_project::LayerKind::Scene3D { objects, .. } =
            &session.project.sequence.video_tracks[0].clips[0].layer.kind
        else {
            panic!("expected a 3D scene clip");
        };
        objects
    }

    fn find_object<'a>(session: &'a crate::Session, object_id: &str) -> &'a zc_project::Object3D {
        project_objects(session)
            .iter()
            .find(|obj| obj.id.to_string() == object_id)
            .expect("object exists in the project scene")
    }

    fn find_doc_object<'a>(
        session: &'a crate::Session,
        object_id: &str,
    ) -> &'a crate::document::SessionObject3D {
        session.document().video_tracks[0].clips[0]
            .objects_3d
            .iter()
            .find(|o| o.id == object_id)
            .expect("document object")
    }

    #[test]
    fn plugin_geometry_object_round_trips_edit_undo_save_and_missing_plugin() {
        let mut session = crate::Session::new();
        install_geometry_plugin(&mut session, false);
        let (_clip_id, object_id) = add_triangle(&mut session);

        // The object is typed plugin geometry with the installed version stamped.
        let object = find_object(&session, &object_id).clone();
        let zc_project::Object3DKind::Shape3D(zc_project::Shape3DKind::PluginGeometry {
            plugin,
            version,
            properties,
        }) = &object.kind
        else {
            panic!("expected plugin geometry, got {:?}", object.kind);
        };
        assert_eq!(plugin, "acme.geo/triangle");
        assert_eq!(version, "1.2.0");
        assert!(properties.is_empty());

        // The document exposes the same kind string, so reopening the picker round-trips.
        assert_eq!(
            find_doc_object(&session, &object_id).kind,
            "acme.geo/triangle"
        );

        // Editing a plugin property stores the authored value in the object.
        session
            .execute(crate::Command::SetPropertyValue {
                target_id: object_id.clone(),
                property: "plugin.size".to_owned(),
                value: json!(24.0),
            })
            .expect("edit plugin.size");
        let object = find_object(&session, &object_id).clone();
        let zc_project::Object3DKind::Shape3D(zc_project::Shape3DKind::PluginGeometry {
            properties,
            ..
        }) = &object.kind
        else {
            panic!("expected plugin geometry");
        };
        assert_eq!(properties.get("size"), Some(&json!(24.0)));

        // Undo removes the edit, then the object, one step at a time.
        session.execute(crate::Command::Undo).expect("undo edit");
        let object = find_object(&session, &object_id).clone();
        let zc_project::Object3DKind::Shape3D(zc_project::Shape3DKind::PluginGeometry {
            properties,
            ..
        }) = &object.kind
        else {
            panic!("expected plugin geometry after undo");
        };
        assert!(properties.is_empty(), "undo restored the empty values");
        session.execute(crate::Command::Redo).expect("redo edit");

        // Save and reopen with the plugin installed: everything survives serialization.
        let saved = serde_json::to_value(&session.project).expect("serialize project");
        let reopened_project: zc_project::Project =
            serde_json::from_value(saved).expect("deserialize project");
        // Reopening with the plugin installed keeps the object and its values too.
        let session_with_plugin =
            crate::Session::from_project(reopened_project.clone(), registry_with_geometry(false));
        let object = find_object(&session_with_plugin, &object_id).clone();
        let zc_project::Object3DKind::Shape3D(zc_project::Shape3DKind::PluginGeometry {
            properties,
            ..
        }) = &object.kind
        else {
            panic!("reopen with plugin keeps the typed object");
        };
        assert_eq!(properties.get("size"), Some(&json!(24.0)));

        // Missing plugin: the object keeps every value and the kind string survives,
        // even after a full document -> project resync.
        let mut missing_session =
            crate::Session::from_project(reopened_project.clone(), PluginRegistry::new());
        missing_session.sync_to_project();
        let object = find_object(&missing_session, &object_id).clone();
        let zc_project::Object3DKind::Shape3D(zc_project::Shape3DKind::PluginGeometry {
            plugin,
            version,
            properties,
        }) = &object.kind
        else {
            panic!("missing-plugin reopen must keep the typed object");
        };
        assert_eq!(plugin, "acme.geo/triangle");
        assert_eq!(version, "1.2.0");
        assert_eq!(properties.get("size"), Some(&json!(24.0)));
        assert_eq!(
            find_doc_object(&missing_session, &object_id).kind,
            "acme.geo/triangle",
            "the picker/inspector kind string survives without the plugin"
        );

        // The project records the plugin requirement so opening can warn about it.
        assert!(
            reopened_project.plugin_requirements.contains("acme.geo"),
            "plugin dependency is tracked"
        );

        // Undo of the object creation removes it.
        let mut session2 = crate::Session::new();
        install_geometry_plugin(&mut session2, false);
        let (_, object_id2) = add_triangle(&mut session2);
        session2.execute(crate::Command::Undo).expect("undo add");
        assert!(
            !project_objects(&session2)
                .iter()
                .any(|obj| obj.id.to_string() == object_id2),
            "undo removed the object"
        );
    }
}

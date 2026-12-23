//! API-1 plugin geometry objects: the engine never links plugin machinery directly.
//! Instead the application hands a [`PluginGeometryProvider`] trait object to the engine;
//! mesh building then happens where every other mesh is built (inside the render worker,
//! never on the UI thread), cached by the provider through the exact key of
//! `(plugin id, version, function, properties, frame only with usesTime)`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use zc_scene::{MeshData, Vertex3D};

use super::*;

/// Why a plugin geometry mesh could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginGeometryError {
    /// The plugin (or the contribution) is not installed/enabled: draw nothing, keep values.
    Missing,
    /// The module ran but failed or returned invalid data: draw nothing, show the error.
    Failed(String),
}

impl std::fmt::Display for PluginGeometryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "plugin geometry is not available"),
            Self::Failed(message) => write!(f, "{message}"),
        }
    }
}

/// Application-supplied bridge that builds meshes for plugin geometry objects.
///
/// Implementations must be deterministic, thread-safe and cache results keyed by
/// `(plugin id, version, function, properties, frame only when usesTime)` so preview
/// and export produce identical meshes without re-running the module per frame.
pub trait PluginGeometryProvider: Send + Sync {
    /// Hash salt identifying the plugin code behind `contribution_id` (version + module +
    /// function). `0` when the contribution is missing; the engine mixes this into its GPU
    /// mesh cache key so a plugin update never serves stale geometry.
    fn plugin_geometry_code_salt(&self, plugins: &PluginRegistry, contribution_id: &str) -> u64;

    /// Whether the contribution declares `usesTime`. Missing contributions report `false`.
    fn plugin_geometry_uses_time(&self, plugins: &PluginRegistry, contribution_id: &str) -> bool;

    /// Builds (or returns the cached) mesh for one object state.
    fn build_plugin_geometry(
        &self,
        plugins: &PluginRegistry,
        contribution_id: &str,
        properties: &BTreeMap<String, Value>,
        frame: f64,
        fps: f64,
    ) -> Result<Arc<MeshData>, PluginGeometryError>;
}

impl ProjectRenderEngine {
    /// Installs or replaces the plugin geometry provider (application layer).
    pub fn set_plugin_geometry_provider(
        &mut self,
        provider: Option<Arc<dyn PluginGeometryProvider>>,
    ) {
        self.plugin_geometry_provider = provider;
        self.mesh_cache.retain(|_, cached| {
            // Drop cached plugin meshes: a provider change can mean updated plugin code.
            !cached.is_plugin_geometry
        });
        self.plugin_geometry_errors.clear();
    }

    /// Per-object plugin geometry errors collected during the most recent scene pass.
    #[must_use]
    pub fn plugin_geometry_errors(&self) -> &BTreeMap<Uuid, String> {
        &self.plugin_geometry_errors
    }

    /// Base mesh of a plugin geometry object straight from the provider (no object
    /// effectors or uv layout applied). `None` when the plugin is missing or failed;
    /// failures are recorded in [`Self::plugin_geometry_errors`].
    pub(super) fn plugin_geometry_base_mesh(
        &mut self,
        object_id: Uuid,
        plugin: &str,
        properties: &BTreeMap<String, Value>,
        env: &EvalEnv<'_>,
    ) -> Option<MeshData> {
        let provider = self.plugin_geometry_provider.as_ref()?;
        match provider.build_plugin_geometry(env.plugins, plugin, properties, env.frame, env.fps) {
            Ok(mesh) => {
                self.plugin_geometry_errors.remove(&object_id);
                Some((*mesh).clone())
            }
            Err(PluginGeometryError::Missing) => {
                self.plugin_geometry_errors.remove(&object_id);
                None
            }
            Err(PluginGeometryError::Failed(message)) => {
                self.plugin_geometry_errors
                    .insert(object_id, format!("plugin geometry '{plugin}': {message}"));
                None
            }
        }
    }

    /// GPU-cached plugin geometry mesh with object effectors and uv layout applied,
    /// mirroring [`ProjectRenderEngine::ensure_shape_mesh`]. The content hash includes the
    /// authored property values (through the shape serialization), the plugin code salt and
    /// the frame exactly when the contribution declares `usesTime`.
    pub(super) fn ensure_plugin_geometry_mesh(
        &mut self,
        obj: &Object3D,
        shape: &Shape3DKind,
        env: &EvalEnv<'_>,
    ) -> Option<CachedMeshHandle> {
        let Shape3DKind::PluginGeometry {
            plugin, properties, ..
        } = shape
        else {
            return None;
        };
        let uv_norm = object_uses_normalized_uv(obj);
        let mut content_hash = hash_shape_and_effectors(shape, obj, env);
        content_hash = hash_u64(content_hash, u64::from(uv_norm));
        {
            let provider = self.plugin_geometry_provider.as_ref()?;
            content_hash = hash_u64(
                content_hash,
                provider.plugin_geometry_code_salt(env.plugins, plugin),
            );
            if provider.plugin_geometry_uses_time(env.plugins, plugin) {
                content_hash = hash_f64(content_hash, env.frame);
            }
        }
        let key = MeshCacheKey {
            object_id: obj.id,
            content_hash,
        };
        if let Some(cached) = self.touch_cached_mesh(key) {
            return Some(cached);
        }

        let base = self.plugin_geometry_base_mesh(obj.id, plugin, properties, env)?;
        let mut mesh = apply_object_effectors(base, obj, env);
        if uv_norm {
            apply_normalized_uv_layout(&mut mesh);
        }
        if mesh.indices.is_empty() {
            return None;
        }
        let handle = self.insert_cached_mesh(key, &mesh, "zc-plugin-geometry-mesh");
        if let Some(entry) = self.mesh_cache.get_mut(&key) {
            entry.is_plugin_geometry = true;
        }
        Some(handle)
    }
}

/// Converts a validated `zc-plugin-host` geometry payload into scene mesh data. Missing
/// normals are rebuilt flat; missing uvs default to zero. Lives here so every application
/// host converts exactly the same way.
#[must_use]
pub fn mesh_data_from_plugin_geometry(
    positions: &[[f32; 3]],
    normals: Option<&[[f32; 3]]>,
    uvs: Option<&[[f32; 2]]>,
    colors: Option<&[[f32; 4]]>,
    indices: &[u32],
) -> MeshData {
    let vertices: Vec<Vertex3D> = positions
        .iter()
        .enumerate()
        .map(|(i, position)| {
            let normal = normals
                .and_then(|n| n.get(i).copied())
                .unwrap_or([0.0, 0.0, 0.0]);
            let uv = uvs.and_then(|u| u.get(i).copied()).unwrap_or([0.0, 0.0]);
            Vertex3D::new(*position, normal, uv, 0)
        })
        .collect();
    let mut mesh = if let Some(colors) = colors {
        MeshData::with_colors(vertices, indices.to_vec(), colors.to_vec())
    } else {
        MeshData::new(vertices, indices.to_vec())
    };
    if normals.is_none() && !mesh.indices.is_empty() {
        zc_scene::apply_flat_normals(&mut mesh);
    }
    mesh
}

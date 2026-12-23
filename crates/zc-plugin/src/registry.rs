use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use thiserror::Error;

use crate::api::{
    InstalledPlugin, InstalledPluginSummary, LoadedApiPlugin, add_expression_functions,
};
use crate::catalog::{
    builtin_plugins, builtin_shader_pack_effects, find_builtin_shader_pack_effect,
};
use crate::descriptor::{PluginCategory, PluginDescriptor, PluginKind};
use crate::pack::{
    ImportedGroupPreset, ImportedShaderEffect, InstalledPackSummary, InstalledShaderPack,
};
use crate::persistence::PluginSettingsState;

pub use crate::catalog::{
    ShaderPackEffect, ShaderPackParam, ShaderPackParamDefault, ShaderPackParamKind,
};

/// One enabled plugin for which an opened project records a newer version than installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerPluginVersion {
    pub id: String,
    pub name: String,
    pub saved_version: String,
    pub installed_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PrereleaseIdent {
    Numeric(u64),
    AlphaNum(String),
}

impl Ord for PrereleaseIdent {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNum(_)) => std::cmp::Ordering::Less,
            (Self::AlphaNum(_), Self::Numeric(_)) => std::cmp::Ordering::Greater,
            (Self::AlphaNum(a), Self::AlphaNum(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseIdent {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedSemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<Vec<PrereleaseIdent>>,
}

impl Ord for ParsedSemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.prerelease, &other.prerelease) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for ParsedSemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_plugin_semver(raw: &str) -> Option<ParsedSemVer> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let without_build = match stripped.split_once('+') {
        Some((base, build)) => {
            if build.is_empty() {
                return None;
            }
            base
        }
        None => stripped,
    };
    let (core, pre_str) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };

    let core_parts: Vec<&str> = core.split('.').collect();
    // Require at least `major.minor` (a dot) so bare-integer Zoidium plugin versions
    // like "28" or "57" are treated as a separate numbering scheme rather than semver.
    if core_parts.len() < 2 || core_parts.len() > 3 {
        return None;
    }
    let mut nums = [0u64; 3];
    for (idx, part) in core_parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        nums[idx] = part.parse::<u64>().ok()?;
    }

    let prerelease = if let Some(pre) = pre_str {
        if pre.is_empty() {
            return None;
        }
        let mut idents = Vec::new();
        for ident in pre.split('.') {
            if ident.is_empty()
                || !ident
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return None;
            }
            if ident.bytes().all(|b| b.is_ascii_digit()) {
                idents.push(PrereleaseIdent::Numeric(ident.parse::<u64>().ok()?));
            } else {
                idents.push(PrereleaseIdent::AlphaNum(ident.to_owned()));
            }
        }
        Some(idents)
    } else {
        None
    };

    Some(ParsedSemVer {
        major: nums[0],
        minor: nums[1],
        patch: nums[2],
        prerelease,
    })
}

/// Compares two plugin version strings using SemVer 2.0.0 precedence order.
/// Returns `None` if either string is unknown or non-semver text.
#[must_use]
pub fn compare_semver_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    Some(parse_plugin_semver(a)?.cmp(&parse_plugin_semver(b)?))
}

/// Returns `true` iff both `saved` and `installed` parse cleanly as semver versions
/// and `saved` is strictly newer than `installed`. Unknown text always returns `false`.
#[must_use]
pub fn is_saved_plugin_version_newer(saved: &str, installed: &str) -> bool {
    compare_semver_versions(saved, installed) == Some(std::cmp::Ordering::Greater)
}

/// Errors returned by [`PluginRegistry`] operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PluginError {
    #[error("plugin '{id}' is not registered")]
    NotFound { id: String },

    #[error("plugin '{id}' is always enabled and cannot be disabled")]
    AlwaysEnabled { id: String },

    #[error("plugin '{id}' is currently in use by the active project and cannot be disabled")]
    InUse { id: String },

    #[error("plugin '{id}' is already registered")]
    AlreadyRegistered { id: String },
}

/// Maps every built-in plugin ID to a unique single-bit mask in `u64` for O(1) `is_enabled`.
const fn builtin_plugin_bit(id: &str) -> Option<u64> {
    let shift: u32 = match id.as_bytes() {
        b"core" => 0,
        b"easing-plus" => 1,
        b"expressions-plus" => 2,
        b"shader-plus" => 3,
        b"player-plus" => 4,
        b"asset-manager" => 5,
        b"precomp-plus" => 6,
        b"gif-support" => 7,
        b"graph-plus" => 8,
        b"motion-path" => 9,
        b"mp4-export" => 10,
        b"light-plus" => 11,
        b"geometry-plus" => 12,
        b"repeater" => 13,
        b"effector-plus" => 14,
        b"material-plus" => 15,
        b"text-plus" => 16,
        b"expresstext-plus" => 17,
        b"particles-plus" => 18,
        b"trapcode-suite" => 19,
        b"optical-flares" => 20,
        b"camera-plus" => 21,
        b"shape-plus" => 22,
        b"constraints" => 23,
        b"native-fx" => 24,
        b"openzoid-legacy" => 25,
        b"magic-looks" => 26,
        b"node-effect" => 27,
        b"smart-motion-blur-lite" => 28,
        b"sglow-hq-v2-preview" => 29,
        b"afterclip" => 30,
        b"alipfx-shader-pack-4" => 31,
        b"ccfx-shader-pack" => 32,
        b"layer-input" => 33,
        _ => return None,
    };
    Some(1u64 << shift)
}

/// Runtime registry managing built-in and user-installed plugins, live enable/disable
/// toggling, in-use project dependency locks, and Vanilla CM3 mode detection.
#[derive(Debug, Clone)]
pub struct PluginRegistry {
    order: Vec<String>,
    descriptors: BTreeMap<String, PluginDescriptor>,
    builtin_descriptors: BTreeMap<String, PluginDescriptor>,
    enabled: BTreeSet<String>,
    enabled_builtins: u64,
    optional_enabled_count: usize,
    configs: BTreeMap<String, Value>,
    imported_packs: BTreeMap<String, Arc<InstalledShaderPack>>,
    installed_pack_summaries: BTreeMap<String, InstalledPackSummary>,
    api_plugins: BTreeMap<String, Arc<LoadedApiPlugin>>,
    installed_plugin_summaries: BTreeMap<String, InstalledPluginSummary>,
    revision: u64,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginRegistry {
    /// Creates a registry pre-populated with all built-in ZoidCraft plugins from Spec 04 §5,
    /// enabling plugins according to `default_enabled || always_enabled`.
    pub fn new() -> Self {
        let mut reg = Self::empty();
        for desc in builtin_plugins() {
            reg.builtin_descriptors
                .insert(desc.id.clone(), desc.clone());
            let _ = reg.register(desc);
        }
        reg
    }

    /// Creates an empty registry with no plugins registered.
    pub fn empty() -> Self {
        Self {
            order: Vec::new(),
            descriptors: BTreeMap::new(),
            builtin_descriptors: BTreeMap::new(),
            enabled: BTreeSet::new(),
            enabled_builtins: 0,
            optional_enabled_count: 0,
            configs: BTreeMap::new(),
            imported_packs: BTreeMap::new(),
            installed_pack_summaries: BTreeMap::new(),
            api_plugins: BTreeMap::new(),
            installed_plugin_summaries: BTreeMap::new(),
            revision: 0,
        }
    }

    /// Monotonic revision counter bumped whenever plugins are enabled, disabled,
    /// registered, installed, updated, or removed.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn insert_enabled(&mut self, id: String, always_enabled: bool) {
        let bit = builtin_plugin_bit(&id);
        if self.enabled.insert(id) {
            if let Some(mask) = bit {
                self.enabled_builtins |= mask;
            }
            if !always_enabled {
                self.optional_enabled_count += 1;
            }
            self.bump_revision();
        }
    }

    fn remove_enabled(&mut self, id: &str, always_enabled: bool) {
        if self.enabled.remove(id) {
            if let Some(mask) = builtin_plugin_bit(id) {
                self.enabled_builtins &= !mask;
            }
            if !always_enabled {
                self.optional_enabled_count = self.optional_enabled_count.saturating_sub(1);
            }
            self.bump_revision();
        }
    }

    /// Registers a new plugin descriptor (e.g., a user-installed declarative ShaderPack).
    pub fn register(&mut self, descriptor: PluginDescriptor) -> Result<(), PluginError> {
        if self.descriptors.contains_key(&descriptor.id) {
            return Err(PluginError::AlreadyRegistered { id: descriptor.id });
        }
        let id = descriptor.id.clone();
        let should_enable = descriptor.default_enabled || descriptor.always_enabled;
        let always_enabled = descriptor.always_enabled;
        self.order.push(id.clone());
        self.descriptors.insert(id.clone(), descriptor);
        self.bump_revision();
        if should_enable {
            self.insert_enabled(id, always_enabled);
        }
        Ok(())
    }

    /// Returns total number of registered plugins (including hidden `core`).
    pub fn len(&self) -> usize {
        self.descriptors.len()
    }

    /// Returns `true` if no plugins are registered.
    pub fn is_empty(&self) -> bool {
        self.descriptors.is_empty()
    }

    /// Looks up a registered plugin descriptor by ID.
    pub fn get(&self, id: &str) -> Option<&PluginDescriptor> {
        self.descriptors.get(id)
    }

    /// Iterates over all registered plugins in registration order.
    pub fn all(&self) -> impl Iterator<Item = &PluginDescriptor> {
        self.order.iter().filter_map(|id| self.descriptors.get(id))
    }

    /// Returns all visible plugins belonging to `category` in registration order.
    pub fn visible_in_category(&self, category: PluginCategory) -> Vec<&PluginDescriptor> {
        self.all()
            .filter(|d| d.visible && d.category == category)
            .collect()
    }

    /// Returns `true` if the plugin is registered and currently enabled.
    #[inline]
    pub fn is_enabled(&self, id: &str) -> bool {
        if let Some(mask) = builtin_plugin_bit(id) {
            return (self.enabled_builtins & mask) != 0;
        }
        self.enabled.contains(id)
    }

    /// Returns the sorted set of all currently enabled plugin IDs.
    pub fn enabled_ids(&self) -> &BTreeSet<String> {
        &self.enabled
    }

    /// Enables a registered plugin live without restart.
    pub fn enable(&mut self, id: &str) -> Result<(), PluginError> {
        let Some(desc) = self.descriptors.get(id) else {
            return Err(PluginError::NotFound { id: id.to_owned() });
        };
        let always_enabled = desc.always_enabled;
        self.insert_enabled(id.to_owned(), always_enabled);
        Ok(())
    }

    /// Disables a registered plugin live, enforcing:
    /// 1. `always_enabled` plugins (`core`) cannot be disabled (`PluginError::AlwaysEnabled`),
    /// 2. Plugins referenced by `active_project_deps` cannot be disabled (`PluginError::InUse`).
    pub fn disable(
        &mut self,
        id: &str,
        active_project_deps: &BTreeSet<String>,
    ) -> Result<(), PluginError> {
        let desc = self
            .descriptors
            .get(id)
            .ok_or_else(|| PluginError::NotFound { id: id.to_owned() })?;
        if desc.always_enabled {
            return Err(PluginError::AlwaysEnabled { id: id.to_owned() });
        }
        if active_project_deps.contains(id) {
            return Err(PluginError::InUse { id: id.to_owned() });
        }
        self.remove_enabled(id, false);
        Ok(())
    }

    /// Disables every optional plugin (leaving only `always_enabled` plugins such as `core`),
    /// putting ZoidCraft into pure Vanilla CM3 mode.
    pub fn disable_all_optional(&mut self) {
        let mut next_builtins = 0u64;
        self.enabled.retain(|id| {
            let keep = self
                .descriptors
                .get(id)
                .is_some_and(|desc| desc.always_enabled);
            if keep && let Some(mask) = builtin_plugin_bit(id) {
                next_builtins |= mask;
            }
            keep
        });
        self.enabled_builtins = next_builtins;
        self.optional_enabled_count = 0;
        self.bump_revision();
    }

    /// Disables every optional plugin only if none of them are referenced by `active_project_deps`.
    pub fn disable_all_optional_checked(
        &mut self,
        active_project_deps: &BTreeSet<String>,
    ) -> Result<(), PluginError> {
        for id in &self.enabled {
            if let Some(desc) = self.descriptors.get(id)
                && !desc.always_enabled
                && active_project_deps.contains(id)
            {
                return Err(PluginError::InUse { id: id.clone() });
            }
        }
        self.disable_all_optional();
        Ok(())
    }

    /// Restores all plugins to their `default_enabled || always_enabled` state.
    pub fn reset_to_defaults(&mut self) {
        self.enabled.clear();
        self.enabled_builtins = 0;
        self.optional_enabled_count = 0;
        let to_enable: Vec<(String, bool)> = self
            .descriptors
            .values()
            .filter(|desc| desc.default_enabled || desc.always_enabled)
            .map(|desc| (desc.id.clone(), desc.always_enabled))
            .collect();
        for (id, always_enabled) in to_enable {
            self.insert_enabled(id, always_enabled);
        }
        self.bump_revision();
    }

    /// Returns `true` when zero optional plugins are enabled (only `always_enabled` plugins
    /// such as hidden `core` remain active), guaranteeing 100% Vanilla CM3 behavior.
    #[inline]
    pub fn is_vanilla_cm3_mode(&self) -> bool {
        self.optional_enabled_count == 0
    }

    /// Lists plugin IDs required by a loaded project that are not currently enabled.
    pub fn missing_required_plugins(&self, project_deps: &BTreeSet<String>) -> Vec<String> {
        project_deps
            .iter()
            .filter(|id| !self.is_enabled(id))
            .cloned()
            .collect()
    }

    /// Lists currently enabled plugins whose saved version in `project_versions` is strictly
    /// newer (by semver order) than the installed version. Unknown version text is ignored.
    pub fn newer_enabled_plugin_versions(
        &self,
        project_versions: &BTreeMap<String, String>,
    ) -> Vec<NewerPluginVersion> {
        let mut out = Vec::new();
        for (id, saved) in project_versions {
            if !self.is_enabled(id) {
                continue;
            }
            let Some(desc) = self.descriptors.get(id) else {
                continue;
            };
            if is_saved_plugin_version_newer(saved, &desc.version) {
                out.push(NewerPluginVersion {
                    id: id.clone(),
                    name: desc.name.clone(),
                    saved_version: saved.trim().to_owned(),
                    installed_version: desc.version.clone(),
                });
            }
        }
        out
    }

    /// Returns all declarative ShaderPack effects whose owning plugin is currently enabled
    /// (excluding built-in slots currently replaced by a user-imported shader pack).
    pub fn enabled_shader_pack_effects(&self) -> Vec<&'static ShaderPackEffect> {
        builtin_shader_pack_effects()
            .iter()
            .filter(|effect| {
                self.is_enabled(effect.plugin_id)
                    && !self.imported_packs.contains_key(effect.plugin_id)
            })
            .collect()
    }

    /// Returns all declarative ShaderPack effects belonging to `plugin_id` (regardless of
    /// enabled state, useful for Plugin Manager inspection).
    pub fn shader_pack_effects_for_plugin(
        &self,
        plugin_id: &str,
    ) -> Vec<&'static ShaderPackEffect> {
        builtin_shader_pack_effects()
            .iter()
            .filter(|effect| effect.plugin_id == plugin_id)
            .collect()
    }

    /// Looks up a declarative ShaderPack effect by ID (or namespaced `zoidcraft:<pack>/<id>` /
    /// `zoidium:<pack>/<id>` / `<pack>/<id>`) if its owning plugin is currently enabled.
    pub fn find_shader_pack_effect(&self, id: &str) -> Option<&'static ShaderPackEffect> {
        let effect = find_builtin_shader_pack_effect(id)?;
        (self.is_enabled(effect.plugin_id) && !self.imported_packs.contains_key(effect.plugin_id))
            .then_some(effect)
    }

    /// Returns `true` if `id` may be installed as a user-imported shader pack
    /// (rejects built-in non-ShaderPack engine plugins such as `core` or `native-fx`).
    #[must_use]
    pub fn can_install_shader_pack_id(&self, id: &str) -> bool {
        self.builtin_descriptors
            .get(id)
            .is_none_or(|d| d.kind == PluginKind::ShaderPack && !d.always_enabled)
    }

    /// Registers a lightweight startup summary for an installed shader pack without loading
    /// or compiling its shaders yet.
    pub fn register_installed_pack_summary(
        &mut self,
        summary: InstalledPackSummary,
        enable_if_new: bool,
    ) -> Result<(), PluginError> {
        let id = summary.descriptor.id.clone();
        if !self.can_install_shader_pack_id(&id) {
            return Err(PluginError::AlreadyRegistered { id });
        }
        let is_new = !self.descriptors.contains_key(&id);
        if is_new {
            self.order.push(id.clone());
        }
        self.descriptors
            .insert(id.clone(), summary.descriptor.clone());
        self.installed_pack_summaries.insert(id.clone(), summary);
        self.bump_revision();
        if is_new && enable_if_new {
            self.insert_enabled(id, false);
        }
        Ok(())
    }

    /// Installs or replaces (re-imports) a fully validated user shader pack.
    /// Returns `Ok(true)` if an existing imported pack with the same ID was replaced.
    pub fn install_shader_pack(
        &mut self,
        pack: InstalledShaderPack,
        enable_now: bool,
    ) -> Result<bool, PluginError> {
        let id = pack.descriptor.id.clone();
        if !self.can_install_shader_pack_id(&id) {
            return Err(PluginError::AlreadyRegistered { id });
        }
        let replaced = self.imported_packs.contains_key(&id)
            || self.installed_pack_summaries.contains_key(&id);
        if !self.descriptors.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.descriptors.insert(id.clone(), pack.descriptor.clone());
        self.installed_pack_summaries
            .insert(id.clone(), pack.summary());
        self.imported_packs.insert(id.clone(), Arc::new(pack));
        self.bump_revision();
        if enable_now {
            self.insert_enabled(id, false);
        }
        Ok(replaced)
    }

    /// Removes a user-imported shader pack. If it overlaid a built-in ShaderPack slot,
    /// restores the built-in descriptor; otherwise unregisters the plugin completely.
    pub fn remove_imported_shader_pack(&mut self, id: &str) -> Result<bool, PluginError> {
        let removed_loaded = self.imported_packs.remove(id).is_some();
        let removed_summary = self.installed_pack_summaries.remove(id).is_some();
        if !removed_loaded && !removed_summary {
            return self.remove_installed_api_plugin(id);
        }
        if let Some(builtin) = self.builtin_descriptors.get(id).cloned() {
            self.descriptors.insert(id.to_owned(), builtin);
        } else {
            self.remove_enabled(id, false);
            self.descriptors.remove(id);
            self.order.retain(|item| item != id);
            self.configs.remove(id);
        }
        self.bump_revision();
        Ok(true)
    }

    /// Returns `true` if `id` is a user-imported shader pack (loaded or lazy-indexed).
    #[must_use]
    pub fn is_imported_pack(&self, id: &str) -> bool {
        self.imported_packs.contains_key(id) || self.installed_pack_summaries.contains_key(id)
    }

    /// Returns the fully loaded imported shader pack for `id`, if loaded.
    #[must_use]
    pub fn imported_pack(&self, id: &str) -> Option<&InstalledShaderPack> {
        self.imported_packs.get(id).map(Arc::as_ref)
    }

    /// Returns the shared `Arc` handle to the loaded imported shader pack for `id`, if loaded.
    #[must_use]
    pub fn imported_pack_arc(&self, id: &str) -> Option<&Arc<InstalledShaderPack>> {
        self.imported_packs.get(id)
    }

    /// Returns the lightweight summary for an installed shader pack, if present.
    #[must_use]
    pub fn installed_pack_summary(&self, id: &str) -> Option<&InstalledPackSummary> {
        self.installed_pack_summaries.get(id)
    }

    /// Lists enabled installed packs whose shaders have not yet been lazily loaded from disk.
    #[must_use]
    pub fn packs_needing_lazy_load(&self) -> Vec<(String, PathBuf)> {
        self.order
            .iter()
            .filter(|id| self.is_enabled(id) && !self.imported_packs.contains_key(id.as_str()))
            .filter_map(|id| {
                self.installed_pack_summaries
                    .get(id)
                    .and_then(|s| s.source_dir.as_ref())
                    .map(|dir| (id.clone(), dir.clone()))
            })
            .collect()
    }

    /// Returns all enabled standalone effects from loaded user-imported shader packs.
    #[must_use]
    pub fn enabled_imported_effects(&self) -> Vec<&ImportedShaderEffect> {
        let mut out = Vec::new();
        for id in &self.order {
            if self.is_enabled(id) {
                if let Some(pack) = self.imported_packs.get(id) {
                    out.extend(pack.effects.iter());
                }
                if let Some(plugin) = self.api_plugins.get(id) {
                    out.extend(plugin.effects.iter());
                }
            }
        }
        out
    }

    /// Returns all enabled group presets from loaded user-imported shader packs.
    #[must_use]
    pub fn enabled_imported_groups(&self) -> Vec<&ImportedGroupPreset> {
        let mut out = Vec::new();
        for id in &self.order {
            if self.is_enabled(id)
                && let Some(pack) = self.imported_packs.get(id)
            {
                out.extend(pack.groups.iter());
            }
        }
        out
    }

    /// Looks up a standalone imported effect by namespaced or bare ID when its pack is enabled.
    #[must_use]
    pub fn find_imported_effect(&self, id: &str) -> Option<&ImportedShaderEffect> {
        let trimmed = id.trim();
        let stripped = trimmed
            .strip_prefix("zoidcraft:")
            .or_else(|| trimmed.strip_prefix("zoidium:"))
            .unwrap_or(trimmed);
        if let Some((pack_id, effect_id)) = stripped.split_once('/') {
            if effect_id.starts_with("group/") || !self.is_enabled(pack_id) {
                return None;
            }
            if let Some(pack) = self.imported_packs.get(pack_id)
                && let Some(fx) = pack.effects.iter().find(|fx| fx.id == effect_id)
            {
                return Some(fx);
            }
            return self
                .api_plugins
                .get(pack_id)?
                .effects
                .iter()
                .find(|fx| fx.id == effect_id);
        }
        for pack_id in &self.order {
            if self.is_enabled(pack_id) {
                if let Some(pack) = self.imported_packs.get(pack_id)
                    && let Some(fx) = pack.effects.iter().find(|fx| fx.id == stripped)
                {
                    return Some(fx);
                }
                if let Some(plugin) = self.api_plugins.get(pack_id)
                    && let Some(fx) = plugin.effects.iter().find(|fx| fx.id == stripped)
                {
                    return Some(fx);
                }
            }
        }
        None
    }

    /// Looks up an imported group preset by `zoidcraft:<pack>/group/<id>`,
    /// `zoidium:<pack>/group/<id>`, or `<pack>/group/<id>` when its pack is enabled.
    #[must_use]
    pub fn find_imported_group(&self, id: &str) -> Option<&ImportedGroupPreset> {
        let trimmed = id.trim();
        let stripped = trimmed
            .strip_prefix("zoidcraft:")
            .or_else(|| trimmed.strip_prefix("zoidium:"))
            .unwrap_or(trimmed);
        let (pack_id, rest) = stripped.split_once('/')?;
        let group_id = rest.strip_prefix("group/")?;
        if !self.is_enabled(pack_id) {
            return None;
        }
        self.imported_packs
            .get(pack_id)?
            .groups
            .iter()
            .find(|g| g.id == group_id)
    }

    /// Returns `true` if `id` may be installed as an API-1 plugin. API ids are dot-separated,
    /// so collisions with legacy built-in shader-pack slots are already impossible; exact
    /// collisions with any built-in engine plugin are still rejected.
    #[must_use]
    pub fn can_install_api_plugin_id(&self, id: &str) -> bool {
        !self.builtin_descriptors.contains_key(id)
    }

    /// Registers a lightweight startup summary for an installed API-1 plugin without loading
    /// shaders, fonts, templates, macros, or wasm bytes yet.
    pub fn register_installed_plugin_summary(
        &mut self,
        summary: InstalledPluginSummary,
        enable_if_new: bool,
    ) -> Result<(), PluginError> {
        let id = summary.descriptor.id.clone();
        if !self.can_install_api_plugin_id(&id) {
            return Err(PluginError::AlreadyRegistered { id });
        }
        let is_new = !self.descriptors.contains_key(&id);
        if is_new {
            self.order.push(id.clone());
        }
        self.descriptors
            .insert(id.clone(), summary.descriptor.clone());
        self.installed_plugin_summaries.insert(id.clone(), summary);
        self.bump_revision();
        if is_new && enable_if_new {
            self.insert_enabled(id, false);
        }
        Ok(())
    }

    /// Installs or updates a fully validated API-1 plugin. Reinstalling preserves the current
    /// enabled state unless `enable_now` is true, and bumps the registry revision either way.
    /// Returns `Ok(true)` when an existing installation was replaced.
    pub fn install_api_plugin(
        &mut self,
        plugin: LoadedApiPlugin,
        enable_now: bool,
    ) -> Result<bool, PluginError> {
        let id = plugin.manifest.id.clone();
        if !self.can_install_api_plugin_id(&id) {
            return Err(PluginError::AlreadyRegistered { id });
        }
        let was_enabled = self.is_enabled(&id);
        let replaced =
            self.api_plugins.contains_key(&id) || self.installed_plugin_summaries.contains_key(&id);
        if !self.descriptors.contains_key(&id) {
            self.order.push(id.clone());
        }
        self.descriptors.insert(id.clone(), plugin.descriptor());
        self.installed_plugin_summaries
            .insert(id.clone(), plugin.summary());
        self.api_plugins.insert(id.clone(), Arc::new(plugin));
        self.bump_revision();
        if enable_now || was_enabled {
            self.insert_enabled(id, false);
        }
        Ok(replaced)
    }

    /// Removes a user-installed API-1 plugin from the registry.
    pub fn remove_installed_api_plugin(&mut self, id: &str) -> Result<bool, PluginError> {
        let removed_loaded = self.api_plugins.remove(id).is_some();
        let removed_summary = self.installed_plugin_summaries.remove(id).is_some();
        if !removed_loaded && !removed_summary {
            return Ok(false);
        }
        self.remove_enabled(id, false);
        self.descriptors.remove(id);
        self.order.retain(|item| item != id);
        self.configs.remove(id);
        self.bump_revision();
        Ok(true)
    }

    /// Returns `true` if `id` is a user-installed API-1 plugin (loaded or lazy-indexed).
    #[must_use]
    pub fn is_api_plugin(&self, id: &str) -> bool {
        self.api_plugins.contains_key(id) || self.installed_plugin_summaries.contains_key(id)
    }

    /// Returns the fully loaded API-1 plugin for `id`, if loaded.
    #[must_use]
    pub fn api_plugin(&self, id: &str) -> Option<&LoadedApiPlugin> {
        self.api_plugins.get(id).map(Arc::as_ref)
    }

    /// Returns the shared `Arc` handle to the loaded API-1 plugin for `id`, if loaded.
    #[must_use]
    pub fn api_plugin_arc(&self, id: &str) -> Option<&Arc<LoadedApiPlugin>> {
        self.api_plugins.get(id)
    }

    /// Returns the lightweight summary for an installed API-1 plugin, if present.
    #[must_use]
    pub fn installed_plugin_summary(&self, id: &str) -> Option<&InstalledPluginSummary> {
        self.installed_plugin_summaries.get(id)
    }

    /// Lists enabled installed API-1 plugins whose payloads have not yet been lazily loaded.
    #[must_use]
    pub fn api_plugins_needing_lazy_load(&self) -> Vec<(String, PathBuf)> {
        self.order
            .iter()
            .filter(|id| self.is_enabled(id) && !self.api_plugins.contains_key(id.as_str()))
            .filter_map(|id| {
                self.installed_plugin_summaries
                    .get(id)
                    .and_then(|s| s.source_dir.as_ref())
                    .map(|dir| (id.clone(), dir.clone()))
            })
            .collect()
    }

    /// Unified installed-plugin list containing both API-1 plugins and legacy shader packs.
    /// Loaded plugins are returned in registry order; lazy placeholders are skipped because
    /// their payloads are intentionally not materialized on the UI thread.
    #[must_use]
    pub fn installed_plugins(&self) -> Vec<InstalledPlugin> {
        let mut out = Vec::new();
        for id in &self.order {
            if let Some(plugin) = self.api_plugins.get(id) {
                out.push(InstalledPlugin::api1((**plugin).clone()));
            } else if let Some(pack) = self.imported_packs.get(id) {
                out.push(InstalledPlugin::shader_pack((**pack).clone()));
            }
        }
        out
    }

    /// Returns all enabled, fully loaded API-1 plugins in deterministic registry order.
    #[must_use]
    pub fn enabled_api_plugins(&self) -> Vec<&LoadedApiPlugin> {
        self.order
            .iter()
            .filter(|id| self.is_enabled(id))
            .filter_map(|id| self.api_plugins.get(id).map(Arc::as_ref))
            .collect()
    }

    /// Returns all enabled API-1 presets of `kind` in deterministic registry order, each with
    /// the plugin that contributes it.
    #[must_use]
    pub fn enabled_api_presets(
        &self,
        kind: crate::manifest::PresetKind,
    ) -> Vec<(&LoadedApiPlugin, &crate::api::LoadedPreset)> {
        let mut out = Vec::new();
        for id in &self.order {
            if self.is_enabled(id)
                && let Some(plugin) = self.api_plugins.get(id)
            {
                out.extend(
                    plugin
                        .presets
                        .iter()
                        .filter(|preset| preset.kind == kind)
                        .map(|preset| (plugin.as_ref(), preset)),
                );
            }
        }
        out
    }

    /// Looks up an enabled API-1 preset of `kind` by `zoidcraft:<plugin>/preset/<id>`,
    /// `zoidium:<plugin>/preset/<id>`, or `<plugin>/preset/<id>`.
    #[must_use]
    pub fn find_api_preset(
        &self,
        namespaced_id: &str,
        kind: crate::manifest::PresetKind,
    ) -> Option<(&LoadedApiPlugin, &crate::api::LoadedPreset)> {
        let trimmed = namespaced_id.trim();
        let stripped = trimmed
            .strip_prefix("zoidcraft:")
            .or_else(|| trimmed.strip_prefix("zoidium:"))
            .unwrap_or(trimmed);
        let (plugin_id, rest) = stripped.split_once('/')?;
        let preset_id = rest.strip_prefix("preset/")?;
        if !self.is_enabled(plugin_id) {
            return None;
        }
        let plugin = self.api_plugins.get(plugin_id)?;
        plugin
            .presets
            .iter()
            .find(|preset| preset.kind == kind && preset.id == preset_id)
            .map(|preset| (plugin.as_ref(), preset))
    }

    /// Finds the bytes of a font contributed by an enabled API-1 plugin. `key` may be the
    /// full contribution id `<plugin>/<font-id>`, the font id, the font name, or the font file
    /// name (all case-insensitive); ids take precedence over names so two plugins can ship
    /// fonts of the same family name without ambiguity.
    #[must_use]
    pub fn find_api_font_bytes(&self, key: &str) -> Option<&[u8]> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return None;
        }
        let lower = trimmed.to_ascii_lowercase();
        let mut by_name: Option<&[u8]> = None;
        for id in &self.order {
            if !self.is_enabled(id) {
                continue;
            }
            let Some(plugin) = self.api_plugins.get(id) else {
                continue;
            };
            for font in &plugin.fonts {
                let full_id = format!("{}/{}", plugin.manifest.id, font.id);
                if trimmed == font.id
                    || trimmed == full_id
                    || lower == font.id.to_ascii_lowercase()
                    || lower == full_id.to_ascii_lowercase()
                {
                    return Some(&font.bytes[..]);
                }
                if by_name.is_none()
                    && (lower == font.name.to_ascii_lowercase()
                        || lower == font.file.to_ascii_lowercase())
                {
                    by_name = Some(&font.bytes[..]);
                }
            }
        }
        by_name
    }

    /// Returns `expression` with the functions of enabled plugins that it uses defined before it.
    #[must_use]
    pub fn with_expression_functions<'a>(&self, expression: &'a str) -> Cow<'a, str> {
        add_expression_functions(
            expression,
            self.order
                .iter()
                .filter(|id| self.is_enabled(id))
                .filter_map(|id| self.api_plugins.get(id))
                .map(|plugin| plugin.manifest.contributes.functions.as_slice()),
        )
    }

    /// Stores a JSON configuration blob for a registered plugin.
    pub fn set_plugin_config(&mut self, id: &str, config: Value) -> Result<(), PluginError> {
        if !self.descriptors.contains_key(id) {
            return Err(PluginError::NotFound { id: id.to_owned() });
        }
        self.configs.insert(id.to_owned(), config);
        Ok(())
    }

    /// Reads the stored JSON configuration blob for a plugin, if any.
    pub fn plugin_config(&self, id: &str) -> Option<&Value> {
        self.configs.get(id)
    }

    /// Exports current enabled optional plugin IDs and per-plugin configs for JSON persistence.
    /// Hidden `always_enabled` plugins (`core`) are excluded from persisted metadata per Spec 04 §5.1.
    pub fn export_settings(&self) -> PluginSettingsState {
        let enabled_plugins = self
            .enabled
            .iter()
            .filter(|id| {
                self.descriptors
                    .get(*id)
                    .is_some_and(|desc| !desc.always_enabled)
            })
            .cloned()
            .collect();
        PluginSettingsState {
            schema_version: PluginSettingsState::CURRENT_SCHEMA_VERSION,
            enabled_plugins,
            plugin_configs: self.configs.clone(),
        }
    }

    /// Applies persisted [`PluginSettingsState`] while preserving `always_enabled` plugins
    /// and ignoring unknown plugin IDs gracefully.
    pub fn apply_settings(&mut self, settings: &PluginSettingsState) {
        let prev_enabled = self.enabled.clone();
        let prev_configs = self.configs.clone();
        self.enabled.clear();
        self.enabled_builtins = 0;
        self.optional_enabled_count = 0;
        let to_enable: Vec<(String, bool)> = self
            .descriptors
            .values()
            .filter(|desc| desc.always_enabled || settings.enabled_plugins.contains(&desc.id))
            .map(|desc| (desc.id.clone(), desc.always_enabled))
            .collect();
        for (id, always_enabled) in to_enable {
            // Not `insert_enabled`: that bumps the revision per plugin, while applying
            // settings is one change (or none at all when a snapshot restore re-applies
            // identical settings).
            let bit = builtin_plugin_bit(&id);
            if self.enabled.insert(id) {
                if let Some(mask) = bit {
                    self.enabled_builtins |= mask;
                }
                if !always_enabled {
                    self.optional_enabled_count += 1;
                }
            }
        }
        self.configs = settings
            .plugin_configs
            .iter()
            .filter(|(id, _)| self.descriptors.contains_key(*id))
            .map(|(id, val)| (id.clone(), val.clone()))
            .collect();
        // Restoring an undo snapshot reapplies identical settings; only a real change
        // invalidates what depends on the registry.
        if self.enabled != prev_enabled || self.configs != prev_configs {
            self.bump_revision();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::descriptor::PluginKind;
    use crate::persistence::PreservedPluginData;

    #[test]
    fn builtin_catalog_completeness_and_categories() {
        let reg = PluginRegistry::new();

        let required_ids = [
            "core",
            "easing-plus",
            "expressions-plus",
            "shader-plus",
            "player-plus",
            "asset-manager",
            "precomp-plus",
            "gif-support",
            "graph-plus",
            "motion-path",
            "mp4-export",
            "light-plus",
            "geometry-plus",
            "repeater",
            "effector-plus",
            "material-plus",
            "text-plus",
            "expresstext-plus",
            "particles-plus",
            "trapcode-suite",
            "optical-flares",
            "camera-plus",
            "shape-plus",
            "constraints",
            "native-fx",
            "openzoid-legacy",
            "magic-looks",
            "node-effect",
            "layer-input",
            "smart-motion-blur-lite",
            "sglow-hq-v2-preview",
        ];

        for id in required_ids {
            let desc = reg
                .get(id)
                .unwrap_or_else(|| panic!("missing built-in plugin '{id}'"));
            assert_eq!(desc.id, id);
            assert_eq!(desc.native_namespace(), format!("zoidcraft:{id}"));
            assert_eq!(desc.compat_namespace(), format!("zoidium:{id}"));
        }

        // Core is hidden, always enabled, and Kind::Core.
        let core = reg.get("core").expect("core plugin must exist");
        assert!(core.always_enabled);
        assert!(!core.visible);
        assert_eq!(core.kind, PluginKind::Core);

        // Experimental category contains layer-input with warning banner.
        let experimental = reg.visible_in_category(PluginCategory::Experimental);
        assert_eq!(experimental.len(), 1);
        assert_eq!(experimental[0].id, "layer-input");
        assert!(experimental[0].warning.is_some());
        assert!(PluginCategory::Experimental.collapsed_by_default());

        // Visible utility list does not expose hidden core.
        let utilities = reg.visible_in_category(PluginCategory::Utilities);
        assert!(utilities.iter().all(|d| d.id != "core"));
        assert_eq!(utilities.len(), 10);
    }

    #[test]
    fn vanilla_cm3_mode_and_core_lock() {
        let mut reg = PluginRegistry::new();
        assert!(!reg.is_vanilla_cm3_mode());
        assert!(reg.is_enabled("core"));
        assert!(reg.is_enabled("expressions-plus"));

        let no_deps = BTreeSet::new();

        // Attempting to disable `core` must fail with AlwaysEnabled.
        assert_eq!(
            reg.disable("core", &no_deps),
            Err(PluginError::AlwaysEnabled {
                id: "core".to_owned(),
            })
        );
        assert!(reg.is_enabled("core"));

        // Disabling all optional plugins switches to Vanilla CM3 mode while keeping core active.
        reg.disable_all_optional();
        assert!(reg.is_vanilla_cm3_mode());
        assert!(reg.is_enabled("core"));
        assert!(!reg.is_enabled("expressions-plus"));
        assert!(!reg.is_enabled("shader-plus"));

        // Re-enabling any optional plugin exits Vanilla CM3 mode.
        reg.enable("graph-plus").expect("graph-plus should enable");
        assert!(!reg.is_vanilla_cm3_mode());
        assert!(reg.is_enabled("graph-plus"));

        // Disabling it returns to Vanilla CM3 mode.
        reg.disable("graph-plus", &no_deps)
            .expect("unused plugin should disable");
        assert!(reg.is_vanilla_cm3_mode());
    }

    #[test]
    fn in_use_lock_prevents_disabling_active_project_dependencies() {
        let mut reg = PluginRegistry::new();
        reg.enable("camera-plus").expect("enable camera-plus");

        let mut active_deps = BTreeSet::new();
        active_deps.insert("camera-plus".to_owned());
        active_deps.insert("expressions-plus".to_owned());

        assert_eq!(
            reg.disable("camera-plus", &active_deps),
            Err(PluginError::InUse {
                id: "camera-plus".to_owned(),
            })
        );
        assert!(reg.is_enabled("camera-plus"));

        // Checked bulk disable must also reject without mutating state.
        assert!(matches!(
            reg.disable_all_optional_checked(&active_deps),
            Err(PluginError::InUse { .. })
        ));
        assert!(reg.is_enabled("expressions-plus"));

        // Unreferenced plugin can still be disabled freely.
        reg.disable("player-plus", &active_deps)
            .expect("unreferenced plugin should disable");
        assert!(!reg.is_enabled("player-plus"));

        // Unknown plugin ID returns NotFound.
        assert_eq!(
            reg.disable("nonexistent-plugin", &active_deps),
            Err(PluginError::NotFound {
                id: "nonexistent-plugin".to_owned(),
            })
        );
    }

    #[test]
    fn settings_persistence_and_preserved_plugin_data_round_trip() {
        let mut reg = PluginRegistry::new();
        reg.disable_all_optional();
        reg.enable("easing-plus").expect("enable easing-plus");
        reg.enable("native-fx").expect("enable native-fx");
        reg.set_plugin_config("native-fx", json!({ "maxTaps": 64, "quality": "high" }))
            .expect("set config");

        let exported = reg.export_settings();
        // `core` must never be written to persisted enabled_plugins.
        assert!(!exported.enabled_plugins.contains("core"));
        assert!(exported.enabled_plugins.contains("easing-plus"));
        assert!(exported.enabled_plugins.contains("native-fx"));

        let json_str = exported.to_json_pretty().expect("serialize settings");
        let parsed = PluginSettingsState::from_json_str(&json_str).expect("deserialize settings");
        assert_eq!(exported, parsed);

        let mut restored = PluginRegistry::new();
        restored.apply_settings(&parsed);
        assert!(restored.is_enabled("core"));
        assert!(restored.is_enabled("easing-plus"));
        assert!(restored.is_enabled("native-fx"));
        assert!(!restored.is_enabled("shader-plus"));
        assert_eq!(
            restored.plugin_config("native-fx"),
            Some(&json!({ "maxTaps": 64, "quality": "high" }))
        );

        // PreservedPluginData lossless round-trip for disabled/unknown plugin payloads.
        let mut preserved = PreservedPluginData::new();
        preserved.insert(
            "zoidium:magic-looks",
            json!({
                "looksInstances": [
                    { "tool": "exposure", "amount": 0.42, "enabled": true },
                    { "tool": "halation", "radius": 18.5 }
                ],
                "unknownExtra": [1, "two", null, { "nested": true }]
            }),
        );
        preserved.insert(
            "thirdparty:custom-shader-pack",
            json!({ "version": 3, "rawBlob": "preserve-verbatim" }),
        );
        assert_eq!(preserved.len(), 2);
        assert!(!preserved.is_empty());

        let raw_json = serde_json::to_string(&preserved).expect("serialize preserved data");
        let round_tripped: PreservedPluginData =
            serde_json::from_str(&raw_json).expect("deserialize preserved data");
        assert_eq!(round_tripped, preserved);
        assert_eq!(
            round_tripped.get("thirdparty:custom-shader-pack"),
            Some(&json!({ "version": 3, "rawBlob": "preserve-verbatim" }))
        );
    }

    #[test]
    fn bitmask_and_optional_count_stay_in_sync_with_enabled_set() {
        let builtins = builtin_plugins();
        let mut seen_bits = 0u64;
        for desc in &builtins {
            let bit = builtin_plugin_bit(&desc.id)
                .unwrap_or_else(|| panic!("builtin plugin '{}' missing from bitmask", desc.id));
            assert_eq!(bit.count_ones(), 1);
            assert_eq!(
                seen_bits & bit,
                0,
                "duplicate bitmask entry for '{}'",
                desc.id
            );
            seen_bits |= bit;
        }

        let assert_invariants = |reg: &PluginRegistry| {
            for desc in reg.all() {
                assert_eq!(
                    reg.is_enabled(&desc.id),
                    reg.enabled_ids().contains(&desc.id),
                    "is_enabled mismatch for '{}'",
                    desc.id
                );
            }
            let expected_vanilla = reg
                .enabled_ids()
                .iter()
                .all(|id| reg.get(id).is_some_and(|desc| desc.always_enabled));
            assert_eq!(reg.is_vanilla_cm3_mode(), expected_vanilla);
        };

        let mut reg = PluginRegistry::new();
        assert_invariants(&reg);

        // Register a non-builtin user plugin enabled by default.
        let custom = PluginDescriptor {
            id: "custom-user-pack".to_owned(),
            name: "Custom User Pack".to_owned(),
            author: "User".to_owned(),
            version: "1.0.0".to_owned(),
            category: PluginCategory::Adjustment,
            kind: PluginKind::ShaderPack,
            tagline: "Custom".to_owned(),
            description: "Custom".to_owned(),
            default_enabled: true,
            always_enabled: false,
            visible: true,
            warning: None,
            accent_color: [0, 0, 0],
            features: Vec::new(),
        };
        reg.register(custom).expect("register custom");
        assert!(reg.is_enabled("custom-user-pack"));
        assert_invariants(&reg);

        // Idempotent enable & disable must not drift optional_enabled_count.
        let no_deps = BTreeSet::new();
        reg.enable("expressions-plus").unwrap();
        reg.enable("expressions-plus").unwrap();
        assert_invariants(&reg);
        reg.disable("expressions-plus", &no_deps).unwrap();
        reg.disable("expressions-plus", &no_deps).unwrap();
        assert_invariants(&reg);

        reg.disable_all_optional();
        assert!(reg.is_vanilla_cm3_mode());
        assert!(!reg.is_enabled("custom-user-pack"));
        assert_invariants(&reg);

        reg.enable("custom-user-pack").unwrap();
        assert!(!reg.is_vanilla_cm3_mode());
        assert_invariants(&reg);

        reg.disable("custom-user-pack", &no_deps).unwrap();
        assert!(reg.is_vanilla_cm3_mode());
        assert_invariants(&reg);

        reg.reset_to_defaults();
        assert!(!reg.is_vanilla_cm3_mode());
        assert_invariants(&reg);
    }

    #[test]
    fn enabled_shader_pack_effects_gates_all_three_packs() {
        let mut reg = PluginRegistry::new();
        let no_deps = BTreeSet::new();

        // All 3 shader packs are disabled by default.
        assert!(reg.enabled_shader_pack_effects().is_empty());
        assert!(
            reg.find_shader_pack_effect("afterclip-warp-stretch")
                .is_none()
        );
        assert!(reg.find_shader_pack_effect("ccfx-puddle").is_none());
        assert!(reg.find_shader_pack_effect("pack4-chromabba").is_none());

        // Enabling afterclip exposes only afterclip effects.
        reg.enable("afterclip").expect("enable afterclip");
        let afterclip_fx = reg.enabled_shader_pack_effects();
        assert!(!afterclip_fx.is_empty());
        assert!(afterclip_fx.iter().all(|e| e.plugin_id == "afterclip"));
        let stretch = reg
            .find_shader_pack_effect("afterclip-warp-stretch")
            .expect("afterclip stretch visible when enabled");
        assert_eq!(
            stretch.namespaced_id(),
            "zoidcraft:afterclip/afterclip-warp-stretch"
        );
        assert_eq!(
            reg.find_shader_pack_effect("zoidcraft:afterclip/afterclip-warp-stretch"),
            Some(stretch)
        );
        assert_eq!(
            reg.find_shader_pack_effect("zoidium:afterclip/afterclip-warp-stretch"),
            Some(stretch)
        );
        assert!(reg.find_shader_pack_effect("ccfx-puddle").is_none());
        assert!(reg.find_shader_pack_effect("pack4-chromabba").is_none());

        // Enabling ccfx-shader-pack adds CCFX effects.
        reg.enable("ccfx-shader-pack").expect("enable ccfx");
        assert!(reg.find_shader_pack_effect("ccfx-puddle").is_some());
        assert!(reg.find_shader_pack_effect("pack4-chromabba").is_none());

        // Enabling alipfx-shader-pack-4 exposes all 3 packs.
        reg.enable("alipfx-shader-pack-4").expect("enable pack 4");
        let all_enabled = reg.enabled_shader_pack_effects();
        assert_eq!(all_enabled.len(), builtin_shader_pack_effects().len());
        assert!(reg.find_shader_pack_effect("pack4-chromabba").is_some());

        // Disabling one pack removes only its effects.
        reg.disable("ccfx-shader-pack", &no_deps)
            .expect("disable ccfx");
        assert!(reg.find_shader_pack_effect("ccfx-puddle").is_none());
        assert!(
            reg.find_shader_pack_effect("afterclip-warp-stretch")
                .is_some()
        );
        assert!(reg.find_shader_pack_effect("pack4-chromabba").is_some());

        // Vanilla CM3 mode disables all shader packs.
        reg.disable_all_optional();
        assert!(reg.enabled_shader_pack_effects().is_empty());
    }

    #[test]
    fn cloned_registry_shares_imported_pack_arc_and_tracks_revision() {
        let mut reg = PluginRegistry::new();
        let rev0 = reg.revision();
        let pack = InstalledShaderPack {
            descriptor: PluginDescriptor {
                id: "shared-pack".to_owned(),
                name: "Shared Pack".to_owned(),
                author: "Tester".to_owned(),
                version: "1.0.0".to_owned(),
                category: PluginCategory::Adjustment,
                kind: PluginKind::ShaderPack,
                tagline: "Shared".to_owned(),
                description: String::new(),
                default_enabled: true,
                always_enabled: false,
                visible: true,
                warning: None,
                accent_color: [100, 150, 200],
                features: vec!["shader-pack".to_owned()],
            },
            pack_category: "SHARED".to_owned(),
            effects: Vec::new(),
            groups: Vec::new(),
            skipped: Vec::new(),
            source_dir: None,
        };
        reg.install_shader_pack(pack, true).expect("install pack");
        let rev1 = reg.revision();
        assert!(rev1 > rev0);

        let cloned = reg.clone();
        assert!(
            Arc::ptr_eq(
                reg.imported_pack_arc("shared-pack").expect("orig arc"),
                cloned.imported_pack_arc("shared-pack").expect("cloned arc"),
            ),
            "cloning PluginRegistry must share imported shader packs by Arc without deep copy"
        );

        let no_deps = BTreeSet::new();
        reg.disable("shared-pack", &no_deps).expect("disable pack");
        let rev2 = reg.revision();
        assert!(rev2 > rev1);
        reg.remove_imported_shader_pack("shared-pack")
            .expect("remove pack");
        assert!(reg.revision() > rev2);
    }

    #[test]
    fn semver_comparison_handles_ordering_prereleases_and_unknown_text() {
        use std::cmp::Ordering;

        assert_eq!(
            compare_semver_versions("1.2.0", "1.0.0"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_semver_versions("v2.0.0+build.9", "1.9.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_semver_versions("1.2", "1.1.9"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_semver_versions("1.0.0", "1.0.0-beta.1"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_semver_versions("1.0.0-beta.10", "1.0.0-beta.2"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_semver_versions("1.0.0+meta", "v1.0.0"),
            Some(Ordering::Equal)
        );
        assert!(is_saved_plugin_version_newer("1.1.0", "1.0.0"));
        assert!(!is_saved_plugin_version_newer("1.0.0", "1.0.0"));
        assert!(!is_saved_plugin_version_newer("0.9.9", "1.0.0"));

        // Bare-integer Zoidium plugin versions ("2", "28", "57") and unknown text must not compare.
        for unknown in [
            "", "2", "28", "57", "dev", "nightly", "1.2.x", "1.2.3.4", "1.0.0-", "1.0.0+",
        ] {
            assert_eq!(
                compare_semver_versions(unknown, "1.0.0"),
                None,
                "foreign/unknown version {unknown:?} must not parse as semver"
            );
            assert!(!is_saved_plugin_version_newer(unknown, "1.0.0"));
        }
    }

    #[test]
    fn newer_enabled_plugin_versions_reports_only_enabled_newer_plugins() {
        let mut reg = PluginRegistry::new();
        reg.enable("expressions-plus").expect("enable expressions");
        reg.enable("shape-plus").expect("enable shape");
        let no_deps = BTreeSet::new();
        reg.disable("native-fx", &no_deps)
            .expect("disable native-fx");

        let mut versions = BTreeMap::new();
        versions.insert("expressions-plus".to_owned(), "2.1.0".to_owned());
        versions.insert("shape-plus".to_owned(), "unknown-dev".to_owned());
        versions.insert("native-fx".to_owned(), "3.0.0".to_owned());
        versions.insert("easing-plus".to_owned(), "1.0.0".to_owned());

        let newer = reg.newer_enabled_plugin_versions(&versions);
        assert_eq!(newer.len(), 1);
        assert_eq!(newer[0].id, "expressions-plus");
        assert_eq!(newer[0].saved_version, "2.1.0");
        assert_eq!(newer[0].installed_version, "1.0.0");
    }
}

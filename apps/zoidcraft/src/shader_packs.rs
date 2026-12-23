//! Background shader pack discovery, lazy loading, importing, and removal.
//!
//! Startup scans only lightweight `zc-pack-summary.json` files off the UI thread so launch
//! never blocks or compiles shaders. Full pack parsing, custom-shader compiler validation,
//! and disk persistence run on background threads.

use super::*;

use zc_plugin::PluginValidationHooks;
#[cfg(not(target_arch = "wasm32"))]
use zc_plugin::{
    InstalledPackSummary, InstalledPluginSummary, InstalledShaderPack, LoadedApiPlugin,
    import_api_plugin_from_path, import_pack_from_path, load_installed_pack_from_dir,
    load_installed_plugin_from_dir, persist_pack_to_dir, persist_plugin_to_dir,
    remove_installed_pack_dir, remove_installed_plugin_dir, scan_installed_pack_summaries,
    scan_installed_plugin_summaries,
};
#[cfg(any(test, target_arch = "wasm32"))]
use zc_plugin::{import_api_plugin_from_zip_bytes, import_pack_from_zip_bytes};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_shader_packs_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("ZoidCraft")
                .join("shader-packs");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(appdata)
                .join("ZoidCraft")
                .join("shader-packs");
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(xdg).join("zoidcraft").join("shader-packs");
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("zoidcraft")
                .join("shader-packs");
        }
    }
    std::env::temp_dir().join("zoidcraft-shader-packs")
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_api_plugins_dir() -> PathBuf {
    default_shader_packs_dir()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("plugins")
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn api_plugin_validation_hooks() -> PluginValidationHooks<'static> {
    PluginValidationHooks::new(&zc_session::validate_pack_shader_glsl)
        .with_functions(&zc_session::validate_api_plugin_function)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ShaderPackImportOutcome {
    pub(crate) source_label: String,
    pub(crate) result: Result<InstalledShaderPack, String>,
}

#[cfg(not(target_arch = "wasm32"))]
type LazyPackLoadRx = Receiver<Result<InstalledShaderPack, String>>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ApiPluginImportOutcome {
    pub(crate) source_label: String,
    pub(crate) result: Result<LoadedApiPlugin, String>,
}

#[cfg(not(target_arch = "wasm32"))]
type LazyApiPluginLoadRx = Receiver<Result<LoadedApiPlugin, String>>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ShaderPackWorkerState {
    pub(crate) packs_dir: PathBuf,
    pub(crate) pending_startup_scan: Option<Receiver<Vec<InstalledPackSummary>>>,
    pub(crate) pending_lazy_loads: HashMap<String, LazyPackLoadRx>,
    /// Pack IDs whose lazy load failed or whose worker disconnected; not retried until
    /// re-imported, removed, or toggled off and back on.
    pub(crate) failed_lazy_loads: BTreeSet<String>,
    pub(crate) pending_imports: Vec<Receiver<ShaderPackImportOutcome>>,
    pub(crate) plugins_dir: PathBuf,
    pub(crate) pending_api_startup_scan: Option<Receiver<Vec<InstalledPluginSummary>>>,
    pub(crate) pending_api_lazy_loads: HashMap<String, LazyApiPluginLoadRx>,
    pub(crate) failed_api_lazy_loads: BTreeSet<String>,
    pub(crate) pending_api_imports: Vec<Receiver<ApiPluginImportOutcome>>,
    /// Saved enabled plugin IDs from `UserPreferences` at launch, applied once background
    /// startup pack summaries arrive so user-imported packs remember their enabled state.
    pub(crate) saved_enabled_plugins: BTreeSet<String>,
    pub(crate) has_saved_preferences: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl ShaderPackWorkerState {
    pub(crate) fn new_idle(
        packs_dir: PathBuf,
        saved_enabled_plugins: BTreeSet<String>,
        has_saved_preferences: bool,
    ) -> Self {
        Self {
            packs_dir,
            pending_startup_scan: None,
            pending_lazy_loads: HashMap::new(),
            failed_lazy_loads: BTreeSet::new(),
            pending_imports: Vec::new(),
            plugins_dir: default_api_plugins_dir(),
            pending_api_startup_scan: None,
            pending_api_lazy_loads: HashMap::new(),
            failed_api_lazy_loads: BTreeSet::new(),
            pending_api_imports: Vec::new(),
            saved_enabled_plugins,
            has_saved_preferences,
        }
    }

    pub(crate) fn has_active_work(&self) -> bool {
        self.pending_startup_scan.is_some()
            || !self.pending_lazy_loads.is_empty()
            || !self.pending_imports.is_empty()
            || self.pending_api_startup_scan.is_some()
            || !self.pending_api_lazy_loads.is_empty()
            || !self.pending_api_imports.is_empty()
    }
}

pub(crate) fn format_skipped_entries_notice(
    pack_name: &str,
    skipped: &[zc_plugin::SkippedPackEntry],
) -> String {
    let preview: Vec<String> = skipped
        .iter()
        .take(3)
        .map(|s| format!("{} ({})", s.id, s.reason))
        .collect();
    let extra = skipped.len().saturating_sub(preview.len());
    if extra > 0 {
        format!(
            "{pack_name}: skipped {} broken entries ({}; +{extra} more).",
            skipped.len(),
            preview.join("; ")
        )
    } else {
        format!(
            "{pack_name}: skipped {} broken {}: {}.",
            skipped.len(),
            if skipped.len() == 1 {
                "entry"
            } else {
                "entries"
            },
            preview.join("; ")
        )
    }
}

pub(crate) fn format_skipped_contributions_notice(
    plugin_name: &str,
    skipped: &[zc_plugin::SkippedContribution],
) -> String {
    let preview: Vec<String> = skipped
        .iter()
        .take(3)
        .map(|s| format!("{}/{} ({})", s.kind, s.id, s.reason))
        .collect();
    let extra = skipped.len().saturating_sub(preview.len());
    if extra > 0 {
        format!(
            "{plugin_name}: skipped {} broken contributions ({}; +{extra} more).",
            skipped.len(),
            preview.join("; ")
        )
    } else {
        format!(
            "{plugin_name}: skipped {} broken contributions: {}.",
            skipped.len(),
            preview.join("; ")
        )
    }
}

impl ZoidCraftApp {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn spawn_startup_shader_pack_scan(&mut self) {
        let dir = self.shader_packs.packs_dir.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let summaries = scan_installed_pack_summaries(&dir);
            let _ = tx.send(summaries);
        });
        self.shader_packs.pending_startup_scan = Some(rx);

        let plugins_dir = self.shader_packs.plugins_dir.clone();
        let (api_tx, api_rx) = mpsc::channel();
        thread::spawn(move || {
            let summaries = scan_installed_plugin_summaries(&plugins_dir);
            let _ = api_tx.send(summaries);
        });
        self.shader_packs.pending_api_startup_scan = Some(api_rx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn spawn_lazy_load_for_enabled_packs(&mut self) {
        self.shader_packs
            .failed_lazy_loads
            .retain(|id| self.session.plugins.is_enabled(id));
        for (pack_id, dir) in self.session.plugins.packs_needing_lazy_load() {
            if self.shader_packs.pending_lazy_loads.contains_key(&pack_id)
                || self.shader_packs.failed_lazy_loads.contains(&pack_id)
            {
                continue;
            }
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let res = load_installed_pack_from_dir(&dir, zc_session::validate_pack_shader_glsl)
                    .map_err(|e| e.to_string());
                let _ = tx.send(res);
            });
            self.shader_packs.pending_lazy_loads.insert(pack_id, rx);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn spawn_lazy_load_for_enabled_api_plugins(&mut self) {
        self.shader_packs
            .failed_api_lazy_loads
            .retain(|id| self.session.plugins.is_enabled(id));
        for (plugin_id, dir) in self.session.plugins.api_plugins_needing_lazy_load() {
            if self
                .shader_packs
                .pending_api_lazy_loads
                .contains_key(&plugin_id)
                || self.shader_packs.failed_api_lazy_loads.contains(&plugin_id)
            {
                continue;
            }
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let res = load_installed_plugin_from_dir(&dir, &api_plugin_validation_hooks())
                    .map_err(|e| e.to_string());
                let _ = tx.send(res);
            });
            self.shader_packs
                .pending_api_lazy_loads
                .insert(plugin_id, rx);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_shader_pack_workers(&mut self, ctx: &egui::Context) {
        let mut changed = false;

        if let Some(rx) = &self.shader_packs.pending_startup_scan {
            match rx.try_recv() {
                Ok(summaries) => {
                    self.shader_packs.pending_startup_scan = None;
                    for summary in summaries {
                        let id = summary.descriptor.id.clone();
                        let should_enable = if self.shader_packs.has_saved_preferences {
                            self.shader_packs.saved_enabled_plugins.contains(&id)
                        } else {
                            summary.descriptor.default_enabled
                        };
                        if self
                            .session
                            .plugins
                            .register_installed_pack_summary(summary, should_enable)
                            .is_ok()
                        {
                            if should_enable {
                                let _ = self.session.plugins.enable(&id);
                            }
                            changed = true;
                        }
                    }
                    if changed {
                        self.cached_missing_plugins_revision = None;
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.shader_packs.pending_startup_scan = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(rx) = &self.shader_packs.pending_api_startup_scan {
            match rx.try_recv() {
                Ok(summaries) => {
                    self.shader_packs.pending_api_startup_scan = None;
                    for summary in summaries {
                        let id = summary.descriptor.id.clone();
                        let should_enable = if self.shader_packs.has_saved_preferences {
                            self.shader_packs.saved_enabled_plugins.contains(&id)
                        } else {
                            summary.descriptor.default_enabled
                        };
                        if self
                            .session
                            .plugins
                            .register_installed_plugin_summary(summary, should_enable)
                            .is_ok()
                        {
                            if should_enable {
                                let _ = self.session.plugins.enable(&id);
                            }
                            changed = true;
                        }
                    }
                    if changed {
                        self.cached_missing_plugins_revision = None;
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.shader_packs.pending_api_startup_scan = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        let lazy_ids: Vec<String> = self
            .shader_packs
            .pending_lazy_loads
            .keys()
            .cloned()
            .collect();
        for pack_id in lazy_ids {
            let outcome = self
                .shader_packs
                .pending_lazy_loads
                .get(&pack_id)
                .map(Receiver::try_recv);
            match outcome {
                Some(Ok(Ok(pack))) => {
                    self.shader_packs.pending_lazy_loads.remove(&pack_id);
                    self.shader_packs.failed_lazy_loads.remove(&pack_id);
                    let pack_name = pack.descriptor.name.clone();
                    let skipped = pack.skipped.clone();
                    let keep_enabled = self.session.plugins.is_enabled(&pack_id);
                    if self
                        .session
                        .plugins
                        .install_shader_pack(pack, keep_enabled)
                        .is_ok()
                    {
                        self.workspace.panels.clear_pack_thumbnails();
                        self.cached_missing_plugins_revision = None;
                        if !skipped.is_empty() {
                            self.workspace.panels.plugin_notice =
                                Some(format_skipped_entries_notice(&pack_name, &skipped));
                        }
                        changed = true;
                    }
                }
                Some(Ok(Err(err))) => {
                    self.shader_packs.pending_lazy_loads.remove(&pack_id);
                    self.shader_packs.failed_lazy_loads.insert(pack_id.clone());
                    self.workspace.panels.plugin_notice =
                        Some(format!("Failed to load effect pack '{pack_id}': {err}"));
                    changed = true;
                }
                Some(Err(TryRecvError::Disconnected)) => {
                    self.shader_packs.pending_lazy_loads.remove(&pack_id);
                    self.shader_packs.failed_lazy_loads.insert(pack_id.clone());
                    self.workspace.panels.plugin_notice = Some(format!(
                        "Failed to load effect pack '{pack_id}': worker stopped unexpectedly"
                    ));
                    changed = true;
                }
                Some(Err(TryRecvError::Empty)) | None => {}
            }
        }

        let api_lazy_ids: Vec<String> = self
            .shader_packs
            .pending_api_lazy_loads
            .keys()
            .cloned()
            .collect();
        for plugin_id in api_lazy_ids {
            let outcome = self
                .shader_packs
                .pending_api_lazy_loads
                .get(&plugin_id)
                .map(Receiver::try_recv);
            match outcome {
                Some(Ok(Ok(plugin))) => {
                    self.shader_packs.pending_api_lazy_loads.remove(&plugin_id);
                    self.shader_packs.failed_api_lazy_loads.remove(&plugin_id);
                    let plugin_name = plugin.manifest.name.clone();
                    let skipped = plugin.manifest.contributes.skipped.clone();
                    let keep_enabled = self.session.plugins.is_enabled(&plugin_id);
                    if self
                        .session
                        .plugins
                        .install_api_plugin(plugin, keep_enabled)
                        .is_ok()
                    {
                        self.cached_missing_plugins_revision = None;
                        if !skipped.is_empty() {
                            self.workspace.panels.plugin_notice =
                                Some(format_skipped_contributions_notice(&plugin_name, &skipped));
                        }
                        changed = true;
                    }
                }
                Some(Ok(Err(err))) => {
                    self.shader_packs.pending_api_lazy_loads.remove(&plugin_id);
                    self.shader_packs
                        .failed_api_lazy_loads
                        .insert(plugin_id.clone());
                    self.workspace.panels.plugin_notice =
                        Some(format!("Failed to load plugin '{plugin_id}': {err}"));
                    changed = true;
                }
                Some(Err(TryRecvError::Disconnected)) => {
                    self.shader_packs.pending_api_lazy_loads.remove(&plugin_id);
                    self.shader_packs
                        .failed_api_lazy_loads
                        .insert(plugin_id.clone());
                    self.workspace.panels.plugin_notice = Some(format!(
                        "Failed to load plugin '{plugin_id}': worker stopped unexpectedly"
                    ));
                    changed = true;
                }
                Some(Err(TryRecvError::Empty)) | None => {}
            }
        }

        // Switching a previously failed pack off clears its failure latch so enabling it
        // again retries once.
        self.shader_packs
            .failed_lazy_loads
            .retain(|id| self.session.plugins.is_enabled(id));

        let pending_imports = std::mem::take(&mut self.shader_packs.pending_imports);
        let mut remaining_imports = Vec::new();
        for rx in pending_imports {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.finish_imported_shader_pack(outcome.result, &outcome.source_label);
                    changed = true;
                }
                Err(TryRecvError::Disconnected) => {}
                Err(TryRecvError::Empty) => remaining_imports.push(rx),
            }
        }
        self.shader_packs.pending_imports = remaining_imports;

        let pending_api_imports = std::mem::take(&mut self.shader_packs.pending_api_imports);
        let mut remaining_api_imports = Vec::new();
        for rx in pending_api_imports {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.finish_imported_api_plugin(outcome.result, &outcome.source_label);
                    changed = true;
                }
                Err(TryRecvError::Disconnected) => {}
                Err(TryRecvError::Empty) => remaining_api_imports.push(rx),
            }
        }
        self.shader_packs.pending_api_imports = remaining_api_imports;

        if self
            .session
            .plugins
            .api_plugins_needing_lazy_load()
            .iter()
            .any(|(id, _)| !self.shader_packs.failed_api_lazy_loads.contains(id))
        {
            self.spawn_lazy_load_for_enabled_api_plugins();
        }

        // Trigger lazy background loading only when the user opens the Effects picker or
        // visits the Effects/Plugins panel and an enabled pack is still unloaded and unfailed.
        let wants_lazy_packs = self.workspace.panels.add_effect_open
            || self.workspace.is_tab_shown(SideTab::Effects)
            || self.workspace.is_tab_shown(SideTab::Plugins);
        if wants_lazy_packs
            && self
                .session
                .plugins
                .packs_needing_lazy_load()
                .iter()
                .any(|(id, _)| !self.shader_packs.failed_lazy_loads.contains(id))
        {
            self.spawn_lazy_load_for_enabled_packs();
        }

        self.workspace.panels.shader_packs_loading = self.shader_packs.has_active_work();
        if changed || self.shader_packs.has_active_work() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    pub(crate) fn finish_imported_api_plugin(
        &mut self,
        result: Result<zc_plugin::LoadedApiPlugin, String>,
        source_label: &str,
    ) {
        match result {
            Ok(plugin) => {
                let plugin_id = plugin.manifest.id.clone();
                let plugin_name = plugin.manifest.name.clone();
                let contribution_count = plugin.manifest.contributes.valid_count();
                let skipped = plugin.manifest.contributes.skipped.clone();
                let needs_runtime = plugin.needs_geometry_audio_runtime();
                #[cfg(not(target_arch = "wasm32"))]
                self.shader_packs.failed_api_lazy_loads.remove(&plugin_id);
                match self.session.plugins.install_api_plugin(plugin, true) {
                    Ok(replaced) => {
                        if replaced {
                            self.session.module_runtime.drop_plugin(&plugin_id);
                            self.session.plugin_audio_provider().drop_plugin(&plugin_id);
                        }
                        self.dismissed_missing_plugins.remove(&plugin_id);
                        self.cached_missing_plugins_revision = None;
                        if !skipped.is_empty() {
                            self.workspace.panels.plugin_notice =
                                Some(format_skipped_contributions_notice(&plugin_name, &skipped));
                        } else {
                            self.workspace.panels.plugin_notice = None;
                        }
                        let verb = if replaced { "Updated" } else { "Installed" };
                        let mut summary =
                            format!("{verb} {plugin_name} ({contribution_count} contributions)");
                        if needs_runtime {
                            summary.push_str("; geometry/audio need the module runtime");
                        }
                        if !skipped.is_empty() {
                            summary.push_str(&format!("; skipped {} broken", skipped.len()));
                        }
                        self.show_toast(summary);
                    }
                    Err(err) => {
                        self.workspace.panels.plugin_notice =
                            Some(format!("Could not install {source_label}: {err}"));
                        self.show_toast(format!("Plugin import failed: {err}"));
                    }
                }
            }
            Err(err) => {
                self.workspace.panels.plugin_notice =
                    Some(format!("Failed to import {source_label}: {err}"));
                self.show_toast(format!("Plugin import failed: {err}"));
            }
        }
    }

    pub(crate) fn finish_imported_shader_pack(
        &mut self,
        result: Result<zc_plugin::InstalledShaderPack, String>,
        source_label: &str,
    ) {
        match result {
            Ok(pack) => {
                let pack_id = pack.descriptor.id.clone();
                let pack_name = pack.descriptor.name.clone();
                let fx_count = pack.effects.len();
                let grp_count = pack.groups.len();
                let skipped = pack.skipped.clone();
                #[cfg(not(target_arch = "wasm32"))]
                self.shader_packs.failed_lazy_loads.remove(&pack_id);
                match self.session.plugins.install_shader_pack(pack, true) {
                    Ok(replaced) => {
                        self.workspace.panels.clear_pack_thumbnails();
                        self.dismissed_missing_plugins.remove(&pack_id);
                        self.cached_missing_plugins_revision = None;
                        if !skipped.is_empty() {
                            self.workspace.panels.plugin_notice =
                                Some(format_skipped_entries_notice(&pack_name, &skipped));
                        } else {
                            self.workspace.panels.plugin_notice = None;
                        }
                        let verb = if replaced { "Re-imported" } else { "Imported" };
                        let mut summary = if grp_count > 0 {
                            format!("{verb} {pack_name} ({fx_count} effects, {grp_count} groups)")
                        } else {
                            format!("{verb} {pack_name} ({fx_count} effects)")
                        };
                        if !skipped.is_empty() {
                            summary.push_str(&format!("; skipped {} broken", skipped.len()));
                        }
                        self.show_toast(summary);
                    }
                    Err(err) => {
                        self.workspace.panels.plugin_notice =
                            Some(format!("Could not install {source_label}: {err}"));
                        self.show_toast(format!("Effect pack import failed: {err}"));
                    }
                }
            }
            Err(err) => {
                self.workspace.panels.plugin_notice =
                    Some(format!("Failed to import {source_label}: {err}"));
                self.show_toast(format!("Effect pack import failed: {err}"));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn spawn_import_shader_pack_path(&mut self, path: PathBuf) {
        let source_label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("effect pack")
            .to_owned();
        let packs_dir = self.shader_packs.packs_dir.clone();
        let allowed_plugins = self.session.plugins.clone();
        let (tx, rx) = mpsc::channel();
        let label_for_thread = source_label.clone();
        thread::spawn(move || {
            let result = (|| -> Result<InstalledShaderPack, String> {
                let mut prepared =
                    import_pack_from_path(&path, zc_session::validate_pack_shader_glsl)
                        .map_err(|e| e.to_string())?;
                if !allowed_plugins.can_install_shader_pack_id(&prepared.pack.descriptor.id) {
                    return Err(format!(
                        "pack ID '{}' conflicts with a built-in engine plugin",
                        prepared.pack.descriptor.id
                    ));
                }
                persist_pack_to_dir(&packs_dir, &mut prepared).map_err(|e| e.to_string())?;
                Ok(prepared.pack)
            })();
            let _ = tx.send(ShaderPackImportOutcome {
                source_label: label_for_thread,
                result,
            });
        });
        self.shader_packs.pending_imports.push(rx);
        self.workspace.panels.shader_packs_loading = true;
        self.show_toast(format!("Importing effect pack {source_label}..."));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn spawn_import_api_plugin_path(&mut self, path: PathBuf) {
        let source_label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("plugin")
            .to_owned();
        let plugins_dir = self.shader_packs.plugins_dir.clone();
        let allowed_plugins = self.session.plugins.clone();
        let (tx, rx) = mpsc::channel();
        let label_for_thread = source_label.clone();
        thread::spawn(move || {
            let result = (|| -> Result<LoadedApiPlugin, String> {
                let mut prepared =
                    import_api_plugin_from_path(&path, &api_plugin_validation_hooks())
                        .map_err(|e| e.to_string())?;
                if !allowed_plugins.can_install_api_plugin_id(&prepared.plugin.manifest.id) {
                    return Err(format!(
                        "plugin ID '{}' conflicts with a built-in engine plugin",
                        prepared.plugin.manifest.id
                    ));
                }
                persist_plugin_to_dir(&plugins_dir, &mut prepared).map_err(|e| e.to_string())?;
                Ok(prepared.plugin)
            })();
            let _ = tx.send(ApiPluginImportOutcome {
                source_label: label_for_thread,
                result,
            });
        });
        self.shader_packs.pending_api_imports.push(rx);
        self.workspace.panels.shader_packs_loading = true;
        self.show_toast(format!("Importing plugin {source_label}..."));
    }

    /// Synchronous helper for wasm32 drops/picks and deterministic tests.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn import_api_plugin_from_zip_bytes(&mut self, bytes: &[u8], source_label: &str) {
        let result = (|| -> Result<zc_plugin::LoadedApiPlugin, String> {
            #[allow(unused_mut)]
            let mut prepared = import_api_plugin_from_zip_bytes(
                bytes,
                &PluginValidationHooks::new(&zc_session::validate_pack_shader_glsl)
                    .with_functions(&zc_session::validate_api_plugin_function),
            )
            .map_err(|e| e.to_string())?;
            if !self
                .session
                .plugins
                .can_install_api_plugin_id(&prepared.plugin.manifest.id)
            {
                return Err(format!(
                    "plugin ID '{}' conflicts with a built-in engine plugin",
                    prepared.plugin.manifest.id
                ));
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                persist_plugin_to_dir(&self.shader_packs.plugins_dir, &mut prepared)
                    .map_err(|e| e.to_string())?;
            }
            Ok(prepared.plugin)
        })();
        self.finish_imported_api_plugin(result, source_label);
    }

    /// Synchronous helper for wasm32 drops/picks and deterministic tests.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn import_shader_pack_from_zip_bytes(&mut self, bytes: &[u8], source_label: &str) {
        let result = (|| -> Result<zc_plugin::InstalledShaderPack, String> {
            #[allow(unused_mut)]
            let mut prepared =
                import_pack_from_zip_bytes(bytes, zc_session::validate_pack_shader_glsl)
                    .map_err(|e| e.to_string())?;
            if !self
                .session
                .plugins
                .can_install_shader_pack_id(&prepared.pack.descriptor.id)
            {
                return Err(format!(
                    "pack ID '{}' conflicts with a built-in engine plugin",
                    prepared.pack.descriptor.id
                ));
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                persist_pack_to_dir(&self.shader_packs.packs_dir, &mut prepared)
                    .map_err(|e| e.to_string())?;
            }
            Ok(prepared.pack)
        })();
        self.finish_imported_shader_pack(result, source_label);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_import_effect_pack_zip(&mut self) {
        let chosen = rfd::FileDialog::new()
            .set_title("Import Effect Pack (.zip)")
            .add_filter("Effect Pack Archive", &["zip"])
            .pick_file();
        if let Some(path) = chosen {
            self.spawn_import_shader_pack_path(path);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn handle_import_effect_pack_zip(&mut self) {
        self.pick_web_file(".zip", web::FileAction::ImportEffectPack);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_import_effect_pack_folder(&mut self) {
        let chosen = rfd::FileDialog::new()
            .set_title("Import Effect Pack Folder")
            .pick_folder();
        if let Some(path) = chosen {
            self.spawn_import_shader_pack_path(path);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_import_api_plugin_archive(&mut self) {
        let chosen = rfd::FileDialog::new()
            .set_title("Install Plugin (.zcplugin)")
            .add_filter("ZoidCraft Plugin", &["zcplugin", "zip"])
            .pick_file();
        if let Some(path) = chosen {
            self.spawn_import_api_plugin_path(path);
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn handle_import_api_plugin_archive(&mut self) {
        self.pick_web_file(".zcplugin", web::FileAction::ImportApiPlugin);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_import_api_plugin_folder(&mut self) {
        let chosen = rfd::FileDialog::new()
            .set_title("Install Plugin Folder")
            .pick_folder();
        if let Some(path) = chosen {
            self.spawn_import_api_plugin_path(path);
        }
    }

    pub(crate) fn handle_remove_api_plugin(&mut self, plugin_id: &str) {
        let project_uses_plugin = self.session.project.plugin_requirements.contains(plugin_id)
            || self
                .session
                .active_plugin_dependencies()
                .contains(plugin_id);
        if project_uses_plugin {
            self.pending_remove_api_plugin = Some(plugin_id.to_owned());
            return;
        }
        self.perform_remove_api_plugin(plugin_id);
    }

    pub(crate) fn perform_remove_api_plugin(&mut self, plugin_id: &str) {
        let display_name = self
            .session
            .plugins
            .get(plugin_id)
            .map_or_else(|| plugin_id.to_owned(), |d| d.name.clone());
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(err) = remove_installed_plugin_dir(&self.shader_packs.plugins_dir, plugin_id) {
            self.workspace.panels.plugin_notice =
                Some(format!("Failed to remove {display_name}: {err}"));
            self.show_toast(format!("Could not remove {display_name}"));
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.shader_packs.pending_api_lazy_loads.remove(plugin_id);
            self.shader_packs.failed_api_lazy_loads.remove(plugin_id);
        }
        match self.session.plugins.remove_installed_api_plugin(plugin_id) {
            Ok(true) => {
                self.session.module_runtime.drop_plugin(plugin_id);
                self.session.plugin_audio_provider().drop_plugin(plugin_id);
                self.cached_missing_plugins_revision = None;
                self.workspace.panels.plugin_notice = None;
                self.force_single_render = true;
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.invalidate();
                }
                self.show_toast(format!("Removed plugin {display_name}"));
            }
            Ok(false) => {
                self.show_toast(format!("Plugin {display_name} is not installed"));
            }
            Err(err) => {
                self.workspace.panels.plugin_notice =
                    Some(format!("Failed to remove {display_name}: {err}"));
            }
        }
    }

    pub(crate) fn show_remove_api_plugin_modal(&mut self, ctx: &egui::Context) {
        let Some(plugin_id) = self.pending_remove_api_plugin.clone() else {
            return;
        };
        let display_name = self
            .session
            .plugins
            .get(&plugin_id)
            .map_or_else(|| plugin_id.clone(), |d| d.name.clone());
        let mut choice: Option<bool> = None;
        egui::Area::new(egui::Id::unique("zc_remove_api_plugin_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ctx.input(|i| i.viewport_rect());
                let _ = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(
                    screen,
                    egui::CornerRadius::ZERO,
                    egui::Color32::from_black_alpha(150),
                );
            });
        egui::Window::new("Remove Plugin In Use")
            .id(egui::Id::unique("zc_remove_api_plugin_modal"))
            .order(egui::Order::Tooltip)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, self.theme.accent()))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "The open project uses '{display_name}'. Removing it keeps all project data, but contributions from this plugin will be unavailable until it is installed again. Remove it anyway?"
                    ))
                    .font(self.theme.font(FONT_SMALL))
                    .color(TEXT_BRIGHT),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.button("Remove").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                        choice = Some(false);
                    }
                });
            });
        match choice {
            Some(true) => {
                self.pending_remove_api_plugin = None;
                self.perform_remove_api_plugin(&plugin_id);
            }
            Some(false) => {
                self.pending_remove_api_plugin = None;
            }
            None => {}
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_show_api_plugin_in_finder(&mut self, plugin_id: &str) {
        let dir = self
            .session
            .plugins
            .api_plugin(plugin_id)
            .and_then(|p| p.source_dir.clone())
            .or_else(|| {
                self.session
                    .plugins
                    .installed_plugin_summary(plugin_id)
                    .and_then(|s| s.source_dir.clone())
            })
            .unwrap_or_else(|| self.shader_packs.plugins_dir.join(plugin_id));
        if !dir.is_dir() {
            self.show_toast("Installed plugin folder was not found".to_owned());
            return;
        }
        #[cfg(target_os = "macos")]
        let res = ProcessCommand::new("open").arg(&dir).spawn();
        #[cfg(target_os = "windows")]
        let res = ProcessCommand::new("explorer").arg(&dir).spawn();
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        let res = ProcessCommand::new("xdg-open").arg(&dir).spawn();
        if res.is_err() {
            self.show_toast(format!("Could not open {}", dir.display()));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_reload_api_plugin(&mut self, plugin_id: &str) {
        let dir = self
            .session
            .plugins
            .api_plugin(plugin_id)
            .and_then(|p| p.source_dir.clone())
            .or_else(|| {
                self.session
                    .plugins
                    .installed_plugin_summary(plugin_id)
                    .and_then(|s| s.source_dir.clone())
            })
            .unwrap_or_else(|| self.shader_packs.plugins_dir.join(plugin_id));
        match load_installed_plugin_from_dir(&dir, &api_plugin_validation_hooks()) {
            Ok(plugin) => {
                let name = plugin.manifest.name.clone();
                let enabled = self.session.plugins.is_enabled(plugin_id);
                match self.session.plugins.install_api_plugin(plugin, enabled) {
                    Ok(_) => {
                        self.cached_missing_plugins_revision = None;
                        self.force_single_render = true;
                        if let Some(renderer) = self.renderer.as_mut() {
                            renderer.invalidate();
                        }
                        self.show_toast(format!("Reloaded plugin {name}"));
                    }
                    Err(err) => {
                        self.workspace.panels.plugin_notice =
                            Some(format!("Could not reload {name}: {err}"));
                    }
                }
            }
            Err(err) => {
                self.workspace.panels.plugin_notice =
                    Some(format!("Could not reload plugin '{plugin_id}': {err}"));
                self.show_toast("Plugin reload failed".to_owned());
            }
        }
    }

    pub(crate) fn handle_remove_effect_pack(&mut self, pack_id: &str) {
        let display_name = self
            .session
            .plugins
            .get(pack_id)
            .map_or_else(|| pack_id.to_owned(), |d| d.name.clone());
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(err) = remove_installed_pack_dir(&self.shader_packs.packs_dir, pack_id) {
            self.workspace.panels.plugin_notice =
                Some(format!("Failed to remove {display_name}: {err}"));
            self.show_toast(format!("Could not remove {display_name}"));
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.shader_packs.pending_lazy_loads.remove(pack_id);
            self.shader_packs.failed_lazy_loads.remove(pack_id);
        }
        match self.session.plugins.remove_imported_shader_pack(pack_id) {
            Ok(true) => {
                self.workspace.panels.clear_pack_thumbnails();
                self.cached_missing_plugins_revision = None;
                self.workspace.panels.plugin_notice = None;
                self.show_toast(format!("Removed effect pack {display_name}"));
            }
            Ok(false) => {
                self.show_toast(format!("Effect pack {display_name} is not installed"));
            }
            Err(err) => {
                self.workspace.panels.plugin_notice =
                    Some(format!("Failed to remove {display_name}: {err}"));
            }
        }
    }
}

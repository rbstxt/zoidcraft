//! Plugin importer routing: files with a plugin-registered extension are handed to the
//! sandboxed importer module. Built-in formats always win because the built-in classifiers
//! claim their extensions first. On desktop the module runs on a background thread with a
//! visible toast/pending state; on the web it runs directly. Only commands cross back to the
//! UI thread, so a project changed meanwhile can never be overwritten by a stale snapshot.

use super::*;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct PendingPluginImport {
    pub(crate) filename: String,
    pub(crate) rx: mpsc::Receiver<Result<(String, String, zc_plugin_host::Output), String>>,
}

/// Resolves a file path to an enabled plugin importer contribution by extension.
/// Returns `(plugin_id, importer_id, importer display name)`.
pub(crate) fn plugin_importer_for_path(
    session: &zc_session::Session,
    path: &Path,
) -> Option<(String, String, String)> {
    let ext = path.extension().and_then(|e| e.to_str())?;
    let (plugin_id, importer) = session.find_plugin_importer_for_extension(ext)?;
    Some((plugin_id, importer.id.clone(), importer.name.clone()))
}

/// Same resolution for web drops, which carry a file name instead of a path.
#[cfg(target_arch = "wasm32")]
pub(crate) fn plugin_importer_for_filename(
    session: &zc_session::Session,
    filename: &str,
) -> Option<(String, String, String)> {
    let ext = filename.rsplit('.').next().filter(|e| *e != filename)?;
    let (plugin_id, importer) = session.find_plugin_importer_for_extension(ext)?;
    Some((plugin_id, importer.id.clone(), importer.name.clone()))
}

impl ZoidCraftApp {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_pending_plugin_imports(&self) -> bool {
        !self.pending_plugin_imports.is_empty()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn has_pending_plugin_imports(&self) -> bool {
        false
    }

    /// Desktop: prepares the module call on the UI thread (compiling the module once), then
    /// reads the file and runs the sandboxed importer on a background thread. Applying the
    /// resulting commands happens back on the UI thread inside one undo step.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn spawn_plugin_importer_path(
        &mut self,
        path: PathBuf,
        plugin_id: String,
        importer_id: String,
        importer_name: String,
    ) {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("import")
            .to_owned();
        let prepared =
            match self
                .session
                .prepare_plugin_importer(&plugin_id, &importer_id, &filename, &[])
            {
                Ok(prepared) => prepared,
                Err(err) => {
                    self.show_toast(format!("Cannot import {filename}: {err}"));
                    return;
                }
            };
        let (tx, rx) = mpsc::channel();
        let thread_path = path.clone();
        let spawn_res = thread::Builder::new()
            .name("zc-plugin-import".to_owned())
            .spawn(move || {
                let result = (move || {
                    let bytes = std::fs::read(&thread_path)
                        .map_err(|err| format!("failed to read file: {err}"))?;
                    let mut prepared = prepared;
                    prepared.data = bytes;
                    let output = prepared.execute().map_err(|err| err.to_string())?;
                    Ok((prepared.plugin_id, prepared.contribution_id, output))
                })();
                let _ = tx.send(result);
            });
        match spawn_res {
            Ok(_) => {
                self.pending_plugin_imports.push(PendingPluginImport {
                    filename: filename.clone(),
                    rx,
                });
                self.show_toast(format!("Importing {filename} with {importer_name}..."));
            }
            Err(err) => {
                self.show_toast(format!("Failed to start import for {filename}: {err}"));
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_pending_plugin_imports(&mut self, ctx: &egui::Context) {
        if self.pending_plugin_imports.is_empty() {
            return;
        }
        let mut remaining = Vec::new();
        let pending = std::mem::take(&mut self.pending_plugin_imports);
        for item in pending {
            match item.rx.try_recv() {
                Ok(Ok((plugin_id, importer_id, output))) => {
                    match self.session.apply_plugin_importer_output(
                        &plugin_id,
                        &importer_id,
                        &output,
                    ) {
                        Ok(result) => {
                            let steps = result["steps"].as_u64().unwrap_or(0);
                            let assets = result["assets"].as_array().map_or(0, Vec::len);
                            self.invalidate_project_hash_caches();
                            self.show_toast(format!(
                                "Imported {} ({} assets, {} commands)",
                                item.filename, assets, steps
                            ));
                            self.force_single_render = true;
                        }
                        Err(err) => {
                            self.show_toast(format!("Import of {} failed: {err}", item.filename));
                        }
                    }
                }
                Ok(Err(err_msg)) => {
                    self.show_toast(format!("Import of {} failed: {err_msg}", item.filename));
                }
                Err(TryRecvError::Disconnected) => {
                    self.show_toast(format!("Import failed for {}", item.filename));
                }
                Err(TryRecvError::Empty) => remaining.push(item),
            }
        }
        self.pending_plugin_imports = remaining;
        if !self.pending_plugin_imports.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    /// Web/direct path: runs the importer synchronously on the calling thread.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn run_plugin_importer_bytes(
        &mut self,
        filename: &str,
        bytes: &[u8],
        plugin_id: &str,
        importer_id: &str,
    ) {
        match self
            .session
            .run_plugin_importer(plugin_id, importer_id, filename, bytes)
        {
            Ok(result) => {
                let steps = result["steps"].as_u64().unwrap_or(0);
                let assets = result["assets"].as_array().map_or(0, Vec::len);
                self.invalidate_project_hash_caches();
                self.show_toast(format!(
                    "Imported {filename} ({assets} assets, {steps} commands)"
                ));
                self.force_single_render = true;
            }
            Err(err) => {
                self.show_toast(format!("Import of {filename} failed: {err}"));
            }
        }
    }
}

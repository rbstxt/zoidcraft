//! Theme Editor "Import…" / "Export…": Zoidium theme JSON files on desktop and web.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use crate::ZoidCraftApp;

impl ZoidCraftApp {
    /// Imports a Zoidium theme file's text into "My themes" (undoable in the Theme Editor).
    pub(crate) fn import_theme_text(&mut self, text: &str) {
        match self
            .workspace
            .panels
            .theme_editor
            .import_text(&mut self.theme, text)
        {
            Ok(name) => self.show_toast(format!("Imported theme \u{201c}{name}\u{201d}")),
            Err(err) => self.show_toast(err),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_import_theme_file(&mut self) {
        self.pause_playback_for_modal_dialog();
        let chosen = rfd::FileDialog::new()
            .set_title("Import theme")
            .add_filter("Theme JSON", &["json"])
            .pick_file();
        self.last_tick = Instant::now();
        let Some(path) = chosen else {
            return;
        };
        let too_large = std::fs::metadata(&path)
            .is_ok_and(|meta| meta.len() > crate::ui::theme_library::MAX_THEME_FILE_BYTES as u64);
        if too_large {
            let msg = "Choose a theme JSON file smaller than 256 KB.";
            self.workspace.panels.theme_editor.set_status(msg, true);
            self.show_toast(msg);
            return;
        }
        match std::fs::read(&path) {
            Ok(bytes) => self.import_theme_text(&String::from_utf8_lossy(&bytes)),
            Err(err) => self.show_toast(format!("Could not read theme file: {err}")),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn handle_import_theme_file(&mut self) {
        self.pick_web_file(
            ".json,application/json",
            crate::web::FileAction::ImportTheme,
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_export_theme_file(&mut self, file_name: &str, json: &str) {
        self.pause_playback_for_modal_dialog();
        let chosen = rfd::FileDialog::new()
            .set_title("Export theme")
            .add_filter("Theme JSON", &["json"])
            .set_file_name(file_name)
            .save_file();
        self.last_tick = Instant::now();
        let Some(path) = chosen else {
            return;
        };
        match std::fs::write(&path, json) {
            Ok(()) => self.show_toast(format!("Exported theme to {}", path.display())),
            Err(err) => self.show_toast(format!("Could not save theme file: {err}")),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn handle_export_theme_file(&mut self, file_name: &str, json: &str) {
        match crate::web::download_theme(file_name, json) {
            Ok(()) => self.show_toast(format!("Downloaded {file_name}")),
            Err(err) => self.show_toast(format!("Could not download theme: {err}")),
        }
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::{env, fs};

use serde_json::{Value, json};
use zc_plugin::{PluginRegistry, PluginSettingsState};
use zc_project::ProjectError;
#[cfg(not(target_arch = "wasm32"))]
use zc_project::write_atomic;
use zc_session::{Command, Session};

use crate::ZoidCraftApp;
use crate::ui::layout::{Cm3Workspace, PreviewQuality};
use crate::ui::panels::AppSettings;
use crate::ui::theme::{Cm3Theme, EditorFontChoice, ThemeProfileChoice, UserTheme};
use crate::ui::theme_library::{next_theme_id, parse_stored_themes};
use crate::ui::workspace_layout::{EditorLayout, SidebarTabs};

/// Editor layout, panel sizing preset and sidebar tab arrangement.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct WorkspacePreferences {
    pub(crate) editor_layout: EditorLayout,
    pub(crate) panel_sizing: usize,
    pub(crate) sidebar_tabs: SidebarTabs,
    pub(crate) recent_effect_ids: Vec<String>,
}

impl WorkspacePreferences {
    pub(crate) fn from_workspace(workspace: &Cm3Workspace) -> Self {
        Self {
            editor_layout: workspace.editor_layout,
            panel_sizing: workspace.panels.settings_editor_layout,
            sidebar_tabs: workspace.sidebar_tabs.clone(),
            recent_effect_ids: workspace.panels.recent_effect_ids.clone(),
        }
    }

    pub(crate) fn apply(&self, workspace: &mut Cm3Workspace) {
        workspace.set_editor_layout(self.editor_layout);
        workspace.apply_panel_sizing(self.panel_sizing);
        workspace.set_sidebar_tabs(self.sidebar_tabs.clone());
        workspace.panels.recent_effect_ids = self.recent_effect_ids.clone();
    }

    fn from_json(value: &Value) -> Self {
        let titles = |key: &str| -> Vec<String> {
            serde_json::from_value(value[key].clone()).unwrap_or_default()
        };
        Self {
            editor_layout: value["editor_layout"]
                .as_str()
                .and_then(EditorLayout::from_saved)
                .unwrap_or_default(),
            panel_sizing: value["panel_sizing"]
                .as_u64()
                .map_or(0, |index| (index as usize).min(3)),
            sidebar_tabs: SidebarTabs::from_saved(&titles("tab_order"), &titles("right_tabs")),
            recent_effect_ids: serde_json::from_value::<Vec<String>>(
                value["recent_effects"].clone(),
            )
            .unwrap_or_default()
            .into_iter()
            .take(8)
            .collect(),
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "editor_layout": self.editor_layout.key(),
            "panel_sizing": self.panel_sizing,
            "tab_order": self.sidebar_tabs.order_titles(),
            "right_tabs": self.sidebar_tabs.right_titles(),
            "recent_effects": self.recent_effect_ids.clone(),
        })
    }
}

/// Parses the saved theme, migrating the pre-0.2.8 "Custom (Main Color)" profile into a
/// "Custom" user theme.
fn load_theme(saved: &Value) -> Cm3Theme {
    let defaults = Cm3Theme::default();
    let profile_value = saved["profile"].as_str().unwrap_or_default();
    let mut theme = Cm3Theme {
        profile: ThemeProfileChoice::from_saved(profile_value).unwrap_or_default(),
        custom_hue_deg: serde_json::from_value::<f32>(saved["custom_hue_deg"].clone())
            .unwrap_or(defaults.custom_hue_deg)
            .clamp(-180.0, 180.0),
        custom_sat_percent: serde_json::from_value::<f32>(saved["custom_sat_percent"].clone())
            .unwrap_or(defaults.custom_sat_percent)
            .clamp(0.0, 200.0),
        user_themes: parse_stored_themes(&saved["user_themes"]),
        font_scale: serde_json::from_value::<f32>(saved["font_scale"].clone())
            .unwrap_or(defaults.font_scale)
            .clamp(0.75, 1.5),
        editor_font: saved["editor_font"]
            .as_str()
            .and_then(EditorFontChoice::from_saved)
            .unwrap_or_default(),
        ..defaults
    };
    if let Some(id) = saved["selected_user_theme"].as_str() {
        theme.selected_user_theme = Some(id.to_owned());
    }
    if profile_value == "Custom (Main Color)"
        && let Ok(main) = serde_json::from_value(saved["custom_main_rgb"].clone())
    {
        let id = next_theme_id(&theme.user_themes);
        let mut custom = UserTheme::from_palette(
            id.clone(),
            "Custom".to_owned(),
            &zc_color::ThemePalette::derive_from_rgb(main),
        );
        custom.main = main;
        custom.name = crate::ui::theme_library::unique_name("Custom", &theme.user_themes, None);
        theme.user_themes.push(custom);
        theme.selected_user_theme = Some(id);
    }
    theme.recompute_palette();
    theme
}

#[cfg(target_arch = "wasm32")]
const STORAGE_KEY: &str = "zoidcraft.preferences.v1";

#[cfg(target_arch = "wasm32")]
pub(crate) fn default_preferences_path() -> PathBuf {
    PathBuf::from(STORAGE_KEY)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn default_preferences_path() -> PathBuf {
    let env_path = |key| {
        env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };

    #[cfg(target_os = "macos")]
    let config_dir =
        env_path("HOME").map(|home| home.join("Library/Application Support/ZoidCraft"));
    #[cfg(target_os = "windows")]
    let config_dir = env_path("APPDATA").map(|appdata| appdata.join("ZoidCraft"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let config_dir = env_path("XDG_CONFIG_HOME")
        .filter(|path| path.is_absolute())
        .or_else(|| env_path("HOME").map(|home| home.join(".config")))
        .map(|config| config.join("zoidcraft"));

    config_dir.map_or_else(
        || env::temp_dir().join("zoidcraft-preferences.json"),
        |dir| dir.join("preferences.json"),
    )
}

#[derive(Debug, PartialEq)]
pub(crate) struct UserPreferences {
    pub(crate) app_settings: AppSettings,
    pub(crate) enabled_plugins: Vec<String>,
    pub(crate) plugin_configs: BTreeMap<String, Value>,
    pub(crate) preview_quality: PreviewQuality,
    pub(crate) theme: Cm3Theme,
    pub(crate) workspace: WorkspacePreferences,
}

impl UserPreferences {
    pub(crate) fn load(path: &Path) -> Option<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        let mut json: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        #[cfg(target_arch = "wasm32")]
        let mut json: Value = serde_json::from_str(
            &web_sys::window()?
                .local_storage()
                .ok()??
                .get_item(path.to_str()?)
                .ok()??,
        )
        .ok()?;
        if !json.is_object() {
            return None;
        }

        let settings = &json["app_settings"];
        let defaults = AppSettings::default();
        let app_settings = AppSettings {
            default_fps: settings["default_fps"]
                .as_f64()
                .unwrap_or(defaults.default_fps)
                .clamp(1.0, 240.0),
            preview_cache_mib: serde_json::from_value(settings["preview_cache_mib"].clone())
                .unwrap_or(defaults.preview_cache_mib),
            undo_max_entries: serde_json::from_value(settings["undo_max_entries"].clone())
                .unwrap_or(defaults.undo_max_entries),
            undo_max_mib: serde_json::from_value(settings["undo_max_mib"].clone())
                .unwrap_or(defaults.undo_max_mib),
            show_fps_overlay: settings["show_fps_overlay"]
                .as_bool()
                .unwrap_or(defaults.show_fps_overlay),
            ffmpeg_path: settings["ffmpeg_path"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            ffprobe_path: settings["ffprobe_path"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            ffmpeg_setup_dismissed: settings["ffmpeg_setup_dismissed"]
                .as_bool()
                .unwrap_or(defaults.ffmpeg_setup_dismissed),
            check_updates_on_startup: settings["check_updates_on_startup"]
                .as_bool()
                .unwrap_or(defaults.check_updates_on_startup),
            skipped_update_version: settings.get("skipped_update_version").map_or(
                defaults.skipped_update_version.clone(),
                |value| {
                    value
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                },
            ),
            last_seen_version: settings.get("last_seen_version").map_or(
                defaults.last_seen_version.clone(),
                |value| {
                    value
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                },
            ),
            automatic_backup_interval_minutes: serde_json::from_value(
                settings["automatic_backup_interval_minutes"].clone(),
            )
            .unwrap_or(defaults.automatic_backup_interval_minutes),
            save_reminder_minutes: serde_json::from_value(
                settings["save_reminder_minutes"].clone(),
            )
            .unwrap_or(defaults.save_reminder_minutes),
        };
        let preview_quality = PreviewQuality::ALL
            .into_iter()
            .find(|quality| json["preview_quality"].as_u64() == Some(u64::from(quality.divisor())))
            .unwrap_or_default();

        let theme = load_theme(&json["theme"]);
        let workspace = WorkspacePreferences::from_json(&json["workspace"]);

        Some(Self {
            app_settings,
            enabled_plugins: serde_json::from_value(json["enabled_plugins"].take()).unwrap_or_else(
                |_| {
                    PluginRegistry::new()
                        .enabled_ids()
                        .iter()
                        .cloned()
                        .collect()
                },
            ),
            plugin_configs: serde_json::from_value(json["plugin_configs"].take())
                .unwrap_or_default(),
            preview_quality,
            theme,
            workspace,
        })
    }

    pub(crate) fn restore_plugins(&self, plugins: &mut PluginRegistry) {
        plugins.apply_settings(&PluginSettingsState {
            enabled_plugins: self
                .enabled_plugins
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>(),
            plugin_configs: self.plugin_configs.clone(),
            ..PluginSettingsState::default()
        });
    }

    pub(crate) fn save(&self, path: &Path) -> Result<(), ProjectError> {
        let settings = &self.app_settings;
        let theme = &self.theme;
        let json = json!({
            "app_settings": {
                "default_fps": settings.default_fps,
                "preview_cache_mib": settings.preview_cache_mib,
                "undo_max_entries": settings.undo_max_entries,
                "undo_max_mib": settings.undo_max_mib,
                "show_fps_overlay": settings.show_fps_overlay,
                "ffmpeg_path": settings.ffmpeg_path,
                "ffprobe_path": settings.ffprobe_path,
                "ffmpeg_setup_dismissed": settings.ffmpeg_setup_dismissed,
                "check_updates_on_startup": settings.check_updates_on_startup,
                "skipped_update_version": settings.skipped_update_version,
                "last_seen_version": settings.last_seen_version,
                "automatic_backup_interval_minutes": settings.automatic_backup_interval_minutes,
                "save_reminder_minutes": settings.save_reminder_minutes,
            },
            "enabled_plugins": self.enabled_plugins,
            "plugin_configs": self.plugin_configs,
            "preview_quality": self.preview_quality.divisor(),
            "theme": {
                "profile": theme.profile.key(),
                "custom_hue_deg": theme.custom_hue_deg,
                "custom_sat_percent": theme.custom_sat_percent,
                "user_themes": theme.user_themes.iter().map(UserTheme::to_json).collect::<Vec<_>>(),
                "selected_user_theme": theme.selected_user_theme,
                "font_scale": theme.font_scale,
                "editor_font": theme.editor_font.key(),
            },
            "workspace": self.workspace.to_json(),
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            write_atomic(path, &serde_json::to_vec_pretty(&json)?)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let error = || std::io::Error::other("Browser local storage is unavailable");
            let storage = web_sys::window()
                .and_then(|window| window.local_storage().ok().flatten())
                .ok_or_else(error)?;
            storage
                .set_item(
                    path.to_str().ok_or_else(error)?,
                    &serde_json::to_string(&json)?,
                )
                .map_err(|_| error().into())
        }
    }
}

pub(crate) fn preferences_fingerprint(
    workspace: &Cm3Workspace,
    plugins: &PluginRegistry,
    theme: &Cm3Theme,
) -> u64 {
    let settings = &workspace.panels.app_settings;
    let mut hasher = DefaultHasher::new();
    (
        settings.default_fps.to_bits(),
        settings.preview_cache_mib,
        settings.undo_max_entries,
        settings.undo_max_mib,
        settings.show_fps_overlay,
        settings.ffmpeg_path.as_deref(),
        settings.ffprobe_path.as_deref(),
        settings.ffmpeg_setup_dismissed,
        settings.check_updates_on_startup,
        settings.skipped_update_version.as_deref(),
        settings.last_seen_version.as_deref(),
        workspace.player_plus.preview_quality.divisor(),
    )
        .hash(&mut hasher);
    (
        theme.profile,
        theme.custom_hue_deg.to_bits(),
        theme.custom_sat_percent.to_bits(),
        theme.font_scale.to_bits(),
        theme.editor_font,
        theme.selected_user_theme.as_deref(),
    )
        .hash(&mut hasher);
    for user in &theme.user_themes {
        (&user.id, &user.name, user.main.to_u8()).hash(&mut hasher);
        user.overrides
            .map(|slot| slot.map(zc_color::Rgb::to_u8))
            .hash(&mut hasher);
        for (key, color) in &user.clips {
            (key, color.to_u8()).hash(&mut hasher);
        }
    }
    (
        workspace.editor_layout,
        workspace.panels.settings_editor_layout,
        &workspace.sidebar_tabs,
        &workspace.panels.recent_effect_ids,
    )
        .hash(&mut hasher);
    plugins.enabled_ids().hash(&mut hasher);
    for plugin in plugins.all() {
        if let Some(config) = plugins.plugin_config(&plugin.id) {
            (&plugin.id, config).hash(&mut hasher);
        }
    }
    hasher.finish()
}

pub(crate) fn apply_default_project_fps(session: &mut Session, fps: f64) {
    if session.document().fps != fps.round() && session.execute(Command::SetFps { fps }).is_ok() {
        // The initial FPS is part of the starter project, so it has no undo step.
        session.history.clear();
    }
    session.mark_saved();
}

impl ZoidCraftApp {
    pub(crate) fn effective_enabled_plugins(&self) -> Vec<String> {
        let mut enabled: BTreeSet<String> = self.session.plugins.enabled_ids().clone();
        // While the background startup scan of installed shader packs has not finished yet,
        // preserve previously saved plugin IDs unknown to the registry so early saves cannot
        // erase enabled imported packs.
        #[cfg(not(target_arch = "wasm32"))]
        if self.shader_packs.pending_startup_scan.is_some() {
            for id in &self.shader_packs.saved_enabled_plugins {
                if self.session.plugins.get(id).is_none() {
                    enabled.insert(id.clone());
                }
            }
        }
        enabled.into_iter().collect()
    }

    pub(crate) fn save_user_preferences(&mut self, retry_failed_write: bool) {
        let Some(path) = &self.preferences_path else {
            return;
        };
        let enabled_plugins = self.effective_enabled_plugins();
        let plugins = &self.session.plugins;
        let mut fingerprint = preferences_fingerprint(&self.workspace, plugins, &self.theme);
        if enabled_plugins.len() != plugins.enabled_ids().len() {
            let mut hasher = DefaultHasher::new();
            (fingerprint, &enabled_plugins).hash(&mut hasher);
            fingerprint = hasher.finish();
        }
        if let Some((previous, saved)) = self.last_preferences_write
            && previous == fingerprint
            && (saved || !retry_failed_write)
        {
            return;
        }

        let preferences = UserPreferences {
            app_settings: self.workspace.panels.app_settings.clone(),
            enabled_plugins,
            plugin_configs: plugins.export_settings().plugin_configs,
            preview_quality: self.workspace.player_plus.preview_quality,
            theme: self.theme.clone(),
            workspace: WorkspacePreferences::from_workspace(&self.workspace),
        };
        let result = preferences.save(path);
        self.last_preferences_write = Some((fingerprint, result.is_ok()));
        if let Err(err) = result {
            tracing::warn!(path = %path.display(), "failed to save preferences: {err}");
        }
    }
}

//! Named user themes ("My themes"), Zoidium theme file interchange, and per layer-type clip
//! colors. Mirrors Zoidium's `theme-model.js`: a theme stores a main color, optional overrides
//! for the five accent slots, and optional clip colors keyed by layer type.
//!
//! Theme files use Zoidium's format (`{"version": 1, "theme": {...}}`), so a theme exported from
//! Zoidium imports here and the other way around. Clip colors use Zoidium's layer keys in files
//! (`cm3:<type>`, `audio`, `zoidium:<plugin>/<type>`) and ZoidCraft clip kinds in memory.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use zc_color::{Rgb, ThemePalette, selected_custom_clip_color};

/// Theme files larger than this are rejected (Zoidium's limit).
pub const MAX_THEME_FILE_BYTES: usize = 262_144;
/// Most clip colors one theme may carry (Zoidium's limit).
pub const MAX_CLIP_COLORS: usize = 512;
/// Longest theme name.
pub const MAX_THEME_NAME_CHARS: usize = 100;

/// Accent slots in palette order.
pub const SLOT_COUNT: usize = 5;
/// Zoidium JSON keys of the accent slots.
pub const SLOT_KEYS: [&str; SLOT_COUNT] =
    ["focus", "link", "clip", "clipSelected", "clipSelection"];
/// Theme Editor labels of the accent slots.
pub const SLOT_LABELS: [&str; SLOT_COUNT] = [
    "Focus/selection",
    "Link text",
    "Clip",
    "Selected clip",
    "Selection band",
];
/// Short preview-swatch labels of the accent slots.
pub const SLOT_SHORT_LABELS: [&str; SLOT_COUNT] = ["Focus", "Link", "Clip", "Selected", "Band"];

/// Reads accent slot `slot` of `palette`.
#[must_use]
pub const fn palette_slot(palette: &ThemePalette, slot: usize) -> Rgb {
    match slot {
        0 => palette.focus,
        1 => palette.link,
        2 => palette.clip,
        3 => palette.clip_selected,
        _ => palette.clip_selection,
    }
}

/// Writes accent slot `slot` of `palette`.
pub const fn set_palette_slot(palette: &mut ThemePalette, slot: usize, color: Rgb) {
    match slot {
        0 => palette.focus = color,
        1 => palette.link = color,
        2 => palette.clip = color,
        3 => palette.clip_selected = color,
        _ => palette.clip_selection = color,
    }
}

/// A user theme in "My themes".
#[derive(Debug, Clone, PartialEq)]
pub struct UserTheme {
    /// `user:<id>` (Zoidium's id format).
    pub id: String,
    pub name: String,
    /// Main (focus) color every automatic slot derives from.
    pub main: Rgb,
    /// Custom colors for the five accent slots; `None` means Auto (derived from `main`).
    pub overrides: [Option<Rgb>; SLOT_COUNT],
    /// Clip colors keyed by [`clip_type_key`].
    pub clips: BTreeMap<String, Rgb>,
}

impl UserTheme {
    /// Accent palette of this theme: derived from the main color, then the overrides.
    #[must_use]
    pub fn palette(&self) -> ThemePalette {
        let mut palette = ThemePalette::derive_from_rgb(self.main);
        palette.focus = self.main;
        for (slot, color) in self.overrides.iter().enumerate() {
            if let Some(color) = color {
                set_palette_slot(&mut palette, slot, *color);
            }
        }
        palette
    }

    /// Creates a theme that reproduces `palette`: the focus color becomes the main color and any
    /// slot that differs from the automatic derivation becomes an override (Zoidium's
    /// `copyPalette`).
    #[must_use]
    pub fn from_palette(id: String, name: String, palette: &ThemePalette) -> Self {
        let automatic = ThemePalette::derive_from_rgb(palette.focus);
        let mut overrides = [None; SLOT_COUNT];
        for (slot, entry) in overrides.iter_mut().enumerate().skip(1) {
            let color = palette_slot(palette, slot);
            if color.to_u8() != palette_slot(&automatic, slot).to_u8() {
                *entry = Some(color);
            }
        }
        Self {
            id,
            name,
            main: palette.focus,
            overrides,
            clips: BTreeMap::new(),
        }
    }

    /// Clip fill for a clip of `kind`, or `None` to use the palette's clip color.
    #[must_use]
    pub fn clip_color(&self, kind: &str) -> Option<Rgb> {
        self.clips.get(&clip_type_key(kind)).copied()
    }

    /// Serializes in Zoidium's theme object shape (also used for preferences).
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut overrides = Map::new();
        for (slot, color) in self.overrides.iter().enumerate() {
            if let Some(color) = color {
                overrides.insert(SLOT_KEYS[slot].to_owned(), Value::String(color.to_hex()));
            }
        }
        let clips: Map<String, Value> = self
            .clips
            .iter()
            .map(|(key, color)| (zoidium_clip_key(key), Value::String(color.to_hex())))
            .collect();
        json!({
            "id": self.id,
            "name": self.name,
            "main": self.main.to_hex(),
            "overrides": overrides,
            "clips": clips,
        })
    }

    /// Parses a Zoidium theme object, rejecting it when any field is invalid (Zoidium's
    /// `validateTheme`).
    #[must_use]
    pub fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let id = object.get("id")?.as_str()?;
        if !valid_theme_id(id) {
            return None;
        }
        let name = object.get("name")?.as_str()?.trim();
        if name.is_empty() || name.chars().count() > MAX_THEME_NAME_CHARS {
            return None;
        }
        let main = parse_color(object.get("main")?)?;
        let mut overrides = [None; SLOT_COUNT];
        for (key, color) in object.get("overrides")?.as_object()? {
            let slot = SLOT_KEYS.iter().position(|slot_key| slot_key == key)?;
            overrides[slot] = Some(parse_color(color)?);
        }
        let clip_values = object.get("clips")?.as_object()?;
        if clip_values.len() > MAX_CLIP_COLORS {
            return None;
        }
        let mut clips = BTreeMap::new();
        for (key, color) in clip_values {
            clips.insert(clip_key_from_file(key)?, parse_color(color)?);
        }
        Some(Self {
            id: id.to_owned(),
            name: name.to_owned(),
            main,
            overrides,
            clips,
        })
    }
}

fn parse_color(value: &Value) -> Option<Rgb> {
    let text = value.as_str()?;
    if text.len() != 7 || !text.starts_with('#') {
        return None;
    }
    Rgb::from_hex(text).ok()
}

/// Parses a `#rrggbb` color typed by the user (the leading `#` is optional).
#[must_use]
pub fn parse_hex_input(text: &str) -> Option<Rgb> {
    let trimmed = text.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    (digits.len() == 6 && digits.chars().all(|ch| ch.is_ascii_hexdigit()))
        .then(|| Rgb::from_hex(digits).ok())
        .flatten()
}

fn valid_theme_id(id: &str) -> bool {
    id.strip_prefix("user:").is_some_and(|rest| {
        (1..=100).contains(&rest.len())
            && rest
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    })
}

/// Returns an id that no theme in `themes` uses.
#[must_use]
pub fn next_theme_id(themes: &[UserTheme]) -> String {
    (1_u64..)
        .map(|n| format!("user:zc-{n}"))
        .find(|id| themes.iter().all(|theme| &theme.id != id))
        .unwrap_or_else(|| "user:zc-overflow".to_owned())
}

/// Makes `name` unique among `themes` (ignoring `except_id`) by appending ` (2)`, ` (3)`, …
#[must_use]
pub fn unique_name(name: &str, themes: &[UserTheme], except_id: Option<&str>) -> String {
    let base: String = name.trim().chars().take(MAX_THEME_NAME_CHARS - 6).collect();
    let base = if base.is_empty() {
        "Theme".to_owned()
    } else {
        base
    };
    let taken = |candidate: &str| {
        themes
            .iter()
            .any(|theme| Some(theme.id.as_str()) != except_id && theme.name == candidate)
    };
    let mut result = base.clone();
    let mut count = 2;
    while taken(&result) {
        result = format!("{base} ({count})");
        count += 1;
    }
    result
}

/// Parses the stored "My themes" list. An invalid entry or duplicate id discards nothing but
/// that entry (preferences should survive a hand-edited file).
#[must_use]
pub fn parse_stored_themes(value: &Value) -> Vec<UserTheme> {
    let mut themes: Vec<UserTheme> = Vec::new();
    for item in value.as_array().into_iter().flatten() {
        if let Some(theme) = UserTheme::from_json(item)
            && themes.iter().all(|existing| existing.id != theme.id)
        {
            themes.push(theme);
        }
    }
    themes
}

/// Serializes `theme` as a Zoidium theme file (version 1).
#[must_use]
pub fn export_theme_file(theme: &UserTheme) -> String {
    let file = json!({ "version": 1, "theme": theme.to_json() });
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

/// File name for an exported theme (unsafe characters become `_`).
#[must_use]
pub fn theme_file_name(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim();
    format!("{}.json", if stem.is_empty() { "theme" } else { stem })
}

/// Parses a Zoidium theme file (version 1).
///
/// # Errors
/// Returns a message for the Theme Editor status line when the file is too large, is not JSON,
/// or is not a valid version 1 theme.
pub fn parse_theme_file(text: &str) -> Result<UserTheme, String> {
    if text.len() > MAX_THEME_FILE_BYTES {
        return Err("Choose a theme JSON file smaller than 256 KB.".to_owned());
    }
    let value: Value =
        serde_json::from_str(text.trim()).map_err(|_| "This file is not valid JSON.".to_owned())?;
    let theme = value
        .as_object()
        .filter(|object| object.get("version").and_then(Value::as_u64) == Some(1))
        .and_then(|object| object.get("theme"))
        .and_then(UserTheme::from_json);
    theme.ok_or_else(|| "This file is not a valid Zoidium theme version 1.".to_owned())
}

/// Id prefix of ephemeral themes mirrored from enabled API-1 plugins. Ids inside the
/// plugin namespace can never collide with user themes (`user:<n>`).
pub const PLUGIN_THEME_ID_PREFIX: &str = "plugin:";

/// Mirrors the themes of every enabled API-1 plugin into `theme.user_themes` as ephemeral
/// entries so the settings dropdown, palette derivation, clip colors and the Theme Editor work
/// through the same code paths as user themes. Entries of disabled or removed plugins disappear
/// here, which also resets the selection back to a built-in profile through
/// [`crate::ui::theme::Cm3Theme::recompute_palette`]. Entries use the contribution name and are
/// keyed `plugin:<plugin-id>/<theme-id>`; because they are re-mirrored every frame, edits to them
/// in the Theme Editor do not stick — duplicating one copies it into a real user theme.
pub fn sync_plugin_themes(
    theme: &mut crate::ui::theme::Cm3Theme,
    registry: &zc_plugin::PluginRegistry,
) {
    let mut entries: Vec<(String, UserTheme)> = Vec::new();
    for plugin in registry.enabled_api_plugins() {
        for loaded in &plugin.themes {
            let Some(object) = loaded.json.get("theme") else {
                continue;
            };
            let Some(mut parsed) = UserTheme::from_json(object) else {
                continue;
            };
            parsed.id = format!(
                "{PLUGIN_THEME_ID_PREFIX}{}/{}",
                plugin.manifest.id, loaded.id
            );
            parsed.name = loaded.name.clone();
            entries.push((parsed.id.clone(), parsed));
        }
    }
    let before_len = theme.user_themes.len();
    theme.user_themes.retain(|existing| {
        !existing.id.starts_with(PLUGIN_THEME_ID_PREFIX)
            || entries.iter().any(|(id, _)| id == &existing.id)
    });
    let mut changed = theme.user_themes.len() != before_len;
    for (id, parsed) in entries {
        match theme.user_themes.iter_mut().find(|t| t.id == id) {
            Some(existing) => {
                if *existing != parsed {
                    *existing = parsed;
                    changed = true;
                }
            }
            None => {
                theme.user_themes.push(parsed);
                changed = true;
            }
        }
    }
    let had_stale_selection = theme.selected_user_theme.as_deref().is_some_and(|id| {
        id.starts_with(PLUGIN_THEME_ID_PREFIX) && !theme.user_themes.iter().any(|t| t.id == id)
    });
    if changed || had_stale_selection {
        theme.recompute_palette();
    }
}

// ---------------------------------------------------------------------------
// Clip types
// ---------------------------------------------------------------------------

/// Built-in clip types listed in the Theme Editor, as `(key, label)`.
pub const BUILTIN_CLIP_TYPES: [(&str, &str); 14] = [
    ("scene", "3D Scene"),
    ("adjustment", "Adjustment"),
    ("audio", "Audio"),
    ("zoidium:camera-plus/camera-layer", "Camera layer"),
    ("color", "Color"),
    ("composite", "Composite"),
    ("image", "Image"),
    ("generator", "Layer"),
    ("video", "Media/footage"),
    ("zoidium:precomp-plus/precomp", "Precomp"),
    ("preset_shape", "Preset shape"),
    ("shape", "Shape"),
    ("zoidium:shape-plus/shape-layer", "Shape+ layer"),
    ("text_2d", "Text"),
];

/// CM3 numeric layer types in Zoidium theme files and the ZoidCraft kinds they map to.
const CM3_TYPE_KEYS: [(u32, &str); 9] = [
    (0, "video"),
    (1, "adjustment"),
    (2, "composite"),
    (3, "image"),
    (4, "scene"),
    (5, "generator"),
    (6, "shape"),
    (7, "text_2d"),
    (8, "preset_shape"),
];

/// Canonical clip-type key for a session clip kind (folds the aliases `AddClip` accepts).
#[must_use]
pub fn clip_type_key(kind: &str) -> String {
    let lower = kind.trim().to_ascii_lowercase();
    match lower.as_str() {
        "scene_3d" | "scene3d" => "scene".to_owned(),
        "shape2d" | "shape_2d" | "shape_layer" => "shape".to_owned(),
        "text" | "text2d" => "text_2d".to_owned(),
        "presetshape" => "preset_shape".to_owned(),
        "solid" => "color".to_owned(),
        "camera" | "camera_layer" => "zoidium:camera-plus/camera-layer".to_owned(),
        "precomp" => "zoidium:precomp-plus/precomp".to_owned(),
        "shape_plus" | "zoidium:shape-plus/layer" => "zoidium:shape-plus/shape-layer".to_owned(),
        _ => lower,
    }
}

/// Theme Editor label for a clip-type key.
#[must_use]
pub fn clip_type_label(key: &str) -> String {
    if let Some((_, label)) = BUILTIN_CLIP_TYPES.iter().find(|(k, _)| *k == key) {
        return (*label).to_owned();
    }
    // `zoidium:asset-manager/smart-layer` → "Smart layer (asset-manager)".
    if let Some((plugin, kind)) = key
        .strip_prefix("zoidium:")
        .or_else(|| key.strip_prefix("zoidcraft:"))
        .and_then(|rest| rest.split_once('/'))
    {
        let mut label = kind.replace(['-', '_'], " ");
        if let Some(first) = label.get(..1) {
            label = first.to_ascii_uppercase() + &label[1..];
        }
        return format!("{label} ({plugin})");
    }
    key.to_owned()
}

fn zoidium_clip_key(key: &str) -> String {
    CM3_TYPE_KEYS
        .iter()
        .find(|(_, kind)| *kind == key)
        .map_or_else(|| key.to_owned(), |(n, _)| format!("cm3:{n}"))
}

fn clip_key_from_file(key: &str) -> Option<String> {
    if let Some(number) = key.strip_prefix("cm3:") {
        let n: u32 = number.parse().ok()?;
        return Some(
            CM3_TYPE_KEYS
                .iter()
                .find(|(type_id, _)| *type_id == n)
                .map_or_else(|| format!("cm3:{n}"), |(_, kind)| (*kind).to_owned()),
        );
    }
    let valid_namespaced = key
        .strip_prefix("zoidium:")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(plugin, kind)| {
            let ok = |part: &str| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
            };
            ok(plugin) && ok(kind)
        });
    let plain = !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_');
    (key == "audio" || valid_namespaced || plain).then(|| clip_type_key(key))
}

/// Selected-state fill for a custom clip color (35% toward white, as in Zoidium).
#[must_use]
pub fn selected_clip_color(color: Rgb) -> Rgb {
    selected_custom_clip_color(color)
}

/// Whether two clip fills are too close to tell apart (a selection needs an outline then).
#[must_use]
pub fn fills_look_alike(a: Rgb, b: Rgb) -> bool {
    a.to_u8()
        .into_iter()
        .zip(b.to_u8())
        .all(|(x, y)| x.abs_diff(y) < 24)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> UserTheme {
        let mut clips = BTreeMap::new();
        clips.insert("scene".to_owned(), Rgb::from_u8(0x11, 0x22, 0x33));
        clips.insert("audio".to_owned(), Rgb::from_u8(0x44, 0x55, 0x66));
        clips.insert(
            "zoidium:camera-plus/camera-layer".to_owned(),
            Rgb::from_u8(0x77, 0x88, 0x99),
        );
        UserTheme {
            id: "user:zc-1".to_owned(),
            name: "Night".to_owned(),
            main: Rgb::from_u8(0x40, 0x20, 0x60),
            overrides: [None, Some(Rgb::from_u8(0xaa, 0xbb, 0xcc)), None, None, None],
            clips,
        }
    }

    #[test]
    fn only_clamped_themes_need_a_selection_outline() {
        let classic = ThemePalette::CLASSIC;
        assert!(!fills_look_alike(classic.clip, classic.clip_selected));
        let pale = ThemePalette::derive_from_rgb(Rgb::from_u8(0xd8, 0xe4, 0xff));
        assert!(fills_look_alike(pale.clip, pale.clip_selected));
    }

    #[test]
    fn theme_file_round_trips_with_zoidium_clip_keys() {
        let theme = sample();
        let text = export_theme_file(&theme);
        assert!(
            text.contains("\"cm3:4\""),
            "scene clips use Zoidium's cm3:4 key"
        );
        assert!(text.contains("\"link\": \"#aabbcc\""));
        assert_eq!(parse_theme_file(&text).unwrap(), theme);
    }

    #[test]
    fn imports_a_zoidium_exported_theme() {
        let text = r##"{
          "version": 1,
          "theme": {
            "id": "user:3f2a9c1e-1111-4222-8333-944455556666",
            "name": "AE labels",
            "main": "#384668",
            "overrides": { "clipSelection": "#273465" },
            "clips": { "cm3:0": "#b53838", "audio": "#4f8f4a", "zoidium:shape-plus/shape-layer": "#8e6bbf" }
          }
        }"##;
        let theme = parse_theme_file(text).unwrap();
        assert_eq!(theme.name, "AE labels");
        assert_eq!(theme.overrides[4], Some(Rgb::from_u8(0x27, 0x34, 0x65)));
        assert_eq!(
            theme.clip_color("video"),
            Some(Rgb::from_u8(0xb5, 0x38, 0x38))
        );
        assert_eq!(
            theme.clip_color("shape_plus"),
            Some(Rgb::from_u8(0x8e, 0x6b, 0xbf))
        );
    }

    #[test]
    fn rejects_invalid_theme_files() {
        assert!(parse_theme_file("nope").is_err());
        assert!(parse_theme_file(r#"{"version":2,"theme":{}}"#).is_err());
        let bad_color = r##"{"version":1,"theme":{"id":"user:a","name":"x","main":"#12345","overrides":{},"clips":{}}}"##;
        assert!(parse_theme_file(bad_color).is_err());
        let bad_slot = r##"{"version":1,"theme":{"id":"user:a","name":"x","main":"#123456","overrides":{"nope":"#123456"},"clips":{}}}"##;
        assert!(parse_theme_file(bad_slot).is_err());
        let huge = "x".repeat(MAX_THEME_FILE_BYTES + 1);
        assert!(parse_theme_file(&huge).unwrap_err().contains("256 KB"));
    }

    #[test]
    fn palette_applies_overrides_over_the_derived_colors() {
        let theme = sample();
        let palette = theme.palette();
        assert_eq!(palette.focus, theme.main);
        assert_eq!(palette.link, Rgb::from_u8(0xaa, 0xbb, 0xcc));
        assert_eq!(
            palette.clip.to_u8(),
            ThemePalette::derive_from_rgb(theme.main).clip.to_u8()
        );
    }

    #[test]
    fn from_palette_keeps_only_slots_that_differ_from_auto() {
        let mut palette = ThemePalette::derive_from_rgb(Rgb::from_u8(0x50, 0x30, 0x20));
        palette.clip = Rgb::from_u8(1, 2, 3);
        let theme = UserTheme::from_palette("user:zc-9".into(), "Copy".into(), &palette);
        assert_eq!(theme.overrides[2], Some(Rgb::from_u8(1, 2, 3)));
        assert!(theme.overrides[1].is_none());
        assert_eq!(theme.palette().clip.to_u8(), [1, 2, 3]);
    }

    #[test]
    fn unique_names_and_ids() {
        let mut themes = vec![sample()];
        assert_eq!(unique_name("Night", &themes, None), "Night (2)");
        assert_eq!(unique_name("Night", &themes, Some("user:zc-1")), "Night");
        assert_eq!(next_theme_id(&themes), "user:zc-2");
        themes.push(UserTheme {
            id: "user:zc-2".into(),
            name: "Night (2)".into(),
            ..sample()
        });
        assert_eq!(unique_name("Night", &themes, None), "Night (3)");
        assert_eq!(next_theme_id(&themes), "user:zc-3");
    }

    #[test]
    fn clip_type_keys_fold_aliases() {
        assert_eq!(clip_type_key("Scene3D"), "scene");
        assert_eq!(clip_type_key("text"), "text_2d");
        assert_eq!(clip_type_key("camera"), "zoidium:camera-plus/camera-layer");
        assert_eq!(
            clip_type_label("zoidium:asset-manager/smart-layer"),
            "Smart layer (asset-manager)"
        );
        assert_eq!(clip_type_label("scene"), "3D Scene");
    }

    #[test]
    fn hex_input_accepts_optional_hash() {
        assert_eq!(
            parse_hex_input("#A0b0C0"),
            Some(Rgb::from_u8(0xa0, 0xb0, 0xc0))
        );
        assert_eq!(
            parse_hex_input("a0b0c0"),
            Some(Rgb::from_u8(0xa0, 0xb0, 0xc0))
        );
        assert_eq!(parse_hex_input("#a0b0c"), None);
        assert_eq!(parse_hex_input("#gggggg"), None);
    }

    #[test]
    fn stored_theme_list_skips_bad_entries_and_duplicates() {
        let value = json!([sample().to_json(), {"id": "bad"}, sample().to_json()]);
        let themes = parse_stored_themes(&value);
        assert_eq!(themes.len(), 1);
    }

    #[test]
    fn theme_file_names_are_sanitized() {
        assert_eq!(theme_file_name("Night/Day: v2"), "Night_Day_ v2.json");
        assert_eq!(theme_file_name("///"), "___.json");
        assert_eq!(theme_file_name("  "), "theme.json");
    }
}

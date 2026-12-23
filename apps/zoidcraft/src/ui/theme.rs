//! Pixel-exact ClipMaker 3 dark chrome palette, Zoidium HSL theme derivation,
//! exact typography scale, and theme painting helpers.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Margin, Painter, Pos2, Rect, Shape, Stroke,
    TextStyle, Vec2,
};
use std::collections::BTreeMap;
use zc_anim::{EasingKind, eval_easing};

use zc_color::{Hsl, Rgb, Rgba, ThemePalette, ThemeProfile};

pub use super::theme_library::UserTheme;
use super::theme_library::{
    export_theme_file, next_theme_id, parse_theme_file, theme_file_name, unique_name,
};

// ---------------------------------------------------------------------------
// Fixed Dark Neutral Chrome & Structural Surfaces (Spec 01 §2.1)
// ---------------------------------------------------------------------------

pub const VOID_BLACK: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
pub const BG_SUNKEN: Color32 = Color32::from_rgb(0x1d, 0x1d, 0x1d);
pub const BG_INPUT: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
pub const BG_TITLE: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
pub const BG_TOOLBAR: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
pub const BG_DROPDOWN_HOVER: Color32 = Color32::from_rgb(0x2c, 0x2c, 0x2c);
pub const BG_OPTION_HOVER: Color32 = Color32::from_rgb(0x2f, 0x2f, 0x2f);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const KF_ROW_EVEN: Color32 = Color32::from_rgb(0x34, 0x34, 0x34);
pub const KF_ROW_ODD: Color32 = Color32::from_rgb(0x3f, 0x3f, 0x3f);
pub const KF_LABEL_EVEN: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
pub const KF_LABEL_ODD: Color32 = Color32::from_rgb(0x3b, 0x3b, 0x3b);
pub const BG_OPTION_ACTIVE: Color32 = Color32::from_rgb(0x3f, 0x3f, 0x3f);
pub const BG_BUTTON: Color32 = Color32::from_rgb(0x43, 0x43, 0x43);
pub const BG_BUTTON_PRESSED: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
pub const BG_BACK_BUTTON: Color32 = Color32::from_rgb(0x47, 0x47, 0x47);
pub const SCROLLBAR_THUMB: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
pub const SCROLLBAR_THUMB_ZOIDIUM: Color32 = Color32::from_rgb(0x6d, 0x6d, 0x6d);

// ---------------------------------------------------------------------------
// Borders & Dividers (Spec 01 §2.2)
// ---------------------------------------------------------------------------

pub const BORDER_CONTROL: Color32 = Color32::from_rgb(0x1b, 0x1b, 0x1b);
pub const BORDER_TRACK_SPLIT: Color32 = Color32::from_rgb(0x21, 0x21, 0x21);
pub const BORDER_CLIP_RIGHT: Color32 = Color32::from_rgb(0x23, 0x23, 0x23);
pub const BORDER_CLIP_LEFT: Color32 = Color32::from_rgb(0x83, 0x83, 0x83);
pub const BORDER_ROW_SOFT: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);
pub const BORDER_PANEL: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const BORDER_FILTER: Color32 = Color32::from_rgb(0x36, 0x36, 0x36);
pub const BORDER_RULER_MAJOR: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
pub const BORDER_RULER_MINOR: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
pub const BORDER_BUTTON_HOVER: Color32 = Color32::from_rgb(0x54, 0x54, 0x54);
pub const BORDER_OPTION_ACTIVE: Color32 = Color32::from_rgb(0x67, 0x67, 0x67);
pub const BORDER_RAIL_FOCUS: Color32 = Color32::from_rgb(0x71, 0x71, 0x71);

// ---------------------------------------------------------------------------
// Text Tiers (Spec 01 §2.3)
// ---------------------------------------------------------------------------

pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(0xe4, 0xe4, 0xe4);
pub const TEXT_STRONG: Color32 = Color32::from_rgb(0xda, 0xda, 0xda);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xcc, 0xcc, 0xcc);
pub const TEXT_BUTTON: Color32 = Color32::from_rgb(0xcb, 0xcb, 0xcb);
pub const TEXT_TRACK_LABEL: Color32 = Color32::from_rgb(0xbd, 0xbd, 0xbd);
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x99, 0x99, 0x99);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
pub const TEXT_OPTION_DESC: Color32 = Color32::from_rgb(0x96, 0x96, 0x96);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6d, 0x6d, 0x6d);
pub const TEXT_EMPTY: Color32 = Color32::from_rgb(0x66, 0x66, 0x66);
pub const TEXT_RULER: Color32 = Color32::from_rgb(0x65, 0x65, 0x65);
pub const TEXT_INACTIVE_TAB: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);

// ---------------------------------------------------------------------------
// Fixed Semantic & Status Colors (Unthemed, Spec 01 §2.4)
// ---------------------------------------------------------------------------

pub const TOGGLE_ACTIVE: Color32 = Color32::from_rgb(0x8a, 0x28, 0x28);
pub const TOOLBAR_ICON_INACTIVE: Color32 = Color32::from_rgb(0xac, 0xac, 0xac);
pub const ICON_ACTIVE_ALERT: Color32 = Color32::from_rgb(0xa9, 0x24, 0x24);
pub const PLAYHEAD_RED: Color32 = Color32::from_rgb(0xb7, 0x1e, 0x1e);
pub const TRIM_HANDLE_RED: Color32 = Color32::from_rgb(0x98, 0x2b, 0x2b);
pub const DANGER_TEXT: Color32 = Color32::from_rgb(0xdf, 0x9b, 0x9b);
pub const WARNING_BAR: Color32 = Color32::from_rgb(0xa9, 0x4b, 0x4b);
pub const WARNING_SURFACE: Color32 = Color32::from_rgba_premultiplied(22, 6, 6, 46);
pub const AUDIO_PEAK_YELLOW: Color32 = Color32::from_rgb(0xce, 0xce, 0x62);
pub const MARKER_GREEN: Color32 = Color32::from_rgb(0x70, 0xc2, 0x9d);
pub const WAVEFORM_FILL: Color32 = Color32::from_rgb(0x24, 0x2d, 0x42);
pub const KF_SELECTED_FILL: Color32 = Color32::from_rgb(0x29, 0x29, 0x29);

// Canonical Classic 5-color accent constants (Spec 01 §2.5)
pub const CLASSIC_ACCENT: Color32 = Color32::from_rgb(0x38, 0x46, 0x68);
pub const CLASSIC_VALUE: Color32 = Color32::from_rgb(0x7e, 0x8f, 0xb9);
pub const CLASSIC_CLIP: Color32 = Color32::from_rgb(0x52, 0x61, 0x83);
pub const CLASSIC_CLIP_SELECTED: Color32 = Color32::from_rgb(0x7f, 0x94, 0xc7);
pub const CLASSIC_CLIP_SELECTION: Color32 = Color32::from_rgb(0x27, 0x34, 0x65);

// ---------------------------------------------------------------------------
// Exact CM3 Typography Scale (Spec 01 §3)
// ---------------------------------------------------------------------------

/// Sidebar elevator tab labels (`22 px`).
pub const FONT_TAB: f32 = 22.0;
/// Window titles & section headers (`18 px`).
pub const FONT_TITLE: f32 = 18.0;
/// Standard UI body, property labels, numeric values, inputs, buttons (`16 px`).
pub const FONT_BODY: f32 = 16.0;
/// Add-picker category banner (`15 px`).
pub const FONT_BANNER: f32 = 15.0;
/// Secondary text, ruler labels, subtitles, descriptions (`14 px`).
pub const FONT_SMALL: f32 = 14.0;
/// Context & anchored menu items (`13 px`).
pub const FONT_MENU: f32 = 13.0;
/// Collapse carets, menu section headings, compact headers (`12 px`).
pub const FONT_COMPACT: f32 = 12.0;
/// Easing button label text, fallback font label (`11 px`).
pub const FONT_EASING: f32 = 11.0;
/// Uppercase dropdown separators & error pill badges (`10 px`).
pub const FONT_BADGE: f32 = 10.0;

/// Returns a CM3 monospace [`FontId`] at the requested pixel size.
#[must_use]
pub fn font_mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

// ---------------------------------------------------------------------------
// Color Conversion & Deterministic CM3 Hash Helpers
// ---------------------------------------------------------------------------

/// Converts [`zc_color::Rgb`] to an opaque [`egui::Color32`].
#[must_use]
pub fn rgb_to_color32(rgb: Rgb) -> Color32 {
    let [r, g, b] = rgb.to_u8();
    Color32::from_rgb(r, g, b)
}

/// Converts [`egui::Color32`] to [`zc_color::Rgb`].
#[must_use]
pub fn color32_to_rgb(c: Color32) -> Rgb {
    Rgb::from_u8(c.r(), c.g(), c.b())
}

/// Converts straight [`zc_color::Rgba`] to [`egui::Color32`].
#[must_use]
pub fn rgba_to_color32(rgba: Rgba) -> Color32 {
    let [r, g, b, a] = rgba.to_u8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Returns `color` with its alpha replaced by `alpha` (`0..=255`).
#[must_use]
pub fn color32_with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Deterministic 32-bit string hash matching CM3's stopwatch & keyframe hue mapping.
#[must_use]
pub fn cm3_string_hash(name: &str) -> u32 {
    let mut hash: i32 = 0;
    for byte in name.bytes() {
        hash = hash
            .wrapping_shl(5)
            .wrapping_sub(hash)
            .wrapping_add(i32::from(byte));
    }
    hash.unsigned_abs()
}

/// Animated stopwatch color: `hsl((40 * stringHash(name)) % 360, 60%, 45%)` (Spec 01 §2.4).
#[must_use]
pub fn stopwatch_active_color(name: &str) -> Color32 {
    let deg = ((cm3_string_hash(name) % 360) * 40) % 360;
    let rgb = Rgb::from_hsl(Hsl {
        h: deg as f32 / 360.0,
        s: 0.60,
        l: 0.45,
    });
    rgb_to_color32(rgb)
}

/// Keyframe diamond `(fill, border)` colors: `hsl(H, 40%, 45%)` and `hsl(H, 40%, 60%)` (Spec 02 §1.5).
#[must_use]
pub fn keyframe_track_color(name: &str) -> (Color32, Color32) {
    let deg = ((cm3_string_hash(name) % 360) * 40) % 360;
    let h = deg as f32 / 360.0;
    let fill = rgb_to_color32(Rgb::from_hsl(Hsl {
        h,
        s: 0.40,
        l: 0.45,
    }));
    let border = rgb_to_color32(Rgb::from_hsl(Hsl {
        h,
        s: 0.40,
        l: 0.60,
    }));
    (fill, border)
}

// ---------------------------------------------------------------------------
// Zoidium Theme Profile Switcher & Live Palette State
// ---------------------------------------------------------------------------

/// Built-in color profile (Zoidium's `Color profile` presets; `Custom` uses hue and saturation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeProfileChoice {
    #[default]
    Panzoid,
    Signal,
    Ember,
    Moss,
    Rose,
    Gray,
    CustomHueSat,
}

impl ThemeProfileChoice {
    /// All built-in profiles in UI order.
    pub const ALL: [Self; 7] = [
        Self::Panzoid,
        Self::Signal,
        Self::Ember,
        Self::Moss,
        Self::Rose,
        Self::Gray,
        Self::CustomHueSat,
    ];

    /// Display label for Settings dropdowns.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Panzoid => "Panzoid Classic",
            Self::Signal => "Signal Blue",
            Self::Ember => "Ember Console",
            Self::Moss => "Moss Terminal",
            Self::Rose => "Rose Signal",
            Self::Gray => "Gray",
            Self::CustomHueSat => "Custom",
        }
    }

    /// Stable preference key (Zoidium's `theme` setting values).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Panzoid => "panzoid",
            Self::Signal => "signal",
            Self::Ember => "ember",
            Self::Moss => "moss",
            Self::Rose => "rose",
            Self::Gray => "gray",
            Self::CustomHueSat => "custom",
        }
    }

    /// Finds a profile by key, label, or a label older versions saved.
    #[must_use]
    pub fn from_saved(value: &str) -> Option<Self> {
        if value == "Custom (Hue / Sat)" {
            return Some(Self::CustomHueSat);
        }
        Self::ALL
            .into_iter()
            .find(|profile| profile.key() == value || profile.label() == value)
    }

    /// Maps built-in presets to [`zc_color::ThemeProfile`].
    #[must_use]
    pub const fn builtin_profile(self) -> Option<ThemeProfile> {
        match self {
            Self::Panzoid => Some(ThemeProfile::Panzoid),
            Self::Signal => Some(ThemeProfile::Signal),
            Self::Ember => Some(ThemeProfile::Ember),
            Self::Moss => Some(ThemeProfile::Moss),
            Self::Rose => Some(ThemeProfile::Rose),
            Self::Gray => Some(ThemeProfile::Gray),
            Self::CustomHueSat => None,
        }
    }
}

/// Active CM3 / Zoidium UI theme: a built-in profile or a user theme from "My themes", the
/// derived 5-color accent palette, and the editor typography.
#[derive(Debug, Clone, PartialEq)]
pub struct Cm3Theme {
    pub profile: ThemeProfileChoice,
    /// User hue shift in degrees `[-180, 180]` for `CustomHueSat`.
    pub custom_hue_deg: f32,
    /// User saturation percentage `[0, 200]` for `CustomHueSat` (`100` = neutral).
    pub custom_sat_percent: f32,
    /// "My themes" (Zoidium's named themes).
    pub user_themes: Vec<UserTheme>,
    /// Id of the selected user theme; `None` uses `profile`.
    pub selected_user_theme: Option<String>,
    /// Derived 5-color accent palette.
    pub palette: ThemePalette,
    /// Global UI font scale multiplier (`1.0` = exact CM3 px sizes).
    pub font_scale: f32,
    /// Selected editor typeface.
    pub editor_font: EditorFontChoice,
}

impl Default for Cm3Theme {
    fn default() -> Self {
        Self {
            profile: ThemeProfileChoice::Panzoid,
            custom_hue_deg: 0.0,
            custom_sat_percent: 100.0,
            user_themes: Vec::new(),
            selected_user_theme: None,
            palette: ThemePalette::CLASSIC,
            font_scale: 1.0,
            editor_font: EditorFontChoice::SourceCodePro,
        }
    }
}

/// The parts of [`Cm3Theme`] the Theme Editor's undo history restores.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeSnapshot {
    profile: ThemeProfileChoice,
    custom_hue_deg: f32,
    custom_sat_percent: f32,
    user_themes: Vec<UserTheme>,
    selected_user_theme: Option<String>,
}

impl Cm3Theme {
    /// Creates a theme initialized to a built-in profile.
    #[must_use]
    pub fn from_profile(profile: ThemeProfileChoice) -> Self {
        let mut theme = Self {
            profile,
            ..Self::default()
        };
        theme.recompute_palette();
        theme
    }

    /// Selects a built-in profile and recomputes the palette.
    pub fn set_profile(&mut self, profile: ThemeProfileChoice) {
        self.profile = profile;
        self.selected_user_theme = None;
        if let Some(builtin) = profile.builtin_profile() {
            let (hue, sat) = builtin.parameters();
            self.custom_hue_deg = hue;
            self.custom_sat_percent = sat * 100.0;
        }
        self.recompute_palette();
    }

    /// Selects the Custom profile with a hue/saturation shift of the Classic palette.
    pub fn set_custom_hue_sat(&mut self, hue_deg: f32, sat_percent: f32) {
        self.profile = ThemeProfileChoice::CustomHueSat;
        self.selected_user_theme = None;
        self.custom_hue_deg = hue_deg.clamp(-180.0, 180.0);
        self.custom_sat_percent = sat_percent.clamp(0.0, 200.0);
        self.recompute_palette();
    }

    /// Selects the user theme `id` (ignored when it does not exist).
    pub fn select_user_theme(&mut self, id: &str) {
        if self.user_themes.iter().any(|theme| theme.id == id) {
            self.selected_user_theme = Some(id.to_owned());
            self.recompute_palette();
        }
    }

    /// The selected user theme.
    #[must_use]
    pub fn selected_user(&self) -> Option<&UserTheme> {
        let id = self.selected_user_theme.as_deref()?;
        self.user_themes.iter().find(|theme| theme.id == id)
    }

    fn selected_user_mut(&mut self) -> Option<&mut UserTheme> {
        let id = self.selected_user_theme.clone()?;
        self.user_themes.iter_mut().find(|theme| theme.id == id)
    }

    /// Name of the selected theme (a user theme's name or the built-in profile label).
    #[must_use]
    pub fn selection_name(&self) -> String {
        self.selected_user().map_or_else(
            || self.profile.label().to_owned(),
            |theme| theme.name.clone(),
        )
    }

    /// Palette of the built-in profile, ignoring any selected user theme.
    #[must_use]
    pub fn builtin_palette(&self) -> ThemePalette {
        match self.profile {
            // Exact canonical Zoidium / CM3 Classic colors (#384668 accent, #526183 clip).
            ThemeProfileChoice::Panzoid => ThemePalette::CLASSIC,
            ThemeProfileChoice::CustomHueSat => {
                let sat_scale = (self.custom_sat_percent / 100.0).clamp(0.0, 2.0);
                ThemePalette::derive_profile(self.custom_hue_deg, sat_scale)
            }
            other => other
                .builtin_profile()
                .map_or(ThemePalette::CLASSIC, ThemeProfile::palette),
        }
    }

    /// Recomputes `self.palette` from the selected user theme or built-in profile.
    pub fn recompute_palette(&mut self) {
        if self.selected_user_theme.is_some() && self.selected_user().is_none() {
            self.selected_user_theme = None;
        }
        self.palette = self
            .selected_user()
            .map_or_else(|| self.builtin_palette(), UserTheme::palette);
    }

    /// Returns the selected user theme, first copying the built-in profile into "My themes"
    /// when a built-in is selected (Zoidium: editing a preset creates a copy). The flag is
    /// `true` when a copy was created.
    pub fn editable_user_theme(&mut self) -> (&mut UserTheme, bool) {
        let created = if self.selected_user().is_none() {
            let id = next_theme_id(&self.user_themes);
            let name = unique_name(
                &format!("{} copy", self.profile.label()),
                &self.user_themes,
                None,
            );
            let theme = UserTheme::from_palette(id.clone(), name, &self.builtin_palette());
            self.user_themes.push(theme);
            self.selected_user_theme = Some(id);
            true
        } else {
            false
        };
        let theme = self
            .selected_user_mut()
            .expect("a user theme is selected after the copy above");
        (theme, created)
    }

    /// Applies `edit` to the editable user theme and recomputes the palette. Returns `true`
    /// when a built-in profile was copied first.
    pub fn edit_user_theme(&mut self, edit: impl FnOnce(&mut UserTheme)) -> bool {
        let (theme, created) = self.editable_user_theme();
        edit(theme);
        self.recompute_palette();
        created
    }

    /// Copies the selected theme (or the built-in palette) into a new user theme and selects it.
    pub fn duplicate_selected(&mut self) {
        let id = next_theme_id(&self.user_themes);
        let name = unique_name(
            &format!("{} copy", self.selection_name()),
            &self.user_themes,
            None,
        );
        let copy = match self.selected_user() {
            Some(theme) => UserTheme {
                id: id.clone(),
                name,
                ..theme.clone()
            },
            None => UserTheme::from_palette(id.clone(), name, &self.builtin_palette()),
        };
        self.user_themes.push(copy);
        self.selected_user_theme = Some(id);
        self.recompute_palette();
    }

    /// Renames the selected user theme (made unique among "My themes").
    pub fn rename_selected(&mut self, name: &str) -> bool {
        let Some(id) = self.selected_user_theme.clone() else {
            return false;
        };
        if name.trim().is_empty() {
            return false;
        }
        let unique = unique_name(name, &self.user_themes, Some(&id));
        if let Some(theme) = self.selected_user_mut() {
            theme.name = unique;
            return true;
        }
        false
    }

    /// Deletes the selected user theme and falls back to Classic Dark.
    pub fn delete_selected(&mut self) -> bool {
        let Some(id) = self.selected_user_theme.take() else {
            return false;
        };
        self.user_themes.retain(|theme| theme.id != id);
        self.profile = ThemeProfileChoice::Panzoid;
        self.custom_hue_deg = 0.0;
        self.recompute_palette();
        true
    }

    /// Imports a Zoidium theme file into "My themes" and selects it.
    ///
    /// # Errors
    /// Returns the Theme Editor status message when the file is not a valid theme.
    pub fn import_theme_file(&mut self, text: &str) -> Result<String, String> {
        let mut theme = parse_theme_file(text)?;
        theme.id = next_theme_id(&self.user_themes);
        theme.name = unique_name(&theme.name, &self.user_themes, None);
        let name = theme.name.clone();
        self.selected_user_theme = Some(theme.id.clone());
        self.user_themes.push(theme);
        self.recompute_palette();
        Ok(name)
    }

    /// Exports the selected theme as a Zoidium theme file: `(file name, JSON text)`.
    #[must_use]
    pub fn export_theme_file(&self) -> (String, String) {
        let theme = self.selected_user().cloned().unwrap_or_else(|| {
            UserTheme::from_palette(
                next_theme_id(&self.user_themes),
                self.profile.label().to_owned(),
                &self.builtin_palette(),
            )
        });
        (theme_file_name(&theme.name), export_theme_file(&theme))
    }

    /// Custom clip fill for clips of `kind` in the selected user theme.
    #[must_use]
    pub fn clip_color_for_kind(&self, kind: &str) -> Option<Rgb> {
        self.selected_user()?.clip_color(kind)
    }

    /// Clip colors of the selected user theme keyed by [`clip_type_key`].
    #[must_use]
    pub fn clip_type_colors(&self) -> BTreeMap<String, Rgb> {
        self.selected_user()
            .map(|theme| theme.clips.clone())
            .unwrap_or_default()
    }

    /// Captures the state the Theme Editor's undo history restores.
    #[must_use]
    pub fn snapshot(&self) -> ThemeSnapshot {
        ThemeSnapshot {
            profile: self.profile,
            custom_hue_deg: self.custom_hue_deg,
            custom_sat_percent: self.custom_sat_percent,
            user_themes: self.user_themes.clone(),
            selected_user_theme: self.selected_user_theme.clone(),
        }
    }

    /// Restores a [`ThemeSnapshot`].
    pub fn restore(&mut self, snapshot: &ThemeSnapshot) {
        self.profile = snapshot.profile;
        self.custom_hue_deg = snapshot.custom_hue_deg;
        self.custom_sat_percent = snapshot.custom_sat_percent;
        self.user_themes = snapshot.user_themes.clone();
        self.selected_user_theme = snapshot.selected_user_theme.clone();
        self.recompute_palette();
    }

    /// Primary focus & accent (`--zui-accent`, `#384668` in Classic).
    #[must_use]
    pub fn accent(&self) -> Color32 {
        rgb_to_color32(self.palette.focus)
    }

    /// Numeric/input value & link accent (`--zui-value`, `#7e8fb9` in Classic).
    #[must_use]
    pub fn value(&self) -> Color32 {
        rgb_to_color32(self.palette.link)
    }

    /// Unselected timeline clip fill (`#526183` in Classic).
    #[must_use]
    pub fn clip(&self) -> Color32 {
        rgb_to_color32(self.palette.clip)
    }

    /// Selected timeline clip fill (`#7f94c7` in Classic).
    #[must_use]
    pub fn clip_selected(&self) -> Color32 {
        rgb_to_color32(self.palette.clip_selected)
    }

    /// Active clip selection highlight (`#273465` in Classic).
    #[must_use]
    pub fn clip_selection(&self) -> Color32 {
        rgb_to_color32(self.palette.clip_selection)
    }

    /// `--zui-accent-strong`: 70% accent + 30% `#ffffff`.
    #[must_use]
    pub fn accent_strong(&self) -> Color32 {
        rgb_to_color32(self.palette.accent_strong())
    }

    /// `--zui-value-strong`: 60% value + 40% `#ffffff`.
    #[must_use]
    pub fn value_strong(&self) -> Color32 {
        rgb_to_color32(self.palette.value_strong())
    }

    /// `--zui-bg-title-focused`: 22% accent + 78% `#222222`.
    #[must_use]
    pub fn bg_title_focused(&self) -> Color32 {
        rgb_to_color32(self.palette.bg_title_focused())
    }

    /// `--zui-menu-active`: 55% accent + 45% `#2a2a2a`.
    #[must_use]
    pub fn menu_active(&self) -> Color32 {
        rgb_to_color32(self.palette.menu_active())
    }

    /// Whether custom focus lightness exceeds 60% (light extension chrome hint).
    #[must_use]
    pub fn is_light_chrome(&self) -> bool {
        self.selected_user().is_some() && self.palette.is_light_chrome()
    }

    /// Returns scaled monospace font size clamped to legible bounds.
    #[must_use]
    pub fn font(&self, base_px: f32) -> FontId {
        let scale = self.font_scale.clamp(0.75, 1.5);
        font_mono((base_px * scale).round())
    }

    /// Returns a high-contrast foreground color (`TEXT_BRIGHT` or near-black `#141414`)
    /// selected by WCAG 2.1 relative-luminance contrast ratio against `bg`.
    #[must_use]
    pub fn contrast_fg(&self, bg: Color32) -> Color32 {
        fn srgb_to_linear(channel: u8) -> f32 {
            let c = f32::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        fn rel_lum(c: Color32) -> f32 {
            0.2126 * srgb_to_linear(c.r())
                + 0.7152 * srgb_to_linear(c.g())
                + 0.0722 * srgb_to_linear(c.b())
        }
        fn contrast_ratio(l1: f32, l2: f32) -> f32 {
            let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
            (hi + 0.05) / (lo + 0.05)
        }

        const DARK_FG: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
        let bg_lum = rel_lum(bg);
        let light_ratio = contrast_ratio(rel_lum(TEXT_BRIGHT), bg_lum);
        let dark_ratio = contrast_ratio(rel_lum(DARK_FG), bg_lum);
        if dark_ratio > light_ratio {
            DARK_FG
        } else {
            TEXT_BRIGHT
        }
    }
}

pub use super::fonts::{EditorFontChoice, font_code, install_cm3_fonts, sync_editor_font};
#[cfg(test)]
use super::fonts::{apply_editor_font, load_system_cjk_fallback_font};

/// Applies pixel-exact CM3 visuals, spacing, borders, and monospace typography to `ctx`.
pub fn apply_cm3_style(ctx: &egui::Context, theme: &Cm3Theme) {
    sync_editor_font(ctx, theme.editor_font);

    let mut style = (*ctx.global_style()).clone();

    let accent = theme.accent();
    let value = theme.value();
    let scale = theme.font_scale.clamp(0.75, 1.5);

    style
        .text_styles
        .insert(TextStyle::Heading, font_mono((FONT_TITLE * scale).round()));
    style
        .text_styles
        .insert(TextStyle::Body, font_mono((FONT_BODY * scale).round()));
    style
        .text_styles
        .insert(TextStyle::Monospace, font_code((FONT_BODY * scale).round()));
    style
        .text_styles
        .insert(TextStyle::Button, font_mono((FONT_BODY * scale).round()));
    style
        .text_styles
        .insert(TextStyle::Small, font_mono((FONT_SMALL * scale).round()));

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_PANEL;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.faint_bg_color = BG_TITLE;
    visuals.code_bg_color = BG_SUNKEN;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.hyperlink_color = value;
    visuals.warn_fg_color = AUDIO_PEAK_YELLOW;
    visuals.error_fg_color = DANGER_TEXT;
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.window_stroke = Stroke::new(1.0, BORDER_PANEL);
    let accent_fg = theme.contrast_fg(accent);
    visuals.selection.bg_fill = accent;
    visuals.selection.stroke = Stroke::new(1.0, accent_fg);

    // Noninteractive widget visuals
    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_TITLE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER_ROW_SOFT);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::ZERO;

    // Inactive widget visuals
    visuals.widgets.inactive.bg_fill = BG_BUTTON;
    visuals.widgets.inactive.weak_bg_fill = BG_INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_BUTTON);
    visuals.widgets.inactive.corner_radius = CornerRadius::ZERO;

    // Hovered widget visuals
    visuals.widgets.hovered.bg_fill = BG_BUTTON;
    visuals.widgets.hovered.weak_bg_fill = BG_OPTION_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(2.0, BORDER_BUTTON_HOVER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_BRIGHT);
    visuals.widgets.hovered.corner_radius = CornerRadius::ZERO;
    visuals.widgets.hovered.expansion = 0.0;

    // Active / pressed widget visuals
    visuals.widgets.active.bg_fill = BG_BUTTON_PRESSED;
    visuals.widgets.active.weak_bg_fill = accent;
    visuals.widgets.active.bg_stroke = Stroke::new(2.0, accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, accent_fg);
    visuals.widgets.active.corner_radius = CornerRadius::ZERO;
    visuals.widgets.active.expansion = 0.0;

    // Open popup / combo visuals
    visuals.widgets.open.bg_fill = BG_INPUT;
    visuals.widgets.open.weak_bg_fill = BG_INPUT;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, value);
    visuals.widgets.open.corner_radius = CornerRadius::ZERO;

    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(5.0, 3.0);
    style.spacing.window_margin = Margin::same(0);
    style.spacing.button_padding = Vec2::new(7.0, 5.0);
    style.spacing.scroll.bar_width = 12.0;

    ctx.set_global_style(style);
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::NULL.with("cm3_badge_font"),
            theme.font(FONT_BADGE),
        );
    });
}

pub use super::icons::{Cm3Icon, paint_cm3_icon};

/// Plots a miniature easing curve inside `rect` (used in `35x23` easing buttons & 33-curve dropdown).
pub fn paint_easing_preview(
    painter: &Painter,
    rect: Rect,
    easing: EasingKind,
    stroke_color: Color32,
) {
    let inner = rect.shrink2(Vec2::new(4.0, 4.0));
    if inner.width() <= 2.0 || inner.height() <= 2.0 {
        return;
    }

    // Subtle baseline & ceiling guides
    let guide = Stroke::new(1.0, Color32::from_rgb(0x30, 0x30, 0x30));
    painter.line_segment([inner.left_bottom(), inner.right_bottom()], guide);
    painter.line_segment([inner.left_top(), inner.right_top()], guide);

    let stroke = Stroke::new(1.5, stroke_color);
    if matches!(easing, EasingKind::Hold) {
        let mid_right = Pos2::new(inner.right(), inner.bottom());
        painter.line_segment([inner.left_bottom(), mid_right], stroke);
        painter.line_segment([mid_right, inner.right_top()], stroke);
        return;
    }

    const SAMPLES: usize = 20;
    let mut pts = Vec::with_capacity(SAMPLES + 1);
    for i in 0..=SAMPLES {
        let u = i as f64 / SAMPLES as f64;
        let v = eval_easing(easing, u).clamp(-0.25, 1.25) as f32;
        let x = inner.left() + inner.width() * (u as f32);
        let y = inner.bottom() - inner.height() * v;
        pts.push(Pos2::new(x, y));
    }
    painter.add(Shape::line(pts, stroke));
}

/// Paints a small pill badge (used for `"In Use"`, `"Beta"`, error counts),
/// scaling its monospace font via the active `Cm3Theme`'s `theme.font(FONT_BADGE)`.
pub fn paint_badge(painter: &Painter, rect: Rect, text: &str, bg: Color32, fg: Color32) {
    let font = painter
        .ctx()
        .data(|d| d.get_temp::<FontId>(egui::Id::NULL.with("cm3_badge_font")))
        .unwrap_or_else(|| {
            let scale = painter
                .ctx()
                .global_style()
                .text_styles
                .get(&TextStyle::Body)
                .map_or(1.0, |f| (f.size / FONT_BODY).clamp(0.75, 1.5));
            font_mono((FONT_BADGE * scale).round())
        });
    painter.rect_filled(rect, CornerRadius::same(8), bg);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_cm3_fonts_runs_cleanly_and_layouts_cjk_text() {
        let ctx = egui::Context::default();
        install_cm3_fonts(&ctx);

        let mut mono_size = Vec2::ZERO;
        let mut prop_size = Vec2::ZERO;
        let mut cjk_glyph_distinct = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mono_galley = ui.painter().layout_no_wrap(
                "日本語テスト Zoid 漢字".to_owned(),
                FontId::new(FONT_BODY, FontFamily::Monospace),
                TEXT_PRIMARY,
            );
            let prop_galley = ui.painter().layout_no_wrap(
                "日本語テスト Zoid 漢字".to_owned(),
                FontId::new(FONT_BODY, FontFamily::Proportional),
                TEXT_PRIMARY,
            );
            mono_size = mono_galley.size();
            prop_size = prop_galley.size();

            // Verify CJK characters resolve distinct glyph geometry when a system CJK font exists
            // (instead of falling back to identical replacement/tofu boxes).
            let g_a = ui.painter().layout_no_wrap(
                "日".to_owned(),
                FontId::new(FONT_BODY, FontFamily::Monospace),
                TEXT_PRIMARY,
            );
            let g_b = ui.painter().layout_no_wrap(
                "漢".to_owned(),
                FontId::new(FONT_BODY, FontFamily::Monospace),
                TEXT_PRIMARY,
            );
            if let (Some(r0), Some(r1)) = (g_a.rows.first(), g_b.rows.first())
                && let (Some(gl0), Some(gl1)) = (r0.glyphs.first(), r1.glyphs.first())
            {
                cjk_glyph_distinct = gl0.uv_rect != gl1.uv_rect;
            }
        });
        out.textures_delta.clear();

        assert!(mono_size.x > 0.0 && mono_size.y > 0.0);
        assert!(prop_size.x > 0.0 && prop_size.y > 0.0);
        if load_system_cjk_fallback_font().is_some() {
            assert!(
                cjk_glyph_distinct,
                "with OS CJK fallback loaded, distinct kanji ('日' vs '漢') must map to distinct glyph UVs, not identical tofu boxes"
            );
        }

        // Switching editor font must also preserve clean CJK layout without panicking.
        apply_editor_font(&ctx, EditorFontChoice::GeistMono);
        let mut out2 = ctx.run_ui(egui::RawInput::default(), |ui| {
            let g = ui.painter().layout_no_wrap(
                "日本語テスト".to_owned(),
                FontId::new(FONT_BODY, FontFamily::Monospace),
                TEXT_PRIMARY,
            );
            assert!(g.size().x > 0.0);
        });
        out2.textures_delta.clear();
    }

    #[test]
    fn inactive_interp_bezier_icon_paints_monochrome_without_red_dots() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(25.0));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0))),
                ..Default::default()
            },
            |ui| {
                paint_cm3_icon(
                    ui.painter(),
                    rect,
                    Cm3Icon::InterpBezier,
                    TOOLBAR_ICON_INACTIVE,
                );
            },
        );
        out.textures_delta.clear();

        let mut inspected = 0usize;
        for clipped in &out.shapes {
            match &clipped.shape {
                Shape::Circle(c) => {
                    inspected += 1;
                    assert_eq!(
                        c.fill, TOOLBAR_ICON_INACTIVE,
                        "inactive Bezier icon dots must be monochrome neutral gray, not red"
                    );
                }
                Shape::Path(p) => {
                    inspected += 1;
                    assert_eq!(
                        p.stroke.color,
                        egui::epaint::ColorMode::Solid(TOOLBAR_ICON_INACTIVE)
                    );
                }
                Shape::LineSegment { stroke, .. } => {
                    inspected += 1;
                    assert_eq!(stroke.color, TOOLBAR_ICON_INACTIVE);
                }
                _ => {}
            }
        }
        assert!(
            inspected >= 3,
            "expected curve, tangent segments, and monochrome handle dots to be painted"
        );
    }
}

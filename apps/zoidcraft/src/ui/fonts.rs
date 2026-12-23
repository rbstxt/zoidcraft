//! Editor UI typefaces: the Zoidium Settings font list plus Google Sans, Google Sans Flex,
//! Google Sans Code, and Commit Mono.
//!
//! The chrome uses the `Monospace` and `Proportional` egui families, which both start with the
//! selected UI font (CM3 chrome is monospace by default, so most widgets ask for `Monospace`).
//! Code surfaces (shader and expression editors) use [`CODE_FAMILY`] instead. A sans-serif UI
//! font pairs with a monospace code font there, the way Zoidium sets `--zoidium-code-font-family`.
//!
//! Desktop builds embed every font. The web build embeds only the two original fonts and fetches
//! the others from `fonts/<file>` the first time they are selected, which keeps the WebAssembly
//! download small. Until a fetch finishes the UI keeps using Source Code Pro.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily, FontId};

/// egui font family name used by code editors.
pub const CODE_FAMILY: &str = "zc_code";

const UI_FONT_KEY: &str = "zc_ui_font";
const CODE_FONT_KEY: &str = "zc_code_font";
const FALLBACK_FONT_KEY: &str = "source_code_pro";
const CJK_FONT_KEY: &str = "system_cjk_fallback";

/// Selectable editor UI typeface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EditorFontChoice {
    #[default]
    SourceCodePro,
    GeistMono,
    Geist,
    JetBrainsMono,
    IbmPlexMono,
    IbmPlexSans,
    CascadiaMono,
    FiraCode,
    PaperMono,
    OpenMono,
    Inter,
    SourceSans3,
    AtkinsonHyperlegibleNext,
    GoogleSans,
    GoogleSansFlex,
    GoogleSansCode,
    CommitMono,
    SystemMonospace,
}

impl EditorFontChoice {
    /// Every choice in Settings order (Zoidium's order, then the ZoidCraft additions, then the
    /// system font last as in Zoidium).
    pub const ALL: [Self; 18] = [
        Self::SourceCodePro,
        Self::GeistMono,
        Self::Geist,
        Self::JetBrainsMono,
        Self::IbmPlexMono,
        Self::IbmPlexSans,
        Self::CascadiaMono,
        Self::FiraCode,
        Self::PaperMono,
        Self::OpenMono,
        Self::Inter,
        Self::SourceSans3,
        Self::AtkinsonHyperlegibleNext,
        Self::GoogleSans,
        Self::GoogleSansFlex,
        Self::GoogleSansCode,
        Self::CommitMono,
        Self::SystemMonospace,
    ];

    /// Display name in the Settings dropdown.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SourceCodePro => "Source Code Pro",
            Self::GeistMono => "Geist Mono",
            Self::Geist => "Geist",
            Self::JetBrainsMono => "JetBrains Mono",
            Self::IbmPlexMono => "IBM Plex Mono",
            Self::IbmPlexSans => "IBM Plex Sans",
            Self::CascadiaMono => "Cascadia Mono",
            Self::FiraCode => "Fira Code",
            Self::PaperMono => "Paper Mono",
            Self::OpenMono => "OpenMono",
            Self::Inter => "Inter",
            Self::SourceSans3 => "Source Sans 3",
            Self::AtkinsonHyperlegibleNext => "Atkinson Hyperlegible Next",
            Self::GoogleSans => "Google Sans",
            Self::GoogleSansFlex => "Google Sans Flex",
            Self::GoogleSansCode => "Google Sans Code",
            Self::CommitMono => "Commit Mono",
            Self::SystemMonospace => "System monospace",
        }
    }

    /// Stable preference key (the same ids Zoidium stores in `zoidium.editor-settings`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::SourceCodePro => "source-code-pro",
            Self::GeistMono => "geist-mono",
            Self::Geist => "geist",
            Self::JetBrainsMono => "jetbrains-mono",
            Self::IbmPlexMono => "ibm-plex-mono",
            Self::IbmPlexSans => "ibm-plex-sans",
            Self::CascadiaMono => "cascadia-mono",
            Self::FiraCode => "fira-code",
            Self::PaperMono => "paper-mono",
            Self::OpenMono => "openmono",
            Self::Inter => "inter",
            Self::SourceSans3 => "source-sans-3",
            Self::AtkinsonHyperlegibleNext => "atkinson-hyperlegible-next",
            Self::GoogleSans => "google-sans",
            Self::GoogleSansFlex => "google-sans-flex",
            Self::GoogleSansCode => "google-sans-code",
            Self::CommitMono => "commit-mono",
            Self::SystemMonospace => "system",
        }
    }

    /// Finds a choice by preference key or by display label (older preference files stored the
    /// label).
    #[must_use]
    pub fn from_saved(value: &str) -> Option<Self> {
        let value = value.trim();
        Self::ALL
            .into_iter()
            .find(|font| font.key() == value || font.label().eq_ignore_ascii_case(value))
    }

    /// Whether the typeface is monospaced (and can therefore also serve code editors).
    #[must_use]
    #[cfg(test)]
    pub const fn is_monospace(self) -> bool {
        !matches!(
            self,
            Self::Geist
                | Self::IbmPlexSans
                | Self::Inter
                | Self::SourceSans3
                | Self::AtkinsonHyperlegibleNext
                | Self::GoogleSans
                | Self::GoogleSansFlex
        )
    }

    /// The monospace font code editors use while this font is selected.
    #[must_use]
    pub const fn code_font(self) -> Self {
        match self {
            Self::Geist => Self::GeistMono,
            Self::IbmPlexSans => Self::IbmPlexMono,
            Self::GoogleSans | Self::GoogleSansFlex => Self::GoogleSansCode,
            Self::Inter | Self::SourceSans3 | Self::AtkinsonHyperlegibleNext => Self::SourceCodePro,
            other => other,
        }
    }

    /// Bundled font file name inside `apps/zoidcraft/assets/fonts/` (`None` for the system font).
    #[must_use]
    #[cfg(target_arch = "wasm32")]
    pub const fn file_name(self) -> Option<&'static str> {
        Some(match self {
            Self::SourceCodePro => "SourceCodePro-Regular.ttf",
            Self::GeistMono => "GeistMono-Regular.ttf",
            Self::Geist => "Geist-Regular.ttf",
            Self::JetBrainsMono => "JetBrainsMono-Regular.ttf",
            Self::IbmPlexMono => "IBMPlexMono-Regular.ttf",
            Self::IbmPlexSans => "IBMPlexSans-Regular.ttf",
            Self::CascadiaMono => "CascadiaMono-Regular.ttf",
            Self::FiraCode => "FiraCode-Regular.ttf",
            Self::PaperMono => "PaperMono-Regular.ttf",
            Self::OpenMono => "OpenMono-Regular.ttf",
            Self::Inter => "Inter-Regular.ttf",
            Self::SourceSans3 => "SourceSans3-Regular.ttf",
            Self::AtkinsonHyperlegibleNext => "AtkinsonHyperlegibleNext-Regular.ttf",
            Self::GoogleSans => "GoogleSans-Regular.ttf",
            Self::GoogleSansFlex => "GoogleSansFlex-Regular.ttf",
            Self::GoogleSansCode => "GoogleSansCode-Variable.ttf",
            Self::CommitMono => "CommitMono-400-Regular.otf",
            Self::SystemMonospace => return None,
        })
    }
}

// ---------------------------------------------------------------------------
// Font bytes
// ---------------------------------------------------------------------------

/// Adobe Source Code Pro Regular (SIL OFL 1.1). Always embedded; it is the fallback face.
const SOURCE_CODE_PRO_TTF: &[u8] = include_bytes!("../../assets/fonts/SourceCodePro-Regular.ttf");
/// Geist Mono Regular (SIL OFL 1.1). Always embedded (the previous second choice).
const GEIST_MONO_TTF: &[u8] = include_bytes!("../../assets/fonts/GeistMono-Regular.ttf");

macro_rules! bundled_fonts {
    ($($choice:ident => $file:literal),* $(,)?) => {
        #[cfg(not(target_arch = "wasm32"))]
        fn bundled_bytes(choice: EditorFontChoice) -> Option<&'static [u8]> {
            match choice {
                EditorFontChoice::SourceCodePro => Some(SOURCE_CODE_PRO_TTF),
                EditorFontChoice::GeistMono => Some(GEIST_MONO_TTF),
                $(EditorFontChoice::$choice => Some(include_bytes!(concat!("../../assets/fonts/", $file)).as_slice()),)*
                EditorFontChoice::SystemMonospace => None,
            }
        }
    };
}

bundled_fonts! {
    Geist => "Geist-Regular.ttf",
    JetBrainsMono => "JetBrainsMono-Regular.ttf",
    IbmPlexMono => "IBMPlexMono-Regular.ttf",
    IbmPlexSans => "IBMPlexSans-Regular.ttf",
    CascadiaMono => "CascadiaMono-Regular.ttf",
    FiraCode => "FiraCode-Regular.ttf",
    PaperMono => "PaperMono-Regular.ttf",
    OpenMono => "OpenMono-Regular.ttf",
    Inter => "Inter-Regular.ttf",
    SourceSans3 => "SourceSans3-Regular.ttf",
    AtkinsonHyperlegibleNext => "AtkinsonHyperlegibleNext-Regular.ttf",
    GoogleSans => "GoogleSans-Regular.ttf",
    GoogleSansFlex => "GoogleSansFlex-Regular.ttf",
    GoogleSansCode => "GoogleSansCode-Variable.ttf",
    CommitMono => "CommitMono-400-Regular.otf",
}

/// Operating system monospace fonts probed for "System monospace".
#[cfg(not(target_arch = "wasm32"))]
const SYSTEM_MONOSPACE_PATHS: &[&str] = &[
    // macOS
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/Menlo.ttc",
    // Windows
    r"C:\Windows\Fonts\CascadiaMono.ttf",
    r"C:\Windows\Fonts\consola.ttf",
    // Linux
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/liberation-mono/LiberationMono-Regular.ttf",
];

#[cfg(not(target_arch = "wasm32"))]
fn system_monospace_font() -> Option<Arc<FontData>> {
    static CACHED: std::sync::OnceLock<Option<Arc<FontData>>> = std::sync::OnceLock::new();
    CACHED
        .get_or_init(|| {
            SYSTEM_MONOSPACE_PATHS.iter().find_map(|path| {
                let bytes = std::fs::read(path).ok().filter(|bytes| !bytes.is_empty())?;
                Some(Arc::new(FontData::from_owned(bytes)))
            })
        })
        .clone()
}

/// Returns the font data for `choice` when it is available right now.
#[cfg(not(target_arch = "wasm32"))]
fn font_data(choice: EditorFontChoice) -> Option<Arc<FontData>> {
    match choice {
        EditorFontChoice::SystemMonospace => system_monospace_font(),
        other => bundled_bytes(other).map(|bytes| Arc::new(FontData::from_static(bytes))),
    }
}

#[cfg(target_arch = "wasm32")]
fn font_data(choice: EditorFontChoice) -> Option<Arc<FontData>> {
    match choice {
        EditorFontChoice::SourceCodePro => {
            Some(Arc::new(FontData::from_static(SOURCE_CODE_PRO_TTF)))
        }
        EditorFontChoice::GeistMono => Some(Arc::new(FontData::from_static(GEIST_MONO_TTF))),
        // Browsers give pages no access to installed font files.
        EditorFontChoice::SystemMonospace => None,
        other => web::loaded(other),
    }
}

/// Whether `choice` can be drawn now. On the web this starts a download for fonts that have
/// not been fetched yet and returns `false` until it finishes.
#[must_use]
pub fn is_font_available(ctx: &egui::Context, choice: EditorFontChoice) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        if font_data(choice).is_none() {
            web::request(ctx, choice);
            return false;
        }
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = ctx;
        font_data(choice).is_some()
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};

    use egui::FontData;
    use js_sys::{Function, Promise, Reflect, Uint8Array};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    use super::EditorFontChoice;

    #[derive(Default)]
    struct Store {
        loaded: HashMap<EditorFontChoice, Arc<FontData>>,
        requested: HashSet<EditorFontChoice>,
    }

    static STORE: Mutex<Option<Store>> = Mutex::new(None);

    fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
        let mut guard = STORE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(guard.get_or_insert_with(Store::default))
    }

    pub(super) fn loaded(choice: EditorFontChoice) -> Option<Arc<FontData>> {
        with_store(|store| store.loaded.get(&choice).cloned())
    }

    pub(super) fn request(ctx: &egui::Context, choice: EditorFontChoice) {
        let Some(file) = choice.file_name() else {
            return;
        };
        if !with_store(|store| store.requested.insert(choice)) {
            return;
        }
        let ctx = ctx.clone();
        spawn_local(async move {
            match fetch_bytes(&format!("fonts/{file}")).await {
                Ok(bytes) if !bytes.is_empty() => {
                    with_store(|store| {
                        store
                            .loaded
                            .insert(choice, Arc::new(FontData::from_owned(bytes)));
                    });
                    ctx.request_repaint();
                }
                Ok(_) => tracing::warn!(font = file, "downloaded editor font is empty"),
                Err(err) => tracing::warn!(font = file, "could not download editor font: {err}"),
            }
        });
    }

    async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
        let describe = |value: JsValue| format!("{value:?}");
        let global = js_sys::global();
        let fetch = Reflect::get(&global, &"fetch".into())
            .map_err(describe)?
            .dyn_into::<Function>()
            .map_err(describe)?;
        let response = JsFuture::from(Promise::resolve(
            &fetch.call1(&global, &url.into()).map_err(describe)?,
        ))
        .await
        .map_err(describe)?;
        let ok = Reflect::get(&response, &"ok".into())
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if !ok {
            let status = Reflect::get(&response, &"status".into())
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            return Err(format!("HTTP {status}"));
        }
        let array_buffer = Reflect::get(&response, &"arrayBuffer".into())
            .map_err(describe)?
            .dyn_into::<Function>()
            .map_err(describe)?
            .call0(&response)
            .map_err(describe)?;
        let buffer = JsFuture::from(Promise::resolve(&array_buffer))
            .await
            .map_err(describe)?;
        Ok(Uint8Array::new(&buffer).to_vec())
    }
}

// ---------------------------------------------------------------------------
// System CJK fallback
// ---------------------------------------------------------------------------

/// Standard OS CJK fallback font candidates probed once at startup so Japanese/Chinese/Korean
/// text renders in egui controls without tofu boxes.
#[cfg(not(target_arch = "wasm32"))]
const SYSTEM_CJK_FALLBACK_PATHS: &[&str] = &[
    // macOS
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    // Windows
    r"C:\Windows\Fonts\YuGothR.ttc",
    r"C:\Windows\Fonts\meiryo.ttc",
    r"C:\Windows\Fonts\msgothic.ttc",
    // Linux
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
];

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn load_system_cjk_fallback_font() -> Option<Arc<FontData>> {
    static CACHED: std::sync::OnceLock<Option<Arc<FontData>>> = std::sync::OnceLock::new();
    CACHED
        .get_or_init(|| {
            SYSTEM_CJK_FALLBACK_PATHS.iter().find_map(|path| {
                let bytes = std::fs::read(path).ok().filter(|bytes| !bytes.is_empty())?;
                Some(Arc::new(FontData::from_owned(bytes)))
            })
        })
        .clone()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn load_system_cjk_fallback_font() -> Option<Arc<FontData>> {
    None
}

// ---------------------------------------------------------------------------
// Applying fonts
// ---------------------------------------------------------------------------

/// What [`apply_editor_font`] last installed: the selection and whether the UI and code faces
/// were available. A web download that finishes changes the flags, so the fonts are rebuilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppliedFonts {
    choice: EditorFontChoice,
    ui_ready: bool,
    code_ready: bool,
}

fn applied_fonts_id() -> egui::Id {
    egui::Id::NULL.with("cm3_active_editor_font")
}

/// Installs `font` as the editor UI typeface and its paired code typeface.
pub fn apply_editor_font(ctx: &egui::Context, font: EditorFontChoice) {
    let ui_face = font_data(font);
    let code_choice = font.code_font();
    let code_face = if code_choice == font {
        ui_face.clone()
    } else {
        font_data(code_choice)
    };
    if ui_face.is_none() {
        let _ = is_font_available(ctx, font);
    }
    if code_face.is_none() && code_choice != font {
        let _ = is_font_available(ctx, code_choice);
    }

    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        FALLBACK_FONT_KEY.to_owned(),
        Arc::new(FontData::from_static(SOURCE_CODE_PRO_TTF)),
    );
    let ui_key = ui_face.as_ref().map_or(FALLBACK_FONT_KEY, |data| {
        fonts.font_data.insert(UI_FONT_KEY.to_owned(), data.clone());
        UI_FONT_KEY
    });
    let code_key = code_face.as_ref().map_or(FALLBACK_FONT_KEY, |data| {
        fonts
            .font_data
            .insert(CODE_FONT_KEY.to_owned(), data.clone());
        CODE_FONT_KEY
    });
    let cjk = load_system_cjk_fallback_font();
    if let Some(cjk_font) = &cjk {
        fonts
            .font_data
            .insert(CJK_FONT_KEY.to_owned(), cjk_font.clone());
    }

    let egui_monospace = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let family_list = |primary: &str| {
        let mut list = vec![primary.to_owned()];
        if primary != FALLBACK_FONT_KEY {
            list.push(FALLBACK_FONT_KEY.to_owned());
        }
        list.extend(egui_monospace.iter().cloned());
        if cjk.is_some() {
            list.push(CJK_FONT_KEY.to_owned());
        }
        list
    };
    let ui_list = family_list(ui_key);
    fonts
        .families
        .insert(FontFamily::Monospace, ui_list.clone());
    fonts.families.insert(FontFamily::Proportional, ui_list);
    fonts
        .families
        .insert(FontFamily::Name(CODE_FAMILY.into()), family_list(code_key));

    ctx.set_fonts(fonts);
    let applied = AppliedFonts {
        choice: font,
        ui_ready: ui_face.is_some(),
        code_ready: code_face.is_some(),
    };
    ctx.data_mut(|d| {
        d.insert_temp(applied_fonts_id(), applied);
        d.insert_temp(egui::Id::NULL.with("cm3_editor_font_choice"), font);
    });
}

/// Re-applies the fonts when the selection changed or a pending web download finished.
pub fn sync_editor_font(ctx: &egui::Context, font: EditorFontChoice) {
    let applied = ctx.data(|d| d.get_temp::<AppliedFonts>(applied_fonts_id()));
    let wanted = AppliedFonts {
        choice: font,
        ui_ready: font_data(font).is_some(),
        code_ready: font_data(font.code_font()).is_some(),
    };
    if applied != Some(wanted) {
        apply_editor_font(ctx, font);
    }
}

/// Installs the default editor fonts (Source Code Pro).
pub fn install_cm3_fonts(ctx: &egui::Context) {
    apply_editor_font(ctx, EditorFontChoice::SourceCodePro);
}

/// Returns a code-editor [`FontId`] at `size` (monospace even when the UI font is sans-serif).
#[must_use]
pub fn font_code(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(CODE_FAMILY.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_has_a_unique_key_and_round_trips() {
        let mut keys = std::collections::BTreeSet::new();
        for font in EditorFontChoice::ALL {
            assert!(keys.insert(font.key()), "duplicate key {}", font.key());
            assert_eq!(EditorFontChoice::from_saved(font.key()), Some(font));
            assert_eq!(EditorFontChoice::from_saved(font.label()), Some(font));
        }
        assert_eq!(EditorFontChoice::from_saved("nope"), None);
    }

    #[test]
    fn code_fonts_are_always_monospace() {
        for font in EditorFontChoice::ALL {
            assert!(
                font.code_font().is_monospace(),
                "{} pairs with a proportional code font",
                font.label()
            );
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn every_bundled_font_parses_and_lays_out_latin_text() {
        for font in EditorFontChoice::ALL {
            if font == EditorFontChoice::SystemMonospace {
                continue;
            }
            let bytes = bundled_bytes(font).expect("bundled font bytes");
            let face = ttf_parser::Face::parse(bytes, 0)
                .unwrap_or_else(|err| panic!("{} does not parse: {err}", font.label()));
            for ch in "AaZz09…×→"
                .chars()
                .filter(|ch| *ch != '→' || font.is_monospace())
            {
                assert!(
                    face.glyph_index(ch).is_some(),
                    "{} has no glyph for {ch:?}",
                    font.label()
                );
            }

            let ctx = egui::Context::default();
            apply_editor_font(&ctx, font);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let galley = ui.painter().layout_no_wrap(
                    "Editor font 123".to_owned(),
                    FontId::monospace(16.0),
                    egui::Color32::WHITE,
                );
                assert!(
                    galley.size().x > 20.0,
                    "{} laid out empty text",
                    font.label()
                );
                let code = ui.painter().layout_no_wrap(
                    "uv.x * 2.0".to_owned(),
                    font_code(16.0),
                    egui::Color32::WHITE,
                );
                assert!(code.size().x > 20.0);
            });
            output.textures_delta.clear();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn sync_editor_font_reapplies_only_on_change() {
        let ctx = egui::Context::default();
        apply_editor_font(&ctx, EditorFontChoice::Inter);
        let before = ctx.data(|d| d.get_temp::<AppliedFonts>(applied_fonts_id()));
        sync_editor_font(&ctx, EditorFontChoice::Inter);
        assert_eq!(
            ctx.data(|d| d.get_temp::<AppliedFonts>(applied_fonts_id())),
            before
        );
        sync_editor_font(&ctx, EditorFontChoice::GoogleSans);
        assert_eq!(
            ctx.data(|d| d.get_temp::<AppliedFonts>(applied_fonts_id()))
                .map(|applied| applied.choice),
            Some(EditorFontChoice::GoogleSans)
        );
    }
}

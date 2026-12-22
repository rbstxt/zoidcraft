//! Zoidium-style Theme Editor floating window: named "My themes", main color, advanced
//! per-slot overrides, clip colors by layer type, Zoidium theme file import/export, and an
//! undo/redo history with "Revert" to the session start.

use super::plugins_settings::show_theme_color_picker;
use super::*;
use crate::ui::theme::ThemeSnapshot;
use crate::ui::theme_library::{
    BUILTIN_CLIP_TYPES, SLOT_COUNT, SLOT_LABELS, SLOT_SHORT_LABELS, UserTheme, clip_type_key,
    clip_type_label, palette_slot, selected_clip_color,
};

/// Floating window id of the Theme Editor.
pub const THEME_EDITOR_WINDOW_ID: &str = "theme_editor";

/// Edits of the same control closer together than this are merged into one undo step.
const COALESCE_SECONDS: f64 = 0.8;
/// Maximum undo depth.
const MAX_HISTORY: usize = 100;

/// Theme Editor window state (kept in [`PanelsState`]).
#[derive(Debug, Clone, Default)]
pub struct ThemeEditorState {
    /// Set to open (or focus) the window on the next frame.
    pub open_requested: bool,
    undo: Vec<ThemeSnapshot>,
    redo: Vec<ThemeSnapshot>,
    /// Theme state when the editor was first opened this session ("Revert").
    session_start: Option<ThemeSnapshot>,
    last_edit_key: Option<String>,
    last_edit_time: f64,
    status: Option<(String, bool)>,
    rename_buf: Option<String>,
    confirm_delete: bool,
}

impl ThemeEditorState {
    /// Requests the window to open.
    pub fn open(&mut self) {
        self.open_requested = true;
    }

    /// Sets the status line (`error` shows it in the danger color).
    pub fn set_status(&mut self, message: impl Into<String>, error: bool) {
        self.status = Some((message.into(), error));
    }

    /// Records `before` as an undo step for an edit identified by `key` at time `now`.
    fn record(&mut self, before: ThemeSnapshot, key: &str, now: f64) {
        let coalesce = self.last_edit_key.as_deref() == Some(key)
            && now - self.last_edit_time < COALESCE_SECONDS
            && !self.undo.is_empty();
        if !coalesce {
            self.undo.push(before);
            if self.undo.len() > MAX_HISTORY {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit_key = Some(key.to_owned());
        self.last_edit_time = now;
    }

    /// Records a discrete (never coalesced) edit.
    fn record_discrete(&mut self, before: ThemeSnapshot) {
        self.undo.push(before);
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_edit_key = None;
    }

    /// Undoes the last theme edit. Returns `true` when something changed.
    pub fn undo(&mut self, theme: &mut Cm3Theme) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(theme.snapshot());
        theme.restore(&prev);
        self.status = Some(("Undid the last theme change.".to_owned(), false));
        self.last_edit_key = None;
        self.rename_buf = None;
        self.confirm_delete = false;
        true
    }

    /// Redoes the last undone theme edit. Returns `true` when something changed.
    pub fn redo(&mut self, theme: &mut Cm3Theme) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(theme.snapshot());
        theme.restore(&next);
        self.status = Some(("Redid the theme change.".to_owned(), false));
        self.last_edit_key = None;
        self.rename_buf = None;
        self.confirm_delete = false;
        true
    }

    /// Imports a Zoidium theme file as an undoable edit and updates the status line.
    ///
    /// # Errors
    /// Returns the status message when the file is not a valid theme.
    pub fn import_text(&mut self, theme: &mut Cm3Theme, text: &str) -> Result<String, String> {
        let before = theme.snapshot();
        match theme.import_theme_file(text) {
            Ok(name) => {
                self.record_discrete(before);
                self.set_status(format!("Imported \u{201c}{name}\u{201d}."), false);
                Ok(name)
            }
            Err(err) => {
                self.set_status(err.clone(), true);
                Err(err)
            }
        }
    }
}

/// What a frame of the editor body asked for, applied after the window closure returns.
#[derive(Default)]
struct EditorRequests {
    close: bool,
}

/// Renders the Theme Editor floating window when it is open.
pub(super) fn show_theme_editor_window(
    ctx: &egui::Context,
    viewport_rect: Rect,
    session: &Session,
    theme: &mut Cm3Theme,
    state: &mut PanelsState,
    actions: &mut Vec<PanelAction>,
) {
    let screen = {
        let s = ctx.input(|i| i.viewport_rect());
        if s.width() > 100.0 && s.height() > 100.0 {
            s
        } else {
            viewport_rect
        }
    };
    let spec = FloatingWindowSpec::new(THEME_EDITOR_WINDOW_ID, "Theme Editor")
        .with_subtitle(theme.selection_name())
        .with_default_size(Vec2::new(560.0, 640.0));

    let mut editor = std::mem::take(&mut state.theme_editor);
    if editor.open_requested {
        editor.open_requested = false;
        state.floating_windows.open_or_focus(&spec, screen);
        if editor.session_start.is_none() {
            editor.session_start = Some(theme.snapshot());
        }
    }
    if !state.floating_windows.is_open(THEME_EDITOR_WINDOW_ID) {
        editor.rename_buf = None;
        editor.confirm_delete = false;
        state.theme_editor = editor;
        return;
    }
    clamp_floating_window_in_screen(&mut state.floating_windows, &spec, screen);

    let focused = state.floating_windows.focused_id.as_deref() == Some(THEME_EDITOR_WINDOW_ID);
    if focused && !ctx.egui_wants_keyboard_input() {
        let (undo, redo) = ctx.input(|i| {
            let cmd = i.modifiers.ctrl || i.modifiers.command;
            (
                cmd && !i.modifiers.shift && i.key_pressed(Key::Z),
                cmd && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z))),
            )
        });
        if redo {
            editor.redo(theme);
        } else if undo {
            editor.undo(theme);
        }
    }

    let doc = session.document();
    let doc_kinds: BTreeSet<String> = doc
        .video_tracks
        .iter()
        .flat_map(|track| track.clips.iter())
        .map(|clip| clip_type_key(&clip.kind))
        .chain(
            doc.audio_tracks
                .iter()
                .any(|track| !track.clips.is_empty())
                .then(|| "audio".to_owned()),
        )
        .collect();
    let now = ctx.input(|i| i.time);
    let before = theme.snapshot();
    let mut edit_key: Option<&'static str> = None;
    let mut discrete = false;
    let mut requests = EditorRequests::default();

    let ev = cm3_floating_window(
        ctx,
        &mut state.floating_windows,
        &spec,
        screen,
        &theme.clone(),
        |ui| {
            ScrollArea::vertical()
                .id_salt("theme_editor_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    show_header_rows(ui, theme, &mut editor, actions, &mut discrete);
                    ui.add_space(2.0);
                    show_color_rows(
                        ui,
                        viewport_rect,
                        theme,
                        &doc_kinds,
                        &mut edit_key,
                        &mut discrete,
                    );
                    ui.add_space(6.0);
                    show_footer(ui, theme, &mut editor, &mut discrete, &mut requests);
                });
        },
    );

    let after = theme.snapshot();
    if after != before {
        if discrete {
            editor.record_discrete(before);
        } else {
            editor.record(before, edit_key.unwrap_or("edit"), now);
        }
    }
    if ev.closed || requests.close {
        state.floating_windows.close(THEME_EDITOR_WINDOW_ID);
        editor.rename_buf = None;
        editor.confirm_delete = false;
    }
    state.theme_editor = editor;
}

fn small_label(ui: &mut Ui, text: &str, theme: &Cm3Theme, color: Color32) {
    ui.label(
        egui::RichText::new(text)
            .font(theme.font(FONT_SMALL))
            .color(color),
    );
}

/// Left-aligned, truncated row label of a fixed width.
fn row_label(ui: &mut Ui, text: &str, width: f32, color: Color32, theme: &Cm3Theme) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .font(theme.font(FONT_SMALL))
                        .color(color),
                )
                .truncate(),
            );
        },
    );
}

fn section_title(ui: &mut Ui, text: &str, theme: &Cm3Theme) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(text)
            .font(theme.font(FONT_BANNER))
            .color(TEXT_FAINT),
    );
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, BORDER_PANEL);
}

fn button(ui: &mut Ui, label: &str, theme: &Cm3Theme) -> bool {
    cm3_prop_button(ui, label, ButtonVariant::Normal, false, theme).clicked()
}

/// Theme picker, Duplicate / Rename / Delete, Import / Export / clipboard, undo / redo, status.
fn show_header_rows(
    ui: &mut Ui,
    theme: &mut Cm3Theme,
    editor: &mut ThemeEditorState,
    actions: &mut Vec<PanelAction>,
    discrete: &mut bool,
) {
    let style_theme = theme.clone();
    ui.horizontal(|ui| {
        small_label(ui, "Theme", &style_theme, TEXT_PRIMARY);
        egui::ComboBox::from_id_salt("theme_editor_select")
            .selected_text(
                egui::RichText::new(theme.selection_name()).font(style_theme.font(FONT_SMALL)),
            )
            .width(ui.available_width().min(260.0))
            .height(420.0)
            .show_ui(ui, |ui| {
                small_label(ui, "Built-in", &style_theme, TEXT_FAINT);
                for profile in ThemeProfileChoice::ALL {
                    let selected = theme.selected_user_theme.is_none() && theme.profile == profile;
                    if ui.selectable_label(selected, profile.label()).clicked() && !selected {
                        theme.set_profile(profile);
                        *discrete = true;
                    }
                }
                if !theme.user_themes.is_empty() {
                    ui.separator();
                    small_label(ui, "My themes", &style_theme, TEXT_FAINT);
                    let entries: Vec<(String, String)> = theme
                        .user_themes
                        .iter()
                        .map(|t| (t.id.clone(), t.name.clone()))
                        .collect();
                    for (id, name) in entries {
                        let selected = theme.selected_user_theme.as_deref() == Some(id.as_str());
                        if ui.selectable_label(selected, name).clicked() && !selected {
                            theme.select_user_theme(&id);
                            *discrete = true;
                        }
                    }
                }
            });
    });

    let is_user = theme.selected_user().is_some();
    if let Some(buf) = editor.rename_buf.as_mut() {
        let mut commit = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            small_label(ui, "Name", &style_theme, TEXT_PRIMARY);
            let resp = ui.add(
                TextEdit::singleline(buf)
                    .char_limit(crate::ui::theme_library::MAX_THEME_NAME_CHARS)
                    .font(style_theme.font(FONT_SMALL))
                    .desired_width(220.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                commit = true;
            }
            if button(ui, "Save", &style_theme) {
                commit = true;
            }
            if button(ui, "Cancel", &style_theme) {
                cancel = true;
            }
        });
        if commit {
            let name = buf.clone();
            if theme.rename_selected(&name) {
                *discrete = true;
                editor.rename_buf = None;
            } else {
                editor.set_status("Enter a theme name.", true);
            }
        } else if cancel {
            editor.rename_buf = None;
        }
    } else if editor.confirm_delete {
        ui.horizontal(|ui| {
            small_label(
                ui,
                &format!("Delete \u{201c}{}\u{201d}?", theme.selection_name()),
                &style_theme,
                DANGER_TEXT,
            );
            if cm3_prop_button(ui, "Delete", ButtonVariant::Danger, false, &style_theme).clicked() {
                let name = theme.selection_name();
                if theme.delete_selected() {
                    *discrete = true;
                    editor.set_status(format!("Deleted \u{201c}{name}\u{201d}."), false);
                }
                editor.confirm_delete = false;
            }
            if button(ui, "Cancel", &style_theme) {
                editor.confirm_delete = false;
            }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Duplicate", &style_theme) {
                theme.duplicate_selected();
                *discrete = true;
                editor.set_status(
                    format!("Created \u{201c}{}\u{201d}.", theme.selection_name()),
                    false,
                );
            }
            ui.add_enabled_ui(is_user, |ui| {
                if button(ui, "Rename", &style_theme) {
                    editor.rename_buf = Some(theme.selection_name());
                }
                if button(ui, "Delete", &style_theme) {
                    editor.confirm_delete = true;
                }
            });
        });
    }

    ui.horizontal_wrapped(|ui| {
        if button(ui, "Import\u{2026}", &style_theme) {
            actions.push(PanelAction::ImportThemeFile);
        }
        if button(ui, "Export\u{2026}", &style_theme) {
            let (file_name, json) = theme.export_theme_file();
            actions.push(PanelAction::ExportThemeFile { file_name, json });
        }
        if button(ui, "Copy JSON", &style_theme) {
            let (_, json) = theme.export_theme_file();
            write_system_clipboard(ui.ctx(), &json);
            editor.set_status("Copied theme JSON to the clipboard.", false);
        }
        if button(ui, "Paste JSON", &style_theme) {
            match read_system_clipboard() {
                Some(text) => {
                    let _ = editor.import_text(theme, &text);
                }
                None => editor.set_status("The clipboard has no text.", true),
            }
        }
    });

    let (text, color) = match &editor.status {
        Some((msg, true)) => (msg.clone(), DANGER_TEXT),
        Some((msg, false)) => (msg.clone(), TEXT_MUTED),
        None if is_user => ("Changes are saved automatically.".to_owned(), TEXT_FAINT),
        None => (
            "Built-in theme \u{2014} editing a color creates a copy in My themes.".to_owned(),
            TEXT_FAINT,
        ),
    };
    // Status line with the undo / redo buttons on the right.
    ui.horizontal(|ui| {
        let can_redo = !editor.redo.is_empty();
        let can_undo = !editor.undo.is_empty();
        let mut undo = false;
        let mut redo = false;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            redo = ui
                .add_enabled_ui(can_redo, |ui| button(ui, "Redo", &style_theme))
                .inner;
            undo = ui
                .add_enabled_ui(can_undo, |ui| button(ui, "Undo", &style_theme))
                .inner;
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(text)
                            .font(style_theme.font(FONT_SMALL))
                            .color(color),
                    )
                    .truncate(),
                );
            });
        });
        if redo {
            editor.redo(theme);
        } else if undo {
            editor.undo(theme);
        }
    });
}

/// Main color, preview, advanced slot overrides, and clip colors by layer type.
fn show_color_rows(
    ui: &mut Ui,
    viewport_rect: Rect,
    theme: &mut Cm3Theme,
    doc_kinds: &BTreeSet<String>,
    edit_key: &mut Option<&'static str>,
    discrete: &mut bool,
) {
    let view: UserTheme = theme.selected_user().cloned().unwrap_or_else(|| {
        UserTheme::from_palette(String::new(), String::new(), &theme.builtin_palette())
    });
    let style_theme = theme.clone();
    let label_w = 150.0;

    section_title(ui, "MAIN COLOR", &style_theme);
    ui.horizontal(|ui| {
        row_label(ui, "Main color", label_w, TEXT_PRIMARY, &style_theme);
        let mut main = view.main;
        if show_theme_color_picker(
            ui,
            Id::unique("theme_editor_main"),
            &mut main,
            viewport_rect,
            &style_theme,
        ) {
            theme.edit_user_theme(|t| t.main = main);
            *edit_key = Some("main");
        }
    });

    // Preview swatches for the five derived slots.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = ((ui.available_width() - 16.0) / SLOT_COUNT as f32).clamp(48.0, 100.0);
        for slot in 0..SLOT_COUNT {
            let color = rgb_to_color32(palette_slot(&theme.palette, slot));
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
            let swatch = Rect::from_min_size(rect.min, Vec2::new(w, 18.0));
            ui.painter().rect_filled(swatch, CornerRadius::ZERO, color);
            ui.painter().rect_stroke(
                swatch,
                CornerRadius::ZERO,
                Stroke::new(1.0, BORDER_CONTROL),
                StrokeKind::Inside,
            );
            ui.painter().text(
                Pos2::new(rect.center().x, rect.bottom() - 7.0),
                Align2::CENTER_CENTER,
                SLOT_SHORT_LABELS[slot],
                style_theme.font(FONT_BADGE),
                TEXT_MUTED,
            );
            resp.on_hover_text(SLOT_LABELS[slot]);
        }
    });

    section_title(ui, "ADVANCED", &style_theme);
    for slot in 0..SLOT_COUNT {
        let custom = view.overrides[slot].is_some();
        ui.horizontal(|ui| {
            row_label(ui, SLOT_LABELS[slot], label_w, TEXT_PRIMARY, &style_theme);
            let mut rgb = palette_slot(&theme.palette, slot);
            if show_theme_color_picker(
                ui,
                Id::unique(("theme_editor_slot", slot)),
                &mut rgb,
                viewport_rect,
                &style_theme,
            ) {
                theme.edit_user_theme(|t| t.overrides[slot] = Some(rgb));
                *edit_key = Some(SLOT_KEYS_STATIC[slot]);
            }
            let mode = if custom { "Custom" } else { "Auto" };
            small_label(
                ui,
                mode,
                &style_theme,
                if custom {
                    style_theme.value()
                } else {
                    TEXT_FAINT
                },
            );
            if custom && button(ui, "Reset", &style_theme) {
                theme.edit_user_theme(|t| t.overrides[slot] = None);
                *discrete = true;
            }
        });
    }
    ui.horizontal(|ui| {
        let any_custom = view.overrides.iter().any(Option::is_some);
        ui.add_enabled_ui(any_custom, |ui| {
            if button(ui, "Reset all to Auto", &style_theme) {
                theme.edit_user_theme(|t| t.overrides = [None; SLOT_COUNT]);
                *discrete = true;
            }
        });
    });

    section_title(ui, "CLIP COLORS BY LAYER TYPE", &style_theme);
    small_label(
        ui,
        "Timeline clips of each layer type use this color instead of the clip color.",
        &style_theme,
        TEXT_FAINT,
    );
    let mut keys: Vec<String> = BUILTIN_CLIP_TYPES
        .iter()
        .map(|(key, _)| (*key).to_owned())
        .collect();
    for key in doc_kinds.iter().chain(view.clips.keys()) {
        if !keys.contains(key) {
            keys.push(key.clone());
        }
    }
    let default_clip = theme.palette.clip;
    for key in keys {
        let current = view.clips.get(&key).copied();
        let used = doc_kinds.contains(&key);
        ui.horizontal(|ui| {
            let label = clip_type_label(&key);
            row_label(
                ui,
                &label,
                label_w,
                if used { TEXT_BRIGHT } else { TEXT_PRIMARY },
                &style_theme,
            );
            let mut rgb = current.unwrap_or(default_clip);
            if show_theme_color_picker(
                ui,
                Id::unique(("theme_editor_clip", key.as_str())),
                &mut rgb,
                viewport_rect,
                &style_theme,
            ) {
                let k = key.clone();
                theme.edit_user_theme(|t| {
                    t.clips.insert(k, rgb);
                });
                *edit_key = Some("clip");
            }
            // Selected-state preview.
            let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                rgb_to_color32(match current {
                    Some(c) => selected_clip_color(c),
                    None => theme.palette.clip_selected,
                }),
            );
            if current.is_some() {
                if button(ui, "Reset", &style_theme) {
                    let k = key.clone();
                    theme.edit_user_theme(|t| {
                        t.clips.remove(&k);
                    });
                    *discrete = true;
                }
            } else {
                small_label(ui, "Default", &style_theme, TEXT_FAINT);
            }
        });
    }
    ui.add_enabled_ui(!view.clips.is_empty(), |ui| {
        if button(ui, "Reset all clip colors", &style_theme) {
            theme.edit_user_theme(|t| t.clips.clear());
            *discrete = true;
        }
    });
}

/// Static per-slot undo coalescing keys.
const SLOT_KEYS_STATIC: [&str; SLOT_COUNT] = [
    "slot:focus",
    "slot:link",
    "slot:clip",
    "slot:clipSelected",
    "slot:clipSelection",
];

fn show_footer(
    ui: &mut Ui,
    theme: &mut Cm3Theme,
    editor: &mut ThemeEditorState,
    discrete: &mut bool,
    requests: &mut EditorRequests,
) {
    let style_theme = theme.clone();
    ui.horizontal(|ui| {
        let can_revert = editor
            .session_start
            .as_ref()
            .is_some_and(|start| *start != theme.snapshot());
        ui.add_enabled_ui(can_revert, |ui| {
            if button(ui, "Revert", &style_theme)
                && let Some(start) = editor.session_start.clone()
            {
                theme.restore(&start);
                *discrete = true;
                editor.set_status("Reverted to the theme at session start.", false);
            }
        })
        .response
        .on_hover_text("Restore the themes as they were when the editor was first opened");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if cm3_prop_button(ui, "Done", ButtonVariant::Primary, false, &style_theme).clicked() {
                requests.close = true;
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_coalescing() {
        let mut theme = Cm3Theme::default();
        let mut editor = ThemeEditorState::default();

        let before = theme.snapshot();
        theme.edit_user_theme(|t| t.main = Rgb::new(1.0, 0.0, 0.0));
        editor.record(before, "main", 0.0);
        let before = theme.snapshot();
        theme.edit_user_theme(|t| t.main = Rgb::new(0.0, 1.0, 0.0));
        editor.record(before, "main", 0.3);
        assert_eq!(
            editor.undo.len(),
            1,
            "edits of one control within 0.8s coalesce"
        );

        let before = theme.snapshot();
        theme.edit_user_theme(|t| t.overrides[0] = Some(Rgb::new(0.0, 0.0, 1.0)));
        editor.record(before, "slot:focus", 0.4);
        assert_eq!(editor.undo.len(), 2);

        assert!(editor.undo(&mut theme));
        assert!(
            theme
                .selected_user()
                .is_some_and(|t| t.overrides[0].is_none())
        );
        assert!(editor.undo(&mut theme));
        assert!(
            theme.user_themes.is_empty(),
            "first undo step removes the copy"
        );
        assert!(!editor.undo(&mut theme));
        assert!(editor.redo(&mut theme));
        assert_eq!(theme.user_themes.len(), 1);
        assert_eq!(
            theme.selected_user().map(|t| t.main),
            Some(Rgb::new(0.0, 1.0, 0.0))
        );
    }

    #[test]
    fn import_text_is_undoable_and_reports_errors() {
        let mut theme = Cm3Theme::default();
        let mut editor = ThemeEditorState::default();
        assert!(editor.import_text(&mut theme, "not json").is_err());
        assert!(editor.status.as_ref().is_some_and(|(_, error)| *error));
        assert!(editor.undo.is_empty());

        let file = r##"{"version":1,"theme":{"id":"user:x","name":"Imported","main":"#335577","overrides":{},"clips":{}}}"##;
        assert_eq!(
            editor.import_text(&mut theme, file).as_deref(),
            Ok("Imported")
        );
        assert_eq!(theme.selection_name(), "Imported");
        assert!(editor.undo(&mut theme));
        assert!(theme.user_themes.is_empty());
    }
}

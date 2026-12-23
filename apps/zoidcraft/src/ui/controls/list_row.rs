//! Shared fixed-height object/tree list rows.
//!
//! The row owns presentation and pointer plumbing only: callers keep their document model,
//! apply selection in visible order, and turn [`ListRowOutcome`] events into session commands.

use std::borrow::Cow;
use std::sync::Arc;

use egui::{
    Button, Color32, CornerRadius, CursorIcon, Id, Key, Pos2, Rect, Response, Role, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, WidgetInfo,
};

use crate::ui::theme::{
    BG_HOVER, BORDER_ROW_SOFT, Cm3Icon, Cm3Theme, FONT_COMPACT, FONT_SMALL, TEXT_BRIGHT,
    TEXT_DISABLED, TEXT_MUTED, TEXT_PRIMARY, color32_with_alpha, paint_cm3_icon,
};

/// Every object-list row has the same height so action columns and drag targets line up.
pub const LIST_ROW_HEIGHT: f32 = 24.0;
/// Fixed horizontal pitch of each right-aligned action column.
pub const LIST_ACTION_COLUMN_WIDTH: f32 = 21.0;
/// Fixed inset between the row edge and the outermost action column.
pub const LIST_ROW_RIGHT_MARGIN: f32 = 3.0;
/// Icon size inside a row or borderless icon button.
pub const LIST_ROW_ICON_SIZE: f32 = 17.0;

/// Returns the left edge of a right-aligned action column. `column_index` is zero-based
/// in left-to-right action order.
#[must_use]
pub fn list_action_column_x(row_rect: Rect, column_count: usize, column_index: usize) -> f32 {
    row_rect.right()
        - LIST_ROW_RIGHT_MARGIN
        - LIST_ACTION_COLUMN_WIDTH * (column_count - column_index) as f32
}

/// Drop position for a drag-reordered row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListDropMode {
    Before,
    After,
    Inside,
}

/// Drag payload shared by every converted list. `list_id` prevents dropping between panels.
#[derive(Debug, Clone)]
pub struct ListRowDragPayload {
    pub list_id: Id,
    pub item_id: String,
}

/// Completed drop reported by [`ListRow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRowDrop {
    pub source_id: String,
    pub target_id: String,
    pub mode: ListDropMode,
}

/// How the pointer modified an ordinary row click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListSelectionClick {
    pub shift: bool,
    pub ctrl_or_cmd: bool,
}

/// Inline rename transition requested by the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListRowRename {
    Start,
    Commit(String),
    Cancel,
}

/// One right-aligned fixed-column action. Keep unavailable actions in the slice with
/// `visible: false`; their column stays empty and every row keeps identical x positions.
#[derive(Debug, Clone)]
pub struct ListRowAction<'a> {
    pub id: &'a str,
    pub icon: Cm3Icon,
    pub tooltip: Cow<'a, str>,
    pub enabled: bool,
    pub visible: bool,
    pub dimmed: bool,
}

impl<'a> ListRowAction<'a> {
    pub fn new(id: &'a str, icon: Cm3Icon, tooltip: impl Into<Cow<'a, str>>) -> Self {
        Self {
            id,
            icon,
            tooltip: tooltip.into(),
            enabled: true,
            visible: true,
            dimmed: false,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

/// One worded context-menu entry. `shortcut` is shown as shortcut text, not as an icon.
#[derive(Debug, Clone)]
pub struct ListRowMenuItem<'a> {
    pub id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub shortcut: Option<Cow<'a, str>>,
    pub enabled: bool,
    pub separator_before: bool,
}

impl<'a> ListRowMenuItem<'a> {
    pub fn new(id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            enabled: true,
            separator_before: false,
        }
    }

    pub fn shortcut(mut self, shortcut: impl Into<Cow<'a, str>>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn separator_before(mut self) -> Self {
        self.separator_before = true;
        self
    }
}

/// Interaction result from one rendered [`ListRow`].
pub struct ListRowOutcome {
    pub response: Response,
    /// Left x position of every fixed action column in left-to-right order, including
    /// columns whose action is unavailable in this row. Tests use this to verify alignment.
    pub action_columns: Vec<(String, f32)>,
    pub action: Option<String>,
    pub action_drag_started: Option<String>,
    pub menu_action: Option<String>,
    pub selection_click: Option<ListSelectionClick>,
    pub rename: Option<ListRowRename>,
    pub drop: Option<ListRowDrop>,
    pub expander_clicked: bool,
}

/// Data-driven fixed-height tree/list row. The builder is intentionally independent of the
/// document type so Shape+, masks, objects, effects, Looks, and designer lists share one mechanism.
pub struct ListRow<'a> {
    id: Id,
    list_id: Id,
    item_id: &'a str,
    name: &'a str,
    depth: usize,
    selected: bool,
    enabled: bool,
    expandable: bool,
    expanded: bool,
    kind_icon: Option<Cm3Icon>,
    swatch: Option<Color32>,
    hint: Option<&'a str>,
    actions: &'a [ListRowAction<'a>],
    menu_items: &'a [ListRowMenuItem<'a>],
    rename_buffer: Option<&'a mut String>,
    rename_just_started: bool,
    draggable: bool,
    drop_inside: bool,
}

impl<'a> ListRow<'a> {
    pub fn new(id: Id, list_id: Id, item_id: &'a str, name: &'a str) -> Self {
        Self {
            id,
            list_id,
            item_id,
            name,
            depth: 0,
            selected: false,
            enabled: true,
            expandable: false,
            expanded: true,
            kind_icon: None,
            swatch: None,
            hint: None,
            actions: &[],
            menu_items: &[],
            rename_buffer: None,
            rename_just_started: false,
            draggable: true,
            drop_inside: false,
        }
    }

    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn expandable(mut self, expandable: bool, expanded: bool) -> Self {
        self.expandable = expandable;
        self.expanded = expanded;
        self
    }

    pub fn kind_icon(mut self, icon: Option<Cm3Icon>) -> Self {
        self.kind_icon = icon;
        self
    }

    pub fn swatch(mut self, swatch: Option<Color32>) -> Self {
        self.swatch = swatch;
        self
    }

    pub fn hint(mut self, hint: Option<&'a str>) -> Self {
        self.hint = hint;
        self
    }

    pub fn actions(mut self, actions: &'a [ListRowAction<'a>]) -> Self {
        self.actions = actions;
        self
    }

    pub fn menu_items(mut self, menu_items: &'a [ListRowMenuItem<'a>]) -> Self {
        self.menu_items = menu_items;
        self
    }

    pub fn renaming(mut self, buffer: Option<&'a mut String>, just_started: bool) -> Self {
        self.rename_buffer = buffer;
        self.rename_just_started = just_started;
        self
    }

    pub fn draggable(mut self, draggable: bool) -> Self {
        self.draggable = draggable;
        self
    }

    pub fn drop_inside(mut self, drop_inside: bool) -> Self {
        self.drop_inside = drop_inside;
        self
    }

    #[allow(clippy::too_many_lines)]
    pub fn show(self, ui: &mut Ui, theme: &Cm3Theme) -> ListRowOutcome {
        let row_w = ui.available_width();
        let (row_rect, row_resp) =
            ui.allocate_exact_size(Vec2::new(row_w, LIST_ROW_HEIGHT), Sense::click_and_drag());
        row_resp
            .widget_info(|| WidgetInfo::selected(Role::ListItem, true, self.selected, self.name));
        let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
        let row_resp = if let Some(hint) = self.hint {
            row_resp.on_hover_text(hint)
        } else {
            row_resp
        };

        let pointer_in_row = ui.input(|i| {
            i.pointer
                .hover_pos()
                .is_some_and(|pos| row_rect.contains(pos))
        });
        if self.selected {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::ZERO, theme.accent());
        } else if row_resp.hovered() || pointer_in_row {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::ZERO, BG_HOVER);
        }
        ui.painter().line_segment(
            [
                Pos2::new(row_rect.left(), row_rect.bottom() - 0.5),
                Pos2::new(row_rect.right(), row_rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, BORDER_ROW_SOFT),
        );

        let normal_text = if self.enabled {
            if self.selected {
                theme.contrast_fg(theme.accent())
            } else {
                TEXT_PRIMARY
            }
        } else {
            TEXT_DISABLED
        };
        let muted_text = if self.selected {
            theme.contrast_fg(theme.accent())
        } else {
            TEXT_MUTED
        };

        // Fixed columns are laid out first so the label never overlaps them. Unavailable
        // actions consume their column exactly like available actions.
        let action_count = self.actions.len();
        let mut clicked_action = None;
        let mut action_drag_started = None;
        let mut action_hovered = false;
        let mut action_columns = Vec::with_capacity(action_count);
        for (column, action) in self.actions.iter().enumerate() {
            let x = list_action_column_x(row_rect, action_count, column);
            action_columns.push((action.id.to_owned(), x));
            if !action.visible {
                continue;
            }
            let icon_rect = Rect::from_center_size(
                Pos2::new(
                    (x + LIST_ACTION_COLUMN_WIDTH * 0.5).round(),
                    row_rect.center().y,
                ),
                Vec2::splat(LIST_ROW_ICON_SIZE),
            );
            let hit_rect = Rect::from_center_size(icon_rect.center(), Vec2::splat(20.0));
            let sense = if action.enabled {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            };
            let resp = ui.interact(hit_rect, self.id.with(("action", action.id)), sense);
            resp.widget_info(|| {
                WidgetInfo::labeled(Role::Button, action.enabled, action.tooltip.as_ref())
            });
            let resp = resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(action.tooltip.as_ref());
            action_hovered |= resp.hovered();
            let mut color = if action.enabled {
                normal_text
            } else {
                TEXT_DISABLED
            };
            if action.dimmed {
                color = color32_with_alpha(color, 105);
            } else if resp.hovered() && action.enabled {
                color = TEXT_BRIGHT;
            }
            paint_cm3_icon(ui.painter(), icon_rect, action.icon, color);
            if action.enabled && resp.drag_started() {
                action_drag_started = Some(action.id.to_owned());
            }
            if action.enabled && resp.clicked() {
                clicked_action = Some(action.id.to_owned());
            }
        }

        let actions_left = row_rect.right()
            - LIST_ROW_RIGHT_MARGIN
            - LIST_ACTION_COLUMN_WIDTH * action_count as f32;
        let mut cursor_x = row_rect.left() + 4.0 + self.depth as f32 * 14.0;

        // Every row reserves the same expander column, including leaves, so kind icons align.
        let expander_rect = Rect::from_center_size(
            Pos2::new(cursor_x + 9.0, row_rect.center().y),
            Vec2::splat(18.0),
        );
        let mut expander_clicked = false;
        if self.expandable {
            let resp = ui
                .interact(expander_rect, self.id.with("expander"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(if self.expanded {
                    "Collapse group"
                } else {
                    "Expand group"
                });
            resp.widget_info(|| {
                WidgetInfo::labeled(
                    Role::Button,
                    true,
                    if self.expanded {
                        "Collapse group"
                    } else {
                        "Expand group"
                    },
                )
            });
            paint_cm3_icon(
                ui.painter(),
                expander_rect.shrink(2.0),
                if self.expanded {
                    Cm3Icon::ChevronDown
                } else {
                    Cm3Icon::ChevronRight
                },
                if resp.hovered() {
                    TEXT_BRIGHT
                } else {
                    muted_text
                },
            );
            expander_clicked = resp.clicked();
        }
        cursor_x += 19.0;

        if let Some(icon) = self.kind_icon {
            let icon_rect = Rect::from_center_size(
                Pos2::new(
                    (cursor_x + LIST_ROW_ICON_SIZE * 0.5).round(),
                    row_rect.center().y,
                ),
                Vec2::splat(LIST_ROW_ICON_SIZE),
            );
            paint_cm3_icon(ui.painter(), icon_rect, icon, normal_text);
            cursor_x += LIST_ROW_ICON_SIZE + 5.0;
        }

        let label_right = (actions_left - 5.0).max(cursor_x + 8.0);
        let label_rect = Rect::from_min_max(
            Pos2::new(cursor_x, row_rect.top()),
            Pos2::new(label_right, row_rect.bottom()),
        );

        let mut rename_event = None;
        let has_rename_buffer = self.rename_buffer.is_some();
        let rename_just_started = self.rename_just_started;
        if let Some(buffer) = self.rename_buffer {
            let edit_rect = label_rect.shrink2(Vec2::new(0.0, 2.0));
            let mut edit_ui = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
            let edit_id = self.id.with("rename_edit");
            let resp = edit_ui.add(
                TextEdit::singleline(buffer)
                    .id(edit_id)
                    .font(theme.font(FONT_SMALL))
                    .desired_width(edit_rect.width().max(24.0)),
            );
            if rename_just_started {
                resp.request_focus();
            }
            let escape = ui.input(|i| i.key_pressed(Key::Escape));
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            if escape {
                rename_event = Some(ListRowRename::Cancel);
            } else if enter || resp.lost_focus() {
                rename_event = Some(ListRowRename::Commit(buffer.trim().to_owned()));
            }
        } else {
            let mut job = egui::text::LayoutJob::single_section(
                self.name.to_owned(),
                egui::TextFormat {
                    font_id: theme.font(FONT_SMALL),
                    color: normal_text,
                    ..Default::default()
                },
            );
            job.wrap = egui::text::TextWrapping {
                max_width: label_rect.width().max(8.0),
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            let galley = ui.painter().layout_job(job);
            let elided = galley.elided;
            let name_w = galley.size().x;
            let text_y = label_rect.center().y - galley.size().y * 0.5;
            ui.painter().with_clip_rect(label_rect).galley(
                Pos2::new(label_rect.left(), text_y),
                galley,
                normal_text,
            );
            if elided && row_resp.hovered() {
                egui::Tooltip::for_enabled(&row_resp)
                    .at_pointer()
                    .show(|ui| {
                        ui.label(self.name);
                    });
            }

            let mut after_x = label_rect.left() + name_w + 6.0;
            if let Some(swatch) = self.swatch
                && after_x + 10.0 <= label_rect.right()
            {
                let swatch_rect = Rect::from_min_size(
                    Pos2::new(after_x.round(), (row_rect.center().y - 5.0).round()),
                    Vec2::splat(10.0),
                );
                ui.painter()
                    .rect_filled(swatch_rect, CornerRadius::ZERO, swatch);
                ui.painter().rect_stroke(
                    swatch_rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, BORDER_ROW_SOFT),
                    StrokeKind::Inside,
                );
                after_x += 15.0;
            }

            if let Some(hint) = self.hint
                && after_x + 12.0 < label_rect.right()
            {
                let hint_rect = Rect::from_min_max(
                    Pos2::new(after_x, label_rect.top()),
                    label_rect.right_bottom(),
                );
                let mut hint_job = egui::text::LayoutJob::single_section(
                    hint.to_owned(),
                    egui::TextFormat {
                        font_id: theme.font(FONT_COMPACT),
                        color: muted_text,
                        ..Default::default()
                    },
                );
                hint_job.wrap = egui::text::TextWrapping {
                    max_width: hint_rect.width().max(0.0),
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let hint_galley = ui.painter().layout_job(hint_job);
                let hint_y = hint_rect.center().y - hint_galley.size().y * 0.5;
                ui.painter().with_clip_rect(hint_rect).galley(
                    Pos2::new(hint_rect.left(), hint_y),
                    hint_galley,
                    muted_text,
                );
            }
        }

        let mut selection_click = None;
        if row_resp.clicked() && !action_hovered && !expander_clicked {
            let (shift, ctrl_or_cmd) =
                ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
            selection_click = Some(ListSelectionClick { shift, ctrl_or_cmd });
        }
        if row_resp.double_clicked() {
            rename_event = Some(ListRowRename::Start);
        } else if self.selected && !has_rename_buffer {
            let focus_free = ui.ctx().memory(|m| m.focused().is_none());
            let rename_key = ui.input(|i| {
                (i.key_pressed(Key::F2) || i.key_pressed(Key::Enter)) && !i.modifiers.any()
            });
            if focus_free && rename_key {
                rename_event = Some(ListRowRename::Start);
            }
        }

        if self.selected && clicked_action.is_none() {
            let focus_free = ui.ctx().memory(|m| m.focused().is_none());
            if focus_free {
                let duplicate_key = ui
                    .input(|i| i.key_pressed(Key::D) && (i.modifiers.command || i.modifiers.ctrl));
                if duplicate_key
                    && self
                        .actions
                        .iter()
                        .any(|a| a.id == "duplicate" && a.visible && a.enabled)
                {
                    clicked_action = Some("duplicate".to_owned());
                }
            }
        }

        let mut menu_action = None;
        if self.selected && focus_menu_shortcut_available(ui) {
            let delete_key = ui.input(|i| {
                (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
                    && !i.modifiers.command
                    && !i.modifiers.ctrl
            });
            let up_key = ui.input(|i| i.key_pressed(Key::ArrowUp) && i.modifiers.alt);
            let down_key = ui.input(|i| i.key_pressed(Key::ArrowDown) && i.modifiers.alt);
            let menu_enabled = |id: &str| {
                self.menu_items
                    .iter()
                    .any(|item| item.id.as_ref() == id && item.enabled)
            };
            if delete_key && menu_enabled("delete") {
                menu_action = Some("delete".to_owned());
            } else if up_key && menu_enabled("move_up") {
                menu_action = Some("move_up".to_owned());
            } else if down_key && menu_enabled("move_down") {
                menu_action = Some("move_down".to_owned());
            }
        }
        if !self.menu_items.is_empty() {
            row_resp.context_menu(|ui| {
                for item in self.menu_items {
                    if item.separator_before {
                        ui.separator();
                    }
                    let mut button = Button::new(item.label.as_ref());
                    if let Some(shortcut) = &item.shortcut {
                        button = button.shortcut_text(shortcut.as_ref());
                    }
                    if ui.add_enabled(item.enabled, button).clicked() {
                        menu_action = Some(item.id.clone().into_owned());
                        ui.close();
                    }
                }
            });
        }

        let mut drop = None;
        if self.draggable {
            // Action columns are for clicking or column-specific drag gestures. A press that
            // starts there must never become a row reorder drag when the pointer leaves the row.
            let drag_from_action_column = ui
                .input(|i| i.pointer.press_origin())
                .is_some_and(|pos| pos.x >= actions_left && row_rect.contains(pos));
            if !drag_from_action_column {
                row_resp.dnd_set_drag_payload(ListRowDragPayload {
                    list_id: self.list_id,
                    item_id: self.item_id.to_owned(),
                });
            }
            let hover_payload =
                row_resp
                    .dnd_hover_payload::<ListRowDragPayload>()
                    .filter(|payload| {
                        payload.list_id == self.list_id && payload.item_id != self.item_id
                    });
            if hover_payload.is_some()
                && let Some(pos) = ui.input(|i| i.pointer.hover_pos())
            {
                let mode = drop_mode_for_position(row_rect, pos, self.drop_inside);
                paint_drop_indicator(ui, row_rect, mode, theme);
            }
            if let Some(payload) = row_resp.dnd_release_payload::<ListRowDragPayload>()
                && payload.list_id == self.list_id
                && payload.item_id != self.item_id
                && let Some(pos) =
                    ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()))
            {
                drop = Some(ListRowDrop {
                    source_id: payload.item_id.clone(),
                    target_id: self.item_id.to_owned(),
                    mode: drop_mode_for_position(row_rect, pos, self.drop_inside),
                });
            }
        }

        ListRowOutcome {
            response: row_resp,
            action_columns,
            action: clicked_action,
            action_drag_started,
            menu_action,
            selection_click,
            rename: rename_event,
            drop,
            expander_clicked,
        }
    }
}

fn focus_menu_shortcut_available(ui: &Ui) -> bool {
    ui.ctx().memory(|m| m.focused().is_none())
}

fn drop_mode_for_position(row_rect: Rect, pos: Pos2, can_drop_inside: bool) -> ListDropMode {
    let n = ((pos.y - row_rect.top()) / row_rect.height().max(1.0)).clamp(0.0, 1.0);
    if can_drop_inside {
        if n < 0.25 {
            ListDropMode::Before
        } else if n > 0.75 {
            ListDropMode::After
        } else {
            ListDropMode::Inside
        }
    } else if n < 0.5 {
        ListDropMode::Before
    } else {
        ListDropMode::After
    }
}

fn paint_drop_indicator(ui: &Ui, row_rect: Rect, mode: ListDropMode, theme: &Cm3Theme) {
    let color = theme.accent();
    match mode {
        ListDropMode::Before => {
            ui.painter().rect_filled(
                Rect::from_min_size(row_rect.left_top(), Vec2::new(row_rect.width(), 2.0)),
                CornerRadius::ZERO,
                color,
            );
        }
        ListDropMode::After => {
            ui.painter().rect_filled(
                Rect::from_min_size(
                    Pos2::new(row_rect.left(), row_rect.bottom() - 2.0),
                    Vec2::new(row_rect.width(), 2.0),
                ),
                CornerRadius::ZERO,
                color,
            );
        }
        ListDropMode::Inside => {
            ui.painter().rect_stroke(
                row_rect.shrink(1.0),
                CornerRadius::ZERO,
                Stroke::new(2.0, color),
                StrokeKind::Inside,
            );
        }
    }
}

/// Borderless 17px icon button with the same visual language as row action columns.
/// Use this for small editable lists whose rows cannot yet use the full [`ListRow`] tree shell.
pub fn list_icon_button(ui: &mut Ui, id: Id, icon: Cm3Icon, tooltip: &str, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(20.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    list_icon_button_in_rect(ui, id, rect, icon, tooltip, enabled, resp)
}

/// Borderless icon button inside an already reserved rectangle.
pub fn list_icon_button_in_rect(
    ui: &mut Ui,
    _id: Id,
    rect: Rect,
    icon: Cm3Icon,
    tooltip: &str,
    enabled: bool,
    resp: Response,
) -> bool {
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tooltip));
    let resp = resp
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let color = if !enabled {
        TEXT_DISABLED
    } else if resp.hovered() {
        TEXT_BRIGHT
    } else {
        TEXT_PRIMARY
    };
    let side = rect.width().min(rect.height()).min(LIST_ROW_ICON_SIZE);
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(side));
    paint_cm3_icon(ui.painter(), icon_rect, icon, color);
    enabled && resp.clicked()
}

/// Interactable variant of [`list_icon_button_in_rect`] for callers that must create the response.
pub fn interact_list_icon_button(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    icon: Cm3Icon,
    tooltip: &str,
    enabled: bool,
) -> (bool, bool) {
    let resp = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = resp.hovered();
    let clicked = list_icon_button_in_rect(ui, id, rect, icon, tooltip, enabled, resp);
    (clicked, hovered)
}

/// Shared visibility action used by tree rows. Returns `true` when clicked.
pub fn visibility_list_action(enabled_now: bool) -> ListRowAction<'static> {
    ListRowAction::new(
        "visibility",
        Cm3Icon::Eye,
        if enabled_now {
            "Disable item"
        } else {
            "Enable item"
        },
    )
    .dimmed(!enabled_now)
}

/// Type-erased payload check useful in tests and drag integration assertions.
#[must_use]
pub fn payload_matches_list(payload: &Arc<ListRowDragPayload>, list_id: Id) -> bool {
    payload.list_id == list_id
}

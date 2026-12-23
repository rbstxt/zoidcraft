//! API-1 plugin command invocation UI and session-scoped property memory.

use super::*;

use zc_plugin::PluginPropertyType;

use crate::ui::theme::TEXT_MUTED;

#[derive(Debug, Clone)]
pub(crate) struct PluginCommandDialogState {
    pub(crate) plugin_id: String,
    pub(crate) command_id: String,
    pub(crate) title: String,
    pub(crate) properties: Vec<zc_plugin::PluginPropertySchema>,
    pub(crate) values: BTreeMap<String, Value>,
    pub(crate) json_buffers: BTreeMap<String, String>,
}

impl ZoidCraftApp {
    pub(crate) fn handle_run_api_plugin_command(&mut self, plugin_id: &str, command_id: &str) {
        let command_info = self
            .session
            .plugins
            .api_plugin(plugin_id)
            .and_then(|plugin| {
                plugin
                    .manifest
                    .contributes
                    .commands
                    .iter()
                    .find(|command| command.id == command_id)
                    .map(|command| (command.name.clone(), command.properties.clone()))
            });
        let Some((command_name, schemas)) = command_info else {
            self.execute_api_plugin_command(plugin_id, command_id, BTreeMap::new(), None);
            return;
        };
        if schemas.is_empty() {
            self.execute_api_plugin_command(
                plugin_id,
                command_id,
                BTreeMap::new(),
                Some(&command_name),
            );
            return;
        }

        let key = (plugin_id.to_owned(), command_id.to_owned());
        let mut values = self
            .plugin_command_memory
            .get(&key)
            .cloned()
            .unwrap_or_default();
        for schema in &schemas {
            let authored = values.get(&schema.id).unwrap_or(&schema.default);
            values.insert(schema.id.clone(), schema.coerce_value(authored));
        }
        let json_buffers = schemas
            .iter()
            .filter(|schema| {
                matches!(
                    schema.kind,
                    PluginPropertyType::Gradient | PluginPropertyType::Curve
                )
            })
            .map(|schema| {
                let raw = values
                    .get(&schema.id)
                    .and_then(|value| serde_json::to_string_pretty(value).ok())
                    .unwrap_or_else(|| "{}".to_owned());
                (schema.id.clone(), raw)
            })
            .collect();
        self.pending_plugin_command_dialog = Some(PluginCommandDialogState {
            plugin_id: plugin_id.to_owned(),
            command_id: command_id.to_owned(),
            title: command_name,
            properties: schemas,
            values,
            json_buffers,
        });
    }

    pub(crate) fn execute_api_plugin_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        properties: BTreeMap<String, Value>,
        display_name: Option<&str>,
    ) {
        let label = display_name.map(str::to_owned).unwrap_or_else(|| {
            self.session
                .plugins
                .api_plugin(plugin_id)
                .and_then(|plugin| {
                    plugin
                        .manifest
                        .contributes
                        .commands
                        .iter()
                        .find(|command| command.id == command_id)
                        .map(|command| command.name.clone())
                })
                .unwrap_or_else(|| format!("{plugin_id}/{command_id}"))
        });
        match self.session.execute(Command::RunPluginCommand {
            plugin_id: plugin_id.to_owned(),
            command_id: command_id.to_owned(),
            properties: properties.clone(),
        }) {
            Ok(_) => {
                self.plugin_command_memory
                    .insert((plugin_id.to_owned(), command_id.to_owned()), properties);
                self.invalidate_project_hash_caches();
                self.force_single_render = true;
                if let Some(renderer) = self.renderer.as_mut() {
                    renderer.invalidate();
                }
                self.show_toast(format!("Ran {label}"));
            }
            Err(err) => {
                self.show_toast(format!("{label} failed: {err}"));
            }
        }
    }

    pub(crate) fn show_plugin_command_dialog(&mut self, ctx: &egui::Context) {
        if self.pending_plugin_command_dialog.is_none() {
            return;
        }
        let mut run = false;
        let mut cancel = false;
        let theme = self.theme.clone();
        if let Some(dialog) = self.pending_plugin_command_dialog.as_mut() {
            egui::Area::new(egui::Id::unique("zc_plugin_command_backdrop"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::Pos2::ZERO)
                .show(ctx, |ui| {
                    let screen = ctx.input(|i| i.viewport_rect());
                    let _ = ui.allocate_rect(screen, egui::Sense::click());
                    ui.painter().rect_filled(
                        screen,
                        egui::CornerRadius::ZERO,
                        egui::Color32::from_black_alpha(120),
                    );
                });
            egui::Window::new(dialog.title.clone())
                .id(egui::Id::unique("zc_plugin_command_dialog"))
                .order(egui::Order::Tooltip)
                .collapsible(false)
                .resizable(true)
                .default_width(380.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .frame(
                    egui::Frame::NONE
                        .fill(BG_PANEL)
                        .stroke(egui::Stroke::new(1.0, theme.accent()))
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(ctx, |ui| {
                    for index in 0..dialog.properties.len() {
                        show_plugin_command_property(ui, dialog, index, &theme);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Run").clicked() {
                            run = true;
                        }
                        if ui.button("Cancel").clicked()
                            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            cancel = true;
                        }
                    });
                });
        }
        if cancel {
            if let Some(dialog) = self.pending_plugin_command_dialog.take() {
                self.plugin_command_memory
                    .insert((dialog.plugin_id, dialog.command_id), dialog.values);
            }
        } else if run {
            if let Some(dialog) = self.pending_plugin_command_dialog.take() {
                self.execute_api_plugin_command(
                    &dialog.plugin_id,
                    &dialog.command_id,
                    dialog.values,
                    Some(&dialog.title),
                );
            }
        }
    }
}

fn show_plugin_command_property(
    ui: &mut egui::Ui,
    dialog: &mut PluginCommandDialogState,
    index: usize,
    theme: &Cm3Theme,
) {
    let schema = dialog.properties[index].clone();
    if !schema.group.is_empty() {
        ui.label(
            egui::RichText::new(&schema.group)
                .font(theme.font(FONT_COMPACT))
                .color(TEXT_MUTED),
        );
    }
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::Vec2::new(112.0, 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(&schema.name)
                        .font(theme.font(FONT_SMALL))
                        .color(TEXT_PRIMARY),
                );
            },
        );
        let value = dialog
            .values
            .entry(schema.id.clone())
            .or_insert_with(|| schema.default.clone());
        match schema.kind {
            PluginPropertyType::Number => {
                let mut n = value.as_f64().unwrap_or_default();
                let mut drag = egui::DragValue::new(&mut n).speed(schema.step.unwrap_or(0.01));
                if let (Some(min), Some(max)) = (schema.min, schema.max) {
                    drag = drag.range(min..=max);
                }
                if ui.add(drag).changed() {
                    *value = json!(n);
                }
            }
            PluginPropertyType::Vector2 | PluginPropertyType::Vector3 => {
                let len = if schema.kind == PluginPropertyType::Vector2 {
                    2
                } else {
                    3
                };
                let mut comps = value
                    .as_array()
                    .map(|arr| {
                        (0..len)
                            .map(|i| arr.get(i).and_then(Value::as_f64).unwrap_or_default())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_else(|| vec![0.0; len]);
                let mut changed = false;
                for (i, comp) in comps.iter_mut().enumerate() {
                    changed |= ui
                        .add(
                            egui::DragValue::new(comp)
                                .speed(schema.step.unwrap_or(0.01))
                                .prefix(format!("{} ", ["X", "Y", "Z"][i])),
                        )
                        .changed();
                }
                if changed {
                    *value = json!(comps);
                }
            }
            PluginPropertyType::Color => {
                let mut rgb = [
                    value
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0) as f32,
                    value
                        .as_array()
                        .and_then(|a| a.get(1))
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0) as f32,
                    value
                        .as_array()
                        .and_then(|a| a.get(2))
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0) as f32,
                ];
                if egui::color_picker::color_edit_button_rgb(ui, &mut rgb).changed() {
                    let alpha = value
                        .as_array()
                        .and_then(|a| a.get(3))
                        .and_then(Value::as_f64);
                    *value = if let Some(alpha) = alpha {
                        json!([rgb[0], rgb[1], rgb[2], alpha])
                    } else {
                        json!([rgb[0], rgb[1], rgb[2]])
                    };
                }
            }
            PluginPropertyType::Boolean => {
                let mut enabled = value.as_bool().unwrap_or(false);
                if ui.checkbox(&mut enabled, "").changed() {
                    *value = json!(enabled);
                }
            }
            PluginPropertyType::Choice => {
                let selected = value.as_str().unwrap_or_default().to_owned();
                egui::ComboBox::from_id_salt(("plugin_command_choice", &schema.id))
                    .selected_text(if selected.is_empty() {
                        "choose"
                    } else {
                        &selected
                    })
                    .show_ui(ui, |ui| {
                        for option in &schema.options {
                            if ui.selectable_label(selected == *option, option).clicked() {
                                *value = json!(option);
                            }
                        }
                    });
            }
            PluginPropertyType::Text | PluginPropertyType::Asset | PluginPropertyType::Layer => {
                let mut text = value.as_str().unwrap_or_default().to_owned();
                if ui
                    .add(egui::TextEdit::singleline(&mut text).desired_width(170.0))
                    .changed()
                {
                    *value = json!(text);
                }
            }
            PluginPropertyType::Gradient | PluginPropertyType::Curve => {
                let buffer = dialog
                    .json_buffers
                    .entry(schema.id.clone())
                    .or_insert_with(|| {
                        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned())
                    });
                let response = ui.add(
                    egui::TextEdit::multiline(buffer)
                        .desired_width(190.0)
                        .desired_rows(3),
                );
                if response.changed()
                    && let Ok(parsed) = serde_json::from_str::<Value>(buffer)
                {
                    *value = parsed;
                }
            }
        }
    });
    if !schema.help.is_empty() {
        ui.label(
            egui::RichText::new(&schema.help)
                .font(theme.font(FONT_COMPACT))
                .color(TEXT_MUTED),
        );
    }
}

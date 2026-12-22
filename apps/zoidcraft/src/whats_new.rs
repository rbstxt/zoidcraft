//! Offline "What's New" post-update notice and release-history dialog.
//!
//! Tracks the last seen application version in user preferences without any
//! network requests. On a fresh install nothing is shown; on the first launch
//! after an update a small dismissible notice offers a button to view changes
//! since the previously used version. The same dialog is always reachable from
//! the About tab.

use std::cmp::Ordering;

use super::*;
use crate::ui::controls::{ButtonVariant, cm3_prop_button};
use crate::ui::theme::{BORDER_CONTROL, FONT_BODY, TEXT_STRONG};

/// One static release summary shown in the What's New dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReleaseNoteEntry {
    pub version: &'static str,
    pub title: &'static str,
    pub highlights: &'static [&'static str],
}

/// Static release history (newest first). This repository has no standalone
/// changelog file, so release highlights live in this single list.
/// Entries newer than the running application version are filtered out before display.
pub(crate) const RELEASE_NOTES: &[ReleaseNoteEntry] = &[
    ReleaseNoteEntry {
        version: "0.2.8",
        title: "Media & Shader Pack Import, New Effects & Smoother Preview",
        highlights: &[
            "Added image sequence, animated PNG, clipboard and asset folder import.",
            "Added full Tracery detection, and closer Datamosh, ASCII and Smart Motion Blur results.",
            "Added declarative shader pack import (.zip and folder) with lazy startup loading.",
            "Video export completion now reports measured average total bitrate next to the requested bitrate.",
            "Opening a project saved with a newer enabled plugin version now shows a non-blocking notice while keeping unknown saved data intact.",
            "Added this offline What's New notice and release history dialog, plus live preview thumbnails during browser exports.",
        ],
    },
    ReleaseNoteEntry {
        version: "0.2.7",
        title: "Desktop & Web Update Notifications",
        highlights: &["Added desktop and web update notifications."],
    },
    ReleaseNoteEntry {
        version: "0.2.6",
        title: "Web Edition, Shape+ & Built-in Shader Packs",
        highlights: &[
            "Added the Web Edition (WebGPU, WebCodecs, WebAudio).",
            "Added Shape+ fonts and animated inspector, plus built-in shader packs.",
            "Upgraded 3D, effects, audio, and export pipelines.",
        ],
    },
    ReleaseNoteEntry {
        version: "0.2.5",
        title: "Preview Quality & Preferences",
        highlights: &[
            "Fixed zero-light PBR shading in 3D scenes.",
            "Added 4x MSAA and full-resolution preview rendering.",
            "Kept default FPS and plugin settings across sessions.",
        ],
    },
    ReleaseNoteEntry {
        version: "0.2.4",
        title: "macOS Bundle, Video Rotation & Import Fixes",
        highlights: &[
            "Found ffmpeg/ffprobe from the macOS app bundle.",
            "Fixed portrait video rotation and import repaint.",
        ],
    },
];

/// Runtime state for the post-update What's New notice and modal dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct WhatsNewState {
    pub(crate) notice_visible: bool,
    pub(crate) dialog_open: bool,
    /// Version recorded in preferences before this update (if launched right after an update).
    pub(crate) previous_version: Option<String>,
    /// When `true`, the modal displays the full release history instead of filtering by `previous_version`.
    pub(crate) show_all_versions: bool,
}

impl WhatsNewState {
    /// Computes the startup What's New state and the `last_seen_version` value to store in preferences.
    ///
    /// - Fresh install (`!had_saved_preferences`): shows nothing and seeds `last_seen_version = current`.
    /// - Existing preferences without `last_seen_version`: shows nothing and seeds `last_seen_version = current`.
    /// - Existing preferences with `last_seen_version < current` (semver order): shows the dismissible notice
    ///   with `previous_version = Some(prev)` and updates `last_seen_version = current` so the notice only
    ///   appears on the first open after an update.
    /// - Same version, downgrade, or unparseable version text: shows nothing.
    #[must_use]
    pub(crate) fn from_startup(
        had_saved_preferences: bool,
        last_seen_version: Option<&str>,
        current_version: &str,
    ) -> (Self, Option<String>) {
        let current = current_version.trim();
        let current_opt = (!current.is_empty()).then(|| current.to_owned());

        if !had_saved_preferences {
            return (Self::default(), current_opt);
        }

        let Some(prev) = last_seen_version.map(str::trim).filter(|s| !s.is_empty()) else {
            return (Self::default(), current_opt);
        };

        match zc_plugin::compare_semver_versions(current, prev) {
            Some(Ordering::Greater) => (
                Self {
                    notice_visible: true,
                    dialog_open: false,
                    previous_version: Some(prev.to_owned()),
                    show_all_versions: false,
                },
                current_opt,
            ),
            Some(Ordering::Less) => (Self::default(), Some(prev.to_owned())),
            Some(Ordering::Equal) | None => (Self::default(), current_opt),
        }
    }

    pub(crate) fn open_from_notice(&mut self) {
        self.notice_visible = false;
        self.dialog_open = true;
        self.show_all_versions = false;
    }

    pub(crate) fn open_from_about(&mut self) {
        self.notice_visible = false;
        self.dialog_open = true;
        self.show_all_versions = true;
    }

    pub(crate) fn dismiss_notice(&mut self) {
        self.notice_visible = false;
    }
}

/// Returns static release notes newer than `previous_version` (when valid semver) and up to `current_version`.
/// When `previous_version` is `None`, returns all releases up to `current_version`.
/// Entries newer than `current_version` are never returned.
#[must_use]
pub(crate) fn releases_since<'a>(
    previous_version: Option<&str>,
    current_version: &str,
    notes: &'a [ReleaseNoteEntry],
) -> Vec<&'a ReleaseNoteEntry> {
    notes
        .iter()
        .filter(|entry| {
            let not_future = matches!(
                zc_plugin::compare_semver_versions(entry.version, current_version),
                Some(Ordering::Less | Ordering::Equal)
            );
            let after_prev = match previous_version {
                Some(prev) => {
                    zc_plugin::compare_semver_versions(entry.version, prev)
                        == Some(Ordering::Greater)
                }
                None => true,
            };
            not_future && after_prev
        })
        .collect()
}

/// Returns static release notes at or before `previous_version` (and never newer than `current_version`).
#[must_use]
pub(crate) fn earlier_releases<'a>(
    previous_version: Option<&str>,
    current_version: &str,
    notes: &'a [ReleaseNoteEntry],
) -> Vec<&'a ReleaseNoteEntry> {
    let Some(prev) = previous_version else {
        return Vec::new();
    };
    notes
        .iter()
        .filter(|entry| {
            let not_future = matches!(
                zc_plugin::compare_semver_versions(entry.version, current_version),
                Some(Ordering::Less | Ordering::Equal)
            );
            let at_or_before_prev = matches!(
                zc_plugin::compare_semver_versions(entry.version, prev),
                Some(Ordering::Less | Ordering::Equal)
            );
            not_future && at_or_before_prev
        })
        .collect()
}

impl ZoidCraftApp {
    pub(crate) fn open_whats_new_modal(&mut self, from_about: bool) {
        if from_about {
            self.whats_new.open_from_about();
        } else {
            self.whats_new.open_from_notice();
        }
    }

    /// Renders a small dismissible post-update notice inside the viewport on the first open
    /// after updating to a newer version.
    pub(crate) fn show_whats_new_banner(&mut self, ctx: &egui::Context) {
        if !self.whats_new.notice_visible
            || self.whats_new.dialog_open
            || self.pending_eyedropper.is_some()
            || self.startup_recovery_banner.is_some()
        {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.ffmpeg_setup.open || self.update_check.dialog_open {
            return;
        }

        let current_version = env!("CARGO_PKG_VERSION");
        let prev_label = self.whats_new.previous_version.as_deref();
        let (banner_w, clamp_bounds) = self
            .last_viewport_rect
            .and_then(|vp| compute_viewport_banner_bounds(vp, 400.0))
            .map_or((360.0, None), |(w, b)| (w, Some(b)));
        let inner_w = (banner_w - 18.0).max(120.0);
        let narrow = banner_w < 320.0;
        let text_font = self
            .theme
            .font(if narrow { FONT_COMPACT } else { FONT_SMALL });

        let mut open_clicked = false;
        let mut dismiss_clicked = false;

        let mut area = Area::new(Id::unique("zc_whats_new_banner")).order(Order::Middle);
        if let Some(bounds) = clamp_bounds {
            let left = (bounds.center().x - banner_w * 0.5)
                .clamp(
                    bounds.left(),
                    (bounds.right() - banner_w).max(bounds.left()),
                )
                .round();
            let bottom_y = (bounds.bottom() - 36.0).max(bounds.top()).round();
            area = area
                .constrain_to(bounds)
                .fixed_pos(Pos2::new(left, bottom_y));
        } else {
            area = area.anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -12.0));
        }

        let summary = if narrow {
            format!("Updated to v{current_version}")
        } else {
            format!("Updated to ZoidCraft v{current_version}")
        };
        let tooltip = match prev_label {
            Some(prev) => format!(
                "ZoidCraft updated from v{prev} to v{current_version}. Click What's New to see what changed."
            ),
            None => format!(
                "ZoidCraft updated to v{current_version}. Click What's New to see what changed."
            ),
        };

        area.show(ctx, |ui| {
            Frame::NONE
                .fill(BG_TITLE)
                .stroke(Stroke::new(1.0, self.theme.accent()))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 24.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let dismiss_btn = egui::Button::new(
                                egui::RichText::new("×")
                                    .font(self.theme.font(FONT_SMALL))
                                    .color(TEXT_PRIMARY),
                            )
                            .fill(BG_BUTTON)
                            .stroke(Stroke::new(1.0, BORDER_PANEL))
                            .corner_radius(CornerRadius::same(2))
                            .min_size(Vec2::new(22.0, 22.0));
                            if ui.add(dismiss_btn).on_hover_text("Dismiss").clicked() {
                                dismiss_clicked = true;
                            }

                            let whats_new_btn = egui::Button::new(
                                egui::RichText::new("What's New")
                                    .font(text_font.clone())
                                    .color(TEXT_BRIGHT),
                            )
                            .fill(self.theme.accent())
                            .stroke(Stroke::new(1.0, self.theme.accent()))
                            .corner_radius(CornerRadius::same(2))
                            .min_size(Vec2::new(0.0, 22.0));
                            if ui
                                .add(whats_new_btn)
                                .on_hover_text("View changes since your previous version")
                                .clicked()
                            {
                                open_clicked = true;
                            }

                            let label_w = ui.available_width().max(40.0);
                            ui.add_sized(
                                [label_w, 20.0],
                                egui::Label::new(
                                    egui::RichText::new(summary)
                                        .font(text_font)
                                        .color(TEXT_BRIGHT),
                                )
                                .truncate(),
                            )
                            .on_hover_text(tooltip);
                        },
                    );
                });
        });

        if open_clicked {
            self.whats_new.open_from_notice();
        } else if dismiss_clicked {
            self.whats_new.dismiss_notice();
        }
    }

    /// Renders the centered What's New dialog listing changes since the last used version
    /// (or full release history when opened from the About tab).
    pub(crate) fn show_whats_new_modal(&mut self, ctx: &egui::Context) {
        if !self.whats_new.dialog_open {
            return;
        }

        let current_version = env!("CARGO_PKG_VERSION");
        let filter_prev = if self.whats_new.show_all_versions {
            None
        } else {
            self.whats_new.previous_version.as_deref()
        };
        let shown = releases_since(filter_prev, current_version, RELEASE_NOTES);
        let earlier = earlier_releases(filter_prev, current_version, RELEASE_NOTES);

        let mut close_modal = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut show_earlier_clicked = false;

        let screen = ctx.input(|i| i.viewport_rect());
        let modal_w = (screen.width() - 40.0).clamp(320.0, 520.0);

        Area::new(Id::unique("zc_whats_new_modal_scrim"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let _ = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                );
            });

        egui::Window::new("What's New")
            .id(Id::unique("zc_whats_new_modal"))
            .order(Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .min_width(modal_w)
            .max_width(modal_w)
            .frame(
                Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(Stroke::new(1.0, self.theme.accent()))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                let subtitle = match filter_prev {
                    Some(prev) => {
                        format!("Changes since v{prev} (current: v{current_version})")
                    }
                    None => format!("ZoidCraft v{current_version} release history"),
                };
                ui.label(
                    egui::RichText::new(subtitle)
                        .font(self.theme.font(FONT_SMALL))
                        .color(self.theme.value()),
                );

                Frame::NONE
                    .fill(BG_SUNKEN)
                    .stroke(Stroke::new(1.0, BORDER_CONTROL))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt("zc_whats_new_scroll")
                            .max_height(260.0)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 8.0;

                                if shown.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(format!(
                                                "Updated to ZoidCraft v{current_version}."
                                            ))
                                            .font(self.theme.font(FONT_SMALL))
                                            .color(TEXT_PRIMARY),
                                        )
                                        .wrap(),
                                    );
                                } else {
                                    for entry in &shown {
                                        Frame::NONE
                                            .fill(BG_TITLE)
                                            .stroke(Stroke::new(1.0, BORDER_CONTROL))
                                            .inner_margin(egui::Margin::same(8))
                                            .show(ui, |ui| {
                                                ui.set_min_width(ui.available_width());
                                                ui.spacing_mut().item_spacing.y = 3.0;
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "v{} — {}",
                                                        entry.version, entry.title
                                                    ))
                                                    .font(self.theme.font(FONT_BODY))
                                                    .color(TEXT_STRONG),
                                                );
                                                for bullet in entry.highlights {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(format!(
                                                                "• {bullet}"
                                                            ))
                                                            .font(self.theme.font(FONT_SMALL))
                                                            .color(TEXT_PRIMARY),
                                                        )
                                                        .wrap(),
                                                    );
                                                }
                                            });
                                    }
                                }

                                if !earlier.is_empty()
                                    && cm3_prop_button(
                                        ui,
                                        "Show earlier versions",
                                        ButtonVariant::Normal,
                                        false,
                                        &self.theme,
                                    )
                                    .on_hover_text("Display older release notes as well")
                                    .clicked()
                                {
                                    show_earlier_clicked = true;
                                }
                            });
                    });

                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if cm3_prop_button(ui, "Close", ButtonVariant::Primary, false, &self.theme)
                            .clicked()
                        {
                            close_modal = true;
                        }
                    });
                });
            });

        if show_earlier_clicked {
            self.whats_new.show_all_versions = true;
        }
        if close_modal {
            self.whats_new.dialog_open = false;
        }
    }
}

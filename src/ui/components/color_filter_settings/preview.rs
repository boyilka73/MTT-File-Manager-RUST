//! Предпросмотр: готовые правила раскрашивают несколько тестовых строк.

use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui;
use mtt_workspace_ui::{ColorRule, GitStatus, RuleInput};
use rust_i18n::t;

/// Тестовые строки: файлы и папки разного размера.
const SAMPLES: [(&str, u64, bool); 4] = [
    ("README.md", 4_096, false),
    ("setup.exe", 84_000_000, false),
    ("src", 0, true),
    ("photo.jpg", 2_400_000, false),
];

pub(super) fn show(ui: &mut egui::Ui, rules: &[ColorRule], height: f32) {
    settings_ui::card_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_max_height(height.max(60.0));
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(t!("settings.color_filters_preview").to_string())
                    .size(13.0)
                    .strong()
                    .color(theme::text_color(ui.ctx())),
            );
            ui.label(
                egui::RichText::new(t!("settings.color_filters_preview_hint").to_string())
                    .size(11.0)
                    .color(theme::secondary_text_color(ui.ctx())),
            );
        });
        ui.add_space(6.0);

        let compiled = mtt_workspace_ui::CompiledColorRules::from_rules(rules).ok();
        let now = mtt_workspace_ui::now_secs();
        for (name, size, is_dir) in SAMPLES {
            let input = RuleInput {
                name,
                size,
                is_dir,
                hidden: false,
                system: false,
                git: GitStatus::Clean,
                modified: now.saturating_sub(3_600),
                now,
            };
            let color = compiled
                .as_ref()
                .and_then(|compiled| compiled.color_for(&input))
                .map_or_else(
                    || theme::text_color(ui.ctx()),
                    |[r, g, b]| egui::Color32::from_rgb(r, g, b),
                );
            let row_tint = compiled
                .as_ref()
                .and_then(|compiled| compiled.color_for(&input))
                .map(|[r, g, b]| {
                    crate::ui::row_color::row_fill(
                        ui.ctx(),
                        egui::Color32::from_rgb(r, g, b),
                    )
                });
            let name_only = crate::ui::row_color::name_only(ui.ctx());
            ui.horizontal(|ui| {
                if let Some(tint) = row_tint.filter(|_| !name_only) {
                    // Как в списке: подсветка всей строки под текстом.
                    let rect = egui::Rect::from_min_size(
                        ui.cursor().min,
                        egui::vec2(ui.available_width(), 18.0),
                    );
                    ui.painter().rect_filled(rect, 4.0, tint);
                }
                ui.label(egui::RichText::new(name).size(12.0).color(color));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !is_dir {
                        ui.label(
                            egui::RichText::new(super::format_size(size))
                                .size(11.0)
                                .color(theme::secondary_text_color(ui.ctx())),
                        );
                    }
                });
            });
        }
    });
}

//! Редактор одного правила: имя, условия, размер, свежесть, Git-статус и цвет.

use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui;
use mtt_workspace_ui::{ColorRule, GitStatus};
use rust_i18n::t;

/// Пресеты цвета для быстрого выбора.
const PRESET_COLORS: [&str; 8] = [
    "#E05B5B", "#E08A3C", "#D9C24A", "#4FA85C", "#3F8FD9", "#8A6BD9", "#C05BA8", "#7A7A7A",
];

/// Редактор выбранного правила; `true`, если что-то изменилось.
pub(super) fn show(ui: &mut egui::Ui, rule: &mut ColorRule, height: f32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(t!("settings.color_filters_rule").to_string())
                .size(14.0)
                .strong()
                .color(theme::text_color(ui.ctx())),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut enabled = rule.enabled;
            if settings_ui::toggle_switch(ui, &mut enabled, &t!("settings.color_filters_enabled"))
                .changed()
            {
                rule.enabled = enabled;
                changed = true;
            }
            ui.label(
                egui::RichText::new(t!("settings.color_filters_enabled").to_string())
                    .size(12.0)
                    .color(theme::secondary_text_color(ui.ctx())),
            );
        });
    });
    ui.add_space(8.0);

    egui::ScrollArea::vertical()
        .id_salt("color_rule_editor")
        .max_height((height - 44.0).max(120.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            changed |= identity_card(ui, rule);
            changed |= conditions_card(ui, rule);
            changed |= color_card(ui, rule);
        });
    changed
}

/// Имя, маска, регулярка и приоритет.
fn identity_card(ui: &mut egui::Ui, rule: &mut ColorRule) -> bool {
    let mut changed = false;
    settings_ui::card_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Grid::new("color_rule_identity")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                label(ui, &t!("settings.color_filters_name"));
                if settings_ui::text_edit(ui, 200.0, &mut rule.name).changed() {
                    changed = true;
                }
                ui.end_row();

                label(ui, &t!("settings.color_filters_mask"));
                let mut mask = rule.mask.clone().unwrap_or_default();
                if settings_ui::text_edit(ui, 200.0, &mut mask).changed() {
                    rule.mask = non_empty(mask);
                    changed = true;
                }
                ui.end_row();

                label(ui, &t!("settings.color_filters_regex"));
                let mut regex = rule.regex.clone().unwrap_or_default();
                if settings_ui::text_edit(ui, 200.0, &mut regex).changed() {
                    rule.regex = non_empty(regex);
                    changed = true;
                }
                ui.end_row();

                label(ui, &t!("settings.color_filters_priority"));
                let mut priority = rule.priority;
                if ui
                    .add(egui::DragValue::new(&mut priority).range(-100..=100).speed(1))
                    .changed()
                {
                    rule.priority = priority;
                    changed = true;
                }
                ui.end_row();
            });
    });
    ui.add_space(10.0);
    changed
}

/// Тип, скрытость, системность, размер и свежесть.
fn conditions_card(ui: &mut egui::Ui, rule: &mut ColorRule) -> bool {
    let mut changed = false;
    settings_ui::card_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            egui::RichText::new(t!("settings.color_filters_conditions").to_string())
                .size(13.0)
                .strong()
                .color(theme::text_color(ui.ctx())),
        );
        ui.add_space(8.0);

        let any = t!("settings.color_filters_any").to_string();
        changed |= tri_state(
            ui,
            &t!("settings.color_filters_kind"),
            &any,
            &t!("settings.color_filters_only_folders"),
            &t!("settings.color_filters_files_only"),
            &mut rule.attributes.is_dir,
            true,
        );
        changed |= tri_state(
            ui,
            &t!("settings.color_filters_only_hidden"),
            &any,
            &t!("settings.color_filters_only_hidden"),
            &t!("settings.color_filters_visible_only"),
            &mut rule.attributes.hidden,
            true,
        );
        changed |= tri_state(
            ui,
            &t!("settings.color_filters_only_system"),
            &any,
            &t!("settings.color_filters_only_system"),
            &t!("settings.color_filters_regular_only"),
            &mut rule.attributes.system,
            true,
        );

        ui.add_space(6.0);
        egui::Grid::new("color_rule_limits")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                label(ui, &t!("settings.color_filters_size"));
                ui.vertical(|ui| {
                    changed |= optional_kb(
                        ui,
                        &t!("settings.color_filters_min_size"),
                        &mut rule.min_size,
                        0,
                    );
                    changed |= optional_kb(
                        ui,
                        &t!("settings.color_filters_max_size"),
                        &mut rule.max_size,
                        1_024,
                    );
                });
                ui.end_row();

                label(ui, &t!("settings.color_filters_freshness"));
                changed |= optional_minutes(ui, &mut rule.modified_within_secs);
                ui.end_row();

                label(ui, &t!("settings.color_filters_git"));
                changed |= git_status_combo(ui, rule);
                ui.end_row();
            });
    });
    ui.add_space(10.0);
    changed
}

/// Цвет: палитра-пресеты, точный HEX и пипетка.
fn color_card(ui: &mut egui::Ui, rule: &mut ColorRule) -> bool {
    let mut changed = false;
    settings_ui::card_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            egui::RichText::new(t!("settings.color_filters_color").to_string())
                .size(13.0)
                .strong()
                .color(theme::text_color(ui.ctx())),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            for preset in PRESET_COLORS {
                let selected = rule.color.eq_ignore_ascii_case(preset);
                let color = mtt_workspace_ui::parse_hex(preset)
                    .map_or(egui::Color32::GRAY, |[r, g, b]| egui::Color32::from_rgb(r, g, b));
                if ui
                    .add(
                        egui::Button::new(egui::RichText::new("      ").color(color))
                            .selected(selected)
                            .min_size(egui::vec2(26.0, 22.0)),
                    )
                    .clicked()
                {
                    rule.color = preset.to_string();
                    changed = true;
                }
            }
            ui.add_space(6.0);
            let mut rgb = mtt_workspace_ui::parse_hex(&rule.color).unwrap_or([0xE0, 0x5B, 0x5B]);
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                rule.color = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                changed = true;
            }
            if settings_ui::text_edit(ui, 84.0, &mut rule.color).changed() {
                changed = true;
            }
        });

        ui.add_space(10.0);
        let preview_color = mtt_workspace_ui::parse_hex(&rule.color)
            .map_or(theme::text_color(ui.ctx()), |[r, g, b]| {
                egui::Color32::from_rgb(r, g, b)
            });
        ui.label(
            egui::RichText::new(if rule.name.trim().is_empty() {
                t!("settings.color_filters_untitled").to_string()
            } else {
                rule.name.clone()
            })
            .size(13.0)
            .color(preview_color),
        );
    });
    changed
}

fn label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text.to_string())
            .size(12.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
}

fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Три состояния: «любой», «только X», «только Y».
fn tri_state(
    ui: &mut egui::Ui,
    title: &str,
    any: &str,
    yes: &str,
    no: &str,
    value: &mut Option<bool>,
    allow_clear: bool,
) -> bool {
    let mut changed = false;
    let selected = match *value {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    };
    ui.horizontal(|ui| {
        ui.set_min_width(150.0);
        label(ui, title);
        let labels = [any, yes, no];
        if let Some(index) = settings_ui::segmented_choice(ui, &labels, selected) {
            *value = match index {
                0 if allow_clear => None,
                1 => Some(true),
                _ => Some(false),
            };
            changed = true;
        }
    });
    ui.add_space(6.0);
    changed
}

/// Размер в килобайтах с включением/выключением предела.
fn optional_kb(ui: &mut egui::Ui, title: &str, value: &mut Option<u64>, default_kb: u64) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut on = value.is_some();
        if settings_ui::toggle_switch(ui, &mut on, title).changed() {
            *value = on.then_some(default_kb * 1_024);
            changed = true;
        }
        let mut kb = value.map_or(default_kb, |bytes| bytes / 1_024);
        let response = ui
            .add_enabled(
                on,
                egui::DragValue::new(&mut kb)
                    .range(0..=1_048_576)
                    .speed(1)
                    .suffix(" KB"),
            )
            .on_hover_text(title);
        if response.changed() {
            *value = Some(kb * 1_024);
            changed = true;
        }
        if !on {
            label(ui, title);
        }
    });
    changed
}

/// Свежесть: «изменён за последние N минут».
fn optional_minutes(ui: &mut egui::Ui, value: &mut Option<u64>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let mut on = value.is_some();
        if settings_ui::toggle_switch(ui, &mut on, &t!("settings.color_filters_freshness")).changed()
        {
            *value = on.then_some(60 * 60);
            changed = true;
        }
        let mut minutes = value.map_or(60, |secs| secs / 60);
        let response = ui
            .add_enabled(
                on,
                egui::DragValue::new(&mut minutes)
                    .range(1..=525_600)
                    .speed(5)
                    .suffix(" min"),
            )
            .on_hover_text(t!("settings.color_filters_freshness"));
        if response.changed() {
            *value = Some(minutes * 60);
            changed = true;
        }
        if !on {
            label(ui, &t!("settings.color_filters_freshness"));
        }
    });
    changed
}

fn git_status_combo(ui: &mut egui::Ui, rule: &mut ColorRule) -> bool {
    let mut changed = false;
    let current = rule.git_status;
    let selected_text = current.map_or_else(
        || t!("settings.color_filters_git_any").to_string(),
        super::git_label,
    );
    let mut next = current;
    egui::ComboBox::from_id_salt("color_rule_git_status")
        .selected_text(selected_text)
        .width(170.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut next, None, t!("settings.color_filters_git_any"));
            for status in [
                GitStatus::Clean,
                GitStatus::Modified,
                GitStatus::Untracked,
                GitStatus::Ignored,
                GitStatus::Added,
                GitStatus::Deleted,
            ] {
                ui.selectable_value(&mut next, Some(status), super::git_label(status));
            }
        });
    if next != current {
        rule.git_status = next;
        changed = true;
    }
    changed
}

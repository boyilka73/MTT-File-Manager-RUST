//! Вкладка «Цвета и фильтры»: визуальный конструктор правил раскраски строк.

use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui::{self, RichText};
use mtt_workspace_ui::{ColorRule, GitStatus, RuleInput};
use rust_i18n::t;

/// Пресеты цвета для быстрого выбора.
const PRESET_COLORS: [&str; 8] = [
    "#E05B5B", "#E08A3C", "#D9C24A", "#4FA85C", "#3F8FD9", "#8A6BD9", "#C05BA8", "#7A7A7A",
];

/// Визуальный конструктор правил и предпросмотр на тестовых строках.
pub fn render_color_filter_settings(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::section_header(
        ui,
        &t!("settings.color_filters"),
        &t!("settings.color_filters_description"),
    );

    let mut changed = false;
    let mut rules = std::mem::take(&mut app.workspace.rule_source);

    if rules.is_empty() {
        ui.label(
            RichText::new(t!("settings.color_filters_empty"))
                .color(theme::secondary_text_color(ui.ctx())),
        );
        ui.add_space(8.0);
    } else {
        let selected = app
            .workspace
            .color_rule_selection
            .min(rules.len().saturating_sub(1));
        app.workspace.color_rule_selection = selected;

        ui.horizontal_wrapped(|ui| {
            for (index, rule) in rules.iter().enumerate() {
                let label = if rule.name.trim().is_empty() {
                    t!("settings.color_filters_untitled").to_string()
                } else {
                    rule.name.clone()
                };
                let color = mtt_workspace_ui::parse_hex(&rule.color)
                    .map_or(egui::Color32::GRAY, |[r, g, b]| egui::Color32::from_rgb(r, g, b));
                let text = RichText::new(label).color(color).size(12.0);
                if ui
                    .selectable_label(index == selected, text)
                    .clicked()
                {
                    app.workspace.color_rule_selection = index;
                }
            }
        });
        ui.add_space(10.0);

        let mut remove = false;
        if let Some(rule) = rules.get_mut(selected) {
            changed |= render_rule_editor(ui, rule);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(t!("settings.color_filters_remove")).clicked() {
                    remove = true;
                }
            });
        }
        if remove {
            rules.remove(selected);
            app.workspace.color_rule_selection = 0;
            changed = true;
        }
    }

    if ui
        .button(t!("settings.color_filters_add"))
        .clicked()
    {
        let mut rule = ColorRule::default();
        rule.name = format!(
            "{} {}",
            t!("settings.color_filters_untitled"),
            rules.len() + 1
        );
        rules.push(rule);
        app.workspace.color_rule_selection = rules.len() - 1;
        changed = true;
    }

    ui.add_space(16.0);
    render_preview(ui, &rules);
    ui.add_space(12.0);

    if changed {
        match app.workspace.set_color_rules(rules.clone()) {
            Ok(()) => {}
            Err(error) => {
                app.notifications.warning(
                    t!("settings.color_filters_invalid", error = error.to_string()).to_string(),
                );
            }
        }
    }
    app.workspace.rule_source = rules;
}

/// Редактор одного правила: признаки, цвет и приоритет.
fn render_rule_editor(ui: &mut egui::Ui, rule: &mut ColorRule) -> bool {
    let mut changed = false;

    settings_ui::subsection_header(ui, &t!("settings.color_filters_rule"), "");
    egui::Grid::new("color_rule_grid")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label(t!("settings.color_filters_name"));
            if settings_ui::text_edit(ui, 220.0, &mut rule.name).changed() {
                changed = true;
            }
            ui.end_row();

            ui.label(t!("settings.color_filters_mask"));
            let mut mask = rule.mask.clone().unwrap_or_default();
            if settings_ui::text_edit(ui, 220.0, &mut mask).changed() {
                rule.mask = (!mask.trim().is_empty()).then(|| mask.trim().to_string());
                changed = true;
            }
            ui.end_row();

            ui.label(t!("settings.color_filters_regex"));
            let mut regex = rule.regex.clone().unwrap_or_default();
            if settings_ui::text_edit(ui, 220.0, &mut regex).changed() {
                rule.regex = (!regex.trim().is_empty()).then(|| regex.trim().to_string());
                changed = true;
            }
            ui.end_row();

            ui.label(t!("settings.color_filters_priority"));
            let mut priority = rule.priority;
            if ui.add(egui::DragValue::new(&mut priority).range(-100..=100)).changed() {
                rule.priority = priority;
                changed = true;
            }
            ui.end_row();

            ui.label(t!("settings.color_filters_enabled"));
            if ui.checkbox(&mut rule.enabled, "").changed() {
                changed = true;
            }
            ui.end_row();
        });

    ui.add_space(8.0);
    settings_ui::subsection_header(ui, &t!("settings.color_filters_attributes"), "");
    let mut only_folders = rule.attributes.is_dir == Some(true);
    if settings_ui::toggle_row(
        ui,
        &t!("settings.color_filters_only_folders"),
        &mut only_folders,
    ) {
        rule.attributes.is_dir = only_folders.then_some(true);
        changed = true;
    }

    ui.add_space(8.0);
    settings_ui::subsection_header(ui, &t!("settings.color_filters_git"), "");
    const STATUSES: [GitStatus; 6] = [
        GitStatus::Clean,
        GitStatus::Modified,
        GitStatus::Untracked,
        GitStatus::Ignored,
        GitStatus::Added,
        GitStatus::Deleted,
    ];
    let current = rule.git_status;
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(current.is_none(), t!("settings.color_filters_git_any"))
            .clicked()
        {
            rule.git_status = None;
            changed = true;
        }
        for status in STATUSES {
            if ui
                .selectable_label(current == Some(status), status.label())
                .clicked()
            {
                rule.git_status = Some(status);
                changed = true;
            }
        }
    });

    ui.add_space(8.0);
    settings_ui::subsection_header(ui, &t!("settings.color_filters_color"), "");
    ui.horizontal_wrapped(|ui| {
        for preset in PRESET_COLORS {
            let selected = rule.color.eq_ignore_ascii_case(preset);
            let color = mtt_workspace_ui::parse_hex(preset)
                .map_or(egui::Color32::GRAY, |[r, g, b]| egui::Color32::from_rgb(r, g, b));
            if ui
                .add(
                    egui::Button::new(RichText::new("      ").color(color))
                        .selected(selected)
                        .min_size(egui::vec2(28.0, 20.0)),
                )
                .clicked()
            {
                rule.color = preset.to_string();
                changed = true;
            }
        }
        if settings_ui::text_edit(ui, 90.0, &mut rule.color).changed() {
            changed = true;
        }
    });

    changed
}

/// Предпросмотр: применяет правила к нескольким тестовым строкам.
fn render_preview(ui: &mut egui::Ui, rules: &[ColorRule]) {
    settings_ui::subsection_header(ui, &t!("settings.color_filters_preview"), "");
    let compiled = mtt_workspace_ui::CompiledColorRules::from_rules(rules).ok();
    let now = mtt_workspace_ui::now_secs();
    let samples = [
        ("README.md", 4_096_u64, false),
        ("setup.exe", 84_000_000, false),
        ("src", 0, true),
        ("photo.jpg", 2_400_000, false),
    ];
    for (name, size, is_dir) in samples {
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
        ui.label(RichText::new(name).color(color).size(12.0));
    }
}

//! Вкладка «Цвета и фильтры»: список правил слева, редактор и предпросмотр справа.

use crate::app::ImageViewerApp;
use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui;
use mtt_workspace_ui::{ColorRule, GitStatus};
use rust_i18n::t;

mod editor;
mod layout;
mod list;
mod preview;

/// Пресеты нельзя удалять бесконечным потоком: UI не должен раздуваться.
const MAX_RULES: usize = 128;

pub fn render_color_filter_settings(ui: &mut egui::Ui, app: &mut ImageViewerApp) {
    settings_ui::section_header(
        ui,
        &t!("settings.color_filters"),
        &t!("settings.color_filters_description"),
    );

    let mut rules = std::mem::take(&mut app.workspace.rule_source);
    if rules.is_empty() {
        rules.push(ColorRule::default());
    }
    let mut changed = false;

    let selected = app
        .workspace
        .color_rule_selection
        .min(rules.len().saturating_sub(1));
    app.workspace.color_rule_selection = selected;

    layout::show(ui, |ui, pane, height| match pane {
        layout::Pane::List => {
            let response = list::show(ui, &rules, selected, height);
            if let Some(index) = response.selected {
                app.workspace.color_rule_selection = index;
            }
            if response.add && rules.len() < MAX_RULES {
                let rule = ColorRule {
                    name: format!(
                        "{} {}",
                        t!("settings.color_filters_untitled"),
                        rules.len() + 1
                    ),
                    ..Default::default()
                };
                rules.push(rule);
                app.workspace.color_rule_selection = rules.len() - 1;
                changed = true;
            }
        }
        layout::Pane::Details => {
            if let Some(rule) = rules.get_mut(selected) {
                changed |= editor::show(ui, rule, height * 0.72);
                ui.add_space(10.0);
                delete_row(ui, selected, &mut rules, &mut changed);
                preview::show(ui, &rules, height * 0.24);
            } else {
                ui.label(
                    egui::RichText::new(t!("settings.color_filters_no_selection").to_string())
                        .size(12.0)
                        .color(theme::secondary_text_color(ui.ctx())),
                );
            }
        }
    });

    if changed {
        match app.workspace.set_color_rules(rules.clone()) {
            Ok(()) => {}
            Err(error) => app.notifications.warning(
                t!("settings.color_filters_invalid", error = error.to_string()).to_string(),
            ),
        }
    }
    app.workspace.rule_source = rules;
}

/// Удаление выбранного правила.
fn delete_row(
    ui: &mut egui::Ui,
    selected: usize,
    rules: &mut Vec<ColorRule>,
    changed: &mut bool,
) {
    if rules.len() <= 1 {
        return;
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if ui
            .add(egui::Button::new(
                egui::RichText::new(t!("settings.color_filters_remove").to_string()).size(12.0),
            ))
            .clicked()
        {
            rules.remove(selected);
            *changed = true;
        }
    });
}

/// Локализованная подпись Git-статуса.
fn git_label(status: GitStatus) -> String {
    let key = match status {
        GitStatus::Clean => "settings.color_filters_git_clean",
        GitStatus::Modified => "settings.color_filters_git_modified",
        GitStatus::Untracked => "settings.color_filters_git_untracked",
        GitStatus::Ignored => "settings.color_filters_git_ignored",
        GitStatus::Added => "settings.color_filters_git_added",
        GitStatus::Deleted => "settings.color_filters_git_deleted",
    };
    t!(key).to_string()
}

/// Размер строкой без лишних дробей.
fn format_size(bytes: u64) -> String {
    const KB: f64 = 1_024.0;
    const MB: f64 = KB * 1_024.0;
    let value = bytes as f64;
    if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_formatted_compactly() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(4_096), "4 KB");
        assert_eq!(format_size(84_000_000), "80.1 MB");
    }

    #[test]
    fn every_git_status_has_a_translation() {
        for status in [
            GitStatus::Clean,
            GitStatus::Modified,
            GitStatus::Untracked,
            GitStatus::Ignored,
            GitStatus::Added,
            GitStatus::Deleted,
        ] {
            let label = git_label(status);
            assert!(!label.is_empty());
        }
    }
}

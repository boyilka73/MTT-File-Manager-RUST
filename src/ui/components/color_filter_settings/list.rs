//! Список правил раскраски: строки с цветом и краткой сводкой условий.

use crate::ui::theme;
use eframe::egui;
use mtt_workspace_ui::ColorRule;
use rust_i18n::t;

/// Что пользователь сделал в списке за этот кадр.
#[derive(Default)]
pub(super) struct Response {
    pub selected: Option<usize>,
    pub add: bool,
}

pub(super) fn show(
    ui: &mut egui::Ui,
    rules: &[ColorRule],
    selected: usize,
    height: f32,
) -> Response {
    let mut response = Response::default();
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(t!("settings.color_filters_rules_count", count = rules.len()).to_string())
                .size(12.0)
                .color(theme::secondary_text_color(ui.ctx())),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            response.add = ui
                .add(egui::Button::new(
                    egui::RichText::new(t!("settings.color_filters_add").to_string()).size(12.0),
                ))
                .clicked();
        });
    });
    ui.add_space(6.0);

    if rules.is_empty() {
        ui.label(
            egui::RichText::new(t!("settings.color_filters_empty").to_string())
                .size(12.0)
                .color(theme::secondary_text_color(ui.ctx())),
        );
        return response;
    }

    egui::ScrollArea::vertical()
        .id_salt("color_rule_list")
        .max_height((height - 44.0).max(80.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, rule) in rules.iter().enumerate() {
                if row(ui, rule, index == selected).clicked() {
                    response.selected = Some(index);
                }
                ui.add_space(6.0);
            }
        });
    response
}

/// Строка правила: цветная метка, имя и сводка условий.
fn row(ui: &mut egui::Ui, rule: &ColorRule, selected: bool) -> egui::Response {
    let name = if rule.name.trim().is_empty() {
        t!("settings.color_filters_untitled").to_string()
    } else {
        rule.name.clone()
    };
    let summary = condition_summary(rule);
    let color = mtt_workspace_ui::parse_hex(&rule.color)
        .map_or(egui::Color32::GRAY, |[r, g, b]| egui::Color32::from_rgb(r, g, b));

    let height = 42.0;
    let response = ui.add_sized(
        [ui.available_width(), height],
        egui::Button::new("")
            .selected(selected)
            .frame_when_inactive(false),
    );
    if !ui.is_rect_visible(response.rect) {
        return response;
    }
    let rect = response.rect.shrink2(egui::vec2(10.0, 6.0));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.circle_filled(
        egui::pos2(rect.left() + 5.0, rect.center().y),
        5.0,
        if rule.enabled {
            color
        } else {
            color.gamma_multiply(0.4)
        },
    );
    let text_left = rect.left() + 18.0;
    let width = (rect.right() - text_left).max(0.0);
    let title = truncated(ui, &name, 13.0, theme::text_color(ui.ctx()), width);
    painter.galley(egui::pos2(text_left, rect.top()), title, theme::text_color(ui.ctx()));
    if !summary.is_empty() {
        let muted = theme::secondary_text_color(ui.ctx());
        let summary = truncated(ui, &summary, 11.0, muted, width);
        painter.galley(egui::pos2(text_left, rect.top() + 18.0), summary, muted);
    }
    response
}

fn truncated(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        egui::FontId::proportional(size),
        color,
        width.max(0.0),
    );
    job.wrap.max_rows = 1;
    ui.painter().layout_job(job)
}

/// Краткая сводка: маска, регулярка, размер, атрибуты.
pub(super) fn condition_summary(rule: &ColorRule) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(mask) = rule.mask.as_deref() {
        parts.push(mask.to_string());
    }
    if rule.regex.is_some() {
        parts.push("regex".to_string());
    }
    match (rule.min_size, rule.max_size) {
        (Some(min), Some(max)) => parts.push(format!("{}-{} KB", min / 1024, max / 1024)),
        (Some(min), None) => parts.push(format!(">= {} KB", min / 1024)),
        (None, Some(max)) => parts.push(format!("<= {} KB", max / 1024)),
        (None, None) => {}
    }
    if rule.attributes.is_dir == Some(true) {
        parts.push(t!("settings.color_filters_only_folders").to_string());
    } else if rule.attributes.is_dir == Some(false) {
        parts.push(t!("settings.color_filters_files_only").to_string());
    }
    if rule.attributes.hidden.is_some() {
        parts.push(t!("settings.color_filters_only_hidden").to_string());
    }
    if rule.attributes.system.is_some() {
        parts.push(t!("settings.color_filters_only_system").to_string());
    }
    if let Some(status) = rule.git_status {
        parts.push(super::git_label(status).to_string());
    }
    if !rule.enabled {
        parts.push("—".to_string());
    }
    parts.join(" · ")
}

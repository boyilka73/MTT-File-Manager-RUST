//! Вкладка «Темы»: пресеты, покраска элементов, плотность и импорт/экспорт.

use crate::app::ImageViewerApp;
use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui::{self, RichText};
use mtt_workspace_ui::{Rgba, Theme, ThemeElement, ThemePreset};
use rust_i18n::t;

mod transfer;

/// Вкладка «Темы»: пресеты, элементы, плотность, импорт/экспорт.
pub fn render_theme_settings_page(ui: &mut egui::Ui, app: &mut ImageViewerApp) {
    settings_ui::section_header(
        ui,
        &t!("settings.themes_page"),
        &t!("settings.themes_description"),
    );

    render_presets(ui, app);
    render_elements(ui, app);
    render_density(ui, app);
    ui.add_space(14.0);
    transfer::show(ui, app);
}

/// Пресеты: карточка с образцом палитры, одно нажатие — вся тема.
fn render_presets(ui: &mut egui::Ui, app: &mut ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_presets"), "");
    ui.label(
        RichText::new(t!("settings.themes_presets_hint").to_string())
            .size(12.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
    ui.add_space(8.0);

    let mut requested = None;
    let active_name = app.workspace.theme.active().name.clone();

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
        for preset in ThemePreset::ALL {
            let active = active_name == preset.name();
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(160.0, 78.0),
                egui::Sense::click(),
            );
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if ui.is_rect_visible(rect) {
                paint_preset(ui, rect, preset, active, response.hovered());
            }
            if response.clicked() {
                requested = Some(preset);
            }
        }
    });

    if let Some(preset) = requested {
        app.workspace.theme.apply_preset(preset);
        app.workspace.persist_theme();
        // Пресет сразу уходит в визуал и режим окна — без перезапуска.
        crate::ui::theme::apply_theme_definition(ui.ctx(), app.workspace.theme.active());
        app.theme_mode = preset_theme_mode(preset);
        app.ui_ctx.request_repaint();
    }
}

/// Тёмный ли пресет: от этого зависит системный режим окна.
fn preset_theme_mode(preset: ThemePreset) -> crate::app::navigation_state::ThemeMode {
    use crate::app::navigation_state::ThemeMode;
    match preset {
        ThemePreset::Windows11Light => ThemeMode::Light,
        ThemePreset::Windows11Dark => ThemeMode::Dark,
        ThemePreset::Mica | ThemePreset::Acrylic | ThemePreset::HighContrast => {
            if Theme::preset(preset).dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            }
        }
    }
}

/// Карточка пресета: мини-макет окна в цветах палитры.
fn paint_preset(
    ui: &egui::Ui,
    rect: egui::Rect,
    preset: ThemePreset,
    active: bool,
    hovered: bool,
) {
    let preview = Theme::preset(preset);
    let window = to_color(preview.style(ThemeElement::WindowBackground).normal);
    let sidebar = to_color(preview.style(ThemeElement::SidebarBackground).normal);
    let accent = to_color(preview.style(ThemeElement::Accent).normal);
    let text = to_color(preview.style(ThemeElement::TextPrimary).normal);
    let border = theme::palette::border(ui.ctx(), egui::Color32::from_gray(80));
    let painter = ui.painter();

    let fill = if hovered {
        theme::palette::raised(ui.ctx(), egui::Color32::from_gray(62))
    } else {
        theme::palette::raised(ui.ctx(), egui::Color32::from_gray(50))
    };
    let stroke = if active {
        egui::Stroke::new(1.5, theme::accent_color(ui.ctx()))
    } else {
        egui::Stroke::new(1.0, border)
    };
    painter.rect(rect, 8.0, fill, stroke, egui::StrokeKind::Inside);

    let preview_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(10.0, 10.0),
        egui::vec2(rect.width() - 20.0, 40.0),
    );
    painter.rect_filled(preview_rect, 5.0, window);
    painter.rect_filled(
        egui::Rect::from_min_size(preview_rect.min, egui::vec2(14.0, preview_rect.height())),
        5.0,
        sidebar,
    );
    painter.rect_filled(
        egui::Rect::from_min_size(
            preview_rect.min + egui::vec2(20.0, 8.0),
            egui::vec2(preview_rect.width() - 30.0, 5.0),
        ),
        2.0,
        accent,
    );
    for line in 0..3 {
        let y = preview_rect.min.y + 20.0 + line as f32 * 7.0;
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(preview_rect.min.x + 20.0, y),
                egui::vec2((preview_rect.width() - 34.0) * 0.6, 3.0),
            ),
            1.5,
            text.gamma_multiply(0.5),
        );
    }

    let label = preset.name();
    let galley = painter.layout_no_wrap(
        label.to_string(),
        egui::FontId::proportional(12.0),
        theme::text_color(ui.ctx()),
    );
    let label_y = preview_rect.bottom() + 8.0;
    painter.galley(
        egui::pos2(rect.left() + 10.0, label_y),
        galley.clone(),
        theme::text_color(ui.ctx()),
    );
    if active {
        let badge = painter.layout_no_wrap(
            t!("settings.themes_active").to_string(),
            egui::FontId::proportional(10.0),
            theme::accent_color(ui.ctx()),
        );
        let x = rect.right() - 10.0 - badge.size().x;
        if x > rect.left() + 10.0 + galley.size().x + 4.0 {
            painter.galley(
                egui::pos2(x, label_y + 1.0),
                badge,
                theme::accent_color(ui.ctx()),
            );
        }
    }
}

/// Покраска элементов: цвет, прозрачность и радиус, по карточкам в две колонки.
fn render_elements(ui: &mut egui::Ui, app: &mut ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_elements"), "");
    ui.label(
        RichText::new(t!("settings.themes_elements_hint").to_string())
            .size(12.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
    ui.add_space(8.0);

    let two_columns = ui.available_width() >= 520.0;
    let mut pending: Option<(ThemeElement, mtt_workspace_ui::ElementStyle)> = None;

    let mut draw = |ui: &mut egui::Ui, element: ThemeElement| {
        let style = pending
            .as_ref()
            .filter(|(pending_element, _)| *pending_element == element)
            .map(|(_, style)| style.clone())
            .unwrap_or_else(|| app.workspace.theme.active().style(element));
        if let Some(updated) = element_row(ui, element, style) {
            pending = Some((element, updated));
        }
    };

    if two_columns {
        let mut elements = ThemeElement::ALL.iter().copied();
        while let Some(left) = elements.next() {
            ui.horizontal_top(|ui| {
                let width = (ui.available_width() - 10.0) * 0.5;
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        draw(ui, left);
                    },
                );
                if let Some(right) = elements.next() {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            draw(ui, right);
                        },
                    );
                }
            });
            ui.add_space(6.0);
        }
    } else {
        for element in ThemeElement::ALL {
            draw(ui, element);
            ui.add_space(6.0);
        }
    }

    if let Some((element, style)) = pending.take() {
        app.workspace.theme.active_mut().set_element_style(element, style);
        app.workspace.persist_theme();
        crate::ui::theme::apply_theme_definition(ui.ctx(), app.workspace.theme.active());
        app.ui_ctx.request_repaint();
    }
}

/// Одна строка элемента: образец цвета, подпись, прозрачность и скругление.
fn element_row(
    ui: &mut egui::Ui,
    element: ThemeElement,
    mut style: mtt_workspace_ui::ElementStyle,
) -> Option<mtt_workspace_ui::ElementStyle> {
    let mut dirty = false;
    let name = element_label(element);
    let mut rgb = [style.normal.r, style.normal.g, style.normal.b];

    settings_ui::row_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                style.normal = Rgba::rgb(rgb[0], rgb[1], rgb[2]);
                dirty = true;
            }
            ui.label(
                RichText::new(name)
                    .size(12.0)
                    .color(theme::text_color(ui.ctx())),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut alpha = style.alpha;
                if ui
                    .add(
                        egui::DragValue::new(&mut alpha)
                            .range(0.0..=1.0)
                            .speed(0.01)
                            .fixed_decimals(2)
                            .prefix("\u{03B1} "),
                    )
                    .on_hover_text(t!("settings.themes_element_alpha"))
                    .changed()
                {
                    style.alpha = alpha.clamp(0.0, 1.0);
                    dirty = true;
                }
                let mut radius = style.corner_radius;
                if ui
                    .add(
                        egui::DragValue::new(&mut radius)
                            .range(0.0..=24.0)
                            .speed(0.5)
                            .fixed_decimals(0)
                            .prefix("r "),
                    )
                    .on_hover_text(t!("settings.themes_element_radius"))
                    .changed()
                {
                    style.corner_radius = radius.clamp(0.0, 24.0);
                    dirty = true;
                }
            });
        });
    });
    dirty.then_some(style)
}

/// Плотность: строки формы вместо сырой сетки.
fn render_density(ui: &mut egui::Ui, app: &mut ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_density"), "");
    ui.label(
        RichText::new(t!("settings.themes_density_hint").to_string())
            .size(12.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
    ui.add_space(8.0);

    let mut density = app.workspace.theme.active().density;
    let mut changed = false;
    let fields: [(&str, &mut u32, u32, u32); 6] = [
        (&t!("settings.themes_row_height"), &mut density.row_height_px, 16, 64),
        (&t!("settings.themes_cell_padding"), &mut density.cell_padding_px, 0, 24),
        (&t!("settings.themes_icon_size"), &mut density.icon_size_px, 12, 128),
        (&t!("settings.themes_grid_gap"), &mut density.grid_gap_px, 0, 32),
        (&t!("settings.themes_indent"), &mut density.indent_px, 0, 64),
        (&t!("settings.themes_tab_height"), &mut density.tab_height_px, 20, 64),
    ];
    for (label, value, min, max) in fields {
        settings_ui::row_frame(ui.ctx()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(label.to_string())
                        .size(12.0)
                        .color(theme::text_color(ui.ctx())),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::DragValue::new(value)
                                .range(min..=max)
                                .speed(1)
                                .suffix(" px"),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });
            });
        });
        ui.add_space(6.0);
    }

    if changed {
        app.workspace.theme.active_mut().density = density.sanitized();
        app.workspace.persist_theme();
        app.ui_ctx.request_repaint();
    }
}

/// Локализованная подпись элемента темы.
fn element_label(element: ThemeElement) -> String {
    let key = match element {
        ThemeElement::WindowBackground => "settings.theme_el_window_background",
        ThemeElement::SidebarBackground => "settings.theme_el_sidebar_background",
        ThemeElement::ListBackground => "settings.theme_el_list_background",
        ThemeElement::RowHovered => "settings.theme_el_row_hovered",
        ThemeElement::RowSelected => "settings.theme_el_row_selected",
        ThemeElement::HeaderBackground => "settings.theme_el_header_background",
        ThemeElement::ToolbarBackground => "settings.theme_el_toolbar_background",
        ThemeElement::StatusBarBackground => "settings.theme_el_status_bar_background",
        ThemeElement::AddressBarBackground => "settings.theme_el_address_bar_background",
        ThemeElement::TabActive => "settings.theme_el_tab_active",
        ThemeElement::TabInactive => "settings.theme_el_tab_inactive",
        ThemeElement::Accent => "settings.theme_el_accent",
        ThemeElement::TextPrimary => "settings.theme_el_text_primary",
        ThemeElement::TextSecondary => "settings.theme_el_text_secondary",
        ThemeElement::Border => "settings.theme_el_border",
        ThemeElement::PanelDivider => "settings.theme_el_panel_divider",
        ThemeElement::Scrollbar => "settings.theme_el_scrollbar",
        ThemeElement::PreviewBackground => "settings.theme_el_preview_background",
    };
    t!(key).to_string()
}

fn to_color(rgba: Rgba) -> egui::Color32 {
    egui::Color32::from_rgb(rgba.r, rgba.g, rgba.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_element_has_a_localized_label() {
        for element in ThemeElement::ALL {
            let label = element_label(element);
            assert!(!label.is_empty());
            assert_ne!(label, element.key(), "labels must not fall back to raw keys");
        }
    }

    #[test]
    fn presets_expose_distinct_preview_colors() {
        let light = Theme::preset(ThemePreset::Windows11Light);
        let dark = Theme::preset(ThemePreset::Windows11Dark);
        assert_ne!(
            to_color(light.style(ThemeElement::WindowBackground).normal),
            to_color(dark.style(ThemeElement::WindowBackground).normal)
        );
    }
}

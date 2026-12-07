//! Вкладка «Темы»: визуальный редактор нативного `ThemeManager`.

use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui::{self, RichText};
use mtt_workspace_ui::{Rgba, ThemeElement, ThemeFormat, ThemePreset};
use rust_i18n::t;

/// Вкладка «Темы»: пресеты, покраска элементов, плотность, импорт/экспорт.
pub fn render_theme_settings_page(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::section_header(
        ui,
        &t!("settings.themes_page"),
        &t!("settings.themes_description"),
    );

    render_presets(ui, app);
    ui.add_space(14.0);
    render_elements(ui, app);
    ui.add_space(14.0);
    render_density(ui, app);
    ui.add_space(14.0);
    render_transfer(ui, app);
}

/// Пресеты: одно нажатие меняет всю палитру.
fn render_presets(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_presets"), "");
    let mut requested = None;
    ui.horizontal_wrapped(|ui| {
        for preset in ThemePreset::ALL {
            let active = app.workspace.theme.active().name == preset.name();
            if ui
                .add(
                    egui::Button::new(RichText::new(preset.name()).size(12.0))
                        .selected(active)
                        .min_size(egui::vec2(120.0, 24.0)),
                )
                .clicked()
            {
                requested = Some(preset);
            }
        }
    });
    if let Some(preset) = requested {
        app.workspace.theme.apply_preset(preset);
        app.workspace.persist_theme();
        app.notifications
            .info(t!("settings.themes_applied", name = preset.name()).to_string());
    }
}

/// Покраска каждого элемента: цвет, прозрачность и радиус.
fn render_elements(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_elements"), "");
    let mut changed = false;
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for element in ThemeElement::ALL {
                let mut style = app.workspace.theme.active().style(element);
                let mut rgb = [style.normal.r, style.normal.g, style.normal.b];
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(element.key())
                            .size(12.0)
                            .color(theme::secondary_text_color(ui.ctx())),
                    );
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        style.normal = Rgba::rgb(rgb[0], rgb[1], rgb[2]);
                        changed = true;
                    }
                    let mut alpha = style.alpha;
                    if ui
                        .add(
                            egui::DragValue::new(&mut alpha)
                                .range(0.0..=1.0)
                                .speed(0.01)
                                .fixed_decimals(2),
                        )
                        .changed()
                    {
                        style.alpha = alpha.clamp(0.0, 1.0);
                        changed = true;
                    }
                    let mut radius = style.corner_radius;
                    if ui
                        .add(egui::DragValue::new(&mut radius).range(0.0..=24.0).speed(0.5))
                        .changed()
                    {
                        style.corner_radius = radius.clamp(0.0, 24.0);
                        changed = true;
                    }
                });
                if changed {
                    app.workspace.theme.active_mut().set_element_style(element, style);
                }
            }
        });
    if changed {
        app.workspace.persist_theme();
        ui.ctx().request_repaint();
    }
}

/// Плотность сетки до пикселя.
fn render_density(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_density"), "");
    let mut density = app.workspace.theme.active().density;
    let mut changed = false;
    let labels = [
        t!("settings.themes_row_height").to_string(),
        t!("settings.themes_cell_padding").to_string(),
        t!("settings.themes_icon_size").to_string(),
        t!("settings.themes_grid_gap").to_string(),
        t!("settings.themes_indent").to_string(),
        t!("settings.themes_tab_height").to_string(),
    ];
    egui::Grid::new("theme_density_grid")
        .num_columns(2)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            let mut fields: [&mut u32; 6] = [
                &mut density.row_height_px,
                &mut density.cell_padding_px,
                &mut density.icon_size_px,
                &mut density.grid_gap_px,
                &mut density.indent_px,
                &mut density.tab_height_px,
            ];
            for (label, value) in labels.iter().zip(fields.iter_mut()) {
                ui.label(RichText::new(label).size(12.0));
                if ui.add(egui::DragValue::new(*value).speed(1)).changed() {
                    changed = true;
                }
                ui.end_row();
            }
        });
    if changed {
        let sanitized = density.sanitized();
        app.workspace.theme.active_mut().density = sanitized;
        app.workspace.persist_theme();
    }
}

/// Импорт и экспорт темы в один клик.
fn render_transfer(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_transfer"), "");
    ui.horizontal_wrapped(|ui| {
        if ui.button(t!("settings.themes_export_toml")).clicked() {
            export_theme(app, ThemeFormat::Toml);
        }
        if ui.button(t!("settings.themes_export_yaml")).clicked() {
            export_theme(app, ThemeFormat::Yaml);
        }
        if ui.button(t!("settings.themes_import")).clicked() {
            import_theme(app);
        }
        if ui.button(t!("settings.themes_reset")).clicked() {
            app.workspace
                .theme
                .apply_preset(ThemePreset::Windows11Light);
            app.workspace.persist_theme();
            app.notifications
                .info(t!("settings.themes_reset_done").to_string());
        }
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new(t!("settings.themes_transfer_hint"))
            .size(11.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
}

fn export_theme(app: &mut crate::app::ImageViewerApp, format: ThemeFormat) {
    let (extension, filter) = match format {
        ThemeFormat::Toml => ("toml", "TOML"),
        ThemeFormat::Yaml => ("yaml", "YAML"),
    };
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(format!("theme.{extension}"))
        .add_filter(filter, &[extension])
        .save_file()
    else {
        return;
    };
    let source = match app.workspace.theme.export(format) {
        Ok(source) => source,
        Err(error) => {
            app.notifications.warning(
                t!("settings.themes_export_failed", error = error.to_string()).to_string(),
            );
            return;
        }
    };
    match std::fs::write(&path, source) {
        Ok(()) => app.notifications.info(
            t!("settings.themes_export_done", path = path.display().to_string()).to_string(),
        ),
        Err(error) => app
            .notifications
            .warning(t!("settings.themes_export_failed", error = error.to_string()).to_string()),
    }
}

fn import_theme(app: &mut crate::app::ImageViewerApp) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Theme", &["toml", "yaml", "yml"])
        .pick_file()
    else {
        return;
    };
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            app.notifications
                .warning(t!("settings.themes_import_failed", error = error.to_string()).to_string());
            return;
        }
    };
    let format = ThemeFormat::from_path(&path);
    match app.workspace.theme.import(&source, format) {
        Ok(()) => {
            app.workspace.persist_theme();
            app.notifications
                .info(t!("settings.themes_import_done").to_string());
            ui_repaint(app);
        }
        Err(error) => app
            .notifications
            .warning(t!("settings.themes_import_failed", error = error.to_string()).to_string()),
    }
}

fn ui_repaint(app: &crate::app::ImageViewerApp) {
    app.ui_ctx.request_repaint();
}

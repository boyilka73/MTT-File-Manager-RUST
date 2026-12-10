//! Импорт и экспорт темы: TOML/YAML и сброс к Windows 11 Light.

use crate::app::ImageViewerApp;
use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui::{self, RichText};
use mtt_workspace_ui::{ThemeFormat, ThemePreset};
use rust_i18n::t;

pub(super) fn show(ui: &mut egui::Ui, app: &mut ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.themes_transfer"), "");
    settings_ui::card_frame(ui.ctx()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if ui.button(t!("settings.themes_export_toml")).clicked() {
                export(app, ThemeFormat::Toml);
            }
            if ui.button(t!("settings.themes_export_yaml")).clicked() {
                export(app, ThemeFormat::Yaml);
            }
            if ui.button(t!("settings.themes_import")).clicked() {
                import(app);
            }
            if ui.button(t!("settings.themes_reset")).clicked() {
                app.workspace.theme.apply_preset(ThemePreset::Windows11Light);
                app.workspace.persist_theme();
                app.notifications
                    .info(t!("settings.themes_reset_done").to_string());
                app.ui_ctx.request_repaint();
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(t!("settings.themes_transfer_hint").to_string())
                .size(11.0)
                .color(theme::secondary_text_color(ui.ctx())),
        );
    });
}

fn export(app: &mut ImageViewerApp, format: ThemeFormat) {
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

fn import(app: &mut ImageViewerApp) {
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
    match app
        .workspace
        .theme
        .import(&source, ThemeFormat::from_path(&path))
    {
        Ok(()) => {
            app.workspace.persist_theme();
            app.notifications
                .info(t!("settings.themes_import_done").to_string());
            app.ui_ctx.request_repaint();
        }
        Err(error) => app
            .notifications
            .warning(t!("settings.themes_import_failed", error = error.to_string()).to_string()),
    }
}

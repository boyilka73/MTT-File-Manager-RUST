//! Запросы тулбара `Quadro-View` и их применение к состоянию.

use crate::app::ImageViewerApp;
use eframe::egui;
use mtt_workspace_ui::GridPreset;
use rust_i18n::t;
/// Что пользователь потребовал от тулбара за этот кадр.
#[derive(Default)]
pub(super) struct ToolbarRequest {
    pub preset: Option<GridPreset>,
    pub custom_grid: Option<(usize, usize)>,
    pub load: Option<String>,
    pub save: Option<String>,
    pub edit: Option<String>,
    pub delete: Option<String>,
}

impl ToolbarRequest {
    /// Применяет запросы; каждое действие уведомляет или пишет в лог само.
    pub(super) fn apply(self, app: &mut ImageViewerApp) {
        if let Some(preset) = self.preset {
            app.workspace.apply_preset(preset);
            app.workspace.persist_session();
        }
        if let Some((columns, rows)) = self.custom_grid {
            match app.workspace.apply_custom_grid(columns, rows) {
                Ok(()) => app.notifications.info(
                    t!("workspace.grid_applied", columns = columns, rows = rows).to_string(),
                ),
                Err(error) => app
                    .notifications
                    .warning(t!("workspace.grid_failed", error = error.to_string()).to_string()),
            }
            app.workspace.persist_session();
        }
        if let Some(name) = self.edit {
            // Имя попадает в поле: «Сохранить» перезапишет ту же схему.
            app.workspace.name_input = name;
        }
        if let Some(name) = self.load {
            match app.workspace.load_workspace(&name) {
                Ok(()) => app
                    .notifications
                    .info(t!("workspace.loaded", name = name).to_string()),
                Err(error) => app.notifications.warning(
                    t!("workspace.load_failed", error = error.to_string()).to_string(),
                ),
            }
            app.workspace.persist_session();
        }
        if let Some(name) = self.save {
            let existed = app.workspace.workspace_exists(&name);
            match app.workspace.save_workspace(&name) {
                Ok(()) => {
                    let key = if existed {
                        "workspace.overwritten"
                    } else {
                        "workspace.saved"
                    };
                    app.notifications.info(t!(key, name = name).to_string());
                    app.workspace.refresh_preset_names();
                }
                Err(error) => app.notifications.warning(
                    t!("workspace.save_failed", error = error.to_string()).to_string(),
                ),
            }
        }
        if let Some(name) = self.delete {
            app.workspace.pending_delete = Some(name);
        }
    }
}

/// Открывает окно подтверждения удаления пресета.
pub(super) fn delete_confirmation(app: &mut ImageViewerApp, ctx: &egui::Context) {
    let Some(name) = app.workspace.pending_delete.clone() else {
        return;
    };
    let response = egui::Modal::new(egui::Id::new("quadro_delete_preset"))
        .frame(
            egui::Frame::window(&ctx.global_style())
                .inner_margin(20.0)
                .corner_radius(12.0),
        )
        .show(ctx, |ui| {
            ui.set_width((ctx.viewport_rect().width() - 80.0).clamp(220.0, 380.0));
            ui.label(
                egui::RichText::new(t!("workspace.delete_title"))
                    .size(15.0)
                    .strong()
                    .color(crate::ui::theme::text_color(ui.ctx())),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(t!("workspace.delete_body", name = name).to_string())
                    .size(12.0)
                    .color(crate::ui::theme::secondary_text_color(ui.ctx())),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(t!("workspace.delete"))
                            .min_size(egui::vec2(96.0, 26.0)),
                    )
                    .clicked()
                {
                    Some(true)
                } else if ui
                    .add(
                        egui::Button::new(t!("workspace.cancel"))
                            .min_size(egui::vec2(96.0, 26.0)),
                    )
                    .clicked()
                {
                    Some(false)
                } else {
                    None
                }
            })
            .inner
        });
    let confirmed = response.inner;
    if confirmed.is_some() || response.should_close() {
        app.workspace.pending_delete = None;
    }
    if confirmed == Some(true) {
        match app.workspace.delete_preset(&name) {
            Ok(()) => {
                app.workspace.refresh_preset_names();
                app.notifications
                    .info(t!("workspace.deleted", name = name).to_string());
            }
            Err(error) => app
                .notifications
                .warning(t!("workspace.delete_failed", error = error.to_string()).to_string()),
        }
    }
}

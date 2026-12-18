//! Horizontal batch rename dialog. Filesystem checks and execution stay in the app layer.

mod layout;
mod parameters;
mod preview;
mod reorder;
#[cfg(test)]
mod tests;
mod validation;

use super::settings_ui::{self, SettingsIcon};
use crate::app::batch_rename::{BatchRenameState, PreviewRow, RenameMode};
use crate::app::state::ImageViewerApp;
use crate::ui::theme;
use eframe::egui::{self, RichText};
use rust_i18n::t;
use std::path::Path;
use std::sync::Arc;

pub fn render_batch_rename_modal(app: &mut ImageViewerApp, ctx: &egui::Context) {
    // Результаты редактора и применения приходят асинхронно.
    if app.poll_buffer_editor() {
        ctx.request_repaint();
    }
    app.poll_buffer_apply();
    let Some(mut state) = app.batch_rename_state.take() else {
        return;
    };
    if layout::backdrop(ctx) || escape_cancels_dialog(ctx, state.editing_text) {
        return;
    }

    let opening = !state.window_size_initialized;
    let (rows, checks) =
        state.live_preview(|source, name| app.network_location_rename_filename(source, name));
    if checks.has_targets {
        ctx.request_repaint_after(checks.poll_interval());
    }
    let confirming = state.confirming_preview.is_some();
    let mut waiting = checks.waiting_for_new_target;
    let mut apply = false;
    let result = layout::window(ctx, opening).show(ctx, |ui| {
        state.window_size_initialized = true;
        let (changed, submit, cancel) = contents(
            ui,
            &mut state,
            &rows,
            opening,
            waiting,
            confirming,
            |source, name| app.network_location_rename_filename(source, name),
        );

        if changed {
            state.invalidate_preview();
            ctx.request_repaint();
        }
        waiting |= changed;

        if confirming && !waiting && !checks.refreshing && !state.uses_buffer() {
            // Review a fresh preview when the recheck changes the set of eligible files.
            apply = state.confirm_apply(&rows);
            ctx.request_repaint();
        }

        if submit {
            if state.uses_buffer() {
                // Буфер уже содержит имена: подтверждение по preview не нужно.
                apply = true;
            } else {
                state.request_apply(&rows);
                ctx.request_repaint();
            }
        }
        cancel
    });
    state.editing_text = result
        .as_ref()
        .is_some_and(|window| text_field_focused_in(ctx, window.response.layer_id));

    if !result.and_then(|response| response.inner).unwrap_or(false) {
        if apply {
            // apply_batch_rename сам решает: preview-поток или Vim-буфер.
            app.batch_rename_state = Some(state);
            app.apply_batch_rename(Arc::unwrap_or_clone(rows));
        } else {
            let wants_editor = state.buffer.request_open;
            if wants_editor {
                state.buffer.request_open = false;
            }
            app.batch_rename_state = Some(state);
            if wants_editor {
                app.start_buffer_rename();
            }
        }
    }
}

/// Only a field inside the dialog claims Escape. Focus left in the main window
/// when the dialog opened must not delay closing it.
fn text_field_focused_in(ctx: &egui::Context, layer: egui::LayerId) -> bool {
    ctx.text_edit_focused()
        && ctx
            .memory(|memory| memory.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|response| response.layer_id == layer)
}

fn escape_cancels_dialog(ctx: &egui::Context, editing_text: bool) -> bool {
    // A popup (including the footer's status menu) or a text field handles
    // Escape before the dialog. egui clears text focus on Escape before any
    // widget runs, so the caller passes the previous frame's focus. A held key
    // must not then close the dialog on auto-repeat.
    !editing_text
        && !egui::Popup::is_any_open(ctx)
        && ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        })
}

fn contents(
    ui: &mut egui::Ui,
    state: &mut BatchRenameState,
    rows: &[PreviewRow],
    opening: bool,
    waiting: bool,
    confirming: bool,
    normalize: impl FnOnce(&Path, String) -> String,
) -> (bool, bool, bool) {
    let colors = theme::settings_colors(ui.ctx());
    settings_ui::use_card_control_colors(ui, &colors);
    let item_spacing = ui.spacing().item_spacing.y;
    // Sections meet at their dividers.
    ui.spacing_mut().item_spacing.y = 0.0;
    let compact = layout::is_compact(ui);
    let close = layout::header(ui, state.sources.len(), compact);
    layout::divider(ui);

    let narrow_footer = ui.available_width() < 20.0 * layout::text_height(ui);
    let footer_height = layout::footer_height(ui, narrow_footer, compact);
    let body_height = (ui.available_height() - footer_height).max(0.0);
    let (left, right) = layout::panels(ui, body_height);
    let mut panel = |rect: egui::Rect, padding: egui::Vec2| {
        let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(padding)));
        panel.set_clip_rect(ui.clip_rect().intersect(rect));
        panel.spacing_mut().item_spacing.y = item_spacing;
        if confirming {
            panel.disable();
        }
        panel
    };
    let padding = layout::padding(compact);
    let parameters_changed = {
        let mut left_panel = panel(left, egui::vec2(0.0, padding));
        let mode_changed = render_mode_switch(&mut left_panel, state);
        if state.uses_buffer() {
            render_buffer_controls(&mut left_panel, state);
            mode_changed
        } else {
            parameters::render(&mut left_panel, state, opening, normalize) || mode_changed
        }
    };
    // В режиме буфера имена приходят из редактора, таблица шаблона не нужна.
    let table_changed = if state.uses_buffer() {
        false
    } else {
        preview::render(
            &mut panel(right, egui::vec2(padding, padding)),
            state,
            rows,
            opening,
            parameters_changed,
        )
    };
    let changed = parameters_changed || table_changed;

    layout::divider(ui);
    let summary = validation::Summary::from_rows(rows);
    let (submit, cancel, jump_to_row) = layout::footer(
        ui,
        &summary,
        waiting || changed || confirming,
        narrow_footer,
        compact,
    );
    if let Some(index) = jump_to_row {
        state.scroll_to_row = Some(index);
        ui.ctx().request_repaint();
    }
    (changed, submit, close || cancel)
}

/// Переключатель режима: шаблон с нумерацией или внешний текстовый буфер.
fn render_mode_switch(ui: &mut egui::Ui, state: &mut BatchRenameState) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        for mode in [RenameMode::Template, RenameMode::Buffer] {
            if ui
                .selectable_label(state.mode == mode, mode.display_name())
                .clicked()
                && state.mode != mode
            {
                state.mode = mode;
                changed = true;
            }
        }
    });
    ui.add_space(6.0);
    changed
}

/// Редактирование имён во внешнем редакторе: открыть буфер, прочитать обратно.
fn render_buffer_controls(ui: &mut egui::Ui, state: &mut BatchRenameState) {
    ui.horizontal(|ui| {
        let busy = state.buffer.running;
        ui.add_enabled_ui(!busy, |ui| {
            if ui
                .button(t!("batch_rename.buffer_open").to_string())
                .on_hover_text(t!("batch_rename.buffer_open_hint"))
                .clicked()
            {
                state.buffer.request_open = true;
            }
        });
        if busy {
            ui.spinner();
            ui.label(
                RichText::new(t!("batch_rename.buffer_waiting"))
                    .color(theme::secondary_text_color(ui.ctx())),
            );
        }
    });
    if let Some(path) = &state.buffer.path {
        ui.add_space(4.0);
        ui.label(
            RichText::new(path.display().to_string())
                .monospace()
                .small()
                .color(theme::secondary_text_color(ui.ctx())),
        );
    }
    if !state.buffer.errors.is_empty() {
        ui.add_space(6.0);
        for error in &state.buffer.errors {
            ui.colored_label(
                egui::Color32::from_rgb(220, 80, 80),
                RichText::new(error).small(),
            );
        }
    }
}
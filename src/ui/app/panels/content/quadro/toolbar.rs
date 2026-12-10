//! Тулбар `Quadro-View`: стандартные пресеты, пользовательские сетки и режим привязки.

use super::toolbar_actions::ToolbarRequest;
use crate::app::ImageViewerApp;
use crate::ui::theme;
use crate::ui::widgets;
use eframe::egui;
use mtt_workspace_ui::GridPreset;
use rust_i18n::t;

/// Ширина выпадающего списка пользовательских пресетов.
const PRESET_MENU_WIDTH: f32 = 190.0;
/// Ширина поля имени пресета.
const NAME_INPUT_WIDTH: f32 = 130.0;
/// Предел стороны сетки: столько же, сколько разрешает крейт.
const MAX_SIDE: usize = mtt_workspace_ui::MAX_GRID_SIDE;

pub(super) fn render(app: &mut ImageViewerApp, ui: &mut egui::Ui, height: f32) {
    let width = ui.available_width();
    let mut request = ToolbarRequest::default();
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(t!("workspace.title").to_string())
                    .size(11.0)
                    .color(theme::secondary_text_color(ui.ctx())),
            );
            ui.add_space(6.0);
            standard_presets(app, ui, &mut request);
            custom_presets(app, ui, &mut request);
            sync_toggle(app, ui);
            // Правая часть: управление пресетами и режимом границ.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                panel_management(app, ui, &mut request);
            });
        },
    );
    request.apply(app);
}

/// Стандартные пресеты: одна кнопка — одна сетка.
fn standard_presets(app: &mut ImageViewerApp, ui: &mut egui::Ui, request: &mut ToolbarRequest) {
    for preset in GridPreset::ALL {
        let active = app.workspace.preset == preset
            && mtt_workspace_ui::grid_dimensions(&app.workspace.layout)
                == Some(preset.dimensions());
        if ui
            .add(
                egui::Button::new(egui::RichText::new(preset.label()).size(11.0))
                    .selected(active)
                    .min_size(egui::vec2(34.0, 20.0)),
            )
            .on_hover_text(t!("workspace.preset_hint", label = preset.label()))
            .clicked()
        {
            request.preset = Some(preset);
        }
    }
    ui.add_space(8.0);
}

/// Слева — сохранённые пользователем сетки, справа — создание новых.
fn custom_presets(app: &mut ImageViewerApp, ui: &mut egui::Ui, request: &mut ToolbarRequest) {
    let names = app.workspace.preset_names.clone();
    let selected = app
        .workspace
        .workspace_name
        .clone()
        .filter(|name| names.contains(name));
    let popup_id = ui.make_persistent_id("quadro_custom_presets");
    let response = ui.add(
        egui::Button::new(
            egui::RichText::new(selected.clone().unwrap_or_else(|| {
                if names.is_empty() {
                    t!("workspace.custom_empty").to_string()
                } else {
                    t!("workspace.custom_pick").to_string()
                }
            }))
            .size(11.0),
        )
        .min_size(egui::vec2(PRESET_MENU_WIDTH, 20.0)),
    );
    let response = response.on_hover_text(t!("workspace.custom_hint"));
    if !names.is_empty() {
        egui::Popup::menu(&response)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(PRESET_MENU_WIDTH);
                for name in &names {
                    ui.horizontal(|ui| {
                        let active = selected.as_deref() == Some(name.as_str());
                        if ui
                            .selectable_label(active, name)
                            .on_hover_text(t!("workspace.custom_load_hint"))
                            .clicked()
                        {
                            request.load = Some(name.clone());
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.add_space(4.0);
                                if widgets::toggle_icon_button_sized(
                                    ui,
                                    &mut app.svg_icon_manager,
                                    "delete",
                                    false,
                                    t!("workspace.delete").as_ref(),
                                    12.0,
                                    3.0,
                                    0.0,
                                )
                                .clicked()
                                {
                                    request.delete = Some(name.clone());
                                }
                                if widgets::toggle_icon_button_sized(
                                    ui,
                                    &mut app.svg_icon_manager,
                                    "rename",
                                    false,
                                    t!("workspace.rename").as_ref(),
                                    12.0,
                                    3.0,
                                    0.0,
                                )
                                .clicked()
                                {
                                    request.edit = Some(name.clone());
                                }
                            },
                        );
                    });
                }
            });
    }
}

/// Режим синхронизации: все панели повторяют навигацию активной.
fn sync_toggle(app: &mut ImageViewerApp, ui: &mut egui::Ui) {
    let enabled = app.workspace.sync.enabled;
    let hint = if enabled {
        t!("workspace.sync_on")
    } else {
        t!("workspace.sync_off")
    };
    if widgets::toggle_icon_button(ui, &mut app.svg_icon_manager, "pin", enabled, &hint).clicked()
    {
        app.workspace.set_sync_enabled(!enabled);
    }
    ui.add_space(8.0);
}

/// Правая группа: имя, сохранение, удаление, размер сетки и режим границ.
fn panel_management(
    app: &mut ImageViewerApp,
    ui: &mut egui::Ui,
    request: &mut ToolbarRequest,
) {
    // Режим границ: «магнитная» сетка либо свободная раскладка.
    let snap = app.workspace.snap_enabled;
    let snap_icon = if snap { "group" } else { "lock_open" };
    let snap_hint = if snap {
        t!("workspace.snap_on")
    } else {
        t!("workspace.snap_off")
    };
    if widgets::toggle_icon_button(ui, &mut app.svg_icon_manager, snap_icon, snap, &snap_hint)
        .clicked()
    {
        app.workspace.snap_enabled = !snap;
    }
    if snap {
        // Шаг магнита: меньше делений — крупнее шаг, больше — точнее.
        let mut divisions = crate::ui::snap_grid::divisions(ui.ctx());
        let previous = divisions;
        ui.add(
            egui::DragValue::new(&mut divisions)
                .range(
                    crate::ui::snap_grid::MIN_DIVISIONS..=crate::ui::snap_grid::MAX_DIVISIONS,
                )
                .speed(0.25)
                .fixed_decimals(0),
        )
        .on_hover_text(t!("workspace.snap_step_hint"));
        if divisions != previous {
            app.workspace_snap_divisions = divisions;
            crate::ui::snap_grid::remember(ui.ctx(), divisions);
            app.save_preferences();
            app.save_preferences_async();
        }
    }

    ui.add_space(4.0);
    let mut columns = app.workspace.grid_columns;
    let mut rows = app.workspace.grid_rows;
    let mut sized = false;
    sized |= drag_side(ui, &mut columns, t!("workspace.columns").as_ref());
    ui.label(
        egui::RichText::new("x")
            .size(11.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
    sized |= drag_side(ui, &mut rows, t!("workspace.rows").as_ref());
    if sized {
        app.workspace.grid_columns = columns.clamp(1, MAX_SIDE);
        app.workspace.grid_rows = rows.clamp(1, MAX_SIDE);
    }
    if widgets::toggle_icon_button_sized(
        ui,
        &mut app.svg_icon_manager,
        "view_grid",
        false,
        t!("workspace.apply_grid").as_ref(),
        12.0,
        4.0,
        0.0,
    )
    .clicked()
    {        request.custom_grid = Some((
            app.workspace.grid_columns,
            app.workspace.grid_rows,
        ));
    }

    ui.add_space(6.0);
    let mut name = app.workspace.name_input.clone();
    if ui
        .add_sized(
            egui::vec2(NAME_INPUT_WIDTH, 20.0),
            egui::TextEdit::singleline(&mut name)
                .hint_text(t!("workspace.name_hint"))
                .text_color(theme::text_color(ui.ctx())),
        )
        .changed()
    {
        app.workspace.name_input = name;
    }
    let can_save = !app.workspace.name_input.trim().is_empty();
    if ui
        .add_enabled(
            can_save,
            egui::Button::new(egui::RichText::new(t!("workspace.save").to_string()).size(11.0)),
        )
        .on_hover_text(t!("workspace.save_hint"))
        .clicked()
    {
        request.save = Some(app.workspace.name_input.trim().to_string());
    }
    if let Some(name) = request.delete.take() {
        // Удаление идёт через подтверждающее окно, а не сразу.
        app.workspace.pending_delete = Some(name);
    }
}

/// Компактное поле размера сетки: перетаскивание и ввод.
fn drag_side(ui: &mut egui::Ui, value: &mut usize, tooltip: &str) -> bool {
    let mut current = *value as u32;
    let changed = ui
        .add(
            egui::DragValue::new(&mut current)
                .range(1..=MAX_SIDE as u32)
                .speed(1)
                .fixed_decimals(0),
        )
        .on_hover_text(tooltip)
        .changed();
    if changed {
        *value = current as usize;
    }
    changed
}

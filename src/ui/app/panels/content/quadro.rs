//! Отрисовка `Quadro-View`: сетка панелей, пружинные границы и заголовки.

use crate::app::workspace_state;
use crate::app::ImageViewerApp;
use crate::ui::widgets;
use eframe::egui;
use mtt_workspace_ui::{Rect, SplitDirection};
use rust_i18n::t;

mod toolbar;
mod toolbar_actions;

/// Переключает `Quadro-View`: кнопка тулбара, `Ctrl+Shift+D` и палитра команд.
pub(crate) fn toggle(app: &mut ImageViewerApp) {
    let enabled = app.workspace.enabled;
    workspace_state::toggle_quadro(app, !enabled);
}

/// Высота заголовка панели.
const PANE_HEADER_HEIGHT: f32 = 24.0;
/// Высота панели управления сеткой.
const TOOLBAR_HEIGHT: f32 = 30.0;
/// Минимальный размер панели, чтобы её вообще имело смысл рисовать.
const MIN_PANE_SIZE: f32 = 48.0;

/// Ключ пружины разделителя: старший бит помечает пружины сплитов.
fn split_spring_key(path: &[usize], direction: SplitDirection) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for step in path {
        hash ^= *step as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^= match direction {
        SplitDirection::Horizontal => 1,
        SplitDirection::Vertical => 2,
    };
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash | (1 << 63)
}

fn to_egui(rect: Rect) -> egui::Rect {
    egui::Rect::from_min_size(
        egui::pos2(rect.x, rect.y),
        egui::vec2(rect.w.max(0.0), rect.h.max(0.0)),
    )
}

fn from_egui(rect: egui::Rect) -> Rect {
    Rect::new(rect.min.x, rect.min.y, rect.width(), rect.height())
}

/// Полный кадр `Quadro-View`: панель управления, панели и границы.
pub(super) fn render(app: &mut ImageViewerApp, ui: &mut egui::Ui) {
    toolbar::render(app, ui, TOOLBAR_HEIGHT);
    // Окно удаления рисуется поверх панелей, но в том же кадре.
    toolbar_actions::delete_confirmation(app, ui.ctx());

    let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    if area.width() <= 1.0 || area.height() <= 1.0 {
        return;
    }

    sync_followers(app);
    ensure_panes_seeded(app);

    let (rects, handles) = solve_layout(app, area);
    if rects.is_empty() {
        return;
    }

    // Активная панель первой: остальные панели подменяют состояние через swap.
    let mut ordered: Vec<(u32, egui::Rect)> = rects
        .iter()
        .filter(|(id, _)| *id == app.workspace.active_pane)
        .map(|(id, rect)| (*id, to_egui(*rect)))
        .collect();
    ordered.extend(
        rects
            .iter()
            .filter(|(id, _)| *id != app.workspace.active_pane)
            .map(|(id, rect)| (*id, to_egui(*rect))),
    );

    for (pane_id, pane_rect) in &ordered {
        render_pane_header(app, ui, *pane_id, *pane_rect);
        let content_rect = egui::Rect::from_min_max(
            egui::pos2(pane_rect.min.x, pane_rect.min.y + PANE_HEADER_HEIGHT),
            pane_rect.max,
        );
        if content_rect.width() < MIN_PANE_SIZE || content_rect.height() < MIN_PANE_SIZE {
            continue;
        }
        let clip = content_rect.intersect(ui.clip_rect());
        if pane_id == &app.workspace.active_pane {
            render_pane_content(app, ui, *pane_id, content_rect, clip);
        } else {
            let pane = *pane_id;
            workspace_state::with_pane(app, pane, |app| {
                render_pane_content(app, ui, pane, content_rect, clip);
            });
        }
    }

    paint_dividers(app, ui, &handles);
    handle_pane_click(app, ui, &rects, &handles);
    app.workspace.sync_session_path(app.navigation_state.current_path.clone());
    app.workspace.persist_session();
}

/// Пружины границ: логика мгновенная, рисуются анимированные пропорции.
fn solve_layout(app: &mut ImageViewerApp, area: egui::Rect) -> (Vec<(u32, Rect)>, Vec<mtt_workspace_ui::SplitHandle>) {
    let mut springs = std::mem::take(&mut app.workspace.springs);
    let layout = app.workspace.layout.clone();
    let (rects, handles) = layout.layout_animated(from_egui(area), &mut |path, direction, ratio| {
        let key = split_spring_key(path, direction);
        let spring = springs.spring(key, ratio);
        spring.retarget(ratio);
        spring.value()
    });
    app.workspace.springs = springs;
    (rects, handles)
}

/// Заголовок панели: путь, разделение и закрытие.
fn render_pane_header(app: &mut ImageViewerApp, ui: &mut egui::Ui, pane_id: u32, pane_rect: egui::Rect) {
    let header_rect = egui::Rect::from_min_size(
        pane_rect.min,
        egui::vec2(pane_rect.width(), PANE_HEADER_HEIGHT),
    );
    if header_rect.width() < 1.0 {
        return;
    }
    let active = pane_id == app.workspace.active_pane;
    let path = app
        .workspace
        .pane_path_for(pane_id)
        .unwrap_or_else(|| app.navigation_state.current_path.clone());
    let title = pane_title(&path);

    // Заголовок панели берёт цвет поверхности из общей палитры приложения.
    let fallback = if ui.visuals().dark_mode {
        egui::Color32::from_rgb(38, 38, 38)
    } else {
        egui::Color32::from_rgb(240, 240, 240)
    };
    let bg = crate::ui::theme::palette::surface(ui.ctx(), fallback);
    ui.painter().rect_filled(header_rect, 0.0, bg);
    if active {
        let accent = crate::ui::theme::accent_color(ui.ctx());
        ui.painter().hline(
            header_rect.x_range(),
            header_rect.bottom() - 1.0,
            egui::Stroke::new(2.0, accent),
        );
    }

    let mut split_request = None;
    let mut close_request = false;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id(ui.id().with(("quadro_header", pane_id)))
            .max_rect(header_rect.shrink2(egui::vec2(4.0, 2.0))),
        |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .size(11.0)
                        .color(crate::ui::theme::text_color(ui.ctx())),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pane_id != 0 || app.workspace.layout.pane_count() > 1 {
                        let close_hint = if app.workspace.layout.pane_count() > 1 {
                            t!("workspace.close_pane")
                        } else {
                            t!("workspace.close_last_pane")
                        };
                        if widgets::toggle_icon_button_sized(
                            ui,
                            &mut app.svg_icon_manager,
                            "minimize_2",
                            false,
                            &close_hint,
                            12.0,
                            2.0,
                            0.0,
                        )
                        .clicked()
                        {
                            close_request = true;
                        }
                    }
                    if app.workspace.layout.pane_count() < mtt_workspace_ui::MAX_PANES {
                        if widgets::toggle_icon_button_sized(
                            ui,
                            &mut app.svg_icon_manager,
                            "view_details",
                            false,
                            &t!("workspace.split_vertical"),
                            12.0,
                            2.0,
                            0.0,
                        )
                        .clicked()
                        {
                            split_request = Some(SplitDirection::Vertical);
                        }
                        if widgets::toggle_icon_button_sized(
                            ui,
                            &mut app.svg_icon_manager,
                            "view_columns",
                            false,
                            &t!("workspace.split_horizontal"),
                            12.0,
                            2.0,
                            0.0,
                        )
                        .clicked()
                        {
                            split_request = Some(SplitDirection::Horizontal);
                        }
                    }
                });
            });
        },
    );

    if let Some(direction) = split_request {
        match app.workspace.split_pane(pane_id, direction) {
            Ok(new_pane) => {
                let seed = path.clone();
                app.workspace.ensure_panel(new_pane, &seed);
                app.workspace.persist_session();
                ui.ctx().request_repaint();
            }
            Err(error) => {
                app.notifications
                    .warning(t!("workspace.split_failed", error = error.to_string()).to_string());
            }
        }
    }
    if close_request {
        // Закрытие последней панели выходит из `Quadro-View`, а не игнорируется.
        if app.workspace.layout.pane_count() > 1 {
            let closed = app.workspace.close_pane(pane_id);
            if let Err(error) = closed {
                app.notifications
                    .warning(t!("workspace.close_failed", error = error.to_string()).to_string());
            }
            app.workspace.persist_session();
            ui.ctx().request_repaint();
        } else {
            let enabled = app.workspace.enabled;
            workspace_state::toggle_quadro(app, !enabled);
            ui.ctx().request_repaint();
        }
    }
}

/// Содержимое одной панели в собственной области и с собственным id.
fn render_pane_content(
    app: &mut ImageViewerApp,
    ui: &mut egui::Ui,
    pane_id: u32,
    content_rect: egui::Rect,
    clip: egui::Rect,
) {
    // `render_pane_content` всегда вызывается с состоянием этой панели,
    // поэтому пустой `loaded_path` означает «панель ещё не грузилась».
    if app.loaded_path.is_empty() {
        load_pane_folder(app);
    }
    ui.scope_builder(
        egui::UiBuilder::new()
            .id(ui.id().with(("quadro_pane", pane_id)))
            .max_rect(content_rect),
        |ui| {
            ui.set_clip_rect(clip);
            super::render_single_panel_content(app, ui);
        },
    );
}

/// Первая загрузка панели после её появления.
fn load_pane_folder(app: &mut ImageViewerApp) {
    if app.navigation_state.is_computer_view {
        app.setup_computer_view();
    } else {
        app.load_folder_for_inactive();
    }
    app.loaded_path = app.navigation_state.current_path.clone();
}/// Рисует границы и обслуживает их перетаскивание.
fn paint_dividers(
    app: &mut ImageViewerApp,
    ui: &mut egui::Ui,
    handles: &[mtt_workspace_ui::SplitHandle],
) {
    // Цвет границы — из палитры темы, а не отдельные числа для тёмной/светлой.
    let fallback = if ui.visuals().dark_mode {
        egui::Color32::from_rgb(60, 60, 60)
    } else {
        egui::Color32::from_rgb(200, 200, 200)
    };
    let color = crate::ui::theme::palette::border(ui.ctx(), fallback);
    for handle in handles {
        let key = split_spring_key(&handle.path, handle.direction);
        let divider = to_egui(handle.divider);
        ui.painter().rect_filled(divider, 0.0, color);
        // Натянутый магнит подсвечивает границу прямо пропорционально натяжению.
        let magnet_key = ui.id().with(("quadro_magnet", key));
        let magnet = crate::ui::snap_grid::magnet(ui.ctx(), magnet_key);
        if magnet.attached().is_some() && magnet.stretch() > 0.01 {
            let accent = crate::ui::theme::accent_color(ui.ctx());
            let alpha = (150.0 * magnet.stretch()) as u8;
            ui.painter().rect_filled(
                divider,
                0.0,
                egui::Color32::from_rgba_unmultiplied(
                    accent.r(),
                    accent.g(),
                    accent.b(),
                    alpha,
                ),
            );
            ui.ctx().request_repaint();
        }
        let hit = divider.expand(2.0);
        let response = ui.interact(
            hit,
            ui.id().with(("quadro_divider", handle.path.clone(), handle.direction as u8)),
            egui::Sense::drag(),
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(match handle.direction {
                SplitDirection::Horizontal => egui::CursorIcon::ResizeHorizontal,
                SplitDirection::Vertical => egui::CursorIcon::ResizeVertical,
            });
        }
        if response.dragged() {
            if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
                let under_cursor = handle.ratio_at((pointer.x, pointer.y));
                // Alt удерживает свободное перемещение, даже когда магнит включён.
                let free = ui.input(|input| input.modifiers.alt);
                let ratio = if app.workspace.snap_enabled && !free {
                    let divisions = crate::ui::snap_grid::divisions(ui.ctx());
                    let dt = ui.input(|input| input.stable_dt);
                    let magnet_key = ui.id().with(("quadro_magnet", key));
                    let mut magnet = crate::ui::snap_grid::magnet(ui.ctx(), magnet_key);
                    // Старт перетаскивания: держимся за исходную точку — отрыв сразу дешёвый.
                    if response.drag_started() {
                        magnet.begin(handle.ratio, divisions);
                    }
                    let ratio = magnet.ratio(under_cursor, divisions, dt);
                    crate::ui::snap_grid::remember_magnet(ui.ctx(), magnet_key, magnet);
                    ratio
                } else {
                    under_cursor
                };
                if app.workspace.layout.set_ratio(&handle.path, ratio) {
                    // Пружина доводит границу плавно, без рывка в кадре.
                    let mut springs = std::mem::take(&mut app.workspace.springs);
                    springs.spring(key, ratio).retarget(ratio);
                    app.workspace.springs = springs;
                    ui.ctx().request_repaint();
                }
            }
        }
        if response.drag_stopped() {
            // Отпустили — магнит снова цепляется за ближайшую точку без натяжения.
            crate::ui::snap_grid::forget_magnet(
                ui.ctx(),
                ui.id().with(("quadro_magnet", key)),
            );
            app.workspace.persist_session();
        }
    }
}

/// Клик по панели делает её активной, если он не попал на границу.
fn handle_pane_click(
    app: &mut ImageViewerApp,
    ui: &mut egui::Ui,
    rects: &[(u32, Rect)],
    handles: &[mtt_workspace_ui::SplitHandle],
) {
    if app.navigation_state.show_settings_window
        || app.context_menu.is_open
        || app.global_search.active
        || app.is_item_dragging
    {
        return;
    }
    let clicked = ui.input(|input| input.pointer.primary_clicked());
    if !clicked {
        return;
    }
    let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) else {
        return;
    };
    if handles
        .iter()
        .any(|handle| to_egui(handle.divider).expand(3.0).contains(pointer))
    {
        return;
    }
    let target = rects
        .iter()
        .find(|(_, rect)| to_egui(*rect).contains(pointer))
        .map(|(id, _)| *id);
    if let Some(pane) = target {
        if pane != app.workspace.active_pane {
            workspace_state::activate_pane(app, pane);
        }
    }
}

/// Копирует путь активной панели всем панелям группы синхронизации.
fn sync_followers(app: &mut ImageViewerApp) {
    if !app.workspace.sync.enabled {
        return;
    }
    let path = app.navigation_state.current_path.clone();
    let followers = app.workspace.sync.followers_of(app.workspace.active_pane);
    for pane in followers {
        if let Some(panel) = app.workspace.panels.get_mut(&pane) {
            if panel.path == path {
                continue;
            }
            panel.path = path.clone();
            panel.path_input = path.clone();
            panel.loaded_path.clear();
            panel.is_computer_view = path == crate::domain::special_paths::COMPUTER_VIEW_ID;
            panel.is_recycle_bin_view = path == crate::domain::special_paths::RECYCLE_BIN_VIEW_ID;
        }
    }
}

/// Создаёт снапшоты для панелей, появившихся после смены пресета.
fn ensure_panes_seeded(app: &mut ImageViewerApp) {
    let seed = app.navigation_state.current_path.clone();
    for pane_id in app.workspace.layout.pane_ids() {
        app.workspace.ensure_panel(pane_id, &seed);
    }
}

/// Подпись панели по её пути.
fn pane_title(path: &str) -> String {
    use crate::domain::special_paths::{COMPUTER_VIEW_ID, RECYCLE_BIN_VIEW_ID};
    if path == COMPUTER_VIEW_ID {
        return t!("nav.computer").to_string();
    }
    if path == RECYCLE_BIN_VIEW_ID {
        return t!("nav.recycle_bin").to_string();
    }
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path.to_string())
}

/// Заглушка для тестов: ключи пружин не должны совпадать у панелей и сплитов.
#[cfg(test)]
mod tests {
    use super::split_spring_key;
    use mtt_workspace_ui::SplitDirection;

    #[test]
    fn split_keys_are_unique_per_path_and_direction() {
        let a = split_spring_key(&[], SplitDirection::Horizontal);
        let b = split_spring_key(&[], SplitDirection::Vertical);
        let c = split_spring_key(&[0], SplitDirection::Horizontal);
        let d = split_spring_key(&[1], SplitDirection::Horizontal);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(c, d);
    }

    #[test]
    fn split_keys_never_collide_with_pane_ids() {
        let key = split_spring_key(&[0, 1], SplitDirection::Vertical);
        // Старший бит свободен для идентификаторов панелей (их < 20).
        assert!(key & (1 << 63) != 0);
    }

    #[test]
    fn fine_grid_lands_on_sixteenths() {
        use crate::ui::snap_grid::{nearest, DEFAULT_DIVISIONS};
        assert!((nearest(0.51, DEFAULT_DIVISIONS) - 0.5).abs() < 1e-6);
        assert!((nearest(0.62, DEFAULT_DIVISIONS) - 0.625).abs() < 1e-6);
        assert!((nearest(1.0, DEFAULT_DIVISIONS) - 1.0).abs() < 1e-6);
    }
}

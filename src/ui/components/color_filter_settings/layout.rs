//! Две панели страницы «Цвета и фильтры»: список правил и редактор.

use eframe::egui;

#[derive(Clone, Copy)]
pub(super) enum Pane {
    List,
    Details,
}

pub(super) fn show(ui: &mut egui::Ui, mut contents: impl FnMut(&mut egui::Ui, Pane, f32)) {
    let height = ui
        .available_height()
        .min(ui.clip_rect().bottom() - ui.cursor().top() - 8.0)
        .clamp(0.0, 720.0);
    if height <= 0.0 {
        return;
    }
    if ui.available_width() >= 620.0 {
        let list_width = (ui.available_width() * 0.38).clamp(230.0, 340.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(list_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(list_width);
                    contents(ui, Pane::List, height);
                },
            );
            // Разделитель заданной высоты: не растягивает прокрутку.
            let (separator, _) =
                ui.allocate_exact_size(egui::vec2(1.0, height), egui::Sense::hover());
            ui.painter().vline(
                separator.center().x,
                separator.y_range(),
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
            let width = ui.available_width();
            ui.allocate_ui_with_layout(
                egui::vec2(width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width);
                    contents(ui, Pane::Details, height);
                },
            );
        });
    } else {
        let content_height = (height - 16.0).max(0.0) * 0.42;
        contents(ui, Pane::List, content_height);
        ui.add(egui::Separator::default().spacing(8.0));
        contents(ui, Pane::Details, content_height * 1.4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_fit_the_viewport_at_both_breakpoints() {
        for width in [360.0, 900.0] {
            let ctx = egui::Context::default();
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 560.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let bottom = ui.clip_rect().bottom();
                    show(ui, |ui, _pane, height| {
                        let output = egui::ScrollArea::vertical()
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for _ in 0..60 {
                                    ui.label("Item");
                                }
                            });
                        assert!(output.inner_rect.bottom() <= bottom + 1.0);
                    });
                    assert!(ui.min_rect().bottom() <= bottom + 1.0);
                },
            );
        }
    }
}

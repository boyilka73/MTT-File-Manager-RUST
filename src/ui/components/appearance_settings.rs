use crate::app::navigation_state::ThemeMode;
use crate::ui::components::settings_ui;
use crate::ui::theme;
use eframe::egui::{self, RichText};
use rust_i18n::t;

mod clipboard_highlights;

pub fn render_appearance_page(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) -> bool {
    settings_ui::section_header(
        ui,
        &t!("settings.appearance"),
        &t!("settings.appearance_description"),
    );
    let changed = render_theme_settings(ui, &mut app.theme_mode);
    super::font_settings::render(ui, &app.app_state_db);
    settings_ui::subsection_header(ui, &t!("settings.file_lists"), "");
    if settings_ui::toggle_row(
        ui,
        &t!("settings.alternating_row_colors"),
        &mut app.list_stripes_enabled,
    ) {
        crate::ui::list_stripes::remember(ui.ctx(), app.list_stripes_enabled);
        app.save_preferences();
        app.save_preferences_async();
    }
    if settings_ui::toggle_row(
        ui,
        &t!("settings.date_age_colors"),
        &mut app.date_age_colors_enabled,
    ) {
        crate::ui::date_age_colors::remember(ui.ctx(), app.date_age_colors_enabled);
        app.save_preferences();
        app.save_preferences_async();
    }
    // Правила раскраски: по умолчанию вся строка, по флагу — только имя.
    if settings_ui::toggle_row(
        ui,
        &t!("settings.color_rules_name_only"),
        &mut app.color_rules_name_only,
    ) {
        crate::ui::row_color::remember(ui.ctx(), app.color_rules_name_only);
        app.save_preferences();
        app.save_preferences_async();
    }
    clipboard_highlights::render(ui, app);
    render_text_contrast(ui, app);
    render_row_color_opacity(ui, app);
    let previous = app.folder_appearance;
    render_folder_appearance(ui, &mut app.folder_appearance);
    if previous != app.folder_appearance {
        app.apply_folder_appearance(ui.ctx());
        app.save_preferences();
        app.save_preferences_async();
    }
    changed
}

/// Читаемость текста на темах с неудачным контрастом: авто или вручную.
fn render_text_contrast(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    settings_ui::subsection_header(ui, &t!("settings.text_contrast"), "");
    let labels = [
        t!("settings.text_contrast_auto").to_string(),
        t!("settings.text_contrast_light").to_string(),
        t!("settings.text_contrast_dark").to_string(),
    ];
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = crate::ui::text_contrast::TextContrast::ALL
        .iter()
        .position(|mode| *mode == app.theme_text_contrast)
        .unwrap_or(0);
    if let Some(index) = settings_ui::choice_list(ui, &labels, selected) {
        app.theme_text_contrast = crate::ui::text_contrast::TextContrast::ALL[index];
        crate::ui::text_contrast::remember(ui.ctx(), app.theme_text_contrast);
        crate::ui::theme::apply_theme_visuals(ui.ctx(), app.theme_mode);
        app.save_preferences();
        app.save_preferences_async();
    }
    ui.label(
        RichText::new(t!("settings.text_contrast_hint").to_string())
            .size(11.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );
    ui.add_space(8.0);
}

/// Сочность подсветки строк правилами раскраски.
fn render_row_color_opacity(ui: &mut egui::Ui, app: &mut crate::app::ImageViewerApp) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(t!("settings.color_rules_opacity").to_string()).size(13.0));
        let mut opacity = crate::ui::row_color::opacity(ui.ctx()) as u32;
        let response = ui.add(
            egui::Slider::new(
                &mut opacity,
                crate::ui::row_color::MIN_OPACITY as u32
                    ..=crate::ui::row_color::MAX_OPACITY as u32,
            )
            .suffix("%"),
        );
        if response.changed() {
            app.color_rules_opacity = opacity as u8;
            crate::ui::row_color::remember_opacity(ui.ctx(), app.color_rules_opacity);
            ui.ctx().request_repaint();
        }
        if response.drag_stopped() {
            app.save_preferences();
            app.save_preferences_async();
        }
    });
    ui.add_space(6.0);
}

fn render_theme_settings(ui: &mut egui::Ui, theme_mode: &mut ThemeMode) -> bool {
    let mut changed = false;

    settings_ui::subsection_header(ui, &t!("settings.themes"), "");

    let modes: [(ThemeMode, &str); 5] = [
        (ThemeMode::Light, &t!("settings.theme_light")),
        (ThemeMode::Dark, &t!("settings.theme_dark")),
        (ThemeMode::DarkDeep, &t!("settings.theme_dark_deep")),
        (ThemeMode::GitHubDark, &t!("settings.theme_github_dark")),
        (ThemeMode::System, &t!("settings.theme_system")),
    ];
    let selected = modes
        .iter()
        .position(|(mode, _)| mode == theme_mode)
        .unwrap_or(0);
    let labels: Vec<&str> = modes.iter().map(|(_, name)| *name).collect();
    if let Some(idx) = settings_ui::choice_list(ui, &labels, selected) {
        *theme_mode = modes[idx].0;
        changed = true;
    }

    ui.add_space(12.0);
    ui.label(
        RichText::new(t!("settings.theme_apply_immediately"))
            .size(12.0)
            .color(theme::secondary_text_color(ui.ctx())),
    );

    changed
}

fn render_folder_appearance(
    ui: &mut egui::Ui,
    appearance: &mut crate::domain::folder_appearance::FolderAppearance,
) {
    use crate::domain::folder_appearance::FolderAppearance;
    settings_ui::subsection_header(ui, &t!("settings.folder_colors"), "");
    let labels = [
        t!("settings.folder_original"),
        t!("settings.folder_pastel_yellow"),
        t!("settings.folder_blue_gray"),
        t!("settings.folder_dark_slate_blue"),
        t!("settings.folder_lavender"),
    ];
    let labels: Vec<&str> = labels.iter().map(|label| label.as_ref()).collect();
    let selected = FolderAppearance::ALL
        .iter()
        .position(|value| value == appearance)
        .unwrap_or(0);
    if let Some(index) = settings_ui::choice_list(ui, &labels, selected) {
        *appearance = FolderAppearance::ALL[index];
    }
}

use eframe::egui::{self, Color32};

use crate::app::navigation_state::ThemeMode;

mod native;
pub mod palette;
mod settings_colors;
pub use settings_colors::{settings_colors, SettingsColors};
mod viewer;
pub use native::apply_native_title_bar;
use viewer::viewer_visuals;

pub fn current_mode(ctx: &egui::Context) -> ThemeMode {
    ctx.data(|data| data.get_temp(egui::Id::new("applied_theme_mode")))
        .unwrap_or_else(|| {
            if ctx.global_style().visuals.dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            }
        })
}

pub fn current_palette(ctx: &egui::Context) -> Option<palette::Palette> {
    // Явная палитра пресета (включая светлую тему) важнее палитры режима.
    if let Some(stored) = ctx.data(|data| data.get_temp::<palette::Palette>(palette_id())) {
        return Some(stored);
    }
    palette::for_mode(current_mode(ctx))
}

/// Ключ временных данных с палитрой активного пресета.
fn palette_id() -> egui::Id {
    egui::Id::new("applied_theme_palette")
}

fn remember_palette(ctx: &egui::Context, palette: Option<palette::Palette>) {
    ctx.data_mut(|data| {
        if let Some(palette) = palette {
            data.insert_temp(palette_id(), palette);
        } else {
            data.remove::<palette::Palette>(palette_id());
        }
    });
}

fn remember_mode(ctx: &egui::Context, mode: ThemeMode) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("applied_theme_mode"), mode));
}

pub fn accent_color(ctx: &egui::Context) -> Color32 {
    current_palette(ctx).map_or(COLOR_ACCENT, |p| p.accent)
}

pub fn accent_text_color(ctx: &egui::Context) -> Color32 {
    current_palette(ctx).map_or(Color32::WHITE, |p| p.background)
}

// === SPACING ===
pub const PADDING_XS: f32 = 2.0;
pub const PADDING_SM: f32 = 4.0;
pub const PADDING_MD: f32 = 8.0;
pub const PADDING_LG: f32 = 12.0;
pub const PADDING_XL: f32 = 16.0;

// === SIZES ===
pub const ICON_SIZE_SM: f32 = 16.0;
pub const ICON_SIZE_MD: f32 = 22.0;
pub const ICON_SIZE_LG: f32 = 24.0;
pub const THUMBNAIL_MIN: f32 = 96.0;
pub const THUMBNAIL_MAX: f32 = 512.0;
pub const THUMBNAIL_DEFAULT: f32 = 128.0;
pub const MIN_GRID_THUMBNAIL_BUCKET: u32 = 512;

// === COLORS (Light Mode) ===
pub const COLOR_SELECTION: Color32 = Color32::from_rgb(200, 220, 240);
pub const COLOR_SELECTION_TEXT: Color32 = Color32::from_rgb(0, 50, 100);

pub fn color_selection_hover() -> Color32 {
    // Feedback: "Still white" (with transparency).
    // Definitive Solution: SOLID color (No transparency) to ensure the tone.
    // Windows 10/11 Standard List View Hover: R=229, G=243, B=255.
    // It's a very light blue, but being solid, it doesn't blend with the background.
    Color32::from_rgb(229, 243, 255)
}
pub const COLOR_ACCENT: Color32 = Color32::from_rgb(0, 120, 215);

pub fn color_hover() -> Color32 {
    Color32::from_black_alpha(15)
}

// === COLORS (Dark Mode) ===
pub const COLOR_DARK_BG: Color32 = Color32::from_rgb(45, 45, 45);
pub const COLOR_DARK_SELECTION: Color32 = Color32::from_rgb(40, 60, 90);
pub const COLOR_DARK_SELECTION_TEXT: Color32 = Color32::from_rgb(200, 220, 240);

pub fn color_dark_selection_hover() -> Color32 {
    Color32::from_rgb(50, 60, 70)
}

pub fn color_dark_hover() -> Color32 {
    Color32::from_white_alpha(25)
}

// === DRIVE USAGE ===
pub const DRIVE_USAGE_NORMAL_COLOR: Color32 = Color32::from_rgb(30, 130, 230);
pub const DRIVE_USAGE_CRITICAL_COLOR: Color32 = Color32::from_rgb(230, 50, 50);
pub const DRIVE_USAGE_LIGHT_BACKGROUND_COLOR: Color32 = Color32::from_gray(230);
pub const DRIVE_USAGE_DARK_BACKGROUND_COLOR: Color32 = Color32::from_gray(70);
pub const DRIVE_USAGE_CRITICAL_RATIO: f32 = 0.9;

pub fn drive_usage_ratio(total_space: u64, free_space: u64) -> Option<f32> {
    if total_space == 0 {
        return None;
    }

    let used_space = total_space.saturating_sub(free_space);
    Some((used_space as f64 / total_space as f64).clamp(0.0, 1.0) as f32)
}

/// Bar colour for `usage_ratio`, using the colours chosen in Appearance.
pub fn drive_usage_color(ctx: &egui::Context, usage_ratio: f32) -> Color32 {
    let colors = crate::ui::drive_usage_colors::current(ctx);
    if usage_ratio > DRIVE_USAGE_CRITICAL_RATIO {
        colors.critical()
    } else {
        colors.normal()
    }
}

pub fn drive_usage_background_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.raised;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        DRIVE_USAGE_DARK_BACKGROUND_COLOR
    } else {
        DRIVE_USAGE_LIGHT_BACKGROUND_COLOR
    }
}

// === Dark-mode-aware color access ===
pub fn text_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.text;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        Color32::from_gray(220)
    } else {
        Color32::BLACK
    }
}

pub fn secondary_text_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.secondary;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        Color32::from_gray(160)
    } else {
        Color32::from_gray(100)
    }
}

pub fn input_bg_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.input;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        Color32::from_gray(55)
    } else {
        Color32::WHITE
    }
}

pub fn selection_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.selection;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        COLOR_DARK_SELECTION
    } else {
        COLOR_SELECTION
    }
}

pub fn selection_text_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.selection_text;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        COLOR_DARK_SELECTION_TEXT
    } else {
        COLOR_SELECTION_TEXT
    }
}

pub fn header_active_bg(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.active;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        Color32::from_gray(60)
    } else {
        Color32::from_gray(230)
    }
}

pub fn selection_hover_color(ctx: &egui::Context) -> Color32 {
    if let Some(p) = current_palette(ctx) {
        return p.hover;
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        color_dark_selection_hover()
    } else {
        color_selection_hover()
    }
}

// === TIMING ===
pub const DEBOUNCE_MS: u64 = 50;
pub const DRIVE_REFRESH_MS: u64 = 350;
pub const AUTO_RELOAD_MS: u64 = 200;

/// Applies the selected theme mode to the whole context, including the shared
/// scroll/popup styling. `ThemeMode::System` resolves against the Windows app
/// mode. Use this instead of calling `ctx.set_visuals()` directly so every
/// surface stays consistent.
///
/// Pinning via `set_theme` is required: egui defaults to
/// `ThemePreference::System`, which swaps the active style bucket whenever the
/// OS theme changes, silently discarding the visuals applied here.
pub fn apply_theme_visuals(ctx: &egui::Context, mode: ThemeMode) {
    apply_resolved_theme_visuals(ctx, mode, mode.resolve_dark());
}

/// Applies an already queried OS theme without reading the registry again.
pub(crate) fn apply_system_theme_visuals(ctx: &egui::Context, dark: bool) {
    apply_resolved_theme_visuals(ctx, ThemeMode::System, dark);
}

fn apply_resolved_theme_visuals(ctx: &egui::Context, mode: ThemeMode, dark: bool) {
    remember_mode(ctx, mode);
    // Обычная тема отменяет палитру пресета, иначе она продолжит перебивать.
    remember_palette(ctx, None);
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    if dark {
        ctx.set_visuals(egui::Visuals::dark());
    } else {
        ctx.set_visuals(egui::Visuals::light());
    }
    if let Some(p) = palette::for_mode(mode) {
        let mut p = p;
        crate::ui::text_contrast::apply(&mut p, crate::ui::text_contrast::current(ctx));
        ctx.global_style_mut(|style| p.apply(&mut style.visuals));
    }
    apply_scroll_style(ctx);
    apply_popup_style(ctx);
    disable_egui_debug_overlays(ctx);
    crate::ui::fonts::apply_text_contrast(ctx);
}

/// Pins the theme preference and applies the dedicated-viewer visuals. Same
/// rationale as [`apply_theme_visuals`]: without the pin, an OS theme change
/// swaps the active style bucket and the viewer visuals are lost.
pub fn apply_viewer_visuals(ctx: &egui::Context, mode: ThemeMode) {
    remember_mode(ctx, mode);
    // Просмотрщик использует свою палитру, пресетная больше не нужна.
    remember_palette(ctx, None);
    let dark = mode.resolve_dark();
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_visuals(viewer_visuals(dark));
    if let Some(p) = palette::for_mode(mode) {
        let mut p = p;
        crate::ui::text_contrast::apply(&mut p, crate::ui::text_contrast::current(ctx));
        ctx.global_style_mut(|style| p.apply(&mut style.visuals));
    }
    apply_scroll_style(ctx);
    apply_popup_style(ctx);
    disable_egui_debug_overlays(ctx);
    crate::ui::fonts::apply_text_contrast(ctx);
}

/// Гасит встроенную отладку egui: красные рамки «id between passes» и оранжевые
/// метки невыровненных виджетов рисовались поверх наших кнопок.
pub fn disable_egui_debug_overlays(ctx: &egui::Context) {
    // Красная рамка и «🔥» от egui: конфликт Id виджетов рисуется в debug-сборках.
    ctx.options_mut(|options| options.warn_on_id_clash = false);
    // `Style::debug` существует только в debug-сборках — в release его просто нет.
    #[cfg(debug_assertions)]
    ctx.global_style_mut(|style| {
        style.debug.warn_if_rect_changes_id = false;
        style.debug.show_unaligned = false;
        style.debug.show_widget_hits = false;
        style.debug.show_interactive_widgets = false;
        style.debug.show_focused_widget = false;
        style.debug.debug_on_hover = false;
    });
}

/// Палитра из активной темы пресета: тёмная/светлая плюс цвета окна и акцента.
pub fn palette_from_theme(theme: &mtt_workspace_ui::Theme) -> palette::Palette {
    use mtt_workspace_ui::ThemeElement;
    let normal = |element| theme.style(element).normal;
    let to_c32 = |rgba: mtt_workspace_ui::Rgba| {
        Color32::from_rgb(rgba.r, rgba.g, rgba.b)
    };
    let base = theme.style(ThemeElement::WindowBackground).normal;
    let dark = theme.dark;
    let background = to_c32(base);
    let surface = to_c32(theme.style(ThemeElement::SidebarBackground).normal);
    let raised = to_c32(theme.style(ThemeElement::ToolbarBackground).normal);
    let text = to_c32(normal(ThemeElement::TextPrimary));
    let secondary = to_c32(normal(ThemeElement::TextSecondary));
    palette::Palette {
        background,
        surface,
        input: if dark {
            background.gamma_multiply(0.8)
        } else {
            Color32::WHITE
        },
        raised,
        hover: to_c32(normal(ThemeElement::RowHovered)),
        active: to_c32(normal(ThemeElement::RowSelected)),
        border: to_c32(normal(ThemeElement::Border)),
        text,
        secondary,
        accent: to_c32(normal(ThemeElement::Accent)),
        selection: to_c32(normal(ThemeElement::RowSelected)),
        selection_text: text,
    }
}

/// Применяет активную тему профиля к визуалу egui: без этого пресеты
/// меняли только `theme.toml` и на экране ничего не происходило.
pub fn apply_theme_definition(ctx: &egui::Context, theme: &mtt_workspace_ui::Theme) {
    let dark = theme.dark;
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_visuals(if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    });
    let mut p = palette_from_theme(theme);
    crate::ui::text_contrast::apply(&mut p, crate::ui::text_contrast::current(ctx));
    remember_palette(ctx, Some(p));
    ctx.global_style_mut(|style| p.apply(&mut style.visuals));
    apply_scroll_style(ctx);
    apply_popup_style(ctx);
    disable_egui_debug_overlays(ctx);
    crate::ui::fonts::apply_text_contrast(ctx);
}

/// Modern popup/tooltip chrome: rounded corners + soft deep shadow.
/// Call after every `ctx.set_visuals()`.
pub fn apply_popup_style(ctx: &egui::Context) {
    ctx.global_style_mut(|style| {
        style.visuals.menu_corner_radius = eframe::egui::CornerRadius::same(8);
        style.visuals.popup_shadow = eframe::egui::epaint::Shadow {
            offset: [0, 8],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(45),
        };
    });
}

/// (bar fill, separator stroke) for viewer toolbars/sidebars.
pub fn viewer_bar_colors(ctx: &egui::Context) -> (Color32, Color32) {
    if let Some(p) = current_palette(ctx) {
        return (p.surface, p.border);
    }
    let dark_mode = ctx.global_style().visuals.dark_mode;
    if dark_mode {
        (Color32::from_gray(37), Color32::from_gray(60))
    } else {
        (Color32::from_rgb(246, 246, 246), Color32::from_gray(225))
    }
}

// === CACHE SIZES ===
pub const TEXTURE_CACHE_SIZE: usize = 200;
pub const ICON_CACHE_SIZE: usize = 100;

pub const METADATA_CACHE_SIZE: usize = 512;

// === SCROLL STYLE ===

/// Apply a unified floating scrollbar style: thin by default, expands on hover,
/// neutral gray handle (dark and light mode). Call after every `ctx.set_visuals()`.
pub fn apply_scroll_style(ctx: &egui::Context) {
    ctx.global_style_mut(|style| {
        let s = &mut style.spacing.scroll;
        s.floating = true;
        s.bar_width = 8.0; // Max width when hovered
        s.floating_width = 3.0; // Thin resting width
        s.floating_allocated_width = 0.0;
        s.handle_min_length = 20.0;
        s.bar_inner_margin = 2.0;
        s.bar_outer_margin = 0.0;
        // Use foreground (fg_stroke) color — always contrasts with background
        s.foreground_color = true;
        // Resting: nearly invisible
        s.dormant_background_opacity = 0.0;
        s.dormant_handle_opacity = 0.0;
        // Active (pointer in scroll area): subtle hint
        s.active_background_opacity = 0.0;
        s.active_handle_opacity = 0.4;
        // Interacting (hovering/dragging the bar itself): clearly visible
        s.interact_background_opacity = 0.04;
        s.interact_handle_opacity = 0.7;
    });
}

// === ICONS (Remix Icon Mappings) ===
pub const ICON_ARROW_LEFT: &str = "\u{EA64}"; // Left Arrow
pub const ICON_ARROW_RIGHT: &str = "\u{EA6E}"; // Right Arrow
pub const ICON_ARROW_UP: &str = "\u{EA78}"; // Up Arrow
pub const ICON_REFRESH: &str = "\u{F064}"; // Refresh
pub const ICON_HOME: &str = "\u{EE1B}"; // Home/PC
pub const ICON_GRID: &str = "\u{ED9E}"; // Grid
pub const ICON_LIST: &str = "\u{EF3E}"; // List
pub const ICON_SEARCH: &str = "\u{F0D1}"; // Magnifier
pub const ICON_FOLDER_ADD: &str = "\u{ED5A}"; // New Folder
pub const ICON_DETAILS: &str = "\u{ECEA}"; // Details (file-info-line)
pub const ICON_VIEW_COLUMNS: &str = "view_columns";
pub const ICON_VIEW_DETAILS: &str = "view_details";
pub const ICON_VIEW_MILLER: &str = "view_miller";
pub const ICON_FOLDER: &str = "\u{ED9F}"; // Folder (folder-line)
pub const ICON_FILE: &str = "\u{ECD3}"; // File (file-line)

#[cfg(test)]
mod tests;

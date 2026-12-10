//! Выбор, как правило раскраски применяется к строке списка.

use eframe::egui::{self, Color32};

pub(crate) const PREFERENCE_KEY: &str = "color_rules_name_only";
/// Насыщенность подсветки строки: 0 — еле видно, 100 — максимальная сочность.
pub(crate) const OPACITY_KEY: &str = "color_rules_opacity";
/// 55% — цвет правила виден сразу, но текст поверх остаётся читаемым.
pub(crate) const DEFAULT_OPACITY: u8 = 55;
pub(crate) const MIN_OPACITY: u8 = 0;
pub(crate) const MAX_OPACITY: u8 = 100;

/// По умолчанию красится вся строка; имя — только при включённом флаге.
pub(crate) fn from_preference(value: Option<&str>) -> bool {
    value == Some("true")
}

pub(crate) fn remember(ctx: &egui::Context, enabled: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(PREFERENCE_KEY), enabled));
    ctx.request_repaint();
}

/// `true`, если правило должно красить только имя файла.
pub(crate) fn name_only(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::new(PREFERENCE_KEY)))
        .unwrap_or(false)
}

/// Сохранённая насыщенность подсветки (0..100).
pub(crate) fn opacity_from_preference(value: Option<&str>) -> u8 {
    value
        .and_then(|value| value.parse::<u8>().ok())
        .map(|value| value.clamp(MIN_OPACITY, MAX_OPACITY))
        .unwrap_or(DEFAULT_OPACITY)
}

pub(crate) fn remember_opacity(ctx: &egui::Context, opacity: u8) {
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new(OPACITY_KEY), opacity.clamp(MIN_OPACITY, MAX_OPACITY));
    });
    ctx.request_repaint();
}

pub(crate) fn opacity(ctx: &egui::Context) -> u8 {
    ctx.data(|data| data.get_temp::<u8>(egui::Id::new(OPACITY_KEY)))
        .unwrap_or(DEFAULT_OPACITY)
        .clamp(MIN_OPACITY, MAX_OPACITY)
}

/// Фон строки под цвет правила с текущей насыщенностью.
pub(crate) fn row_fill_with(color: Color32, opacity: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), opacity)
}

/// Фон строки с насыщенностью из настроек.
pub(crate) fn row_fill(ctx: &egui::Context, color: Color32) -> Color32 {
    row_fill_with(color, opacity(ctx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preference_defaults_to_full_row() {
        assert!(!from_preference(None));
        assert!(!from_preference(Some("false")));
        assert!(from_preference(Some("true")));
    }

    #[test]
    fn opacity_preference_clamps() {
        assert_eq!(opacity_from_preference(None), DEFAULT_OPACITY);
        assert_eq!(opacity_from_preference(Some("0")), 0);
        assert_eq!(opacity_from_preference(Some("100")), 100);
        assert_eq!(opacity_from_preference(Some("255")), MAX_OPACITY);
        assert_eq!(opacity_from_preference(Some("junk")), DEFAULT_OPACITY);
    }

    #[test]
    fn row_fill_keeps_the_rule_hue_but_is_transparent() {
        let fill = row_fill_with(Color32::from_rgb(220, 40, 40), DEFAULT_OPACITY);
        // Color32 хранит премультиплицированный цвет: каналы уже умножены на альфу.
        assert!(fill.a() <= DEFAULT_OPACITY);
        assert!(fill.r() > fill.g());
        assert!(fill.r() > fill.b());
        assert_eq!(fill.g(), fill.b());
    }

    #[test]
    fn juicier_opacity_keeps_more_of_the_hue() {
        let color = Color32::from_rgb(220, 40, 40);
        let pale = row_fill_with(color, MIN_OPACITY);
        let juicy = row_fill_with(color, MAX_OPACITY);
        assert_eq!(pale.a(), 0);
        assert!(juicy.r() > pale.r());
    }
}

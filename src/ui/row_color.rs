//! Выбор, как правило раскраски применяется к строке списка.

use eframe::egui::{self, Color32};

pub(crate) const PREFERENCE_KEY: &str = "color_rules_name_only";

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

/// Фон строки под цвет правила: слабый ровный тон, не мешающий тексту.
pub(crate) fn row_fill(color: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34)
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
    fn row_fill_keeps_the_rule_hue_but_is_transparent() {
        let fill = row_fill(Color32::from_rgb(220, 40, 40));
        // Color32 хранит премультиплицированный цвет: каналы уже умножены на альфу.
        assert!(fill.a() < 64);
        assert!(fill.r() > fill.g());
        assert!(fill.r() > fill.b());
        assert_eq!(fill.g(), fill.b());
    }
}

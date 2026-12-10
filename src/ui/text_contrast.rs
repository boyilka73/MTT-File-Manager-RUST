//! Читаемость текста: авто-инверсия при слабом контрасте плюс ручной выбор.

use crate::ui::theme::palette::Palette;
use eframe::egui::{self, Color32};

pub(crate) const PREFERENCE_KEY: &str = "theme_text_contrast";
/// Ниже этого контраста (WCAG) текст нечитаем и меняется на белый/чёрный.
const MIN_CONTRAST: f32 = 3.0;
/// Для вторичного текста достаточно мягкого порога.
const MIN_SECONDARY_CONTRAST: f32 = 2.2;
const LIGHT_TEXT: Color32 = Color32::from_rgb(236, 236, 236);
const DARK_TEXT: Color32 = Color32::from_rgb(20, 20, 20);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextContrast {
    /// Держать исходный цвет, пока он читаем.
    #[default]
    Auto,
    /// Принудительно светлый текст.
    Light,
    /// Принудительно тёмный текст.
    Dark,
}

impl TextContrast {
    pub(crate) const ALL: [Self; 3] = [Self::Auto, Self::Light, Self::Dark];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(crate) fn from_key(value: &str) -> Self {
        match value {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::Auto,
        }
    }
}

pub(crate) fn from_preference(value: Option<&str>) -> TextContrast {
    value.map_or(TextContrast::Auto, TextContrast::from_key)
}

pub(crate) fn remember(ctx: &egui::Context, mode: TextContrast) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(PREFERENCE_KEY), mode));
    ctx.request_repaint();
}

pub(crate) fn current(ctx: &egui::Context) -> TextContrast {
    ctx.data(|data| data.get_temp::<TextContrast>(egui::Id::new(PREFERENCE_KEY)))
        .unwrap_or_default()
}

/// Правка палитры под выбранный режим и фактический контраст фона.
pub(crate) fn apply(palette: &mut Palette, mode: TextContrast) {
    let background = palette.background;
    palette.text = readable(palette.text, background, MIN_CONTRAST, mode);
    palette.secondary = readable(palette.secondary, background, MIN_SECONDARY_CONTRAST, mode);
}

fn readable(
    foreground: Color32,
    background: Color32,
    minimum: f32,
    mode: TextContrast,
) -> Color32 {
    match mode {
        TextContrast::Light => LIGHT_TEXT,
        TextContrast::Dark => DARK_TEXT,
        TextContrast::Auto => {
            if contrast(foreground, background) >= minimum {
                foreground
            } else if luma(background) > 0.5 {
                DARK_TEXT
            } else {
                LIGHT_TEXT
            }
        }
    }
}

/// Относительная яркость по WCAG.
fn luma(color: Color32) -> f32 {
    let channel = |value: u8| {
        let value = value as f32 / 255.0;
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
}

fn contrast(first: Color32, second: Color32) -> f32 {
    let (a, b) = (luma(first), luma(second));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette(text: Color32, background: Color32) -> Palette {
        Palette {
            background,
            surface: background,
            input: background,
            raised: background,
            hover: background,
            active: background,
            border: background,
            text,
            secondary: text,
            accent: text,
            selection: background,
            selection_text: text,
        }
    }

    #[test]
    fn preference_round_trips() {
        assert_eq!(from_preference(None), TextContrast::Auto);
        assert_eq!(from_preference(Some("auto")), TextContrast::Auto);
        assert_eq!(from_preference(Some("light")), TextContrast::Light);
        assert_eq!(from_preference(Some("dark")), TextContrast::Dark);
        assert_eq!(from_preference(Some("bogus")), TextContrast::Auto);
    }

    #[test]
    fn unreadable_text_is_inverted_automatically() {
        // Тёмный текст на тёмном фоне — нечитаем, должен стать светлым.
        let mut p = palette(Color32::from_rgb(30, 30, 30), Color32::from_rgb(20, 20, 20));
        apply(&mut p, TextContrast::Auto);
        assert!(luma(p.text) > luma(p.background));
    }

    #[test]
    fn readable_text_is_left_alone() {
        let text = Color32::from_rgb(240, 240, 240);
        let mut p = palette(text, Color32::from_rgb(20, 20, 20));
        apply(&mut p, TextContrast::Auto);
        assert_eq!(p.text, text);
    }

    #[test]
    fn manual_modes_force_the_side() {
        let mut light = palette(Color32::BLACK, Color32::WHITE);
        apply(&mut light, TextContrast::Light);
        assert_eq!(light.text, LIGHT_TEXT);
        let mut dark = palette(Color32::WHITE, Color32::BLACK);
        apply(&mut dark, TextContrast::Dark);
        assert_eq!(dark.text, DARK_TEXT);
    }
}

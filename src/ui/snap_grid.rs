//! Магнитная сетка `Quadro-View`: мелкий шаг, гистерезис и плавное прилипание.

use eframe::egui;

pub(crate) const PREFERENCE_KEY: &str = "workspace_snap_divisions";
/// 16 делений на сторону — шаг 6.25%: мелко, но граница заметно «щёлкает».
pub(crate) const DEFAULT_DIVISIONS: u32 = 16;
pub(crate) const MIN_DIVISIONS: u32 = 2;
pub(crate) const MAX_DIVISIONS: u32 = 64;
/// Доля шага, в пределах которой граница держится за точку: даёт «отрыв».
const HOLD_FRACTION: f32 = 0.5;

/// Число делений сетки из сохранённой настройки.
pub(crate) fn from_preference(value: Option<&str>) -> u32 {
    value
        .and_then(|value| value.parse::<u32>().ok())
        .map(|value| value.clamp(MIN_DIVISIONS, MAX_DIVISIONS))
        .unwrap_or(DEFAULT_DIVISIONS)
}

pub(crate) fn remember(ctx: &egui::Context, divisions: u32) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(PREFERENCE_KEY), divisions));
    ctx.request_repaint();
}

pub(crate) fn divisions(ctx: &egui::Context) -> u32 {
    ctx.data(|data| data.get_temp::<u32>(egui::Id::new(PREFERENCE_KEY)))
        .map(|value| value.clamp(MIN_DIVISIONS, MAX_DIVISIONS))
        .unwrap_or(DEFAULT_DIVISIONS)
}

/// Ближайшая точка сетки для доли.
pub(crate) fn nearest(ratio: f32, divisions: u32) -> f32 {
    let shares = divisions.max(1) as f32;
    (ratio * shares).round() / shares
}

/// Магнитная доля в зависимости от удержания: пока курсор ближе половины шага
/// к `held`, граница держится за снап; дальше — «отрывается» к соседней точке.
pub(crate) fn resolve(pointer: f32, held: f32, divisions: u32) -> f32 {
    if !pointer.is_finite() {
        return held;
    }
    let step = 1.0 / divisions.max(1) as f32;
    if (pointer - held).abs() < step * HOLD_FRACTION {
        return held;
    }
    nearest(pointer, divisions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_preference_clamp() {
        assert_eq!(from_preference(None), DEFAULT_DIVISIONS);
        assert_eq!(from_preference(Some("32")), 32);
        assert_eq!(from_preference(Some("1")), MIN_DIVISIONS);
        assert_eq!(from_preference(Some("999")), MAX_DIVISIONS);
        assert_eq!(from_preference(Some("abc")), DEFAULT_DIVISIONS);
    }

    #[test]
    fn nearest_lands_on_fine_shares() {
        assert!((nearest(0.51, 16) - 0.5).abs() < 1e-6);
        assert!((nearest(0.62, 16) - 0.625).abs() < 1e-6);
        assert!((nearest(1.0, 16) - 1.0).abs() < 1e-6);
        assert!((nearest(0.03, 64) - 0.03125).abs() < 1e-6);
    }

    #[test]
    fn held_point_holds_inside_the_dead_zone_then_detaches() {
        let step = 1.0 / 16.0;
        // Половина шага — держим точку.
        assert!((resolve(0.5 + step * 0.4, 0.5, 16) - 0.5).abs() < 1e-6);
        // Вышли за половину шага — магнит тянет к следующей точке.
        assert!((resolve(0.5 + step * 0.6, 0.5, 16) - 0.5 - step).abs() < 1e-6);
    }

    #[test]
    fn non_finite_pointer_keeps_the_held_ratio() {
        assert!((resolve(f32::NAN, 0.375, 16) - 0.375).abs() < 1e-6);
    }
}

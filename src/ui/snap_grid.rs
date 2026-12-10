//! Магнитная сетка `Quadro-View`: нарастающее притяжение, «резинка» и отрыв.

use eframe::egui;

pub(crate) const PREFERENCE_KEY: &str = "workspace_snap_divisions";
/// 16 делений на сторону — шаг 6.25%: мелко, но граница заметно «щёлкает».
pub(crate) const DEFAULT_DIVISIONS: u32 = 16;
pub(crate) const MIN_DIVISIONS: u32 = 2;
pub(crate) const MAX_DIVISIONS: u32 = 64;

/// Доля шага, с которой граница примагничивается к точке при пролёте мимо.
const ATTACH_RADIUS: f32 = 0.30;
/// За сколько секунд тяги магнит выходит на полную силу.
const STRETCH_SECS: f32 = 0.22;
/// Удержание на старте: 0.35 шага — короткая тяга отрывает почти сразу.
const MIN_HOLD: f32 = 0.35;
/// Удержание на пике силы: долгая тяга держит до 0.75 шага, затем отрыв.
const MAX_HOLD: f32 = 0.75;
/// Какая доля натяжения доходит до движения границы — остальное «пружинит».
const RUBBER: f32 = 0.35;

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

/// Состояние магнита одной границы: к какой точке прилип и насколько растянут.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Magnet {
    /// Точка, за которую граница держится прямо сейчас.
    point: Option<f32>,
    /// Насколько магнит растянут: 0 — только прилип, 1 — вот-вот оторвётся.
    stretch: f32,
    /// Точку, от которой магнит только что оторвали, не цепляем снова.
    detached_from: Option<f32>,
}

impl Magnet {
    /// Прилипшая точка сетки, если магнит держит.
    pub(crate) fn attached(&self) -> Option<f32> {
        self.point
    }

    /// Насколько магнит растянут: 0 — только прилип, 1 — вот-вот оторвётся.
    pub(crate) fn stretch(&self) -> f32 {
        self.stretch
    }

    pub(crate) fn release(&mut self) {
        self.detached_from = self.point;
        self.point = None;
        self.stretch = 0.0;
    }

    /// Старт перетаскивания: граница держится за свою же точку без натяжения.
    pub(crate) fn begin(&mut self, ratio: f32, divisions: u32) {
        if self.point.is_none() {
            self.point = Some(nearest(ratio, divisions));
            self.stretch = 0.0;
            self.detached_from = None;
        }
    }

    /// Доля границы на кадр: сначала тянется «резинкой», затем отрывается.
    pub(crate) fn ratio(&mut self, pointer: f32, divisions: u32, dt: f32) -> f32 {
        if !pointer.is_finite() {
            return self.point.unwrap_or(0.5);
        }
        let divisions = divisions.max(1);
        let step = 1.0 / divisions as f32;
        let dt = if dt.is_finite() && dt > 0.0 {
            dt
        } else {
            1.0 / 144.0
        };

        let Some(held) = self.point else {
            if let Some(avoid) = self.detached_from {
                // Отошли от брошенной точки — можно цепляться за следующую.
                if (pointer - avoid).abs() > step {
                    self.detached_from = None;
                }
            }
            let candidate = nearest(pointer, divisions);
            if (pointer - candidate).abs() > step * ATTACH_RADIUS
                || self.detached_from == Some(candidate)
            {
                return pointer;
            }
            self.point = Some(candidate);
            self.stretch = 0.0;
            return candidate;
        };

        // Смена числа делений могла сдвинуть сетку — переносим магнит на новую точку.
        let point = nearest(held, divisions);
        self.point = Some(point);
        let pull = pointer - point;

        self.stretch = (self.stretch + dt / STRETCH_SECS).min(1.0);

        // Сила растёт со временем тяги: короткий дёрг отрывает, долгая тяга держит крепче.
        let hold = step * (MIN_HOLD + (MAX_HOLD - MIN_HOLD) * self.stretch);
        if pull.abs() >= hold {
            self.release();
            return pointer;
        }
        // Граница отстаёт от курсора — видимое натяжение «слизи».
        point + pull * RUBBER * self.stretch
    }
}

/// Магнит конкретной границы, живущий в данных контекста.
pub(crate) fn magnet(ctx: &egui::Context, key: egui::Id) -> Magnet {
    ctx.data(|data| data.get_temp::<Magnet>(key)).unwrap_or_default()
}

pub(crate) fn remember_magnet(ctx: &egui::Context, key: egui::Id, magnet: Magnet) {
    ctx.data_mut(|data| data.insert_temp(key, magnet));
}

pub(crate) fn forget_magnet(ctx: &egui::Context, key: egui::Id) {
    ctx.data_mut(|data| data.remove::<Magnet>(key));
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 1.0 / 16.0;
    const FRAME: f32 = 1.0 / 144.0;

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
    fn begin_holds_the_current_point_without_stretch() {
        let mut magnet = Magnet::default();
        let ratio = magnet.ratio(0.5, 16, FRAME);
        assert_eq!(magnet.attached(), Some(0.5));
        assert!((ratio - 0.5).abs() < 1e-6);
        assert_eq!(magnet.stretch(), 0.0);

        assert_eq!(magnet.attached(), Some(0.5));
    }

    #[test]
    fn start_from_an_off_grid_split_snaps_to_the_grid() {
        let mut magnet = Magnet::default();
        magnet.begin(1.0 / 3.0, 16);
        assert_eq!(magnet.attached(), Some(nearest(1.0 / 3.0, 16)));
    }

    #[test]
    fn passing_near_a_point_attaches_the_magnet() {
        let mut magnet = Magnet::default();
        let ratio = magnet.ratio(0.5 + STEP * 0.2, 16, FRAME);
        assert_eq!(magnet.attached(), Some(0.5));
        assert!((ratio - 0.5).abs() < 1e-6);
    }

    #[test]
    fn far_from_any_point_the_divider_is_free() {
        let mut magnet = Magnet::default();
        let pointer = 0.5 + STEP * 0.5;
        let ratio = magnet.ratio(pointer, 16, FRAME);
        assert_eq!(magnet.attached(), None);
        assert!((ratio - pointer).abs() < 1e-6);
    }

    #[test]
    fn short_pull_stretches_instead_of_detaching() {
        let mut magnet = Magnet::default();
        magnet.ratio(0.5, 16, FRAME);
        let mut ratio = 0.5;
        for _ in 0..20 {
            ratio = magnet.ratio(0.5 + STEP * 0.15, 16, FRAME);
        }
        assert_eq!(magnet.attached(), Some(0.5), "магнит обязан держать");
        assert!(magnet.stretch() > 0.0);
        assert!(ratio > 0.5, "граница тянется за курсором");
        assert!(ratio < 0.5 + STEP * 0.15, "но отстаёт — резинка");
    }

    #[test]
    fn long_pull_rips_the_magnet_off() {
        let mut magnet = Magnet::default();
        magnet.ratio(0.5, 16, FRAME);
        let mut ratio = 0.5;
        for _ in 0..40 {
            ratio = magnet.ratio(0.5 + STEP * 0.6, 16, FRAME);
        }
        assert_eq!(magnet.attached(), None, "за порогом магнит отрывается");
        assert!((ratio - (0.5 + STEP * 0.6)).abs() < 1e-6);
    }

    #[test]
    fn torn_point_does_not_grab_the_divider_back() {
        let mut magnet = Magnet::default();
        magnet.ratio(0.5, 16, FRAME);
        // Тяга за порог: магнит отрывается.
        for _ in 0..40 {
            magnet.ratio(0.5 + STEP * 0.6, 16, FRAME);
        }
        assert_eq!(magnet.attached(), None, "за порогом магнит отрывается");
        // Вернули курсор в радиус захвата — брошенная точка не должна ловить снова.
        let ratio = magnet.ratio(0.5 + STEP * 0.2, 16, FRAME);
        assert_eq!(magnet.attached(), None);
        assert!((ratio - (0.5 + STEP * 0.2)).abs() < 1e-6);
    }

    #[test]
    fn strength_grows_with_tugging_time() {
        let mut soft = Magnet::default();
        soft.ratio(0.5, 16, FRAME);
        soft.ratio(0.5 + STEP * 0.2, 16, FRAME);

        let mut strong = Magnet::default();
        strong.ratio(0.5, 16, FRAME);
        for _ in 0..40 {
            strong.ratio(0.5 + STEP * 0.2, 16, FRAME);
        }
        assert!(strong.stretch() > soft.stretch());
        // Долгая тяга крепче: граница успела дойти ближе к точке.
        assert!(strong.attached().is_some());
    }

    #[test]
    fn changing_divisions_keeps_the_magnet_on_the_grid() {
        let mut magnet = Magnet::default();
        magnet.ratio(0.5, 16, FRAME);
        let ratio = magnet.ratio(0.5, 8, FRAME);
        assert!((ratio - 0.5).abs() < 1e-6);
    }

    #[test]
    fn non_finite_pointer_does_not_move_the_divider() {
        let mut magnet = Magnet::default();
        magnet.begin(0.375, 16);
        assert!((magnet.ratio(f32::NAN, 16, FRAME) - 0.375).abs() < 1e-6);
    }
}

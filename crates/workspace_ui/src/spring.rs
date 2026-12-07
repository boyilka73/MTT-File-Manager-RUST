//! Критически затухающая пружина и пул пружин для 144/240 Гц.
//!
//! Интегратор — точное решение критически затухающего осциллятора, поэтому шаг
//! 1/144 или 1/240 с любой жёсткостью не разваливается и не даёт ложных выбросов.

use std::collections::HashMap;

/// Минимальное время отклика из `ARCHITECTURE.md`.
pub const MIN_RESPONSE_SECS: f32 = 0.050;
/// Максимальное время отклика.
pub const MAX_RESPONSE_SECS: f32 = 0.120;
/// Время отклика по умолчанию (≈ 1/12 с).
pub const DEFAULT_RESPONSE_SECS: f32 = 0.083;

/// Считаем пружину остановившейся при расхождении меньше этой доли пикселя.
const SETTLE_EPSILON: f32 = 0.01;
/// Предел `dt`, чтобы подвисание кадра не проскакивало далеко вперёд.
const MAX_DT: f32 = 0.1;

/// Критически затухающая пружина, шагающая реальной дельтой кадра.
#[derive(Debug, Clone, PartialEq)]
pub struct SpringAnimator {
    value: f32,
    target: f32,
    velocity: f32,
    /// Собственная частота `ω`, выведенная из времени отклика.
    omega: f32,
    response_secs: f32,
    enabled: bool,
    speed: f32,
}

impl SpringAnimator {
    /// Пружина с временем отклика по умолчанию.
    pub fn new(initial: f32) -> Self {
        Self::with_response(initial, DEFAULT_RESPONSE_SECS)
    }

    /// Пружина с явным временем отклика, зажатым в 50..120 мс.
    pub fn with_response(initial: f32, response_secs: f32) -> Self {
        let response_secs = clamp_response(response_secs);
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            omega: omega_for(response_secs),
            response_secs,
            enabled: true,
            speed: 1.0,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn velocity(&self) -> f32 {
        self.velocity
    }

    pub fn response_secs(&self) -> f32 {
        self.response_secs
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Меняет время отклика, сохраняя текущее положение и скорость.
    pub fn set_response(&mut self, response_secs: f32) {
        self.response_secs = clamp_response(response_secs);
        self.omega = omega_for(self.response_secs);
    }

    /// Выключенная пружина прыгает к цели без анимации.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.snap_to(self.target);
        }
    }

    /// Глобальный множитель скорости; `1.0` — авторская скорость.
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = clamp_speed(speed);
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Перенацеливает пружину, сохраняя скорость — движение остаётся плавным.
    pub fn retarget(&mut self, target: f32) {
        if !target.is_finite() {
            return;
        }
        self.target = target;
        if !self.enabled {
            self.snap_to(target);
        }
    }

    /// Мгновенно ставит значение и цель (анимации отключены).
    pub fn snap_to(&mut self, value: f32) {
        if !value.is_finite() {
            return;
        }
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// `true`, если пружина уже в пределах субпикселя от цели.
    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < SETTLE_EPSILON && self.velocity.abs() < SETTLE_EPSILON
    }

    /// Шаг точным решением критически затухающего осциллятора.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 || !self.enabled || self.is_settled() {
            return;
        }
        let dt = (dt.min(MAX_DT)) * self.speed;
        let omega = self.omega;
        let offset = self.value - self.target;
        // x(t) = target + (A + B·t)·e^(-ωt), v(t) = (B - ω·(A + B·t))·e^(-ωt)
        let b = self.velocity + omega * offset;
        let decay = (-omega * dt).exp();
        let next_offset = (offset + b * dt) * decay;
        self.value = self.target + next_offset;
        self.velocity = (b - omega * (offset + b * dt)) * decay;
        if self.is_settled() {
            self.snap_to(self.target);
        }
    }
}

/// `ω` из времени отклика: полный оборот за `response_secs`.
fn omega_for(response_secs: f32) -> f32 {
    std::f32::consts::TAU / response_secs
}

fn clamp_response(response_secs: f32) -> f32 {
    if response_secs.is_finite() {
        response_secs.clamp(MIN_RESPONSE_SECS, MAX_RESPONSE_SECS)
    } else {
        DEFAULT_RESPONSE_SECS
    }
}

fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() && speed > 0.0 {
        speed.clamp(0.1, 8.0)
    } else {
        1.0
    }
}

/// Пул именованных пружин, которые шагаются одним вызовом за кадр.
#[derive(Debug, Clone, Default)]
pub struct SpringPool {
    springs: HashMap<u64, SpringAnimator>,
    enabled: bool,
    speed: f32,
    response_secs: f32,
}

impl SpringPool {
    pub fn new() -> Self {
        Self {
            springs: HashMap::new(),
            enabled: true,
            speed: 1.0,
            response_secs: DEFAULT_RESPONSE_SECS,
        }
    }

    /// Пружина по ключу; создаётся в `initial`, если её ещё нет.
    pub fn spring(&mut self, key: u64, initial: f32) -> &mut SpringAnimator {
        let enabled = self.enabled;
        let speed = self.speed;
        let response = self.response_secs;
        self.springs.entry(key).or_insert_with(|| {
            let mut spring = SpringAnimator::with_response(initial, response);
            spring.set_enabled(enabled);
            spring.set_speed(speed);
            spring
        })
    }

    pub fn get(&self, key: u64) -> Option<&SpringAnimator> {
        self.springs.get(&key)
    }

    /// Целевое значение пружины, если она существует.
    pub fn retarget(&mut self, key: u64, target: f32) {
        if let Some(spring) = self.springs.get_mut(&key) {
            spring.retarget(target);
        }
    }

    /// Мгновенно переставляет все пружины (анимации выключены).
    pub fn snap_all(&mut self, value: f32) {
        for spring in self.springs.values_mut() {
            spring.snap_to(value);
        }
    }

    /// Шагает все пружины на `dt` секунд.
    pub fn step_all(&mut self, dt: f32) {
        for spring in self.springs.values_mut() {
            spring.step(dt);
        }
    }

    /// Есть ли хоть одна незавершённая анимация — только тогда нужен repaint.
    pub fn has_active_animations(&self) -> bool {
        self.enabled && self.springs.values().any(|spring| !spring.is_settled())
    }

    /// Глобальное включение/выключение; выключение прыгает к целям.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        for spring in self.springs.values_mut() {
            spring.set_enabled(enabled);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Глобальный множитель скорости.
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = clamp_speed(speed);
        for spring in self.springs.values_mut() {
            spring.set_speed(self.speed);
        }
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Время отклика для новых пружин; существующие тоже обновляются.
    pub fn set_response(&mut self, response_secs: f32) {
        self.response_secs = clamp_response(response_secs);
        for spring in self.springs.values_mut() {
            spring.set_response(self.response_secs);
        }
    }

    pub fn response_secs(&self) -> f32 {
        self.response_secs
    }

    pub fn len(&self) -> usize {
        self.springs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.springs.is_empty()
    }

    /// Убирает пружины по предикату (например, после закрытия панели).
    pub fn retain(&mut self, mut keep: impl FnMut(u64) -> bool) {
        self.springs.retain(|key, _| keep(*key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ144: f32 = 1.0 / 144.0;
    const HZ240: f32 = 1.0 / 240.0;

    #[test]
    fn spring_converges_and_settles_at_144hz() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(100.0);
        for _ in 0..240 {
            spring.step(HZ144);
        }
        assert!(spring.is_settled());
        assert!((spring.value() - 100.0).abs() < 0.01);
    }

    #[test]
    fn spring_converges_and_settles_at_240hz() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(-42.0);
        for _ in 0..400 {
            spring.step(HZ240);
        }
        assert!(spring.is_settled());
        assert!((spring.value() + 42.0).abs() < 0.01);
    }

    #[test]
    fn critical_damping_never_overshoots() {
        for response in [MIN_RESPONSE_SECS, DEFAULT_RESPONSE_SECS, MAX_RESPONSE_SECS] {
            let mut spring = SpringAnimator::with_response(0.0, response);
            spring.retarget(10.0);
            for _ in 0..600 {
                spring.step(HZ240);
                assert!(spring.value() <= 10.001, "overshoot at {}", response);
            }
        }
    }

    #[test]
    fn retarget_mid_flight_preserves_velocity() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(100.0);
        for _ in 0..10 {
            spring.step(HZ144);
        }
        let velocity_before = spring.velocity();
        assert!(velocity_before > 0.0);
        spring.retarget(0.0);
        assert_eq!(spring.velocity(), velocity_before);
        assert_eq!(spring.target(), 0.0);
    }

    #[test]
    fn retarget_is_instant_for_the_next_frame() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(10.0);
        assert_eq!(spring.target(), 10.0);
        spring.step(HZ144);
        assert!(spring.value() > 0.0);
    }

    #[test]
    fn snap_to_jumps_without_animation() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(50.0);
        spring.snap_to(50.0);
        assert_eq!(spring.value(), 50.0);
        assert!(spring.is_settled());
    }

    #[test]
    fn disabled_spring_snaps_to_target() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(30.0);
        spring.set_enabled(false);
        assert_eq!(spring.value(), 30.0);
        spring.step(HZ144);
        assert_eq!(spring.value(), 30.0);
    }

    #[test]
    fn spring_ignores_a_zero_delta() {
        let mut spring = SpringAnimator::new(5.0);
        spring.retarget(50.0);
        spring.step(0.0);
        assert_eq!(spring.value(), 5.0);
    }

    #[test]
    fn response_time_is_clamped_to_the_documented_range() {
        let spring = SpringAnimator::with_response(0.0, 0.001);
        assert!((spring.response_secs() - MIN_RESPONSE_SECS).abs() < f32::EPSILON);
        let spring = SpringAnimator::with_response(0.0, 5.0);
        assert!((spring.response_secs() - MAX_RESPONSE_SECS).abs() < f32::EPSILON);
        let spring = SpringAnimator::with_response(0.0, f32::NAN);
        assert!((spring.response_secs() - DEFAULT_RESPONSE_SECS).abs() < f32::EPSILON);
    }

    #[test]
    fn faster_response_reaches_target_sooner() {
        let mut fast = SpringAnimator::with_response(0.0, MIN_RESPONSE_SECS);
        let mut slow = SpringAnimator::with_response(0.0, MAX_RESPONSE_SECS);
        fast.retarget(100.0);
        slow.retarget(100.0);
        for _ in 0..8 {
            fast.step(HZ144);
            slow.step(HZ144);
        }
        assert!(fast.value() > slow.value(), "fast={} slow={}", fast.value(), slow.value());
    }

    #[test]
    fn pool_steps_every_spring() {
        let mut pool = SpringPool::new();
        pool.spring(1, 0.0).retarget(10.0);
        pool.spring(2, 0.0).retarget(-10.0);
        assert!(pool.has_active_animations());
        for _ in 0..400 {
            pool.step_all(HZ240);
        }
        assert!(!pool.has_active_animations());
        assert!((pool.get(1).map(|s| s.value()).unwrap_or_default() - 10.0).abs() < 0.01);
        assert!((pool.get(2).map(|s| s.value()).unwrap_or_default() + 10.0).abs() < 0.01);
    }

    #[test]
    fn pool_created_after_disable_is_already_snapped() {
        let mut pool = SpringPool::new();
        pool.set_enabled(false);
        pool.spring(7, 3.0).retarget(90.0);
        assert!(!pool.has_active_animations());
        assert_eq!(pool.get(7).map(|s| s.value()), Some(90.0));
        pool.set_enabled(true);
        assert!(!pool.has_active_animations());
    }

    #[test]
    fn pool_speed_multiplier_applies_to_existing_springs() {
        let mut pool = SpringPool::new();
        pool.spring(1, 0.0).retarget(100.0);
        pool.set_speed(4.0);
        assert_eq!(pool.speed(), 4.0);
        assert_eq!(pool.get(1).map(|s| s.velocity()), Some(0.0));
        for _ in 0..4 {
            pool.step_all(HZ144);
        }
        assert!(
            pool.get(1).map(|s| s.value()).unwrap_or_default() > 20.0,
            "value={:?}",
            pool.get(1).map(|s| s.value())
        );
    }

    #[test]
    fn pool_retain_drops_closed_panels() {
        let mut pool = SpringPool::new();
        pool.spring(1, 0.0);
        pool.spring(2, 0.0);
        pool.retain(|key| key != 1);
        assert_eq!(pool.len(), 1);
        assert!(pool.get(1).is_none());
    }

    #[test]
    fn pool_response_change_reaches_existing_springs() {
        let mut pool = SpringPool::new();
        pool.spring(1, 0.0);
        pool.set_response(0.05);
        assert!((pool.response_secs() - 0.05).abs() < f32::EPSILON);
        assert!((pool.get(1).map(|s| s.response_secs()).unwrap_or_default() - 0.05).abs() < 1e-6);
    }

    #[test]
    fn settled_pool_requests_no_repaint() {
        let mut pool = SpringPool::new();
        pool.spring(1, 5.0).retarget(5.0);
        assert!(!pool.has_active_animations());
    }

    #[test]
    fn spring_stays_finite_on_a_hitch_frame() {
        let mut spring = SpringAnimator::with_response(0.0, MIN_RESPONSE_SECS);
        spring.retarget(500.0);
        spring.step(0.5);
        assert!(spring.value().is_finite() && spring.velocity().is_finite());
        assert!(spring.value() <= 500.001);
    }
}

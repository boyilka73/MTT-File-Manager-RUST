//! BSP-мультипанель, пружинные анимации, цветовые правила и нативный менеджер тем.
//!
//! Границы крейта: только состояние и математика — ни `eframe`/`egui`, ни работы
//! с UI-потоком. Хост держит раскладку в своём состоянии, зовёт [`SpringAnimator::step`]
//! раз в кадр с реальным `dt` и рисует полученные прямоугольники. Логика
//! обновляется мгновенно, интерполируется только визуальное значение.

pub mod color_rules;
pub mod layout;
pub mod spring;
pub mod theme;

pub use color_rules::{
    now_secs, parse_hex, ColorRule, CompiledColorRules, CompiledRule, GitStatus, RuleAttributes,
    RuleInput,
};
pub use layout::{
    build_custom_grid, default_profile_dir, grid_dimensions, sanitize_name, GridPreset, PaneNode,
    Rect, SessionState, SplitDirection, SplitHandle, SyncNavigation, TabState, WorkspaceLayout,
    WorkspaceStore, MAX_GRID_SIDE, MAX_PANES,
};
pub use spring::{
    SpringAnimator, SpringPool, DEFAULT_RESPONSE_SECS, MAX_RESPONSE_SECS, MIN_RESPONSE_SECS,
};
pub use theme::{
    Density, DockLayout, DockZone, ElementState, ElementStyle, FontSet, FontSpec, Gesture,
    GestureAction, GestureBinding, Gradient, GradientStop, Rgba, Theme, ThemeElement, ThemeFormat,
    ThemeManager, ThemePreset,
};

/// Ошибки раскладки, правил и тем.
#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("правилу нужен хотя бы один признак")]
    EmptyRule,
    #[error("'{0}' не является цветом #RRGGBB")]
    InvalidColor(String),
    #[error("маска не разбирается: {0}")]
    InvalidMask(String),
    #[error("регулярное выражение не разбирается: {0}")]
    InvalidRegex(String),
    #[error("тема не проходит схему: {0}")]
    InvalidTheme(String),
    #[error("панелей {0}, а максимум — {MAX_PANES}")]
    TooManyPanes(usize),
    #[error("панель {0} уже существует")]
    DuplicatePane(u32),
    #[error("панель {0} не найдена")]
    PaneNotFound(u32),
    #[error("нельзя закрыть последнюю панель")]
    LastPane,
    #[error("'{name}' не разбирается: {message}")]
    Parse { name: String, message: String },
    #[error("ошибка ввода-вывода для {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

//! Нативный менеджер тем: пресеты, кастомизация элементов, импорт/экспорт и токен-оверрайды.

use crate::WorkspaceError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Цвет с плавающей прозрачностью 0..1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    /// Прозрачность: 0 — невидимо, 1 — непрозрачно.
    pub alpha: f32,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, alpha: 1.0 }
    }

    pub fn with_alpha(mut self, alpha: f32) -> Self {
        self.alpha = clamp_alpha(alpha);
        self
    }

    /// `#RRGGBB` без альфы — формат, который понимает UI-палитра.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.strip_prefix('#').unwrap_or(hex);
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self {
            r: u8::from_str_radix(&hex[0..2], 16).ok()?,
            g: u8::from_str_radix(&hex[2..4], 16).ok()?,
            b: u8::from_str_radix(&hex[4..6], 16).ok()?,
            alpha: 1.0,
        })
    }
}

fn clamp_alpha(alpha: f32) -> f32 {
    if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Точка градиента.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    /// Позиция 0..1 вдоль градиента.
    pub offset: f32,
    pub color: Rgba,
}

/// Линейный или радиальный градиент фона элемента.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gradient {
    Linear {
        angle_deg: f32,
        stops: Vec<GradientStop>,
    },
    Radial {
        center: [f32; 2],
        radius: f32,
        stops: Vec<GradientStop>,
    },
}

impl Gradient {
    pub fn stops(&self) -> &[GradientStop] {
        match self {
            Self::Linear { stops, .. } | Self::Radial { stops, .. } => stops,
        }
    }
}

/// Цвета одного элемента интерфейса во всех состояниях.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ElementStyle {
    pub normal: Rgba,
    pub hovered: Rgba,
    pub active: Rgba,
    pub disabled: Rgba,
    /// Дополнительная прозрачность поверх цвета.
    pub alpha: f32,
    pub corner_radius: f32,
}

impl Default for ElementStyle {
    fn default() -> Self {
        let base = Rgba::rgb(0x2B, 0x2B, 0x2B);
        Self {
            normal: base,
            hovered: Rgba::rgb(0x33, 0x33, 0x33),
            active: Rgba::rgb(0x3D, 0x3D, 0x3D),
            disabled: Rgba::rgb(0x80, 0x80, 0x80).with_alpha(0.5),
            alpha: 1.0,
            corner_radius: 4.0,
        }
    }
}

impl ElementStyle {
    pub fn new(normal: Rgba, hovered: Rgba, active: Rgba, disabled: Rgba) -> Self {
        Self {
            normal,
            hovered,
            active,
            disabled,
            ..Self::default()
        }
    }

    /// Цвет состояния с учётом общей прозрачности элемента.
    pub fn color_for_state(&self, state: ElementState) -> Rgba {
        let color = match state {
            ElementState::Normal => self.normal,
            ElementState::Hovered => self.hovered,
            ElementState::Active => self.active,
            ElementState::Disabled => self.disabled,
        };
        color.with_alpha(color.alpha * clamp_alpha(self.alpha))
    }
}

/// Состояние элемента интерфейса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementState {
    Normal,
    Hovered,
    Active,
    Disabled,
}

/// Элементы, которые пользователь перекрашивает по отдельности.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThemeElement {
    WindowBackground,
    SidebarBackground,
    ListBackground,
    RowHovered,
    RowSelected,
    HeaderBackground,
    ToolbarBackground,
    StatusBarBackground,
    AddressBarBackground,
    TabActive,
    TabInactive,
    Accent,
    TextPrimary,
    TextSecondary,
    Border,
    PanelDivider,
    Scrollbar,
    PreviewBackground,
}

impl ThemeElement {
    pub const ALL: [Self; 18] = [
        Self::WindowBackground,
        Self::SidebarBackground,
        Self::ListBackground,
        Self::RowHovered,
        Self::RowSelected,
        Self::HeaderBackground,
        Self::ToolbarBackground,
        Self::StatusBarBackground,
        Self::AddressBarBackground,
        Self::TabActive,
        Self::TabInactive,
        Self::Accent,
        Self::TextPrimary,
        Self::TextSecondary,
        Self::Border,
        Self::PanelDivider,
        Self::Scrollbar,
        Self::PreviewBackground,
    ];

    /// Стабильный ключ для TOML/YAML и оверрайдов.
    pub fn key(self) -> &'static str {
        match self {
            Self::WindowBackground => "window_background",
            Self::SidebarBackground => "sidebar_background",
            Self::ListBackground => "list_background",
            Self::RowHovered => "row_hovered",
            Self::RowSelected => "row_selected",
            Self::HeaderBackground => "header_background",
            Self::ToolbarBackground => "toolbar_background",
            Self::StatusBarBackground => "status_bar_background",
            Self::AddressBarBackground => "address_bar_background",
            Self::TabActive => "tab_active",
            Self::TabInactive => "tab_inactive",
            Self::Accent => "accent",
            Self::TextPrimary => "text_primary",
            Self::TextSecondary => "text_secondary",
            Self::Border => "border",
            Self::PanelDivider => "panel_divider",
            Self::Scrollbar => "scrollbar",
            Self::PreviewBackground => "preview_background",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|element| element.key() == key)
    }
}

/// Подписи и размеры шрифтов темы.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSpec {
    pub family: String,
    pub size: f32,
    /// Толщина 100..900, как в CSS.
    pub weight: u16,
    pub letter_spacing: f32,
    pub line_height: f32,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self {
            family: "Segoe UI Variable Text".to_string(),
            size: 13.0,
            weight: 400,
            letter_spacing: 0.0,
            line_height: 1.35,
        }
    }
}

/// Набор шрифтов: интерфейс и моноширинный.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FontSet {
    pub ui: FontSpec,
    pub mono: FontSpec,
}

impl FontSet {
    fn dark_defaults() -> Self {
        Self {
            ui: FontSpec::default(),
            mono: FontSpec {
                family: "Cascadia Mono".to_string(),
                size: 13.0,
                weight: 400,
                letter_spacing: 0.0,
                line_height: 1.35,
            },
        }
    }
}

/// Плотность сетки с точностью до пикселя.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Density {
    pub row_height_px: u32,
    pub cell_padding_px: u32,
    pub icon_size_px: u32,
    pub grid_gap_px: u32,
    pub indent_px: u32,
    pub tab_height_px: u32,
}

impl Default for Density {
    fn default() -> Self {
        Self {
            row_height_px: 28,
            cell_padding_px: 6,
            icon_size_px: 20,
            grid_gap_px: 8,
            indent_px: 16,
            tab_height_px: 32,
        }
    }
}

impl Density {
    /// Зажимает значения в разумные пределы после ввода пользователем.
    pub fn sanitized(self) -> Self {
        let clamp = |value: u32, min: u32, max: u32| value.clamp(min, max);
        Self {
            row_height_px: clamp(self.row_height_px, 16, 64),
            cell_padding_px: clamp(self.cell_padding_px, 0, 24),
            icon_size_px: clamp(self.icon_size_px, 12, 128),
            grid_gap_px: clamp(self.grid_gap_px, 0, 48),
            indent_px: clamp(self.indent_px, 0, 64),
            tab_height_px: clamp(self.tab_height_px, 20, 64),
        }
    }
}

/// Зона окна, куда можно переставить элемент интерфейса.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DockZone {
    Top,
    Bottom,
    Left,
    Right,
    Hidden,
}

impl DockZone {
    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
            Self::Hidden => "hidden",
        }
    }
}

/// Модульная раскладка элементов интерфейса по зонам окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockLayout {
    pub address_bar: DockZone,
    pub tabs: DockZone,
    pub sidebar: DockZone,
    pub status_bar: DockZone,
    pub preview: DockZone,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self {
            address_bar: DockZone::Top,
            tabs: DockZone::Top,
            sidebar: DockZone::Left,
            status_bar: DockZone::Bottom,
            preview: DockZone::Right,
        }
    }
}

/// Жест мышью, который можно переназначить.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gesture {
    Drag,
    MiddleClick,
    WheelCtrl,
    WheelShift,
    WheelAlt,
    EdgeLeft,
    EdgeRight,
    EdgeTop,
    EdgeBottom,
}

impl Gesture {
    pub const ALL: [Self; 9] = [
        Self::Drag,
        Self::MiddleClick,
        Self::WheelCtrl,
        Self::WheelShift,
        Self::WheelAlt,
        Self::EdgeLeft,
        Self::EdgeRight,
        Self::EdgeTop,
        Self::EdgeBottom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Drag => "drag",
            Self::MiddleClick => "middle_click",
            Self::WheelCtrl => "wheel_ctrl",
            Self::WheelShift => "wheel_shift",
            Self::WheelAlt => "wheel_alt",
            Self::EdgeLeft => "edge_left",
            Self::EdgeRight => "edge_right",
            Self::EdgeTop => "edge_top",
            Self::EdgeBottom => "edge_bottom",
        }
    }
}

/// Действие, привязанное к жесту.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GestureAction {
    Move,
    Copy,
    NewTab,
    SwitchPanel,
    Zoom,
    ScrollHorizontal,
    Back,
    Forward,
    Up,
    Menu,
    None,
}

/// Привязка жеста к действию.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureBinding {
    pub gesture: Gesture,
    pub action: GestureAction,
}

/// Полная тема: элементы, шрифты, плотность, dock-зоны и жесты.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Ключ — [`ThemeElement::key`].
    pub elements: BTreeMap<String, ElementStyle>,
    /// Фоновые градиенты элементов; ключ — [`ThemeElement::key`].
    pub gradients: BTreeMap<String, Gradient>,
    pub fonts: FontSet,
    pub density: Density,
    pub docks: DockLayout,
    pub gestures: Vec<GestureBinding>,
}

impl Default for Theme {
    fn default() -> Self {
        Self::preset(ThemePreset::Windows11Light)
    }
}

/// Пять встроенных пресетов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemePreset {
    Windows11Light,
    Windows11Dark,
    Mica,
    Acrylic,
    HighContrast,
}

impl ThemePreset {
    pub const ALL: [Self; 5] = [
        Self::Windows11Light,
        Self::Windows11Dark,
        Self::Mica,
        Self::Acrylic,
        Self::HighContrast,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Windows11Light => "Windows 11 Light",
            Self::Windows11Dark => "Windows 11 Dark",
            Self::Mica => "Mica",
            Self::Acrylic => "Acrylic",
            Self::HighContrast => "High Contrast",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }
}

/// Палитра пресета: элементы в порядке `ThemeElement::ALL`.
struct PresetPalette {
    name: &'static str,
    dark: bool,
    window: Rgba,
    sidebar: Rgba,
    list: Rgba,
    hover: Rgba,
    selected: Rgba,
    header: Rgba,
    toolbar: Rgba,
    status: Rgba,
    address: Rgba,
    tab_active: Rgba,
    tab_inactive: Rgba,
    accent: Rgba,
    text: Rgba,
    text_secondary: Rgba,
    border: Rgba,
    divider: Rgba,
    scrollbar: Rgba,
    preview: Rgba,
}

impl Theme {
    /// Строит тему из встроенного пресета.
    pub fn preset(preset: ThemePreset) -> Self {
        let palette = preset_palette(preset);
        let mut elements = BTreeMap::new();
        let rows: [(ThemeElement, Rgba); 18] = [
            (ThemeElement::WindowBackground, palette.window),
            (ThemeElement::SidebarBackground, palette.sidebar),
            (ThemeElement::ListBackground, palette.list),
            (ThemeElement::RowHovered, palette.hover),
            (ThemeElement::RowSelected, palette.selected),
            (ThemeElement::HeaderBackground, palette.header),
            (ThemeElement::ToolbarBackground, palette.toolbar),
            (ThemeElement::StatusBarBackground, palette.status),
            (ThemeElement::AddressBarBackground, palette.address),
            (ThemeElement::TabActive, palette.tab_active),
            (ThemeElement::TabInactive, palette.tab_inactive),
            (ThemeElement::Accent, palette.accent),
            (ThemeElement::TextPrimary, palette.text),
            (ThemeElement::TextSecondary, palette.text_secondary),
            (ThemeElement::Border, palette.border),
            (ThemeElement::PanelDivider, palette.divider),
            (ThemeElement::Scrollbar, palette.scrollbar),
            (ThemeElement::PreviewBackground, palette.preview),
        ];
        for (element, color) in rows {
            let mut style = ElementStyle::new(
                color,
                color,
                if element == ThemeElement::Accent {
                    color
                } else {
                    palette.selected
                },
                color.with_alpha(0.5),
            );
            if matches!(
                element,
                ThemeElement::RowHovered | ThemeElement::RowSelected | ThemeElement::Accent
            ) {
                style.corner_radius = 4.0;
            }
            elements.insert(element.key().to_string(), style);
        }
        Self {
            name: palette.name.to_string(),
            dark: palette.dark,
            elements,
            gradients: BTreeMap::new(),
            fonts: if palette.dark {
                FontSet::dark_defaults()
            } else {
                FontSet::default()
            },
            density: Density::default(),
            docks: DockLayout::default(),
            gestures: default_gestures(),
        }
    }

    /// Стиль элемента с откатом к нейтральному, если ключа нет.
    pub fn style(&self, element: ThemeElement) -> ElementStyle {
        self.elements
            .get(element.key())
            .copied()
            .unwrap_or_default()
    }

    /// Перекрашивает элемент во всех состояниях (кроме `disabled`).
    pub fn set_element_color(&mut self, element: ThemeElement, normal: Rgba) {
        let mut style = self.style(element);
        style.normal = normal;
        style.hovered = normal;
        style.active = normal;
        self.elements.insert(element.key().to_string(), style);
    }

    pub fn set_element_style(&mut self, element: ThemeElement, style: ElementStyle) {
        self.elements.insert(element.key().to_string(), style);
    }

    pub fn set_element_alpha(&mut self, element: ThemeElement, alpha: f32) {
        let mut style = self.style(element);
        style.alpha = clamp_alpha(alpha);
        self.elements.insert(element.key().to_string(), style);
    }

    pub fn set_gradient(&mut self, element: ThemeElement, gradient: Option<Gradient>) {
        match gradient {
            Some(gradient) => {
                self.gradients.insert(element.key().to_string(), gradient);
            }
            None => {
                self.gradients.remove(element.key());
            }
        }
    }

    pub fn gradient(&self, element: ThemeElement) -> Option<&Gradient> {
        self.gradients.get(element.key())
    }

    pub fn binding(&self, gesture: Gesture) -> Option<GestureAction> {
        self.gestures
            .iter()
            .find(|binding| binding.gesture == gesture)
            .map(|binding| binding.action)
    }

    pub fn set_binding(&mut self, gesture: Gesture, action: GestureAction) {
        if let Some(binding) = self
            .gestures
            .iter_mut()
            .find(|binding| binding.gesture == gesture)
        {
            binding.action = action;
        } else {
            self.gestures.push(GestureBinding { gesture, action });
        }
    }

    pub fn to_toml(&self) -> Result<String, WorkspaceError> {
        toml::to_string_pretty(self).map_err(|error| WorkspaceError::Parse {
            name: self.name.clone(),
            message: error.to_string(),
        })
    }

    pub fn from_toml(source: &str) -> Result<Self, WorkspaceError> {
        toml::from_str(source).map_err(|error| WorkspaceError::Parse {
            name: "theme".to_string(),
            message: error.to_string(),
        })
    }

    pub fn to_yaml(&self) -> Result<String, WorkspaceError> {
        serde_yml::to_string(self).map_err(|error| WorkspaceError::Parse {
            name: self.name.clone(),
            message: error.to_string(),
        })
    }

    pub fn from_yaml(source: &str) -> Result<Self, WorkspaceError> {
        serde_yml::from_str(source).map_err(|error| WorkspaceError::Parse {
            name: "theme".to_string(),
            message: error.to_string(),
        })
    }

    /// Экспорт по формату файла.
    pub fn export(&self, format: ThemeFormat) -> Result<String, WorkspaceError> {
        match format {
            ThemeFormat::Toml => self.to_toml(),
            ThemeFormat::Yaml => self.to_yaml(),
        }
    }

    pub fn import(source: &str, format: ThemeFormat) -> Result<Self, WorkspaceError> {
        match format {
            ThemeFormat::Toml => Self::from_toml(source),
            ThemeFormat::Yaml => Self::from_yaml(source),
        }
    }

    /// Пишет тему в файл; формат определяется расширением.
    pub fn save_to_file(&self, path: &Path) -> Result<(), WorkspaceError> {
        let format = ThemeFormat::from_path(path);
        let encoded = self.export(format)?;
        std::fs::write(path, encoded).map_err(|source| WorkspaceError::Io {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn load_from_file(path: &Path) -> Result<Self, WorkspaceError> {
        let source = std::fs::read_to_string(path).map_err(|source| WorkspaceError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::import(&source, ThemeFormat::from_path(path))
    }

    /// Токены темы плоской TOML-таблицей — источник оверрайдов.
    pub fn tokens(&self) -> toml::Table {
        let mut root = toml::Table::new();
        root.insert("name".to_string(), toml::Value::String(self.name.clone()));
        root.insert("dark".to_string(), toml::Value::Boolean(self.dark));

        let mut density = toml::Table::new();
        density.insert(
            "row_height_px".to_string(),
            toml::Value::Integer(i64::from(self.density.row_height_px)),
        );
        density.insert(
            "cell_padding_px".to_string(),
            toml::Value::Integer(i64::from(self.density.cell_padding_px)),
        );
        density.insert(
            "icon_size_px".to_string(),
            toml::Value::Integer(i64::from(self.density.icon_size_px)),
        );
        density.insert(
            "grid_gap_px".to_string(),
            toml::Value::Integer(i64::from(self.density.grid_gap_px)),
        );
        density.insert(
            "indent_px".to_string(),
            toml::Value::Integer(i64::from(self.density.indent_px)),
        );
        density.insert(
            "tab_height_px".to_string(),
            toml::Value::Integer(i64::from(self.density.tab_height_px)),
        );
        root.insert("density".to_string(), toml::Value::Table(density));

        let mut elements = toml::Table::new();
        for (key, style) in &self.elements {
            let mut entry = toml::Table::new();
            entry.insert("normal".to_string(), toml::Value::String(style.normal.to_hex()));
            entry.insert(
                "hovered".to_string(),
                toml::Value::String(style.hovered.to_hex()),
            );
            entry.insert("active".to_string(), toml::Value::String(style.active.to_hex()));
            entry.insert(
                "disabled".to_string(),
                toml::Value::String(style.disabled.to_hex()),
            );
            entry.insert("alpha".to_string(), toml::Value::Float(f64::from(style.alpha)));
            entry.insert(
                "corner_radius".to_string(),
                toml::Value::Float(f64::from(style.corner_radius)),
            );
            elements.insert(key.clone(), toml::Value::Table(entry));
        }
        root.insert("elements".to_string(), toml::Value::Table(elements));

        let mut fonts = toml::Table::new();
        let mut ui = toml::Table::new();
        ui.insert(
            "family".to_string(),
            toml::Value::String(self.fonts.ui.family.clone()),
        );
        ui.insert(
            "size".to_string(),
            toml::Value::Float(f64::from(self.fonts.ui.size)),
        );
        ui.insert(
            "weight".to_string(),
            toml::Value::Integer(i64::from(self.fonts.ui.weight)),
        );
        fonts.insert("ui".to_string(), toml::Value::Table(ui));
        root.insert("fonts".to_string(), toml::Value::Table(fonts));

        let mut docks = toml::Table::new();
        docks.insert(
            "address_bar".to_string(),
            toml::Value::String(self.docks.address_bar.label().to_string()),
        );
        docks.insert(
            "tabs".to_string(),
            toml::Value::String(self.docks.tabs.label().to_string()),
        );
        docks.insert(
            "sidebar".to_string(),
            toml::Value::String(self.docks.sidebar.label().to_string()),
        );
        docks.insert(
            "status_bar".to_string(),
            toml::Value::String(self.docks.status_bar.label().to_string()),
        );
        docks.insert(
            "preview".to_string(),
            toml::Value::String(self.docks.preview.label().to_string()),
        );
        root.insert("docks".to_string(), toml::Value::Table(docks));

        root
    }
}

/// Формат файла темы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeFormat {
    Toml,
    Yaml,
}

impl ThemeFormat {
    pub fn from_path(path: &Path) -> Self {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("yaml") | Some("yml") => Self::Yaml,
            _ => Self::Toml,
        }
    }
}

fn default_gestures() -> Vec<GestureBinding> {
    let pairs = [
        (Gesture::Drag, GestureAction::Move),
        (Gesture::MiddleClick, GestureAction::NewTab),
        (Gesture::WheelCtrl, GestureAction::Zoom),
        (Gesture::WheelShift, GestureAction::ScrollHorizontal),
        (Gesture::WheelAlt, GestureAction::SwitchPanel),
        (Gesture::EdgeLeft, GestureAction::Back),
        (Gesture::EdgeRight, GestureAction::Forward),
        (Gesture::EdgeTop, GestureAction::Up),
        (Gesture::EdgeBottom, GestureAction::Menu),
    ];
    pairs
        .into_iter()
        .map(|(gesture, action)| GestureBinding { gesture, action })
        .collect()
}

fn preset_palette(preset: ThemePreset) -> PresetPalette {
    match preset {
        ThemePreset::Windows11Light => PresetPalette {
            name: ThemePreset::Windows11Light.name(),
            dark: false,
            window: Rgba::rgb(0xF3, 0xF3, 0xF3),
            sidebar: Rgba::rgb(0xEB, 0xEB, 0xEB),
            list: Rgba::rgb(0xFF, 0xFF, 0xFF),
            hover: Rgba::rgb(0xE8, 0xE8, 0xE8),
            selected: Rgba::rgb(0xDC, 0xE9, 0xF7),
            header: Rgba::rgb(0xFA, 0xFA, 0xFA),
            toolbar: Rgba::rgb(0xF7, 0xF7, 0xF7),
            status: Rgba::rgb(0xF0, 0xF0, 0xF0),
            address: Rgba::rgb(0xFF, 0xFF, 0xFF),
            tab_active: Rgba::rgb(0xFF, 0xFF, 0xFF),
            tab_inactive: Rgba::rgb(0xE5, 0xE5, 0xE5),
            accent: Rgba::rgb(0x00, 0x67, 0xC0),
            text: Rgba::rgb(0x1B, 0x1B, 0x1B),
            text_secondary: Rgba::rgb(0x5D, 0x5D, 0x5D),
            border: Rgba::rgb(0xE5, 0xE5, 0xE5),
            divider: Rgba::rgb(0xD6, 0xD6, 0xD6),
            scrollbar: Rgba::rgb(0xC8, 0xC8, 0xC8),
            preview: Rgba::rgb(0xFA, 0xFA, 0xFA),
        },
        ThemePreset::Windows11Dark => PresetPalette {
            name: ThemePreset::Windows11Dark.name(),
            dark: true,
            window: Rgba::rgb(0x20, 0x20, 0x20),
            sidebar: Rgba::rgb(0x26, 0x26, 0x26),
            list: Rgba::rgb(0x2B, 0x2B, 0x2B),
            hover: Rgba::rgb(0x2E, 0x2E, 0x2E),
            selected: Rgba::rgb(0x1D, 0x3A, 0x5F),
            header: Rgba::rgb(0x2D, 0x2D, 0x2D),
            toolbar: Rgba::rgb(0x28, 0x28, 0x28),
            status: Rgba::rgb(0x24, 0x24, 0x24),
            address: Rgba::rgb(0x2D, 0x2D, 0x2D),
            tab_active: Rgba::rgb(0x2B, 0x2B, 0x2B),
            tab_inactive: Rgba::rgb(0x22, 0x22, 0x22),
            accent: Rgba::rgb(0x4C, 0xC2, 0xFF),
            text: Rgba::rgb(0xFF, 0xFF, 0xFF),
            text_secondary: Rgba::rgb(0xB4, 0xB4, 0xB4),
            border: Rgba::rgb(0x3A, 0x3A, 0x3A),
            divider: Rgba::rgb(0x44, 0x44, 0x44),
            scrollbar: Rgba::rgb(0x50, 0x50, 0x50),
            preview: Rgba::rgb(0x26, 0x26, 0x26),
        },
        ThemePreset::Mica => PresetPalette {
            name: ThemePreset::Mica.name(),
            dark: false,
            window: Rgba::rgb(0xF3, 0xF1, 0xEE).with_alpha(0.86),
            sidebar: Rgba::rgb(0xEC, 0xE9, 0xE5).with_alpha(0.9),
            list: Rgba::rgb(0xFB, 0xFA, 0xF8).with_alpha(0.94),
            hover: Rgba::rgb(0xE4, 0xE0, 0xDA),
            selected: Rgba::rgb(0xD8, 0xE6, 0xF4),
            header: Rgba::rgb(0xF7, 0xF5, 0xF2),
            toolbar: Rgba::rgb(0xF5, 0xF3, 0xF0),
            status: Rgba::rgb(0xEF, 0xEC, 0xE8),
            address: Rgba::rgb(0xFD, 0xFC, 0xFA),
            tab_active: Rgba::rgb(0xFB, 0xFA, 0xF8),
            tab_inactive: Rgba::rgb(0xEB, 0xE8, 0xE4),
            accent: Rgba::rgb(0x00, 0x5F, 0xB8),
            text: Rgba::rgb(0x1A, 0x1A, 0x1A),
            text_secondary: Rgba::rgb(0x5A, 0x57, 0x53),
            border: Rgba::rgb(0xDF, 0xDB, 0xD6),
            divider: Rgba::rgb(0xD2, 0xCD, 0xC7),
            scrollbar: Rgba::rgb(0xC0, 0xBB, 0xB5),
            preview: Rgba::rgb(0xF7, 0xF5, 0xF2),
        },
        ThemePreset::Acrylic => PresetPalette {
            name: ThemePreset::Acrylic.name(),
            dark: true,
            window: Rgba::rgb(0x1C, 0x1C, 0x1C).with_alpha(0.78),
            sidebar: Rgba::rgb(0x22, 0x22, 0x22).with_alpha(0.82),
            list: Rgba::rgb(0x28, 0x28, 0x28).with_alpha(0.85),
            hover: Rgba::rgb(0x33, 0x33, 0x33).with_alpha(0.9),
            selected: Rgba::rgb(0x2A, 0x45, 0x66),
            header: Rgba::rgb(0x2A, 0x2A, 0x2A).with_alpha(0.8),
            toolbar: Rgba::rgb(0x20, 0x20, 0x20).with_alpha(0.8),
            status: Rgba::rgb(0x1E, 0x1E, 0x1E).with_alpha(0.8),
            address: Rgba::rgb(0x2E, 0x2E, 0x2E).with_alpha(0.85),
            tab_active: Rgba::rgb(0x28, 0x28, 0x28),
            tab_inactive: Rgba::rgb(0x1E, 0x1E, 0x1E).with_alpha(0.7),
            accent: Rgba::rgb(0x76, 0xB9, 0xED),
            text: Rgba::rgb(0xF5, 0xF5, 0xF5),
            text_secondary: Rgba::rgb(0xA8, 0xA8, 0xA8),
            border: Rgba::rgb(0x3C, 0x3C, 0x3C).with_alpha(0.8),
            divider: Rgba::rgb(0x46, 0x46, 0x46),
            scrollbar: Rgba::rgb(0x55, 0x55, 0x55),
            preview: Rgba::rgb(0x22, 0x22, 0x22).with_alpha(0.85),
        },
        ThemePreset::HighContrast => PresetPalette {
            name: ThemePreset::HighContrast.name(),
            dark: true,
            window: Rgba::rgb(0x00, 0x00, 0x00),
            sidebar: Rgba::rgb(0x00, 0x00, 0x00),
            list: Rgba::rgb(0x00, 0x00, 0x00),
            hover: Rgba::rgb(0x1A, 0x1A, 0x1A),
            selected: Rgba::rgb(0x00, 0x4A, 0x66),
            header: Rgba::rgb(0x00, 0x00, 0x00),
            toolbar: Rgba::rgb(0x00, 0x00, 0x00),
            status: Rgba::rgb(0x00, 0x00, 0x00),
            address: Rgba::rgb(0x00, 0x00, 0x00),
            tab_active: Rgba::rgb(0x00, 0x00, 0x00),
            tab_inactive: Rgba::rgb(0x0D, 0x0D, 0x0D),
            accent: Rgba::rgb(0xFF, 0xD7, 0x00),
            text: Rgba::rgb(0xFF, 0xFF, 0xFF),
            text_secondary: Rgba::rgb(0xD0, 0xD0, 0xD0),
            border: Rgba::rgb(0xFF, 0xD7, 0x00),
            divider: Rgba::rgb(0xFF, 0xD7, 0x00),
            scrollbar: Rgba::rgb(0xFF, 0xFF, 0xFF),
            preview: Rgba::rgb(0x00, 0x00, 0x00),
        },
    }
}

/// Менеджер тем: активная тема плюс список пресетов.
#[derive(Debug, Clone, Default)]
pub struct ThemeManager {
    active: Theme,
}

impl ThemeManager {
    /// Менеджер с темой Windows 11 Light по умолчанию.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active(&self) -> &Theme {
        &self.active
    }

    pub fn active_mut(&mut self) -> &mut Theme {
        &mut self.active
    }

    pub fn set_active(&mut self, theme: Theme) {
        self.active = theme;
    }

    /// Переключает тему на встроенный пресет.
    pub fn apply_preset(&mut self, preset: ThemePreset) {
        self.active = Theme::preset(preset);
    }

    pub fn presets(&self) -> Vec<Theme> {
        ThemePreset::ALL
            .into_iter()
            .map(Theme::preset)
            .collect::<Vec<_>>()
    }

    /// Ищет пресет по имени, не меняя активную тему.
    pub fn preset_by_name(&self, name: &str) -> Option<Theme> {
        ThemePreset::from_name(name).map(Theme::preset)
    }

    /// Экспорт в 1 клик.
    pub fn export(&self, format: ThemeFormat) -> Result<String, WorkspaceError> {
        self.active.export(format)
    }

    /// Импорт в 1 клик; при успехе тема сразу становится активной.
    pub fn import(&mut self, source: &str, format: ThemeFormat) -> Result<(), WorkspaceError> {
        let theme = Theme::import(source, format)?;
        self.active = theme;
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<(), WorkspaceError> {
        self.active.save_to_file(path)
    }

    pub fn load(&mut self, path: &Path) -> Result<(), WorkspaceError> {
        let theme = Theme::load_from_file(path)?;
        self.active = theme;
        Ok(())
    }

    /// Токены активной темы как JSON-объект.
    pub fn overrides_value(&self) -> Value {
        let table = toml::Value::Table(self.active.tokens());
        serde_json::to_value(table).unwrap_or(Value::Object(Map::new()))
    }

    /// CUE: схема даёт дефолты и ограничения, тема накладывает токены сверху.
    pub fn apply_overrides_cue(&self, schema_source: &str) -> Result<String, WorkspaceError> {
        let schema = mtt_config_vim::cue::Schema::parse(schema_source).map_err(|error| {
            WorkspaceError::Parse {
                name: "theme.cue".to_string(),
                message: error.to_string(),
            }
        })?;
        let defaults = schema.defaults_value();
        let mut object = match defaults {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        merge_json(&mut object, self.overrides_value());
        schema
            .check_object("", &object)
            .map_err(|error| WorkspaceError::InvalidTheme(error.to_string()))?;
        let value = Value::Object(object);
        let table = json_to_toml(&value)?;
        toml::to_string_pretty(&table).map_err(|error| WorkspaceError::Parse {
            name: "theme.cue".to_string(),
            message: error.to_string(),
        })
    }

    /// YAML: токены темы накладываются поверх существующего документа.
    pub fn apply_overrides_yaml(&self, source: &str) -> Result<String, WorkspaceError> {
        let mut document: Value =
            serde_yml::from_str(source).map_err(|error| WorkspaceError::Parse {
                name: "theme.yaml".to_string(),
                message: error.to_string(),
            })?;
        let mut object = match std::mem::take(&mut document) {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        merge_json(&mut object, self.overrides_value());
        serde_yml::to_string(&Value::Object(object)).map_err(|error| WorkspaceError::Parse {
            name: "theme.yaml".to_string(),
            message: error.to_string(),
        })
    }

    /// TOML: токены темы накладываются поверх существующего документа.
    pub fn apply_overrides_toml(&self, source: &str) -> Result<String, WorkspaceError> {
        let mut document: toml::Value = toml::from_str(source).map_err(|error| {
            WorkspaceError::Parse {
                name: "theme.toml".to_string(),
                message: error.to_string(),
            }
        })?;
        let overrides = toml::Value::Table(self.active.tokens());
        merge_toml(&mut document, overrides);
        toml::to_string_pretty(&document).map_err(|error| WorkspaceError::Parse {
            name: "theme.toml".to_string(),
            message: error.to_string(),
        })
    }
}

fn merge_json(target: &mut Map<String, Value>, source: Value) {
    let Value::Object(source) = source else {
        return;
    };
    for (key, value) in source {
        match (target.get_mut(&key), &value) {
            (Some(Value::Object(existing)), Value::Object(_)) => {
                let mut nested = std::mem::take(existing);
                merge_json(&mut nested, value.clone());
                *existing = nested;
            }
            _ => {
                target.insert(key, value);
            }
        }
    }
}

fn merge_toml(target: &mut toml::Value, source: toml::Value) {
    if let (toml::Value::Table(target), toml::Value::Table(source)) = (target, source) {
        for (key, value) in source {
            match (target.get_mut(&key), &value) {
                (Some(existing), toml::Value::Table(_)) => merge_toml(existing, value.clone()),
                _ => {
                    target.insert(key, value);
                }
            }
        }
    }
}

fn json_to_toml(value: &Value) -> Result<toml::Value, WorkspaceError> {
    match value {
        Value::Null => Ok(toml::Value::String(String::new())),
        Value::Bool(flag) => Ok(toml::Value::Boolean(*flag)),
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                Ok(toml::Value::Integer(int))
            } else if let Some(float) = number.as_f64() {
                Ok(toml::Value::Float(float))
            } else {
                Err(WorkspaceError::Parse {
                    name: "theme".to_string(),
                    message: format!("непредставимое число: {number}"),
                })
            }
        }
        Value::String(text) => Ok(toml::Value::String(text.clone())),
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(json_to_toml(item)?);
            }
            Ok(toml::Value::Array(out))
        }
        Value::Object(object) => {
            let mut table = toml::Table::new();
            for (key, item) in object {
                table.insert(key.clone(), json_to_toml(item)?);
            }
            Ok(toml::Value::Table(table))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_theme_is_windows_11_light() {
        let manager = ThemeManager::new();
        assert_eq!(manager.active().name, "Windows 11 Light");
        assert!(!manager.active().dark);
    }

    #[test]
    fn all_five_presets_exist_and_are_distinct() {
        let manager = ThemeManager::new();
        let presets = manager.presets();
        assert_eq!(presets.len(), 5);
        let names: Vec<_> = presets.iter().map(|theme| theme.name.clone()).collect();
        assert!(names.contains(&"Windows 11 Light".to_string()));
        assert!(names.contains(&"Windows 11 Dark".to_string()));
        assert!(names.contains(&"Mica".to_string()));
        assert!(names.contains(&"Acrylic".to_string()));
        assert!(names.contains(&"High Contrast".to_string()));
    }

    #[test]
    fn every_preset_defines_every_element() {
        for preset in ThemePreset::ALL {
            let theme = Theme::preset(preset);
            for element in ThemeElement::ALL {
                assert!(
                    theme.elements.contains_key(element.key()),
                    "{:?} missing {:?}",
                    preset,
                    element
                );
            }
        }
    }

    #[test]
    fn preset_switch_replaces_every_token() {
        let mut manager = ThemeManager::new();
        manager.apply_preset(ThemePreset::HighContrast);
        assert!(manager.active().dark);
        assert_eq!(
            manager.active().style(ThemeElement::Accent).normal,
            Rgba::rgb(0xFF, 0xD7, 0x00)
        );
    }

    #[test]
    fn element_colours_and_alpha_can_be_customised() {
        let mut theme = Theme::default();
        let custom = Rgba::rgb(0x12, 0x34, 0x56);
        theme.set_element_color(ThemeElement::ListBackground, custom);
        assert_eq!(theme.style(ThemeElement::ListBackground).normal, custom);
        theme.set_element_alpha(ThemeElement::ListBackground, 0.4);
        let state = theme.style(ThemeElement::ListBackground);
        assert!((state.color_for_state(ElementState::Normal).alpha - 0.4).abs() < 1e-6);
    }

    #[test]
    fn state_colours_are_queryable() {
        let mut theme = Theme::default();
        let mut style = theme.style(ThemeElement::RowHovered);
        style.normal = Rgba::rgb(1, 2, 3);
        style.hovered = Rgba::rgb(4, 5, 6);
        style.active = Rgba::rgb(7, 8, 9);
        style.disabled = Rgba::rgb(10, 11, 12).with_alpha(0.5);
        theme.set_element_style(ThemeElement::RowHovered, style);
        let stored = theme.style(ThemeElement::RowHovered);
        assert_eq!(stored.color_for_state(ElementState::Normal).r, 1);
        assert_eq!(stored.color_for_state(ElementState::Hovered).g, 5);
        assert_eq!(stored.color_for_state(ElementState::Active).b, 9);
        assert!(stored.color_for_state(ElementState::Disabled).alpha < 0.6);
    }

    #[test]
    fn gradients_can_be_attached_to_an_element() {
        let mut theme = Theme::default();
        theme.set_gradient(
            ThemeElement::ToolbarBackground,
            Some(Gradient::Linear {
                angle_deg: 90.0,
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: Rgba::rgb(255, 255, 255),
                    },
                    GradientStop {
                        offset: 1.0,
                        color: Rgba::rgb(200, 200, 255).with_alpha(0.8),
                    },
                ],
            }),
        );
        let gradient = theme
            .gradient(ThemeElement::ToolbarBackground)
            .expect("gradient set");
        assert_eq!(gradient.stops().len(), 2);
        theme.set_gradient(ThemeElement::ToolbarBackground, None);
        assert!(theme.gradient(ThemeElement::ToolbarBackground).is_none());
    }

    #[test]
    fn radial_gradients_survive_round_trip() {
        let mut theme = Theme::default();
        theme.set_gradient(
            ThemeElement::PreviewBackground,
            Some(Gradient::Radial {
                center: [0.5, 0.5],
                radius: 0.75,
                stops: vec![GradientStop {
                    offset: 0.0,
                    color: Rgba::rgb(255, 255, 255),
                }],
            }),
        );
        let encoded = theme.to_toml().expect("toml export");
        let decoded = Theme::from_toml(&encoded).expect("toml import");
        assert!(decoded.gradient(ThemeElement::PreviewBackground).is_some());
    }

    #[test]
    fn density_is_sanitized_into_documented_bounds() {
        let density = Density {
            row_height_px: 1,
            cell_padding_px: 100,
            icon_size_px: 400,
            grid_gap_px: 100,
            indent_px: 500,
            tab_height_px: 5,
        }
        .sanitized();
        assert_eq!(density.row_height_px, 16);
        assert_eq!(density.cell_padding_px, 24);
        assert_eq!(density.icon_size_px, 128);
        assert_eq!(density.tab_height_px, 20);
    }

    #[test]
    fn dock_layout_can_move_every_region() {
        let mut theme = Theme::default();
        theme.docks.address_bar = DockZone::Bottom;
        theme.docks.sidebar = DockZone::Right;
        theme.docks.status_bar = DockZone::Top;
        theme.docks.preview = DockZone::Left;
        let encoded = theme.to_yaml().expect("yaml export");
        let decoded = Theme::from_yaml(&encoded).expect("yaml import");
        assert_eq!(decoded.docks.address_bar, DockZone::Bottom);
        assert_eq!(decoded.docks.sidebar, DockZone::Right);
        assert_eq!(decoded.docks.status_bar, DockZone::Top);
        assert_eq!(decoded.docks.preview, DockZone::Left);
    }

    #[test]
    fn gestures_are_rebindable() {
        let mut theme = Theme::default();
        assert_eq!(theme.binding(Gesture::Drag), Some(GestureAction::Move));
        theme.set_binding(Gesture::Drag, GestureAction::Copy);
        assert_eq!(theme.binding(Gesture::Drag), Some(GestureAction::Copy));
        theme.set_binding(Gesture::WheelAlt, GestureAction::Zoom);
        assert_eq!(theme.binding(Gesture::WheelAlt), Some(GestureAction::Zoom));
    }

    #[test]
    fn toml_export_import_round_trips() {
        let mut manager = ThemeManager::new();
        manager.apply_preset(ThemePreset::Mica);
        manager
            .active_mut()
            .set_element_color(ThemeElement::Accent, Rgba::rgb(0xAA, 0xBB, 0xCC));
        let encoded = manager.export(ThemeFormat::Toml).expect("toml export");
        let restored = Theme::import(&encoded, ThemeFormat::Toml).expect("toml import");
        assert_eq!(restored, *manager.active());
    }

    #[test]
    fn yaml_export_import_round_trips() {
        let mut manager = ThemeManager::new();
        manager.apply_preset(ThemePreset::Acrylic);
        let encoded = manager.export(ThemeFormat::Yaml).expect("yaml export");
        assert!(encoded.contains("Acrylic"));
        let mut target = ThemeManager::new();
        target
            .import(&encoded, ThemeFormat::Yaml)
            .expect("yaml import");
        assert_eq!(target.active().name, "Acrylic");
    }

    #[test]
    fn theme_files_round_trip_by_extension() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut theme = Theme::preset(ThemePreset::Windows11Dark);
        theme.density.row_height_px = 34;
        let toml_path = dir.path().join("custom.toml");
        let yaml_path = dir.path().join("custom.yaml");
        theme.save_to_file(&toml_path).expect("save toml");
        theme.save_to_file(&yaml_path).expect("save yaml");
        let from_toml = Theme::load_from_file(&toml_path).expect("load toml");
        let from_yaml = Theme::load_from_file(&yaml_path).expect("load yaml");
        assert_eq!(from_toml, theme);
        assert_eq!(from_yaml, theme);
    }

    #[test]
    fn toml_overrides_preserve_unrelated_keys() {
        let manager = ThemeManager::new();
        let merged = manager
            .apply_overrides_toml("[general]\nlanguage = \"ru\"\n")
            .expect("merging tokens");
        assert!(merged.contains("language = \"ru\""));
        assert!(merged.contains("[density]"));
        assert!(merged.contains("row_height_px = 28"));
    }

    #[test]
    fn yaml_overrides_preserve_unrelated_keys() {
        let manager = ThemeManager::new();
        let merged = manager
            .apply_overrides_yaml("general:\n  language: ru\n")
            .expect("merging tokens");
        assert!(merged.contains("language: ru"));
        assert!(merged.contains("density:"));
        assert!(merged.contains("row_height_px: 28"));
    }

    #[test]
    fn cue_overrides_fill_defaults_and_apply_tokens() {
        let mut manager = ThemeManager::new();
        manager.active_mut().density.row_height_px = 30;
        let schema = "density: {\n  row_height_px: int & >=16 & <=64\n  icon_size_px: *20 | int\n}\n";
        let merged = manager
            .apply_overrides_cue(schema)
            .expect("cue overrides apply");
        assert!(merged.contains("row_height_px = 30"));
    }

    #[test]
    fn cue_overrides_reject_values_outside_the_schema() {
        let mut manager = ThemeManager::new();
        manager.active_mut().density.row_height_px = 200;
        let schema = "density: {\n  row_height_px: int & >=16 & <=64\n}\n";
        let result = manager.apply_overrides_cue(schema);
        assert!(matches!(result, Err(WorkspaceError::InvalidTheme(_))));
    }

    #[test]
    fn cue_parse_errors_are_reported() {
        let manager = ThemeManager::new();
        let result = manager.apply_overrides_cue("density int");
        assert!(matches!(result, Err(WorkspaceError::Parse { .. })));
    }

    #[test]
    fn preset_lookup_by_name_never_mutates_state() {
        let manager = ThemeManager::new();
        let dark = manager
            .preset_by_name("Windows 11 Dark")
            .expect("preset exists");
        assert!(dark.dark);
        assert!(!manager.active().dark);
        assert!(manager.preset_by_name("Nonexistent").is_none());
    }

    #[test]
    fn hex_round_trip_is_uppercase() {
        let color = Rgba::rgb(0x0a, 0xB0, 0xC1);
        assert_eq!(color.to_hex(), "#0AB0C1");
        assert_eq!(Rgba::from_hex("#0AB0C1"), Some(color));
        assert_eq!(Rgba::from_hex("#0AB0"), None);
    }
}

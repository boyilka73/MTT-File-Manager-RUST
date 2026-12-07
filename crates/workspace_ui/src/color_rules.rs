//! Цветовая дифференциация строк: маска, regex, размер, атрибуты, Git-статус, свежесть.

use crate::WorkspaceError;
use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

/// Git-статус файла для правил раскраски.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GitStatus {
    #[default]
    Clean,
    Modified,
    Untracked,
    Ignored,
    Added,
    Deleted,
}

impl GitStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Modified => "modified",
            Self::Untracked => "untracked",
            Self::Ignored => "ignored",
            Self::Added => "added",
            Self::Deleted => "deleted",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "clean" => Self::Clean,
            "modified" => Self::Modified,
            "untracked" => Self::Untracked,
            "ignored" => Self::Ignored,
            "added" => Self::Added,
            "deleted" => Self::Deleted,
            _ => return None,
        })
    }
}

/// Атрибуты, которые правило может требовать от строки.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleAttributes {
    /// `Some(true)` — только скрытые, `Some(false)` — только видимые.
    pub hidden: Option<bool>,
    /// `Some(true)` — только системные.
    pub system: Option<bool>,
    /// `Some(true)` — только папки, `Some(false)` — только файлы.
    pub is_dir: Option<bool>,
}

impl RuleAttributes {
    /// Проверяет атрибуты строки; `None` в правиле означает «любой».
    pub fn matches(&self, hidden: bool, system: bool, is_dir: bool) -> bool {
        self.hidden.map_or(true, |want| want == hidden)
            && self.system.map_or(true, |want| want == system)
            && self.is_dir.map_or(true, |want| want == is_dir)
    }

    pub fn is_empty(&self) -> bool {
        self.hidden.is_none() && self.system.is_none() && self.is_dir.is_none()
    }
}

/// Одно правило раскраски из вкладки «Цвета и фильтры».
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorRule {
    /// Имя для списка в настройках.
    pub name: String,
    /// `globset`-маска, например `*.rs`.
    pub mask: Option<String>,
    /// Регулярное выражение по имени файла.
    pub regex: Option<String>,
    /// Минимальный размер в байтах.
    pub min_size: Option<u64>,
    /// Максимальный размер в байтах.
    pub max_size: Option<u64>,
    /// Фильтр по атрибутам.
    pub attributes: RuleAttributes,
    /// Требуемый Git-статус.
    pub git_status: Option<GitStatus>,
    /// Свежесть: файл изменён не позже N секунд назад.
    pub modified_within_secs: Option<u64>,
    /// `#RRGGBB`, который применяется к строке.
    pub color: String,
    /// Чем больше — тем выше приоритет при пересечении правил.
    pub priority: i32,
    /// Выключенное правило хранится, но не применяется.
    pub enabled: bool,
}

impl Default for ColorRule {
    fn default() -> Self {
        Self {
            name: String::new(),
            mask: None,
            regex: None,
            min_size: None,
            max_size: None,
            attributes: RuleAttributes::default(),
            git_status: None,
            modified_within_secs: None,
            color: "#FF8800".to_string(),
            priority: 0,
            enabled: true,
        }
    }
}

/// Данные строки, которые видит движок правил.
#[derive(Debug, Clone, Copy)]
pub struct RuleInput<'a> {
    pub name: &'a str,
    pub size: u64,
    pub is_dir: bool,
    pub hidden: bool,
    pub system: bool,
    pub git: GitStatus,
    /// Модификация в секундах UNIX_EPOCH (`0` — неизвестно).
    pub modified: u64,
    /// Текущее время в секундах UNIX_EPOCH.
    pub now: u64,
}

impl<'a> RuleInput<'a> {
    pub fn new(name: &'a str, size: u64) -> Self {
        Self {
            name,
            size,
            is_dir: false,
            hidden: false,
            system: false,
            git: GitStatus::Clean,
            modified: 0,
            now: 0,
        }
    }
}

/// Правило, готовое к применению: маска и regex уже скомпилированы.
#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub rule: ColorRule,
    /// `[r, g, b]`, разобранный из `#RRGGBB`.
    pub rgb: [u8; 3],
    mask: Option<GlobSet>,
    regex: Option<Regex>,
}

impl CompiledRule {
    pub fn compile(rule: ColorRule) -> Result<Self, WorkspaceError> {
        if !rule.enabled {
            return Ok(Self {
                rgb: parse_hex(&rule.color).ok_or_else(|| invalid_color(&rule.color))?,
                rule,
                mask: None,
                regex: None,
            });
        }
        if rule.mask.is_none()
            && rule.regex.is_none()
            && rule.min_size.is_none()
            && rule.max_size.is_none()
            && rule.attributes.is_empty()
            && rule.git_status.is_none()
            && rule.modified_within_secs.is_none()
        {
            return Err(WorkspaceError::EmptyRule);
        }
        let rgb = parse_hex(&rule.color).ok_or_else(|| invalid_color(&rule.color))?;
        let mask = match &rule.mask {
            Some(pattern) if !pattern.trim().is_empty() => {
                let glob = Glob::new(pattern.trim())
                    .map_err(|error| WorkspaceError::InvalidMask(error.to_string()))?;
                let mut builder = GlobSetBuilder::new();
                builder.add(glob);
                Some(builder.build().map_err(|error| WorkspaceError::InvalidMask(error.to_string()))?)
            }
            _ => None,
        };
        let regex = match &rule.regex {
            Some(pattern) if !pattern.trim().is_empty() => Some(
                Regex::new(pattern.trim())
                    .map_err(|error| WorkspaceError::InvalidRegex(error.to_string()))?,
            ),
            _ => None,
        };
        Ok(Self {
            rule,
            rgb,
            mask,
            regex,
        })
    }

    /// Проверяет одну строку по всем условиям правила.
    pub fn matches(&self, input: &RuleInput<'_>) -> bool {
        if !self.rule.enabled {
            return false;
        }
        if let Some(mask) = &self.mask {
            if !mask.is_match(input.name) {
                return false;
            }
        }
        if let Some(regex) = &self.regex {
            if !regex.is_match(input.name) {
                return false;
            }
        }
        if let Some(min) = self.rule.min_size {
            if input.size < min {
                return false;
            }
        }
        if let Some(max) = self.rule.max_size {
            if input.size > max {
                return false;
            }
        }
        if !self
            .rule
            .attributes
            .matches(input.hidden, input.system, input.is_dir)
        {
            return false;
        }
        if let Some(status) = self.rule.git_status {
            if input.git != status {
                return false;
            }
        }
        if let Some(window) = self.rule.modified_within_secs {
            if input.modified == 0 || input.now.saturating_sub(input.modified) > window {
                return false;
            }
        }
        true
    }

    fn specificity(&self) -> usize {
        usize::from(self.mask.is_some())
            + usize::from(self.regex.is_some())
            + usize::from(self.rule.min_size.is_some())
            + usize::from(self.rule.max_size.is_some())
            + usize::from(self.rule.git_status.is_some())
            + usize::from(self.rule.modified_within_secs.is_some())
            + usize::from(!self.rule.attributes.is_empty())
    }
}

/// Набор скомпилированных правил в порядке применения.
#[derive(Debug, Clone, Default)]
pub struct CompiledColorRules {
    rules: Vec<CompiledRule>,
}

impl CompiledColorRules {
    pub fn from_rules(rules: &[ColorRule]) -> Result<Self, WorkspaceError> {
        let mut compiled = Vec::with_capacity(rules.len());
        for rule in rules {
            compiled.push(CompiledRule::compile(rule.clone())?);
        }
        compiled.sort_by(|a, b| {
            b.rule
                .priority
                .cmp(&a.rule.priority)
                .then_with(|| b.specificity().cmp(&a.specificity()))
        });
        Ok(Self { rules: compiled })
    }

    /// Цвет строки: побеждает правило с наибольшим приоритетом, затем самое специфичное.
    pub fn color_for(&self, input: &RuleInput<'_>) -> Option<[u8; 3]> {
        self.rules
            .iter()
            .find(|rule| rule.matches(input))
            .map(|rule| rule.rgb)
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn rules(&self) -> &[CompiledRule] {
        &self.rules
    }

    /// Сериализация в TOML-таблицу с ключом `[[color_rules]]`.
    pub fn to_toml(rules: &[ColorRule]) -> Result<String, WorkspaceError> {
        #[derive(Serialize)]
        struct Document<'a> {
            color_rules: &'a [ColorRule],
        }
        toml::to_string_pretty(&Document { color_rules: rules }).map_err(|error| {
            WorkspaceError::Parse {
                name: "color_rules".to_string(),
                message: error.to_string(),
            }
        })
    }

    pub fn from_toml(source: &str) -> Result<Vec<ColorRule>, WorkspaceError> {
        #[derive(Deserialize)]
        struct Document {
            #[serde(default)]
            color_rules: Vec<ColorRule>,
        }
        let document: Document = toml::from_str(source).map_err(|error| WorkspaceError::Parse {
            name: "color_rules".to_string(),
            message: error.to_string(),
        })?;
        Ok(document.color_rules)
    }
}

/// Разбирает `#RRGGBB` в тройку байт.
pub fn parse_hex(color: &str) -> Option<[u8; 3]> {
    let hex = color.strip_prefix('#').unwrap_or(color);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Текущее время в секундах UNIX_EPOCH (`0` при ошибке).
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn invalid_color(color: &str) -> WorkspaceError {
    WorkspaceError::InvalidColor(color.to_string())
}

impl ColorRule {
    /// Проверяет правило перед сохранением в `config.toml`.
    pub fn validate(&self) -> Result<(), WorkspaceError> {
        CompiledRule::compile(self.clone()).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(name: &'a str, size: u64) -> RuleInput<'a> {
        RuleInput::new(name, size)
    }

    fn rules(list: Vec<ColorRule>) -> CompiledColorRules {
        CompiledColorRules::from_rules(&list).expect("rules must compile")
    }

    #[test]
    fn mask_matches_by_glob() {
        let rules = rules(vec![ColorRule {
            mask: Some("*.rs".to_string()),
            color: "#FF0000".to_string(),
            ..ColorRule::default()
        }]);
        assert_eq!(rules.color_for(&input("main.rs", 10)), Some([255, 0, 0]));
        assert_eq!(rules.color_for(&input("main.py", 10)), None);
    }

    #[test]
    fn regex_matches_the_file_name() {
        let rules = rules(vec![ColorRule {
            regex: Some(r"^IMG_\d+\.jpg$".to_string()),
            color: "#00FF00".to_string(),
            ..ColorRule::default()
        }]);
        assert!(rules.color_for(&input("IMG_1234.jpg", 1)).is_some());
        assert!(rules.color_for(&input("IMG_abc.jpg", 1)).is_none());
    }

    #[test]
    fn size_range_is_respected() {
        let rules = rules(vec![ColorRule {
            min_size: Some(1_000_000),
            max_size: Some(2_000_000),
            color: "#0000FF".to_string(),
            ..ColorRule::default()
        }]);
        assert!(rules.color_for(&input("big.bin", 1_500_000)).is_some());
        assert!(rules.color_for(&input("small.bin", 10)).is_none());
        assert!(rules.color_for(&input("huge.bin", 3_000_000)).is_none());
    }

    #[test]
    fn attributes_filter_dirs_and_hidden() {
        let rules = rules(vec![ColorRule {
            attributes: RuleAttributes {
                hidden: Some(true),
                is_dir: Some(true),
                system: None,
            },
            color: "#123456".to_string(),
            ..ColorRule::default()
        }]);
        let mut hidden_dir = input("$Recycle.Bin", 0);
        hidden_dir.hidden = true;
        hidden_dir.is_dir = true;
        assert!(rules.color_for(&hidden_dir).is_some());
        let mut visible_dir = input("src", 0);
        visible_dir.is_dir = true;
        assert!(rules.color_for(&visible_dir).is_none());
    }

    #[test]
    fn git_status_filters_modified_files() {
        let rules = rules(vec![ColorRule {
            git_status: Some(GitStatus::Modified),
            color: "#E5C07B".to_string(),
            ..ColorRule::default()
        }]);
        let mut modified = input("main.rs", 10);
        modified.git = GitStatus::Modified;
        assert!(rules.color_for(&modified).is_some());
        assert!(rules.color_for(&input("main.rs", 10)).is_none());
    }

    #[test]
    fn freshness_filters_recent_files() {
        let rules = rules(vec![ColorRule {
            modified_within_secs: Some(3_600),
            color: "#6699FF".to_string(),
            ..ColorRule::default()
        }]);
        let mut fresh = input("notes.txt", 1);
        fresh.now = 1_000_000;
        fresh.modified = 999_000;
        assert!(rules.color_for(&fresh).is_some());
        let mut stale = input("old.txt", 1);
        stale.now = 1_000_000;
        stale.modified = 900_000;
        assert!(rules.color_for(&stale).is_none());
        let unknown = input("unknown.txt", 1);
        assert!(rules.color_for(&unknown).is_none());
    }

    #[test]
    fn higher_priority_wins_over_order() {
        let rules = rules(vec![
            ColorRule {
                mask: Some("*.log".to_string()),
                color: "#111111".to_string(),
                priority: 1,
                ..ColorRule::default()
            },
            ColorRule {
                mask: Some("*.log".to_string()),
                color: "#222222".to_string(),
                priority: 10,
                ..ColorRule::default()
            },
        ]);
        assert_eq!(rules.color_for(&input("app.log", 1)), Some([0x22, 0x22, 0x22]));
    }

    #[test]
    fn more_specific_rule_wins_on_equal_priority() {
        let rules = rules(vec![
            ColorRule {
                mask: Some("*.rs".to_string()),
                color: "#111111".to_string(),
                ..ColorRule::default()
            },
            ColorRule {
                mask: Some("*.rs".to_string()),
                git_status: Some(GitStatus::Modified),
                color: "#222222".to_string(),
                ..ColorRule::default()
            },
        ]);
        let mut modified = input("main.rs", 1);
        modified.git = GitStatus::Modified;
        assert_eq!(rules.color_for(&modified), Some([0x22, 0x22, 0x22]));
    }

    #[test]
    fn disabled_rules_never_match() {
        let rules = rules(vec![ColorRule {
            mask: Some("*.rs".to_string()),
            color: "#FF0000".to_string(),
            enabled: false,
            ..ColorRule::default()
        }]);
        assert!(rules.color_for(&input("main.rs", 1)).is_none());
    }

    #[test]
    fn rule_without_conditions_is_rejected() {
        let rule = ColorRule {
            color: "#FFFFFF".to_string(),
            ..ColorRule::default()
        };
        assert!(matches!(rule.validate(), Err(WorkspaceError::EmptyRule)));
    }

    #[test]
    fn invalid_hex_and_bad_regex_are_rejected() {
        let bad_hex = ColorRule {
            mask: Some("*.rs".to_string()),
            color: "orange".to_string(),
            ..ColorRule::default()
        };
        assert!(matches!(
            bad_hex.validate(),
            Err(WorkspaceError::InvalidColor(_))
        ));
        let bad_regex = ColorRule {
            regex: Some("([".to_string()),
            color: "#FFFFFF".to_string(),
            ..ColorRule::default()
        };
        assert!(matches!(
            bad_regex.validate(),
            Err(WorkspaceError::InvalidRegex(_))
        ));
    }

    #[test]
    fn rules_round_trip_through_toml() {
        let list = vec![
            ColorRule {
                name: "Источники".to_string(),
                mask: Some("*.rs".to_string()),
                color: "#FF8800".to_string(),
                priority: 5,
                ..ColorRule::default()
            },
            ColorRule {
                name: "Большие".to_string(),
                min_size: Some(1 << 30),
                color: "#8800FF".to_string(),
                ..ColorRule::default()
            },
        ];
        let encoded = CompiledColorRules::to_toml(&list).expect("serialising rules");
        let decoded = CompiledColorRules::from_toml(&encoded).expect("re-reading rules");
        assert_eq!(list, decoded);
    }

    #[test]
    fn git_status_labels_round_trip() {
        for status in [
            GitStatus::Clean,
            GitStatus::Modified,
            GitStatus::Untracked,
            GitStatus::Ignored,
            GitStatus::Added,
            GitStatus::Deleted,
        ] {
            assert_eq!(GitStatus::from_label(status.label()), Some(status));
        }
        assert_eq!(GitStatus::from_label("nope"), None);
    }

    #[test]
    fn parse_hex_accepts_with_and_without_hash() {
        assert_eq!(parse_hex("#1A2B3C"), Some([0x1A, 0x2B, 0x3C]));
        assert_eq!(parse_hex("1A2B3C"), Some([0x1A, 0x2B, 0x3C]));
        assert_eq!(parse_hex("#FFF"), None);
        assert_eq!(parse_hex("#GGGGGG"), None);
    }

    #[test]
    fn combined_conditions_must_all_match() {
        let rules = rules(vec![ColorRule {
            mask: Some("*.png".to_string()),
            min_size: Some(500),
            git_status: Some(GitStatus::Untracked),
            color: "#00FFFF".to_string(),
            ..ColorRule::default()
        }]);
        let mut untracked = input("shot.png", 900);
        untracked.git = GitStatus::Untracked;
        assert!(rules.color_for(&untracked).is_some());
        let mut too_small = input("shot.png", 100);
        too_small.git = GitStatus::Untracked;
        assert!(rules.color_for(&too_small).is_none());
        let tracked = input("shot.png", 900);
        assert!(rules.color_for(&tracked).is_none());
    }
}

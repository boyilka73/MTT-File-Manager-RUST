//! Polyglot configuration and modal (Vim) input engine.
//!
//! Boundary: this crate owns configuration parsing and the modal input state
//! machine only. It must never depend on the UI (`eframe`/`egui`), on the
//! filesystem VFS layer, or on plugin execution. The host application feeds it
//! raw key events and translated `AppConfig` values.
//!
//! * [`cue`] — native evaluator for the CUE subset used by `config.cue`.
//! * [`config_store`] — `config.cue` -> `config.yaml` -> `config.toml` loader and
//!   the `notify`-based hot reload.
//! * [`vim`] — modal state machine and `:` command parser.
//! * [`bulk_rename`] — text-buffer batch rename with cycle-safe ordering.

pub mod bulk_rename;
pub mod config_store;
pub mod cue;
pub mod vim;

use serde::{Deserialize, Serialize};

pub use bulk_rename::{RenamePlan, RenameRequest, RenameStep};
pub use config_store::{profile_dir, ConfigEvent, ConfigStore, ConfigWatcher, LoadedConfig};
pub use cue::Schema;
pub use vim::{Direction, ExCommand, VimAction, VimInput, VimMode, VimStateMachine};

/// Priority order used when several config files exist in the profile folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ConfigFormat {
    /// Highest priority: schema and constraint validation.
    Cue,
    /// Anchors and aliases for theme reuse.
    Yaml,
    /// Lowest priority, and the format written back by the settings UI.
    Toml,
}

impl ConfigFormat {
    /// Detection order mandated by `ARCHITECTURE.md`.
    pub const PRIORITY: [Self; 3] = [Self::Cue, Self::Yaml, Self::Toml];

    /// File name probed inside `%APPDATA%\\MTTFileManager\\`.
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Cue => "config.cue",
            Self::Yaml => "config.yaml",
            Self::Toml => "config.toml",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no configuration file found (tried {tried})")]
    NotFound { tried: &'static str },
    #[error("failed to read {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid {format:?} configuration: {message}")]
    Parse {
        format: ConfigFormat,
        message: String,
    },
    #[error("configuration violates a schema constraint: {0}")]
    Constraint(String),
    #[error("cannot watch the configuration folder: {0}")]
    Watcher(String),
}

/// Animation and refresh tuning from `ARCHITECTURE.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionConfig {
    /// `false` disables every spring animation without touching layout logic.
    pub animations_enabled: bool,
    /// Global multiplier applied to spring durations (1.0 == authored speed).
    pub animation_speed: f32,
    /// `0` follows the monitor refresh rate.
    pub max_fps: u32,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            animations_enabled: true,
            animation_speed: 1.0,
            max_fps: 0,
        }
    }
}

impl MotionConfig {
    /// Validates the invariants the CUE schema will additionally enforce.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.animation_speed.is_finite() || self.animation_speed <= 0.0 {
            return Err(ConfigError::Constraint(
                "animation_speed must be a positive finite number".to_string(),
            ));
        }
        Ok(())
    }
}

/// External editor used by the text-buffer batch rename.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorConfig {
    /// `notepad.exe` or `code --wait`; the temp file path is appended.
    pub command: String,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            command: config_store::DEFAULT_EDITOR.to_owned(),
        }
    }
}

/// Root configuration object shared by every module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub motion: MotionConfig,
    pub editor: EditorConfig,
    /// Enables the modal input engine; the UI falls back to plain keys when off.
    pub vim_enabled: bool,
    /// Instruction budget granted to a single plugin call.
    pub fuel: u64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            motion: MotionConfig::default(),
            editor: EditorConfig::default(),
            vim_enabled: true,
            fuel: 500_000,
        }
    }
}

impl AppConfig {
    /// Parses a TOML document into a validated configuration.
    pub fn from_toml(source: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(source).map_err(|error| ConfigError::Parse {
            format: ConfigFormat::Toml,
            message: error.to_string(),
        })?;
        config.validate()?;
        Ok(config)
    }

    /// Serialises back to TOML for the settings window.
    pub fn to_toml(&self) -> Result<String, ConfigError> {
        toml::to_string_pretty(self).map_err(|error| ConfigError::Parse {
            format: ConfigFormat::Toml,
            message: error.to_string(),
        })
    }

    /// Cross-field invariants that no single schema can express.
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.motion.validate()?;
        if self.fuel < 10_000 {
            return Err(ConfigError::Constraint(format!(
                "fuel must be at least 10000, got {}",
                self.fuel
            )));
        }
        if self.fuel > 10_000_000 {
            return Err(ConfigError::Constraint(format!(
                "fuel must be at most 10000000, got {}",
                self.fuel
            )));
        }
        if self.editor.command.trim().is_empty() {
            return Err(ConfigError::Constraint(
                "editor.command must not be empty".to_owned(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_toml() {
        let original = AppConfig {
            motion: MotionConfig {
                animations_enabled: false,
                animation_speed: 1.5,
                max_fps: 144,
            },
            ..AppConfig::default()
        };
        let encoded = original.to_toml().expect("serialising a valid config");
        let decoded = AppConfig::from_toml(&encoded).expect("re-reading what we wrote");
        assert_eq!(original, decoded);
    }

    #[test]
    fn rejects_non_positive_animation_speed() {
        let parsed = AppConfig::from_toml("[motion]\nanimation_speed = 0.0\n");
        assert!(matches!(parsed, Err(ConfigError::Constraint(_))));
    }

    #[test]
    fn rejects_out_of_range_fuel() {
        let parsed = AppConfig::from_toml("fuel = 999\n");
        assert!(matches!(parsed, Err(ConfigError::Constraint(_))));
    }

    #[test]
    fn priority_starts_with_cue() {
        assert_eq!(ConfigFormat::PRIORITY[0], ConfigFormat::Cue);
        assert_eq!(ConfigFormat::Cue.file_name(), "config.cue");
    }

    #[test]
    fn default_schema_compiles() {
        let schema = Schema::parse(config_store::DEFAULT_SCHEMA).expect("built-in schema is valid");
        assert!(!schema.fields.is_empty());
    }
}

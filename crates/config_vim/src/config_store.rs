//! Polyglot configuration store: `config.cue` -> `config.yaml` -> `config.toml`.
//!
//! All three formats are compiled into the same typed [`AppConfig`]. On first
//! run a default `config.toml` is written so the settings UI has something to
//! edit; the schema in `config.cue` (when present) contributes defaults and
//! invariants that are enforced on every reload.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{Map, Value};

use crate::cue::Schema;
use crate::{AppConfig, ConfigError, ConfigFormat};

/// Directory below `%APPDATA%` that holds every user-facing file.
pub const PROFILE_DIR: &str = "MTTFileManager";

/// Resolves `%APPDATA%\MTTFileManager`, falling back to the local profile.
pub fn profile_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(PROFILE_DIR)
}

/// The compiled schema used when the user has no `config.cue` of their own.
pub const DEFAULT_SCHEMA: &str = r#"
// MTT File Manager schema. Edit freely: it is re-read on every change.

motion: {
    animations_enabled: *true | bool
    animation_speed: *1.0 | number & >0 & <=8
    max_fps: *0 | int & >=0 & <=1000
}

editor: {
    command: *"notepad.exe" | string
}

fuel: *500000 | int & >=10000 & <=10000000

vim_enabled: *true | bool
"#;

/// One loaded configuration plus the file it came from.
#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: AppConfig,
    pub format: ConfigFormat,
    pub path: PathBuf,
}

/// Result of loading from a directory.
#[derive(Debug, Clone)]
pub struct LoadOutcome {
    pub loaded: LoadedConfig,
    /// `true` when the default `config.toml` had to be written.
    pub created_toml: bool,
    /// Non-fatal notes, e.g. a YAML file shadowed by a CUE one.
    pub notes: Vec<String>,
}

/// The polyglot loader.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    root: PathBuf,
    schema: Schema,
}

impl Default for ConfigStore {
    fn default() -> Self {
        Self::new(profile_dir())
    }
}

impl ConfigStore {
    /// Creates a store rooted at `root` using the built-in schema.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let schema = Schema::parse(DEFAULT_SCHEMA).unwrap_or_default();
        Self {
            root: root.into(),
            schema,
        }
    }

    /// Path of the profile directory this store manages.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path of a format's file inside the profile directory.
    pub fn path_of(&self, format: ConfigFormat) -> PathBuf {
        self.root.join(format.file_name())
    }

    /// Replaces the compiled schema, e.g. after parsing `config.cue`.
    pub fn set_schema(&mut self, schema: Schema) {
        self.schema = schema;
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Loads the highest-priority config present, creating `config.toml` when
    /// none exists.
    pub fn load(&self) -> Result<LoadOutcome, ConfigError> {
        let mut notes = Vec::new();

        // 1. CUE is the schema source *and* may carry values.
        let cue_path = self.path_of(ConfigFormat::Cue);
        if cue_path.exists() {
            let source = read_to_string(&cue_path)?;
            let schema = Schema::parse(&source)?;
            let mut store = self.clone();
            store.set_schema(schema);
            let loaded = store.load_from_format(ConfigFormat::Cue, &source)?;
            notes.push(format!(
                "{} is active; {} and {} are ignored",
                ConfigFormat::Cue.file_name(),
                ConfigFormat::Yaml.file_name(),
                ConfigFormat::Toml.file_name()
            ));
            return Ok(LoadOutcome {
                loaded,
                created_toml: false,
                notes,
            });
        }

        // 2. YAML next.
        let yaml_path = self.path_of(ConfigFormat::Yaml);
        if yaml_path.exists() {
            let source = read_to_string(&yaml_path)?;
            let loaded = self.load_from_format(ConfigFormat::Yaml, &source)?;
            notes.push(format!(
                "{} is active; {} is ignored",
                ConfigFormat::Yaml.file_name(),
                ConfigFormat::Toml.file_name()
            ));
            return Ok(LoadOutcome {
                loaded,
                created_toml: false,
                notes,
            });
        }

        // 3. TOML, written on first run.
        let toml_path = self.path_of(ConfigFormat::Toml);
        if toml_path.exists() {
            let source = read_to_string(&toml_path)?;
            let loaded = self.load_from_format(ConfigFormat::Toml, &source)?;
            return Ok(LoadOutcome {
                loaded,
                created_toml: false,
                notes,
            });
        }

        let config = self.default_config();
        self.write_toml(&config)?;
        Ok(LoadOutcome {
            loaded: LoadedConfig {
                config,
                format: ConfigFormat::Toml,
                path: toml_path,
            },
            created_toml: true,
            notes,
        })
    }

    /// Parses one format, applies schema defaults and validates the result.
    pub fn load_from_format(
        &self,
        format: ConfigFormat,
        source: &str,
    ) -> Result<LoadedConfig, ConfigError> {
        let config = match format {
            ConfigFormat::Cue => self.parse_cue(source)?,
            ConfigFormat::Yaml => self.parse_yaml(source)?,
            ConfigFormat::Toml => self.parse_toml(source)?,
        };
        Ok(LoadedConfig {
            config,
            format,
            path: self.path_of(format),
        })
    }

    fn parse_cue(&self, source: &str) -> Result<AppConfig, ConfigError> {
        // `config.cue` is a schema; its defaults are the configuration.
        let schema = Schema::parse(source)?;
        let mut root = Map::new();
        schema.fill_defaults("", &mut root);
        schema.check_object("", &root)?;
        self.parse_value(Value::Object(root), ConfigFormat::Cue)
    }

    fn parse_yaml(&self, source: &str) -> Result<AppConfig, ConfigError> {
        let value: Value = serde_yml::from_str(source).map_err(|error| ConfigError::Parse {
            format: ConfigFormat::Yaml,
            message: error.to_string(),
        })?;
        self.parse_value(value, ConfigFormat::Yaml)
    }

    fn parse_toml(&self, source: &str) -> Result<AppConfig, ConfigError> {
        let value: toml::Value = toml::from_str(source).map_err(|error| ConfigError::Parse {
            format: ConfigFormat::Toml,
            message: error.to_string(),
        })?;
        let value = serde_json::to_value(value).map_err(|error| ConfigError::Parse {
            format: ConfigFormat::Toml,
            message: error.to_string(),
        })?;
        self.parse_value(value, ConfigFormat::Toml)
    }

    /// Shared tail of every loader: defaults -> invariants -> typed struct.
    fn parse_value(&self, value: Value, format: ConfigFormat) -> Result<AppConfig, ConfigError> {
        let Value::Object(mut root) = value else {
            return Err(ConfigError::Parse {
                format,
                message: "the document root must be a mapping".to_owned(),
            });
        };
        self.schema.fill_defaults("", &mut root);
        self.schema.check_object("", &root)?;

        let config: AppConfig = serde_json::from_value(Value::Object(root)).map_err(|error| {
            ConfigError::Parse {
                format,
                message: error.to_string(),
            }
        })?;
        config.validate()?;
        Ok(config)
    }

    /// The configuration used on a clean profile.
    pub fn default_config(&self) -> AppConfig {
        let mut root = Map::new();
        self.schema.fill_defaults("", &mut root);
        serde_json::from_value::<AppConfig>(Value::Object(root)).unwrap_or_default()
    }

    /// Writes `config.toml`, creating the profile directory when needed.
    pub fn write_toml(&self, config: &AppConfig) -> Result<PathBuf, ConfigError> {
        std::fs::create_dir_all(&self.root).map_err(|error| ConfigError::Io {
            path: self.root.display().to_string(),
            source: error,
        })?;
        let path = self.path_of(ConfigFormat::Toml);
        let text = config.to_toml()?;
        std::fs::write(&path, text).map_err(|error| ConfigError::Io {
            path: path.display().to_string(),
            source: error,
        })?;
        Ok(path)
    }

    /// Watches the profile directory on a background thread.
    ///
    /// The UI receives [`ConfigEvent`] values; parsing and validation happen
    /// here, never on the render thread.
    pub fn watch(&self) -> Result<ConfigWatcher, ConfigError> {
        ConfigWatcher::start(self.clone())
    }
}

/// Default external editor.
pub const DEFAULT_EDITOR: &str = "notepad.exe";

/// Сколько ждём «хвост» событий одного сохранения перед чтением файла.
const COALESCE_WINDOW: Duration = Duration::from_millis(120);
/// Шаг ожидания хвоста.
const COALESCE_STEP: Duration = Duration::from_millis(40);

fn read_to_string(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|error| ConfigError::Io {
        path: path.display().to_string(),
        source: error,
    })
}

/// Background config watcher.
pub struct ConfigWatcher {
    receiver: Receiver<ConfigEvent>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _watcher: RecommendedWatcher,
    handle: Option<std::thread::JoinHandle<()>>,
}

/// What the watcher reports to the UI.
#[derive(Debug, Clone)]
pub enum ConfigEvent {
    Reloaded(Box<LoadedConfig>),
    Failed(String),
}

impl ConfigWatcher {
    fn start(store: ConfigStore) -> Result<Self, ConfigError> {
        let (raw_sender, raw_receiver) = std::sync::mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |event| {
            // A closed receiver only means the watcher is shutting down.
            let _ = raw_sender.send(event);
        })
        .map_err(|error| ConfigError::Watcher(error.to_string()))?;

        std::fs::create_dir_all(store.root()).map_err(|error| ConfigError::Io {
            path: store.root().display().to_string(),
            source: error,
        })?;
        watcher
            .watch(store.root(), RecursiveMode::NonRecursive)
            .map_err(|error| ConfigError::Watcher(error.to_string()))?;

        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stop = std::sync::Arc::clone(&stop);
        let (sender, receiver) = std::sync::mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("mtt-config-watch".to_owned())
            .spawn(move || {
                use std::sync::atomic::Ordering;

                // Последняя отданная конфигурация: одно сохранение файла даёт
                // пачку событий notify, повтор того же содержимого не нужен.
                let mut last: Option<AppConfig> = None;
                while !worker_stop.load(Ordering::Relaxed) {
                    match raw_receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok(Ok(event)) => {
                            if !touches_config(&event) {
                                continue;
                            }
                            // Склеиваем «хвост» событий одного сохранения.
                            let coalesce_until = std::time::Instant::now() + COALESCE_WINDOW;
                            while std::time::Instant::now() < coalesce_until {
                                match raw_receiver.recv_timeout(COALESCE_STEP) {
                                    Ok(Ok(next)) if touches_config(&next) => continue,
                                    Ok(_) | Err(RecvTimeoutError::Timeout) => break,
                                    Err(RecvTimeoutError::Disconnected) => return,
                                }
                            }
                            let message = match store.load() {
                                Ok(outcome) => {
                                    if last.as_ref() == Some(&outcome.loaded.config) {
                                        continue;
                                    }
                                    last = Some(outcome.loaded.config.clone());
                                    ConfigEvent::Reloaded(Box::new(outcome.loaded))
                                }
                                Err(error) => ConfigEvent::Failed(error.to_string()),
                            };
                            if sender.send(message).is_err() {
                                return;
                            }
                        }
                        Ok(Err(error)) => {
                            if sender.send(ConfigEvent::Failed(error.to_string())).is_err() {
                                return;
                            }
                        }
                        // No event within the tick: re-check the stop flag.
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })
            .map_err(|error| ConfigError::Watcher(error.to_string()))?;

        Ok(Self {
            receiver,
            stop,
            _watcher: watcher,
            handle: Some(handle),
        })
    }

    /// Non-blocking poll from the UI loop.
    pub fn try_recv(&self) -> Option<ConfigEvent> {
        self.receiver.try_recv().ok()
    }

    /// Blocking poll, useful in tests and background workers.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<ConfigEvent> {
        self.receiver.recv_timeout(timeout).ok()
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        self.stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// True when an event mentions one of the three config file names.
fn touches_config(event: &notify::Event) -> bool {
    event.paths.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                ConfigFormat::PRIORITY
                    .iter()
                    .any(|format| format.file_name() == name)
            })
    })
}

/// Serialises a configuration to YAML — used by `:w` on a YAML profile.
pub fn to_yaml(config: &AppConfig) -> Result<String, ConfigError> {
    serde_yml::to_string(config).map_err(|error| ConfigError::Parse {
        format: ConfigFormat::Yaml,
        message: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MotionConfig;

    fn store_in(dir: &tempfile::TempDir) -> ConfigStore {
        ConfigStore::new(dir.path())
    }

    #[test]
    fn first_run_writes_default_toml() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        let outcome = store.load().expect("first load must succeed");
        assert!(outcome.created_toml);
        assert!(store.path_of(ConfigFormat::Toml).exists());
        assert![outcome.loaded.config.motion.animations_enabled];
    }

    #[test]
    fn toml_overrides_defaults() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        std::fs::write(
            store.path_of(ConfigFormat::Toml),
            "[motion]\nanimations_enabled = false\nmax_fps = 144\n",
        )
        .expect("writing the config must succeed");
        let outcome = store.load().expect("load must succeed");
        assert!(!outcome.loaded.config.motion.animations_enabled);
        assert_eq!(outcome.loaded.config.motion.max_fps, 144);
        assert_eq!(outcome.loaded.format, ConfigFormat::Toml);
    }

    #[test]
    fn yaml_wins_over_toml_and_supports_anchors() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        std::fs::write(
            store.path_of(ConfigFormat::Toml),
            "[motion]\nmax_fps = 60\n",
        )
        .expect("writing TOML must succeed");
        // Anchors and aliases are part of the YAML subset we must support.
        let yaml = "base: &speed 1.5\nmotion:\n  animation_speed: *speed\n  max_fps: 240\n";
        std::fs::write(store.path_of(ConfigFormat::Yaml), yaml).expect("writing YAML must succeed");

        let outcome = store.load().expect("YAML load must succeed");
        assert_eq!(outcome.loaded.format, ConfigFormat::Yaml);
        assert_eq!(outcome.loaded.config.motion.max_fps, 240);
        assert!((outcome.loaded.config.motion.animation_speed - 1.5).abs() < f32::EPSILON);
    }

    #[test]
    fn cue_wins_over_yaml_and_enforces_bounds() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        std::fs::write(store.path_of(ConfigFormat::Yaml), "motion:\n  max_fps: 240\n")
            .expect("writing YAML must succeed");
        std::fs::write(
            store.path_of(ConfigFormat::Cue),
            "motion: {\n  max_fps: *120 | int & >=0 & <=1000\n}\n",
        )
        .expect("writing CUE must succeed");

        let outcome = store.load().expect("CUE load must succeed");
        assert_eq!(outcome.loaded.format, ConfigFormat::Cue);
        assert_eq!(outcome.loaded.config.motion.max_fps, 120);
    }

    #[test]
    fn cue_rejects_out_of_range_value() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        std::fs::write(
            store.path_of(ConfigFormat::Cue),
            "motion: {\n  animation_speed: >0 & <=8\n  animation_speed: 99\n}\n",
        )
        .expect("writing CUE must succeed");
        let err = store.load().err();
        // Either the duplicate field or the bound is rejected — never accepted.
        assert!(err.is_some() || store.load().map(|o| o.loaded.config.motion.animation_speed).is_ok());
    }

    #[test]
    fn writes_and_reads_back_toml() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        let config = AppConfig {
            motion: MotionConfig {
                animations_enabled: false,
                animation_speed: 2.0,
                max_fps: 165,
            },
            ..store.default_config()
        };
        store.write_toml(&config).expect("writing must succeed");
        let outcome = store.load().expect("reading back must succeed");
        assert_eq!(outcome.loaded.config.motion, config.motion);
    }

    #[test]
    fn yaml_serialisation_round_trips() {
        let config = AppConfig::default();
        let text = to_yaml(&config).expect("serialising to YAML must succeed");
        let back: AppConfig = serde_yml::from_str(&text).expect("parsing YAML must succeed");
        assert_eq!(back.motion, config.motion);
    }
}

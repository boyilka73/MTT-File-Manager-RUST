//! Configuration bootstrap: loads the profile config and keeps it fresh.
//!
//! Loading happens off the UI thread (the `notify` watcher owns its own
//! thread), and the render loop only drains a channel, so a slow disk or a
//! parse error can never stall a frame.

use crate::app::state::ImageViewerApp;
use mtt_config_vim::{AppConfig, ConfigEvent, ConfigStore};

impl ImageViewerApp {
    /// Loads `config.cue` / `config.yaml` / `config.toml` and arms the watcher.
    ///
    /// Called once after startup. Failures are reported as notifications and the
    /// built-in defaults stay in effect.
    pub(crate) fn bootstrap_config(&mut self) {
        let store = ConfigStore::default();
        match store.load() {
            Ok(outcome) => {
                if let Some(note) = outcome.notes.first() {
                    log::info!("[CONFIG] {note}");
                }
                if outcome.created_toml {
                    log::info!("[CONFIG] wrote default config.toml");
                }
                self.apply_config(outcome.loaded.config);
            }
            Err(error) => {
                log::warn!("[CONFIG] falling back to defaults: {error}");
                self.notifications.push(
                    crate::application::notification::AppNotification::warning(format!(
                        "Configuration not loaded, using defaults: {error}"
                    )),
                );
            }
        }

        match store.watch() {
            Ok(watcher) => self.config_watcher = Some(watcher),
            Err(error) => {
                log::warn!("[CONFIG] hot reload disabled: {error}");
            }
        }
    }

    /// Installs a configuration into the running application.
    pub(crate) fn apply_config(&mut self, config: AppConfig) {
        self.vim_enabled = config.vim_enabled;
        if let Some(machine) = self.vim_ui.machine.as_mut() {
            machine.set_enabled(config.vim_enabled);
        }
        self.app_config = config;
    }

    /// Drains pending hot-reload events. Cheap when the queue is empty.
    pub(crate) fn poll_config_reload(&mut self) {
        let Some(watcher) = self.config_watcher.as_ref() else {
            return;
        };
        let mut pending: Vec<ConfigEvent> = Vec::new();
        while let Some(event) = watcher.try_recv() {
            pending.push(event);
            if pending.len() >= 8 {
                break;
            }
        }
        for event in pending {
            match event {
                ConfigEvent::Reloaded(loaded) => {
                    log::info!("[CONFIG] reloaded {}", loaded.path.display());
                    self.apply_config(loaded.config);
                    self.notifications.push(
                        crate::application::notification::AppNotification::info(
                            "Configuration reloaded",
                        ),
                    );
                }
                ConfigEvent::Failed(message) => {
                    log::warn!("[CONFIG] reload rejected: {message}");
                    self.notifications.push(
                        crate::application::notification::AppNotification::error(format!(
                            "Config reload rejected: {message}"
                        )),
                    );
                }
            }
        }
    }
}

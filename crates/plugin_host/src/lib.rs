//! Wasmtime plugin sandbox and Plugin Studio backend.
//!
//! Boundary: this crate knows about plugins, the Wasmtime runtime and the WIT
//! contract. It must not depend on `eframe`/`egui`: the Studio window renders
//! state handed over by the host through plain data types. `wasmtime` and the
//! `wit/explorer.wit` bindings arrive in Этап 1 and Этап 4; `tokio` is already
//! wired so every future execution path is async by construction.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginEngine {
    /// `src/main.zig` / `src/main.rs` compiled to `dist/plugin.wasm`.
    Wasm,
    /// `.rhai` sources interpreted by `runtimes/rhai_host.wasm`.
    Rhai,
    /// `.js` sources interpreted by `runtimes/quickjs_host.wasm`.
    QuickJsNg,
}

impl PluginEngine {
    /// Parses the `engine` key of `plugin.toml`.
    pub fn parse(raw: &str) -> Result<Self, PluginError> {
        match raw.trim() {
            "wasm" => Ok(Self::Wasm),
            "rhai" => Ok(Self::Rhai),
            "quickjs-ng" => Ok(Self::QuickJsNg),
            other => Err(PluginError::UnknownEngine(other.to_string())),
        }
    }

    /// Source file expected inside `src/`.
    pub fn source_file(self) -> &'static str {
        match self {
            Self::Wasm => "main.zig",
            Self::Rhai => "main.rhai",
            Self::QuickJsNg => "main.js",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("unknown plugin engine '{0}' (expected wasm, rhai or quickjs-ng)")]
    UnknownEngine(String),
    #[error("plugin '{0}' has no plugin.toml")]
    MissingManifest(String),
    #[error("plugin manifest for '{id}' is invalid: {message}")]
    InvalidManifest { id: String, message: String },
    #[error("plugin '{id}' failed to compile: {message}")]
    Compile { id: String, message: String },
    #[error("plugin '{id}' exhausted its fuel budget")]
    FuelExhausted { id: String },
    #[error("plugin I/O failed for {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// Where a plugin lives: `%APPDATA%\\MTTFileManager\\plugins\\<plugin_id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPaths {
    pub root: PathBuf,
    pub plugin_id: String,
}

impl PluginPaths {
    pub fn new(plugins_root: impl AsRef<Path>, plugin_id: impl Into<String>) -> Self {
        let plugin_id = plugin_id.into();
        Self {
            root: plugins_root.as_ref().join(&plugin_id),
            plugin_id,
        }
    }

    pub fn manifest(&self) -> PathBuf {
        self.root.join("plugin.toml")
    }

    pub fn source_dir(&self) -> PathBuf {
        self.root.join("src")
    }

    pub fn dist_wasm(&self) -> PathBuf {
        self.root.join("dist").join("plugin.wasm")
    }

    /// Reads `plugin.toml` without blocking the UI thread.
    pub async fn load_manifest(&self) -> Result<String, PluginError> {
        let path = self.manifest();
        tokio::fs::read_to_string(&path)
            .await
            .map_err(|source| PluginError::Io {
                path: path.display().to_string(),
                source,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_declared_engine() {
        assert!(matches!(
            PluginEngine::parse("wasm"),
            Ok(PluginEngine::Wasm)
        ));
        assert!(matches!(
            PluginEngine::parse(" rhai "),
            Ok(PluginEngine::Rhai)
        ));
        assert!(matches!(
            PluginEngine::parse("quickjs-ng"),
            Ok(PluginEngine::QuickJsNg)
        ));
    }

    #[test]
    fn rejects_unknown_engine() {
        assert!(matches!(
            PluginEngine::parse("lua"),
            Err(PluginError::UnknownEngine(_))
        ));
    }

    #[test]
    fn lays_out_paths_under_the_plugin_id() {
        let paths = PluginPaths::new("C:/plugins", "hello");
        assert!(paths.manifest().ends_with("hello/plugin.toml"));
        assert!(paths.dist_wasm().ends_with("hello/dist/plugin.wasm"));
    }
}

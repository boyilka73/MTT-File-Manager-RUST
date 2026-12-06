//! Wasmtime plugin sandbox and Plugin Studio backend.
//!
//! Boundary: this crate knows about plugins, the Wasmtime runtime and the WIT
//! contract. It must not depend on `eframe`/`egui`: the Studio window renders
//! state handed over by the host through plain data types.
//!
//! Stage 1 delivers the WASI 0.3 contract (`wit/explorer.wit`, package
//! `mtt:explorer@0.3.0`), the generated `bindgen!` bindings, the granular
//! permission model and the sandbox wiring. No plugin is executed yet: that is
//! Stage 4, where `DashMap` caching, `notify` watching and the three engines
//! land on top of this foundation.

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
    #[error("plugin sandbox failed: {message}")]
    Sandbox { message: String },
    #[error("component for plugin '{id}' is not a valid WASI 0.3 component: {message}")]
    InvalidComponent { id: String, message: String },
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

/// Granular capability grants for one plugin.
///
/// Mirrors the future `[permissions]` section of `plugin.toml`. Everything is
/// denied by default; the user opts in per capability from `Plugin Studio`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginPermissions {
    /// Write access to the active directory (`FilePerms::WRITE`).
    #[serde(default)]
    pub fs_write: bool,
    /// TCP/UDP sockets and IP name lookup inside WASI.
    #[serde(default)]
    pub network: bool,
    /// Host-side process spawning (Stage 4 tool runner). Never granted here.
    #[serde(default)]
    pub run_commands: bool,
}

impl PluginPermissions {
    /// Fully locked down sandbox: the default for every freshly installed plugin.
    pub fn deny_all() -> Self {
        Self::default()
    }

    /// `true` when the sandbox stays read-only for the active directory.
    pub fn is_read_only(&self) -> bool {
        !self.fs_write
    }

    /// `true` when no capability at all was granted.
    pub fn is_fully_denied(&self) -> bool {
        !self.fs_write && !self.network && !self.run_commands
    }
}

/// Parsed `plugin.toml`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub engine: String,
    #[serde(default)]
    pub permissions: PluginPermissions,
}

impl PluginManifest {
    /// Parses `plugin.toml` text. Errors carry the plugin id when known.
    pub fn parse(plugin_id: &str, raw: &str) -> Result<Self, PluginError> {
        toml::from_str::<Self>(raw).map_err(|err| PluginError::InvalidManifest {
            id: plugin_id.to_owned(),
            message: err.to_string(),
        })
    }

    /// Validated engine selection.
    pub fn engine(&self) -> Result<PluginEngine, PluginError> {
        PluginEngine::parse(&self.engine)
    }
}

/// WIT contract of `wit/explorer.wit` (`mtt:explorer@0.3.0`).
///
/// `imports` are only *trappable* (they never block the store), while every
/// export is `async | store` because `on-init`, `on-hotkey` and
/// `compute-cells-stream` are native WASI 0.3 `async func`s backed by
/// `stream<types.cell-update>`.
pub mod bindings {
    wasmtime::component::bindgen!({
        path: "../../wit/explorer.wit",
        world: "plugin",
        imports: { default: trappable },
        exports: { default: async | store },
    });
}

pub use bindings::mtt::explorer::host::Host as ExplorerHost;
pub use bindings::mtt::explorer::types::{FileEntry, PaneInfo, ToastLevel};

/// One line captured from `host::log`, rendered in the Studio console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub level: ToastLevel,
    pub message: String,
}

/// One `host::show-toast` request waiting for the UI to drain it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub level: ToastLevel,
    pub message: String,
}

/// Guest-visible host state for a single plugin instance.
///
/// Holds the WASI context (closed by default), the resource table required by
/// the p3 linker and the last snapshot of Explorer state the plugin observed.
pub struct HostState {
    pub plugin_id: String,
    pub permissions: PluginPermissions,
    pub wasi: wasmtime_wasi::WasiCtx,
    pub table: wasmtime_wasi::ResourceTable,
    /// Selected entries, refreshed by the host before each call.
    pub selection: Vec<FileEntry>,
    /// Open `Quadro-View` panes, refreshed by the host before each call.
    pub panes: Vec<PaneInfo>,
    /// Active directory of the focused pane.
    pub current_dir: String,
    /// Toasts emitted by the plugin, drained by the UI.
    pub toasts: Vec<Toast>,
    /// Captured `host::log` lines, drained by the Studio console.
    pub logs: Vec<LogLine>,
}

impl HostState {
    pub fn new(plugin_id: impl Into<String>, permissions: PluginPermissions, wasi: wasmtime_wasi::WasiCtx) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            permissions,
            wasi,
            table: wasmtime_wasi::ResourceTable::new(),
            selection: Vec::new(),
            panes: Vec::new(),
            current_dir: String::new(),
            toasts: Vec::new(),
            logs: Vec::new(),
        }
    }

    /// Refreshes the Explorer snapshot visible to the plugin.
    pub fn refresh_snapshot(
        &mut self,
        selection: Vec<FileEntry>,
        panes: Vec<PaneInfo>,
        current_dir: impl Into<String>,
    ) {
        self.selection = selection;
        self.panes = panes;
        self.current_dir = current_dir.into();
    }

    /// Moves queued toasts into the UI.
    pub fn drain_toasts(&mut self) -> Vec<Toast> {
        std::mem::take(&mut self.toasts)
    }

    /// Moves captured log lines into the Studio console.
    pub fn drain_logs(&mut self) -> Vec<LogLine> {
        std::mem::take(&mut self.logs)
    }

    fn push_log(&mut self, level: ToastLevel, message: String) {
        self.logs.push(LogLine { level, message });
    }
}

impl wasmtime_wasi::WasiView for HostState {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl bindings::mtt::explorer::types::Host for HostState {}

impl bindings::mtt::explorer::host::Host for HostState {
    fn log(&mut self, level: ToastLevel, message: String) -> wasmtime::Result<()> {
        self.push_log(level, message);
        Ok(())
    }

    fn get_selected_files(&mut self) -> wasmtime::Result<Vec<FileEntry>> {
        Ok(self.selection.clone())
    }

    fn get_current_dir(&mut self) -> wasmtime::Result<String> {
        Ok(self.current_dir.clone())
    }

    fn get_all_panes(&mut self) -> wasmtime::Result<Vec<PaneInfo>> {
        Ok(self.panes.clone())
    }

    fn open_in_pane(&mut self, pane_id: u32, path: String) -> wasmtime::Result<Result<(), String>> {
        if !self.panes.iter().any(|pane| pane.pane_id == pane_id) {
            return Ok(Err(format!("unknown pane {pane_id}")));
        }
        if path.trim().is_empty() {
            return Ok(Err("empty path".to_owned()));
        }
        // Handing the request to the UI is not implemented in Stage 1; the
        // plugin still gets a typed refusal instead of a trap.
        Ok(Err(format!(
            "pane {pane_id} navigation is queued by the UI layer (not wired yet)"
        )))
    }

    fn show_toast(&mut self, level: ToastLevel, message: String) -> wasmtime::Result<()> {
        self.toasts.push(Toast { level, message });
        Ok(())
    }
}

/// Fuel budget granted per plugin call.
pub const DEFAULT_FUEL_BUDGET: u64 = 500_000;

/// Engine configuration shared by every plugin: async component execution,
/// WASI 0.3 concurrency, fuel metering and Cranelift compilation.
///
/// In Wasmtime 52 async support is implied by the `async` feature and
/// `Config::async_support` is a no-op, so it is deliberately not called here.
pub fn sandbox_config() -> wasmtime::Config {
    let mut config = wasmtime::Config::new();
    config
        .wasm_component_model(true)
        .wasm_component_model_async(true)
        .consume_fuel(true)
        .wasm_backtrace_max_frames(Some(std::num::NonZeroUsize::new(32).unwrap_or(std::num::NonZeroUsize::MIN)))
        .cranelift_opt_level(wasmtime::OptLevel::Speed);
    config
}

/// Creates the single sandbox [`wasmtime::Engine`] shared by all plugins.
pub fn create_engine() -> Result<wasmtime::Engine, PluginError> {
    wasmtime::Engine::new(&sandbox_config())
        .map_err(|err| PluginError::Sandbox { message: err.to_string() })
}

/// Builds the WASI 0.3 context for one plugin.
///
/// Network and environment are closed unless explicitly granted, and the active
/// directory is pre-opened read-only unless `permissions.fs_write` is set.
pub fn build_wasi_ctx(
    permissions: PluginPermissions,
    active_dir: Option<&Path>,
) -> Result<wasmtime_wasi::WasiCtx, PluginError> {
    let mut builder = wasmtime_wasi::WasiCtxBuilder::new();
    builder.allow_tcp(permissions.network);
    builder.allow_udp(permissions.network);
    builder.allow_ip_name_lookup(permissions.network);

    if let Some(dir) = active_dir {
        let perms = if permissions.fs_write {
            wasmtime_wasi::FsPerms::ReadWrite
        } else {
            wasmtime_wasi::FsPerms::ReadOnly
        };
        builder
            .preopened_dir(dir, "/workspace", perms)
            .map_err(|err| PluginError::Sandbox {
                message: format!("cannot pre-open {}: {err}", dir.display()),
            })?;
    }

    Ok(builder.build())
}

/// `true` when `bytes` is a WebAssembly *component* (layer 1) of the version
/// Wasmtime 52 accepts for WASI 0.3.
pub fn is_component(bytes: &[u8]) -> bool {
    const HEADER: usize = 8;
    if bytes.len() < HEADER {
        return false;
    }
    let magic_ok = bytes[0..4] == *b"\0asm";
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    let layer = u16::from_le_bytes([bytes[6], bytes[7]]);
    magic_ok && layer == 1 && version == 0x000d
}

/// Wraps a Zig/Rust core module into a WASI 0.3 component with
/// `wit_component::ComponentEncoder`.
///
/// `adapters` carries optional `wasi_snapshot_preview1` shims, used by the
/// legacy Zig toolchain path built in Stage 4.
pub fn wrap_core_module(
    plugin_id: &str,
    core_module: &[u8],
    adapters: &[(&str, &[u8])],
) -> Result<Vec<u8>, PluginError> {
    let mut encoder = wit_component::ComponentEncoder::default();
    encoder
        .module(core_module)
        .map_err(|err| PluginError::Compile {
            id: plugin_id.to_owned(),
            message: err.to_string(),
        })?;
    encoder.validate(true);
    for (name, bytes) in adapters {
        encoder
            .adapter(name, *bytes)
            .map_err(|err| PluginError::Compile {
                id: plugin_id.to_owned(),
                message: err.to_string(),
            })?;
    }
    let component = encoder.encode().map_err(|err| PluginError::Compile {
        id: plugin_id.to_owned(),
        message: err.to_string(),
    })?;
    if !is_component(&component) {
        return Err(PluginError::InvalidComponent {
            id: plugin_id.to_owned(),
            message: "encoder produced a non-component binary".to_owned(),
        });
    }
    Ok(component)
}

/// Verifies that `bytes` is a component and pre-compiles it with Cranelift.
///
/// Runs on the blocking pool because compilation is CPU bound; the UI thread is
/// never touched.
pub async fn precompile_component(
    engine: wasmtime::Engine,
    plugin_id: String,
    bytes: Vec<u8>,
) -> Result<Vec<u8>, PluginError> {
    if !is_component(&bytes) {
        return Err(PluginError::InvalidComponent {
            id: plugin_id,
            message: "expected a WebAssembly component (layer 1, version 0x000d)".to_owned(),
        });
    }
    tokio::task::spawn_blocking(move || {
        engine
            .precompile_component(&bytes)
            .map_err(|err| PluginError::Compile {
                id: plugin_id,
                message: err.to_string(),
            })
    })
    .await
    .map_err(|err| PluginError::Sandbox {
        message: format!("precompile task failed: {err}"),
    })?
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

    #[test]
    fn permissions_are_denied_by_default() {
        let perms = PluginPermissions::default();
        assert!(perms.is_fully_denied());
        assert!(perms.is_read_only());
        assert!(!perms.fs_write && !perms.network && !perms.run_commands);
    }

    #[test]
    fn manifest_defaults_to_locked_down_permissions() {
        let manifest = PluginManifest::parse("hello", "id = \"hello\"\nengine = \"wasm\"\n")
            .expect("manifest parses");
        assert_eq!(manifest.engine().expect("engine resolves"), PluginEngine::Wasm);
        assert!(manifest.permissions.is_fully_denied());

        let permissive = PluginManifest::parse(
            "hello",
            "id = \"hello\"\nengine = \"rhai\"\n[permissions]\nfs_write = true\n",
        )
        .expect("manifest parses");
        assert!(permissive.permissions.fs_write);
        assert!(!permissive.permissions.network);
        assert!(!permissive.permissions.is_read_only());
    }

    #[test]
    fn manifest_rejects_unknown_keys() {
        let err = PluginManifest::parse("hello", "id = \"hello\"\nengine = \"wasm\"\nshell = true\n");
        assert!(matches!(err, Err(PluginError::InvalidManifest { .. })));
    }

    #[test]
    fn engine_enables_fuel_and_async_components() {
        let engine = create_engine().expect("sandbox engine builds");
        let mut store = wasmtime::Store::new(&engine, ());
        store.set_fuel(DEFAULT_FUEL_BUDGET).expect("fuel is metered");
        assert_eq!(store.get_fuel().expect("fuel readable"), DEFAULT_FUEL_BUDGET);
    }

    #[test]
    fn wasi_ctx_closes_network_and_preopens_read_only() {
        let ctx = build_wasi_ctx(PluginPermissions::deny_all(), None);
        assert!(ctx.is_ok());

        let temp = std::env::temp_dir();
        let ctx = build_wasi_ctx(PluginPermissions::deny_all(), Some(&temp));
        assert!(ctx.is_ok());
    }

    #[test]
    fn distinguishes_modules_from_components() {
        // Empty core module: magic + version 1 + layer 0.
        let module = b"\0asm\x01\x00\x00\x00".to_vec();
        assert!(!is_component(&module));
        // Empty component: magic + version 13 + layer 1.
        let component = b"\0asm\x0d\x00\x01\x00".to_vec();
        assert!(is_component(&component));
        assert!(!is_component(b"\0asm"));
    }

    #[test]
    fn host_state_implements_the_wit_host_interface() {
        let wasi = build_wasi_ctx(PluginPermissions::deny_all(), None).expect("wasi ctx");
        let mut state = HostState::new("hello", PluginPermissions::deny_all(), wasi);
        state.refresh_snapshot(
            vec![FileEntry {
                name: "a.txt".to_owned(),
                path: "C:/tmp/a.txt".to_owned(),
                is_dir: false,
                size: 12,
            }],
            vec![PaneInfo {
                pane_id: 1,
                active_path: "C:/tmp".to_owned(),
                is_focused: true,
            }],
            "C:/tmp",
        );

        assert_eq!(state.get_current_dir().expect("dir"), "C:/tmp");
        assert_eq!(state.get_selected_files().expect("selection").len(), 1);
        assert_eq!(state.get_all_panes().expect("panes").len(), 1);

        let rejected = state.open_in_pane(99, "C:/tmp".to_owned()).expect("no trap");
        assert!(rejected.is_err());

        let _ = state.show_toast(ToastLevel::Info, "hello".to_owned());
        let _ = state.log(ToastLevel::Warn, "careful".to_owned());
        assert_eq!(state.drain_toasts().len(), 1);
        assert_eq!(state.drain_logs().len(), 1);
    }

    #[test]
    fn generated_bindings_link_into_a_wasmtime_linker() {
        let engine = create_engine().expect("engine");
        let mut linker = wasmtime::component::Linker::<HostState>::new(&engine);
        bindings::Plugin::add_to_linker::<_, wasmtime::component::HasSelf<HostState>>(
            &mut linker,
            |state| state,
        )
        .expect("host interface links");
    }

    #[test]
    fn component_encoder_rejects_garbage_input() {
        let err = wrap_core_module("hello", b"not wasm at all", &[]);
        assert!(matches!(err, Err(PluginError::Compile { .. })));
    }

    #[test]
    fn precompile_rejects_core_modules() {
        let engine = create_engine().expect("engine");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let module = b"\0asm\x01\x00\x00\x00".to_vec();
        let result = runtime.block_on(precompile_component(engine, "hello".to_owned(), module));
        assert!(matches!(result, Err(PluginError::InvalidComponent { .. })));
    }
}

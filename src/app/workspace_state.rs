//! Состояние `Quadro-View`: раскладка, пружины, темы, цветовые правила и сохранение сессии.

use mtt_workspace_ui::{
    ColorRule, CompiledColorRules, GridPreset, PaneNode, SessionState, SpringPool, ThemeManager,
    WorkspaceLayout, WorkspaceStore,
};
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;

/// Что нужно сохранить в фоне, чтобы кадр не ждал диск.
#[derive(Debug, Clone)]
pub enum PersistJob {
    /// `session.toml` с активной панелью и путями.
    Session(SessionState),
    /// `config.toml` с цветовыми правилами и токенами темы.
    ColorRules(Vec<ColorRule>),
    /// `theme.toml` активной темы (запись в фоне).
    Theme(Box<mtt_workspace_ui::Theme>),
}

/// Фоновый писатель: единственный поток, сериализующий запись в профиль.
pub struct PersistWorker {
    sender: Option<Sender<PersistJob>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl PersistWorker {
    /// Запускает поток; при ошибке создания вернёт `None` и UI останется рабочим.
    pub fn spawn(store: WorkspaceStore, config_path: std::path::PathBuf) -> Option<Self> {
        let (sender, receiver) = mpsc::channel::<PersistJob>();
        let handle = std::thread::Builder::new()
            .name("workspace-persist".to_string())
            .spawn(move || run_writer(receiver, store, config_path))
            .ok()?;
        Some(Self {
            sender: Some(sender),
            handle: Some(handle),
        })
    }

    /// Ставит задачу в очередь без блокировки кадра.
    pub fn submit(&self, job: PersistJob) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(job);
        }
    }

    pub fn is_running(&self) -> bool {
        self.sender.is_some()
    }
}

impl Drop for PersistWorker {
    fn drop(&mut self) {
        // Закрываем канал и дожидаемся последней записи.
        self.sender = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run_writer(receiver: Receiver<PersistJob>, store: WorkspaceStore, config_path: std::path::PathBuf) {
    while let Ok(job) = receiver.recv() {
        match job {
            PersistJob::Session(session) => {
                if let Err(error) = store.save_session(&session) {
                    log::warn!("[workspace] не удалось сохранить session.toml: {error}");
                }
            }
            PersistJob::ColorRules(rules) => {
                let encoded = match CompiledColorRules::to_toml(&rules) {
                    Ok(encoded) => encoded,
                    Err(error) => {
                        log::warn!("[workspace] правила не сериализуются: {error}");
                        continue;
                    }
                };
                let merged = merge_into_config(&config_path, &encoded);
                if let Err(error) = merged {
                    log::warn!("[workspace] не удалось обновить config.toml: {error}");
                }
            }
            PersistJob::Theme(theme) => {
                let path = theme_path_for(&config_path);
                if let Some(parent) = path.parent() {
                    if let Err(error) = std::fs::create_dir_all(parent) {
                        log::warn!("[workspace] не удалось создать профиль: {error}");
                        continue;
                    }
                }
                match theme.save_to_file(&path) {
                    Ok(()) => {}
                    Err(error) => log::warn!("[workspace] не удалось сохранить тему: {error}"),
                }
            }
        }
    }
}

/// `theme.toml` лежит рядом с `config.toml` в профиле.
fn theme_path_for(config_path: &std::path::Path) -> std::path::PathBuf {
    config_path
        .parent()
        .map(|parent| parent.join("theme.toml"))
        .unwrap_or_else(|| std::path::PathBuf::from("theme.toml"))
}

/// Дописывает секцию `[[color_rules]]` в существующий `config.toml`, сохраняя остальное.
fn merge_into_config(path: &std::path::Path, rules_toml: &str) -> std::io::Result<()> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut document: toml::Value = if existing.trim().is_empty() {
        toml::Value::Table(toml::Table::new())
    } else {
        match toml::from_str(&existing) {
            Ok(value) => value,
            // Битый конфиг переписываем целиком, чтобы правила не потерялись.
            Err(_) => toml::Value::Table(toml::Table::new()),
        }
    };
    let rules_document: toml::Value = toml::from_str(rules_toml).unwrap_or(toml::Value::Table(
        toml::Table::new(),
    ));
    if let (toml::Value::Table(document), toml::Value::Table(rules)) =
        (&mut document, rules_document)
    {
        for (key, value) in rules {
            document.insert(key, value);
        }
    }
    let encoded = toml::to_string_pretty(&document).map_err(std::io::Error::other)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, encoded)
}

/// UI-состояние мультипанели; живёт рядом с остальными полями `ImageViewerApp`.
pub struct WorkspaceUiState {
    /// Дерево панелей (BSP).
    pub layout: PaneNode,
    /// Активный пресет сетки, если он выбран из тулбара.
    pub preset: GridPreset,
    /// Сторона пользовательской сетки в редакторе.
    pub grid_columns: usize,
    pub grid_rows: usize,
    /// «Магнитная» сетка: границы прилипают к ровным долям.
    pub snap_enabled: bool,
    /// Имя пресета, ожидающего подтверждения удаления.
    pub pending_delete: Option<String>,
    /// Кэш имён сохранённых пресетов: диск читается только при изменениях.
    pub preset_names: Vec<String>,
    /// Пружины границ и размеров.
    pub springs: SpringPool,
    /// Нативный менеджер тем.
    pub theme: ThemeManager,
    /// Скомпилированные правила раскраски.
    pub color_rules: CompiledColorRules,
    /// Исходные правила для редактора в настройках.
    pub rule_source: Vec<ColorRule>,
    /// Снапшоты неактивных панелей.
    pub panels: BTreeMap<u32, crate::app::dual_panel::PanelSnapshot>,
    /// Активная панель.
    pub active_pane: u32,
    /// Синхронная навигация между панелями.
    pub sync: mtt_workspace_ui::SyncNavigation,
    /// Последняя сохранённая сессия — чтобы не писать файл каждый кадр.
    pub last_session: Option<SessionState>,
    /// Включён ли режим Quadro-View.
    pub enabled: bool,
    /// Имя пространства, из которого пришли панели.
    pub workspace_name: Option<String>,
    /// Поле ввода имени при сохранении пространства.
    pub name_input: String,
    /// Путь активной панели (активной держит app, но сессии нужен и он).
    pub active_path: String,
    /// Выбранное правило во вкладке «Цвета и фильтры».
    pub color_rule_selection: usize,
    store: WorkspaceStore,
    persist: Option<PersistWorker>,
}

impl Default for WorkspaceUiState {
    /// Раскладка 1x1, тема Windows 11 Light, анимации включены.
    fn default() -> Self {
        Self::new(WorkspaceStore::default())
    }
}

impl WorkspaceUiState {
    pub fn new(store: WorkspaceStore) -> Self {
        let config_path = store.root().join("config.toml");
        let persist = PersistWorker::spawn(store.clone(), config_path);
        Self {
            layout: GridPreset::OneByOne.build(),
            preset: GridPreset::OneByOne,
            grid_columns: 2,
            grid_rows: 2,
            snap_enabled: true,
            pending_delete: None,
            preset_names: Vec::new(),
            springs: SpringPool::new(),
            theme: ThemeManager::new(),
            color_rules: CompiledColorRules::default(),
            rule_source: Vec::new(),
            panels: BTreeMap::new(),
            active_pane: 0,
            sync: mtt_workspace_ui::SyncNavigation::new(false),
            last_session: None,
            enabled: false,
            workspace_name: None,
            name_input: String::new(),
            active_path: String::new(),
            color_rule_selection: 0,
            store,
            persist,
        }
    }

    pub fn store(&self) -> &WorkspaceStore {
        &self.store
    }

    /// Шагает пружины реальным `dt` кадра.
    pub fn step_springs(&mut self, dt: f32) {
        self.springs.step_all(dt);
    }

    /// Синхронизирует глобальные настройки движения с пулом пружин.
    pub fn apply_motion(&mut self, animations_enabled: bool, speed: f32) {
        self.springs.set_enabled(animations_enabled);
        self.springs.set_speed(speed);
    }

    /// Переключает пресет: дерево пересобирается, лишние снапшоты удаляются.
    pub fn apply_preset(&mut self, preset: GridPreset) {
        self.preset = preset;
        self.apply_grid(preset.build());
    }

    /// Ставит готовое дерево и подчищает состояние панелей под него.
    pub fn apply_grid(&mut self, layout: mtt_workspace_ui::PaneNode) {
        self.layout = layout;
        let ids = self.layout.pane_ids();
        self.prune_panels(&ids);
        if !ids.contains(&self.active_pane) {
            self.active_pane = ids.first().copied().unwrap_or(0);
        }
        self.springs.retain(|key| ids.iter().any(|id| u64::from(*id) == key));
        // Пресет — это одна общая сетка, поэтому синхронизация охватывает все панели.
        if self.sync.enabled {
            self.sync.sync_all(&ids);
        }
    }

    /// Применяет сетку `columns x rows` из редактора пользовательских пресетов.
    pub fn apply_custom_grid(
        &mut self,
        columns: usize,
        rows: usize,
    ) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        let Some(layout) = mtt_workspace_ui::build_custom_grid(columns, rows) else {
            return Err(mtt_workspace_ui::WorkspaceError::TooManyPanes(
                columns.saturating_mul(rows),
            ));
        };
        self.preset = GridPreset::matching(columns, rows).unwrap_or(GridPreset::OneByOne);
        self.grid_columns = columns;
        self.grid_rows = rows;
        self.apply_grid(layout);
        Ok(())
    }

    /// Включает и выключает синхронную навигацию, сразу собирая группу панелей.
    pub fn set_sync_enabled(&mut self, enabled: bool) {
        self.sync.enabled = enabled;
        if enabled {
            let ids = self.layout.pane_ids();
            self.sync.sync_all(&ids);
        } else {
            self.sync.clear();
        }
    }

    /// Закрывает панель и чистит связанные снапшоты и группы.
    pub fn close_pane(&mut self, pane_id: u32) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        self.layout.close_leaf(pane_id)?;
        self.panels.remove(&pane_id);
        self.sync.leave(pane_id);
        self.springs.retain(|key| key != u64::from(pane_id));
        let ids = self.layout.pane_ids();
        if !ids.contains(&self.active_pane) {
            self.active_pane = ids.first().copied().unwrap_or(0);
        }
        Ok(())
    }

    /// Делит панель, подбирая свободный id.
    pub fn split_pane(
        &mut self,
        pane_id: u32,
        direction: mtt_workspace_ui::SplitDirection,
    ) -> Result<u32, mtt_workspace_ui::WorkspaceError> {
        let new_id = self.next_pane_id();
        self.layout.split_leaf(pane_id, direction, new_id, 0.5)?;
        Ok(new_id)
    }

    /// Наименьший свободный идентификатор панели.
    pub fn next_pane_id(&self) -> u32 {
        let ids = self.layout.pane_ids();
        let mut candidate = 0;
        while ids.contains(&candidate) {
            candidate += 1;
        }
        candidate
    }

    fn prune_panels(&mut self, ids: &[u32]) {
        self.panels.retain(|id, _| ids.contains(id));
        self.sync.retain_existing(ids);
    }

    /// Снапшот панели, создаваемый лениво при первой отрисовке.
    pub fn panel_mut(&mut self, pane_id: u32) -> &mut crate::app::dual_panel::PanelSnapshot {
        self.panels
            .entry(pane_id)
            .or_insert_with(|| crate::app::dual_panel::PanelSnapshot::blank_for_pane(pane_id))
    }

    /// Текущая сессия для `session.toml`.
    pub fn session(&self) -> SessionState {
        let mut session = SessionState {
            active_pane: self.active_pane,
            workspace_name: self.workspace_name.clone(),
            sync: self.sync.clone(),
            ..SessionState::default()
        };
        for (pane_id, panel) in &self.panels {
            session.set_pane_path(*pane_id, panel.path.clone());
        }
        if !self.active_path.is_empty() {
            session.set_pane_path(self.active_pane, self.active_path.clone());
        }
        session
    }

    /// Ставит сохранение сессии в фоновую очередь, если что-то изменилось.
    pub fn persist_session(&mut self) {
        let session = self.session();
        if self.last_session.as_ref() == Some(&session) {
            return;
        }
        if let Some(worker) = &self.persist {
            worker.submit(PersistJob::Session(session.clone()));
        }
        self.last_session = Some(session);
    }

    /// Сохраняет текущее дерево как именованное рабочее пространство.
    ///
    /// Пишет синхронно: пользователь ждёт файл сразу (проверка имени, загрузка),
    /// а сам файл крошечный — кадр это не задерживает.
    pub fn save_workspace(&mut self, name: &str) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        let layout = WorkspaceLayout::new(name, self.layout.clone())?;
        self.store.save(&layout)?;
        self.workspace_name = Some(name.to_string());
        Ok(())
    }

    /// Удаляет пресет и сбрасывает ссылку на него, если он был активным.
    pub fn delete_preset(&mut self, name: &str) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        self.store.delete(name)?;
        if self.workspace_name.as_deref() == Some(name) {
            self.workspace_name = None;
        }
        Ok(())
    }

    /// Загружает рабочее пространство по имени.
    pub fn load_workspace(&mut self, name: &str) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        let layout = self.store.load(name)?;
        self.layout = layout.root;
        let ids = self.layout.pane_ids();
        self.prune_panels(&ids);
        if !ids.contains(&self.active_pane) {
            self.active_pane = ids.first().copied().unwrap_or(0);
        }
        if let Some((columns, rows)) = mtt_workspace_ui::grid_dimensions(&self.layout) {
            self.grid_columns = columns;
            self.grid_rows = rows;
            self.preset = GridPreset::matching(columns, rows).unwrap_or(self.preset);
        }
        if self.sync.enabled {
            self.sync.sync_all(&ids);
        }
        self.workspace_name = Some(name.to_string());
        Ok(())
    }

    pub fn delete_workspace(&self, name: &str) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        self.store.delete(name)
    }

    /// `true`, если пространство с таким именем уже сохранено.
    pub fn workspace_exists(&self, name: &str) -> bool {
        let file = format!("{}.toml", mtt_workspace_ui::sanitize_name(name));
        self.store.workspaces_dir().join(file).is_file()
    }

    pub fn list_workspaces(&self) -> Vec<String> {
        self.store.list().unwrap_or_default()
    }

    /// Заменяет правила и пересобирает движок раскраски.
    pub fn set_color_rules(
        &mut self,
        rules: Vec<ColorRule>,
    ) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        let compiled = CompiledColorRules::from_rules(&rules)?;
        self.color_rules = compiled;
        self.rule_source = rules.clone();
        if let Some(worker) = &self.persist {
            worker.submit(PersistJob::ColorRules(rules));
        }
        Ok(())
    }

    /// Восстанавливает сессию из профиля при старте.
    pub fn restore(&mut self) {
        if let Ok(Some(session)) = self.store.load_session() {
            self.active_pane = session.active_pane;
            self.sync = session.sync.clone();
            self.workspace_name = session.workspace_name.clone();
            if let Some(name) = &session.workspace_name {
                if let Ok(layout) = self.store.load(name) {
                    self.layout = layout.root;
                    if let Some((columns, rows)) = mtt_workspace_ui::grid_dimensions(&self.layout) {
                        self.grid_columns = columns;
                        self.grid_rows = rows;
                        self.preset = GridPreset::matching(columns, rows).unwrap_or(self.preset);
                    }
                }
            }
            let ids = self.layout.pane_ids();
            if !ids.contains(&self.active_pane) {
                self.active_pane = ids.first().copied().unwrap_or(0);
            }
            if self.sync.enabled {
                self.sync.sync_all(&ids);
            }
            if let Some(panel) = self.panels.get_mut(&self.active_pane) {
                let active = self.active_pane;
                if let Some(path) = session.pane_path(active) {
                    panel.path = path.to_string();
                }
            }
            self.last_session = Some(session);
            self.refresh_preset_names();
        }
    }

    /// Панель, которой принадлежит поколение загрузки, если она не активна.
    pub fn pane_for_generation(&self, generation: usize) -> Option<u32> {
        if !self.enabled {
            return None;
        }
        self.panels
            .iter()
            .find(|(id, panel)| **id != self.active_pane && panel.generation == generation)
            .map(|(id, _)| *id)
    }

    /// Все видимые поколения: активная панель плюс все снапшоты `Quadro-View`.
    pub fn visible_generations(&self, active_generation: usize) -> Vec<usize> {
        let mut generations = Vec::with_capacity(self.panels.len() + 1);
        generations.push(active_generation);
        if self.enabled {
            generations.extend(self.panels.values().map(|panel| panel.generation));
        }
        generations.sort_unstable();
        generations.dedup();
        generations
    }

    /// Имена сохранённых рабочих пространств для тулбара.
    pub fn workspace_names(&self) -> Vec<String> {
        self.list_workspaces()
    }

    /// Обновляет кэш имён пресетов, если набор на диске изменился.
    pub fn refresh_preset_names(&mut self) {
        let names = self.list_workspaces();
        self.preset_names = names;
    }

    /// Создаёт снапшот новой панели, наследуя путь от соседней.
    pub fn ensure_panel(&mut self, pane_id: u32, seed_path: &str) {
        if self.panels.contains_key(&pane_id) {
            return;
        }
        let mut panel = crate::app::dual_panel::PanelSnapshot::blank_for_pane(pane_id);
        panel.path = seed_path.to_string();
        panel.path_input = seed_path.to_string();
        panel.is_computer_view =
            seed_path == crate::domain::special_paths::COMPUTER_VIEW_ID;
        panel.is_recycle_bin_view =
            seed_path == crate::domain::special_paths::RECYCLE_BIN_VIEW_ID;
        panel.loaded_path.clear();
        panel.generation = crate::app::operations::folder_loading::allocate_folder_load_generation();
        panel.folder_load_generation = std::sync::Arc::new(
            std::sync::atomic::AtomicUsize::new(panel.generation),
        );
        self.panels.insert(pane_id, panel);
    }

    /// Путь панели: активная берёт его из app, остальные — из снапшота.
    pub fn pane_path_for(&self, pane_id: u32) -> Option<String> {
        if pane_id == self.active_pane {
            return None;
        }
        self.panels.get(&pane_id).map(|panel| panel.path.clone())
    }

    /// Запоминает путь активной панели, чтобы сессия не теряла навигацию.
    pub fn sync_session_path(&mut self, path: String) {
        self.active_path = path;
    }

    /// `true`, если панель ещё ни разу не загружала папку.
    pub fn is_pane_unloaded(&self, pane_id: u32) -> bool {
        self.panels
            .get(&pane_id)
            .is_some_and(|panel| panel.loaded_path.is_empty())
    }

    /// Читает `[[color_rules]]` из `config.toml` профиля при старте.
    pub fn load_color_rules(&mut self) {
        let path = self.store.root().join("config.toml");
        let source = match std::fs::read_to_string(&path) {
            Ok(source) => source,
            Err(_) => return,
        };
        let Ok(rules) = CompiledColorRules::from_toml(&source) else {
            log::warn!("[workspace] не удалось прочитать color_rules из config.toml");
            return;
        };
        match CompiledColorRules::from_rules(&rules) {
            Ok(compiled) => {
                self.color_rules = compiled;
                self.rule_source = rules;
            }
            Err(error) => log::warn!("[workspace] правила раскраски отклонены: {error}"),
        }
    }

    /// Файл активной темы в профиле.
    pub fn theme_path(&self) -> std::path::PathBuf {
        self.store.root().join("theme.toml")
    }

    /// Сохраняет активную тему в профиль (вызывать из фона).
    pub fn save_theme(&self) -> Result<(), mtt_workspace_ui::WorkspaceError> {
        let path = self.theme_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| mtt_workspace_ui::WorkspaceError::Io {
                path: parent.display().to_string(),
                source,
            })?;
        }
        self.theme.save(&path)
    }

    /// Ставит запись темы в фоновую очередь, не блокируя кадр.
    pub fn persist_theme(&self) {
        if let Some(worker) = &self.persist {
            worker.submit(PersistJob::Theme(Box::new(self.theme.active().clone())));
        }
    }

    /// Подхватывает сохранённую тему при старте.
    ///
    /// Возвращает `true`, если в профиле был файл темы: тогда старт применяет
    /// пресет к визуалу, а не только режим светлый/тёмный.
    pub fn restore_theme(&mut self) -> bool {
        let path = self.theme_path();
        if !path.exists() {
            return false;
        }
        if let Err(error) = self.theme.load(&path) {
            log::warn!("[workspace] тема не загрузилась: {error}");
            return false;
        }
        true
    }
}

/// Запускает `f` с состоянием конкретной панели, подменяя его местами с app.
///
/// Активная панель отдаётся напрямую, остальные — через `swap_with_app`,
/// поэтому лишних копий списка файлов не появляется.
pub fn with_pane<R>(
    app: &mut crate::app::state::ImageViewerApp,
    pane_id: u32,
    f: impl FnOnce(&mut crate::app::state::ImageViewerApp) -> R,
) -> R {
    if pane_id == app.workspace.active_pane {
        return f(app);
    }
    let mut snapshot = app
        .workspace
        .panels
        .remove(&pane_id)
        .unwrap_or_else(|| crate::app::dual_panel::PanelSnapshot::blank_for_pane(pane_id));
    snapshot.swap_with_app(app);
    let previous_context = app.in_inactive_panel_context;
    app.in_inactive_panel_context = true;
    let result = f(app);
    app.in_inactive_panel_context = previous_context;
    snapshot.swap_with_app(app);
    app.workspace.panels.insert(pane_id, snapshot);
    app.sync_thumbnail_generation_gate();
    result
}

/// Делает панель активной, сохраняя прежнее состояние в снапшот.
pub fn activate_pane(app: &mut crate::app::state::ImageViewerApp, pane_id: u32) {
    if pane_id == app.workspace.active_pane
        || !app.workspace.layout.pane_ids().contains(&pane_id)
    {
        return;
    }
    let mut next = app
        .workspace
        .panels
        .remove(&pane_id)
        .unwrap_or_else(|| crate::app::dual_panel::PanelSnapshot::blank_for_pane(pane_id));
    let mut previous =
        crate::app::dual_panel::PanelSnapshot::blank_for_pane(app.workspace.active_pane);
    previous.swap_with_app(app);
    next.swap_with_app(app);
    app.workspace.panels.insert(app.workspace.active_pane, previous);
    app.workspace.active_pane = pane_id;
    app.sync_thumbnail_generation_gate();
}

/// Включает и выключает `Quadro-View`, сохраняя текущую папку.
pub fn toggle_quadro(app: &mut crate::app::state::ImageViewerApp, enabled: bool) {
    if app.workspace.enabled == enabled {
        return;
    }
    if enabled {
        let path = app.navigation_state.current_path.clone();
        let active = app.workspace.active_pane;
        app.workspace.ensure_panel(active, &path);
        app.workspace.active_path = path.clone();
        app.dual_panel_disable();
        app.workspace.enabled = true;
        app.workspace.pending_delete = None;
        app.workspace.refresh_preset_names();
        app.workspace.persist_session();
        app.sync_thumbnail_generation_gate();
        app.notifications
            .info(rust_i18n::t!("workspace.enabled").to_string());
    } else {
        let path = app.navigation_state.current_path.clone();
        app.workspace.active_path = path.clone();
        app.workspace.enabled = false;
        app.workspace.pending_delete = None;
        app.workspace.persist_session();
        app.sync_thumbnail_generation_gate();
        app.notifications
            .info(rust_i18n::t!("workspace.disabled").to_string());
    }
}

/// Профиль пользователя: `%APPDATA%\MTTFileManager`, с кэшем на процесс.
pub fn profile_dir_cached() -> std::path::PathBuf {
    static CACHE: OnceLock<std::path::PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(mtt_workspace_ui::default_profile_dir)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mtt_workspace_ui::SplitDirection;

    fn state_in(dir: &std::path::Path) -> WorkspaceUiState {
        WorkspaceUiState::new(WorkspaceStore::new(dir))
    }

    #[test]
    fn default_state_is_a_single_pane_with_light_theme() {
        let dir = tempfile::tempdir().expect("temp dir");
        let state = state_in(dir.path());
        assert_eq!(state.layout.pane_count(), 1);
        assert_eq!(state.active_pane, 0);
        assert_eq!(state.theme.active().name, "Windows 11 Light");
        assert!(!state.enabled);
    }

    #[test]
    fn applying_a_preset_rebuilds_the_tree_and_keeps_the_active_pane_valid() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.apply_preset(GridPreset::TwoByTwo);
        assert_eq!(state.layout.pane_count(), 4);
        state.active_pane = 3;
        state.apply_preset(GridPreset::OneByTwo);
        assert_eq!(state.layout.pane_count(), 2);
        assert!(state.layout.pane_ids().contains(&state.active_pane));
    }

    #[test]
    fn splitting_and_closing_panels_updates_the_layout() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        let new_id = state
            .split_pane(0, SplitDirection::Horizontal)
            .expect("splitting a pane");
        assert_eq!(state.layout.pane_count(), 2);
        assert!(state.layout.pane_ids().contains(&new_id));
        state.close_pane(new_id).expect("closing the pane");
        assert_eq!(state.layout.pane_count(), 1);
    }

    #[test]
    fn motion_config_drives_the_spring_pool() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.apply_motion(false, 1.0);
        assert!(!state.springs.is_enabled());
        state.apply_motion(true, 2.5);
        assert!(state.springs.is_enabled());
        assert!((state.springs.speed() - 2.5).abs() < f32::EPSILON);
    }

    #[test]
    fn stepping_springs_tracks_the_frame_delta() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.springs.spring(1, 0.0).retarget(100.0);
        for _ in 0..240 {
            state.step_springs(1.0 / 240.0);
        }
        assert!(!state.springs.has_active_animations());
    }

    #[test]
    fn workspace_save_and_load_round_trips() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.apply_preset(GridPreset::ThreeByTwo);
        state.save_workspace("grid6").expect("saving");
        state.apply_preset(GridPreset::OneByOne);
        state.load_workspace("grid6").expect("loading");
        assert_eq!(state.layout.pane_count(), 6);
        assert_eq!(state.workspace_name.as_deref(), Some("grid6"));
    }

    #[test]
    fn color_rules_are_compiled_and_persisted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        let rules = vec![ColorRule {
            mask: Some("*.rs".to_string()),
            color: "#FF8800".to_string(),
            ..ColorRule::default()
        }];
        state.set_color_rules(rules.clone()).expect("compiling rules");
        assert_eq!(state.color_rules.len(), 1);
        assert_eq!(state.rule_source, rules);
    }

    #[test]
    fn invalid_color_rules_are_rejected_without_touching_state() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        let rules = vec![ColorRule {
            mask: Some("*.rs".to_string()),
            color: "orange".to_string(),
            ..ColorRule::default()
        }];
        assert!(state.set_color_rules(rules).is_err());
        assert!(state.color_rules.is_empty());
    }

    #[test]
    fn session_records_paths_of_every_panel() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.apply_preset(GridPreset::OneByTwo);
        state.panel_mut(0).path = "C:\\Windows".to_string();
        state.panel_mut(1).path = "D:\\Music".to_string();
        let session = state.session();
        assert_eq!(session.pane_path(0), Some("C:\\Windows"));
        assert_eq!(session.pane_path(1), Some("D:\\Music"));
        assert_eq!(session.active_pane, state.active_pane);
    }

    #[test]
    fn persist_session_writes_the_file_in_the_background() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.panel_mut(0).path = "C:\\Temp".to_string();
        state.persist_session();
        let store = WorkspaceStore::new(dir.path());
        let mut restored = None;
        for _ in 0..100 {
            if let Ok(Some(session)) = store.load_session() {
                restored = Some(session);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let session = restored.expect("session written by the worker");
        assert_eq!(session.pane_path(0), Some("C:\\Temp"));
        // Второй вызов с теми же данными не должен ничего писать.
        state.persist_session();
        assert_eq!(state.last_session, Some(session));
    }

    #[test]
    fn restore_reads_persisted_session_and_workspace() {
        let dir = tempfile::tempdir().expect("temp dir");
        {
            let mut state = state_in(dir.path());
            state.apply_preset(GridPreset::TwoByTwo);
            state.save_workspace("quadro").expect("saving workspace");
            state.panel_mut(2).path = "E:\\Data".to_string();
            state.active_pane = 2;
            // Дожидаемся фоновой записи обоих файлов.
            let store = WorkspaceStore::new(dir.path());
            for _ in 0..100 {
                let has_ws = state.list_workspaces().iter().any(|n| n == "quadro");
                let has_session = store.load_session().ok().flatten().is_some();
                if has_ws && has_session {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            state.persist_session();
            for _ in 0..100 {
                if store.load_session().ok().flatten().is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let mut restored = state_in(dir.path());
        restored.restore();
        assert_eq!(restored.layout.pane_count(), 4);
        assert_eq!(restored.active_pane, 2);
        assert_eq!(restored.workspace_name.as_deref(), Some("quadro"));
    }

    #[test]
    fn next_pane_id_fills_the_first_gap() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut state = state_in(dir.path());
        state.apply_preset(GridPreset::TwoByTwo);
        state.close_pane(1).expect("closing pane 1");
        assert_eq!(state.next_pane_id(), 1);
    }
}

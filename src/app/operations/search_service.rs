//! Включение и обновление службы поиска из UI — без блокировки потока.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::app::state::ImageViewerApp;
use crate::infrastructure::windows::search_service_install::{self, ServiceState};

/// Как часто перепроверять SCM: состояние меняется не мгновенно.
const STATE_TTL: Duration = Duration::from_secs(3);
/// Сколько держать «служба включена» на экране.
const OUTCOME_TTL: Duration = Duration::from_secs(20);

/// Ждёт ли приложение ответа elevated-хелпера.
#[derive(Default)]
pub struct SearchServiceState {
    pending: Option<Receiver<Result<(), String>>>,
    /// Последний результат и когда он пришёл.
    outcome: Option<(bool, Instant)>,
    /// Кэш «служба требует внимания», чтобы не опрашивать SCM каждый кадр.
    attention: Option<(bool, Instant)>,
}

impl ImageViewerApp {
    /// Служба не запущена или её exe старее поставляемого.
    pub fn search_service_needs_attention(&mut self) -> bool {
        if let Some((value, at)) = self.search_service.attention {
            if at.elapsed() < STATE_TTL {
                return value;
            }
        }
        let value = matches!(
            search_service_install::state(),
            ServiceState::Stopped | ServiceState::Unknown
        ) || search_service_install::update_needed();
        self.search_service.attention = Some((value, Instant::now()));
        value
    }

    pub fn search_service_busy(&self) -> bool {
        self.search_service.pending.is_some()
    }

    /// Последний исход: `Some(true)` — служба поднята.
    pub fn search_service_outcome(&self) -> Option<bool> {
        self.search_service
            .outcome
            .filter(|(_, at)| at.elapsed() < OUTCOME_TTL)
            .map(|(ok, _)| ok)
    }

    /// Запускает elevated-хелпер в фоне: UAC, замена exe, старт службы.
    pub fn start_search_service_update(&mut self) {
        if self.search_service.pending.is_some() {
            return;
        }
        let ctx = self.ui_ctx.clone();
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("search-service-update".into())
            .spawn(move || {
                let result = search_service_install::request_update();
                let _ = sender.send(result);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.search_service.pending = Some(receiver);
            self.search_service.outcome = None;
        } else {
            self.search_service.outcome = Some((false, Instant::now()));
        }
        // Следующая проверка — сразу после завершения хелпера.
        self.search_service.attention = None;
    }

    pub(super) fn poll_search_service_update(&mut self) {
        let Some(pending) = self.search_service.pending.as_ref() else {
            return;
        };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("helper did not finish".to_string()),
        };
        self.search_service.pending = None;
        self.search_service.attention = None;
        self.search_service.outcome = Some((result.is_ok(), Instant::now()));
        if let Err(error) = result {
            log::warn!("[SEARCH-SERVICE] update failed: {error}");
        }
    }
}

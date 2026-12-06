use crate::infrastructure::windows::OwnedHandle;
use notify::{RecommendedWatcher, Watcher};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Instant;

#[derive(Default)]
struct Registry {
    suspended: HashSet<char>,
    controls: HashMap<char, Vec<Weak<Control>>>,
    epochs: HashMap<char, u64>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

pub(super) struct NativeState {
    pub watcher: Option<RecommendedWatcher>,
    pub paths: HashSet<PathBuf>,
    /// Stop in progress: the background closer reports back here.
    pending: Option<crossbeam_channel::Receiver<()>>,
}

impl NativeState {
    pub fn new(watcher: RecommendedWatcher) -> Self {
        Self {
            watcher: Some(watcher),
            paths: HashSet::new(),
            pending: None,
        }
    }

    /// Releases every watched directory handle before `deadline`.
    ///
    /// `Watcher::unwatch` returns only after the volume's in-flight
    /// `ReadDirectoryChangesW` completion has been reaped and the directory
    /// handle closed, which is exactly what the PnP query-remove grant
    /// requires. Dropping the watcher alone would return before the internal
    /// server thread reaches `CloseHandle`, so the unwatch loop runs on a
    /// helper thread and the caller only waits up to `deadline`.
    fn stop(&mut self, deadline: Instant) -> bool {
        if let Some(receiver) = self.pending.take() {
            let finished = receiver.recv_deadline(deadline).is_ok();
            if !finished {
                self.pending = Some(receiver);
            }
            return finished;
        }

        let Some(mut watcher) = self.watcher.take() else {
            return true;
        };
        let paths: Vec<PathBuf> = self.paths.drain().collect();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let spawned = std::thread::Builder::new()
            .name("mtt-watcher-stop".to_string())
            .spawn(move || {
                for path in &paths {
                    if let Err(error) = watcher.unwatch(path) {
                        log::debug!(
                            "[WATCHER] unwatch '{}' during stop failed: {error}",
                            path.display()
                        );
                    }
                }
                drop(watcher);
                let _ = tx.send(());
            });

        match spawned {
            Ok(_) => {
                let finished = rx.recv_deadline(deadline).is_ok();
                if !finished {
                    self.pending = Some(rx);
                    log::warn!(
                        "[WATCHER] stop deadline exceeded; directory handles may still be open"
                    );
                }
                finished
            }
            Err(error) => {
                log::error!("[WATCHER] failed to spawn stop worker: {error}");
                false
            }
        }
    }
}

pub(super) struct Control {
    pub native: Mutex<NativeState>,
    pub monitor: Mutex<Option<OwnedHandle>>,
}

impl Control {
    pub fn stop(&self, deadline: Instant) -> bool {
        let Some(mut native) = self.native.try_lock_until(deadline) else {
            return false;
        };
        self.monitor.lock().take();
        native.stop(deadline)
    }
    pub fn is_closed(&self) -> bool {
        self.native.lock().watcher.is_none()
    }
}

pub(super) fn register(letter: char, control: &Arc<Control>) {
    let mut registry = registry().lock();
    let controls = registry.controls.entry(letter).or_default();
    controls.retain(|entry| entry.strong_count() > 0);
    controls.push(Arc::downgrade(control));
}

pub(crate) fn is_suspended(letter: char) -> bool {
    registry()
        .lock()
        .suspended
        .contains(&letter.to_ascii_uppercase())
}

pub(super) fn suspend(letter: char, deadline: Instant) -> bool {
    let controls = {
        let mut registry = registry().lock();
        registry.suspended.insert(letter);
        registry
            .controls
            .get(&letter)
            .into_iter()
            .flatten()
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>()
    };
    let mut released = true;
    for control in controls {
        released &= control.stop(deadline);
    }
    released
}

pub(super) fn resume(letter: char) {
    registry().lock().suspended.remove(&letter);
}

pub(super) fn epoch(letter: char) -> u64 {
    *registry().lock().epochs.get(&letter).unwrap_or(&0)
}

pub(super) fn arrived(letter: char) {
    let mut registry = registry().lock();
    if registry.suspended.remove(&letter) {
        *registry.epochs.entry(letter).or_default() += 1;
    }
}

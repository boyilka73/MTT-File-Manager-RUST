//! `Vim / text buffer` batch rename.
//!
//! The selected names are written to `%TEMP%\mtt_rename_<uuid>.txt`, the
//! configured editor opens that file, and the result is validated through
//! `mtt_config_vim::bulk_rename` before anything is moved on disk.
//!
//! The editor runs on a background thread and reports back through a channel,
//! so the render loop never waits for a process exit.

use crate::app::batch_rename::BatchRenameState;
use crate::app::ImageViewerApp;
use mtt_config_vim::bulk_rename::buffer_file_name;

/// Outcome of one editor session.
#[derive(Debug)]
pub enum EditorOutcome {
    /// Names parsed from the buffer.
    Names(Vec<String>),
    /// The buffer could not be read or parsed.
    Failed(String),
}

impl ImageViewerApp {
    /// Writes the buffer and launches the configured editor in the background.
    ///
    /// Returns immediately; [`Self::poll_buffer_editor`] collects the result.
    pub fn start_buffer_rename(&mut self) {
        let Some(state) = self.batch_rename_state.as_mut() else {
            return;
        };
        if state.buffer.running {
            return;
        }

        let Some(dir) = tempfile::Builder::new()
            .prefix("mtt_rename_")
            .suffix(".txt")
            .tempdir()
            .ok()
            .map(|dir| dir.keep())
        else {
            self.notifications.push(
                crate::application::notification::AppNotification::error(
                    "Could not create the rename buffer in %TEMP%",
                ),
            );
            return;
        };

        let path = dir.join(buffer_file_name());
        let text = mtt_config_vim::bulk_rename::render_buffer(&state.sources);
        if let Err(error) = std::fs::write(&path, text) {
            self.notifications.push(
                crate::application::notification::AppNotification::error(format!(
                    "Could not write the rename buffer: {error}"
                )),
            );
            return;
        }

        let command = self.app_config.editor.command.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        let spawn_path = path.clone();
        let spawned = std::thread::Builder::new()
            .name("mtt-rename-editor".to_owned())
            .spawn(move || {
                let outcome = run_editor(&command, &spawn_path);
                // The receiver may already be gone if the modal was closed.
                let _ = sender.send(outcome);
            });

        if let Err(error) = spawned {
            self.notifications.push(
                crate::application::notification::AppNotification::error(format!(
                    "Could not start the editor: {error}"
                )),
            );
            return;
        }

        state.buffer.path = Some(path);
        state.buffer.running = true;
        state.buffer.errors.clear();
        self.buffer_editor_receiver = Some(receiver);
    }

    /// Non-blocking poll of the running editor. Returns `true` when the buffer
    /// changed and the modal should repaint.
    pub fn poll_buffer_editor(&mut self) -> bool {
        let Some(receiver) = self.buffer_editor_receiver.as_ref() else {
            return false;
        };
        let Ok(outcome) = receiver.try_recv() else {
            return false;
        };
        self.buffer_editor_receiver = None;

        let Some(state) = self.batch_rename_state.as_mut() else {
            return true;
        };
        state.buffer.running = false;

        match outcome {
            EditorOutcome::Names(names) => {
                let plan = mtt_config_vim::bulk_rename::plan(&state.sources, &names);
                state.buffer.errors = plan.errors.clone();
                state.buffer.names = names;
                if plan.is_valid() {
                    self.notifications.push(
                        crate::application::notification::AppNotification::success(format!(
                            "{} name(s) read from the buffer",
                            plan.steps.len()
                        )),
                    );
                }
            }
            EditorOutcome::Failed(message) => {
                state.buffer.errors = vec![message.clone()];
                self.notifications.push(
                    crate::application::notification::AppNotification::error(message),
                );
            }
        }
        true
    }

    /// Applies the buffer names through the cycle-safe planner.
    pub(crate) fn apply_buffer_rename(&mut self, state: BatchRenameState) {
        let names = state.buffer.names.clone();
        if names.len() != state.sources.len() {
            self.notifications.push(
                crate::application::notification::AppNotification::warning(
                    "Read the buffer back before applying the rename",
                ),
            );
            self.batch_rename_state = Some(state);
            return;
        }

        let plan = mtt_config_vim::bulk_rename::plan(&state.sources, &names);
        if !plan.is_valid() {
            self.notifications.push(
                crate::application::notification::AppNotification::error(format!(
                    "Rename rejected: {}",
                    plan.errors.join("; ")
                )),
            );
            let mut state = state;
            state.buffer.errors = plan.errors;
            self.batch_rename_state = Some(state);
            return;
        }

        let total = plan.steps.len();
        let (sender, receiver) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("mtt-rename-apply".to_owned())
            .spawn(move || {
                let result = mtt_config_vim::bulk_rename::apply_sync(&plan);
                let _ = sender.send(result);
            });

        match spawned {
            Ok(_) => {
                self.buffer_rename_receiver = Some(receiver);
                self.notifications.push(
                    crate::application::notification::AppNotification::info(format!(
                        "Renaming {total} item(s)…"
                    )),
                );
            }
            Err(error) => {
                self.notifications.push(
                    crate::application::notification::AppNotification::error(format!(
                        "Could not start the rename: {error}"
                    )),
                );
                self.batch_rename_state = Some(state);
            }
        }
    }

    /// Collects the result of [`Self::apply_buffer_rename`].
    pub fn poll_buffer_apply(&mut self) {
        let Some(receiver) = self.buffer_rename_receiver.as_ref() else {
            return;
        };
        let Ok(result) = receiver.try_recv() else {
            return;
        };
        self.buffer_rename_receiver = None;

        match result {
            Ok(count) => {
                self.notifications.push(
                    crate::application::notification::AppNotification::success(format!(
                        "Renamed {count} item(s)"
                    )),
                );
                self.refresh_after_batch_rename();
            }
            Err(error) => {
                self.notifications.push(
                    crate::application::notification::AppNotification::error(format!(
                        "Rename failed: {error}"
                    )),
                );
            }
        }
    }

    /// Re-reads the current folder after the files were renamed.
    fn refresh_after_batch_rename(&mut self) {
        let path = self.navigation_state.current_path.clone();
        self.navigate_to(&path);
    }
}

/// Runs the editor synchronously (inside the worker thread) and reads the file.
fn run_editor(command: &str, path: &std::path::Path) -> EditorOutcome {
    let mut parts = command.split_whitespace();
    let Some(program) = parts.next() else {
        return EditorOutcome::Failed("editor.command is empty".to_owned());
    };

    let status = std::process::Command::new(program)
        .args(parts)
        .arg(path)
        .status();

    match status {
        Ok(status) if !status.success() => {
            return EditorOutcome::Failed(format!("the editor exited with {status}"));
        }
        Ok(_) => {}
        Err(error) => {
            return EditorOutcome::Failed(format!("cannot start `{command}`: {error}"));
        }
    }

    match std::fs::read_to_string(path) {
        Ok(text) => match mtt_config_vim::bulk_rename::parse_buffer(&text) {
            Ok(names) => EditorOutcome::Names(names),
            Err(error) => EditorOutcome::Failed(error.to_string()),
        },
        Err(error) => EditorOutcome::Failed(format!("cannot read the buffer: {error}")),
    }
}

/// Buffer path used by the tests.
#[cfg(test)]
fn buffer_path_for_test() -> std::path::PathBuf {
    std::path::PathBuf::from("mtt_rename_test.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_editor_is_reported() {
        let outcome = run_editor("definitely-not-an-editor-xyz", std::path::Path::new("x.txt"));
        assert!(matches!(outcome, EditorOutcome::Failed(_)));
    }

    #[test]
    fn an_empty_command_is_reported() {
        let outcome = run_editor("   ", std::path::Path::new("x.txt"));
        assert!(matches!(outcome, EditorOutcome::Failed(_)));
    }

    #[test]
    fn test_path_helper_is_available() {
        assert!(buffer_path_for_test().ends_with("mtt_rename_test.txt"));
    }
}

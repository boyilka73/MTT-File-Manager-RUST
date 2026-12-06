//! Vim modal input adapter for the file-list UI.
//!
//! `mtt-config-vim` knows nothing about `egui` or `ImageViewerApp`: it maps keys
//! to [`VimAction`] values. This module is the thin bridge that translates raw
//! `egui` events into [`VimInput`], runs the actions against the application and
//! renders the command line.
//!
//! Keys are only captured while no text input owns the keyboard, so the address
//! bar, the search box and modal dialogs keep behaving exactly as before.

use crate::app::state::ImageViewerApp;
use eframe::egui;
use mtt_config_vim::{Direction, ExCommand, VimAction, VimInput, VimMode};

/// State the host owns on behalf of the modal engine.
#[derive(Default)]
pub struct VimUiState {
    pub machine: Option<mtt_config_vim::VimStateMachine>,
    /// Last message shown in the status strip (`:command` feedback).
    pub status: Option<String>,
}

impl VimUiState {
    fn ensure(&mut self) -> &mut mtt_config_vim::VimStateMachine {
        self.machine
            .get_or_insert_with(mtt_config_vim::VimStateMachine::new)
    }
}

/// `true` when the engine currently wants raw characters (after `:` or `/`).
pub fn is_capturing_text(state: &VimUiState) -> bool {
    state
        .machine
        .as_ref()
        .is_some_and(|machine| machine.is_enabled() && machine.is_capturing_text())
}

/// Converts an `egui` key press into a [`VimInput`].
///
/// In egui 0.35 the character itself arrives as a separate [`egui::Event::Text`],
/// so `key` only carries the non-printing keys here.
pub fn translate_key(key: egui::Key) -> Option<VimInput> {
    match key {
        egui::Key::Enter => Some(VimInput::Enter),
        egui::Key::Escape => Some(VimInput::Escape),
        egui::Key::Backspace => Some(VimInput::Backspace),
        egui::Key::ArrowUp => Some(VimInput::Up),
        egui::Key::ArrowDown => Some(VimInput::Down),
        egui::Key::ArrowLeft => Some(VimInput::Left),
        egui::Key::ArrowRight => Some(VimInput::Right),
        _ => None,
    }
}

/// Drains key events from egui and executes the resulting actions.
///
/// Returns `true` when at least one key was consumed, which suppresses the
/// built-in type-ahead search for that frame.
pub fn handle(app: &mut ImageViewerApp, ctx: &egui::Context, text_input_active: bool) -> bool {
    if !app.vim_enabled || text_input_active {
        return false;
    }
    if !ctx.input(|input| input.viewport().focused.unwrap_or(false)) {
        return false;
    }

    let mut events: Vec<VimInput> = Vec::new();
    ctx.input_mut(|input| {
        // `Event::Text` carries the typed character; it is consumed only when a
        // plain (modifier-free) key actually produced it.
        let mut pending_text: Vec<String> = Vec::new();
        input.events.retain(|event| {
            match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // `Ctrl`/`Alt` combinations belong to application shortcuts.
                    if modifiers.ctrl || modifiers.alt || modifiers.command {
                        pending_text.clear();
                        return true;
                    }
                    match translate_key(*key) {
                        Some(translated) => {
                            events.push(translated);
                            true
                        }
                        // A printable key: the matching `Text` event follows.
                        None => true,
                    }
                }
                egui::Event::Text(text) => {
                    if text.is_empty() {
                        return true;
                    }
                    pending_text.push(text.clone());
                    true
                }
                _ => true,
            }
        });
        // Text events are ignored while a real input widget owns the keyboard,
        // which `text_input_active` already covers, so they are safe to take.
        for text in pending_text {
            if let Some(ch) = text.chars().next() {
                events.push(VimInput::Char(ch));
            }
        }
    });

    if events.is_empty() {
        return false;
    }

    let now = std::time::Instant::now();
    for event in events {
        let action = app.vim_ui.ensure().handle_at(event, now);
        if let Some(action) = action {
            apply_action(app, action);
        }
    }
    // Sequences expire on their own; a repaint keeps the timeout accurate.
    ctx.request_repaint_after(mtt_config_vim::vim::SEQUENCE_TIMEOUT);
    true
}

/// Executes one action against the application state.
pub fn apply_action(app: &mut ImageViewerApp, action: VimAction) {
    match action {
        VimAction::Consumed => {}
        VimAction::MoveDown => move_selection(app, 1),
        VimAction::MoveUp => move_selection(app, -1),
        VimAction::MoveLeft | VimAction::ParentDir => {
            if app.can_go_up() {
                app.go_up_one_level();
            }
        }
        VimAction::MoveRight | VimAction::EnterDir => open_selected_entry(app),
        VimAction::GoToTop => select_index(app, 0),
        VimAction::GoToBottom => {
            let last = app.items.len().saturating_sub(1);
            select_index(app, last);
        }
        VimAction::YankSelected | VimAction::YankLine => copy_selection_paths(app),
        VimAction::DeleteLine | VimAction::DeleteToTrash => {
            let index = app.selected_item;
            app.delete_with_shell_for_idx(index);
        }
        VimAction::BeginChangeInnerWord | VimAction::ChangeInnerWord => begin_rename(app),
        VimAction::FocusPane(direction) => focus_pane(app, direction),
        VimAction::Command(line) => run_ex_command(app, &line),
        VimAction::Search(pattern) => {
            app.vim_ui.status = Some(format!("/{pattern}"));
        }
    }
}

fn move_selection(app: &mut ImageViewerApp, delta: i32) {
    let count = app.items.len();
    if count == 0 {
        return;
    }
    let next = crate::app::operations::navigation::keyboard::calculate_new_index(
        app.selected_item,
        delta,
        count,
    );
    select_index(app, next);
}

fn select_index(app: &mut ImageViewerApp, index: usize) {
    let Some(item) = app.items.get(index).cloned() else {
        return;
    };
    app.select_item_by_path(&item.path);
}

fn open_selected_entry(app: &mut ImageViewerApp) {
    let Some(selected) = app.selected_file.clone() else {
        return;
    };
    if selected.is_dir {
        let target = selected.path.to_string_lossy().into_owned();
        app.activate_location(&target);
    } else {
        app.open_with_shell_guarded(&selected.path);
    }
}

fn copy_selection_paths(app: &mut ImageViewerApp) {
    let paths = app.vim_target_paths();
    if paths.is_empty() {
        return;
    }
    match crate::application::file_operations::copy_paths_as_text_to_clipboard(
        &paths,
        crate::application::file_operations::PathTextFormat {
            quotes: false,
            forward_slashes: false,
        },
    ) {
        Ok(()) => {
            app.notifications.push(
                crate::application::notification::AppNotification::success(format!(
                    "{} path(s) copied",
                    paths.len()
                )),
            );
        }
        Err(error) => {
            app.notifications.push(
                crate::application::notification::AppNotification::error(format!(
                    "copy failed: {error}"
                )),
            );
        }
    }
}

fn begin_rename(app: &mut ImageViewerApp) {
    if let Some(index) = app.selected_item {
        let _ = app.begin_rename_item(index);
    }
}

fn focus_pane(app: &mut ImageViewerApp, direction: Direction) {
    match direction {
        // The fork ships a two-pane split today; horizontal asks toggle it.
        Direction::Left | Direction::Right => {
            if app.dual_panel_enabled {
                app.dual_panel_switch_active();
            } else {
                app.dual_panel_toggle();
            }
        }
        Direction::Up | Direction::Down => {
            app.vim_ui.status = Some(format!("no pane {direction:?}"));
        }
    }
}

fn run_ex_command(app: &mut ImageViewerApp, line: &str) {
    match ExCommand::parse(line) {
        ExCommand::PluginStudio => {
            app.vim_ui.status = Some(":plugin studio — Plugin Studio lands in Stage 4".to_owned());
        }
        ExCommand::PluginReload(plugin) if plugin.is_empty() => {
            app.vim_ui.status = Some(":plugin reload needs a plugin id".to_owned());
        }
        ExCommand::PluginReload(plugin) => {
            app.vim_ui.status = Some(format!(":plugin reload {plugin} — available in Stage 4"));
        }
        ExCommand::PluginOpenDir => {
            let plugins = mtt_config_vim::profile_dir().join("plugins");
            let target = plugins.to_string_lossy().into_owned();
            app.activate_location(&target);
        }
        ExCommand::Quit => {
            app.vim_ui.status = Some(":q closes the window from the title bar".to_owned());
        }
        ExCommand::Write => {
            app.vim_ui.status = Some(":w — settings are saved from the Settings window".to_owned());
        }
        ExCommand::Unknown(command) => {
            app.vim_ui.status = Some(format!("unknown command: {command}"));
        }
    }
}

/// Renders the command/search line and the transient status message.
pub fn render_overlay(app: &mut ImageViewerApp, ctx: &egui::Context) {
    let Some(machine) = app.vim_ui.machine.as_ref() else {
        return;
    };
    if !machine.is_enabled() {
        return;
    }

    let line = match machine.mode() {
        VimMode::Command => format!(":{}", machine.line()),
        VimMode::Search => format!("/{}", machine.line()),
        VimMode::Visual => "-- VISUAL --".to_owned(),
        VimMode::Normal => String::new(),
    };

    let status = app.vim_ui.status.clone();
    if line.is_empty() && status.is_none() {
        return;
    }

    let screen = ctx.viewport_rect();
    egui::Area::new(egui::Id::new("mtt_vim_overlay"))
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(12.0, -12.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let frame = egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(8, 4))
                .corner_radius(6.0)
                .fill(egui::Color32::from_black_alpha(190));
            frame.show(ui, |ui| {
                ui.set_max_width(screen.width() * 0.6);
                if !line.is_empty() {
                    ui.label(
                        egui::RichText::new(line)
                            .monospace()
                            .color(egui::Color32::from_rgb(235, 235, 235)),
                    );
                }
                if let Some(status) = status {
                    ui.label(
                        egui::RichText::new(status)
                            .small()
                            .color(egui::Color32::from_rgb(170, 200, 255)),
                    );
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_navigation_keys() {
        assert_eq!(translate_key(egui::Key::ArrowDown), Some(VimInput::Down));
        assert_eq!(translate_key(egui::Key::Enter), Some(VimInput::Enter));
        assert_eq!(translate_key(egui::Key::Escape), Some(VimInput::Escape));
        assert_eq!(translate_key(egui::Key::Backspace), Some(VimInput::Backspace));
    }

    #[test]
    fn printable_keys_are_left_to_the_text_event() {
        // egui 0.35 delivers the character through `Event::Text`.
        assert_eq!(translate_key(egui::Key::J), None);
        assert_eq!(translate_key(egui::Key::F5), None);
    }
}

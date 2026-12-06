//! Modal (Vim) input state machine.
//!
//! The UI owns no Vim knowledge: it converts raw key presses into
//! [`VimInput`] and renders the [`VimAction`] values that come back. This keeps
//! the transition table testable without an `egui` context.

use std::time::{Duration, Instant};

/// How long a partially typed sequence (`g`, `d`, `c`, …) stays pending.
pub const SEQUENCE_TIMEOUT: Duration = Duration::from_millis(500);

/// Current modal mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VimMode {
    Normal,
    Visual,
    Command,
    Search,
}

/// Which pane a `FocusPane` action refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

/// Keys the state machine understands, already normalised by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VimInput {
    Char(char),
    Enter,
    Escape,
    Backspace,
    Up,
    Down,
    Left,
    Right,
}

/// Side effect the UI has to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimAction {
    MoveDown,
    MoveUp,
    MoveLeft,
    MoveRight,
    ParentDir,
    EnterDir,
    GoToTop,
    GoToBottom,
    YankSelected,
    DeleteToTrash,
    YankLine,
    DeleteLine,
    ChangeInnerWord,
    FocusPane(Direction),
    /// A fully typed `:` command, without the leading colon.
    Command(String),
    /// A submitted `/` search pattern.
    Search(String),
    /// `ciw` needs the new word; the UI opens its inline editor.
    BeginChangeInnerWord,
    /// Nothing to do, but the key was consumed.
    Consumed,
}

/// Pending multi-key prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    None,
    G,
    D,
    Y,
    C,
}

impl Pending {
    fn expects(self, ch: char) -> Option<VimAction> {
        match (self, ch) {
            (Pending::G, 'g') => Some(VimAction::GoToTop),
            (Pending::D, 'd') => Some(VimAction::DeleteLine),
            (Pending::Y, 'y') => Some(VimAction::YankLine),
            (Pending::C, 'i') => Some(VimAction::BeginChangeInnerWord),
            _ => None,
        }
    }
}

/// Modal input engine.
#[derive(Debug, Clone)]
pub struct VimStateMachine {
    mode: VimMode,
    pending: Pending,
    pending_since: Option<Instant>,
    /// Text typed into `Command` / `Search` mode.
    line: String,
    /// Last submitted search, reused by `n`/`N` in a later stage.
    last_search: Option<String>,
    enabled: bool,
}

impl Default for VimStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl VimStateMachine {
    pub fn new() -> Self {
        Self {
            mode: VimMode::Normal,
            pending: Pending::None,
            pending_since: None,
            line: String::new(),
            last_search: None,
            enabled: true,
        }
    }

    /// Turns modal handling off (plain text/typing behaves as before the fork).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.reset();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn mode(&self) -> VimMode {
        self.mode
    }

    /// Text currently being typed in `Command` / `Search` mode.
    pub fn line(&self) -> &str {
        &self.line
    }

    pub fn last_search(&self) -> Option<&str> {
        self.last_search.as_deref()
    }

    /// True while the UI must route keystrokes into this machine.
    pub fn is_capturing_text(&self) -> bool {
        matches!(self.mode, VimMode::Command | VimMode::Search)
    }

    fn reset(&mut self) {
        self.mode = VimMode::Normal;
        self.pending = Pending::None;
        self.pending_since = None;
        self.line.clear();
    }

    /// Drops an expired sequence prefix. The UI calls this every frame.
    pub fn tick(&mut self, now: Instant) {
        if self.pending == Pending::None {
            return;
        }
        let expired = self
            .pending_since
            .is_none_or(|since| now.duration_since(since) >= SEQUENCE_TIMEOUT);
        if expired {
            self.pending = Pending::None;
            self.pending_since = None;
        }
    }

    /// Feeds one key press and returns the action to perform, if any.
    pub fn handle(&mut self, input: VimInput) -> Option<VimAction> {
        self.handle_at(input, Instant::now())
    }

    /// Deterministic variant used by tests.
    pub fn handle_at(&mut self, input: VimInput, now: Instant) -> Option<VimAction> {
        if !self.enabled {
            return None;
        }
        self.tick(now);

        match self.mode {
            VimMode::Command | VimMode::Search => self.handle_line_mode(input),
            VimMode::Normal | VimMode::Visual => self.handle_command_mode(input, now),
        }
    }

    fn handle_line_mode(&mut self, input: VimInput) -> Option<VimAction> {
        match input {
            VimInput::Escape => {
                self.reset();
                Some(VimAction::Consumed)
            }
            VimInput::Enter => {
                let text = self.line.trim().to_owned();
                let search = self.mode == VimMode::Search;
                self.reset();
                if text.is_empty() {
                    return Some(VimAction::Consumed);
                }
                if search {
                    self.last_search = Some(text.clone());
                    Some(VimAction::Search(text))
                } else {
                    Some(VimAction::Command(text))
                }
            }
            VimInput::Backspace => {
                self.line.pop();
                Some(VimAction::Consumed)
            }
            VimInput::Char(ch) => {
                self.line.push(ch);
                Some(VimAction::Consumed)
            }
            _ => Some(VimAction::Consumed),
        }
    }

    fn handle_command_mode(&mut self, input: VimInput, now: Instant) -> Option<VimAction> {
        let visual = self.mode == VimMode::Visual;

        // A pending prefix first consumes its expected follow-up key.
        if self.pending != Pending::None {
            if let VimInput::Char(ch) = input {
                if let Some(action) = self.pending.expects(ch) {
                    self.pending = Pending::None;
                    self.pending_since = None;
                    if visual {
                        self.mode = VimMode::Normal;
                    }
                    return Some(action);
                }
            }
            // Anything else abandons the sequence and is re-evaluated below.
            self.pending = Pending::None;
            self.pending_since = None;
        }

        match input {
            VimInput::Escape => {
                if visual {
                    self.mode = VimMode::Normal;
                    Some(VimAction::Consumed)
                } else {
                    Some(VimAction::Consumed)
                }
            }
            VimInput::Enter => Some(VimAction::EnterDir),
            VimInput::Up => Some(VimAction::MoveUp),
            VimInput::Down => Some(VimAction::MoveDown),
            VimInput::Left => Some(VimAction::ParentDir),
            VimInput::Right => Some(VimAction::EnterDir),
            VimInput::Backspace => Some(VimAction::ParentDir),
            VimInput::Char(ch) => self.handle_char(ch, now, visual),
        }
    }

    fn handle_char(&mut self, ch: char, now: Instant, visual: bool) -> Option<VimAction> {
        match ch {
            ':' => {
                self.mode = VimMode::Command;
                self.line.clear();
                Some(VimAction::Consumed)
            }
            '/' => {
                self.mode = VimMode::Search;
                self.line.clear();
                Some(VimAction::Consumed)
            }
            'v' => {
                self.mode = VimMode::Visual;
                Some(VimAction::Consumed)
            }
            'j' => Some(VimAction::MoveDown),
            'k' => Some(VimAction::MoveUp),
            'h' => Some(VimAction::ParentDir),
            'l' => Some(VimAction::EnterDir),
            'G' => Some(VimAction::GoToBottom),
            'g' => self.start_pending(Pending::G, now),
            'd' => self.start_pending(Pending::D, now),
            'y' => {
                if visual {
                    self.mode = VimMode::Normal;
                    Some(VimAction::YankSelected)
                } else {
                    self.start_pending(Pending::Y, now)
                }
            }
            'c' => self.start_pending(Pending::C, now),
            'q' => Some(VimAction::Consumed),
            'Q' => Some(VimAction::DeleteToTrash),
            '<' => Some(VimAction::FocusPane(Direction::Left)),
            '>' => Some(VimAction::FocusPane(Direction::Right)),
            '-' => Some(VimAction::FocusPane(Direction::Up)),
            '+' => Some(VimAction::FocusPane(Direction::Down)),
            _ => Some(VimAction::Consumed),
        }
    }

    fn start_pending(&mut self, prefix: Pending, now: Instant) -> Option<VimAction> {
        self.pending = prefix;
        self.pending_since = Some(now);
        Some(VimAction::Consumed)
    }
}

/// Parses a `:` command into the action the UI should run.
///
/// Unknown commands return `None` so the caller can show a hint instead of
/// pretending the command worked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExCommand {
    PluginStudio,
    PluginReload(String),
    PluginOpenDir,
    Quit,
    Write,
    Unknown(String),
}

impl ExCommand {
    pub fn parse(line: &str) -> Self {
        let mut parts = line.trim().split_whitespace();
        let head = parts.next().unwrap_or_default();
        match head {
            "q" | "quit" => ExCommand::Quit,
            "w" | "write" => ExCommand::Write,
            "plugin" => match parts.next() {
                Some("studio") => ExCommand::PluginStudio,
                Some("open-dir") => ExCommand::PluginOpenDir,
                Some("reload") => ExCommand::PluginReload(parts.next().unwrap_or_default().to_owned()),
                other => ExCommand::Unknown(format!("plugin {other:?}")),
            },
            other => ExCommand::Unknown(other.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> VimStateMachine {
        VimStateMachine::new()
    }

    #[test]
    fn j_and_k_move_the_selection() {
        let mut vim = machine();
        assert_eq!(vim.handle(VimInput::Char('j')), Some(VimAction::MoveDown));
        assert_eq!(vim.handle(VimInput::Char('k')), Some(VimAction::MoveUp));
    }

    #[test]
    fn gg_jumps_to_top_inside_the_timeout() {
        let mut vim = machine();
        let start = Instant::now();
        assert_eq!(vim.handle_at(VimInput::Char('g'), start), Some(VimAction::Consumed));
        assert_eq!(
            vim.handle_at(VimInput::Char('g'), start + Duration::from_millis(100)),
            Some(VimAction::GoToTop)
        );
    }

    #[test]
    fn a_lone_g_expires_after_the_sequence_timeout() {
        let mut vim = machine();
        let start = Instant::now();
        vim.handle_at(VimInput::Char('g'), start);
        // Second `g` arrives after the 500 ms window: it starts a new sequence.
        assert_eq!(
            vim.handle_at(VimInput::Char('g'), start + Duration::from_millis(600)),
            Some(VimAction::Consumed)
        );
        assert_eq!(
            vim.handle_at(VimInput::Char('j'), start + Duration::from_millis(650)),
            Some(VimAction::MoveDown)
        );
    }

    #[test]
    fn dd_and_yy_are_sequences() {
        let mut vim = machine();
        let now = Instant::now();
        vim.handle_at(VimInput::Char('d'), now);
        assert_eq!(vim.handle_at(VimInput::Char('d'), now), Some(VimAction::DeleteLine));
        vim.handle_at(VimInput::Char('y'), now);
        assert_eq!(vim.handle_at(VimInput::Char('y'), now), Some(VimAction::YankLine));
    }

    #[test]
    fn ciw_requires_the_inner_word_follow_up() {
        let mut vim = machine();
        let now = Instant::now();
        vim.handle_at(VimInput::Char('c'), now);
        assert_eq!(
            vim.handle_at(VimInput::Char('i'), now),
            Some(VimAction::BeginChangeInnerWord)
        );
    }

    #[test]
    fn visual_mode_yanks_and_returns_to_normal() {
        let mut vim = machine();
        assert_eq!(vim.handle(VimInput::Char('v')), Some(VimAction::Consumed));
        assert_eq!(vim.mode(), VimMode::Visual);
        assert_eq!(vim.handle(VimInput::Char('y')), Some(VimAction::YankSelected));
        assert_eq!(vim.mode(), VimMode::Normal);
    }

    #[test]
    fn colon_opens_command_mode_and_enter_submits() {
        let mut vim = machine();
        assert_eq!(vim.handle(VimInput::Char(':')), Some(VimAction::Consumed));
        assert_eq!(vim.mode(), VimMode::Command);
        for ch in "plugin studio".chars() {
            vim.handle(VimInput::Char(ch));
        }
        assert_eq!(vim.line(), "plugin studio");
        assert_eq!(
            vim.handle(VimInput::Enter),
            Some(VimAction::Command("plugin studio".to_owned()))
        );
        assert_eq!(vim.mode(), VimMode::Normal);
    }

    #[test]
    fn slash_opens_search_and_records_the_pattern() {
        let mut vim = machine();
        vim.handle(VimInput::Char('/'));
        for ch in "report".chars() {
            vim.handle(VimInput::Char(ch));
        }
        assert_eq!(
            vim.handle(VimInput::Enter),
            Some(VimAction::Search("report".to_owned()))
        );
        assert_eq!(vim.last_search(), Some("report"));
    }

    #[test]
    fn escape_abandons_command_mode() {
        let mut vim = machine();
        vim.handle(VimInput::Char(':'));
        vim.handle(VimInput::Escape);
        assert_eq!(vim.mode(), VimMode::Normal);
        assert!(vim.line().is_empty());
    }

    #[test]
    fn focus_pane_directions_are_mapped() {
        let mut vim = machine();
        assert_eq!(
            vim.handle(VimInput::Char('<')),
            Some(VimAction::FocusPane(Direction::Left))
        );
        assert_eq!(
            vim.handle(VimInput::Char('>')),
            Some(VimAction::FocusPane(Direction::Right))
        );
    }

    #[test]
    fn disabling_the_machine_stops_all_actions() {
        let mut vim = machine();
        vim.set_enabled(false);
        assert_eq!(vim.handle(VimInput::Char('j')), None);
        vim.set_enabled(true);
        assert_eq!(vim.handle(VimInput::Char('j')), Some(VimAction::MoveDown));
    }

    #[test]
    fn parses_plugin_commands() {
        assert_eq!(ExCommand::parse("plugin studio"), ExCommand::PluginStudio);
        assert_eq!(
            ExCommand::parse("plugin reload com.example"),
            ExCommand::PluginReload("com.example".to_owned())
        );
        assert_eq!(ExCommand::parse("plugin open-dir"), ExCommand::PluginOpenDir);
        assert_eq!(ExCommand::parse("q"), ExCommand::Quit);
        assert_eq!(ExCommand::parse("bogus"), ExCommand::Unknown("bogus".to_owned()));
    }
}

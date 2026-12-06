//! Batch rename state and name-generation logic.

use rust_i18n::t;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

// ── Enums ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum NumberPosition {
    Suffix,
    Prefix,
}

impl NumberPosition {
    pub fn display_name(&self) -> String {
        match self {
            NumberPosition::Suffix => t!("batch_rename.pos_suffix").to_string(),
            NumberPosition::Prefix => t!("batch_rename.pos_prefix").to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NumberSeparator {
    Parentheses,
    Underscore,
    Dash,
    Space,
    None,
}

impl NumberSeparator {
    pub fn display_name(&self) -> String {
        match self {
            NumberSeparator::Parentheses => t!("batch_rename.sep_parentheses").to_string(),
            NumberSeparator::Underscore => t!("batch_rename.sep_underscore").to_string(),
            NumberSeparator::Dash => t!("batch_rename.sep_dash").to_string(),
            NumberSeparator::Space => t!("batch_rename.sep_space").to_string(),
            NumberSeparator::None => t!("batch_rename.sep_none").to_string(),
        }
    }
}

// ── DragState ────────────────────────────────────────────────────────────────

/// Tracks an in-progress drag-to-reorder operation in the modal list.
#[derive(Debug, Clone)]
pub struct DragState {
    pub dragging_idx: usize,
    pub hover_idx: usize,
}

// ── PreviewRow ───────────────────────────────────────────────────────────────

/// One row in the live preview table.
#[derive(Debug, Clone)]
pub struct PreviewRow {
    pub source: PathBuf,
    pub old_name: String,
    pub new_name: String,
    /// true if the generated destination already exists on disk or another row
    /// in this batch generates the same destination path.
    pub conflict: bool,
}

// ── BatchRenameState ─────────────────────────────────────────────────────────

/// How the new names are produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameMode {
    /// Template plus a counter (the upstream modal).
    Template,
    /// Build the file with an external editor (`Vim / text buffer`).
    Buffer,
}

impl RenameMode {
    pub fn display_name(&self) -> String {
        match self {
            RenameMode::Template => t!("batch_rename.mode_template").to_string(),
            RenameMode::Buffer => t!("batch_rename.mode_buffer").to_string(),
        }
    }
}

/// State of the external text-buffer workflow.
#[derive(Debug, Clone, Default)]
pub struct BufferState {
    /// Path of `%TEMP%\mtt_rename_<uuid>.txt` while the editor owns it.
    pub path: Option<PathBuf>,
    /// Per-row validation errors from the last read-back.
    pub errors: Vec<String>,
    /// `true` while the editor process is running in the background.
    pub running: bool,
    /// Names read back from the buffer, aligned with `sources`.
    pub names: Vec<String>,
    /// Set by the modal when the user asks for the editor; the UI drains it.
    pub request_open: bool,
}

impl BufferState {
    /// `true` when the read-back names are usable for the current selection.
    pub fn is_ready(&self, file_count: usize) -> bool {
        !self.running && self.errors.is_empty() && self.names.len() == file_count
    }
}

#[derive(Debug, Clone)]
pub struct BatchRenameState {
    /// Ordered list of files to rename (user may reorder via drag).
    pub sources: Vec<PathBuf>,
    /// Base name template (no extension).
    pub name_template: String,
    pub position: NumberPosition,
    pub separator: NumberSeparator,
    pub start: u32,
    pub step: u32,
    /// Zero-padding width (0 = no padding).
    pub padding: usize,
    /// Active drag-to-reorder state, `None` when idle.
    pub drag_state: Option<DragState>,
    /// Which naming engine the modal shows.
    pub mode: RenameMode,
    /// External editor bookkeeping.
    pub buffer: BufferState,
}

impl BatchRenameState {
    /// Creates a new state seeded with `sources`.
    /// The name template defaults to the stem of the first file.
    pub fn new(sources: Vec<PathBuf>) -> Self {
        let name_template = sources
            .first()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        Self {
            sources,
            name_template,
            position: NumberPosition::Suffix,
            separator: NumberSeparator::Parentheses,
            start: 1,
            step: 1,
            padding: 0,
            drag_state: None,
            mode: RenameMode::Template,
            buffer: BufferState::default(),
        }
    }

    /// True when the modal must read names from the edited buffer instead of
    /// generating them from the template.
    pub fn uses_buffer(&self) -> bool {
        self.mode == RenameMode::Buffer
    }

    /// Returns `true` if any row in `preview` has a naming conflict.
    pub fn has_conflicts(preview: &[PreviewRow]) -> bool {
        preview.iter().any(|r| r.conflict)
    }

    /// Generates the ordered list of (old_name, new_name, conflict) triples.
    ///
    /// Conflict detection:
    /// - The generated destination path exists on disk, OR
    /// - another row in this same batch generates the same destination path.
    pub fn compute_preview(&self) -> Vec<PreviewRow> {
        if self.uses_buffer() {
            return self.compute_buffer_preview();
        }
        struct PendingRow {
            source: PathBuf,
            old_name: String,
            new_name: String,
            dest: Option<PathBuf>,
        }

        let mut pending = Vec::with_capacity(self.sources.len());
        let mut dest_counts: HashMap<String, usize> = HashMap::new();
        let mut n = self.start as u64;

        for source in &self.sources {
            let old_name = source
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();

            let ext = source.extension().and_then(|s| s.to_str()).unwrap_or("");

            let num_str = if self.padding > 0 {
                format!("{:0>width$}", n, width = self.padding)
            } else {
                n.to_string()
            };

            let new_name = self.build_new_name(&self.name_template, &num_str, ext);

            let dest = source.parent().map(|p| p.join(&new_name));
            if let Some(dest) = &dest {
                *dest_counts.entry(destination_key(dest)).or_insert(0) += 1;
            }

            pending.push(PendingRow {
                source: source.clone(),
                old_name,
                new_name,
                dest,
            });

            n = n.saturating_add(self.step as u64);
        }

        pending
            .into_iter()
            .map(|row| {
                let conflict = row.dest.as_ref().is_some_and(|dest| {
                    dest.exists()
                        || dest_counts
                            .get(&destination_key(dest))
                            .is_some_and(|count| *count > 1)
                });

                PreviewRow {
                    source: row.source,
                    old_name: row.old_name,
                    new_name: row.new_name,
                    conflict,
                }
            })
            .collect()
    }

    // ── Private helpers ───────────────────────────────────────────────────────

    /// Preview built from the names read back out of the editor buffer.
    fn compute_buffer_preview(&self) -> Vec<PreviewRow> {
        let mut rows: Vec<PreviewRow> = self
            .sources
            .iter()
            .enumerate()
            .map(|(index, source)| PreviewRow {
                source: source.clone(),
                old_name: source
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default()
                    .to_owned(),
                new_name: self
                    .buffer
                    .names
                    .get(index)
                    .cloned()
                    .unwrap_or_default(),
                conflict: self.buffer.names.get(index).is_none_or(String::is_empty),
            })
            .collect();

        if self.buffer.names.len() != self.sources.len() {
            // The buffer was not read back yet, or a row was deleted.
            for row in &mut rows {
                row.conflict = true;
            }
            return rows;
        }

        let plan = mtt_config_vim::bulk_rename::plan(&self.sources, &self.buffer.names);
        for error in &plan.errors {
            if let Some(row) = rows
                .iter_mut()
                .find(|row| error.starts_with(&format!("{}:", row.new_name)))
            {
                row.conflict = true;
            } else {
                // Structural error (count mismatch, reserved name): flag all.
                for row in &mut rows {
                    row.conflict = true;
                }
            }
        }
        rows
    }

    fn build_new_name(&self, base: &str, num_str: &str, ext: &str) -> String {
        let ext_suffix = if ext.is_empty() {
            String::new()
        } else {
            format!(".{}", ext)
        };

        match (&self.position, &self.separator) {
            (NumberPosition::Suffix, NumberSeparator::Parentheses) => {
                format!("{} ({}){}", base, num_str, ext_suffix)
            }
            (NumberPosition::Suffix, NumberSeparator::Underscore) => {
                format!("{}_{}{}", base, num_str, ext_suffix)
            }
            (NumberPosition::Suffix, NumberSeparator::Dash) => {
                format!("{}-{}{}", base, num_str, ext_suffix)
            }
            (NumberPosition::Suffix, NumberSeparator::Space) => {
                format!("{} {}{}", base, num_str, ext_suffix)
            }
            (NumberPosition::Suffix, NumberSeparator::None) => {
                format!("{}{}{}", base, num_str, ext_suffix)
            }
            (NumberPosition::Prefix, NumberSeparator::Parentheses) => {
                format!("({}) {}{}", num_str, base, ext_suffix)
            }
            (NumberPosition::Prefix, NumberSeparator::Underscore) => {
                format!("{}_{}{}", num_str, base, ext_suffix)
            }
            (NumberPosition::Prefix, NumberSeparator::Dash) => {
                format!("{}-{}{}", num_str, base, ext_suffix)
            }
            (NumberPosition::Prefix, NumberSeparator::Space) => {
                format!("{} {}{}", num_str, base, ext_suffix)
            }
            (NumberPosition::Prefix, NumberSeparator::None) => {
                format!("{}{}{}", num_str, base, ext_suffix)
            }
        }
    }
}

fn destination_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn selected_source_destination_is_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let source_one = dir.path().join("Photo1.txt");
        let source_two = dir.path().join("Photo2.txt");
        File::create(&source_one).unwrap();
        File::create(&source_two).unwrap();

        let mut state = BatchRenameState::new(vec![source_one, source_two]);
        state.name_template = "Photo".to_string();
        state.separator = NumberSeparator::None;
        state.start = 2;
        state.step = 1;

        let preview = state.compute_preview();

        assert!(preview[0].conflict);
        assert!(!preview[1].conflict);
    }

    #[test]
    fn no_op_rename_is_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Photo1.txt");
        File::create(&source).unwrap();

        let mut state = BatchRenameState::new(vec![source]);
        state.name_template = "Photo".to_string();
        state.separator = NumberSeparator::None;
        state.start = 1;

        let preview = state.compute_preview();

        assert!(preview[0].conflict);
    }

    #[test]
    fn duplicate_destinations_in_same_batch_are_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let source_one = dir.path().join("A.txt");
        let source_two = dir.path().join("B.txt");
        File::create(&source_one).unwrap();
        File::create(&source_two).unwrap();

        let mut state = BatchRenameState::new(vec![source_one, source_two]);
        state.name_template = "Photo".to_string();
        state.separator = NumberSeparator::None;
        state.start = 1;
        state.step = 0;

        let preview = state.compute_preview();

        assert!(preview.iter().all(|row| row.conflict));
    }
}

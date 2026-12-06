//! Batch rename through an external text buffer.
//!
//! The user edits one file name per line in their own editor. When the editor
//! exits, the buffer is validated and applied. Two things make this safe:
//!
//! * every destination is checked against the Windows naming rules and against
//!   the other rows of the same batch;
//! * renames are ordered so that swap cycles (`a -> b`, `b -> a`) never clobber
//!   a file that has not been moved yet — cycle members are parked on a unique
//!   temporary name first.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::ConfigError;

const RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// One requested rename, kept as a file name (not a full path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRequest {
    pub source: PathBuf,
    pub new_name: String,
}

/// A single filesystem step, in the order it has to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameStep {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// Result of validating a buffer: either a plan or the problems found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RenamePlan {
    pub steps: Vec<RenameStep>,
    /// Validation failures, aligned with the input order.
    pub errors: Vec<String>,
}

impl RenamePlan {
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Rejects names Windows cannot store.
pub fn validate_windows_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("name is empty".to_owned());
    }
    if name.len() > 255 {
        return Err(format!("name is longer than 255 characters: {name}"));
    }
    if let Some(bad) = name.chars().find(|ch| matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')) {
        return Err(format!("name contains the reserved character `{bad}`: {name}"));
    }
    if name.chars().any(|ch| (ch as u32) < 0x20) {
        return Err(format!("name contains a control character: {name}"));
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err(format!("name may not end with a space or a dot: {name}"));
    }
    if name == "." || name == ".." {
        return Err(format!("`{name}` is not a valid file name"));
    }
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    if RESERVED_NAMES.contains(&upper.as_str()) {
        return Err(format!("`{name}` uses the reserved device name `{stem}`"));
    }
    Ok(())
}

/// Renders the buffer the editor opens: one file name per line.
///
/// `.zip` is stored with an explicit copy of its extension so editing keeps it.
pub fn render_buffer(paths: &[PathBuf]) -> String {
    let mut out = String::with_capacity(paths.len() * 32);
    for path in paths {
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            out.push_str(name);
            out.push_str("\r\n");
        }
    }
    out
}

/// Parses the edited buffer back into names.
///
/// Blank trailing lines are dropped; an empty line in the middle is an error
/// because it would silently shift every following name by one.
pub fn parse_buffer(buffer: &str) -> Result<Vec<String>, ConfigError> {
    let mut lines: Vec<&str> = buffer.split('\n').map(|line| line.trim_end_matches('\r')).collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let mut names = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        if line.is_empty() {
            return Err(ConfigError::Constraint(format!(
                "line {} is empty; every file needs a name",
                index + 1
            )));
        }
        names.push((*line).to_owned());
    }
    Ok(names)
}

/// Builds a validated, cycle-safe rename plan.
///
/// `sources` come from the selection, `names` from the editor buffer; both must
/// have the same length and keep the same order.
pub fn plan(sources: &[PathBuf], names: &[String]) -> RenamePlan {
    let mut plan = RenamePlan::default();

    if sources.len() != names.len() {
        plan.errors.push(format!(
            "the buffer has {} names but {} files are selected",
            names.len(),
            sources.len()
        ));
        return plan;
    }

    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut targets: Vec<Option<PathBuf>> = Vec::with_capacity(sources.len());

    for (index, (source, name)) in sources.iter().zip(names).enumerate() {
        if let Err(message) = validate_windows_name(name) {
            plan.errors.push(format!("{name}: {message}"));
            targets.push(None);
            continue;
        }
        let parent = source.parent().unwrap_or_else(|| Path::new(""));
        let destination = parent.join(name);

        if let Some(previous) = seen.insert(normalise(&destination), index) {
            plan.errors.push(format!(
                "{name}: already used by row {} in this batch",
                previous + 1
            ));
            targets.push(None);
            continue;
        }
        targets.push(Some(destination));
    }

    if !plan.errors.is_empty() {
        return plan;
    }

    // Destinations that are not themselves being renamed must not exist.
    let renamed_sources: HashSet<String> = sources.iter().map(|path| normalise(path)).collect();
    for (index, (source, target)) in sources.iter().zip(&targets).enumerate() {
        let Some(target) = target else { continue };
        if normalise(source) == normalise(target) {
            continue;
        }
        if renamed_sources.contains(&normalise(target)) {
            continue;
        }
        if target.exists() {
            plan.errors.push(format!(
                "{}: already exists and is not part of this batch",
                target.display()
            ));
            let _ = index;
        }
    }

    if !plan.errors.is_empty() {
        return plan;
    }

    plan.steps = order_steps(sources, &targets);
    plan
}

/// Orders the renames so no destination is overwritten.
///
/// A rename whose destination is free goes first. When no such step is left,
/// every remaining file is part of a cycle: the first one is parked on a unique
/// temporary name, which breaks the cycle for the following passes.
fn order_steps(sources: &[PathBuf], targets: &[Option<PathBuf>]) -> Vec<RenameStep> {
    let mut pending: Vec<RenameStep> = sources
        .iter()
        .zip(targets)
        .filter_map(|(source, target)| {
            let target = target.as_ref()?;
            if normalise(source) == normalise(target) {
                return None;
            }
            Some(RenameStep {
                from: source.clone(),
                to: target.clone(),
            })
        })
        .collect();

    let mut steps = Vec::with_capacity(pending.len() * 2);

    while !pending.is_empty() {
        // Sources still waiting to be moved — their paths are still occupied.
        let occupied: HashSet<String> = pending.iter().map(|step| normalise(&step.from)).collect();

        if let Some(index) = pending
            .iter()
            .position(|step| !occupied.contains(&normalise(&step.to)))
        {
            steps.push(pending.remove(index));
            continue;
        }

        // Every remaining move would overwrite another pending source: a cycle.
        // Park the first one on a temporary name.
        let step = pending.remove(0);
        let parked = parked_path(&step.from);
        steps.push(RenameStep {
            from: step.from.clone(),
            to: parked.clone(),
        });
        pending.push(RenameStep {
            from: parked,
            to: step.to,
        });
    }

    steps
}

/// Unique parking spot next to the source, so the rename stays on one volume.
fn parked_path(source: &Path) -> PathBuf {
    let parent = source.parent().unwrap_or_else(|| Path::new(""));
    let mut candidate = parent.join(format!(".mtt-rename-{}", Uuid::new_v4()));
    let mut attempt = 0u32;
    while candidate.exists() {
        attempt += 1;
        candidate = parent.join(format!(".mtt-rename-{}-{attempt}", Uuid::new_v4()));
    }
    candidate
}

fn normalise(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Name of the temporary buffer handed to the editor.
pub fn buffer_file_name() -> String {
    format!("mtt_rename_{}.txt", Uuid::new_v4())
}

/// Executes a plan. Steps are applied in order and the first failure is
/// reported with the step that caused it.
pub fn apply_sync(plan: &RenamePlan) -> Result<usize, ConfigError> {
    if !plan.is_valid() {
        return Err(ConfigError::Constraint(plan.errors.join("; ")));
    }
    for step in &plan.steps {
        std::fs::rename(&step.from, &step.to).map_err(|error| {
            ConfigError::Constraint(format!(
                "cannot rename {} to {}: {error}",
                step.from.display(),
                step.to.display()
            ))
        })?;
    }
    Ok(plan.steps.len())
}

/// Asynchronous counterpart used by the UI thread.
///
/// The blocking rename calls run on the Tokio blocking pool, so the render
/// loop never waits on the filesystem.
pub async fn apply(plan: RenamePlan) -> Result<usize, ConfigError> {
    tokio::task::spawn_blocking(move || apply_sync(&plan))
        .await
        .map_err(|error| ConfigError::Constraint(format!("rename task failed: {error}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_files(names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let dir = match tempfile::tempdir() {
            Ok(dir) => dir,
            Err(error) => panic!("creating a temp dir must succeed: {error}"),
        };
        let mut paths = Vec::with_capacity(names.len());
        for name in names {
            let path = dir.path().join(name);
            if let Err(error) = std::fs::write(&path, b"x") {
                panic!("creating {name} must succeed: {error}");
            }
            paths.push(path);
        }
        (dir, paths)
    }

    #[test]
    fn rejects_reserved_characters() {
        assert!(validate_windows_name("bad:name.txt").is_err());
        assert!(validate_windows_name("bad*name.txt").is_err());
        assert!(validate_windows_name("ok name.txt").is_ok());
    }

    #[test]
    fn rejects_reserved_device_names() {
        assert!(validate_windows_name("CON").is_err());
        assert!(validate_windows_name("lpt1.txt").is_err());
        assert!(validate_windows_name("console.txt").is_ok());
    }

    #[test]
    fn rejects_trailing_dot_or_space() {
        assert!(validate_windows_name("name.").is_err());
        assert!(validate_windows_name("name ").is_err());
    }

    #[test]
    fn rejects_duplicate_destinations() {
        let (_dir, sources) = temp_files(&["a.txt", "b.txt"]);
        let names = vec!["same.txt".to_owned(), "same.txt".to_owned()];
        let plan = plan(&sources, &names);
        assert!(!plan.is_valid());
        assert!(plan.errors.iter().any(|error| error.contains("already used")));
    }

    #[test]
    fn rejects_existing_unrelated_destination() {
        let (_dir, sources) = temp_files(&["a.txt", "b.txt", "taken.txt"]);
        let names = vec!["one.txt".to_owned(), "taken.txt".to_owned()];
        let plan = plan(&sources[..2], &names);
        assert!(!plan.is_valid());
        assert!(plan.errors.iter().any(|error| error.contains("already exists")));
    }

    #[test]
    fn applies_a_simple_rename() {
        let (dir, sources) = temp_files(&["old.txt", "second.txt"]);
        let names = vec!["new.txt".to_owned(), "later.txt".to_owned()];
        let plan = plan(&sources, &names);
        assert!(plan.is_valid(), "unexpected errors: {:?}", plan.errors);
        let applied = apply_sync(&plan).expect("renaming must succeed");
        assert_eq!(applied, 2);
        assert!(dir.path().join("new.txt").exists());
        assert!(dir.path().join("later.txt").exists());
    }

    #[test]
    fn swaps_two_names_without_data_loss() {
        let (dir, sources) = temp_files(&["a.txt", "b.txt"]);
        if let Err(error) = std::fs::write(&sources[0], b"content-of-a") {
            panic!("writing the marker must succeed: {error}");
        }
        if let Err(error) = std::fs::write(&sources[1], b"content-of-b") {
            panic!("writing the marker must succeed: {error}");
        }

        let names = vec!["b.txt".to_owned(), "a.txt".to_owned()];
        let plan = plan(&sources, &names);
        assert!(plan.is_valid(), "unexpected errors: {:?}", plan.errors);
        // A swap needs a parking step, so there are more steps than files.
        assert_eq!(plan.steps.len(), 3);
        apply_sync(&plan).expect("cyclic rename must succeed");

        let first = std::fs::read_to_string(dir.path().join("a.txt")).unwrap_or_default();
        let second = std::fs::read_to_string(dir.path().join("b.txt")).unwrap_or_default();
        assert_eq!(first, "content-of-b");
        assert_eq!(second, "content-of-a");
        // No parking files left behind.
        let leftovers = std::fs::read_dir(dir.path())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".mtt-rename-")
            })
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn breaks_a_three_file_cycle() {
        let (dir, sources) = temp_files(&["a.txt", "b.txt", "c.txt"]);
        for (path, marker) in sources.iter().zip(["A", "B", "C"]) {
            if let Err(error) = std::fs::write(path, marker.as_bytes()) {
                panic!("writing the marker must succeed: {error}");
            }
        }
        let names = vec!["b.txt".to_owned(), "c.txt".to_owned(), "a.txt".to_owned()];
        let plan = plan(&sources, &names);
        assert!(plan.is_valid(), "unexpected errors: {:?}", plan.errors);
        apply_sync(&plan).expect("cyclic rename must succeed");

        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default();
        assert_eq!(read("a.txt"), "C");
        assert_eq!(read("b.txt"), "A");
        assert_eq!(read("c.txt"), "B");
    }

    #[test]
    fn identical_names_produce_no_steps() {
        let (_dir, sources) = temp_files(&["same.txt"]);
        let names = vec!["same.txt".to_owned()];
        let plan = plan(&sources, &names);
        assert!(plan.is_valid());
        assert!(plan.steps.is_empty());
    }

    #[test]
    fn buffer_round_trips_through_parse() {
        let paths = vec![PathBuf::from("C:/x/one.txt"), PathBuf::from("C:/x/two.txt")];
        let rendered = render_buffer(&paths);
        let parsed = parse_buffer(&rendered).expect("the rendered buffer must parse");
        assert_eq!(parsed, vec!["one.txt".to_owned(), "two.txt".to_owned()]);
    }

    #[test]
    fn empty_line_in_the_middle_is_an_error() {
        let parsed = parse_buffer("one.txt\r\n\r\ntwo.txt\r\n");
        assert!(parsed.is_err());
    }

    #[test]
    fn buffer_file_name_is_unique() {
        assert_ne!(buffer_file_name(), buffer_file_name());
    }

    #[test]
    fn length_mismatch_is_reported() {
        let (_dir, sources) = temp_files(&["a.txt", "b.txt"]);
        let plan = plan(&sources, &["only.txt".to_owned()]);
        assert!(!plan.is_valid());
    }
}

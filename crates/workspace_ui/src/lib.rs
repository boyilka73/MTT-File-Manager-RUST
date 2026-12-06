//! BSP multi-pane workspace layout, spring animation and colour rules.
//!
//! Boundary: this crate is pure state and maths — no `eframe`/`egui` types, no
//! filesystem access. The host keeps the layout in its own state, calls
//! [`SpringAnimator::step`] once per frame with the real `dt`, and paints the
//! rectangles it gets back. That is what keeps animation off the input path:
//! logic updates immediately, only the visual value is interpolated.

use serde::{Deserialize, Serialize};

/// Hard cap from `ARCHITECTURE.md`: 1..=20 panes, i.e. up to a 5x4 grid.
pub const MAX_PANES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

/// Recursive binary split tree; leaves are the actual panes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PaneNode {
    Split {
        direction: SplitDirection,
        /// Fraction of the area given to `first`, clamped to `0.1..=0.9`.
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
    Leaf {
        pane_id: u32,
        tabs: Vec<TabState>,
        active_tab: usize,
        locked: bool,
    },
}

/// Minimal per-pane tab record; the host owns the full tab payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabState {
    pub path: String,
}

impl PaneNode {
    pub fn leaf(pane_id: u32) -> Self {
        Self::Leaf {
            pane_id,
            tabs: Vec::new(),
            active_tab: 0,
            locked: false,
        }
    }

    pub fn split(direction: SplitDirection, ratio: f32, first: Self, second: Self) -> Self {
        Self::Split {
            direction,
            ratio: ratio.clamp(0.1, 0.9),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    /// Number of leaves in the tree.
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf { .. } => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    /// Collects pane ids in visual order (first subtree, then second).
    pub fn pane_ids(&self) -> Vec<u32> {
        let mut ids = Vec::new();
        self.collect_ids(&mut ids);
        ids
    }

    fn collect_ids(&self, out: &mut Vec<u32>) {
        match self {
            Self::Leaf { pane_id, .. } => out.push(*pane_id),
            Self::Split { first, second, .. } => {
                first.collect_ids(out);
                second.collect_ids(out);
            }
        }
    }

    /// Depth-first lookup of a leaf by pane id.
    pub fn find(&self, pane_id: u32) -> Option<&Self> {
        match self {
            Self::Leaf { pane_id: id, .. } if *id == pane_id => Some(self),
            Self::Leaf { .. } => None,
            Self::Split { first, second, .. } => first
                .find(pane_id)
                .or_else(|| second.find(pane_id)),
        }
    }
}

/// Grid presets available from the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridPreset {
    OneByOne,
    OneByTwo,
    TwoByOne,
    TwoByTwo,
    OneByFour,
    ThreeByTwo,
    FiveByFour,
}

impl GridPreset {
    pub const ALL: [Self; 7] = [
        Self::OneByOne,
        Self::OneByTwo,
        Self::TwoByOne,
        Self::TwoByTwo,
        Self::OneByFour,
        Self::ThreeByTwo,
        Self::FiveByFour,
    ];

    /// `(columns, rows)` of the preset.
    pub fn dimensions(self) -> (usize, usize) {
        match self {
            Self::OneByOne => (1, 1),
            Self::OneByTwo => (1, 2),
            Self::TwoByOne => (2, 1),
            Self::TwoByTwo => (2, 2),
            Self::OneByFour => (1, 4),
            Self::ThreeByTwo => (3, 2),
            Self::FiveByFour => (5, 4),
        }
    }

    /// Total panes, never above [`MAX_PANES`].
    pub fn pane_count(self) -> usize {
        let (columns, rows) = self.dimensions();
        (columns * rows).min(MAX_PANES)
    }

    /// Builds a balanced tree of `pane_count()` leaves.
    pub fn build(self) -> PaneNode {
        let (columns, rows) = self.dimensions();
        let mut next_id = 0;
        build_grid(columns, rows, &mut next_id)
    }
}

/// Builds `columns * rows` leaves by halving one axis at a time.
///
/// The dimensions are threaded explicitly instead of being mapped back to a
/// [`GridPreset`]: intermediate shapes such as `2x4` have no preset of their
/// own, and looking them up used to fall back to `FiveByFour`, which made the
/// recursion diverge until the stack overflowed.
fn build_grid(columns: usize, rows: usize, next_id: &mut u32) -> PaneNode {
    if columns <= 1 && rows <= 1 {
        let pane_id = *next_id;
        *next_id += 1;
        return PaneNode::leaf(pane_id);
    }
    if columns > 1 {
        let first_columns = columns / 2;
        let second_columns = columns - first_columns;
        let first = build_grid(first_columns, rows, next_id);
        let second = build_grid(second_columns, rows, next_id);
        return PaneNode::split(
            SplitDirection::Horizontal,
            first_columns as f32 / columns as f32,
            first,
            second,
        );
    }
    let first_rows = rows / 2;
    let second_rows = rows - first_rows;
    let first = build_grid(columns, first_rows, next_id);
    let second = build_grid(columns, second_rows, next_id);
    PaneNode::split(
        SplitDirection::Vertical,
        first_rows as f32 / rows as f32,
        first,
        second,
    )
}

/// Critically damped spring, stepped with the real frame delta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringAnimator {
    value: f32,
    target: f32,
    velocity: f32,
    stiffness: f32,
    damping: f32,
}

impl SpringAnimator {
    /// 50–120 ms response, critically damped so it never overshoots the target.
    pub fn new(initial: f32) -> Self {
        Self {
            value: initial,
            target: initial,
            velocity: 0.0,
            stiffness: 380.0,
            damping: 2.0 * 380.0_f32.sqrt(),
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    /// Retargets immediately; the current value is kept so the motion is smooth.
    pub fn retarget(&mut self, target: f32) {
        self.target = target;
    }

    /// Jumps to a value without animating (used when animations are disabled).
    pub fn snap_to(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// `true` when the spring has settled within a sub-pixel epsilon.
    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < 0.01 && self.velocity.abs() < 0.01
    }

    /// Advances the spring by `dt` seconds using semi-implicit Euler.
    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        // Clamp long frames so a hitch cannot launch the spring.
        let dt = dt.min(0.1);
        let displacement = self.value - self.target;
        let acceleration = -self.stiffness * displacement - self.damping * self.velocity;
        self.velocity += acceleration * dt;
        self.value += self.velocity * dt;
        if self.is_settled() {
            self.snap_to(self.target);
        }
    }
}

/// One colour-differentiation rule from the settings window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRule {
    /// `globset` mask, e.g. `*.rs`.
    pub mask: Option<String>,
    /// Regex over the file name.
    pub regex: Option<String>,
    /// Minimum size in bytes (`> 1 GiB` style rules).
    pub min_size: Option<u64>,
    /// `#RRGGBB` applied to the row.
    pub color: String,
}

impl ColorRule {
    /// Validates the rule before it is persisted to `config.toml`.
    pub fn validate(&self) -> Result<(), WorkspaceError> {
        if self.mask.is_none() && self.regex.is_none() && self.min_size.is_none() {
            return Err(WorkspaceError::EmptyRule);
        }
        let hex = self
            .color
            .strip_prefix('#')
            .ok_or_else(|| WorkspaceError::InvalidColor(self.color.clone()))?;
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(WorkspaceError::InvalidColor(self.color.clone()));
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("a colour rule needs at least one condition")]
    EmptyRule,
    #[error("'{0}' is not a #RRGGBB colour")]
    InvalidColor(String),
    #[error("layout uses {0} panes, the maximum is {MAX_PANES}")]
    TooManyPanes(usize),
    #[error("workspace '{name}' could not be parsed: {message}")]
    Parse { name: String, message: String },
    #[error("workspace I/O failed for {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// Snapshot persisted to `%APPDATA%\\MTTFileManager\\workspaces\\<name>.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceLayout {
    pub name: String,
    pub root: PaneNode,
}

impl WorkspaceLayout {
    pub fn new(name: impl Into<String>, root: PaneNode) -> Result<Self, WorkspaceError> {
        let panes = root.pane_count();
        if panes > MAX_PANES {
            return Err(WorkspaceError::TooManyPanes(panes));
        }
        Ok(Self {
            name: name.into(),
            root,
        })
    }

    pub fn to_toml(&self) -> Result<String, WorkspaceError> {
        toml::to_string_pretty(self).map_err(|error| WorkspaceError::Parse {
            name: self.name.clone(),
            message: error.to_string(),
        })
    }

    pub fn from_toml(name: &str, source: &str) -> Result<Self, WorkspaceError> {
        toml::from_str(source).map_err(|error| WorkspaceError::Parse {
            name: name.to_string(),
            message: error.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_builds_the_expected_pane_count() {
        for preset in GridPreset::ALL {
            assert_eq!(preset.build().pane_count(), preset.pane_count());
        }
    }

    #[test]
    fn quadro_preset_is_a_two_by_two_grid() {
        let root = GridPreset::TwoByTwo.build();
        assert_eq!(root.pane_count(), 4);
        assert_eq!(root.pane_ids(), vec![0, 1, 2, 3]);
    }

    #[test]
    fn five_by_four_is_capped_at_twenty_panes() {
        assert_eq!(GridPreset::FiveByFour.pane_count(), MAX_PANES);
        assert_eq!(GridPreset::FiveByFour.build().pane_count(), MAX_PANES);
    }

    #[test]
    fn spring_converges_and_settles() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(100.0);
        for _ in 0..240 {
            spring.step(1.0 / 144.0);
        }
        assert!(spring.is_settled());
        assert!((spring.value() - 100.0).abs() < 0.01);
    }

    #[test]
    fn spring_never_overshoots_a_critically_damped_target() {
        let mut spring = SpringAnimator::new(0.0);
        spring.retarget(10.0);
        for _ in 0..600 {
            spring.step(1.0 / 240.0);
            assert!(spring.value() <= 10.001);
        }
    }

    #[test]
    fn spring_ignores_a_zero_delta() {
        let mut spring = SpringAnimator::new(5.0);
        spring.retarget(50.0);
        spring.step(0.0);
        assert_eq!(spring.value(), 5.0);
    }

    #[test]
    fn color_rule_requires_a_condition_and_valid_hex() {
        let rule = ColorRule {
            mask: Some("*.rs".to_string()),
            regex: None,
            min_size: None,
            color: "#FF8800".to_string(),
        };
        assert!(rule.validate().is_ok());
        assert!(matches!(
            ColorRule { color: "orange".to_string(), ..rule.clone() }.validate(),
            Err(WorkspaceError::InvalidColor(_))
        ));
        assert!(matches!(
            ColorRule {
                mask: None,
                regex: None,
                min_size: None,
                color: "#FFFFFF".to_string(),
            }
            .validate(),
            Err(WorkspaceError::EmptyRule)
        ));
    }

    #[test]
    fn workspace_round_trips_through_toml() {
        let layout = WorkspaceLayout::new("quadro", GridPreset::TwoByTwo.build())
            .expect("four panes are within the limit");
        let encoded = layout.to_toml().expect("serialising a valid layout");
        let decoded = WorkspaceLayout::from_toml("quadro", &encoded).expect("re-reading");
        assert_eq!(layout, decoded);
    }
}

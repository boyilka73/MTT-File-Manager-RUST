//! Цвет правила раскраски для одной строки списка.

use crate::domain::file_entry::FileEntry;
use eframe::egui::Color32;

/// Цвет правила для элемента либо `None`, если ни одно правило не подошло.
///
/// `FileEntry` не знает про system/git, поэтому в живом списке эти условия
/// трактуются как «нет данных» — так же, как в предпросмотре настроек.
pub(super) fn rule_color(
    rules: &mtt_workspace_ui::CompiledColorRules,
    item: &FileEntry,
    now: u64,
) -> Option<Color32> {
    let input = mtt_workspace_ui::RuleInput {
        name: &item.name,
        size: item.size,
        is_dir: item.is_dir,
        hidden: item.is_hidden,
        system: false,
        git: mtt_workspace_ui::GitStatus::Clean,
        modified: item.modified,
        now,
    };
    rules
        .color_for(&input)
        .map(|[r, g, b]| Color32::from_rgb(r, g, b))
}

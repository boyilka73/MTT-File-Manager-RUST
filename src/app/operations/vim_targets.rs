//! Small application-side helpers the modal input layer needs.
//!
//! These live in `app` because they read selection state; the Vim adapter in
//! `ui::app::vim_input` only calls them.

use std::path::PathBuf;

use crate::app::ImageViewerApp;

impl ImageViewerApp {
    /// Paths a `y`/`yy` in the file list should act on.
    ///
    /// A multi-selection wins over the single highlighted row, and the file
    /// under the cursor is never included twice.
    pub fn vim_target_paths(&self) -> Vec<PathBuf> {
        if self.multi_selection.len() > 1 {
            let mut paths: Vec<PathBuf> = self.multi_selection.iter().cloned().collect();
            paths.sort();
            return paths;
        }
        self.context_target_paths(self.selected_item)
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_is_inherent_to_the_app_type() {
        // Compile-time check: the method exists on `ImageViewerApp`.
        fn assert_method_exists(app: &ImageViewerApp) -> usize {
            app.vim_target_paths().len()
        }
        let _ = assert_method_exists as fn(&ImageViewerApp) -> usize;
    }
}

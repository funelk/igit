//! History navigation composes services/pages; operations only capture scope.
use super::{Application, Error, Rc, Result};
use crate::repository::{git::tree, history::HistoryScope};
use regex::Regex;

impl Application {
    pub(super) fn show_history(&mut self, scope: HistoryScope, graph: bool) -> Result<()> {
        let pending = self.view_model.pending_menu().as_ref();
        let limit = pending
            .and_then(|m| m.args.get("-n"))
            .and_then(|arg| arg.value_as::<u32>())
            .copied()
            .unwrap_or(crate::ops::log::DEFAULT_LIMIT) as usize;
        let filter = pending
            .and_then(|m| m.args.get("--grep"))
            .and_then(|arg| arg.value_as::<Regex>().cloned());
        let size = self.page().size();
        let layout = Rc::new(crate::ui::document::TerminalDocumentLayout);
        if graph || self.view_model.config().general.background_loading {
            let page = crate::view_model::graph::create(
                layout,
                self.view_model.config().clone(),
                self.context().history().clone(),
                size,
                scope,
                limit,
                filter,
            )?;
            // Esc returns to the originating branch/commit and preserves selection.
            self.view_model.push_page(page);
        } else {
            let repo = self.context().repository();
            let roots = match scope {
                HistoryScope::Head => vec![],
                HistoryScope::Local => tree::local_branch_roots(repo),
                HistoryScope::Branches => tree::all_branch_roots(repo),
                HistoryScope::Refs => tree::all_ref_roots(repo),
                HistoryScope::Explicit(roots) => roots,
                HistoryScope::Selected(reference) => vec![
                    repo.revparse_single(&reference)
                        .map_err(Error::FindGitRev)?
                        .id(),
                ],
            };
            let page = crate::view_model::compatibility::graph::create(
                layout,
                self.view_model.config().clone(),
                repo.clone(),
                size,
                limit,
                roots,
                filter,
            )?;
            // Compatibility output keeps its original single history-page policy.
            self.view_model.return_to_status();
            self.view_model.push_page(page);
        }
        Ok(())
    }
}

//! Destructive interaction policies. Frozen scopes and source guards survive prompts.
use super::{Application, Error, Rc, Result, Term, ops};
use crate::{
    config::ConfirmDiscardOption,
    ops::discard::DiscardRequest,
    repository::{
        diff::DiffType,
        operations::{EditRequest, OperationPlan, PatchOperation, PatchSelection, PathOperation},
    },
    view_model::document::diff::DiffPresentation,
};

impl Application {
    pub(super) fn discard(
        &mut self,
        term: &mut Term,
        request: DiscardRequest,
        context: &ops::ActionContext,
    ) -> Result<()> {
        let policy = self.view_model.config().general.confirm_discard;
        match request {
            DiscardRequest::Changes(paths) => {
                if paths.is_empty() {
                    return Ok(());
                }
                // Preflight all clean argv before confirmation or any tracked restore.
                let plan = OperationPlan::discard_changes(&paths)
                    .map_err(Error::MutationRejected)?
                    .with_guard(context.guard.clone());
                if policy != ConfirmDiscardOption::Never {
                    self.confirm(term, format!("Discard worktree changes for {} selected tracked paths and delete {} selected untracked paths? Staged changes are kept. (y or n)", paths.tracked.len(), paths.untracked.len()))?;
                }
                self.run_operation_plan(term, plan)
            }
            DiscardRequest::File(key) => {
                if policy != ConfirmDiscardOption::Never {
                    self.confirm(
                        term,
                        format!(
                            "Discard {} changes for {}? (y or n)",
                            if key.is_staged() {
                                "BOTH index and worktree"
                            } else {
                                "ALL worktree"
                            },
                            crate::utils::display::display_path(&key.path)
                        ),
                    )?;
                }
                self.run_edit(
                    term,
                    &EditRequest::RestoreFile {
                        path: key.path.clone(),
                        staged: key.is_staged(),
                    },
                    context,
                )
            }
            DiscardRequest::Directory {
                path,
                paths,
                staged,
            } => {
                if policy != ConfirmDiscardOption::Never {
                    let directory = crate::utils::display::display_path(&path);
                    let message = if staged {
                        format!(
                            "Discard BOTH index and worktree changes for {} selected staged paths in {directory} (including their unstaged edits)? (y or n)",
                            paths.len()
                        )
                    } else {
                        format!(
                            "Discard worktree changes for {} selected unstaged paths in {directory}? (y or n)",
                            paths.len()
                        )
                    };
                    self.confirm(term, message)?;
                }
                self.run_path_operation(
                    term,
                    if staged {
                        PathOperation::RestoreIndexAndWorktree
                    } else {
                        PathOperation::RestoreWorktree
                    },
                    &paths,
                    context,
                )
            }
            DiscardRequest::Branch(branch) => {
                self.confirm(term, "Really discard? (y or n)")?;
                self.execute_action(ops::branch::delete(branch), term, context)
            }
            DiscardRequest::CleanFile(path) => {
                if policy <= ConfirmDiscardOption::File {
                    self.confirm(term, "Really discard? (y or n)")?;
                }
                self.run_edit(term, &EditRequest::CleanFile(path), context)
            }
            DiscardRequest::CleanDirectory { path, paths } => {
                let request = EditRequest::CleanPaths(paths.as_ref().clone());
                self.context()
                    .operations()
                    .plan_edit(&request)
                    .map_err(Error::MutationRejected)?;
                if policy != ConfirmDiscardOption::Never {
                    self.confirm(term, format!("Delete {} selected untracked paths in {} (including files inside listed unknown directories)? (y or n)", paths.len(), crate::utils::display::display_path(&path)))?;
                }
                self.run_edit(term, &request, context)
            }
            DiscardRequest::Patch { source, selection } => {
                let staged = !matches!(source.diff_type, DiffType::WorkdirToIndex);
                if staged
                    && !self.view_model.config().general.legacy_ui
                    && policy <= ConfirmDiscardOption::File
                {
                    self.confirm(
                        term,
                        "Discard selected changes from BOTH index and worktree? (y or n)",
                    )?;
                } else if policy <= ConfirmDiscardOption::File {
                    self.confirm(term, "Really discard? (y or n)")?;
                }
                self.run_patch_edit(
                    term,
                    &source,
                    &selection,
                    if staged {
                        PatchOperation::DiscardIndexAndWorktree
                    } else {
                        PatchOperation::DiscardWorktree
                    },
                    context,
                )
            }
        }
    }

    fn block_is_current(&self, source: &Rc<DiffPresentation>) -> bool {
        !self.view_model.command_running()
            && self
                .page()
                .content
                .status()
                .is_none_or(|bg| bg.cache_is_current(source))
    }

    pub(super) fn mutate_block(
        &mut self,
        term: &mut Term,
        source: &Rc<DiffPresentation>,
        selection: &PatchSelection,
        operation: PatchOperation,
        label: &str,
        context: &ops::ActionContext,
    ) -> Result<()> {
        if !self.block_is_current(source) {
            self.display_info("Block is busy or refreshing; retry when ready");
            return Ok(());
        }
        if matches!(
            operation,
            PatchOperation::DiscardWorktree | PatchOperation::DiscardIndexAndWorktree
        ) && self.view_model.config().general.confirm_discard <= ConfirmDiscardOption::File
        {
            let scope = if matches!(operation, PatchOperation::DiscardIndexAndWorktree) {
                "BOTH index and worktree"
            } else {
                "worktree"
            };
            self.confirm(term, format!("Discard {label} from {scope}? (y or n)"))?;
        }
        // Prompt processing may deliver refreshes. Never replace the captured source.
        if !self.block_is_current(source) {
            self.display_info("Block changed while confirming; reload and choose it again");
            return Ok(());
        }
        self.run_patch_edit(term, source, selection, operation, context)
    }
}

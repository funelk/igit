//! Application adapters execute captured requests; page callbacks get no host.
use super::{Application, Error, Menu, PendingMenu, PickerState, PromptParams, Result, Term, ops};
use crate::ops::Action;

impl Application {
    pub(crate) fn execute_action(
        &mut self,
        action: Action,
        term: &mut Term,
        context: &ops::ActionContext,
    ) -> Result<()> {
        match action {
            Action::Quit => self.quit(term),
            Action::OpenMenu(menu) => self.open_menu(menu),
            Action::ToggleArg(name) => self.toggle_arg(term, name),
            Action::ReviewMutation { discard, hunk } => {
                if hunk {
                    self.review_hunk(term, context, discard)
                } else {
                    self.review_block(term, discard)
                }
            }
            Action::EditFile {
                file,
                line,
                preview,
            } => self.edit_file(term, file, line, preview),
            Action::Resolve(resolve) => {
                let action = resolve(self.context().repository())?;
                self.execute_action(action, term, context)
            }
            Action::Fail(error) => Err(error),
            Action::InfoAfter { action, message } => {
                self.execute_action(*action, term, context)?;
                self.display_info(message);
                Ok(())
            }
            Action::Confirm { message, next } => {
                self.confirm(term, message)?;
                self.execute_action(*next, term, context)
            }
            Action::PickRevision(request) => self.pick_revision(term, request, context),
            Action::StashWorktree => self.prompt_worktree_stash(term),
            Action::Command(request) => self.execute_command(term, request),
            Action::Prompt {
                prompt,
                default,
                next,
            } => {
                let value = self.prompt(
                    term,
                    &PromptParams {
                        prompt,
                        default_value: default,
                        ..Default::default()
                    },
                )?;
                self.execute_action(next(value), term, context)
            }
            Action::Discard(request) => self.discard(term, request, context),
            Action::Block {
                source,
                selection,
                operation,
                label,
            } => self.mutate_block(term, &source, &selection, operation, &label, context),
            Action::Edit(request) => self.run_edit(term, &request, context),
            Action::Paths { operation, paths } => {
                self.run_path_operation(term, operation, &paths, context)
            }
            Action::StageChanges(paths) => self.run_path_operation(
                term,
                crate::repository::operations::PathOperation::Stage,
                &paths.all(),
                context,
            ),
            Action::Patch {
                source,
                selection,
                operation,
            } => self.run_patch_edit(term, &source, &selection, operation, context),
            Action::Page(action) => action(self.page_mut()),
            Action::CopyText { text, label } => {
                match &mut self.clipboard {
                    Some(clipboard) => {
                        clipboard.set_text(text).map_err(Error::Clipboard)?;
                        self.display_info(format!("{label} copied to clipboard"));
                    }
                    None => self.display_error("Clipboard not available"),
                }
                Ok(())
            }
            Action::LoadFile { key, op } => {
                self.defer_file_action(key, op);
                Ok(())
            }
            Action::EnterMode(op) => {
                self.close_menu();
                self.view_model
                    .replace_prefix(self.view_model.config().bindings.mode_entry(&op));
                Ok(())
            }
            Action::Search(direction) => self.prompt_search(term, direction),
            Action::Transfer { target, push } => self.transfer(term, target, push),
            Action::ShowHistory { scope, graph } => self.show_history(scope, graph),
            Action::PromptHistory(default) => {
                let reference = self.prompt(
                    term,
                    &PromptParams {
                        prompt: "Log rev",
                        default_value: default,
                        ..Default::default()
                    },
                )?;
                self.show_history(
                    crate::repository::history::HistoryScope::Selected(reference),
                    false,
                )
            }
            Action::ShowStatus => {
                self.view_model.return_to_status();
                Ok(())
            }
            Action::ReviewJump { previous, file } => {
                if !self.page_mut().review_jump(previous, file) {
                    self.display_info("No further diff target in this group");
                }
                Ok(())
            }
            Action::ShowRefs => self.show_refs(),
            Action::ShowCommit { reference, target } => self.show_commit(term, reference, target),
            Action::ShowStash(reference) => self.show_stash(term, reference),
            Action::ShowBlame {
                path,
                revision,
                target,
            } => self.show_blame(term, path, revision, target),
            Action::ScrollView { down } => {
                self.close_menu();
                if down {
                    self.page_mut().scroll_view_down(1);
                } else {
                    self.page_mut().scroll_view_up(1);
                }
                Ok(())
            }
            Action::RefreshAll => self.update_pages(false),
            Action::OpenRepository => {
                self.close_menu();
                self.view_model.clear_prefix();
                self.view_model.close_help();
                self.view_model
                    .open_menu(PendingMenu::init(Menu::Repository));
                self.inhibit_close_menu();
                Ok(())
            }
            Action::RefreshRepository => {
                self.view_model.refresh_repository_info();
                self.inhibit_close_menu();
                Ok(())
            }
        }
    }
}

impl Application {
    fn show_commit(
        &mut self,
        term: &mut Term,
        r: String,
        target: Option<(String, u32)>,
    ) -> Result<()> {
        let size = term.size().map_err(Error::Term)?;
        let page = if self.async_reviews() {
            crate::view_model::detail::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().diff().clone(),
                size,
                r.clone(),
                false,
                target.clone(),
            )?
        } else {
            crate::view_model::compatibility::commit::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().repository().clone(),
                size,
                r.clone(),
                target.clone(),
            )?
        };
        self.view_model.push_page(page);
        Ok(())
    }

    fn show_stash(&mut self, term: &mut Term, stash_ref: String) -> Result<()> {
        let size = term.size().map_err(Error::Term)?;
        let page = if self.async_reviews() {
            crate::view_model::detail::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().diff().clone(),
                size,
                stash_ref.clone(),
                true,
                None,
            )?
        } else {
            crate::view_model::compatibility::stash::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().repository().clone(),
                size,
                stash_ref.clone(),
            )?
        };
        self.view_model.push_page(page);
        Ok(())
    }

    fn show_blame(
        &mut self,
        term: &mut Term,
        file_path: String,
        commit: Option<String>,
        target_line: Option<u32>,
    ) -> Result<()> {
        let page = if self.async_reviews() {
            crate::view_model::blame::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().blame().clone(),
                term.size().map_err(Error::Term)?,
                file_path.clone(),
                commit.clone(),
                target_line,
            )?
        } else {
            crate::view_model::compatibility::blame::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().repository().clone(),
                term.size().map_err(Error::Term)?,
                file_path.clone(),
                commit.clone(),
                target_line,
            )?
        };
        self.view_model.push_page(page);
        Ok(())
    }

    fn show_refs(&mut self) -> Result<()> {
        if let Some(index) = self
            .view_model
            .pages()
            .iter()
            .position(|page| page.content.refs().is_some())
        {
            self.view_model.return_to_page(index);
            return Ok(());
        }
        let size = self.view_model.page().size();
        let page = if self.view_model.config().general.background_loading {
            crate::view_model::refs::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().refs().clone(),
                size,
            )
        } else {
            crate::view_model::compatibility::refs::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                self.view_model.config().clone(),
                self.context().repository().clone(),
                size,
            )
        };
        let page = page?;
        self.view_model.return_to_status();
        self.view_model.push_page(page);
        Ok(())
    }
}

impl Application {
    fn edit_file(
        &mut self,
        term: &mut Term,
        file: String,
        line: Option<u32>,
        preview: bool,
    ) -> Result<()> {
        if preview && self.page().content.status().is_some() {
            self.page_mut().set_fold(false);
            return Ok(());
        }
        let command = ops::show::editor_command(&file, line)?;
        self.run_cmd_interactive(term, command)?;
        self.update_pages(true)
    }

    fn pick_revision(
        &mut self,
        term: &mut Term,
        request: ops::RevisionPickerRequest,
        context: &ops::ActionContext,
    ) -> Result<()> {
        let ops::RevisionPickerRequest {
            prompt,
            default,
            menu,
            branches_only,
            exclude_current,
            next,
        } = request;

        let args = self
            .view_model
            .pending_menu()
            .as_ref()
            .filter(|pending| Some(pending.menu) == menu)
            .map_or_else(Vec::new, |pending| pending.args());
        let picker = if self.async_reviews() {
            PickerState::repository_refs(
                self.context().refs().clone(),
                prompt,
                default,
                branches_only,
                exclude_current,
            )
        } else {
            let refs = if branches_only {
                crate::repository::git::branches(self.context().repository(), None)?
            } else {
                crate::repository::git::branches_tags(self.context().repository())?
            };
            let exclude_ref = if exclude_current {
                crate::repository::git::head_ref(self.context().repository())?
            } else {
                None
            };
            let params = crate::view_model::picker::PickerParams {
                prompt: prompt.into(),
                refs: &refs,
                exclude_ref,
                default,
                allow_custom_input: !branches_only,
            };
            if branches_only {
                PickerState::with_branches(params)
            } else {
                PickerState::with_refs(params)
            }
        };
        let picked = self.pick(term, picker)?;
        if let Some(picked) = picked {
            self.execute_action(next(picked.display().to_owned(), args), term, context)?;
        }
        Ok(())
    }

    fn prompt_worktree_stash(&mut self, term: &mut Term) -> Result<()> {
        if !self.page().has_worktree_changes() {
            return Err(Error::StashWorkTreeEmpty);
        }
        let message = self.prompt(
            term,
            &PromptParams {
                prompt: "Stash message",
                ..Default::default()
            },
        )?;
        let args = self
            .view_model
            .pending_menu()
            .as_ref()
            .filter(|pending| pending.menu == Menu::Stash)
            .map_or_else(Vec::new, |pending| pending.args());
        let ignored = args.iter().any(|arg| arg == "--all");
        let untracked = ignored || args.iter().any(|arg| arg == "--include-untracked");
        self.run_worktree_stash(term, message, untracked, ignored)
    }

    fn execute_command(&mut self, term: &mut Term, request: ops::CommandRequest) -> Result<()> {
        let menu = match &request {
            ops::CommandRequest::Interactive { menu, .. }
            | ops::CommandRequest::Background { menu, .. } => menu,
        };
        let args = self
            .view_model
            .pending_menu()
            .as_ref()
            .filter(|pending| Some(pending.menu) == *menu)
            .map_or_else(Vec::new, |pending| pending.args());
        match request {
            ops::CommandRequest::Interactive { build, .. } => {
                self.run_cmd_interactive(term, build(&args))
            }
            ops::CommandRequest::Background { build, guard, .. } => {
                let plan = crate::repository::operations::OperationPlan::commands(build(&args))
                    .with_guard(guard);
                self.run_operation_plan(term, plan)
            }
        }
    }
}

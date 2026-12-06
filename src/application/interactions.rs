//! Application-owned interaction transitions and prompt lifecycle.
use super::{Application, PendingMenu, PromptParams, Result, Term, ops};
use crate::view_model::document::item::ItemData;

impl Application {
    pub(super) fn quit(&mut self, term: &mut Term) -> Result<()> {
        let menu = self
            .view_model
            .pending_menu()
            .as_ref()
            .map(|pending_menu| pending_menu.menu);

        if menu == self.view_model.config().root_menu() {
            if self.view_model.pages().len() == 1 || !self.view_model.config().general.legacy_ui {
                if self.view_model.config().general.confirm_quit.enabled {
                    self.confirm(term, "Really quit? (y or n)")?;
                };

                self.view_model.request_quit();
            } else {
                self.view_model.pop_page();
            }
        }

        Ok(())
    }

    pub(super) fn open_menu(&mut self, submenu: crate::ops::command::Menu) -> Result<()> {
        let from_repository = self
            .view_model
            .pending_menu()
            .as_ref()
            .is_some_and(|m| m.menu == crate::ops::command::Menu::Repository);
        let target = if from_repository
            && matches!(
                submenu,
                crate::ops::command::Menu::Push | crate::ops::command::Menu::Fetch
            ) {
            let head = self
                .context()
                .repository()
                .head()
                .map_err(|e| crate::error::Error::MutationRejected(e.to_string()))?;
            if !head.is_branch() {
                return Err(crate::error::Error::MutationRejected(
                    "Choose a local branch before transferring detached HEAD".into(),
                ));
            }
            let name = head
                .shorthand()
                .map_err(|e| crate::error::Error::MutationRejected(e.to_string()))?
                .to_string();
            Some(ItemData::Reference {
                prefix: "",
                kind: crate::repository::refs::Reference::Head(name),
            })
        } else {
            None
        };
        let mut menu = PendingMenu::init(submenu);
        menu.target = target;
        self.view_model.open_menu(menu);
        self.inhibit_close_menu();
        Ok(())
    }

    pub(super) fn toggle_arg(&mut self, term: &mut Term, arg_name: String) -> Result<()> {
        let argument_prompt = self.view_model.toggle_argument(&arg_name);
        // Modern parameter editors return to the form with other options intact.
        if !self.view_model.config().general.legacy_ui {
            self.inhibit_close_menu();
        }
        if let Some((display, default)) = argument_prompt {
            let arg = self.prompt(
                term,
                &PromptParams {
                    prompt: display,
                    default_value: default,
                    hide_menu: false,
                },
            )?;

            self.view_model.set_argument(&arg_name, &arg)?;
        }

        self.inhibit_close_menu();
        Ok(())
    }

    pub(super) fn review_hunk(
        &mut self,
        term: &mut Term,
        context: &ops::ActionContext,
        discard: bool,
    ) -> Result<()> {
        let Some(target) = self.page().review_hunk_target() else {
            self.display_info("Select a changed hunk first");
            return Ok(());
        };
        let op = if discard {
            super::Op::Discard
        } else {
            super::Op::ToggleStage
        };
        let source = match &target {
            ItemData::Hunk { diff, .. } => diff,
            _ => unreachable!(),
        };
        if self.view_model.command_running()
            || self
                .page()
                .content
                .status()
                .is_some_and(|bg| !bg.cache_is_current(source))
        {
            self.display_info("Hunk is busy or refreshing; retry when ready");
            return Ok(());
        }
        if let Some(action) = op.implementation().get_action(&target) {
            self.execute_action(action, term, context)?;
        }
        Ok(())
    }

    pub(super) fn review_block(&mut self, term: &mut Term, discard: bool) -> Result<()> {
        if self.page().review_block_target().is_none() {
            self.display_info("Select a changed block first");
            return Ok(());
        }
        self.page_mut().focus_review_block();
        self.redraw_now(term)?;
        self.handle_op(
            if discard {
                super::Op::Discard
            } else {
                super::Op::ToggleStage
            },
            term,
        )
    }
}

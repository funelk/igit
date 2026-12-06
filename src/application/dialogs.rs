use super::{
    Application, Cow, Error, Menu, PendingMenu, PickerData, PickerState, Result, Term, ops, prompt,
    text_input,
};

impl Application {
    pub fn hide_menu(&mut self) {
        self.view_model.hide_menu();
    }

    pub(super) fn unhide_menu(&mut self) {
        self.view_model.unhide_menu();
    }

    pub(crate) fn prompt(&mut self, term: &mut Term, params: &PromptParams) -> Result<String> {
        let prompt_text = if let Some(default) = params.default_value.as_ref() {
            format!("{} (default {}):", params.prompt, default).into()
        } else {
            format!("{}:", params.prompt).into()
        };

        if params.hide_menu {
            self.hide_menu();
        }

        self.view_model.begin_prompt(prompt::PromptData {
            prompt_text,
            kind: prompt::PromptKind::Input,
        });
        let result = self.handle_prompt(term, params);

        self.unhide_menu();
        self.view_model.end_prompt();

        result
    }

    pub(super) fn handle_prompt(
        &mut self,
        term: &mut Term,
        params: &PromptParams,
    ) -> Result<String> {
        self.update(term, None)?;
        self.redraw_now(term)?;

        loop {
            self.poll_interaction(term)?;

            if self.view_model.prompt().state.status == text_input::Status::Done {
                return Ok(self.prompt_result(params));
            } else if self.view_model.prompt().state.status == text_input::Status::Aborted {
                return Err(Error::PromptAborted);
            }
        }
    }

    pub fn confirm(&mut self, term: &mut Term, prompt: impl Into<Cow<'static, str>>) -> Result<()> {
        self.hide_menu();
        self.view_model.begin_prompt(prompt::PromptData {
            prompt_text: prompt.into(),
            kind: prompt::PromptKind::Confirmation,
        });

        let result = self.handle_confirm(term);

        self.unhide_menu();
        self.view_model.end_prompt();

        result
    }

    pub(super) fn handle_confirm(&mut self, term: &mut Term) -> Result<()> {
        self.update(term, None)?;
        self.redraw_now(term)?;
        loop {
            self.poll_interaction(term)?;

            if self.view_model.prompt().state.status == text_input::Status::Aborted {
                return Err(Error::PromptAborted);
            }
            match self.view_model.prompt().state.value.as_str() {
                "y" => {
                    return Ok(());
                }
                "" => (),
                _ => {
                    return Err(Error::PromptAborted);
                }
            }
        }
    }

    /// Show a picker and wait for user to select an item or cancel.
    ///
    /// Returns:
    /// - `Ok(Some(data))` - User selected an item
    /// - `Ok(None)` - User cancelled (Esc or Ctrl-C)
    /// - `Err(e)` - An error occurred
    ///
    /// # Example
    /// ```ignore
    /// let items = vec![
    ///     PickerItem::new("main", PickerData::Item("main".to_string())),
    ///     PickerItem::new("develop", PickerData::Item("develop".to_string())),
    /// ];
    /// let picker = PickerState::new("Select branch", items, false);
    ///
    /// match app.pick(term, picker)? {
    ///     Some(PickerData::Item(name)) => {
    ///         // User selected a branch
    ///         println!("Selected: {}", name);
    ///     }
    ///     Some(PickerData::CustomInput(_)) => {
    ///         // Should not happen when allow_custom_input is false
    ///     }
    ///     None => {
    ///         // User cancelled
    ///         println!("Cancelled");
    ///     }
    /// }
    /// ```
    pub fn pick(
        &mut self,
        term: &mut Term,
        picker_state: PickerState,
    ) -> Result<Option<PickerData>> {
        self.page_mut().cover();
        self.view_model.begin_picker(picker_state);
        let result = self.handle_picker(term);

        self.view_model.end_picker();
        self.page_mut().activate();

        result
    }

    pub(super) fn handle_picker(&mut self, term: &mut Term) -> Result<Option<PickerData>> {
        self.update(term, None)?;
        self.redraw_now(term)?;

        loop {
            self.poll_interaction(term)?;

            if let Some(picker) = self.view_model.picker() {
                if picker.is_done() {
                    // User selected an item
                    return Ok(picker.selected().map(|item| item.data.clone()));
                } else if picker.is_cancelled() {
                    // User cancelled - this is not an error
                    return Ok(None);
                }
            }
        }
    }

    /// Modal input shares the ordinary update pump, including idle background ticks.
    fn poll_interaction(&mut self, term: &mut Term) -> Result<()> {
        let event = if term.poll_event(std::time::Duration::from_millis(16))? {
            Some(term.read_event()?)
        } else {
            None
        };
        self.update(term, event)
    }
}
impl Application {
    fn prompt_result(&self, params: &PromptParams) -> String {
        let input = self.view_model.prompt().state.value.as_str();
        if input.is_empty() {
            params.default_value.clone().unwrap_or_default()
        } else {
            input.to_owned()
        }
    }
}

pub(crate) struct PromptParams {
    pub prompt: &'static str,
    pub default_value: Option<String>,
    pub hide_menu: bool,
}

impl Default for PromptParams {
    fn default() -> Self {
        Self {
            prompt: "",
            default_value: None,
            hide_menu: true,
        }
    }
}

// Workflow argument defaults are application policy, not menu data ownership.
impl PendingMenu {
    pub fn init(menu: Menu) -> Self {
        Self {
            menu,
            is_hidden: false,
            target: None,
            args: match menu {
                Menu::Root | Menu::Repository => vec![],
                Menu::Branch => ops::branch::init_args(),
                Menu::Commit => ops::commit::init_args(),
                Menu::Fetch => ops::fetch::init_args(),
                Menu::Help => vec![],
                Menu::Log => ops::log::init_args(),
                Menu::Merge => ops::merge::init_args(),
                Menu::Pull => ops::pull::init_args(),
                Menu::Push => ops::push::init_args(),
                Menu::Rebase => ops::rebase::init_args(),
                Menu::Remote => vec![],
                Menu::Reset => ops::reset::init_args(),
                Menu::Revert => ops::revert::init_args(),
                Menu::CherryPick => ops::cherry_pick::init_args(),
                Menu::Stash => ops::stash::init_args(),
            }
            .into_iter()
            .map(|arg| (Cow::from(arg.arg), arg))
            .collect(),
        }
    }
}

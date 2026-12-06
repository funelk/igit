//! TUI and page presentation state. Repository work is injected through services.
pub(crate) mod blame;
pub(crate) mod commands;
pub(crate) mod compatibility;
pub(crate) mod detail;
pub(crate) mod graph;
pub(crate) mod groups;
pub(crate) mod menu;
pub(crate) mod page;
mod query_retry;
pub(crate) mod refs;
pub(crate) mod status;
pub(crate) mod syntax;

pub(crate) mod interaction;
pub(crate) mod repository_info;

pub(crate) mod document;
pub(crate) mod feedback;
pub(crate) mod format;
pub mod picker;
pub(crate) mod prompt;
pub(crate) mod text_input;

use crate::{
    config::Config, ops::command::Menu, repository::RepositoryActivity,
    view_model::feedback::CmdLog, view_model::menu::PendingMenu, view_model::page::PageViewModel,
    view_model::picker::PickerState,
};
use crossterm::event::{KeyCode, KeyModifiers};
use std::sync::Arc;

/// Presentation state shared by the TUI: pages, interactions and feedback.
pub(crate) struct TuiViewModel {
    activity: RepositoryActivity,
    config: Arc<Config>,
    commands: commands::CommandPresentation,
    pending_keys: Vec<(KeyModifiers, KeyCode)>,
    quit: bool,
    repository_info: crate::view_model::repository_info::RepositoryInfo,
    pages: Vec<PageViewModel>,
    pending_menu: Option<PendingMenu>,
    home_menu: Option<Menu>,
    help_open: bool,
    help_scroll: usize,
    workflow_parent: Option<Vec<(KeyModifiers, KeyCode)>>,
    current_cmd_log: CmdLog,
    prompt: prompt::Prompt,
    picker: Option<PickerState>,
    needs_redraw: bool,
    menu_revision: u64,
    prefix_revision: u64,
    inhibit_close_menu: bool,
}

impl TuiViewModel {
    pub(crate) fn interaction_owner(&self) -> crate::view_model::interaction::InteractionOwner {
        use crate::view_model::interaction::InteractionOwner;
        if self.help_open {
            InteractionOwner::Help
        } else if self.picker.is_some() {
            InteractionOwner::Picker
        } else if self.prompt.state.focused {
            InteractionOwner::Prompt
        } else if self.workflow_panel_open() {
            InteractionOwner::Workflow
        } else if !self.pending_keys.is_empty() {
            InteractionOwner::Prefix
        } else {
            InteractionOwner::Document
        }
    }

    pub(crate) fn action_target(&self) -> &crate::view_model::document::item::ItemData {
        self.pending_menu
            .as_ref()
            .and_then(|m| m.target.as_ref())
            .unwrap_or(&self.pages.last().unwrap().get_selected_item().data)
    }

    /// Derived ownership shared by rendering and input; no duplicate mode state.
    pub(crate) fn workflow_panel_open(&self) -> bool {
        !self.config.general.legacy_ui
            && self
                .pending_menu
                .as_ref()
                .is_some_and(|m| !m.is_hidden && !matches!(m.menu, Menu::Root | Menu::Help))
    }

    pub(crate) fn command_running(&self) -> bool {
        self.activity.is_busy()
    }
}

impl TuiViewModel {
    pub(crate) fn new(
        config: Arc<Config>,
        activity: RepositoryActivity,
        repository_info: repository_info::RepositoryInfo,
        pages: Vec<PageViewModel>,
        home_menu: Option<Menu>,
    ) -> Self {
        Self {
            config,
            activity,
            repository_info,
            pages,
            home_menu,
            pending_menu: home_menu.map(PendingMenu::init),
            commands: Default::default(),
            pending_keys: vec![],
            quit: false,
            current_cmd_log: CmdLog::new(),
            prompt: prompt::Prompt::new(),
            picker: None,
            needs_redraw: true,
            menu_revision: 0,
            prefix_revision: 0,
            help_open: false,
            help_scroll: 0,
            workflow_parent: None,
            inhibit_close_menu: false,
        }
    }

    pub(crate) fn config(&self) -> &Arc<Config> {
        &self.config
    }

    pub(crate) fn commands(&self) -> &commands::CommandPresentation {
        &self.commands
    }

    pub(crate) fn install_commands(&mut self, commands: commands::CommandPresentation) {
        self.commands = commands;
    }

    pub(crate) fn pending_keys(&self) -> &[(KeyModifiers, KeyCode)] {
        &self.pending_keys
    }

    pub(crate) fn pending_menu(&self) -> &Option<PendingMenu> {
        &self.pending_menu
    }

    pub(crate) fn pages(&self) -> &[PageViewModel] {
        &self.pages
    }

    pub(crate) fn page(&self) -> &PageViewModel {
        self.pages.last().expect("No page")
    }

    pub(crate) fn page_mut(&mut self) -> &mut PageViewModel {
        self.pages.last_mut().expect("No page")
    }

    pub(crate) fn push_page(&mut self, page: PageViewModel) {
        if let Some(previous) = self.pages.last_mut() {
            previous.cover();
        }
        self.pages.push(page);
    }

    pub(crate) fn return_to_page(&mut self, index: usize) {
        let keep = index.saturating_add(1);
        if keep < self.pages.len() {
            self.pages.truncate(keep);
            if let Some(page) = self.pages.last_mut() {
                page.activate();
            }
        }
    }

    pub(crate) fn return_to_status(&mut self) {
        self.return_to_page(0);
    }

    pub(crate) fn pop_page(&mut self) {
        if self.pages.len() > 1 {
            self.pages.pop();
            self.page_mut().activate();
        }
    }

    pub(crate) fn should_quit(&self) -> bool {
        self.quit
    }

    pub(crate) fn request_quit(&mut self) {
        self.quit = true;
    }

    pub(crate) fn needs_redraw(&self) -> bool {
        self.needs_redraw
    }

    pub(crate) fn request_redraw(&mut self) {
        self.needs_redraw = true;
    }

    pub(crate) fn frame_drawn(&mut self) {
        self.needs_redraw = false;
    }

    pub(crate) fn interaction_revision(&self) -> (u64, u64) {
        (self.menu_revision, self.prefix_revision)
    }

    pub(crate) fn current_cmd_log(&self) -> &CmdLog {
        &self.current_cmd_log
    }

    pub(crate) fn clear_feedback(&mut self) {
        self.current_cmd_log.clear();
    }

    pub(crate) fn push_feedback(&mut self, entry: feedback::CmdLogEntry) {
        self.current_cmd_log.push(entry);
    }

    pub(crate) fn log_command(
        &mut self,
        command: &std::process::Command,
    ) -> std::sync::Arc<std::sync::RwLock<feedback::CmdLogEntry>> {
        self.current_cmd_log.push_cmd(command)
    }

    pub(crate) fn repository_info(&self) -> &repository_info::RepositoryInfo {
        &self.repository_info
    }

    pub(crate) fn refresh_repository_info(&mut self) {
        self.repository_info.refresh();
    }

    pub(crate) fn poll_repository_info(&mut self) -> bool {
        self.repository_info.poll()
    }

    #[cfg(test)]
    pub(crate) fn repository_closed(&self) -> bool {
        self.activity.is_closed()
    }

    pub(crate) fn prompt(&self) -> &prompt::Prompt {
        &self.prompt
    }

    pub(crate) fn begin_prompt(&mut self, data: prompt::PromptData) {
        self.prompt.set(data);
    }

    pub(crate) fn end_prompt(&mut self) {
        self.prompt.reset();
    }

    pub(crate) fn handle_prompt_key(&mut self, key: crossterm::event::KeyEvent) {
        self.prompt.state.handle_key_event(key);
    }

    pub(crate) fn picker(&self) -> &Option<PickerState> {
        &self.picker
    }

    pub(crate) fn begin_picker(&mut self, picker: PickerState) {
        self.picker = Some(picker);
    }

    pub(crate) fn end_picker(&mut self) {
        self.picker = None;
    }

    pub(crate) fn help_open(&self) -> bool {
        self.help_open
    }

    pub(crate) fn help_scroll(&self) -> usize {
        self.help_scroll
    }

    pub(crate) fn open_help(&mut self) {
        self.clear_prefix();
        self.close_menu();
        self.help_open = true;
        self.help_scroll = 0;
    }

    pub(crate) fn close_help(&mut self) {
        self.help_open = false;
    }

    pub(crate) fn scroll_help(&mut self, delta: isize) {
        self.help_scroll = self.help_scroll.saturating_add_signed(delta);
    }

    pub(crate) fn help_start(&mut self) {
        self.help_scroll = 0;
    }

    pub(crate) fn help_end(&mut self) {
        self.help_scroll = usize::MAX;
    }

    pub(crate) fn clamp_help_scroll(&mut self, max: usize) {
        self.help_scroll = self.help_scroll.min(max);
    }

    pub(crate) fn replace_prefix(&mut self, keys: Vec<(KeyModifiers, KeyCode)>) {
        self.pending_keys = keys;
        self.prefix_revision = self.prefix_revision.wrapping_add(1);
    }

    pub(crate) fn clear_prefix(&mut self) {
        self.pending_keys.clear();
        self.prefix_revision = self.prefix_revision.wrapping_add(1);
    }

    pub(crate) fn push_prefix_key(&mut self, key: (KeyModifiers, KeyCode)) {
        self.pending_keys.push(key);
    }

    pub(crate) fn pop_prefix_key(&mut self) {
        self.pending_keys.pop();
        self.prefix_revision = self.prefix_revision.wrapping_add(1);
    }

    pub(crate) fn remember_workflow_parent(
        &mut self,
        parent: Option<Vec<(KeyModifiers, KeyCode)>>,
    ) {
        self.workflow_parent = parent;
    }

    pub(crate) fn take_workflow_parent(&mut self) -> Option<Vec<(KeyModifiers, KeyCode)>> {
        self.workflow_parent.take()
    }

    pub(crate) fn close_menu(&mut self) {
        self.menu_revision = self.menu_revision.wrapping_add(1);
        self.pending_menu = self.home_menu.map(PendingMenu::init);
    }

    pub(crate) fn open_menu(&mut self, menu: PendingMenu) {
        self.menu_revision = self.menu_revision.wrapping_add(1);
        self.pending_menu = Some(menu);
    }

    pub(crate) fn hide_menu(&mut self) {
        if let Some(menu) = &mut self.pending_menu {
            menu.is_hidden = true;
        }
    }

    pub(crate) fn unhide_menu(&mut self) {
        if let Some(menu) = &mut self.pending_menu {
            menu.is_hidden = false;
        }
    }

    pub(crate) fn keep_menu_open(&mut self) {
        self.inhibit_close_menu = true;
    }

    pub(crate) fn finish_command(&mut self) {
        if !std::mem::take(&mut self.inhibit_close_menu) {
            self.close_menu();
        }
    }

    pub(crate) fn suspend_status_reads(&mut self) -> crate::Result<()> {
        for page in &mut self.pages {
            if let Some(bg) = page.content.status_mut() {
                bg.suspend();
                page.refresh(false)?;
            }
        }
        Ok(())
    }

    pub(crate) fn resume_status_reads(&mut self) {
        for page in &mut self.pages {
            if let Some(bg) = page.content.status_mut() {
                bg.resume();
            }
        }
    }

    pub(crate) fn refresh_pages(&mut self, acted: bool) -> crate::Result<()> {
        let top = self.pages.len().saturating_sub(1);
        for (i, page) in self.pages.iter_mut().enumerate() {
            page.refresh(acted && i == top)?;
        }
        self.request_redraw();
        Ok(())
    }

    pub(crate) fn resize_pages(&mut self, width: u16, height: u16) -> crate::Result<()> {
        for page in &mut self.pages {
            page.resize(width, height)?;
        }
        self.request_redraw();
        Ok(())
    }

    pub(crate) fn shutdown(&mut self) {
        self.repository_info.cancel();
        self.pages.clear();
        self.quit = true;
    }
}

impl TuiViewModel {
    pub(crate) fn workflow_has_parent(&self) -> bool {
        self.workflow_parent.is_some()
    }

    pub(crate) fn toggle_argument(&mut self, name: &str) -> Option<(&'static str, Option<String>)> {
        let menu = self.pending_menu.as_mut()?;
        let arg = menu.args.get_mut(name)?;
        let prompt = if arg.is_active() {
            arg.unset();
            None
        } else if arg.expects_value() {
            Some((arg.display, arg.default_as_string()))
        } else {
            arg.set("").expect("flag accepts an empty value");
            None
        };
        if menu.args.get(name).is_some_and(|arg| arg.is_active()) {
            let other = match name {
                "--force" => Some("--force-with-lease"),
                "--force-with-lease" => Some("--force"),
                _ => None,
            };
            if let Some(other) = other.and_then(|other| menu.args.get_mut(other)) {
                other.unset();
            }
        }
        prompt
    }

    pub(crate) fn set_argument(&mut self, name: &str, value: &str) -> crate::Result<()> {
        if let Some(menu) = &mut self.pending_menu
            && let Some(arg) = menu.args.get_mut(name)
        {
            arg.set(value)?;
        }
        Ok(())
    }

    pub(crate) fn poll_picker(&mut self) -> bool {
        self.picker.as_mut().is_some_and(PickerState::poll)
    }

    pub(crate) fn handle_picker_key(&mut self, key: crossterm::event::KeyEvent) {
        if key.kind != crossterm::event::KeyEventKind::Press {
            return;
        }
        if let Some(picker) = &mut self.picker {
            let bindings = &self.config.picker_bindings;
            let combo = vec![(key.modifiers, key.code)];
            if bindings.next.iter().any(|b| b == &combo) {
                picker.next();
            } else if bindings.previous.iter().any(|b| b == &combo) {
                picker.previous();
            } else if bindings.done.iter().any(|b| b == &combo) {
                picker.done();
            } else if bindings.cancel.iter().any(|b| b == &combo) {
                picker.cancel();
            } else {
                picker.input_state.handle_key_event(key);
                picker.update_filter();
            }
        }
    }
}
#[cfg(test)]
impl TuiViewModel {
    pub(crate) fn test_commands_mut(&mut self) -> &mut commands::CommandPresentation {
        &mut self.commands
    }

    pub(crate) fn test_prompt_mut(&mut self) -> &mut prompt::Prompt {
        &mut self.prompt
    }
}

impl TuiViewModel {
    pub(crate) fn log_command_output(
        &mut self,
        command: &std::process::Command,
        output: std::borrow::Cow<'static, str>,
    ) {
        self.current_cmd_log.push_cmd_with_output(command, output);
    }
}

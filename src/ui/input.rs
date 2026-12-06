//! Key/mouse decoding mutates presentation state and emits typed commands only.
use super::FrameState;
use crate::{
    Result,
    ops::command::{Menu, Op},
    view_model::{TuiViewModel, feedback::CmdLogEntry, page::PageViewModel},
};
use crossterm::event::{
    self, Event, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

pub(crate) struct InputCommand {
    pub op: Op,
    pub workflow_parent: Option<Vec<(KeyModifiers, KeyCode)>>,
}

pub(super) struct Input<'a> {
    view_model: &'a mut TuiViewModel,
    surface: &'a mut FrameState,
    height: u16,
    commands: Vec<InputCommand>,
}
impl<'a> Input<'a> {
    pub fn new(view_model: &'a mut TuiViewModel, surface: &'a mut FrameState, height: u16) -> Self {
        Self {
            view_model,
            surface,
            height,
            commands: Vec::new(),
        }
    }

    pub fn process(mut self, event: Event) -> Result<Vec<InputCommand>> {
        self.handle_event(event)?;
        Ok(self.commands)
    }

    fn page(&self) -> &PageViewModel {
        self.view_model.page()
    }

    fn page_mut(&mut self) -> &mut PageViewModel {
        self.view_model.page_mut()
    }

    fn emit(&mut self, op: Op) {
        self.emit_with_parent(op, None);
    }

    fn emit_with_parent(&mut self, op: Op, workflow_parent: Option<Vec<(KeyModifiers, KeyCode)>>) {
        self.commands.push(InputCommand {
            op,
            workflow_parent,
        });
    }

    fn info(&mut self, message: &'static str) {
        self.view_model
            .push_feedback(CmdLogEntry::Info(message.into()));
    }

    pub fn handle_event(&mut self, event: Event) -> Result<()> {
        if self.view_model.pages().is_empty() {
            return Ok(());
        }
        match event {
            Event::Resize(w, h) => {
                self.surface.invalidate();
                let content_height =
                    h.saturating_sub(if self.view_model.config().general.status_bar {
                        h.min(1)
                    } else {
                        0
                    });
                self.view_model.resize_pages(w, content_height)?;

                self.view_model.request_redraw();
                Ok(())
            }
            Event::Mouse(ref mouse) => {
                if self.view_model.config().general.mouse_support
                    && self.handle_mouse_input(mouse)?
                {
                    self.view_model.request_redraw();
                }
                Ok(())
            }
            Event::Key(mut key) => {
                if !self.view_model.command_running() {
                    self.view_model.clear_feedback();
                }

                // The character received in the KeyEvent changes as shift is pressed,
                // e.g. '/' becomes '?' on a US keyboard. So just ignore SHIFT.
                let shifted_n =
                    key.code == KeyCode::Char('n') && key.modifiers.contains(KeyModifiers::SHIFT);
                key.modifiers = key.modifiers.difference(KeyModifiers::SHIFT);

                if self.view_model.interaction_owner()
                    == crate::view_model::interaction::InteractionOwner::Help
                {
                    self.handle_key_input(key)?;
                } else if self.view_model.picker().is_some() {
                    self.view_model.handle_picker_key(key);
                } else if self.view_model.prompt().state.focused {
                    self.view_model.handle_prompt_key(key);
                } else {
                    if shifted_n {
                        key.code = KeyCode::Char('N');
                    }
                    self.handle_key_input(key)?;
                }

                self.view_model.request_redraw();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn handle_key_input(&mut self, mut key: event::KeyEvent) -> Result<()> {
        if key.kind != event::KeyEventKind::Press {
            return Ok(());
        }

        if self.handle_search_key(key)? {
            return Ok(());
        }

        if self.view_model.config().general.case_insensitive_bindings {
            if let KeyCode::Char(ch) = &mut key.code {
                *ch = ch.to_ascii_lowercase();
            }
            key.modifiers.remove(KeyModifiers::SHIFT);
        }
        if self.view_model.help_open() {
            return self.handle_help_key(key);
        }

        if self.handle_context_key(key)? {
            return Ok(());
        }

        if key.code == KeyCode::Backspace
            && self.view_model.pending_keys().is_empty()
            && self
                .view_model
                .pending_menu()
                .as_ref()
                .is_some_and(|m| Some(m.menu) != self.view_model.config().root_menu())
        {
            let parent = self.view_model.take_workflow_parent();
            self.view_model.close_menu();
            if let Some(parent) = parent {
                self.view_model.replace_prefix(parent);
            }
            return Ok(());
        }
        if self.handle_workflow_key(key) {
            return Ok(());
        }

        if self.handle_prefix_key(key) {
            return Ok(());
        }

        self.dispatch_binding_key(key)
    }

    pub(super) fn handle_mouse_input(&mut self, mouse: &MouseEvent) -> Result<bool> {
        if self.handle_footer_key_mouse(mouse)? {
            return Ok(true);
        }

        if self.handle_input_overlay_mouse(mouse)? {
            return Ok(true);
        }

        if self.handle_help_mouse(mouse) {
            return Ok(true);
        }

        if self.handle_command_panel_mouse(mouse)? {
            return Ok(true);
        }

        if self.view_model.picker().is_none()
            && !self.view_model.prompt().state.focused
            && Some(mouse.row) == self.surface.footer_row()
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
        {
            if let Some(op) = self
                .surface
                .footer_hits()
                .iter()
                .find(|(start, end, _)| (*start..*end).contains(&mouse.column))
                .map(|(_, _, op)| op.clone())
            {
                self.emit(op);
            }
            return Ok(true);
        }
        if self.view_model.picker().is_some()
            || self.view_model.prompt().state.focused
            || self
                .view_model
                .pending_menu()
                .as_ref()
                .is_some_and(|m| Some(m.menu) != self.view_model.config().root_menu())
        {
            return Ok(false);
        }
        if Some(mouse.row) == self.surface.footer_row() {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                let action = self
                    .surface
                    .footer_hits()
                    .iter()
                    .find(|(start, end, _)| (*start..*end).contains(&mouse.column))
                    .map(|(_, _, op)| op.clone());
                if let Some(op) = action {
                    self.emit(op);
                }
            }
            return Ok(true);
        }
        if mouse.row >= self.page().size().1 {
            return Ok(false);
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let click_y = mouse.row as usize;
                let on_text = self.view_model.config().general.legacy_ui
                    || self.surface.previous_frame().as_ref().is_some_and(|frame| {
                        frame
                            .cells
                            .get(mouse.row as usize * frame.width as usize + mouse.column as usize)
                            .is_some_and(|cell| cell.continuation || !cell.symbol.trim().is_empty())
                    });
                if on_text && let Some(group) = self.page().group_at_viewport_row(click_y) {
                    self.page_mut().focus_group(group);
                    return Ok(true);
                }
                if on_text && self.page_mut().click_review_side(mouse.column, click_y) {
                    return Ok(true);
                }
                if on_text && self.page().is_valid_viewport_line(click_y) {
                    self.page_mut().cancel_review_jump();
                    self.page_mut().move_cursor_to_viewport_line(click_y);
                    if self.page().get_selected_item().data.is_section() {
                        self.emit(Op::ToggleSection);
                    }
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                let click_y = mouse.row as usize;
                if self.page_mut().click_review_side(mouse.column, click_y) {
                    return Ok(true);
                }
                if self.page().is_valid_viewport_line(click_y) {
                    self.page_mut().cancel_review_jump();
                    self.page_mut().move_cursor_to_viewport_line(click_y);
                    self.emit(Op::Show);
                }
            }
            MouseEventKind::ScrollUp => {
                let scroll_lines = self.view_model.config().general.mouse_scroll_lines;
                if scroll_lines > 0 {
                    self.page_mut().scroll_view_up(scroll_lines);
                }
            }
            MouseEventKind::ScrollDown => {
                let scroll_lines = self.view_model.config().general.mouse_scroll_lines;
                if scroll_lines > 0 {
                    self.page_mut().scroll_view_down(scroll_lines);
                }
            }
            _ => return Ok(false),
        }

        Ok(true)
    }

    fn handle_search_key(&mut self, key: event::KeyEvent) -> Result<bool> {
        // Search owns n/N and Esc before command letters are case-folded.
        // Prompts, pickers, Help and prefixes keep priority.
        if self.page().get_search_matcher().is_some()
            && !self.view_model.help_open()
            && self.view_model.pending_keys().is_empty()
            && self
                .view_model
                .pending_menu()
                .as_ref()
                .is_none_or(|m| Some(m.menu) == self.view_model.config().root_menu())
            && key.modifiers.is_empty()
        {
            match key.code {
                KeyCode::Esc => {
                    self.emit(Op::SearchClear);
                    return Ok(true);
                }
                KeyCode::Char('n') => {
                    self.emit(Op::SearchNext);
                    return Ok(true);
                }
                KeyCode::Char('N') => {
                    self.emit(Op::SearchPrevious);
                    return Ok(true);
                }
                _ => (),
            }
        }
        Ok(false)
    }

    fn handle_help_key(&mut self, key: event::KeyEvent) -> Result<()> {
        let help_rows = super::help_panel::page_rows(
            self.height
                .saturating_sub(u16::from(self.view_model.config().general.status_bar)),
        )
        .max(1);
        if key.code == KeyCode::Esc {
            self.view_model.close_help();
            self.view_model.clear_prefix();
            return Ok(());
        }
        let mut proposed = self.view_model.pending_keys().to_vec();
        proposed.push((key.modifiers, key.code));
        let candidates = self
            .view_model
            .config()
            .bindings
            .match_bindings(&Menu::Root, &proposed)
            .filter(|binding| matches!(binding.op, Op::KeyMenu | Op::OpenMenu(Menu::Help)))
            .collect::<Vec<_>>();
        if let Some(binding) = candidates.iter().find(|binding| binding.keys == proposed) {
            let commands = binding.op == Op::KeyMenu;
            self.view_model.close_help();
            self.view_model
                .replace_prefix(if commands { proposed } else { vec![] });
            return Ok(());
        }
        if !candidates.is_empty() {
            self.view_model.replace_prefix(proposed);
            return Ok(());
        }
        self.view_model.clear_prefix();
        match key.code {
            KeyCode::Char('q') => self.view_model.close_help(),
            KeyCode::Down | KeyCode::Char('j') => self.view_model.scroll_help(1),
            KeyCode::Up | KeyCode::Char('k') => self.view_model.scroll_help(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => {
                self.view_model.scroll_help(help_rows as isize)
            }
            KeyCode::PageUp => self.view_model.scroll_help(-(help_rows as isize)),
            KeyCode::Home => self.view_model.help_start(),
            KeyCode::End => self.view_model.help_end(),
            _ => (),
        }
        Ok(())
    }

    fn handle_context_key(&mut self, key: event::KeyEvent) -> Result<bool> {
        let commands_root = self
            .view_model
            .config()
            .bindings
            .is_mode_root(self.view_model.pending_keys(), &Op::KeyMenu);
        if !self.view_model.config().general.legacy_ui
            && (self.view_model.pending_keys().is_empty() || commands_root)
            && self
                .view_model
                .pending_menu()
                .as_ref()
                .is_none_or(|m| Some(m.menu) == self.view_model.config().root_menu())
            && let Some(hint) =
                crate::view_model::commands::context_actions::display_hints(self.view_model)
                    .into_iter()
                    .find(|hint| hint.keys == vec![(key.modifiers, key.code)])
        {
            if !hint.enabled {
                self.info("Target is busy or refreshing; retry when ready");
                return Ok(true);
            }
            let op = hint.op;
            let command_parent = commands_root.then(|| self.view_model.pending_keys().to_vec());
            self.view_model.clear_prefix();
            self.emit_with_parent(op, command_parent);
            return Ok(true);
        }
        Ok(false)
    }

    fn handle_workflow_key(&mut self, key: event::KeyEvent) -> bool {
        if self.view_model.workflow_panel_open() && key.modifiers.is_empty() {
            let viewport = self.surface.workflow_panel();
            let (visible_rows, scroll, max_scroll) = (
                viewport.visible_rows(),
                viewport.scroll(),
                viewport.max_scroll(),
            );
            match key.code {
                KeyCode::PageDown => {
                    self.surface.scroll_workflow(visible_rows.max(1) as isize);
                    return true;
                }
                KeyCode::PageUp => {
                    self.surface
                        .scroll_workflow(-(visible_rows.max(1) as isize));
                    return true;
                }
                KeyCode::Down => {
                    self.surface.scroll_workflow(1);
                    return true;
                }
                KeyCode::Up => {
                    self.surface.scroll_workflow(-1);
                    return true;
                }
                KeyCode::Home => {
                    self.surface.scroll_workflow(-(scroll as isize));
                    return true;
                }
                KeyCode::End => {
                    self.surface.scroll_workflow(max_scroll as isize);
                    return true;
                }
                KeyCode::F(2) => {
                    self.surface.toggle_workflow_details();
                    return true;
                }
                KeyCode::Esc if self.view_model.pending_keys().is_empty() => {
                    self.view_model.close_menu();
                    return true;
                }
                _ => (),
            }
        }
        false
    }

    fn handle_prefix_key(&mut self, key: event::KeyEvent) -> bool {
        if !self.view_model.pending_keys().is_empty() {
            match key.code {
                KeyCode::Esc => {
                    self.view_model.clear_prefix();
                    self.surface.reset_prefix_page();
                    return true;
                }
                KeyCode::Backspace => {
                    self.view_model.pop_prefix_key();
                    self.surface.reset_prefix_page();
                    return true;
                }
                KeyCode::PageDown => {
                    self.surface.page_prefix(1);
                    return true;
                }
                KeyCode::PageUp => {
                    self.surface.page_prefix(-1);
                    return true;
                }
                _ => (),
            }
        }
        false
    }

    fn dispatch_binding_key(&mut self, key: event::KeyEvent) -> Result<()> {
        self.surface.reset_prefix_page();
        let menu = match self.view_model.pending_menu() {
            None => Menu::Root,
            Some(menu) if menu.menu == Menu::Help => Menu::Root,
            Some(menu) => menu.menu,
        };

        self.view_model.push_prefix_key((key.modifiers, key.code));

        let matching_bindings = self
            .view_model
            .config()
            .bindings
            .match_bindings(&menu, self.view_model.pending_keys())
            .collect::<Vec<_>>();

        match matching_bindings[..] {
            [binding] => {
                if binding.keys == *self.view_model.pending_keys() {
                    let op = binding.op.clone();
                    let parent = self
                        .view_model
                        .config()
                        .bindings
                        .mode_ancestor(self.view_model.pending_keys(), &Op::KeyMenu);
                    if op
                        .clone()
                        .implementation()
                        .get_action(self.view_model.action_target())
                        .is_none()
                        || matches!(op, Op::TreeMode | Op::ListMode | Op::GroupFilesOnly)
                            && !self.page().view_supported()
                    {
                        self.view_model.pop_prefix_key();
                        self.info("This command is unavailable for the current target");
                        return Ok(());
                    }
                    self.view_model.clear_prefix();
                    self.emit_with_parent(op, parent);
                }
            }
            [] => {
                // Unbound Esc returns from secondary pages, but never quits.
                // Explicit custom bindings still take their normal dispatch path.
                if !self.view_model.config().general.legacy_ui
                    && menu == Menu::Root
                    && self.view_model.pending_keys() == [(KeyModifiers::NONE, KeyCode::Esc)]
                    && self.view_model.pages().len() > 1
                {
                    self.view_model.pop_page();
                }
                if self.view_model.pending_keys().len() > 1 {
                    self.view_model.pop_prefix_key();
                } else {
                    self.view_model.clear_prefix();
                }
            }
            [_, ..] => (),
        }

        Ok(())
    }

    fn handle_footer_key_mouse(&mut self, mouse: &MouseEvent) -> Result<bool> {
        if Some(mouse.row) == self.surface.footer_row()
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some((_, _, mods, key)) = self
                .surface
                .footer_key_hits()
                .iter()
                .find(|(x1, x2, _, _)| (*x1..*x2).contains(&mouse.column))
                .copied()
        {
            self.handle_event(Event::Key(event::KeyEvent::new(key, mods)))?;
            return Ok(true);
        }
        Ok(false)
    }

    fn handle_input_overlay_mouse(&mut self, mouse: &MouseEvent) -> Result<bool> {
        if !self.view_model.config().general.legacy_ui
            && (self.view_model.picker().is_some() || self.view_model.prompt().state.focused)
        {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && Some(mouse.row) != self.surface.footer_row()
                && !self.surface.key_hint_bounds().is_some_and(|(x, y, w, h)| {
                    (x..x + w).contains(&mouse.column) && (y..y + h).contains(&mouse.row)
                })
            {
                self.handle_event(Event::Key(event::KeyEvent::new(
                    KeyCode::Esc,
                    KeyModifiers::NONE,
                )))?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn handle_help_mouse(&mut self, mouse: &MouseEvent) -> bool {
        if self.view_model.help_open() {
            if Some(mouse.row) == self.surface.footer_row()
                && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && self.surface.footer_hits().iter().any(|(start, end, op)| {
                    (*start..*end).contains(&mouse.column) && *op == Op::OpenMenu(Menu::Help)
                })
            {
                self.view_model.close_help();
                return true;
            }
            match mouse.kind {
                MouseEventKind::ScrollDown => self.view_model.scroll_help(3),
                MouseEventKind::ScrollUp => self.view_model.scroll_help(-3),
                _ => (),
            }
            return true;
        }
        false
    }

    fn handle_command_panel_mouse(&mut self, mouse: &MouseEvent) -> Result<bool> {
        if (!self.view_model.pending_keys().is_empty() || self.view_model.workflow_panel_open())
            && self.view_model.picker().is_none()
            && !self.view_model.prompt().state.focused
        {
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    if self.view_model.workflow_panel_open()
                        && let Some(op) = self
                            .surface
                            .workflow_panel()
                            .hits()
                            .iter()
                            .find(|(x1, x2, y, _)| {
                                *y == mouse.row && (*x1..*x2).contains(&mouse.column)
                            })
                            .map(|(_, _, _, op)| op.clone())
                    {
                        self.view_model.clear_prefix();
                        self.emit(op);
                        return Ok(true);
                    }
                    let hit = self
                        .surface
                        .key_hint_hits()
                        .iter()
                        .find(|(x1, x2, y, _, _)| {
                            *y == mouse.row && (*x1..*x2).contains(&mouse.column)
                        })
                        .copied();
                    if let Some((_, _, _, mods, key)) = hit {
                        self.handle_key_input(event::KeyEvent::new(key, mods))?;
                    } else if !self.surface.key_hint_bounds().is_some_and(|(x, y, w, h)| {
                        (x..x + w).contains(&mouse.column) && (y..y + h).contains(&mouse.row)
                    }) {
                        self.view_model.clear_prefix();
                        self.view_model.close_menu();
                    }
                }
                MouseEventKind::ScrollDown if self.view_model.workflow_panel_open() => {
                    self.surface.scroll_workflow(3);
                }
                MouseEventKind::ScrollUp if self.view_model.workflow_panel_open() => {
                    self.surface.scroll_workflow(-3);
                }
                MouseEventKind::ScrollDown => {
                    self.surface.page_prefix(1);
                }
                MouseEventKind::ScrollUp => {
                    self.surface.page_prefix(-1);
                }
                _ => (),
            }
            return Ok(true);
        }
        Ok(false)
    }
}

mod actions;
mod commands;
mod dialogs;
mod discard;
mod history;
mod input;
mod interactions;
mod search;
mod transfers;

use std::borrow::Cow;
use std::io::Read;
use std::io::Write;
use std::ops::DerefMut;
use std::process::Command;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::RwLock;
use std::time::Duration;

use arboard::Clipboard;
use crossterm::event::Event;
use crossterm::event::KeyCode;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;
use git2::Repository;

use crate::Result;
use crate::cli;
use crate::config::Config;
use crate::error::Error;
use crate::ops;
use crate::ops::command::Menu;
use crate::ops::command::Op;
use crate::repository::RepositoryContext;
use crate::repository::git::watcher::FileWatcher;
use crate::repository::status::FileKey;
use crate::ui;
use crate::ui::term::Term;
use crate::view_model::TuiViewModel;
use crate::view_model::feedback::CmdLogEntry;
use crate::view_model::menu::PendingMenu;
use crate::view_model::page::PageViewModel;
use crate::view_model::picker::PickerData;
use crate::view_model::picker::PickerState;
use crate::view_model::prompt;
use crate::view_model::text_input;
pub(crate) use dialogs::PromptParams;

pub struct Application {
    view_model: TuiViewModel,
    tui: ui::Tui,
    context: RepositoryContext,
    pending_command: Option<commands::PendingCommand>,
    owns_context: bool,
    pending_file_action: Option<(FileKey, Op)>,
    enable_async_cmds: bool,
    interactive: bool,
    clipboard: Option<Clipboard>,
    file_watcher: Option<FileWatcher>,
}

impl Application {
    pub fn new(
        repo: Rc<Repository>,
        size: (u16, u16),
        args: &cli::Args,
        config: Arc<Config>,
        enable_async_cmds: bool,
    ) -> Result<Self> {
        let context = RepositoryContext::try_from(repo)?;
        let mut app = Self::with_context(context, size, args, config, enable_async_cmds)?;
        app.owns_context = true;
        Ok(app)
    }

    /// Borrow a caller-owned session. Closing this UI only releases its own reads.
    pub fn with_context(
        context: RepositoryContext,
        size: (u16, u16),
        args: &cli::Args,
        config: Arc<Config>,
        enable_async_cmds: bool,
    ) -> Result<Self> {
        if context.is_closed() {
            return Err(Error::MutationRejected(
                "Repository context is closed".into(),
            ));
        }
        let repo = context.repository().clone();
        let interactive = enable_async_cmds && !args.print && args.keys.is_none();
        let pages = match args.command {
            Some(cli::Commands::Show { ref reference }) => {
                vec![if interactive && config.general.background_loading {
                    crate::view_model::detail::create(
                        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                        config.clone(),
                        context.diff().clone(),
                        size,
                        reference.clone(),
                        false,
                        None,
                    )?
                } else {
                    crate::view_model::compatibility::commit::create(
                        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                        config.clone(),
                        context.repository().clone(),
                        size,
                        reference.clone(),
                        None,
                    )?
                }]
            }
            Some(cli::Commands::Blame { ref rev, ref file }) => {
                vec![if interactive && config.general.background_loading {
                    crate::view_model::blame::create(
                        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                        config.clone(),
                        context.blame().clone(),
                        size,
                        file.clone(),
                        rev.clone(),
                        None,
                    )?
                } else {
                    crate::view_model::compatibility::blame::create(
                        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                        Arc::clone(&config),
                        Rc::clone(&repo),
                        size,
                        file.clone(),
                        rev.clone(),
                        None,
                    )?
                }]
            }
            // `completion` prints its script and exits in `main`, before the app is ever built.
            Some(cli::Commands::Completion { .. }) => {
                unreachable!("completion is handled before the app starts")
            }
            None if enable_async_cmds
                && config.general.background_loading
                && !args.print
                && args.keys.is_none() =>
            {
                vec![crate::view_model::status::create(
                    std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                    Arc::clone(&config),
                    context.status().clone(),
                    context.diff().clone(),
                    context.history().clone(),
                    size,
                )?]
            }
            None => vec![crate::view_model::compatibility::status::create(
                std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
                Arc::clone(&config),
                Rc::clone(&repo),
                size,
            )?],
        };

        let pending_menu = config.root_menu().map(PendingMenu::init);

        let clipboard = Clipboard::new()
            .inspect_err(|e| log::warn!("Couldn't initialize clipboard: {e}"))
            .ok();

        let mut app = Self {
            context: context.clone(),
            tui: Default::default(),
            pending_command: None,
            owns_context: false,
            pending_file_action: None,
            enable_async_cmds,
            interactive,
            clipboard,
            file_watcher: None,
            view_model: TuiViewModel::new(
                config.clone(),
                context.activity(),
                crate::view_model::repository_info::RepositoryInfo::new(
                    context.summary().clone(),
                    context.activity(),
                    !config.general.legacy_ui,
                ),
                pages,
                pending_menu.map(|pending| pending.menu),
            ),
        };

        // Large repositories use coalesced periodic reconciliation instead of a recursive watch.
        if app.page().content.status().is_none() {
            app.file_watcher = app.init_file_watcher()?;
        }
        Ok(app)
    }

    pub fn context(&self) -> &RepositoryContext {
        &self.context
    }

    pub(crate) fn async_reviews(&self) -> bool {
        self.interactive && self.view_model.config().general.background_loading
    }

    fn init_file_watcher(&mut self) -> Result<Option<FileWatcher>> {
        if !self
            .view_model
            .config()
            .general
            .refresh_on_file_change
            .enabled
        {
            return Ok(None);
        }

        let hiding_untracked_files = !self
            .context()
            .repository()
            .config()
            .map_err(Error::ReadGitConfig)?
            .get_bool("status.showUntrackedFiles")
            .unwrap_or(true);

        if hiding_untracked_files {
            self.display_info("File watcher disabled (status.showUntrackedFiles is off)");

            return Ok(None);
        }

        Ok(FileWatcher::with_cancel(
            self.context()
                .repository()
                .workdir()
                .expect("Bare repos unhandled"),
            self.context().status().token(),
        )
        .inspect_err(|err| {
            self.display_error(err.to_string());
            self.display_info("File watcher disabled");
        })
        .ok())
    }

    pub fn run(&mut self, term: &mut Term, max_tick_delay: Duration) -> Result<()> {
        let mut pending_event = None;
        while !self.view_model.should_quit() {
            let event = if let Some(event) = pending_event.take() {
                Some(event)
            } else if term.poll_event(max_tick_delay)? {
                Some(term.read_event()?)
            } else {
                None
            };

            let event = match event {
                Some(Event::Mouse(mouse))
                    if matches!(
                        mouse.kind,
                        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                    ) =>
                {
                    pending_event = self.handle_scroll_burst(term, mouse)?;
                    None
                }
                other => other,
            };
            self.update(term, event)?;
        }

        self.shutdown()?;
        Ok(())
    }

    /// Release this UI's subscriptions. A standalone Application also closes its
    /// owned repository session; `with_context` leaves the caller's session open.
    /// Outstanding writes issued by this UI must be drained first.
    pub fn shutdown(&mut self) -> Result<()> {
        if self.owns_context {
            self.context().shutdown()?;
        } else if self.pending_command.is_some() {
            return Err(Error::CmdAlreadyRunning);
        }
        self.view_model.shutdown();
        self.tui.invalidate();
        self.file_watcher = None;
        Ok(())
    }

    pub fn update(&mut self, term: &mut Term, event: Option<Event>) -> Result<()> {
        if self.view_model.pages().is_empty() {
            return Ok(());
        }
        if let Some(e) = event {
            self.handle_event(term, e)?;
        }

        if let Some(error) = self.file_watcher.as_ref().and_then(FileWatcher::take_error) {
            self.file_watcher = None;
            self.display_info(format!(
                "File watcher unavailable ({error}); periodic refresh remains active"
            ));
        }
        if let Some(file_watcher) = &mut self.file_watcher
            && file_watcher.pending_updates()
        {
            self.update_pages(self.context().operations().is_running())?;
        }

        if self.view_model.poll_picker() {
            self.stage_redraw();
        }

        if self.view_model.poll_repository_info() {
            self.stage_redraw();
        }
        let handle_pending_cmd_result = self.handle_pending_cmd();
        self.handle_result(handle_pending_cmd_result)?;

        let required = self
            .pending_file_action
            .as_ref()
            .map(|(key, _)| key.clone());
        if self.page_mut().poll_background(required.as_ref()) {
            self.stage_redraw();
        }
        if !self.view_model.prompt().state.focused
            && self.view_model.picker().is_none()
            && let Some((key, op)) = self.pending_file_action.clone()
            && let Some(result) = self
                .page()
                .content
                .status()
                .and_then(|bg| bg.action_diff(&key))
        {
            self.pending_file_action = None;
            match result {
                Ok(diff) if !diff.file_diffs.is_empty() => {
                    self.display_info(format!(
                        "{}: {}",
                        op.as_ref(),
                        crate::utils::display::display_path(&key.path)
                    ));
                    let target = crate::view_model::document::item::ItemData::Delta {
                        diff,
                        file_i: 0,
                        commit: None,
                    };
                    if let Some(action) = op.implementation().get_action(&target) {
                        let guard = self
                            .context()
                            .repository()
                            .workdir()
                            .and_then(|dir| target.write_guard(dir));
                        let context = ops::ActionContext { guard };
                        let result = self.execute_action(action, term, &context);
                        self.handle_result(result)?;
                    }
                }
                Ok(_) => self.display_info("File changed externally; refresh before retrying"),
                Err(error) => self.display_error(error),
            }
            self.stage_redraw();
        }
        if self.view_model.needs_redraw() {
            self.redraw_now(term)?;
        }

        Ok(())
    }

    /// `acted` says whether an action on the current page changed things,
    /// rather than something outside of igit.
    pub fn update_pages(&mut self, acted: bool) -> Result<()> {
        self.view_model.refresh_repository_info();
        self.pending_file_action = None;
        self.view_model.refresh_pages(acted)?;

        self.stage_redraw();
        Ok(())
    }

    pub fn redraw_now(&mut self, term: &mut Term) -> Result<()> {
        if !self.view_model.pages().is_empty() {
            self.draw(term)?;
            self.view_model.frame_drawn();
        };

        Ok(())
    }

    /// One render entry: resize may change selection, then project commands,
    /// then paint. No handler or Git queries occur inside terminal drawing.
    fn draw(&mut self, term: &mut Term) -> Result<()> {
        let repository = self.context.repository();
        self.tui.draw(term, &mut self.view_model, |state| {
            crate::view_model::commands::presentation::project(state, repository)
        })
    }

    pub fn stage_redraw(&mut self) {
        self.view_model.request_redraw();
    }

    pub(crate) fn page_mut(&mut self) -> &mut PageViewModel {
        self.view_model.page_mut()
    }

    pub(crate) fn page(&self) -> &PageViewModel {
        self.view_model.page()
    }

    /// Displays an `Info` message to the CmdLog.
    pub fn display_info<S: Into<Cow<'static, str>>>(&mut self, message: S) {
        self.view_model
            .push_feedback(CmdLogEntry::Info(message.into().into_owned()));
    }

    /// Displays an `Error` message to the CmdLog.
    pub fn display_error<S: Into<Cow<'static, str>>>(&mut self, message: S) {
        self.view_model
            .push_feedback(CmdLogEntry::Error(message.into().into_owned()));
    }
}

// Integration-style crate tests inspect presentation without exposing it in production.
#[cfg(test)]
impl Application {
    pub(crate) fn test_frame(&self) -> &ui::FrameState {
        self.tui.frame()
    }

    pub(crate) fn test_view_model(&self) -> &TuiViewModel {
        &self.view_model
    }

    pub(crate) fn test_view_model_mut(&mut self) -> &mut TuiViewModel {
        &mut self.view_model
    }

    pub(crate) fn into_test_view_model(self) -> TuiViewModel {
        self.view_model
    }
}

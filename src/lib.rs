//! iGit architecture and UI overview (modern interactive mode).
//!
//! ```text
//! ops::command                  shared Op/Menu/arguments/key bindings
//! ops                           target-aware handlers return owned Action values
//! Application                   assembly, dispatch, navigation, pending writes
//!   +-- ui::Tui                event decoder, renderer, private FrameState
//!   +-- TuiViewModel            shared presentation state (view_model.rs)
//!   |     +-- PageViewModel[]   page stack; each page composes:
//!   |     |     +-- PageContent -> Status / Refs / Graph / Detail / Blame
//!   |     |     +-- Document    Item tree + stable-key/parent indexes
//!   |     |     +-- Navigation / Folding / Viewport / Search / Review
//!   |     +-- CommandPresentation labels, availability, hints, workflow summary
//!   |     +-- private panels, prompts and feedback; explicit transition methods
//!   |     +-- CommandContext   immutable label inputs; no aggregate access
//!   |     +-- RepositoryActivity read-only busy/closed observation (no ownership)
//!   +-- RepositoryContext      one shared worktree session and its services
//!         +-- Status / Diff / Refs / History / Blame / Summary
//!         +-- OperationService + read cancellation + query scheduling
//!
//! Status page (illustrative; counts, actions and pinned positions vary):
//! +----------------------------------------------------------------+
//! | #1 Changes (2)              Group title                         |
//! |   v src/                   Directory Item                      |
//! |     > M main.rs            File Item; expand to review diff     |
//! |     > ? new.rs             Untracked file; expand to preview    |
//! | #2 Staged changes (1)                                           |
//! |   > M Cargo.toml                                                |
//! | #3 Stashes (0)                                                  |
//! | #4 Graph (10)              Inline commit graph                 |
//! | ...                                                            |
//! | [bounded command feedback, when present]                        |
//! +----------------------------------------------------------------+
//! | Space Stage  d Discard ...                  repository / status |
//! +----------------------------------------------------------------+
//!     Footer Bar; Command / Workflow / Help panels appear above it.
//! ```
//!
//! Repository services return data through query/operation handles. Page models
//! project that data into Items; the terminal adapter measures and draws the
//! document and panels. An Item is a logical node, not necessarily one terminal
//! row. Tree/List, wrapping and side-by-side diff change its presentation.
//!
//! Background pages cancel subscriptions when covered and refresh their retained
//! window on activation; synchronous compatibility pages keep refresh-after-write
//! behavior. Modal input shares the normal update pump. Revision pickers load
//! candidates incrementally, preserving search and selection across batches.
//!
//! Status embeds a Graph model; Commit and Stash share the Detail model.
//! Blame keeps attribution beside continuous source rows, with selected commit
//! metadata in a pinned header; code and metadata share the measured viewport.
//! PageContent is a closed enum, not a registry of independently typed pages.
//! Repository code has no UI dependencies. Application startup/navigation
//! directly select page adapters. The terminal adapter requests ViewModel command
//! projection after viewport preparation; painters consume values
//! without creating handlers or resolving repository endpoints. Synchronous Item
//! projection lives in view_model/compatibility. Models take DocumentLayout as
//! a measurement port. Syntax preparation accepts repository SourceDiff values.
//! ui::Tui owns FrameState; TuiViewModel contains no renderer state. Terminal input
//! emits typed commands without Application callbacks. All model fields are private, with
//! read-only queries and named transitions; there is no mutable aggregate getter.
//! This is not a claim of terminal-independent MVVM.
//!
//! Application::new owns its repository session; Application::with_context uses
//! a caller-owned session. Dropping a query cancels a read; dropping an operation
//! handle does not cancel an accepted write. Context clones share services and
//! lifecycle. Existing repositories are converted with RepositoryContext::try_from.
//! ViewModels receive concrete query services, never Context ownership;
//! surviving presentation/services cannot keep an ownerless session open.
//! Synchronous/legacy adapters retain separate presentation behavior.
//! Action distinguishes typed requests and narrow FnOnce continuations. No
//! operation callback receives Application or Term. Search, history and transfers
//! are captured requests whose interaction is coordinated by Application.
//! Application dispatches each action once. Reviewed actions
//! pass an explicit ActionContext into OperationPlan; there is
//! no ambient Application mutation guard. Public writes use OperationRequest;
//! core path/patch edit planning belongs to Repository. Other interactive
//! commands are prepared through flag-only builders or repository-aware resolvers.
//! Configuration setup and legacy network transfers share ordered write batches.
//! Patch selections serialize
//! at invocation; command hints retain source/range metadata without formatting.
//! Shared command metadata has no ViewModel dependency; runtime PendingMenu
//! belongs to view_model/menu. Highlighting lives in view_model/syntax, shared
//! style values and defaults in config, and pure escaping/hashes in utils.
//!
//! The maintained full guide is `docs/overview.md` in this repository. Update
//! both guides when terminology, ownership or the visible UI structure changes;
//! use config/default_config.toml and binding-derived panels for current shortcuts.

pub mod application;
pub mod cli;
pub mod config;
pub mod error;
pub(crate) mod ops;
pub mod repository;
pub use config::style;
#[cfg(test)]
mod tests;
mod ui;
mod utils;
mod view_model;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventState, KeyModifiers};
use error::Error;
use git2::Repository;
use ops::Action;
use std::{
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
// Supported parser and terminal integration contracts. Git adapters stay internal.
pub use repository::diff::patch;
use term::Term;
pub use ui::term;
use view_model::document::Item;

use crate::config::Config;

pub const LOG_FILE_NAME: &str = "igit.log";

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub fn run(config: Arc<Config>, args: &cli::Args, term: &mut Term) -> Result<()> {
    let dir = find_git_dir()?;
    let repo = open_repo(&dir)?;

    let mut app = application::Application::new(
        Rc::new(repo),
        term.size().map_err(Error::Term)?,
        args,
        config,
        true,
    )?;

    if let Some(keys_string) = &args.keys {
        let ("", keys) = ops::command::keys::parse_keys(keys_string).expect("Couldn't parse keys")
        else {
            panic!("Couldn't parse keys");
        };

        for event in keys_to_events(&keys) {
            app.handle_event(term, event)?;
        }
    }

    app.redraw_now(term)?;

    if args.print {
        return Ok(());
    }

    app.run(term, Duration::from_millis(16))?;

    Ok(())
}

fn open_repo(dir: &Path) -> Result<Repository> {
    log::debug!("Opening repo");
    let repo = open_repo_from_env()?;
    repo.set_workdir(dir, false).map_err(Error::OpenRepo)?;
    Ok(repo)
}

fn find_git_dir() -> Result<PathBuf> {
    log::debug!("Finding git dir");
    let dir = PathBuf::from(
        String::from_utf8(
            Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .map_err(Error::FindGitDir)?
                .stdout,
        )
        .map_err(Error::GitDirUtf8)?
        .trim_end(),
    );
    Ok(dir)
}

fn open_repo_from_env() -> Result<Repository> {
    match Repository::open_from_env() {
        Ok(repo) => Ok(repo),
        Err(err) => Err(Error::OpenRepo(err)),
    }
}

fn keys_to_events(keys: &[(KeyModifiers, KeyCode)]) -> Vec<Event> {
    keys.iter()
        .map(|(mods, key)| {
            Event::Key(KeyEvent {
                code: *key,
                modifiers: *mods,
                kind: event::KeyEventKind::Press,
                state: KeyEventState::NONE,
            })
        })
        .collect::<Vec<_>>()
}

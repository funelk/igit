//! Captured actions expose only the capability their execution needs.
use crate::{
    Result,
    ops::command::{Menu, Op},
    repository::{
        operations::{EditRequest, PatchOperation, PatchSelection, PathOperation},
        status::{ChangePaths, FileKey},
    },
    view_model::{document::diff::DiffPresentation, page::PageViewModel},
};
use std::{ffi::OsString, process::Command, rc::Rc};

type CommandBuilder = Box<dyn FnOnce(&[OsString]) -> Command>;
type BatchBuilder = Box<dyn FnOnce(&[OsString]) -> Vec<(Command, Vec<u8>)>>;
type RepositoryResolver = Box<dyn FnOnce(&git2::Repository) -> Result<Action>>;
type PromptContinuation = Box<dyn FnOnce(String) -> Action>;

/// Pure command preparation receives flags only, never application/UI access.
pub(crate) enum CommandRequest {
    Interactive {
        menu: Option<Menu>,
        build: CommandBuilder,
    },
    Background {
        guard: Option<crate::repository::git::mutation::WriteGuard>,
        menu: Option<Menu>,
        build: BatchBuilder,
    },
}

/// Owned picker request; arguments are frozen before interaction begins.
pub(crate) struct RevisionPickerRequest {
    pub(crate) prompt: &'static str,
    pub(crate) default: Option<crate::repository::revision::Revision>,
    pub(crate) menu: Option<crate::ops::command::Menu>,
    pub(crate) branches_only: bool,
    pub(crate) exclude_current: bool,
    pub(crate) next: Box<dyn FnOnce(String, Vec<OsString>) -> Action>,
}

type PageAction = Box<dyn FnOnce(&mut PageViewModel) -> Result<()>>;

#[must_use = "captured actions must be dispatched or explicitly discarded"]
pub(crate) enum Action {
    Quit,
    OpenMenu(Menu),
    ToggleArg(String),
    ReviewMutation {
        discard: bool,
        hunk: bool,
    },
    EditFile {
        file: String,
        line: Option<u32>,
        preview: bool,
    },
    Resolve(RepositoryResolver),
    Fail(crate::error::Error),
    InfoAfter {
        action: Box<Action>,
        message: String,
    },
    Command(CommandRequest),
    Prompt {
        prompt: &'static str,
        default: Option<String>,
        next: PromptContinuation,
    },
    Confirm {
        message: &'static str,
        next: Box<Action>,
    },
    PickRevision(RevisionPickerRequest),
    StashWorktree,
    Discard(super::discard::DiscardRequest),
    Block {
        source: Rc<DiffPresentation>,
        selection: PatchSelection,
        operation: PatchOperation,
        label: String,
    },
    Edit(EditRequest),
    Paths {
        operation: PathOperation,
        paths: Rc<Vec<std::path::PathBuf>>,
    },
    StageChanges(Rc<ChangePaths>),
    Patch {
        source: Rc<DiffPresentation>,
        selection: PatchSelection,
        operation: PatchOperation,
    },
    Page(PageAction),
    CopyText {
        text: String,
        label: &'static str,
    },
    LoadFile {
        key: FileKey,
        op: Op,
    },
    EnterMode(Op),
    Search(crate::view_model::page::SearchDirection),
    ShowHistory {
        scope: crate::repository::history::HistoryScope,
        graph: bool,
    },
    PromptHistory(Option<String>),
    Transfer {
        target: crate::repository::network::TransferTarget,
        push: bool,
    },
    ShowStatus,
    ShowRefs,
    ShowCommit {
        reference: String,
        target: Option<(String, u32)>,
    },
    ShowStash(String),
    ShowBlame {
        path: String,
        revision: Option<String>,
        target: Option<u32>,
    },
    ScrollView {
        down: bool,
    },
    RefreshAll,
    OpenRepository,
    RefreshRepository,
    ReviewJump {
        previous: bool,
        file: bool,
    },
}
impl Action {
    pub(crate) fn interactive(
        menu: Option<Menu>,
        build: impl FnOnce(&[OsString]) -> Command + 'static,
    ) -> Self {
        Self::Command(CommandRequest::Interactive {
            menu,
            build: Box::new(build),
        })
    }

    pub(crate) fn background(
        menu: Option<Menu>,
        build: impl FnOnce(&[OsString]) -> Command + 'static,
    ) -> Self {
        Self::background_batch(menu, move |args| vec![(build(args), vec![])])
    }

    pub(crate) fn background_batch(
        menu: Option<Menu>,
        build: impl FnOnce(&[OsString]) -> Vec<(Command, Vec<u8>)> + 'static,
    ) -> Self {
        Self::guarded_background_batch(menu, None, build)
    }

    pub(crate) fn guarded_background_batch(
        menu: Option<Menu>,
        guard: Option<crate::repository::git::mutation::WriteGuard>,
        build: impl FnOnce(&[OsString]) -> Vec<(Command, Vec<u8>)> + 'static,
    ) -> Self {
        Self::Command(CommandRequest::Background {
            menu,
            guard,
            build: Box::new(build),
        })
    }

    pub(crate) fn prompt(
        prompt: &'static str,
        default: Option<String>,
        next: impl FnOnce(String) -> Action + 'static,
    ) -> Self {
        Self::Prompt {
            prompt,
            default,
            next: Box::new(next),
        }
    }

    pub(crate) fn confirm(message: &'static str, next: Action) -> Self {
        Self::Confirm {
            message,
            next: Box::new(next),
        }
    }

    pub(crate) fn pick_revision(
        prompt: &'static str,
        default: Option<crate::repository::revision::Revision>,
        menu: Menu,
        next: impl FnOnce(String, Vec<OsString>) -> Action + 'static,
    ) -> Self {
        Self::PickRevision(RevisionPickerRequest {
            prompt,
            default,
            menu: Some(menu),
            branches_only: false,
            exclude_current: true,
            next: Box::new(next),
        })
    }

    pub(crate) fn resolve(
        resolve: impl FnOnce(&git2::Repository) -> Result<Action> + 'static,
    ) -> Self {
        Self::Resolve(Box::new(resolve))
    }

    pub(crate) fn pick_branch(
        prompt: &'static str,
        default: Option<crate::repository::revision::Revision>,
        exclude_current: bool,
        next: impl FnOnce(String) -> Action + 'static,
    ) -> Self {
        Self::PickRevision(RevisionPickerRequest {
            prompt,
            default,
            menu: None,
            branches_only: true,
            exclude_current,
            next: Box::new(move |value, _| next(value)),
        })
    }

    pub(crate) fn page(action: impl FnOnce(&mut PageViewModel) -> Result<()> + 'static) -> Self {
        Self::Page(Box::new(action))
    }
}

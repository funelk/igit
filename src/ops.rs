use crate::ops::command::Op;
use crate::view_model::groups::StatusGroup;

use crate::view_model::document::item::ItemData;

mod action;
mod context;
pub(crate) use context::CommandContext;
pub(crate) mod command;
pub(crate) use action::{Action, CommandRequest, RevisionPickerRequest};

pub(crate) mod apply;
pub(crate) mod blame;
pub(crate) mod block;
pub(crate) mod branch;
pub(crate) mod cherry_pick;
pub(crate) mod commit;
pub(crate) mod copy_hash;
pub(crate) mod discard;
pub(crate) mod editor;
pub(crate) mod fetch;
pub(crate) mod log;
pub(crate) mod merge;
mod network;
pub(crate) mod pull;
pub(crate) mod push;
pub(crate) mod rebase;
pub(crate) mod remote;
pub(crate) mod reset;
pub(crate) mod reverse;
pub(crate) mod revert;
pub(crate) mod search;
pub(crate) mod show;
pub(crate) mod show_refs;
pub(crate) mod stage;
pub(crate) mod stash;
pub(crate) mod unstage;

/// Frozen write validation for one action invocation; never installed on Application.
#[derive(Default)]
pub(crate) struct ActionContext {
    pub guard: Option<crate::repository::git::mutation::WriteGuard>,
}

pub(crate) trait OpTrait {
    /// Get the implementation (which may or may not exist) of the Op given some TargetData.
    /// This indirection allows iGit to show a contextual menu of applicable actions.
    fn get_action(&self, target: &ItemData) -> Option<Action>;

    /// This indicates whether the Op is meant to read and
    /// act on TargetData. Those are listed differently in the help menu.
    fn is_target_op(&self) -> bool {
        false
    }

    fn display(&self, state: &CommandContext<'_>) -> String;

    /// Repository-dependent labels are resolved by the presentation projector before painting.
    fn display_in(&self, state: &CommandContext<'_>, _repository: &git2::Repository) -> String {
        self.display(state)
    }
}

impl Op {
    pub fn implementation(self) -> Box<dyn OpTrait> {
        match self {
            Op::Quit => Box::new(editor::Quit),
            Op::OpenMenu(menu) => Box::new(editor::OpenMenu(menu)),
            Op::RefreshRepository => Box::new(editor::RefreshRepository),
            Op::RefreshAll => Box::new(editor::RefreshAll),
            Op::GroupMenu => Box::new(editor::GroupMenu),
            Op::GroupFilesOnly => {
                Box::new(editor::Fold(crate::view_model::page::FoldMode::Files, true))
            }
            Op::FocusRepository => Box::new(editor::FocusRepository),
            Op::FocusGroup1 => Box::new(editor::FocusGroup(0)),
            Op::FocusGroup2 => Box::new(editor::FocusGroup(1)),
            Op::FocusGroup3 => Box::new(editor::FocusGroup(2)),
            Op::FocusGroup4 => Box::new(editor::FocusGroup(3)),
            Op::FocusGroup5 => Box::new(editor::FocusGroup(4)),
            Op::FocusUnstaged => Box::new(editor::FocusSemanticGroup(
                StatusGroup::Unstaged,
                StatusGroup::Changes,
            )),
            Op::FocusStaged => Box::new(editor::FocusSemanticGroup(
                StatusGroup::Staged,
                StatusGroup::Staged,
            )),
            Op::FocusUntracked => Box::new(editor::FocusSemanticGroup(
                StatusGroup::Untracked,
                StatusGroup::Changes,
            )),
            Op::FocusStashes => Box::new(editor::FocusSemanticGroup(
                StatusGroup::Stashes,
                StatusGroup::Stashes,
            )),
            Op::FocusCommits => Box::new(editor::FocusSemanticGroup(
                StatusGroup::RecentCommits,
                StatusGroup::Graph,
            )),
            Op::Refresh => Box::new(editor::Refresh),
            Op::ToggleArg(name) => Box::new(editor::ToggleArg(name)),
            Op::CollapseAll => Box::new(editor::Fold(
                crate::view_model::page::FoldMode::Collapsed,
                false,
            )),
            Op::ExpandAll => Box::new(editor::Fold(
                crate::view_model::page::FoldMode::Expanded,
                false,
            )),
            Op::FilesOnly => Box::new(editor::Fold(
                crate::view_model::page::FoldMode::Files,
                false,
            )),
            Op::CollapseGroup => Box::new(editor::Fold(
                crate::view_model::page::FoldMode::Collapsed,
                true,
            )),
            Op::ExpandGroup => Box::new(editor::Fold(
                crate::view_model::page::FoldMode::Expanded,
                true,
            )),
            Op::ViewMenu => Box::new(editor::ViewMenu),
            Op::Graph => Box::new(log::Graph(false)),
            Op::GraphAll => Box::new(log::Graph(true)),
            Op::DiffHunks => Box::new(editor::DiffMode(false)),
            Op::DiffFull => Box::new(editor::DiffMode(true)),
            Op::DiffUnified => Box::new(editor::ReviewLayout(false)),
            Op::DiffSideBySide => Box::new(editor::ReviewLayout(true)),
            Op::DiffOldSide => Box::new(editor::ReviewSide(false)),
            Op::DiffNewSide => Box::new(editor::ReviewSide(true)),
            Op::TreeMode => Box::new(editor::TreeMode(true)),
            Op::ListMode => Box::new(editor::TreeMode(false)),
            Op::FoldToggle => Box::new(editor::FoldToggle),
            Op::ToggleTree => Box::new(editor::ToggleTree),
            Op::KeyMenu => Box::new(editor::KeyMenu),
            Op::NextGroup => Box::new(editor::SwitchGroup(false)),
            Op::PrevGroup => Box::new(editor::SwitchGroup(true)),
            Op::CollapseNode => Box::new(editor::SetFold(true)),
            Op::ExpandNode => Box::new(editor::SetFold(false)),
            Op::ToggleLineNumbers => Box::new(editor::ToggleLineNumbers),
            Op::ToggleWrap => Box::new(editor::ToggleWrap),
            Op::NextBlock => Box::new(editor::ReviewJump(false, false)),
            Op::PreviousBlock => Box::new(editor::ReviewJump(true, false)),
            Op::NextFile => Box::new(editor::ReviewJump(false, true)),
            Op::PreviousFile => Box::new(editor::ReviewJump(true, true)),
            Op::ToggleStageBlock => Box::new(editor::BlockAction(false)),
            Op::DiscardBlock => Box::new(editor::BlockAction(true)),
            Op::ToggleStageHunk => Box::new(editor::HunkAction(false)),
            Op::DiscardHunk => Box::new(editor::HunkAction(true)),
            Op::ToggleStage => Box::new(editor::ToggleStage),
            Op::ToggleSection => Box::new(editor::ToggleSection),
            Op::MoveDown => Box::new(editor::MoveDown),
            Op::MoveUp => Box::new(editor::MoveUp),
            Op::MoveDownLine => Box::new(editor::MoveDownLine),
            Op::MoveUpLine => Box::new(editor::MoveUpLine),
            Op::MoveToViewportLine(viewport_line) => {
                Box::new(editor::MoveToViewportLine(viewport_line))
            }
            Op::MoveNextSection => Box::new(editor::MoveNextSection),
            Op::MovePrevSection => Box::new(editor::MovePrevSection),
            Op::MoveParentSection => Box::new(editor::MoveParentSection),
            Op::HalfPageUp => Box::new(editor::HalfPageUp),
            Op::HalfPageDown => Box::new(editor::HalfPageDown),
            Op::MoveTop => Box::new(editor::MoveTop),
            Op::MoveBottom => Box::new(editor::MoveBottom),
            Op::ScrollViewUp => Box::new(editor::ScrollViewUp),
            Op::ScrollViewDown => Box::new(editor::ScrollViewDown),
            Op::Search => Box::new(search::Search),
            Op::SearchBackward => Box::new(search::SearchBackward),
            Op::SearchClear => Box::new(search::SearchClear),
            Op::SearchNext => Box::new(search::SearchNext),
            Op::SearchPrevious => Box::new(search::SearchPrevious),
            Op::Checkout => Box::new(branch::Checkout),
            Op::CheckoutNewBranch => Box::new(branch::CheckoutNewBranch),
            Op::Spinoff => Box::new(branch::Spinoff),
            Op::Delete => Box::new(branch::Delete),
            Op::Rename => Box::new(branch::Rename),
            Op::Commit => Box::new(commit::Commit),
            Op::CommitAmend => Box::new(commit::CommitAmend),
            Op::CommitExtend => Box::new(commit::CommitExtend),
            Op::FetchAll => Box::new(fetch::FetchAll),
            Op::FetchElsewhere => Box::new(fetch::FetchElsewhere),
            Op::FetchPushRemote => Box::new(fetch::FetchPushRemote),
            Op::FetchUpstream => Box::new(fetch::FetchUpstream),
            Op::LogCurrent => Box::new(log::LogCurrent),
            Op::LogLocalBranches => Box::new(log::LogLocalBranches),
            Op::LogAllBranches => Box::new(log::LogAllBranches),
            Op::LogAllRefs => Box::new(log::LogAllRefs),
            Op::PullFromPushRemote => Box::new(pull::PullFromPushRemote),
            Op::PullFromUpstream => Box::new(pull::PullFromUpstream),
            Op::PullFromElsewhere => Box::new(pull::PullFromElsewhere),
            Op::PushBranch => Box::new(network::Transfer(true)),
            Op::FetchBranch => Box::new(network::Transfer(false)),
            Op::PushToPushRemote => Box::new(push::PushToPushRemote),
            Op::PushToUpstream => Box::new(push::PushToUpstream),
            Op::PushToElsewhere => Box::new(push::PushToElsewhere),
            Op::RebaseAbort => Box::new(rebase::RebaseAbort),
            Op::RebaseContinue => Box::new(rebase::RebaseContinue),
            Op::RebaseElsewhere => Box::new(rebase::RebaseElsewhere),
            Op::ShowStatus => Box::new(editor::ShowStatus),
            Op::ShowRefs => Box::new(show_refs::ShowRefs),
            Op::Stash => Box::new(stash::Stash),
            Op::StashApply => Box::new(stash::StashApply),
            Op::StashIndex => Box::new(stash::StashIndex),
            Op::StashWorktree => Box::new(stash::StashWorktree),
            Op::StashKeepIndex => Box::new(stash::StashKeepIndex),
            Op::StashPop => Box::new(stash::StashPop),
            Op::StashDrop => Box::new(stash::StashDrop),

            Op::CommitFixup => Box::new(commit::CommitFixup),
            Op::CommitInstantFixup => Box::new(commit::CommitInstantFixup),
            Op::Discard => Box::new(discard::Discard),
            Op::LogOther => Box::new(log::LogOther),
            Op::RebaseAutosquash => Box::new(rebase::RebaseAutosquash),
            Op::RebaseInteractive => Box::new(rebase::RebaseInteractive),
            Op::ResetSoft => Box::new(reset::ResetSoft),
            Op::ResetMixed => Box::new(reset::ResetMixed),
            Op::ResetHard => Box::new(reset::ResetHard),
            Op::RevertAbort => Box::new(revert::RevertAbort),
            Op::RevertContinue => Box::new(revert::RevertContinue),
            Op::RevertCommit => Box::new(revert::RevertCommit),
            Op::CherryPickAbort => Box::new(cherry_pick::CherryPickAbort),
            Op::CherryPickContinue => Box::new(cherry_pick::CherryPickContinue),
            Op::CherryPick => Box::new(cherry_pick::CherryPick),
            Op::Show => Box::new(show::Show),
            Op::Stage => Box::new(stage::Stage),
            Op::Unstage => Box::new(unstage::Unstage),
            Op::Apply => Box::new(apply::Apply),
            Op::Reverse => Box::new(reverse::Reverse),
            Op::CopyHash => Box::new(copy_hash::CopyHash),
            Op::Blame => Box::new(blame::Blame),

            Op::AddRemote => Box::new(remote::AddRemote),
            Op::RemoveRemote => Box::new(remote::RemoveRemote),
            Op::RenameRemote => Box::new(remote::RenameRemote),

            Op::Merge => Box::new(merge::Merge),
            Op::MergeAbort => Box::new(merge::MergeAbort),
            Op::MergeContinue => Box::new(merge::MergeContinue),
        }
    }
}

pub(crate) fn load_file_action(key: crate::repository::status::FileKey, op: Op) -> Action {
    Action::LoadFile { key, op }
}

/// Share typed branch endpoints with presentation without parsing command labels.
pub(crate) fn transfer_endpoints(
    state: &CommandContext<'_>,
    repository: &git2::Repository,
    push: bool,
) -> (String, Option<String>) {
    network::Transfer(push).endpoints(state, repository)
}

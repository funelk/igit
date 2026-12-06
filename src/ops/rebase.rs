use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::repository::refs::Reference as Ref;
use crate::{ops::command::arg::Arg, view_model::document::item::ItemData};
use std::{
    ffi::{OsStr, OsString},
    process::Command,
};

pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_flag("--keep-empty", "Keep empty commits", false),
        Arg::new_flag("--preserve-merges", "Preserve merges", false),
        Arg::new_flag(
            "--committer-date-is-author-date",
            "Lie about committer date",
            false,
        ),
        Arg::new_flag("--autosquash", "Autosquash", false),
        Arg::new_flag("--autostash", "Autostash", true),
        Arg::new_flag("--interactive", "Interactive", false),
        Arg::new_flag("--no-verify", "Disable hooks", false),
    ]
}

pub(crate) struct RebaseContinue;
impl OpTrait for RebaseContinue {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["rebase", "--continue"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "continue".into()
    }
}

pub(crate) struct RebaseAbort;
impl OpTrait for RebaseAbort {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::background(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["rebase", "--abort"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "abort".into()
    }
}

pub(crate) struct RebaseElsewhere;
impl OpTrait for RebaseElsewhere {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = match target {
            ItemData::Reference { kind, .. } => {
                Some(crate::repository::revision::Revision::Ref(kind.clone()))
            }
            _ => None,
        };
        Some(Action::pick_revision(
            "Rebase onto",
            default,
            crate::ops::command::Menu::Rebase,
            |rev, args| {
                Action::interactive(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.arg("rebase").args(args).arg(rev);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "onto elsewhere".into()
    }
}

pub(crate) struct RebaseInteractive;
impl OpTrait for RebaseInteractive {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let action = match target {
            ItemData::Commit { oid, .. }
            | ItemData::Reference {
                kind: Ref::Tag(oid),
                ..
            }
            | ItemData::Reference {
                kind: Ref::Head(oid),
                ..
            } => {
                let rev = OsString::from(oid);
                Action::interactive(Some(crate::ops::command::Menu::Rebase), move |args| {
                    rebase_interactive_cmd(args, &rev)
                })
            }
            _ => return None,
        };

        Some(action)
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "interactively".into()
    }
}

fn rebase_interactive_cmd(args: &[OsString], rev: &OsStr) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(["rebase", "-i"]);
    cmd.args(args);
    cmd.arg(parent(rev));
    cmd
}

fn parent(reference: &OsStr) -> OsString {
    let mut parent = reference.to_os_string();
    parent.push("^");
    parent
}

pub(crate) struct RebaseAutosquash;
impl OpTrait for RebaseAutosquash {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let action = match target {
            ItemData::Commit { oid, .. }
            | ItemData::Reference {
                kind: Ref::Tag(oid),
                ..
            }
            | ItemData::Reference {
                kind: Ref::Head(oid),
                ..
            } => {
                let rev = OsString::from(oid);
                Action::interactive(Some(crate::ops::command::Menu::Rebase), move |args| {
                    rebase_autosquash_cmd(args, &rev)
                })
            }
            _ => return None,
        };

        Some(action)
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "autosquash".into()
    }
}

fn rebase_autosquash_cmd(args: &[OsString], rev: &OsStr) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(["rebase", "-i", "--autosquash", "--keep-empty"]);
    cmd.args(args);
    cmd.arg(rev);
    cmd
}

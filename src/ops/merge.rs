use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::{ops::command::arg::Arg, view_model::document::item::ItemData};

use std::process::Command;

pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_flag("--ff-only", "Fast-forward only", false),
        Arg::new_flag("--no-ff", "No fast-forward", false),
    ]
}

pub(crate) struct MergeContinue;
impl OpTrait for MergeContinue {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["merge", "--continue"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "continue".into()
    }
}

pub(crate) struct MergeAbort;
impl OpTrait for MergeAbort {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["merge", "--abort"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "abort".into()
    }
}

pub(crate) struct Merge;
impl OpTrait for Merge {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = target.rev();
        Some(Action::pick_revision(
            "Merge",
            default,
            crate::ops::command::Menu::Merge,
            |rev, args| {
                Action::interactive(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.arg("merge").args(args).arg(rev);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "merge".into()
    }
}

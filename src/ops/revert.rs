use super::{Action, OpTrait};
use crate::{
    ops::CommandContext,
    ops::command::{Menu, arg::Arg},
    view_model::document::item::ItemData,
};
use std::process::Command;
pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        // -m Replay merge relative to parent (--mainline=)
        Arg::new_flag("--edit", "Edit commit message", true),
        Arg::new_flag("--no-edit", "Don't edit commit message", false),
        // =s Strategy (--strategy=)
        Arg::new_flag("--signoff", "Add Signed-off-by lines", false),
    ]
}

pub(crate) struct RevertAbort;
impl OpTrait for RevertAbort {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["revert", "--abort"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Abort".into()
    }
}

pub(crate) struct RevertContinue;
impl OpTrait for RevertContinue {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["revert", "--continue"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Continue".into()
    }
}

pub(crate) struct RevertCommit;
impl OpTrait for RevertCommit {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::prompt(
            "Revert commit",
            target.rev().map(|rev| rev.shorthand().to_owned()),
            |value| {
                Action::interactive(Some(Menu::Revert), move |args| {
                    let mut cmd = Command::new("git");
                    cmd.args(["revert"]).args(args).arg(value);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Revert commit(s)".into()
    }
}

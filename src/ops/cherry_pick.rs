use crate::ops::CommandContext;
use std::process::Command;

use crate::{ops::command::arg::Arg, view_model::document::item::ItemData};

use super::{Action, OpTrait};

pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_flag("--no-commit", "Don't commit", false),
        Arg::new_flag("--signoff", "Add Signed-off-by lines", false),
        Arg::new_flag("--edit", "Edit commit message", false),
    ]
}

pub(crate) struct CherryPickAbort;
impl OpTrait for CherryPickAbort {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["cherry-pick", "--abort"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Abort".into()
    }
}

pub(crate) struct CherryPickContinue;
impl OpTrait for CherryPickContinue {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::interactive(None, |_| {
            let mut cmd = Command::new("git");
            cmd.args(["cherry-pick", "--continue"]);
            cmd
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Continue".into()
    }
}

pub(crate) struct CherryPick;
impl OpTrait for CherryPick {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = target.rev();
        Some(Action::pick_revision(
            "Cherry-pick",
            default,
            crate::ops::command::Menu::CherryPick,
            |rev, args| {
                Action::interactive(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.arg("cherry-pick").args(args).arg(rev);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Cherry-pick commit(s)".into()
    }
}

use super::{Action, OpTrait};
use crate::{
    ops::CommandContext,
    ops::command::{Menu, arg::Arg},
    view_model::document::item::ItemData,
};
use std::process::Command;
pub(crate) fn init_args() -> Vec<Arg> {
    vec![]
}

pub(crate) struct ResetSoft;
impl OpTrait for ResetSoft {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::prompt(
            "Soft reset to",
            target.rev().map(|rev| rev.shorthand().to_owned()),
            |value| {
                Action::background(Some(Menu::Reset), move |args| {
                    let mut cmd = Command::new("git");
                    cmd.args(["reset", "--soft"]).args(args).arg(value);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "soft".into()
    }
}

pub(crate) struct ResetMixed;
impl OpTrait for ResetMixed {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::prompt(
            "Mixed reset to",
            target.rev().map(|rev| rev.shorthand().to_owned()),
            |value| {
                Action::background(Some(Menu::Reset), move |args| {
                    let mut cmd = Command::new("git");
                    cmd.args(["reset", "--mixed"]).args(args).arg(value);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "mixed".into()
    }
}

pub(crate) struct ResetHard;
impl OpTrait for ResetHard {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::prompt(
            "Hard reset to",
            target.rev().map(|rev| rev.shorthand().to_owned()),
            |value| {
                Action::background(Some(Menu::Reset), move |args| {
                    let mut cmd = Command::new("git");
                    cmd.args(["reset", "--hard"]).args(args).arg(value);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "hard".into()
    }
}

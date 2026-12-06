use super::{Action, OpTrait};
use crate::{
    ops::CommandContext,
    ops::command::{Menu, arg::Arg},
    view_model::document::item::ItemData,
};
use std::process::Command;
pub(crate) fn init_args() -> Vec<Arg> {
    vec![
        Arg::new_flag("--include-untracked", "Also save untracked files", true),
        Arg::new_flag("--all", "Also save untracked and ignored files", false),
    ]
}

pub(crate) struct Stash;
impl OpTrait for Stash {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt("Stash message", None, |message| {
            Action::background(Some(Menu::Stash), move |args| {
                let mut cmd = Command::new("git");
                cmd.args(["stash", "push"]).args(args);
                if !message.is_empty() {
                    cmd.args(["--message", &message]);
                }
                cmd
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "both".into()
    }
}

pub(crate) struct StashIndex;
impl OpTrait for StashIndex {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt("Stash message", None, |message| {
            Action::background(None, move |args| {
                let mut cmd = Command::new("git");
                cmd.args(["stash", "push", "--staged"]).args(args);
                if !message.is_empty() {
                    cmd.args(["--message", &message]);
                }
                cmd
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "index".into()
    }
}

pub(crate) struct StashKeepIndex;
impl OpTrait for StashKeepIndex {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt("Stash message", None, |message| {
            Action::background(Some(Menu::Stash), move |args| {
                let mut cmd = Command::new("git");
                cmd.args(["stash", "push", "--keep-index"]).args(args);
                if !message.is_empty() {
                    cmd.args(["--message", &message]);
                }
                cmd
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "keeping index".into()
    }
}

pub(crate) struct StashWorktree;
impl OpTrait for StashWorktree {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::StashWorktree)
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "worktree".into()
    }
}

pub(crate) struct StashPop;
impl OpTrait for StashPop {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = match target {
            ItemData::Stash { id, .. } => id.to_string(),
            _ => "0".into(),
        };
        Some(Action::prompt("Pop stash", Some(default), |value| {
            Action::background(None, move |_| {
                let mut cmd = Command::new("git");
                cmd.args(["stash", "pop", "-q"]).arg(value);
                cmd
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "pop".into()
    }
}

pub(crate) struct StashApply;
impl OpTrait for StashApply {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = match target {
            ItemData::Stash { id, .. } => id.to_string(),
            _ => "0".into(),
        };
        Some(Action::prompt("Apply stash", Some(default), |value| {
            Action::background(None, move |_| {
                let mut cmd = Command::new("git");
                cmd.args(["stash", "apply", "-q"]).arg(value);
                cmd
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "apply".into()
    }
}

pub(crate) struct StashDrop;
impl OpTrait for StashDrop {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = match target {
            ItemData::Stash { id, .. } => id.to_string(),
            _ => "0".into(),
        };
        Some(Action::prompt("Drop stash", Some(default), |value| {
            Action::background(None, move |_| {
                let mut cmd = Command::new("git");
                cmd.args(["stash", "drop"]).arg(value);
                cmd
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "drop".into()
    }
}

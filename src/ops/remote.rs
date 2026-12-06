use super::{Action, OpTrait};
use crate::{ops::CommandContext, view_model::document::item::ItemData};
use std::process::Command;

pub(crate) struct AddRemote;
impl OpTrait for AddRemote {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt("Remote name", None, |name| {
            Action::prompt("Remote url", None, |url| {
                Action::background(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.args(["remote", "add", &name, &url]);
                    cmd
                })
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "add remote".into()
    }
}
pub(crate) struct RenameRemote;
impl OpTrait for RenameRemote {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt("Rename remote", None, |name| {
            Action::prompt("Rename to", None, |new_name| {
                Action::background(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.args(["remote", "rename", &name, &new_name]);
                    cmd
                })
            })
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "rename remote".into()
    }
}
pub(crate) struct RemoveRemote;
impl OpTrait for RemoveRemote {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt("Delete remote", None, |name| {
            Action::confirm(
                "Really delete remote (y or n)",
                Action::background(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.args(["remote", "remove", &name]);
                    cmd
                }),
            )
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "remove remote".into()
    }
}

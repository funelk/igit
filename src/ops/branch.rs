use super::{Action, OpTrait};
use crate::{
    Result,
    error::Error,
    ops::CommandContext,
    ops::command::{Menu, arg::Arg},
    repository::{
        git::{
            does_branch_exist, get_current_branch, get_current_branch_name, is_branch_merged,
            remote::get_branch_upstream,
        },
        refs::Reference as Ref,
    },
    view_model::document::item::ItemData,
};
use std::process::Command;

pub(crate) fn init_args() -> Vec<Arg> {
    vec![]
}

pub(crate) struct Checkout;
impl OpTrait for Checkout {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::pick_revision(
            "Checkout",
            target.rev(),
            Menu::Branch,
            |rev, _| {
                Action::background(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.args(["checkout", &rev]);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Checkout branch/revision".into()
    }
}
pub(crate) struct CheckoutNewBranch;
impl OpTrait for CheckoutNewBranch {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::prompt(
            "Create and checkout branch:",
            None,
            |name| {
                Action::background(None, move |_| {
                    let mut cmd = Command::new("git");
                    cmd.args(["checkout", "-b", &name]);
                    cmd
                })
            },
        ))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Checkout new branch".into()
    }
}
pub(crate) struct Delete;
impl OpTrait for Delete {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::pick_branch("Delete", target.rev(), true, delete))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Delete branch".into()
    }
}
pub(crate) fn delete(branch: String) -> Action {
    Action::resolve(move |repo| {
        if branch.is_empty() {
            return Err(Error::BranchNameRequired);
        }
        if get_current_branch_name(repo)? == branch {
            return Err(Error::CannotDeleteCurrentBranch);
        }
        let force = !is_branch_merged(repo, &branch).unwrap_or(false);
        let action = Action::background(None, move |_| {
            let mut cmd = Command::new("git");
            cmd.args(["branch", "-d"]);
            if force {
                cmd.arg("-f");
            }
            cmd.arg(branch);
            cmd
        });
        Ok(if force {
            Action::confirm(
                "Branch is not fully merged. Really delete? (y or n)",
                action,
            )
        } else {
            action
        })
    })
}

pub(crate) struct Rename;
impl OpTrait for Rename {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        Some(Action::pick_branch(
            "Rename branch",
            target.rev(),
            false,
            |old_name| {
                Action::prompt("Rename branch to", None, |new_name| {
                    if new_name.is_empty() {
                        return Action::Fail(Error::BranchNameRequired);
                    }
                    Action::background(None, move |_| {
                        let mut cmd = Command::new("git");
                        cmd.args(["branch", "-m", &old_name, &new_name]);
                        cmd
                    })
                })
            },
        ))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Rename branch".into()
    }
}
pub(crate) struct Spinoff;
impl OpTrait for Spinoff {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let default = match target {
            ItemData::Reference {
                kind: Ref::Head(name),
                ..
            } => Some(name.clone()),
            _ => None,
        };
        Some(Action::prompt("Name for new branch", default, |name| {
            Action::resolve(move |repo| spinoff(repo, name))
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Spinoff branch".into()
    }
}
fn spinoff(repo: &git2::Repository, name: String) -> Result<Action> {
    if name.is_empty() {
        return Err(Error::BranchNameRequired);
    }
    if does_branch_exist(repo, &name)? {
        return Err(Error::SpinoffBranchExists(name));
    }
    let current = get_current_branch(repo)?;
    let current_name = get_current_branch_name(repo)?;
    if current_name == name {
        return Err(Error::CannotSpinoffCurrentBranch);
    }
    let base = repo.head().map_err(Error::GetHead)?.target();
    let upstream = get_branch_upstream(&current)?.map(|branch| branch.into_reference().target());
    let mut checkout = Command::new("git");
    checkout.args(["checkout", "-b", &name]);
    if upstream.is_none() || base == upstream.flatten() {
        return Ok(Action::InfoAfter {
            action: Box::new(Action::background(None, move |_| checkout)),
            message: format!("Branch {current_name} not changed"),
        });
    }
    let base = base.ok_or(Error::BaseCommitOid)?;
    let upstream = upstream.flatten().ok_or(Error::UpstreamCommitOid)?;
    let merge_base = repo
        .merge_base(base, upstream)
        .map_err(|e| Error::MutationRejected(e.to_string()))?;
    let mut reset = Command::new("git");
    reset.args([
        "update-ref",
        "-m",
        &format!(r##""reset: moving to {merge_base}""##),
        &format!("refs/heads/{current_name}"),
        &merge_base.to_string(),
        &base.to_string(),
    ]);
    Ok(Action::background_batch(None, move |_| {
        vec![(checkout, vec![]), (reset, vec![])]
    }))
}

//! Context-aware transfers. A selected ref is captured before opening a prompt;
//! changing the selection cannot silently turn a branch transfer into HEAD.
use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::{repository::refs::Reference, view_model::document::item::ItemData};

pub(crate) struct Transfer(pub bool);
impl OpTrait for Transfer {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        use crate::repository::network::TransferTarget;
        let target = match target {
            ItemData::Reference {
                kind: Reference::Head(name),
                ..
            } => TransferTarget::Local(name.clone()),
            ItemData::Reference {
                kind: Reference::Remote(name),
                ..
            } if !self.0 => TransferTarget::Remote(name.clone()),
            ItemData::Reference { .. } => return None,
            _ => TransferTarget::Current,
        };
        Some(Action::Transfer {
            target,
            push: self.0,
        })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        if self.0 { "Push" } else { "Fetch" }.into()
    }

    fn display_in(&self, state: &CommandContext<'_>, repository: &git2::Repository) -> String {
        let (name, remote) = self.endpoints(state, repository);
        format!(
            "{} {name}{}",
            if self.0 { "Push" } else { "Fetch" },
            remote.map_or_else(
                || " · choose remote".into(),
                |remote| format!(" {} {remote}", if self.0 { "→" } else { "←" })
            )
        )
    }
}

impl Transfer {
    /// Presentation metadata shared with the workflow form; no display-string parsing.
    pub(crate) fn endpoints(
        &self,
        state: &CommandContext<'_>,
        repository: &git2::Repository,
    ) -> (String, Option<String>) {
        let target = state.target;
        let name = match target {
            ItemData::Reference {
                kind: Reference::Head(name) | Reference::Remote(name),
                ..
            } => name.clone(),
            _ => crate::repository::git::get_current_branch_name(repository)
                .unwrap_or_else(|_| "current branch".into()),
        };
        let selected = match target {
            ItemData::Reference {
                kind: Reference::Head(name),
                ..
            } => crate::repository::network::TransferTarget::Local(name.clone()),
            ItemData::Reference {
                kind: Reference::Remote(name),
                ..
            } => crate::repository::network::TransferTarget::Remote(name.clone()),
            _ => crate::repository::network::TransferTarget::Current,
        };
        let remote = selected.resolve(repository).ok().and_then(|target| {
            target
                .remote(repository, self.0)
                .ok()
                .flatten()
                .map(|remote| {
                    target
                        .destination(repository, &remote)
                        .map_or(remote.clone(), |destination| {
                            format!("{remote}/{}", destination.trim_start_matches("refs/heads/"))
                        })
                })
        });
        (name, remote)
    }
}

/// Legacy destinations keep their distinct semantics; writes are one ordered batch.
#[derive(Clone, Copy)]
pub(super) enum NetworkVerb {
    Fetch,
    Push,
    Pull,
}
#[derive(Clone, Copy)]
pub(super) enum NetworkDestination {
    PushRemote,
    Upstream,
    Elsewhere,
}
impl NetworkVerb {
    fn name(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Push => "push",
            Self::Pull => "pull",
        }
    }

    fn menu(self) -> crate::ops::command::Menu {
        match self {
            Self::Fetch => crate::ops::command::Menu::Fetch,
            Self::Push => crate::ops::command::Menu::Push,
            Self::Pull => crate::ops::command::Menu::Pull,
        }
    }
}
pub(super) fn configured(verb: NetworkVerb, destination: NetworkDestination) -> Action {
    use crate::repository::git::{self, remote};
    Action::resolve(move |repo| {
        let guard = if matches!(verb, NetworkVerb::Pull) {
            Some(
                crate::repository::git::mutation::WriteGuard::checkout(repo)
                    .map_err(crate::error::Error::MutationRejected)?,
            )
        } else {
            None
        };
        if matches!(destination, NetworkDestination::Elsewhere) {
            return Ok(Action::prompt("Select remote", None, move |remote| {
                transfer_commands(verb, remote, None, vec![], guard)
            }));
        }
        // Capture the source before prompting: refresh or another UI must not retarget HEAD.
        let head = git::get_head_name(repo)?;
        let branch = git::get_current_branch_name(repo)?;
        match destination {
            NetworkDestination::PushRemote => {
                if let Some(remote) = remote::get_push_remote(repo)? {
                    return Ok(transfer_commands(
                        verb,
                        remote,
                        push_remote_refspec(verb, &head),
                        vec![],
                        guard,
                    ));
                }
                let prompt = match verb {
                    NetworkVerb::Fetch => "Set pushRemote then fetch",
                    NetworkVerb::Push => "Set pushRemote then push",
                    NetworkVerb::Pull => "Set pushRemote then pull",
                };
                Ok(Action::prompt(prompt, None, move |remote| {
                    Action::resolve(move |repo| {
                        repo.find_remote(&remote)
                            .map_err(crate::error::Error::GetRemote)?;
                        let mut config = std::process::Command::new("git");
                        config.args([
                            "config",
                            "--local",
                            "--",
                            &format!("branch.{branch}.pushRemote"),
                            &remote,
                        ]);
                        Ok(transfer_commands(
                            verb,
                            remote,
                            push_remote_refspec(verb, &head),
                            vec![config],
                            guard,
                        ))
                    })
                }))
            }
            NetworkDestination::Upstream => {
                if let Some((remote, upstream)) = remote::get_upstream_components(repo)? {
                    return Ok(transfer_commands(
                        verb,
                        remote,
                        upstream_refspec(verb, &head, &upstream),
                        vec![],
                        guard,
                    ));
                }
                let prompt = match verb {
                    NetworkVerb::Fetch => "Set upstream then fetch",
                    NetworkVerb::Push => "Set upstream then push",
                    NetworkVerb::Pull => "Set upstream then pull",
                };
                Ok(Action::prompt(prompt, None, move |upstream| {
                    Action::resolve(move |repo| {
                        let target = repo
                            .find_branch(&upstream, git2::BranchType::Remote)
                            .or_else(|_| repo.find_branch(&upstream, git2::BranchType::Local))
                            .map_err(crate::error::Error::GetCurrentBranchUpstream)?;
                        let short = target
                            .get()
                            .shorthand()
                            .map_err(|e| crate::error::Error::MutationRejected(e.to_string()))?;
                        let (remote, target_branch) = if target.get().is_remote() {
                            let remote = remote::get_remote_name(repo, &target)?;
                            let target_branch = short
                                .strip_prefix(&format!("{remote}/"))
                                .unwrap_or(short)
                                .to_owned();
                            (remote, target_branch)
                        } else {
                            (".".into(), short.to_string())
                        };
                        let mut set = std::process::Command::new("git");
                        set.args(["branch", "--set-upstream-to", &upstream, &branch]);
                        // Git warns but exits successfully for self-tracking. It
                        // installs no upstream, so there must be no transfer step.
                        if remote == "." && target_branch == branch {
                            return Ok(Action::guarded_background_batch(None, guard, move |_| {
                                vec![(set, vec![])]
                            }));
                        }
                        Ok(transfer_commands(
                            verb,
                            remote,
                            upstream_refspec(verb, &head, &target_branch),
                            vec![set],
                            guard,
                        ))
                    })
                }))
            }
            NetworkDestination::Elsewhere => unreachable!("handled before repository resolution"),
        }
    })
}

fn push_remote_refspec(verb: NetworkVerb, head: &str) -> Option<String> {
    match verb {
        NetworkVerb::Fetch => None,
        NetworkVerb::Push => Some(format!("{head}:{head}")),
        NetworkVerb::Pull => Some(head.into()),
    }
}

fn upstream_refspec(verb: NetworkVerb, head: &str, branch: &str) -> Option<String> {
    match verb {
        NetworkVerb::Fetch => None,
        NetworkVerb::Push => Some(format!("{head}:refs/heads/{branch}")),
        NetworkVerb::Pull => Some(format!("refs/heads/{branch}")),
    }
}

fn transfer_commands(
    verb: NetworkVerb,
    remote: String,
    refspec: Option<String>,
    setup: Vec<std::process::Command>,
    guard: Option<crate::repository::git::mutation::WriteGuard>,
) -> Action {
    Action::guarded_background_batch(Some(verb.menu()), guard, move |args| {
        let mut commands: Vec<_> = setup.into_iter().map(|cmd| (cmd, vec![])).collect();
        let mut cmd = std::process::Command::new("git");
        cmd.arg(verb.name()).args(args).arg(remote);
        if let Some(refspec) = refspec {
            cmd.arg(refspec);
        }
        commands.push((cmd, vec![]));
        commands
    })
}

#[cfg(test)]
mod tests {
    use super::{NetworkDestination, NetworkVerb, configured};
    use crate::{
        ops::{Action, CommandRequest},
        repository::{RepositoryContext, operations::OperationPlan},
        tests::helpers::{RepoTestContext, run},
    };
    use std::rc::Rc;

    #[test]
    fn pull_rejects_checkout_change_before_any_upstream_setup() {
        let ctx = RepoTestContext::setup_clone("pull-prompt-checkout-guard");
        run(
            &ctx.dir,
            &["git", "config", "--unset", "branch.main.remote"],
        );
        run(&ctx.dir, &["git", "config", "--unset", "branch.main.merge"]);
        run(&ctx.dir, &["git", "branch", "topic"]);
        let Action::Resolve(resolve) = configured(NetworkVerb::Pull, NetworkDestination::Upstream)
        else {
            panic!("capture repository identity")
        };
        let Action::Prompt { next, .. } = resolve(&ctx.local_repo).unwrap() else {
            panic!("upstream prompt")
        };
        run(&ctx.dir, &["git", "checkout", "topic"]);
        let Action::Resolve(resolve) = next("origin/main".into()) else {
            panic!("resolve upstream")
        };
        let Action::Command(CommandRequest::Background { build, guard, .. }) =
            resolve(&ctx.local_repo).unwrap()
        else {
            panic!("captured batch")
        };
        let context =
            RepositoryContext::try_from(Rc::new(git2::Repository::open(&ctx.dir).unwrap()))
                .unwrap();
        let mut commands = build(&[]);
        for (command, _) in &mut commands {
            context.bind_command(command);
        }
        let plan = OperationPlan::commands(commands).with_guard(guard);
        let error = context
            .operations()
            .execute(plan)
            .unwrap()
            .wait()
            .unwrap_err();
        assert!(
            error.to_string().contains("Checkout or HEAD changed"),
            "{error}"
        );
        assert!(
            ctx.local_repo
                .config()
                .unwrap()
                .get_string("branch.main.remote")
                .is_err()
        );
        assert_eq!(
            run(&ctx.dir, &["git", "branch", "--show-current"]).trim(),
            "topic"
        );
    }

    #[test]
    fn pull_guard_also_rejects_head_change_on_the_same_branch() {
        let ctx = RepoTestContext::setup_clone("pull-head-guard");
        let guard =
            crate::repository::git::mutation::WriteGuard::checkout(&ctx.local_repo).unwrap();
        run(
            &ctx.dir,
            &["git", "commit", "--allow-empty", "-m", "external tip"],
        );
        let mut command = std::process::Command::new("git");
        command
            .args(["config", "--local", "review.must-not-run", "true"])
            .current_dir(&ctx.dir);
        let error = crate::repository::git::mutation::execute_batch(
            vec![(command, vec![])],
            Some(guard),
            1024,
        )
        .unwrap_err();
        assert!(error.contains("Checkout or HEAD changed"));
        assert!(
            ctx.local_repo
                .config()
                .unwrap()
                .get_string("review.must-not-run")
                .is_err()
        );
    }
}

use std::ops::Deref;

use git2::{Branch, Repository};

use crate::{Result, repository::git};

use super::Error;

pub(crate) fn get_upstream(repo: &Repository) -> Result<Option<Branch<'_>>> {
    get_branch_upstream(&git::get_current_branch(repo)?)
}

pub(crate) fn get_branch_upstream<'repo>(branch: &Branch<'repo>) -> Result<Option<Branch<'repo>>> {
    match branch.upstream() {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.class() == git2::ErrorClass::Config => Ok(None),
        Err(e) => Err(Error::GetCurrentBranchUpstream(e)),
    }
}

pub(crate) fn get_remote_name(repo: &Repository, upstream: &Branch) -> Result<String> {
    let branch_full = String::from_utf8_lossy(upstream.get().name_bytes());

    Ok(String::from_utf8_lossy(
        repo.branch_remote_name(&branch_full)
            .map_err(Error::GetRemote)?
            .deref(),
    )
    .into_owned())
}

/// If the branch has an upstream, returns the remote name and branch name in that order.
/// Returns "." as remote if the current branch has no remote upstream.
///
/// Branch references would be used like this (in Magit)
///
/// // Remote branch
/// git … push -v origin feature-branch\:refs/heads/feature-branch
/// git … pull origin refs/heads/feature-branch
/// git … rebase --autostash origin/feature-branch
///
/// // Local branch
/// git … push -v . feature-branch\:refs/heads/main
/// git … pull . refs/heads/main
/// git … rebase --autostash main
pub(crate) fn get_upstream_components(repo: &Repository) -> Result<Option<(String, String)>> {
    let Some(upstream) = get_upstream(repo)? else {
        return Ok(None);
    };

    let branch = String::from_utf8_lossy(upstream.get().shorthand_bytes()).into_owned();

    if upstream.get().is_remote() {
        let remote_name = get_remote_name(repo, &upstream)?;
        let remote_prefix = format!("{remote_name}/");
        Ok(Some((remote_name, branch.replace(&remote_prefix, ""))))
    } else {
        Ok(Some((".".into(), branch)))
    }
}

pub(crate) fn get_upstream_shortname(repo: &Repository) -> Result<Option<String>> {
    let Some(upstream) = get_upstream(repo)? else {
        return Ok(None);
    };
    Ok(Some(
        String::from_utf8_lossy(upstream.get().shorthand_bytes()).into_owned(),
    ))
}

pub(crate) fn get_upstream_remote(repo: &Repository) -> Result<Option<String>> {
    let Some(upstream) = get_upstream(repo)? else {
        return Ok(None);
    };

    if upstream.get().is_remote() {
        let remote_name = get_remote_name(repo, &upstream)?;
        Ok(Some(remote_name))
    } else {
        Ok(None)
    }
}

pub(crate) fn get_push_remote(repo: &Repository) -> Result<Option<String>> {
    let push_remote_cfg = head_push_remote_cfg(repo)?;
    let config = repo.config().map_err(Error::ReadGitConfig)?;

    match config.get_entry(&push_remote_cfg) {
        Ok(entry) => Ok(Some(
            String::from_utf8_lossy(entry.value_bytes()).into_owned(),
        )),
        Err(e) if e.class() == git2::ErrorClass::Config => get_default_push_remote(repo),
        Err(e) => Err(Error::ReadGitConfig(e)),
    }
}

pub(crate) fn get_default_push_remote(repo: &Repository) -> Result<Option<String>> {
    let push_default_cfg = "remote.pushDefault";
    let config = repo.config().map_err(Error::ReadGitConfig)?;

    match config.get_entry(push_default_cfg) {
        Ok(entry) => Ok(Some(
            String::from_utf8_lossy(entry.value_bytes()).into_owned(),
        )),
        Err(e) if e.class() == git2::ErrorClass::Config => Ok(None),
        Err(e) => Err(Error::ReadGitConfig(e)),
    }
}

pub(crate) fn head_push_remote_cfg(repo: &Repository) -> Result<String> {
    let branch = git::get_current_branch_name(repo)?;
    let push_remote_cfg = format!("branch.{branch}.pushRemote");
    Ok(push_remote_cfg)
}

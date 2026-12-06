use git2::{Buf, Error, Repository};

use crate::{
    repo_setup_clone,
    repository::git::remote::{
        get_push_remote, get_upstream, get_upstream_components, head_push_remote_cfg,
    },
};

use super::run;

#[test]
fn remote_menu() {
    snapshot!(setup_clone!(), "M");
}

#[test]
fn add_remote_name_prompt() {
    snapshot!(setup_clone!(), "Ma");
}

#[test]
fn add_remote_url_prompt() {
    snapshot!(setup_clone!(), "Matest<enter>");
}

#[test]
fn add_remote() {
    snapshot!(setup_clone!(), "Matest<enter>localhost<enter>");
    // TODO Assert the remote is visible somewhere too
}

#[test]
fn rename_remote_name_prompt() {
    snapshot!(setup_clone!(), "Mr");
}

#[test]
fn rename_remote_new_name_prompt() {
    snapshot!(setup_clone!(), "Mrorigin<enter>");
}

#[test]
fn rename_remote() {
    snapshot!(setup_clone!(), "Mrorigin<enter>origin2<enter>");
}

#[test]
fn remove_remote() {
    snapshot!(setup_clone!(), "MKorigin<enter>y");
}

fn get_head_name(repo: &Repository) -> String {
    repo.head().unwrap().name().unwrap().into()
}

fn get_branch_remote(repo: &Repository) -> Result<Buf, Error> {
    repo.branch_upstream_remote(&get_head_name(repo))
}

fn get_branch_remote_str(repo: &Repository) -> String {
    get_branch_remote(repo).unwrap().as_str().unwrap().into()
}

#[test]
fn get_push_remote_tracks_config_updates() {
    let ctx = repo_setup_clone!();
    let repo = ctx.local_repo;

    let push_remote = get_push_remote(&repo).unwrap();
    assert_eq!(push_remote, None);

    let remote_name = get_branch_remote_str(&repo);
    let key = head_push_remote_cfg(&repo).unwrap();
    repo.config().unwrap().set_str(&key, &remote_name).unwrap();
    let push_remote = get_push_remote(&repo).unwrap();
    assert_eq!(push_remote, Some(remote_name));

    repo.config().unwrap().remove(&key).unwrap();
    let push_remote = get_push_remote(&repo).unwrap();
    assert_eq!(push_remote, None);
}

#[test]
fn get_upstream_basic() {
    let ctx = repo_setup_clone!();
    let repo = ctx.local_repo;
    let upstream = get_upstream(&repo).unwrap().unwrap();
    assert_eq!(upstream.name().unwrap().unwrap(), "origin/main");

    run(&ctx.dir, &["git", "branch", "--unset-upstream"]);
    let upstream = get_upstream(&repo).unwrap();
    assert!(upstream.is_none());
}

#[test]
fn get_upstream_components_of_remote_branch() {
    let ctx = repo_setup_clone!();
    let repo = ctx.local_repo;

    let (remote, branch) = get_upstream_components(&repo).unwrap().unwrap();
    assert_eq!(remote, "origin");
    assert_eq!(branch, "main");
}

#[test]
fn get_upstream_components_of_feature_branch() {
    let ctx = repo_setup_clone!();
    let repo = ctx.local_repo;
    run(&ctx.dir, &["git", "checkout", "-b", "feature-branch"]);
    run(&ctx.dir, &["git", "branch", "--set-upstream-to", "main"]);

    let (remote, branch) = get_upstream_components(&repo).unwrap().unwrap();
    assert_eq!(remote, ".");
    assert_eq!(branch, "main");
}

#[test]
fn get_push_remote_with_default() {
    let ctx = repo_setup_clone!();
    let repo = ctx.local_repo;

    let push_remote = get_push_remote(&repo).unwrap();
    assert_eq!(push_remote, None);

    run(&ctx.dir, &["git", "config", "remote.pushDefault", "origin"]);

    let push_remote = get_push_remote(&repo).unwrap();
    assert_eq!(push_remote.unwrap(), "origin");
}

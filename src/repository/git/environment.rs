//! Repository identity for every Git subprocess. Only explicit per-command index
//! overrides (used by temporary-index workflows) survive ambient environment.
use std::{path::Path, process::Command};
pub(crate) fn bind(command: &mut Command, workdir: &Path, git_dir: &Path) {
    let explicit_index = command
        .get_envs()
        .any(|(key, value)| key == "GIT_INDEX_FILE" && value.is_some());
    for key in [
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_SHALLOW_FILE",
        "GIT_PREFIX",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    ] {
        command.env_remove(key);
    }
    if !explicit_index {
        command.env_remove("GIT_INDEX_FILE");
    }
    let workdir = std::fs::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
    command
        .current_dir(&workdir)
        .env("GIT_DIR", git_dir)
        .env("GIT_WORK_TREE", workdir);
}

pub(crate) fn command(repo: &git2::Repository) -> Command {
    let mut command = Command::new("git");
    bind(
        &mut command,
        repo.workdir().unwrap_or(repo.path()),
        repo.path(),
    );
    command
}

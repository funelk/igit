//! Git status/diff models and bounded reads. No page or terminal ownership.
use super::process::run;
use crate::repository::status::{MetadataOptions, StatusEntry, StatusMetadata, StatusSnapshot};
use crate::utils::display::display_text;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};
pub(crate) const STATUS_LIMIT: usize = 32 * 1024 * 1024;
pub(crate) fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args(["--no-optional-locks", "--literal-pathspecs"])
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0");
    // Service paths come from an opened Context. Reopen explicitly, never from
    // ambient GIT_DIR/GIT_WORK_TREE. A missing repository fails in Git below.
    if let Ok(repo) = git2::Repository::open(dir) {
        super::environment::bind(&mut cmd, dir, repo.path());
    } else {
        super::environment::bind(&mut cmd, dir, &dir.join(".git"));
    }
    cmd
}

fn path(bytes: &[u8]) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(OsString::from_vec(bytes.to_vec()).into())
    }
    #[cfg(not(unix))]
    {
        Ok(std::str::from_utf8(bytes)
            .map_err(|_| "Unsupported path encoding")?
            .into())
    }
}

pub(crate) fn parse_status(bytes: &[u8]) -> Result<StatusSnapshot, String> {
    let mut result = StatusSnapshot::default();
    let mut records = bytes.split(|&b| b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        match record[0] {
            b'#' => {
                if let Some(branch) = record.strip_prefix(b"# branch.head ") {
                    result.branch = display_text(&String::from_utf8_lossy(branch));
                }
            }
            b'?' if record.starts_with(b"? ") => result.untracked.push(path(&record[2..])?),
            b'1' | b'2' | b'u' => {
                let fields = match record[0] {
                    b'1' => 9,
                    b'2' => 10,
                    _ => 11,
                };
                let parts: Vec<_> = record.splitn(fields, |&b| b == b' ').collect();
                if parts.len() != fields || parts[1].len() != 2 {
                    return Err("Malformed Git status record".into());
                }
                result.entries.push(StatusEntry {
                    path: path(parts[fields - 1])?,
                    xy: [parts[1][0], parts[1][1]],
                });
                if record[0] == b'2' {
                    records.next().ok_or("Missing rename source")?;
                }
            }
            b'!' => (),
            _ => return Err("Unknown Git status record".into()),
        }
    }
    Ok(result)
}

pub(crate) fn status(
    dir: &Path,
    untracked: bool,
    token: &AtomicBool,
) -> Result<StatusSnapshot, String> {
    let mut cmd = git(dir);
    cmd.args([
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--no-ahead-behind",
        "--no-renames",
        "--ignore-submodules=dirty",
    ])
    .arg(if untracked {
        "--untracked-files=normal"
    } else {
        "--untracked-files=no"
    });
    parse_status(&run(cmd, token, STATUS_LIMIT)?)
}

pub(crate) fn extras(dir: &Path, options: &MetadataOptions) -> Result<StatusMetadata, String> {
    let repo = git2::Repository::open(dir).map_err(|e| e.to_string())?;
    use crate::repository::operations::RepositoryOperation;
    let operation = [
        ("rebase-merge", RepositoryOperation::Rebase),
        ("rebase-apply", RepositoryOperation::RebaseApply),
        ("MERGE_HEAD", RepositoryOperation::Merge),
        ("CHERRY_PICK_HEAD", RepositoryOperation::CherryPick),
        ("REVERT_HEAD", RepositoryOperation::Revert),
    ]
    .into_iter()
    .find(|(file, _)| repo.path().join(file).exists())
    .map(|(_, kind)| kind);
    let commits = if !options.include_commits {
        Vec::new()
    } else {
        let mut walk = repo.revwalk().map_err(|e| e.to_string())?;
        if walk.push_head().is_err() {
            Vec::new()
        } else {
            walk.take(options.commit_limit)
                .map(|id| {
                    let commit = repo
                        .find_commit(id.map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?;
                    Ok(super::commit_summary(
                        &commit,
                        String::from_utf8_lossy(
                            &commit.as_object().short_id().map_err(|e| e.to_string())?,
                        )
                        .to_string(),
                        usize::MAX,
                        usize::MAX,
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?
        }
    };
    let stashes = if !options.include_stashes {
        Vec::new()
    } else {
        super::history_query::stash_list(&repo, options.stash_limit)
            .unwrap_or_default()
            .into_iter()
            .map(|entry| crate::repository::status::StashSummary {
                reference: format!("stash@{{{}}}", entry.index),
                message: entry.message,
            })
            .collect()
    };
    Ok(StatusMetadata {
        operation,
        commits,
        stashes,
    })
}

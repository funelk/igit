//! Worktree-only stash as one admitted operation, identified by object IDs.
use super::{
    OperationOutput,
    git::{environment, mutation},
};
use std::{path::Path, process::Command};
const OUTPUT: usize = 1024 * 1024;

fn execute(dir: &Path, git_dir: &Path, args: &[&str]) -> Result<OperationOutput, String> {
    let mut cmd = Command::new("git");
    cmd.args(args);
    environment::bind(&mut cmd, dir, git_dir);
    mutation::execute(cmd, Vec::new(), None, OUTPUT)
}

fn append(all: &mut OperationOutput, mut next: OperationOutput) {
    all.steps.append(&mut next.steps);
    for (target, source) in [
        (&mut all.stdout, next.stdout),
        (&mut all.stderr, next.stderr),
    ] {
        let keep = source.len().min(OUTPUT.saturating_sub(target.len()));
        target.extend_from_slice(&source[..keep]);
        all.truncated |= keep != source.len();
    }
    all.truncated |= next.truncated;
    all.status = next.status;
}

pub(super) fn worktree(
    dir: &Path,
    git_dir: &Path,
    message: &str,
    untracked: bool,
    ignored: bool,
) -> Result<OperationOutput, String> {
    worktree_with(git_dir, message, untracked, ignored, &mut |args| {
        execute(dir, git_dir, args)
    })
}

fn worktree_with(
    git_dir: &Path,
    message: &str,
    untracked: bool,
    ignored: bool,
    run: &mut impl FnMut(&[&str]) -> Result<OperationOutput, String>,
) -> Result<OperationOutput, String> {
    let repo = git2::Repository::open(git_dir).map_err(|e| e.to_string())?;
    let statuses = repo
        .statuses(Some(
            git2::StatusOptions::new()
                .include_untracked(untracked)
                .include_ignored(ignored),
        ))
        .map_err(|e| e.to_string())?;
    let staged = statuses.iter().any(|e| {
        e.status().intersects(
            git2::Status::INDEX_NEW
                | git2::Status::INDEX_MODIFIED
                | git2::Status::INDEX_DELETED
                | git2::Status::INDEX_RENAMED
                | git2::Status::INDEX_TYPECHANGE,
        )
    });
    let changed = statuses.iter().any(|e| {
        e.status().intersects(
            git2::Status::WT_NEW
                | git2::Status::WT_MODIFIED
                | git2::Status::WT_DELETED
                | git2::Status::WT_RENAMED
                | git2::Status::WT_TYPECHANGE,
        ) || (ignored && e.status().contains(git2::Status::IGNORED))
    });
    if !changed {
        return Err("No worktree changes to stash".into());
    }
    drop(statuses);
    let mut args = vec!["stash", "push"];
    if ignored {
        args.push("--all");
    } else if untracked {
        args.push("--include-untracked");
    }
    if !message.is_empty() {
        args.extend(["--message", message]);
    }
    if !staged {
        return run(&args);
    }
    // A unique reflog label identifies our object even if another Git client
    // pushes a stash before this worker reads refs/stash again.
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let marker = format!(
        "igit-index-recovery-{:x}-{nonce:x}-{:x}",
        std::process::id(),
        SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let created = run(&["stash", "push", "--staged", "--message", &marker]);
    let temp = repo.reflog("refs/stash").ok().and_then(|log| {
        log.iter()
            .find(|entry| {
                entry
                    .message()
                    .ok()
                    .flatten()
                    .is_some_and(|message| message.ends_with(&marker))
            })
            .map(|entry| entry.id_new())
    });
    let mut output = created.map_err(|error| match temp {
        Some(oid) => format!(
            "Index stash failed: {error}. Recovery object {oid} retained; inspect before retrying"
        ),
        None => format!("Index stash failed: {error}; inspect worktree/index before retrying"),
    })?;
    if !output.status.success() {
        if let Some(temp) = temp {
            output.stderr.extend_from_slice(
                format!(
                    "\nTemporary index stash retained as {temp}; inspect it before retrying.\n"
                )
                .as_bytes(),
            );
        }
        return Ok(output);
    }
    let temp = temp.ok_or(
        "Index stash did not produce an identifiable object; no worktree stash was attempted",
    )?;
    let saved = run(&args);
    let saved_ok = saved.as_ref().is_ok_and(|step| step.status.success());
    let failed_status = saved.as_ref().ok().map(|step| step.status);
    match saved {
        Ok(step) => append(&mut output, step),
        Err(error) => output
            .stderr
            .extend_from_slice(format!("\nWorktree stash could not run: {error}\n").as_bytes()),
    }
    // Always try to restore the captured object, never a positional stash@{N}.
    let restored = run(&["stash", "apply", "--quiet", "--index", &temp.to_string()]);
    match restored {
        Ok(step) => {
            let restored_ok = step.status.success();
            append(&mut output, step);
            if !saved_ok || !restored_ok {
                if let Some(status) = failed_status.filter(|_| !saved_ok) {
                    output.status = status;
                }
                let notice = format!(
                    "\nWorktree stash did not complete cleanly. Index recovery object {temp} is retained in refs/stash; inspect worktree/index before retrying.\n"
                );
                output.stderr.extend_from_slice(notice.as_bytes());
                return if !saved_ok && failed_status.is_none() {
                    Err(String::from_utf8_lossy(&output.stderr).into_owned())
                } else {
                    Ok(output)
                };
            }
        }
        Err(error) => {
            return Err(format!(
                "Index restore failed: {error}. Recovery stash {temp} retained; do not retry blindly"
            ));
        }
    }
    // Identity lookup and removal share the refs/stash lock. Resolving an
    // ordinal before calling stash_drop would reintroduce an external-writer race.
    if let Err(error) = remove_recovery_stash(git_dir, temp) {
        output.stderr.extend_from_slice(
            format!(
                "\nIndex restored; cleanup failed ({error}). Recovery object {temp} retained.\n"
            )
            .as_bytes(),
        );
    }
    Ok(output)
}

fn remove_recovery_stash(git_dir: &Path, oid: git2::Oid) -> Result<(), git2::Error> {
    let repo = git2::Repository::open(git_dir)?;
    let mut transaction = repo.transaction()?;
    transaction.lock_ref("refs/stash")?;
    let mut log = repo.reflog("refs/stash")?;
    let position = log
        .iter()
        .position(|entry| entry.id_new() == oid)
        .ok_or_else(|| git2::Error::from_str("Recovery stash no longer exists in reflog"))?;
    log.remove(position, true)?;
    if log.is_empty() {
        transaction.remove("refs/stash")?;
    } else if position == 0 {
        let newest = log.get(0).unwrap();
        let signature = newest.committer();
        transaction.set_target(
            "refs/stash",
            newest.id_new(),
            Some(&signature),
            "igit recovery cleanup",
        )?;
    }
    transaction.set_reflog("refs/stash", log)?;
    transaction.commit()
}

#[cfg(test)]
mod tests {
    use super::{Command, Path, execute, worktree_with};
    use std::fs;
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn fixture() -> temp_dir::TempDir {
        let dir = temp_dir::TempDir::new().unwrap();
        git(dir.path(), &["init", "-q"]);
        fs::write(dir.path().join("index.txt"), "base\n").unwrap();
        fs::write(dir.path().join("work.txt"), "base\n").unwrap();
        git(dir.path(), &["add", "."]);
        git(
            dir.path(),
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "base",
            ],
        );
        fs::write(dir.path().join("index.txt"), "staged\n").unwrap();
        git(dir.path(), &["add", "index.txt"]);
        fs::write(dir.path().join("work.txt"), "work\n").unwrap();
        fs::write(dir.path().join("new.txt"), "new\n").unwrap();
        dir
    }

    #[test]
    fn worktree_stash_restores_index_and_cleans_only_its_temporary_object() {
        let dir = fixture();
        let git_dir = dir.path().join(".git");
        let mut inserted = false;
        let result = worktree_with(&git_dir, "worktree", true, false, &mut |args| {
            if args.starts_with(&["stash", "apply"]) && !inserted {
                inserted = true;
                fs::write(dir.path().join("competitor.txt"), "other\n").unwrap();
                let other = execute(
                    dir.path(),
                    &git_dir,
                    &["stash", "push", "-u", "-m", "competitor"],
                )?;
                assert!(other.status.success());
            }
            execute(dir.path(), &git_dir, args)
        })
        .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(git(dir.path(), &["diff", "--cached"]).contains("+staged"));
        assert!(git(dir.path(), &["diff"]).is_empty());
        let stashes = git(dir.path(), &["stash", "list"]);
        assert_eq!(stashes.lines().count(), 2, "{stashes}");
        assert!(stashes.contains("competitor") && stashes.contains("worktree"));
        assert!(
            !stashes.contains("WIP on"),
            "temporary stash was retained: {stashes}"
        );
    }

    #[test]
    fn concurrent_push_before_identity_capture_does_not_replace_our_recovery_target() {
        let dir = fixture();
        let git_dir = dir.path().join(".git");
        let other = git(
            dir.path(),
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "stash",
                "create",
            ],
        );
        let result = worktree_with(&git_dir, "worktree", true, false, &mut |args| {
            let output = execute(dir.path(), &git_dir, args)?;
            if args.contains(&"--staged") && output.status.success() {
                let competing = execute(
                    dir.path(),
                    &git_dir,
                    &["stash", "store", "-m", "competitor", other.trim()],
                )?;
                assert!(competing.status.success());
            }
            Ok(output)
        })
        .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(git(dir.path(), &["diff", "--cached"]).contains("+staged"));
        let stashes = git(dir.path(), &["stash", "list"]);
        assert_eq!(stashes.lines().count(), 2, "{stashes}");
        assert!(stashes.contains("competitor") && stashes.contains("worktree"));
        assert!(!stashes.contains("igit-index-recovery"));
    }

    #[test]
    fn intermediate_failure_recovers_index_and_retains_the_recovery_object() {
        let dir = fixture();
        let git_dir = dir.path().join(".git");
        let result = worktree_with(&git_dir, "worktree", true, false, &mut |args| {
            if args.starts_with(&["stash", "push"])
                && args.contains(&"--message")
                && !args.contains(&"--staged")
            {
                execute(dir.path(), &git_dir, &["--review-invalid-option"])
            } else {
                execute(dir.path(), &git_dir, args)
            }
        })
        .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("recovery object"));
        assert!(git(dir.path(), &["diff", "--cached"]).contains("+staged"));
        assert_eq!(
            fs::read_to_string(dir.path().join("work.txt")).unwrap(),
            "work\n"
        );
        assert!(dir.path().join("new.txt").exists());
        assert_eq!(git(dir.path(), &["stash", "list"]).lines().count(), 1);
    }
}

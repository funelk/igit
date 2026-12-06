//! Captured edit intents and Git planning. No terminal or presentation state.
use super::{OperationPlan, OperationService, PathOperation};
use std::{path::PathBuf, process::Command};

#[derive(Clone, Copy)]
pub(crate) enum PatchOperation {
    Stage,
    Unstage,
    Apply,
    Reverse,
    DiscardWorktree,
    DiscardIndexAndWorktree,
}

/// A source range, not a preformatted patch. Formatting happens on execution,
/// so querying available commands never serializes a potentially large diff.
#[derive(Clone)]
pub(crate) enum PatchSelection {
    File(usize),
    Hunk {
        file: usize,
        hunk: usize,
    },
    Lines {
        file: usize,
        hunk: usize,
        lines: std::ops::Range<usize>,
    },
}

/// Internal path/stash edit API. Reviewed patches use source + PatchSelection;
/// the invocation guard is attached separately when each plan is submitted.
pub(crate) enum EditRequest {
    Paths {
        operation: PathOperation,
        paths: Vec<PathBuf>,
    },
    StageFile(PathBuf),
    StageTracked,
    UnstageFile(PathBuf),
    UnstageAll,
    RestoreFile {
        path: PathBuf,
        staged: bool,
    },
    CleanFile(PathBuf),
    CleanPaths(Vec<PathBuf>),
    ApplyStash(String),
}
impl OperationService {
    fn unborn(&self) -> Result<bool, String> {
        let repo = git2::Repository::open(&self.workdir).map_err(|e| e.to_string())?;
        match repo.head() {
            Ok(_) => Ok(false),
            Err(e)
                if matches!(
                    e.code(),
                    git2::ErrorCode::UnbornBranch | git2::ErrorCode::NotFound
                ) =>
            {
                Ok(true)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub(crate) fn plan_paths(
        &self,
        operation: PathOperation,
        paths: &[PathBuf],
    ) -> Result<OperationPlan, String> {
        if matches!(
            operation,
            PathOperation::Unstage | PathOperation::RestoreIndexAndWorktree
        ) && self.unborn()?
        {
            let options: &[&str] = if matches!(operation, PathOperation::Unstage) {
                &["--cached", "--force", "-r"]
            } else {
                &["--force", "-r"]
            };
            let pair = crate::repository::git::pathspec::command("rm", options, paths)
                .map_err(|e| e.to_string())?;
            return Ok(OperationPlan::commands(vec![pair]));
        }
        OperationPlan::paths(operation, paths)
    }

    pub(crate) fn plan_patch(
        &self,
        source: &crate::repository::diff::SourceDiff,
        selection: &PatchSelection,
        operation: PatchOperation,
    ) -> Result<OperationPlan, String> {
        let file_index = match selection {
            PatchSelection::File(file)
            | PatchSelection::Hunk { file, .. }
            | PatchSelection::Lines { file, .. } => *file,
        };
        let file = source
            .file_diffs
            .get(file_index)
            .ok_or("Selected file is unavailable; reload and choose it again")?;
        if let PatchSelection::Hunk { hunk, .. } | PatchSelection::Lines { hunk, .. } = selection {
            file.hunks
                .get(*hunk)
                .ok_or("Selected hunk is unavailable; reload and choose it again")?;
            if let PatchSelection::Lines { lines, .. } = selection
                && (lines.is_empty()
                    || lines.end > source.hunk_content(file_index, *hunk).lines().count())
            {
                return Err("Selected lines are unavailable; reload and choose them again".into());
            }
        }
        use crate::repository::diff::PatchMode;
        let mode = match operation {
            PatchOperation::Stage | PatchOperation::Apply => PatchMode::Normal,
            _ => PatchMode::Reverse,
        };
        let input = match selection {
            PatchSelection::File(file) => source.format_file_patch(*file),
            PatchSelection::Hunk { file, hunk } => source.format_hunk_patch(*file, *hunk),
            PatchSelection::Lines { file, hunk, lines } => {
                source.format_line_patch(*file, *hunk, lines.clone(), mode)
            }
        }
        .into_bytes();
        let recount = matches!(selection, PatchSelection::Lines { .. })
            || matches!(
                operation,
                PatchOperation::DiscardWorktree | PatchOperation::DiscardIndexAndWorktree
            );
        patch_plan(operation, input, recount)
    }

    pub(crate) fn plan_edit(&self, request: &EditRequest) -> Result<OperationPlan, String> {
        let mut command = Command::new("git");
        let input = Vec::new();
        match request {
            EditRequest::Paths { operation, paths } => {
                return self.plan_paths(*operation, paths);
            }
            EditRequest::StageFile(path) => {
                command.args(["--literal-pathspecs", "add", "--"]).arg(path);
            }
            EditRequest::StageTracked => {
                command.args(["add", "-u", "."]);
            }
            EditRequest::UnstageFile(path) => {
                if self.unborn()? {
                    command
                        .args(["--literal-pathspecs", "rm", "--cached", "--force", "--"])
                        .arg(path);
                } else {
                    command
                        .args(["--literal-pathspecs", "restore", "--staged", "--"])
                        .arg(path);
                }
            }
            EditRequest::UnstageAll => {
                if self.unborn()? {
                    command.args(["rm", "--cached", "--force", "-r", "--", "."]);
                } else {
                    command.args(["reset", "HEAD", "--"]);
                }
            }
            EditRequest::RestoreFile { path, staged } => {
                let unborn = self.unborn()?;
                if *staged && unborn {
                    command
                        .args(["--literal-pathspecs", "rm", "--force", "--"])
                        .arg(path);
                } else {
                    let options: &[&str] = if *staged {
                        &["--source=HEAD", "--staged", "--worktree"]
                    } else {
                        &["--worktree"]
                    };
                    let pair = crate::repository::git::pathspec::command(
                        "restore",
                        options,
                        std::slice::from_ref(path),
                    )
                    .map_err(|e| e.to_string())?;
                    return Ok(OperationPlan::commands(vec![pair]));
                }
            }
            EditRequest::CleanFile(path) => {
                validate_clean_paths(std::slice::from_ref(path))?;
                command.args(["--literal-pathspecs", "clean", "--force"]);
                if crate::repository::status::is_directory_hint(path) {
                    command.arg("-d");
                }
                command.arg("--").arg(path);
            }
            EditRequest::CleanPaths(paths) => return OperationPlan::clean_paths(paths),
            EditRequest::ApplyStash(reference) => {
                command.args(["stash", "apply", "-q"]).arg(reference);
            }
        }
        Ok(OperationPlan::commands(vec![(command, input)]))
    }
}

fn validate_clean_paths(paths: &[PathBuf]) -> Result<(), String> {
    let size = paths
        .iter()
        .try_fold(0usize, |n, p| n.checked_add(p.as_os_str().len() + 3));
    if paths.is_empty() || size.is_none_or(|n| n > 16 * 1024) {
        return Err("Selected untracked paths exceed the safe Git clean argument limit; select a smaller directory or individual files. No files were deleted".into());
    }
    if paths
        .iter()
        .any(|path| path.as_os_str().is_empty() || path.as_os_str().as_encoded_bytes().contains(&0))
    {
        return Err("Empty path or NUL in Git clean scope; refusing Git write".into());
    }
    Ok(())
}

impl OperationPlan {
    pub(crate) fn clean_paths(paths: &[PathBuf]) -> Result<Self, String> {
        validate_clean_paths(paths)?;
        let mut command = Command::new("git");
        command
            .args(["--literal-pathspecs", "clean", "--force", "-d", "--"])
            .args(paths);
        Ok(Self::commands(vec![(command, Vec::new())]))
    }
}

fn patch_plan(
    operation: PatchOperation,
    input: Vec<u8>,
    recount: bool,
) -> Result<OperationPlan, String> {
    if input.is_empty() {
        return Err("Empty patch; refusing Git write".into());
    }
    let mut command = Command::new("git");
    command.arg("apply");
    command.args(match operation {
        PatchOperation::Stage => &["--cached"][..],
        PatchOperation::Unstage => &["--cached", "--reverse"],
        PatchOperation::Apply => &[],
        PatchOperation::Reverse | PatchOperation::DiscardWorktree => &["--reverse"],
        PatchOperation::DiscardIndexAndWorktree => &["--reverse", "--index"],
    });
    if recount {
        command.arg("--recount");
    }
    Ok(OperationPlan::commands(vec![(command, input)]))
}

#[cfg(test)]
mod tests {
    use super::{EditRequest, PatchOperation, PatchSelection, PathBuf, PathOperation};
    #[test]
    fn planning_rejects_invalid_cleanup_scopes_and_missing_review_sources() {
        let dir = temp_dir::TempDir::new().unwrap();
        git2::Repository::init(dir.path()).unwrap();
        let context = crate::repository::RepositoryContext::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("keep"), "keep").unwrap();
        for paths in [
            vec![],
            vec![PathBuf::new()],
            vec![PathBuf::from("a\0b")],
            vec![PathBuf::from("a".repeat(17 * 1024))],
        ] {
            assert!(
                context
                    .operations()
                    .plan_edit(&EditRequest::CleanPaths(paths))
                    .is_err()
            );
        }
        let source = crate::repository::diff::SourceDiff {
            text: String::new(),
            snapshot: None,
            canonical: None,
            diff_type: crate::repository::diff::DiffType::WorkdirToIndex,
            file_diffs: vec![],
            commit: None,
        };
        assert!(
            context
                .operations()
                .plan_patch(&source, &PatchSelection::File(0), PatchOperation::Stage)
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("keep")).unwrap(),
            "keep"
        );
        assert!(!context.operations().is_running());
    }

    #[test]
    fn unborn_directory_discard_and_unstage_all_keep_other_worktree_content() {
        let dir = temp_dir::TempDir::new().unwrap();
        git2::Repository::init(dir.path()).unwrap();
        let context = crate::repository::RepositoryContext::open(dir.path()).unwrap();
        for path in ["selected", "unselected"] {
            std::fs::write(dir.path().join(path), path).unwrap();
        }
        assert!(
            context
                .operations()
                .submit(crate::repository::operations::OperationRequest::StagePaths(
                    vec!["selected".into(), "unselected".into()]
                ))
                .unwrap()
                .wait()
                .unwrap()
                .status
                .success()
        );
        let plan = context
            .operations()
            .plan_paths(PathOperation::RestoreIndexAndWorktree, &["selected".into()])
            .unwrap();
        assert!(
            context
                .operations()
                .execute(plan)
                .unwrap()
                .wait()
                .unwrap()
                .status
                .success()
        );
        assert!(!dir.path().join("selected").exists());
        let repo = git2::Repository::open(dir.path()).unwrap();
        assert_eq!(
            repo.status_file(std::path::Path::new("unselected"))
                .unwrap(),
            git2::Status::INDEX_NEW
        );
        let plan = context
            .operations()
            .plan_edit(&EditRequest::UnstageAll)
            .unwrap();
        assert!(
            context
                .operations()
                .execute(plan)
                .unwrap()
                .wait()
                .unwrap()
                .status
                .success()
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("unselected")).unwrap(),
            "unselected"
        );
        assert_eq!(
            repo.status_file(std::path::Path::new("unselected"))
                .unwrap(),
            git2::Status::WT_NEW
        );
    }
}

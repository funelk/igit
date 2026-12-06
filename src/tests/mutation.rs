use super::helpers::{TestContext, run};
use crate::repository::diff::preview::PreviewSnapshot;
use std::{fs, path::Path};
#[test]
fn snapshot_checks_content_index_and_head_and_rejects_oversize_sources() {
    let ctx = TestContext::setup_clone("mutation-source-identity");
    let snapshot = PreviewSnapshot::capture(&ctx.dir, Path::new("initial-file"), 1024).unwrap();
    snapshot.validate().unwrap();
    fs::write(ctx.dir.join("initial-file"), "other").unwrap();
    assert!(snapshot.validate().is_err());
    let current = PreviewSnapshot::capture(&ctx.dir, Path::new("initial-file"), 1024).unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    assert!(current.validate().is_err());
    let current = PreviewSnapshot::capture(&ctx.dir, Path::new("initial-file"), 1024).unwrap();
    run(&ctx.dir, &["git", "commit", "-m", "head changed"]);
    assert!(current.validate().is_err());
    assert!(PreviewSnapshot::capture(&ctx.dir, Path::new("initial-file"), 2).is_err());
}

#[test]
fn captured_command_plan_stops_on_failure_and_reports_partial_completion() {
    use std::process::Command;
    let ctx = TestContext::setup_clone("serial-command-plan");
    fs::write(ctx.dir.join("initial-file"), "edits\n").unwrap();
    fs::write(ctx.dir.join("untracked"), "keep\n").unwrap();
    let command = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.current_dir(&ctx.dir).args(args);
        (cmd, Vec::new())
    };
    let failed = command(&["rev-parse", "--verify", "definitely-missing"]);
    let clean = command(&["clean", "-f", "--", "untracked"]);
    let result =
        crate::repository::git::mutation::execute_batch(vec![failed, clean], None, 4096).unwrap();
    assert!(!result.status.success());
    assert!(ctx.dir.join("untracked").exists());
    let restore = command(&["restore", "--worktree", "--", "initial-file"]);
    let failed = command(&["rev-parse", "--verify", "definitely-missing"]);
    let clean = command(&["clean", "-f", "--", "untracked"]);
    let result =
        crate::repository::git::mutation::execute_batch(vec![restore, failed, clean], None, 4096)
            .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("1 earlier operation(s) completed"));
    assert_ne!(
        fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
        "edits\n"
    );
    assert!(ctx.dir.join("untracked").exists());
}

#[test]
fn operation_plan_validation_is_owned_by_each_invocation() {
    use crate::{
        ops::ActionContext,
        repository::{
            RepositoryContext,
            git::mutation::WriteGuard,
            operations::{OperationPlan, PathOperation},
        },
    };
    use std::sync::Arc;
    let ctx = TestContext::setup_clone("invocation-validation-isolation");
    let repository = RepositoryContext::open(&ctx.dir).unwrap();
    let path = Path::new("initial-file");
    let old = ActionContext {
        guard: Some(WriteGuard::Snapshot(Arc::new(
            PreviewSnapshot::capture(&ctx.dir, path, 1024).unwrap(),
        ))),
    };
    fs::write(ctx.dir.join(path), "new edit\n").unwrap();
    let current = ActionContext {
        guard: Some(WriteGuard::Snapshot(Arc::new(
            PreviewSnapshot::capture(&ctx.dir, path, 1024).unwrap(),
        ))),
    };
    let plan = |context: &ActionContext| {
        OperationPlan::paths(PathOperation::Stage, &[path.to_owned()])
            .unwrap()
            .with_guard(context.guard.clone())
    };
    // Constructing the newer invocation must not replace the older one's guard.
    let accepted = plan(&current);
    let rejected = plan(&old);
    assert!(
        repository
            .operations()
            .execute(rejected)
            .unwrap()
            .wait()
            .is_err()
    );
    assert!(
        !git2::Repository::open(&ctx.dir)
            .unwrap()
            .status_file(path)
            .unwrap()
            .contains(git2::Status::INDEX_MODIFIED)
    );
    assert!(
        repository
            .operations()
            .execute(accepted)
            .unwrap()
            .wait()
            .unwrap()
            .status
            .success()
    );
    assert!(
        git2::Repository::open(&ctx.dir)
            .unwrap()
            .status_file(path)
            .unwrap()
            .contains(git2::Status::INDEX_MODIFIED)
    );
}

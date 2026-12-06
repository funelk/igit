//! These compile as an external consumer: crate-private APIs cannot satisfy them.
use igit::repository::{
    DiffRequest, OperationError, OperationRequest, RepositoryContext,
    blame::BlameRequest,
    history::{HistoryRequest, HistoryScope},
    query::{QueryError, QueryEvent},
    refs::RefGroup,
    status::FileScope,
};
use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
fn fixture(lines: usize) -> temp_dir::TempDir {
    let dir = temp_dir::TempDir::new().unwrap();
    fs::write(
        dir.path().join("code.rs"),
        (0..lines)
            .map(|i| format!("let line_{i} = {i};\n"))
            .collect::<String>(),
    )
    .unwrap();
    let repo = git2::Repository::init(dir.path()).unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("code.rs")).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let author = git2::Signature::now("API test", "api@example.invalid").unwrap();
    repo.commit(Some("HEAD"), &author, &author, "source", &tree, &[])
        .unwrap();
    dir
}
#[test]
fn external_blame_streams_batches_with_shared_metadata_and_reports_errors() {
    let dir = fixture(350);
    let context = RepositoryContext::open(dir.path()).unwrap();
    let mut query = context
        .blame()
        .query(BlameRequest {
            path: "code.rs".into(),
            revision: Some("HEAD".into()),
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut batches = Vec::new();
    loop {
        assert!(Instant::now() < deadline);
        match query.next(Duration::from_millis(50)).unwrap() {
            Some(QueryEvent::Batch(batch)) => batches.push(batch),
            Some(QueryEvent::Finished) => break,
            None => (),
        }
    }
    assert_eq!(
        batches.iter().map(|b| b.lines.len()).collect::<Vec<_>>(),
        vec![128, 128, 94]
    );
    assert_eq!(batches[0].lines[0].line, 1);
    assert_eq!(batches[2].lines.last().unwrap().line, 350);
    assert!(Arc::ptr_eq(
        &batches[0].lines[0].commit,
        &batches[2].lines[0].commit
    ));
    let mut missing = context
        .blame()
        .query(BlameRequest {
            path: "missing.rs".into(),
            revision: None,
        })
        .unwrap();
    assert!(matches!(
        missing.next(Duration::from_secs(5)),
        Err(QueryError::Failed(_))
    ));
}
#[test]
fn external_queries_and_typed_writes_have_independent_lifecycles() {
    let dir = fixture(4);
    let context = RepositoryContext::open(dir.path()).unwrap();
    fs::write(dir.path().join("code.rs"), "changed\n").unwrap();
    let mut status = context.status().query(true).unwrap();
    assert!(matches!(
        status.next(Duration::from_secs(5)).unwrap(),
        Some(QueryEvent::Batch(_))
    ));
    let mut diff = context
        .diff()
        .query(DiffRequest {
            path: "code.rs".into(),
            scope: FileScope::Unstaged,
            full_context: false,
        })
        .unwrap();
    assert!(
        matches!(diff.next(Duration::from_secs(5)).unwrap(), Some(QueryEvent::Batch(snapshot)) if snapshot.patch.contains("+changed"))
    );
    let handle = context
        .operations()
        .submit(OperationRequest::StagePaths(vec!["code.rs".into()]))
        .unwrap();
    assert!(matches!(
        context
            .operations()
            .submit(OperationRequest::StagePaths(vec!["code.rs".into()])),
        Err(OperationError::Busy)
    ));
    assert!(context.shutdown().is_err());
    assert!(handle.wait().unwrap().status.success());
    assert!(!context.operations().is_running());
    let snapshot = context.status().snapshot(false).unwrap();
    assert!(snapshot.entries.iter().any(|entry| entry.xy[0] == b'M'));
    context.shutdown().unwrap();
    assert!(matches!(status.try_next(), Err(QueryError::Cancelled)));
    assert!(matches!(
        context.status().query(true),
        Err(QueryError::Closed)
    ));
    assert!(matches!(
        context
            .operations()
            .submit(OperationRequest::StagePaths(vec!["code.rs".into()])),
        Err(OperationError::Closed)
    ));
}
#[test]
fn external_refs_and_history_hide_channels_and_keep_terminal_state_explicit() {
    let dir = fixture(3);
    let context = RepositoryContext::open(dir.path()).unwrap();
    let mut refs = context.refs().query().unwrap();
    let mut groups = Vec::new();
    while let QueryEvent::Batch(batch) = refs.next(Duration::from_secs(5)).unwrap().unwrap() {
        assert!(!batch.more);
        groups.push(batch.group);
    }
    groups.sort();
    assert_eq!(groups, vec![0, 1, 2]);
    let mut history = context
        .history()
        .query(HistoryRequest {
            scope: HistoryScope::Head,
            filter: None,
            initial_limit: 1,
        })
        .unwrap();
    let mut commits = 0;
    while let QueryEvent::Batch(batch) = history.next(Duration::from_secs(5)).unwrap().unwrap() {
        commits += batch.entries.len();
        if batch.more {
            history.request_more(10).unwrap();
        }
    }
    assert_eq!(commits, 1);
    let mut cancelled = context.refs().query().unwrap();
    cancelled.cancel();
    assert!(matches!(cancelled.try_next(), Err(QueryError::Cancelled)));
    assert!(cancelled.request_more(RefGroup::Tags).is_err());
}

#[test]
fn external_repository_summary_reports_identity_divergence_and_lifecycle() {
    use igit::repository::summary::RepositorySummary;
    fn summary(
        context: &RepositoryContext,
        previous: Option<RepositorySummary>,
    ) -> (RepositorySummary, usize) {
        let mut query = context.summary().query(previous).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut value = None;
        let mut batches = 0;
        loop {
            assert!(Instant::now() < deadline);
            match query.next(Duration::from_millis(20)).unwrap() {
                Some(QueryEvent::Batch(next)) => {
                    value = Some(next);
                    batches += 1;
                }
                Some(QueryEvent::Finished) => return (value.unwrap(), batches),
                None => (),
            }
        }
    }
    let dir = fixture(3);
    let repo = git2::Repository::open(dir.path()).unwrap();
    let head = repo.head().unwrap();
    let name = head.shorthand().unwrap().to_string();
    let commit = head.peel_to_commit().unwrap();
    repo.branch("upstream", &commit, false).unwrap();
    repo.find_branch(&name, git2::BranchType::Local)
        .unwrap()
        .set_upstream(Some("upstream"))
        .unwrap();
    let context = RepositoryContext::open(dir.path()).unwrap();
    let (value, batches) = summary(&context, None);
    assert_eq!(value.branch.as_deref(), Some(name.as_str()));
    assert_eq!(value.ahead_behind, Some((0, 0)));
    assert_eq!(batches, 2);
    let (_, batches) = summary(&context, Some(value.clone()));
    assert_eq!(batches, 1, "Unchanged OIDs reuse divergence counts");
    repo.remote("origin", "/unused-summary-remote").unwrap();
    repo.config()
        .unwrap()
        .set_str(&format!("branch.{name}.remote"), "origin")
        .unwrap();
    repo.config()
        .unwrap()
        .set_str(&format!("branch.{name}.merge"), "refs/heads/not-fetched")
        .unwrap();
    let (missing, _) = summary(&context, Some(value.clone()));
    assert_eq!(missing.upstream.as_deref(), Some("origin/not-fetched"));
    assert!(missing.upstream_head.is_none() && missing.ahead_behind.is_none());
    repo.set_head_detached(commit.id()).unwrap();
    let (value, _) = summary(&context, Some(value));
    assert!(value.branch.is_none() && value.label().starts_with("HEAD@"));
    context.shutdown().unwrap();
    assert!(matches!(
        context.summary().query(None),
        Err(QueryError::Closed)
    ));
    let unborn = temp_dir::TempDir::new().unwrap();
    git2::Repository::init(unborn.path()).unwrap();
    let context = RepositoryContext::open(unborn.path()).unwrap();
    let (value, _) = summary(&context, None);
    assert!(value.branch.is_some() && value.head.is_none());
}

#[test]
fn public_preview_and_historical_queries_share_typed_context_services() {
    use igit::repository::query::QueryHandle;
    fn batch<T>(query: &mut QueryHandle<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < deadline);
            if let Some(QueryEvent::Batch(value)) = query.next(Duration::from_millis(20)).unwrap() {
                return value;
            }
        }
    }
    let dir = fixture(3);
    let context = RepositoryContext::open(dir.path()).unwrap();
    fs::write(dir.path().join("new.tsx"), "const node = <div />;\n").unwrap();
    let value = batch(&mut context.diff().preview("new.tsx".into()).unwrap());
    assert!(value.text.contains("<div />"));
    let manifest = batch(&mut context.diff().manifest("HEAD".into(), false).unwrap());
    assert_eq!(manifest.summary, "source");
    assert_eq!(manifest.files.len(), 1);
    let diff = batch(
        &mut context
            .diff()
            .historical_diff(manifest.files.into_iter().next().unwrap(), false)
            .unwrap(),
    );
    assert!(diff.patch.contains("code.rs") && diff.patch.contains("+let line_0"));
}

#[test]
fn injected_executor_limits_query_admission_and_releases_permits_on_cancel() {
    use igit::repository::executor::ThreadExecutor;
    use std::rc::Rc;
    let dir = fixture(3);
    let context = RepositoryContext::with_executor(
        Rc::new(git2::Repository::open(dir.path()).unwrap()),
        Arc::new(ThreadExecutor::new(1)),
    )
    .unwrap();
    let query = context
        .history()
        .query(HistoryRequest {
            scope: HistoryScope::Head,
            filter: None,
            initial_limit: 1,
        })
        .unwrap();
    assert!(matches!(
        context.status().query(false),
        Err(QueryError::Busy)
    ));
    drop(query);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match context.status().query(false) {
            Ok(_) => break,
            Err(QueryError::Busy) => {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(other) => panic!("unexpected query error: {other}"),
        }
    }
}

#[test]
fn external_stage_and_unstage_keep_literal_path_scope() {
    let dir = fixture(2);
    let context = RepositoryContext::open(dir.path()).unwrap();
    fs::write(dir.path().join("code.rs"), "keep this staged\n").unwrap();
    let literal = "[literal].rs";
    fs::write(dir.path().join(literal), "new file\n").unwrap();
    fs::write(dir.path().join("l.rs"), "must stay untracked\n").unwrap();
    assert!(
        context
            .operations()
            .submit(OperationRequest::StagePaths(vec![
                "code.rs".into(),
                literal.into()
            ]))
            .unwrap()
            .wait()
            .unwrap()
            .status
            .success()
    );
    assert!(
        context
            .operations()
            .submit(OperationRequest::UnstagePaths(vec![literal.into()]))
            .unwrap()
            .wait()
            .unwrap()
            .status
            .success()
    );
    let repo = git2::Repository::open(dir.path()).unwrap();
    assert!(
        repo.status_file(Path::new("code.rs"))
            .unwrap()
            .contains(git2::Status::INDEX_MODIFIED)
    );
    assert_eq!(
        repo.status_file(Path::new(literal)).unwrap(),
        git2::Status::WT_NEW
    );
    assert_eq!(
        repo.status_file(Path::new("l.rs")).unwrap(),
        git2::Status::WT_NEW
    );
}

#[test]
fn external_unstage_before_first_commit_preserves_worktree_and_other_staged_paths() {
    let dir = temp_dir::TempDir::new().unwrap();
    git2::Repository::init(dir.path()).unwrap();
    let context = RepositoryContext::open(dir.path()).unwrap();
    fs::create_dir(dir.path().join("group")).unwrap();
    for path in ["[new].rs", "other.rs", "group/child.rs"] {
        fs::write(dir.path().join(path), path).unwrap();
    }
    assert!(
        context
            .operations()
            .submit(OperationRequest::StagePaths(vec![
                "[new].rs".into(),
                "other.rs".into(),
                "group".into()
            ]))
            .unwrap()
            .wait()
            .unwrap()
            .status
            .success()
    );
    assert!(
        context
            .operations()
            .submit(OperationRequest::UnstagePaths(vec!["[new].rs".into()]))
            .unwrap()
            .wait()
            .unwrap()
            .status
            .success()
    );
    assert!(
        context
            .operations()
            .submit(OperationRequest::UnstagePaths(vec!["group".into()]))
            .unwrap()
            .wait()
            .unwrap()
            .status
            .success()
    );
    let repo = git2::Repository::open(dir.path()).unwrap();
    assert_eq!(
        repo.status_file(Path::new("[new].rs")).unwrap(),
        git2::Status::WT_NEW
    );
    assert_eq!(
        repo.status_file(Path::new("group/child.rs")).unwrap(),
        git2::Status::WT_NEW
    );
    assert_eq!(
        repo.status_file(Path::new("other.rs")).unwrap(),
        git2::Status::INDEX_NEW
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("[new].rs")).unwrap(),
        "[new].rs"
    );
}

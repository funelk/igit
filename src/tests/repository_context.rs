use crate::{
    repository::RepositoryContext,
    tests::helpers::{TestContext, run},
};
use std::{
    fs,
    process::Command,
    sync::{Arc, atomic::Ordering},
};

#[test]
fn context_shares_services_and_cancels_all_read_scopes_on_close() {
    let ctx = TestContext::setup_clone("context-lifecycle");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let clone = context.clone();
    assert!(Arc::ptr_eq(context.operations(), clone.operations()));
    let status = context.status().clone();
    let first = status.token();
    let second = context.history().token();
    context.shutdown().unwrap();
    assert!(clone.is_closed());
    assert!(first.load(Ordering::Relaxed));
    assert!(second.load(Ordering::Relaxed));
    assert!(status.token().load(Ordering::Relaxed));
    assert!(status.snapshot(true).unwrap_err().contains("closed"));
    context.shutdown().unwrap();
}

#[test]
fn context_drop_cancels_reads_even_if_service_handle_outlives_it() {
    let ctx = TestContext::setup_clone("context-drop");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let service = context.refs().clone();
    let token = service.token();
    drop(context);
    assert!(token.load(Ordering::Relaxed));
    assert!(service.token().load(Ordering::Relaxed));
}

#[test]
fn independent_contexts_do_not_share_models_or_cancellation() {
    let first = TestContext::setup_clone("context-first-worktree");
    let second = TestContext::setup_clone("context-second-worktree");
    fs::write(first.dir.join("first-only"), "first\n").unwrap();
    let a = RepositoryContext::open(&first.dir).unwrap();
    let b = RepositoryContext::open(&second.dir).unwrap();
    assert!(!Arc::ptr_eq(a.operations(), b.operations()));
    assert!(
        a.status()
            .snapshot(true)
            .unwrap()
            .untracked
            .iter()
            .any(|p| p == std::path::Path::new("first-only"))
    );
    assert!(b.status().snapshot(true).unwrap().untracked.is_empty());
    let token = b.status().token();
    a.shutdown().unwrap();
    assert!(!token.load(Ordering::Relaxed));
    assert!(b.status().snapshot(false).is_ok());
}

#[test]
fn context_refuses_close_until_write_result_is_drained_and_rejects_late_writes() {
    let ctx = TestContext::setup_clone("context-write-lifetime");
    fs::write(ctx.dir.join("new.txt"), "new\n").unwrap();
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let activity = context.activity();
    assert!(!activity.is_busy());
    let mut cmd = Command::new("git");
    cmd.current_dir(&ctx.dir).args(["add", "--", "new.txt"]);
    let handle = context
        .operations()
        .execute(crate::repository::operations::OperationPlan::commands(
            vec![(cmd, vec![])],
        ))
        .unwrap();
    assert!(activity.is_busy());
    assert!(context.shutdown().is_err());
    assert!(!context.is_closed());
    let output = handle.wait().unwrap();
    assert!(output.status.success());
    assert!(!activity.is_busy());
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("new"));
    context.shutdown().unwrap();
    assert!(
        context
            .operations()
            .execute(crate::repository::operations::OperationPlan::commands(
                vec![(Command::new("git"), vec![])]
            ))
            .unwrap_err()
            .contains("closed")
    );
}

#[test]
fn closed_context_cannot_create_loading_pages() {
    let ctx = TestContext::setup_clone("context-closed-pages");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let config = Arc::new(crate::config::init_test_config().unwrap());
    context.shutdown().unwrap();
    assert!(
        crate::view_model::status::create(
            std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
            config.clone(),
            context.status().clone(),
            context.diff().clone(),
            context.history().clone(),
            ctx.size
        )
        .is_err()
    );
    assert!(
        crate::view_model::refs::create(
            std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
            config.clone(),
            context.refs().clone(),
            ctx.size
        )
        .is_err()
    );
    assert!(
        crate::view_model::graph::create(
            std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
            config.clone(),
            context.history().clone(),
            ctx.size,
            crate::repository::history::HistoryScope::Head,
            10,
            None
        )
        .is_err()
    );
    assert!(
        crate::view_model::detail::create(
            std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
            config,
            context.diff().clone(),
            ctx.size,
            "HEAD".into(),
            false,
            None
        )
        .is_err()
    );
}

#[test]
fn application_uses_injected_context_and_shutdown_releases_its_pages() {
    let mut ctx = TestContext::setup_clone("application-context-injection");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let mut app = crate::application::Application::with_context(
        context.clone(),
        ctx.size,
        &crate::cli::Args::default(),
        Arc::new(crate::config::init_test_config().unwrap()),
        false,
    )
    .unwrap();
    assert!(Arc::ptr_eq(
        app.context().operations(),
        context.operations()
    ));
    app.shutdown().unwrap();
    assert!(!context.is_closed());
    context.shutdown().unwrap();
    assert!(app.test_view_model().pages().is_empty());
    app.update(&mut ctx.term, None).unwrap();
    assert!(
        crate::application::Application::with_context(
            context,
            ctx.size,
            &crate::cli::Args::default(),
            Arc::new(crate::config::init_test_config().unwrap()),
            false,
        )
        .is_err()
    );
}

#[test]
fn status_and_history_queries_agree_on_shared_commit_summary() {
    let ctx = TestContext::setup_clone("shared-commit-summary");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let metadata = context
        .status()
        .metadata(&crate::repository::status::MetadataOptions {
            commit_limit: 1,
            stash_limit: 0,
            include_commits: true,
            include_stashes: false,
        })
        .unwrap();
    let history = crate::repository::git::history_query::log(context.repository(), 1, None, None)
        .unwrap()
        .unwrap();
    let recent = &metadata.commits[0];
    let entry = history[0].as_ref().unwrap();
    assert_eq!(recent.oid, entry.commit.oid);
    assert_eq!(recent.short_id, entry.commit.short_id);
    assert_eq!(recent.summary, entry.commit.summary);
    assert_eq!(recent.author, entry.commit.author);
    assert_eq!(recent.authored_at, entry.commit.authored_at);
    let graph = crate::repository::git::tree::tree_roots(
        context.repository(),
        1,
        &[git2::Oid::from_str(&recent.oid).unwrap()],
        None,
    )
    .unwrap();
    let graph_commit = graph.iter().find_map(|row| row.commit.as_ref()).unwrap();
    assert_eq!(recent.oid, graph_commit.commit.oid);
    assert_eq!(recent.authored_at, graph_commit.commit.authored_at);
}

#[test]
fn explicit_context_ignores_inherited_repository_and_index_environment() {
    if let Ok(dir) = std::env::var("IGIT_CONTEXT_ENV_PROBE") {
        let context = RepositoryContext::open(&dir).unwrap();
        let snapshot = context.status().snapshot(true).unwrap();
        assert!(
            snapshot
                .untracked
                .iter()
                .any(|p| p == std::path::Path::new("b-only"))
        );
        assert!(
            !snapshot
                .untracked
                .iter()
                .any(|p| p == std::path::Path::new("a-only"))
        );
        let mut command = Command::new("git");
        command.args(["add", "--", "b-only"]);
        let handle = context
            .operations()
            .execute(crate::repository::operations::OperationPlan::commands(
                vec![(command, vec![])],
            ))
            .unwrap();
        assert!(handle.wait().unwrap().status.success());
        let mut alternate = Command::new("git");
        let index = std::path::Path::new(&dir).join(".git/explicit-index");
        alternate
            .env("GIT_INDEX_FILE", &index)
            .args(["read-tree", "HEAD"]);
        context.bind_command(&mut alternate);
        assert!(alternate.status().unwrap().success());
        assert!(index.exists());
        return;
    }
    let a = TestContext::setup_clone("environment-context-a");
    let b = TestContext::setup_clone("environment-context-b");
    fs::write(a.dir.join("a-only"), "A\n").unwrap();
    fs::write(b.dir.join("b-only"), "B\n").unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::repository_context::explicit_context_ignores_inherited_repository_and_index_environment", "--nocapture"])
        .env("IGIT_CONTEXT_ENV_PROBE", &b.dir)
        .env("GIT_DIR", a.dir.join(".git")).env("GIT_WORK_TREE", &a.dir).env("GIT_INDEX_FILE", a.dir.join(".git/index"))
        .output().unwrap();
    assert!(
        child.status.success(),
        "{}{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(run(&a.dir, &["git", "diff", "--cached", "--name-only"]).is_empty());
    assert_eq!(
        run(&b.dir, &["git", "diff", "--cached", "--name-only"]).trim(),
        "b-only"
    );
}

#[test]
fn interactive_write_permit_blocks_other_writes_and_shutdown_until_released() {
    let ctx = TestContext::setup_clone("interactive-write-lifetime");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let permit = context.operations().begin_interactive().unwrap();
    assert!(context.operations().is_running());
    assert!(context.shutdown().is_err());
    assert!(
        context
            .operations()
            .execute(crate::repository::operations::OperationPlan::commands(
                vec![(Command::new("git"), vec![])]
            ))
            .is_err()
    );
    drop(permit);
    assert!(!context.operations().is_running());
    context.shutdown().unwrap();
}

#[test]
fn closing_one_borrowed_application_keeps_sibling_views_and_owner_usable() {
    let ctx = TestContext::setup_clone("borrowed-ui-lifecycle");
    let context = RepositoryContext::open(&ctx.dir).unwrap();
    let config = Arc::new(crate::config::init_test_config().unwrap());
    let args = crate::cli::Args::default();
    let mut first = crate::application::Application::with_context(
        context.clone(),
        (80, 20),
        &args,
        config.clone(),
        false,
    )
    .unwrap();
    let second = crate::application::Application::with_context(
        context.clone(),
        (80, 20),
        &args,
        config,
        false,
    )
    .unwrap();
    first.shutdown().unwrap();
    assert!(!context.is_closed());
    assert!(second.context().status().snapshot(false).is_ok());
    context.shutdown().unwrap();
    assert!(second.context().is_closed());
}

#[test]
fn retained_presentation_does_not_own_repository_lifetime() {
    let mut ctx = TestContext::setup_clone("presentation-session-ownership");
    let (mut presentation, refs, token) = {
        let app = ctx.init_background_app();
        let refs = app.context().refs().clone();
        let token = refs.token();
        assert!(!app.test_view_model().repository_closed());
        // Moving presentation out leaves Application's session owner to drop.
        (app.into_test_view_model(), refs, token)
    };
    assert!(!presentation.pages().is_empty());
    assert!(presentation.repository_closed());
    assert!(token.load(Ordering::Relaxed));
    assert!(matches!(
        refs.query(),
        Err(crate::repository::query::QueryError::Closed)
    ));
    // A surviving UI may still paint its cached state after the session closes.
    let frame = crate::ui::prepare_viewport(&ctx.term, &mut presentation).unwrap();
    crate::ui::draw(
        &mut ctx.term,
        &mut presentation,
        &mut crate::ui::FrameState::default(),
        frame,
    )
    .unwrap();
}

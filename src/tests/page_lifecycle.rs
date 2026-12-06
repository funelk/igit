use crate::{
    application::Application,
    ops::command::Op,
    tests::helpers::{TestContext, keys, run},
    ui::term::TermBackend,
    view_model::document::item::ItemData,
};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
fn settle(ctx: &mut TestContext, app: &mut Application, ready: impl Fn(&Application) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update(&mut ctx.term, None).unwrap();
        if ready(app) {
            return;
        }
        assert!(Instant::now() < deadline, "{}", app.page().status_label());
        thread::sleep(Duration::from_millis(5));
    }
}

fn send(ctx: &mut TestContext, app: &mut Application, text: &str) {
    for event in keys(text) {
        app.update(&mut ctx.term, Some(event)).unwrap();
    }
}

fn rows(ctx: &mut TestContext, app: &mut Application) -> Vec<String> {
    app.redraw_now(&mut ctx.term).unwrap();
    let TermBackend::Test { buffer, .. } = &ctx.term else {
        panic!("test terminal required")
    };
    buffer
        .cells
        .chunks(buffer.width as usize)
        .map(|row| {
            row.iter()
                .filter(|cell| !cell.continuation)
                .map(|cell| cell.symbol.as_str())
                .collect()
        })
        .collect()
}

fn arrow_at(rows: &[String], label: &str) -> usize {
    let row = rows
        .iter()
        .find(|row| row.contains(label))
        .unwrap_or_else(|| panic!("missing {label}: {rows:#?}"));
    row.chars().position(|ch| ch == '▸' || ch == '▾').unwrap()
}

#[test]
fn commit_tree_indents_ancestors_and_keeps_columns_after_preview_load() {
    let mut ctx = TestContext::setup_clone("commit-tree-real-columns");
    fs::create_dir_all(ctx.dir.join("src/nested")).unwrap();
    fs::write(ctx.dir.join("src/nested/code.rs"), "fn main() {}\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "nested file"]);
    let mut app = ctx.init_background_app();
    let page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        app.test_view_model().config().clone(),
        app.context().diff().clone(),
        ctx.size,
        "HEAD".into(),
        false,
        None,
    )
    .unwrap();
    app.test_view_model_mut().push_page(page);
    settle(&mut ctx, &mut app, |app| {
        app.page().content.detail().unwrap().ready()
    });
    send(&mut ctx, &mut app, "vt");
    let initial = rows(&mut ctx, &mut app);
    let parent = arrow_at(&initial, "src/");
    let child = arrow_at(&initial, "nested/");
    let file = arrow_at(&initial, "code.rs");
    assert_eq!(child, parent + 2, "{initial:#?}");
    assert_eq!(file, child + 2, "{initial:#?}");
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::DetailFile { path, .. } if path == std::path::Path::new("src/nested/code.rs"))));
    app.handle_op(Op::ExpandNode, &mut ctx.term).unwrap();
    settle(&mut ctx, &mut app, |app| {
        app.page().content.detail().unwrap().ready()
            && app
                .page()
                .document()
                .iter()
                .any(|item| matches!(item.data, ItemData::Delta { .. }))
    });
    let loaded = rows(&mut ctx, &mut app);
    assert_eq!(arrow_at(&loaded, "code.rs"), file);
    app.handle_op(Op::CollapseNode, &mut ctx.term).unwrap();
    app.handle_op(Op::CollapseNode, &mut ctx.term).unwrap();
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::ReviewDirectory { path } if path == std::path::Path::new("src/nested"))
    );
    send(&mut ctx, &mut app, "vl");
    let list = rows(&mut ctx, &mut app);
    assert!(list.iter().any(|row| row.contains("src/nested/code.rs")));
}

#[test]
fn stash_tree_uses_current_section_indentation() {
    let mut ctx = TestContext::setup_clone("stash-tree-real-columns");
    fs::create_dir_all(ctx.dir.join("src/nested")).unwrap();
    fs::write(ctx.dir.join("src/nested/code.rs"), "old\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "base"]);
    fs::write(ctx.dir.join("src/nested/code.rs"), "staged\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    fs::write(ctx.dir.join("src/nested/code.rs"), "worktree\n").unwrap();
    run(&ctx.dir, &["git", "stash", "push"]);
    let mut app = ctx.init_background_app();
    let page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        app.test_view_model().config().clone(),
        app.context().diff().clone(),
        ctx.size,
        "stash@{0}".into(),
        true,
        None,
    )
    .unwrap();
    app.test_view_model_mut().push_page(page);
    settle(&mut ctx, &mut app, |app| {
        app.page().content.detail().unwrap().ready()
    });
    app.page_mut().focus_group(0);
    send(&mut ctx, &mut app, "vt");
    let tree = rows(&mut ctx, &mut app);
    assert_eq!(arrow_at(&tree, "nested/"), arrow_at(&tree, "src/") + 2);
    assert_eq!(arrow_at(&tree, "code.rs"), arrow_at(&tree, "nested/") + 2);
}

#[test]
fn async_blame_starts_with_title_accepts_help_and_preserves_target_line() {
    let mut ctx = TestContext::setup_clone("async-blame-ui");
    fs::write(
        ctx.dir.join("source.rs"),
        (0..300)
            .map(|i| format!("let value_{i} = {i};\n"))
            .collect::<String>(),
    )
    .unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "blame source"]);
    let mut app = ctx.init_background_app();
    let page = crate::view_model::blame::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        app.test_view_model().config().clone(),
        app.context().blame().clone(),
        ctx.size,
        "source.rs".into(),
        Some("HEAD".into()),
        Some(129),
    )
    .unwrap();
    assert!(page.status_label().contains("Loading blame"));
    assert!(
        !page
            .document()
            .iter()
            .any(|item| matches!(item.data, ItemData::BlameCodeLine { .. }))
    );
    app.test_view_model_mut().push_page(page);
    send(&mut ctx, &mut app, "h");
    assert!(app.test_view_model().help_open());
    send(&mut ctx, &mut app, "<esc>");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.blame().unwrap().ready()
    });
    assert_eq!(
        app.page()
            .document()
            .iter()
            .filter(|item| matches!(item.data, ItemData::BlameCodeLine { .. }))
            .count(),
        300
    );
    assert_eq!(
        app.page()
            .document()
            .iter()
            .filter(|item| matches!(item.data, ItemData::BlameHeader { .. }))
            .count(),
        0
    );
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::BlameCodeLine { line_num: 129, .. }
    ));
    assert!(app.page().document().iter().any(|item| matches!(&item.data, ItemData::BlameCodeLine { blame_file, .. } if blame_file.highlights.is_some())));
    send(&mut ctx, &mut app, "<esc>");
    assert_eq!(app.test_view_model().pages().len(), 1);
    assert!(!app.context().is_closed());
}

#[test]
fn another_application_cannot_consume_the_owners_write_result() {
    let mut ctx = TestContext::setup_clone("shared-context-results");
    let mut owner = ctx.init_background_app();
    let mut observer = Application::with_context(
        owner.context().clone(),
        ctx.size,
        &crate::cli::Args::default(),
        owner.test_view_model().config().clone(),
        true,
    )
    .unwrap();
    let mut command = std::process::Command::new("git");
    command.arg("--version");
    owner.run_cmd_async(&mut ctx.term, &[], command).unwrap();
    for _ in 0..10 {
        observer.update(&mut ctx.term, None).unwrap();
        thread::sleep(Duration::from_millis(2));
    }
    assert!(owner.context().operations().is_running());
    assert!(observer.test_view_model().current_cmd_log().is_empty());
    settle(&mut ctx, &mut owner, |app| {
        !app.context().operations().is_running()
    });
    assert!(owner.test_view_model().current_cmd_log().entries.iter().any(|entry| matches!(&*entry.read().unwrap(), crate::view_model::feedback::CmdLogEntry::Cmd { out: Some(output), .. } if output.contains("git version"))));
}

fn app_with_executor(
    ctx: &mut TestContext,
    executor: std::sync::Arc<dyn crate::repository::executor::QueryExecutor>,
) -> Application {
    let template = ctx.init_app();
    let config = template.test_view_model().config().clone();
    drop(template);
    let context = crate::repository::RepositoryContext::with_executor(
        std::rc::Rc::new(git2::Repository::open(&ctx.dir).unwrap()),
        executor,
    )
    .unwrap();
    Application::with_context(
        context,
        ctx.size,
        &crate::cli::Args::default(),
        config,
        false,
    )
    .unwrap()
}

fn graph_page(
    app: &Application,
    size: (u16, u16),
    limit: usize,
) -> crate::view_model::page::PageViewModel {
    crate::view_model::graph::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        app.test_view_model().config().clone(),
        app.context().history().clone(),
        size,
        crate::repository::history::HistoryScope::Head,
        limit,
        None,
    )
    .unwrap()
}

#[test]
fn covered_graphs_release_capacity_and_resume_their_loaded_window() {
    let mut ctx = TestContext::setup_clone("covered-graph-capacity");
    for index in 0..5 {
        run(
            &ctx.dir,
            &[
                "git",
                "commit",
                "--allow-empty",
                "-m",
                &format!("tip {index}"),
            ],
        );
    }
    let mut app = app_with_executor(
        &mut ctx,
        std::sync::Arc::new(crate::repository::executor::ThreadExecutor::new(2)),
    );
    for _ in 0..4 {
        let page = graph_page(&app, ctx.size, 1);
        app.test_view_model_mut().push_page(page);
        settle(&mut ctx, &mut app, |app| {
            app.page().content.graph().unwrap().ready()
        });
    }
    // A demand worker on each covered page used to exhaust both slots here.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut summary = loop {
        match app.context().summary().query(None) {
            Ok(query) => break query,
            Err(crate::repository::query::QueryError::Busy) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5))
            }
            Err(error) => panic!("summary admission: {error}"),
        }
    };
    assert!(summary.next(Duration::from_secs(5)).unwrap().is_some());
    drop(summary);
    app.test_view_model_mut().pop_page();
    settle(&mut ctx, &mut app, |app| {
        app.page().content.graph().unwrap().ready()
    });
    assert_eq!(
        app.page()
            .document()
            .iter()
            .filter(|item| matches!(item.data, ItemData::Commit { .. }))
            .count(),
        1
    );
    app.page_mut().load_more_graph();
    settle(&mut ctx, &mut app, |app| {
        app.page().content.graph().unwrap().ready()
    });
    assert!(
        app.page()
            .document()
            .iter()
            .filter(|item| matches!(item.data, ItemData::Commit { .. }))
            .count()
            > 1
    );
}

struct CompletingExecutor(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl crate::repository::executor::QueryExecutor for CompletingExecutor {
    fn spawn(
        &self,
        task: Box<dyn FnOnce() + Send>,
    ) -> Result<(), crate::repository::query::QueryError> {
        let finished = self.0.clone();
        thread::spawn(move || {
            task();
            finished.store(true, std::sync::atomic::Ordering::Release);
        });
        Ok(())
    }
}

#[test]
fn prompt_pumps_results_that_completed_before_typing() {
    let mut ctx = TestContext::setup_clone("prompt-query-pump");
    let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut app = app_with_executor(
        &mut ctx,
        std::sync::Arc::new(CompletingExecutor(finished.clone())),
    );
    let page = graph_page(&app, ctx.size, 10);
    app.test_view_model_mut().push_page(page);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finished.load(std::sync::atomic::Ordering::Acquire) {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    }
    assert!(!app.page().content.graph().unwrap().ready());
    let TermBackend::Test { events, .. } = &mut ctx.term else {
        unreachable!()
    };
    events.extend(keys("a<esc>").into_iter().rev());
    let result = app.prompt(
        &mut ctx.term,
        &crate::application::PromptParams {
            prompt: "Input",
            ..Default::default()
        },
    );
    assert!(matches!(result, Err(crate::error::Error::PromptAborted)));
    assert!(app.page().content.graph().unwrap().ready());
}

#[test]
fn failed_refs_navigation_preserves_the_previous_page() {
    let mut ctx = TestContext::setup_clone("refs-failed-navigation");
    let mut app = ctx.init_background_app();
    let page = graph_page(&app, ctx.size, 10);
    app.test_view_model_mut().push_page(page);
    app.context().shutdown().unwrap();
    let result = app.execute_action(
        crate::ops::Action::ShowRefs,
        &mut ctx.term,
        &crate::ops::ActionContext::default(),
    );
    assert!(result.is_err());
    assert_eq!(app.test_view_model().pages().len(), 2);
    assert!(app.page().content.graph().is_some());
}

#[test]
fn view_blame_opens_an_unexpanded_status_file_without_modifier_keys() {
    let mut ctx = TestContext::setup_clone("view-blame-collapsed-file");
    fs::write(ctx.dir.join("initial-file"), "hello\nnew line\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut ctx, &mut app, |app| {
        app.page().document().iter().any(|item|
        matches!(&item.data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("initial-file")))
    });
    assert!(app.page_mut().select_matching(|data|
        matches!(data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("initial-file"))));
    send(&mut ctx, &mut app, "v");
    assert!(
        app.test_view_model()
            .commands()
            .get(&Op::Blame)
            .document_available
    );
    send(&mut ctx, &mut app, "b");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.blame().is_some_and(|view| view.ready())
    });
    assert!(
        app.page()
            .document()
            .iter()
            .any(|item| matches!(item.data, ItemData::BlameCodeLine { .. }))
    );
    send(&mut ctx, &mut app, "<esc>");
    assert!(app.page().content.status().is_some());
}

#[test]
fn blame_columns_show_authors_worktree_and_remain_aligned_across_widths() {
    use unicode_width::UnicodeWidthStr;
    let mut ctx = TestContext::setup_clone("blame-attribution-columns");
    let commit_as = |name: &str, message: &str| {
        let output = std::process::Command::new("git")
            .current_dir(&ctx.dir)
            .args(["commit", "-m", message])
            .env("GIT_AUTHOR_NAME", name)
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", name)
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let source = (1..=160)
        .map(|line| format!("let value_{line:03} = {line};\n"))
        .collect::<String>();
    fs::write(ctx.dir.join("source.rs"), &source).unwrap();
    run(&ctx.dir, &["git", "add", "source.rs"]);
    commit_as("Alice Developer", "Initial source");
    let committed = source
        .replace("value_002 = 2", "value_002 = 200")
        .replace("value_129 = 129", "value_129 = 1290");
    fs::write(ctx.dir.join("source.rs"), &committed).unwrap();
    run(&ctx.dir, &["git", "add", "source.rs"]);
    commit_as("李雷", "Update selected lines");
    fs::write(
        ctx.dir.join("source.rs"),
        committed.replace("value_003 = 3", "value_003 = 300"),
    )
    .unwrap();
    let mut app = ctx.init_background_app();
    app.execute_action(
        crate::ops::Action::ShowBlame {
            path: "source.rs".into(),
            revision: None,
            target: Some(2),
        },
        &mut ctx.term,
        &crate::ops::ActionContext::default(),
    )
    .unwrap();
    settle(&mut ctx, &mut app, |app| {
        app.page().content.blame().unwrap().ready()
    });
    assert!(
        !app.page()
            .document()
            .iter()
            .any(|item| matches!(item.data, ItemData::BlameHeader { .. }))
    );
    for width in [144, 80, 48] {
        ctx.size = (width, 24);
        let TermBackend::Test { buffer, .. } = &mut ctx.term else {
            unreachable!()
        };
        *buffer = crate::ui::term::FrameBuffer::new(width, 24);
        app.update(
            &mut ctx.term,
            Some(crossterm::event::Event::Resize(width, 24)),
        )
        .unwrap();
        let lines = rows(&mut ctx, &mut app);
        assert!(lines[0].contains("Blame source.rs"), "{lines:#?}");
        assert!(lines[1].contains("李雷"), "{lines:#?}");
        assert!(lines.iter().any(|row| row.contains("Alice")), "{lines:#?}");
        assert!(lines.iter().any(|row| row.contains("You")), "{lines:#?}");
        if width >= 80 {
            assert!(
                lines.iter().any(|row| row.contains("Worktree")),
                "{lines:#?}"
            );
        }
        let columns: Vec<_> = lines
            .iter()
            .filter_map(|row| row.find("let value_").map(|at| row[..at].width()))
            .collect();
        assert!(
            columns.len() >= 3 && columns.iter().all(|col| *col == columns[0]),
            "{lines:#?}"
        );
    }
    assert!(
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::BlameCodeLine { line_num: 150, .. }))
    );
    let lines = rows(&mut ctx, &mut app);
    assert!(
        lines[0].contains("Blame source.rs") && lines[1].contains("Alice"),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|row| row.contains("value_150")),
        "{lines:#?}"
    );
    assert!(
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::BlameCodeLine { line_num: 129, .. }))
    );
    let revision = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_owned();
    send(&mut ctx, &mut app, "<enter>");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.detail().is_some_and(|view| view.ready())
    });
    assert_eq!(
        app.page()
            .content
            .detail()
            .unwrap()
            .commit_summary()
            .unwrap()
            .hash,
        revision
    );
    send(&mut ctx, &mut app, "<esc>");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.blame().unwrap().ready()
    });
    send(&mut ctx, &mut app, "vb");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.blame().unwrap().ready()
    });
    assert!(matches!(&app.page().get_selected_item().data,
        ItemData::BlameCodeLine { line_num: 129, attribution, .. } if attribution.author == "Alice Developer"));
}

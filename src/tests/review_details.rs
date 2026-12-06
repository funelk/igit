use crate::{
    config,
    repository::git,
    tests::helpers::{TestContext, run},
    view_model::document as items,
    view_model::document::item::ItemData,
    view_model::page::PageViewModel,
};
use git2::Repository;
use std::{
    fs,
    rc::Rc,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn config() -> Arc<config::Config> {
    let mut config = config::init_test_config().unwrap();
    config.general.background_loading = true;
    Arc::new(config)
}

fn settle(page: &mut PageViewModel) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !page.content.detail().unwrap().ready() {
        page.poll_background(None);
        let label = page.content.detail().unwrap().status_label();
        assert!(!label.contains("error"), "{label}");
        assert!(Instant::now() < deadline, "{label}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn load_files(page: &mut PageViewModel) {
    settle(page);
    let ids = page
        .content
        .detail()
        .unwrap()
        .items()
        .into_iter()
        .filter_map(|item| {
            if let ItemData::DetailFile { id, .. } = item.data {
                Some(id)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    page.content.detail_mut().unwrap().demand(&ids);
    settle(page);
    page.fold(crate::view_model::page::FoldMode::Expanded, false);
}

#[test]
fn commit_detail_starts_with_title_then_supports_blocks_and_full_context() {
    let ctx = TestContext::setup_clone("review-details-commit");
    fs::write(
        ctx.dir.join("review.txt"),
        "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\ntwelve\n",
    )
    .unwrap();
    run(&ctx.dir, &["git", "add", "review.txt"]);
    run(&ctx.dir, &["git", "commit", "-m", "base"]);
    fs::write(
        ctx.dir.join("review.txt"),
        "one\nTWO\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\nELEVEN\ntwelve\n",
    )
    .unwrap();
    run(&ctx.dir, &["git", "commit", "-am", "changes"]);
    let repo = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    let mut page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        config(),
        repo.diff().clone(),
        ctx.size,
        "HEAD".into(),
        false,
        Some(("review.txt".into(), 2)),
    )
    .unwrap();
    assert!(!page.target_current());
    assert!(!page.select_matching(|d| matches!(d, ItemData::Delta { .. })));
    load_files(&mut page);
    assert!(page.target_current());
    assert!(
        matches!(&page.get_selected_item().data, ItemData::HunkLine { diff, file_i, hunk_i, line_i, .. } if diff.hunk_line_new_file_num(*file_i, *hunk_i, *line_i) == 2)
    );
    assert!(page.select_matching(|d| matches!(d, ItemData::ChangeBlock { .. })));
    let original = match &page.get_selected_item().data {
        ItemData::ChangeBlock { diff, .. } => diff.text.clone(),
        _ => unreachable!(),
    };
    assert!(page.diff_mode_supported());
    page.set_full_diff(true);
    assert!(!page.target_current());
    load_files(&mut page);
    assert!(page.full_diff());
    assert!(page.select_matching(|d| matches!(d, ItemData::Delta { .. })));
    if let ItemData::Delta { diff, .. } = &page.get_selected_item().data {
        assert_eq!(diff.canonical.as_ref().unwrap().text, original);
        assert!(diff.syntax.prepared().is_some());
        assert_eq!(diff.change_blocks(0).len(), 2);
    }
}

#[test]
fn commit_detail_refresh_keeps_original_revision() {
    let ctx = TestContext::setup_clone("review-details-pinned");
    fs::write(ctx.dir.join("pinned"), "old\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "original"]);
    let oid = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_string();
    let context = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    let mut page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        config(),
        context.diff().clone(),
        ctx.size,
        "HEAD".into(),
        false,
        None,
    )
    .unwrap();
    load_files(&mut page);
    fs::write(ctx.dir.join("pinned"), "new\n").unwrap();
    run(&ctx.dir, &["git", "commit", "-am", "moved"]);
    page.refresh(false).unwrap();
    load_files(&mut page);
    assert!(page.select_matching(|d| matches!(d, ItemData::Delta { diff, .. } if diff.commit.as_deref() == Some(oid.as_str()))));
}

#[test]
fn stash_detail_includes_staged_unstaged_and_untracked_blocks() {
    let ctx = TestContext::setup_clone("review-details-stash");
    fs::write(ctx.dir.join("initial-file"), "staged\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    fs::write(ctx.dir.join("initial-file"), "unstaged\n").unwrap();
    fs::write(ctx.dir.join("untracked-detail"), "untracked\n").unwrap();
    run(&ctx.dir, &["git", "stash", "push", "-u"]);
    let context = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    let mut page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        config(),
        context.diff().clone(),
        ctx.size,
        "stash@{0}".into(),
        true,
        None,
    )
    .unwrap();
    assert!(!page.target_current());
    load_files(&mut page);
    for needle in ["+staged", "+unstaged", "+untracked"] {
        assert!(
            page.select_matching(
                |d| matches!(d, ItemData::ChangeBlock { diff, .. } if diff.text.contains(needle))
            ),
            "{needle}"
        );
    }
    assert!(!page.select_matching(|d| matches!(d, ItemData::Delta { diff, .. } if diff.text.contains("untracked-detail") && diff.text.contains("-initial"))));
}

#[test]
fn review_capability_is_independent_of_prepared_highlights() {
    let ctx = TestContext::setup_clone("review-details-capability");
    let repo = Repository::open(&ctx.dir).unwrap();
    let diff = Rc::new(crate::view_model::document::diff::DiffPresentation::from(
        git::show(&repo, "HEAD").unwrap(),
    ));
    assert!(diff.syntax.prepared().is_none());
    assert!(
        items::create_diff_items(&diff, 0, 0, false, None, true)
            .any(|i| matches!(i.data, ItemData::ChangeBlock { .. }))
    );
    assert!(
        !items::create_diff_items(&diff, 0, 0, false, None, false)
            .any(|i| matches!(i.data, ItemData::ChangeBlock { .. }))
    );
}

#[test]
fn invalid_detail_revision_reports_worker_error_without_panicking() {
    let ctx = TestContext::setup_clone("review-details-error");
    let context = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    let mut page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        config(),
        context.diff().clone(),
        ctx.size,
        "nonexistent-ref".into(),
        false,
        None,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        page.poll_background(None);
        if page
            .content
            .detail()
            .unwrap()
            .status_label()
            .contains("error")
        {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!page.target_current());
    assert!(
        page.content
            .detail()
            .unwrap()
            .items()
            .iter()
            .any(|item| matches!(item.data, ItemData::Error(_)))
    );
}

#[test]
fn oversized_history_file_does_not_hide_other_file_previews() {
    let ctx = TestContext::setup_clone("review-details-per-file-budget");
    fs::write(ctx.dir.join("large-history"), "x".repeat(3 * 1024 * 1024)).unwrap();
    fs::write(ctx.dir.join("small-history"), "small preview\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "mixed size"]);
    let context = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    let mut page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        config(),
        context.diff().clone(),
        ctx.size,
        "HEAD".into(),
        false,
        None,
    )
    .unwrap();
    load_files(&mut page);
    assert!(page.select_matching(
        |d| matches!(d, ItemData::ChangeBlock { diff, .. } if diff.text.contains("small preview"))
    ));
    assert!(
        page.content.detail().unwrap().items().iter().any(
            |item| matches!(&item.data, ItemData::Error(message) if message.contains("limit"))
        )
    );
}

#[test]
fn lazy_block_navigation_crosses_history_files_and_supports_split_selection() {
    let ctx = TestContext::setup_clone("review-details-navigation");
    for path in ["aaa-review", "bbb-review"] {
        fs::write(ctx.dir.join(path), "one\ntwo\n").unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "review files"]);
    let context = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    let mut page = crate::view_model::detail::create(
        std::rc::Rc::new(crate::ui::document::TerminalDocumentLayout),
        config(),
        context.diff().clone(),
        ctx.size,
        "HEAD".into(),
        false,
        None,
    )
    .unwrap();
    settle(&mut page);
    assert!(page.select_matching(
        |d| matches!(d, ItemData::DetailFile { path, .. } if path.to_str() == Some("aaa-review"))
    ));
    for expected in ["aaa-review", "bbb-review"] {
        assert!(page.review_jump(false, false));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            page.poll_background(None);
            if !page.review_target_pending() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Block navigation did not complete"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            matches!(&page.get_selected_item().data, ItemData::ChangeBlock { diff, .. } if diff.text.contains(expected))
        );
    }
    page.set_review_layout(true);
    assert!(page.select_matching(|d| matches!(d, ItemData::HunkLine { .. })));
    assert!(matches!(
        page.get_selected_item().data,
        ItemData::HunkLine { .. }
    ));
}

#[test]
fn scripted_and_printed_show_keep_complete_synchronous_output() {
    let ctx = TestContext::setup_clone("review-details-script");
    for (print, keys) in [(true, None), (false, Some(String::new()))] {
        let args = crate::cli::Args {
            command: Some(crate::cli::Commands::Show {
                reference: "HEAD".into(),
            }),
            print,
            keys,
            ..Default::default()
        };
        let mut app = crate::application::Application::new(
            Rc::new(Repository::open(&ctx.dir).unwrap()),
            ctx.size,
            &args,
            config(),
            true,
        )
        .unwrap();
        assert!(app.page().content.detail().is_none());
        assert!(
            app.page_mut()
                .select_matching(|data| matches!(data, ItemData::Delta { .. }))
        );
    }
}

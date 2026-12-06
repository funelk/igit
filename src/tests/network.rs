use crate::{
    application::Application,
    ops::command::Op,
    repository::refs::Reference,
    tests::helpers::{TestContext, keys, run},
    view_model::document::item::ItemData,
};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
fn settle(
    ctx: &mut TestContext,
    app: &mut Application,
    mut done: impl FnMut(&Application) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update(&mut ctx.term, None).unwrap();
        if done(app) {
            return;
        }
        assert!(Instant::now() < deadline, "{}", app.page().loading_label());
        thread::sleep(Duration::from_millis(5));
    }
}

fn send(ctx: &mut TestContext, app: &mut Application, text: &str) {
    for event in keys(text) {
        app.update(&mut ctx.term, Some(event)).unwrap();
    }
}

#[test]
fn refs_push_selected_non_head_branch_to_its_configured_upstream() {
    let mut ctx = TestContext::setup_clone("network-selected-push");
    let original = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_string();
    fs::write(ctx.dir.join("topic-only"), "topic\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "topic tip"]);
    let tip = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_string();
    run(&ctx.dir, &["git", "branch", "topic/selected"]);
    run(&ctx.dir, &["git", "reset", "--hard", &original]);
    run(
        &ctx.dir,
        &["git", "config", "branch.topic/selected.remote", "origin"],
    );
    run(
        &ctx.dir,
        &[
            "git",
            "config",
            "branch.topic/selected.merge",
            "refs/heads/review/destination",
        ],
    );
    let mut app = ctx.init_background_app();
    send(&mut ctx, &mut app, "vr");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.refs().is_some_and(|refs| refs.ready())
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::Reference { kind: Reference::Head(name), .. } if name == "topic/selected")));
    send(&mut ctx, &mut app, "p");
    assert!(
        Op::PushBranch
            .implementation()
            .display_in(&app.test_view_model().into(), app.context().repository())
            .contains("topic/selected")
    );
    send(&mut ctx, &mut app, "p");
    settle(&mut ctx, &mut app, |app| {
        !app.context().operations().is_running()
    });
    assert_eq!(
        run(
            &ctx.remote_dir,
            &["git", "rev-parse", "refs/heads/review/destination"]
        )
        .trim(),
        tip
    );
    assert_eq!(
        run(&ctx.remote_dir, &["git", "rev-parse", "refs/heads/main"]).trim(),
        original
    );
    assert_eq!(
        run(&ctx.dir, &["git", "rev-parse", "HEAD"]).trim(),
        original
    );
    assert_eq!(
        run(&ctx.dir, &["git", "branch", "--show-current"]).trim(),
        "main"
    );
}

#[test]
fn refs_fetch_selected_remote_branch_without_moving_head_or_other_tracking_refs() {
    let mut ctx = TestContext::setup_clone("network-selected-fetch");
    let original = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_string();
    fs::write(ctx.dir.join("remote-only"), "remote\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "remote tip"]);
    let tip = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_string();
    run(
        &ctx.dir,
        &["git", "push", "origin", "HEAD:refs/heads/nested/selected"],
    );
    run(&ctx.dir, &["git", "reset", "--hard", &original]);
    run(
        &ctx.dir,
        &[
            "git",
            "update-ref",
            "refs/remotes/origin/nested/selected",
            &original,
        ],
    );
    let mut app = ctx.init_background_app();
    send(&mut ctx, &mut app, "vr");
    settle(&mut ctx, &mut app, |app| {
        app.page().content.refs().is_some_and(|refs| refs.ready())
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::Reference { kind: Reference::Remote(name), .. } if name == "origin/nested/selected")));
    send(&mut ctx, &mut app, "ff");
    settle(&mut ctx, &mut app, |app| {
        !app.context().operations().is_running()
    });
    assert_eq!(
        run(
            &ctx.dir,
            &["git", "rev-parse", "refs/remotes/origin/nested/selected"]
        )
        .trim(),
        tip
    );
    assert_eq!(
        run(&ctx.dir, &["git", "rev-parse", "refs/remotes/origin/main"]).trim(),
        original
    );
    assert_eq!(
        run(&ctx.dir, &["git", "rev-parse", "HEAD"]).trim(),
        original
    );
    assert!(run(&ctx.dir, &["git", "status", "--porcelain"]).is_empty());
    assert!(
        Op::PushBranch
            .implementation()
            .get_action(&ItemData::Reference {
                prefix: "",
                kind: Reference::Remote("origin/nested/selected".into())
            })
            .is_none()
    );
}

#[test]
fn commit_view_keys_toggle_directory_projection_without_requerying_loaded_patches() {
    let mut ctx = TestContext::setup_clone("detail-tree-keyboard");
    fs::create_dir_all(ctx.dir.join("src/deep")).unwrap();
    fs::write(ctx.dir.join("src/deep/a.tsx"), "const a = <A/>;\n").unwrap();
    fs::write(ctx.dir.join("src/b.toml"), "enabled = true\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "nested files"]);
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
    let files: Vec<_> = app
        .page()
        .document()
        .iter()
        .filter_map(|item| {
            if let ItemData::DetailFile { id, .. } = &item.data {
                Some(*id)
            } else {
                None
            }
        })
        .collect();
    app.page_mut().content.detail_mut().unwrap().demand(&files);
    settle(&mut ctx, &mut app, |app| {
        app.page().content.detail().unwrap().ready()
    });
    assert!(app.page().view_supported());
    send(&mut ctx, &mut app, "vt");
    assert!(app.page().current_tree());
    assert!(app.page().document().iter().any(|item| matches!(&item.data, ItemData::ReviewDirectory { path } if path == std::path::Path::new("src/deep"))));
    let before: Vec<_> = app
        .page()
        .document()
        .iter()
        .filter(|item| matches!(item.data, ItemData::Delta { .. }))
        .map(|item| item.id)
        .collect();
    assert_eq!(before.len(), 2);
    let directory = app
        .page()
        .document()
        .iter()
        .find(|item| matches!(item.data, ItemData::ReviewDirectory { .. }))
        .unwrap();
    assert!(
        Op::Discard
            .implementation()
            .get_action(&directory.data)
            .is_none()
    );
    assert!(
        Op::ToggleStage
            .implementation()
            .get_action(&directory.data)
            .is_none()
    );
    send(&mut ctx, &mut app, "vl");
    assert!(!app.page().current_tree());
    assert!(
        !app.page()
            .document()
            .iter()
            .any(|item| matches!(item.data, ItemData::ReviewDirectory { .. }))
    );
    let after: Vec<_> = app
        .page()
        .document()
        .iter()
        .filter(|item| matches!(item.data, ItemData::Delta { .. }))
        .map(|item| item.id)
        .collect();
    assert_eq!(
        before.into_iter().collect::<std::collections::HashSet<_>>(),
        after.into_iter().collect()
    );
    assert!(app.page().content.detail().unwrap().ready());
}

#[test]
fn custom_group_bindings_do_not_override_other_groups() {
    let dir = temp_dir::TempDir::new().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "[bindings]\nroot.focus_group1 = ['g+7']\nroot.focus_group2 = ['g+8']\n",
    )
    .unwrap();
    let config = crate::config::init_config(Some(path)).unwrap();
    assert_eq!(config.bindings.shortcut(&Op::FocusGroup1).unwrap(), "g 7");
    assert_eq!(config.bindings.shortcut(&Op::FocusGroup2).unwrap(), "g 8");
    assert_eq!(config.bindings.shortcut(&Op::FocusGroup3).unwrap(), "g 3");
    assert_eq!(
        config
            .bindings
            .shortcut_in(&crate::ops::command::Menu::Push, &Op::PushBranch)
            .unwrap(),
        "p"
    );
}

#[test]
fn whole_file_discard_is_available_when_source_exceeds_inline_preview_budget() {
    let mut ctx = TestContext::setup_clone("discard-over-preview-budget");
    ctx.config().general.confirm_discard = crate::config::ConfirmDiscardOption::Never;
    fs::OpenOptions::new()
        .write(true)
        .open(ctx.dir.join("initial-file"))
        .unwrap()
        .set_len(33 * 1024 * 1024)
        .unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut ctx, &mut app, |app| {
        app.page()
            .content
            .status()
            .is_some_and(|status| status.label().contains("Ready"))
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("initial-file"))));
    app.handle_op(Op::Discard, &mut ctx.term).unwrap();
    settle(&mut ctx, &mut app, |app| {
        !app.context().operations().is_running()
    });
    assert_eq!(fs::read(ctx.dir.join("initial-file")).unwrap(), b"hello");
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
}

#[test]
fn selected_remote_branch_resolves_configured_fetch_mapping_instead_of_guessing_prefixes() {
    let ctx = TestContext::setup_clone("network-custom-fetch-mapping");
    run(
        &ctx.dir,
        &[
            "git",
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/cache/*",
        ],
    );
    let oid = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_string();
    run(
        &ctx.dir,
        &["git", "update-ref", "refs/remotes/cache/main", &oid],
    );
    let repo = git2::Repository::open(&ctx.dir).unwrap();
    let transfer = crate::repository::network::TransferTarget::Remote("cache/main".into())
        .resolve(&repo)
        .unwrap();
    assert_eq!(transfer.branch, "main");
    assert_eq!(
        transfer.remote(&repo, false).unwrap().as_deref(),
        Some("origin")
    );
    let mut command = transfer.command(&repo, "origin", false).unwrap();
    crate::repository::git::environment::bind(&mut command, &ctx.dir, repo.path());
    assert!(
        command
            .get_args()
            .any(|arg| arg == "+refs/heads/main:refs/remotes/cache/main")
    );
    assert!(command.output().unwrap().status.success());
}

#[test]
fn unborn_staged_file_can_be_discarded_without_requiring_a_head_commit() {
    let mut ctx = TestContext::setup_clone("discard-unborn-file");
    ctx.config().general.confirm_discard = crate::config::ConfirmDiscardOption::Never;
    run(&ctx.dir, &["git", "checkout", "--orphan", "unborn"]);
    run(&ctx.dir, &["git", "rm", "-rf", "."]);
    fs::write(ctx.dir.join("new-file"), "new\n").unwrap();
    run(&ctx.dir, &["git", "add", "new-file"]);
    let mut app = ctx.init_background_app();
    settle(&mut ctx, &mut app, |app| {
        app.page().loading_label().contains("Ready")
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::LazyFile { key, .. } if key.is_staged() && key.path == std::path::Path::new("new-file"))));
    app.handle_op(Op::Discard, &mut ctx.term).unwrap();
    settle(&mut ctx, &mut app, |app| {
        !app.context().operations().is_running()
    });
    assert!(!ctx.dir.join("new-file").exists());
    assert!(run(&ctx.dir, &["git", "ls-files"]).is_empty());
}

#[test]
fn semantic_focus_targets_modern_groups_instead_of_old_ordinals() {
    let mut ctx = TestContext::setup_clone("semantic-modern-groups");
    let mut app = ctx.init_background_app();
    for (operation, group) in [
        (Op::FocusUnstaged, "changes"),
        (Op::FocusUntracked, "changes"),
        (Op::FocusStaged, "staged_changes"),
        (Op::FocusStashes, "stashes"),
        (Op::FocusCommits, "status_graph"),
    ] {
        app.handle_op(operation, &mut ctx.term).unwrap();
        assert_eq!(
            app.page().get_selected_item().id,
            crate::utils::identity::hash(group)
        );
    }
}

#[test]
fn async_upstream_setup_and_push_share_one_serialized_operation() {
    let mut ctx = TestContext::setup_clone("network-async-upstream-setup");
    run(&ctx.dir, &["git", "branch", "--unset-upstream"]);
    fs::write(ctx.dir.join("new-commit"), "new tip\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "new tip"]);
    let tip = run(&ctx.dir, &["git", "rev-parse", "HEAD"])
        .trim()
        .to_owned();
    let mut app = ctx.init_background_app();
    app.test_view_model_mut()
        .open_menu(crate::view_model::menu::PendingMenu::init(
            crate::ops::command::Menu::Push,
        ));
    let crate::ui::term::TermBackend::Test { events, .. } = &mut ctx.term else {
        unreachable!()
    };
    events.extend(keys("origin/main<enter>").into_iter().rev());
    app.handle_op(Op::PushToUpstream, &mut ctx.term).unwrap();
    settle(&mut ctx, &mut app, |app| {
        !app.context().operations().is_running()
    });
    assert_eq!(
        run(&ctx.remote_dir, &["git", "rev-parse", "refs/heads/main"]).trim(),
        tip
    );
    assert_eq!(
        run(
            &ctx.dir,
            &["git", "rev-parse", "--abbrev-ref", "@{upstream}"]
        )
        .trim(),
        "origin/main"
    );
}

#[test]
fn failed_push_remote_configuration_does_not_start_push() {
    let mut ctx = TestContext::setup_clone("network-async-config-failure");
    let remote_tip = run(&ctx.remote_dir, &["git", "rev-parse", "refs/heads/main"])
        .trim()
        .to_owned();
    fs::write(ctx.dir.join("unpublished"), "must stay local\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "local only"]);
    let mut app = ctx.init_background_app();
    app.test_view_model_mut()
        .open_menu(crate::view_model::menu::PendingMenu::init(
            crate::ops::command::Menu::Push,
        ));
    // Simulate another Git process owning the config lock.
    fs::write(ctx.dir.join(".git/config.lock"), "").unwrap();
    let crate::ui::term::TermBackend::Test { events, .. } = &mut ctx.term else {
        unreachable!()
    };
    events.extend(keys("origin<enter>").into_iter().rev());
    app.handle_op(Op::PushToPushRemote, &mut ctx.term).unwrap();
    settle(&mut ctx, &mut app, |app| {
        !app.context().operations().is_running()
    });
    assert_eq!(
        run(&ctx.remote_dir, &["git", "rev-parse", "refs/heads/main"]).trim(),
        remote_tip
    );
    assert!(
        crate::repository::git::remote::get_push_remote(app.context().repository())
            .unwrap()
            .is_none()
    );
}

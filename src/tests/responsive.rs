use crate::{
    application::Application,
    ops::command::Op,
    tests::helpers::{TestContext, run},
    ui::term::Term,
    view_model::document::item::ItemData,
    view_model::page::FoldMode,
};
use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn contextual_hints(
    state: &crate::view_model::TuiViewModel,
) -> Vec<crate::view_model::commands::CommandHint> {
    crate::view_model::commands::context_actions::display_hints(state)
        .into_iter()
        .filter(|hint| hint.enabled)
        .collect()
}

fn settle(app: &mut Application, term: &mut Term, mut ready: impl FnMut(&mut Application) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update(term, None).unwrap();
        if ready(app) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Background query did not complete: {}",
            app.page().loading_label()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn click(x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    })
}

#[test]
fn background_file_lifecycle_and_footer_actions() {
    let mut ctx = TestContext::setup_clone("responsive-file-lifecycle");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    assert!(ctx.redact_buffer().contains("#1 Changes"));
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(app.page().is_collapsed(app.page().get_selected_item()));

    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Delta { .. }))
    });
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    assert!(ctx.redact_buffer().contains("changed"));

    app.handle_op(Op::FilesOnly, &mut ctx.term).unwrap();
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    app.handle_op(Op::Stage, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { key, .. } if key.is_staged()))
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("changed"));
    app.handle_op(Op::Unstage, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { key, .. } if !key.is_staged())
                || matches!(i, ItemData::Delta { diff, .. } if matches!(diff.diff_type, crate::repository::diff::DiffType::WorkdirToIndex)))
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
}

#[test]
fn first_header_click_toggles_and_content_click_only_selects() {
    let mut ctx = TestContext::setup_clone("responsive-header-click");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    app.redraw_now(&mut ctx.term).unwrap();
    fn row(ctx: &TestContext, needle: &str) -> u16 {
        ctx.redact_buffer()
            .lines()
            .position(|l| l.contains(needle))
            .unwrap() as u16
    }

    let header = row(&ctx, "initial-file");
    app.update(&mut ctx.term, Some(click(16, header))).unwrap();
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Delta { .. }))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let content = row(&ctx, "+changed");
    app.update(&mut ctx.term, Some(click(5, content))).unwrap();
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::HunkLine { .. }
    ));
    app.update(&mut ctx.term, Some(click(5, content))).unwrap();
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::HunkLine { .. }
    ));
    let header = row(&ctx, "initial-file");
    app.update(&mut ctx.term, Some(click(16, header))).unwrap();
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
}

#[test]
fn tree_projection_preserves_file_identity_and_folds_survive_refresh() {
    let mut ctx = TestContext::setup_clone("responsive-tree");
    fs::create_dir_all(ctx.dir.join("src/nested")).unwrap();
    fs::write(ctx.dir.join("src/nested/test.cc"), "old\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "nested"]);
    fs::write(ctx.dir.join("src/nested/test.cc"), "new\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    });
    let id = app.page().get_selected_item().id;
    app.handle_op(Op::ToggleTree, &mut ctx.term).unwrap();
    assert_eq!(app.page().get_selected_item().id, id);
    app.handle_op(Op::ExpandAll, &mut ctx.term).unwrap();
    app.handle_op(Op::CollapseAll, &mut ctx.term).unwrap();
    app.update_pages(false).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    app.page_mut().fold(FoldMode::Files, false);
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    );
    assert_eq!(app.page().get_selected_item().id, id);
}

#[test]
fn narrow_footer_has_no_invisible_click_targets() {
    let mut ctx = TestContext::setup_clone("responsive-narrow");
    let mut app = ctx.init_background_app();
    if let crate::ui::term::TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = crate::ui::term::TestBuffer::new(18, 4);
    }
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(
        app.test_frame()
            .footer_hits()
            .iter()
            .all(|(_, end, _)| *end <= 18)
    );
    assert_eq!(app.test_frame().footer_row(), Some(3));
    assert!(app.test_frame().footer_hits().len() < 6);
}

#[test]
fn expand_all_loads_only_visible_files_and_cancelled_results_stay_folded() {
    let mut ctx = TestContext::setup_clone("responsive-many-files");
    for i in 0..1000 {
        fs::write(
            ctx.dir.join(format!("file-{i:04}.cc")),
            "int old_value = 1;\n",
        )
        .unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "many files"]);
    for i in 0..1000 {
        fs::write(
            ctx.dir.join(format!("file-{i:04}.cc")),
            "int new_value = 2;\n",
        )
        .unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    assert_eq!(app.page().content.status().unwrap().cached_diffs(), 0);
    app.handle_op(Op::ExpandAll, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().content.status().unwrap().cached_diffs() > 0
    });
    for _ in 0..20 {
        app.update(&mut ctx.term, None).unwrap();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(app.page().content.status().unwrap().cached_diffs() < 20);
    app.handle_op(Op::CollapseAll, &mut ctx.term).unwrap();
    for _ in 0..20 {
        app.update(&mut ctx.term, None).unwrap();
        thread::sleep(Duration::from_millis(5));
    }
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    assert!(!ctx.redact_buffer().contains("new_value"));
}

#[test]
fn untracked_directory_is_enumerated_on_expansion() {
    let mut ctx = TestContext::setup_clone("responsive-untracked-directory");
    fs::create_dir(ctx.dir.join("new-dir")).unwrap();
    fs::write(ctx.dir.join("new-dir/new.txt"), "new\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    assert!(!ctx.redact_buffer().contains("new.txt"));
    assert!(app.page_mut().select_matching(
        |i| matches!(i, ItemData::Untracked(p) if crate::repository::status::is_directory_hint(p))
    ));
    app.handle_op(Op::ToggleSection, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.ends_with("new.txt")))
    });
}

#[test]
fn paths_starting_with_dash_are_staged_literally() {
    let mut ctx = TestContext::setup_clone("responsive-literal-path");
    fs::write(ctx.dir.join("-danger[1].cc"), "before\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "literal path"]);
    fs::write(ctx.dir.join("-danger[1].cc"), "after\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    });
    app.handle_op(Op::Stage, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { key, .. } if key.is_staged()))
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("+after"));
}

#[test]
fn discard_loads_a_collapsed_file_and_can_be_cancelled_before_loading() {
    let mut ctx = TestContext::setup_clone("responsive-deferred-discard");
    ctx.config().general.confirm_discard = crate::config::ConfirmDiscardOption::Never;
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    });
    app.handle_op(Op::Discard, &mut ctx.term).unwrap();
    let escape = crate::tests::helpers::keys("<esc>").pop().unwrap();
    app.handle_event(&mut ctx.term, escape).unwrap();
    assert!(!app.test_view_model().should_quit());
    for _ in 0..10 {
        app.update(&mut ctx.term, None).unwrap();
    }
    assert_eq!(
        fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
        "changed\n"
    );
    app.handle_op(Op::Discard, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |_| {
        fs::read_to_string(ctx.dir.join("initial-file")).is_ok_and(|text| text == "hello")
    });
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    assert!(run(&ctx.dir, &["git", "diff"]).is_empty());
}

fn send_keys(app: &mut Application, term: &mut Term, keys: &str) {
    for event in crate::tests::helpers::keys(keys) {
        app.update(term, Some(event)).unwrap();
    }
}

#[test]
fn command_panel_is_an_overlay_and_keyboard_and_mouse_share_dispatch() {
    let mut ctx = TestContext::setup_clone("responsive-space-panel");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    let size = app.page().size();
    let selection = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "?");
    assert!(ctx.redact_buffer().contains("View Mode"));
    assert_eq!(app.page().size(), size);
    assert_eq!(app.page().get_selected_item().id, selection);
    send_keys(&mut app, &mut ctx.term, "va");
    assert!(ctx.redact_buffer().contains("Collapse all"));
    let hit = app
        .test_frame()
        .key_hint_hits()
        .iter()
        .find(|(_, _, _, _, key)| *key == crossterm::event::KeyCode::Char('e'))
        .copied()
        .unwrap();
    app.update(&mut ctx.term, Some(click(hit.0, hit.2)))
        .unwrap();
    assert!(app.test_view_model().pending_keys().is_empty());
    assert!(app.page().loading_label().starts_with("Fold: Expanded"));
    send_keys(&mut app, &mut ctx.term, "vac");
    assert!(app.page().loading_label().starts_with("Fold: Collapsed"));
    send_keys(&mut app, &mut ctx.term, "v<backspace>");
    assert_eq!(app.test_view_model().pending_keys().len(), 0);
    send_keys(&mut app, &mut ctx.term, "?<esc>");
    assert!(!app.test_view_model().should_quit());
    assert!(app.test_view_model().pending_keys().is_empty());
    assert!(app.test_frame().key_hint_hits().is_empty());
    assert_eq!(app.page().size(), size);
}

#[test]
fn footer_shortcuts_follow_custom_bindings() {
    let mut ctx = TestContext::setup_clone("responsive-remapped-footer");
    let mut root = std::collections::BTreeMap::<Op, Vec<String>>::new();
    for binding in ctx.config().bindings.list(&crate::ops::command::Menu::Root) {
        root.entry(binding.op.clone())
            .or_default()
            .push(binding.raw.clone());
    }
    root.insert(Op::ToggleStage, vec!["ctrl+x".into()]);
    ctx.config().bindings = crate::ops::command::bindings::Bindings::try_from(
        std::collections::BTreeMap::from([(crate::ops::command::Menu::Root, root)]),
    )
    .unwrap();
    let mut app = ctx.init_background_app();
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    app.update_pages(false).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    );
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains("Ctrl-x Stage"));
    send_keys(&mut app, &mut ctx.term, "<ctrl+x>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("changed"));
}

#[test]
fn refresh_keeps_loaded_content_and_revalidates_before_patch_operations() {
    let mut ctx = TestContext::setup_clone("responsive-stable-refresh");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    app.handle_op(Op::ExpandAll, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|i| matches!(i, ItemData::Delta { diff, .. } if diff.syntax.prepared().is_some_and(|h| !h.is_empty())))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let before = app.test_frame().previous_frame().as_ref().unwrap().clone();
    app.update_pages(false).unwrap();
    app.redraw_now(&mut ctx.term).unwrap();
    let after = app.test_frame().previous_frame().as_ref().unwrap();
    let body = before.width as usize * (before.height as usize - 1);
    assert!(
        before.cells[..body] == after.cells[..body],
        "Refreshing blanked or moved the existing document"
    );
    assert!(!ctx.redact_buffer().contains("Untracked: loading"));
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::HunkLine { .. }))
    );
    app.handle_op(Op::Stage, &mut ctx.term).unwrap();
    assert!(
        run(&ctx.dir, &["git", "diff", "--cached"]).is_empty(),
        "A stale hunk must not be applied"
    );
    settle(&mut app, &mut ctx.term, |app| {
        let ItemData::HunkLine { diff, .. } = &app.page().get_selected_item().data else {
            return false;
        };
        app.page().content.status().unwrap().cache_is_current(diff)
    });
}

#[test]
fn newly_loaded_untracked_rows_do_not_move_the_selected_file_in_viewport() {
    let mut ctx = TestContext::setup_clone("responsive-anchor-refresh");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("Ready")
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    );
    app.redraw_now(&mut ctx.term).unwrap();
    let row = app.page().selection_viewport_row();
    let id = app.page().get_selected_item().id;
    fs::write(ctx.dir.join("new-file"), "untracked\n").unwrap();
    app.update_pages(false).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().loading_label().contains("untracked 1")
            && app.page().loading_label().contains("Ready")
    });
    assert_eq!(app.page().get_selected_item().id, id);
    assert_eq!(app.page().selection_viewport_row(), row);
}

#[test]
fn initial_group_headers_are_visible_and_tab_cycles_without_loading_content() {
    let mut ctx = TestContext::setup_clone("responsive-initial-groups");
    let mut app = ctx.init_background_app();
    let initial = ctx.redact_buffer();
    for title in ["Changes", "Staged changes", "Stashes", "Graph"] {
        assert!(initial.contains(title), "Initial frame omitted {title}");
    }
    assert!(initial.contains("(loading...)"));
    let mut groups = Vec::new();
    for _ in 0..4 {
        send_keys(&mut app, &mut ctx.term, "<tab>");
        let item = app.page().get_selected_item();
        assert_eq!(item.depth, 0);
        groups.push(item.id);
    }
    assert_eq!(
        groups,
        ["staged_changes", "stashes", "status_graph", "changes"]
            .map(crate::view_model::document::hash)
    );
    send_keys(&mut app, &mut ctx.term, "<tab>");
    assert_eq!(app.page().get_selected_item().id, groups[0]);
    send_keys(&mut app, &mut ctx.term, "<backtab>");
    assert_eq!(app.page().get_selected_item().id, groups[3]);
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let ready = ctx.redact_buffer();
    for title in [
        "Changes (0)",
        "Staged changes (0)",
        "Stashes (0)",
        "Graph (1)",
    ] {
        assert!(ready.contains(title), "Ready frame omitted {title}");
    }
}

#[test]
fn arrows_set_fold_state_and_space_stages_the_current_file() {
    let mut ctx = TestContext::setup_clone("responsive-arrow-space");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    });
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "<left><left>");
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<right><right>");
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<left><space>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { key, .. } if key.is_staged()))
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("changed"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
}

#[test]
fn footer_is_one_row_with_bold_themed_keys_and_right_aligned_status() {
    let mut ctx = TestContext::setup_clone("responsive-single-footer");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = app.test_frame().previous_frame().as_ref().unwrap();
    assert_eq!(app.test_frame().footer_row(), Some(frame.height - 1));
    assert_eq!(app.page().size().1, frame.height - 1);
    let last = &frame.cells[(frame.height as usize - 1) * frame.width as usize..];
    let text: String = last.iter().map(|c| c.symbol.as_str()).collect();
    assert!(text.starts_with("Space Stage  d Discard"), "{text}");
    assert!(!text.contains('['));
    assert!(!text.contains("staged"));
    assert!(
        app.test_frame()
            .footer_hits()
            .iter()
            .any(|(_, _, op)| *op == Op::FocusRepository)
    );
    assert!(
        last[0]
            .modifier
            .contains(crate::config::style::Modifier::BOLD)
    );
    assert_ne!(last[0].fg, crate::config::style::Color::Reset);
    assert!(
        !last[6]
            .modifier
            .contains(crate::config::style::Modifier::BOLD)
    );
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let frame = app.test_frame().previous_frame().as_ref().unwrap();
    let text: String = frame.cells[(frame.height as usize - 1) * frame.width as usize..]
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(!text.contains("Ready"), "{text}");
}

#[test]
fn command_letters_ignore_case_and_group_actions_use_nested_prefixes() {
    let mut ctx = TestContext::setup_clone("responsive-case-insensitive");
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "VAE");
    assert!(app.page().loading_label().starts_with("Fold: Expanded"));
    send_keys(&mut app, &mut ctx.term, "vac");
    assert!(app.page().loading_label().starts_with("Fold: Collapsed"));
    send_keys(&mut app, &mut ctx.term, "<tab>VE");
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "vc");
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    for key in ["p", "P"] {
        send_keys(&mut app, &mut ctx.term, key);
        assert_eq!(
            app.test_view_model().pending_menu().as_ref().unwrap().menu,
            crate::ops::command::Menu::Push
        );
        send_keys(&mut app, &mut ctx.term, "<esc>");
    }
    app.test_view_model_mut().test_prompt_mut().state.focused = true;
    app.test_view_model_mut()
        .test_prompt_mut()
        .state
        .value
        .clear();
    send_keys(&mut app, &mut ctx.term, "MixedCase");
    assert_eq!(app.test_view_model().prompt().state.value, "MixedCase");
}

#[test]
fn repeated_left_folds_block_then_hunk_then_file_then_status_group() {
    let mut ctx = TestContext::setup_clone("responsive-parent-folding");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    app.handle_op(Op::ExpandAll, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::HunkLine { .. }))
    });
    send_keys(&mut app, &mut ctx.term, "<left>");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::ChangeBlock { .. }
    ));
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<left>");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::Hunk { .. }
    ));
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<left>");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::Delta { .. }
    ));
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<left>");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::AllChanges(_)
    ));
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
}

#[test]
fn view_mode_sets_tree_and_list_and_refresh_uses_group_prefix() {
    let mut ctx = TestContext::setup_clone("responsive-view-modes");
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "g1");
    send_keys(&mut app, &mut ctx.term, "vt");
    assert!(app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "vt");
    assert!(app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "vl");
    assert!(!app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "vl");
    assert!(!app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "gr");
    assert!(
        app.test_view_model()
            .pending_menu()
            .as_ref()
            .is_none_or(|m| m.menu != crate::ops::command::Menu::Rebase)
    );
    if let crate::ui::term::TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = crate::ui::term::TestBuffer::new(140, 20);
    }
    app.redraw_now(&mut ctx.term).unwrap();
    send_keys(&mut app, &mut ctx.term, "v");
    let text = ctx.redact_buffer();
    assert!(text.contains("Tree mode") && text.contains("List mode"));
    assert!(!text.contains("? Commands"));
}

#[test]
fn added_code_keeps_syntax_foregrounds_over_added_line_backgrounds() {
    let mut ctx = TestContext::setup_clone("responsive-added-syntax");
    fs::write(
        ctx.dir.join("added.rs"),
        "fn greet() {\n    let message = \"hello\";\n}\n",
    )
    .unwrap();
    run(&ctx.dir, &["git", "add", "added.rs"]);
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    app.handle_op(Op::ExpandAll, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|i| matches!(i, ItemData::Delta { diff, .. } if diff.syntax.prepared().is_some_and(|h| !h.is_empty())))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = app.test_frame().previous_frame().as_ref().unwrap();
    let rows: Vec<_> = frame.cells.chunks(frame.width as usize).collect();
    let (row, line) = rows
        .iter()
        .enumerate()
        .find_map(|(row, cells)| {
            let text: String = cells.iter().map(|c| c.symbol.as_str()).collect();
            text.contains("let message").then_some((row, text))
        })
        .unwrap();
    let keyword = unicode_width::UnicodeWidthStr::width(&line[..line.find("let").unwrap()]);
    let string = unicode_width::UnicodeWidthStr::width(&line[..line.find("hello").unwrap()]);
    assert_eq!(rows[row][keyword].fg, crate::config::style::Color::Magenta);
    assert_eq!(rows[row][string].fg, crate::config::style::Color::Yellow);
    assert_ne!(rows[row][keyword].bg, crate::config::style::Color::Reset);
    assert_ne!(rows[row][string].bg, crate::config::style::Color::Reset);
    assert_ne!(rows[row][keyword].fg, crate::config::style::Color::Green);
}

#[test]
fn view_choices_belong_to_each_group_and_group_mode_captures_refresh_scope() {
    let mut ctx = TestContext::setup_clone("responsive-group-views");
    fs::write(ctx.dir.join("initial-file"), "staged\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    fs::write(ctx.dir.join("initial-file"), "unstaged\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vt");
    assert!(app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "g2vl");
    assert!(!app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "g1");
    assert!(app.page().current_tree());
    fs::write(ctx.dir.join("initial-file"), "updated\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    send_keys(&mut app, &mut ctx.term, "grg2");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(
        app.page().current_group(),
        Some(crate::view_model::document::hash("staged_changes"))
    );
    // Refreshing Unstaged reconciles that column without dropping staged rows.
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { key, .. } if key.is_staged()))
    );
    assert!(!app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "g3v");
    send_keys(&mut app, &mut ctx.term, "t");
    assert!(
        !app.test_view_model().pending_keys().is_empty(),
        "Unsupported tree action should retain View mode"
    );
    send_keys(&mut app, &mut ctx.term, "<esc>");
    assert!(!app.test_view_model().should_quit());
}

#[test]
fn scoped_refresh_does_not_refresh_other_group_rows_or_invalidate_their_diff() {
    let mut ctx = TestContext::setup_clone("responsive-scoped-snapshot");
    fs::write(ctx.dir.join("initial-file"), "first-stage\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g2ve");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|i| matches!(i, ItemData::Delta { diff, .. } if diff.syntax.prepared().is_some_and(|h| !h.is_empty())))
    });
    let ItemData::Delta { diff, .. } = &app.page().get_selected_item().data else {
        unreachable!()
    };
    let original = diff.clone();
    fs::write(ctx.dir.join("untracked-new"), "new\n").unwrap();
    send_keys(&mut app, &mut ctx.term, "g1grg2");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page()
            .content
            .status()
            .unwrap()
            .cache_is_current(&original)
    );
    send_keys(&mut app, &mut ctx.term, "g1");
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::AllChanges(paths) if paths.untracked.len() == 1)
    );
    assert!(
        app.page_mut().select_matching(
            |i| matches!(i, ItemData::Untracked(p) if p.ends_with("untracked-new"))
        )
    );
}

#[test]
fn contextual_footer_changes_for_commits_and_help_cannot_execute_operations() {
    let mut ctx = TestContext::setup_clone("responsive-business-help");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::LazyFile { .. }))
    );
    app.redraw_now(&mut ctx.term).unwrap();
    let hints = contextual_hints(app.test_view_model());
    assert!(hints.iter().any(|h| h.title == "Discard"));
    assert!(hints.iter().any(|h| h.title == "Commit index"));
    let footer = ctx.redact_buffer().lines().last().unwrap().to_owned();
    assert!(
        !footer.contains("Commands") && !footer.contains("Toggle") && !footer.contains("Group")
    );
    send_keys(&mut app, &mut ctx.term, "h");
    assert!(app.test_view_model().help_open());
    let size = app.page().size();
    send_keys(&mut app, &mut ctx.term, "dcsxwp");
    assert!(app.test_view_model().help_open());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
        "changed\n"
    );
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    assert_eq!(app.page().size(), size);
    send_keys(&mut app, &mut ctx.term, "?<esc>g4");
    assert!(!app.test_view_model().help_open());
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Commit { .. }))
    );
    let hints = contextual_hints(app.test_view_model());
    for title in ["Show", "Revert", "Reset HEAD", "Cherry-pick"] {
        assert!(hints.iter().any(|h| h.title == title), "Missing {title}");
    }
}

#[test]
fn modes_keep_invalid_keys_and_workflow_back_returns_to_commands() {
    let mut ctx = TestContext::setup_clone("responsive-mode-ownership");
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "g1v!");
    assert_eq!(
        *app.test_view_model().pending_keys(),
        vec![(KeyModifiers::NONE, crossterm::event::KeyCode::Char('v'))]
    );
    send_keys(&mut app, &mut ctx.term, "<esc>?c");
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().menu,
        crate::ops::command::Menu::Commit
    );
    send_keys(&mut app, &mut ctx.term, "<backspace>");
    assert_eq!(
        *app.test_view_model().pending_keys(),
        vec![(KeyModifiers::NONE, crossterm::event::KeyCode::Char('?'))]
    );
    send_keys(&mut app, &mut ctx.term, "<esc>c<backspace>");
    assert!(app.test_view_model().pending_keys().is_empty());
    assert!(app.test_view_model().pending_menu().is_none());
    assert!(!app.test_view_model().should_quit());
}

#[test]
fn stash_business_keys_show_explicit_targets_and_escape_cancels_the_action() {
    let mut ctx = TestContext::setup_clone("responsive-stash-actions");
    fs::write(ctx.dir.join("initial-file"), "stash-content\n").unwrap();
    run(&ctx.dir, &["git", "stash", "push", "-m", "saved"]);
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Stash { .. }))
    );
    let hints = contextual_hints(app.test_view_model());
    for (key, title) in [("a", "Apply"), ("p", "Pop"), ("d", "Drop")] {
        assert!(hints.iter().any(|h| h.key == key && h.title == title));
    }
    // These enter the target-specific stash prompt, rather than Push or file discard.
    for key in ["a", "p", "d"] {
        ctx.update(
            &mut app,
            crate::tests::helpers::keys(&format!("{key}<esc>")),
        );
        assert!(matches!(
            app.page().get_selected_item().data,
            ItemData::Stash { .. }
        ));
        assert_eq!(
            fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
            "hello"
        );
        assert!(run(&ctx.dir, &["git", "stash", "list"]).contains("saved"));
    }
    send_keys(&mut app, &mut ctx.term, "?");
    assert!(ctx.redact_buffer().contains("Apply") && ctx.redact_buffer().contains("Drop"));
    send_keys(&mut app, &mut ctx.term, "<esc>");
}

#[test]
fn default_footer_has_base_controls_and_refresh_only_has_group_binding() {
    let mut ctx = TestContext::setup_clone_wide("responsive-default-controls");
    let mut app = ctx.init_background_app();
    app.redraw_now(&mut ctx.term).unwrap();
    let text = ctx.redact_buffer();
    let footer = text
        .lines()
        .find(|line| line.contains("/ Search"))
        .expect(&text);
    for label in [
        "/ Search",
        "←/→ Toggle",
        "v View",
        "g Group",
        "? Commands",
        "h Help",
    ] {
        assert!(footer.contains(label), "Missing {label}: {footer}");
    }
    assert_eq!(
        app.test_view_model()
            .config()
            .bindings
            .shortcut(&Op::Refresh)
            .as_deref(),
        Some("g r")
    );
    let hit = app
        .test_frame()
        .footer_hits()
        .iter()
        .find(|(_, _, op)| *op == Op::ViewMenu)
        .unwrap()
        .clone();
    let row = app.test_frame().footer_row().unwrap();
    app.update(&mut ctx.term, Some(click(hit.0, row))).unwrap();
    assert!(!app.test_view_model().pending_keys().is_empty());
}

#[test]
fn directory_actions_are_scoped_to_the_selected_groups_listed_paths() {
    let mut ctx = TestContext::setup_clone_wide("responsive-directory-actions");
    fs::create_dir(ctx.dir.join("dir[1]")).unwrap();
    fs::write(ctx.dir.join("dir[1]/one"), "before\n").unwrap();
    fs::write(ctx.dir.join("dir[1]/two"), "before\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "directory fixture"]);
    fs::write(ctx.dir.join("dir[1]/one"), "after\n").unwrap();
    fs::write(ctx.dir.join("dir[1]/two"), "after\n").unwrap();
    fs::write(ctx.dir.join("dir[1]/untracked"), "keep\n").unwrap();
    fs::write(ctx.dir.join("initial-file"), "outside\n").unwrap();
    fs::write(ctx.dir.join("outside-new"), "keep outside\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vt");
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::ChangesDirectory { .. }))
    );
    let hints = contextual_hints(app.test_view_model());
    assert!(hints.iter().any(|h| h.title == "Stage"));
    assert!(hints.iter().any(|h| h.title == "Discard"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let screen = ctx.redact_buffer();
    assert!(
        screen.contains("#1 Changes") && screen.contains("#2 Staged"),
        "Stage directory must retain the document above its command log:\n{screen}"
    );
    let staged = run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]);
    assert!(staged.contains("dir[1]/one") && staged.contains("dir[1]/two"));
    assert!(!staged.contains("initial-file") && !staged.contains("outside-new"));
    assert!(staged.contains("dir[1]/untracked"));
    send_keys(&mut app, &mut ctx.term, "g2vt");
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Directory { staged: true, .. }))
    );
    assert!(
        contextual_hints(app.test_view_model())
            .iter()
            .any(|h| h.title == "Unstage")
    );
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    send_keys(&mut app, &mut ctx.term, "g1");
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::ChangesDirectory { .. }))
    );
    ctx.update(&mut app, crate::tests::helpers::keys("d<esc>"));
    assert_eq!(
        fs::read_to_string(ctx.dir.join("dir[1]/one")).unwrap(),
        "after\n"
    );
    ctx.update(&mut app, crate::tests::helpers::keys("dy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert_eq!(
        fs::read_to_string(ctx.dir.join("dir[1]/one")).unwrap(),
        "before\n"
    );
    assert_eq!(
        fs::read_to_string(ctx.dir.join("dir[1]/two")).unwrap(),
        "before\n"
    );
    assert!(!ctx.dir.join("dir[1]/untracked").exists());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("outside-new")).unwrap(),
        "keep outside\n"
    );
    assert_eq!(
        fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
        "outside\n"
    );
}

#[test]
fn group_numbers_are_stable_before_and_after_loading_and_match_focus_keys() {
    let mut ctx = TestContext::setup_clone_wide("responsive-group-numbers");
    let mut app = ctx.init_background_app();
    for ready in [false, true] {
        if ready {
            settle(&mut app, &mut ctx.term, |app| {
                app.page().status_label() == "Ready"
            });
        }
        app.redraw_now(&mut ctx.term).unwrap();
        let text = ctx.redact_buffer();
        for (index, name) in ["Changes", "Staged changes", "Stashes", "Graph"]
            .iter()
            .enumerate()
        {
            assert!(text.contains(&format!("#{} {name}", index + 1)), "{text}");
            send_keys(&mut app, &mut ctx.term, &format!("g{}", index + 1));
            assert_eq!(
                app.page().current_group_name(),
                ["Changes", "Staged", "Stashes", "Graph"][index]
            );
        }
    }
}

#[test]
fn untracked_directory_has_stage_and_delete_actions_with_explicit_scope() {
    let mut ctx = TestContext::setup_clone_wide("responsive-untracked-dir-actions");
    for dir in ["stage-me", "delete-me", "keep-me"] {
        fs::create_dir(ctx.dir.join(dir)).unwrap();
        fs::write(ctx.dir.join(dir).join("file"), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.starts_with("stage-me")))
    );
    let hints = contextual_hints(app.test_view_model());
    assert!(hints.iter().any(|h| h.title == "Add"));
    assert!(hints.iter().any(|h| h.title == "Delete"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]);
    assert!(staged.contains("stage-me/file") && !staged.contains("delete-me"));
    send_keys(&mut app, &mut ctx.term, "g2vt");
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Directory { staged: true, .. }))
    );
    ctx.update(&mut app, crate::tests::helpers::keys("dy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(!ctx.dir.join("stage-me/file").exists());
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.starts_with("delete-me")))
    );
    ctx.update(&mut app, crate::tests::helpers::keys("d<esc>"));
    assert!(ctx.dir.join("delete-me/file").exists());
    ctx.update(&mut app, crate::tests::helpers::keys("dy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(!ctx.dir.join("delete-me").exists());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("keep-me/file")).unwrap(),
        "new\n"
    );
}

#[test]
fn footer_action_positions_survive_refresh_for_all_four_groups() {
    let mut ctx = TestContext::setup_clone_wide("responsive-stable-group-footer");
    fs::write(ctx.dir.join("initial-file"), "saved\n").unwrap();
    run(&ctx.dir, &["git", "stash", "push", "-m", "saved"]);
    fs::write(ctx.dir.join("staged-file"), "staged\n").unwrap();
    run(&ctx.dir, &["git", "add", "staged-file"]);
    fs::write(ctx.dir.join("initial-file"), "unstaged\n").unwrap();
    fs::write(ctx.dir.join("untracked-file"), "untracked\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    fn footer(app: &mut Application) -> (String, Vec<Op>) {
        let mut term = crate::ui::term::TermBackend::Test {
            buffer: crate::ui::term::TestBuffer::new(100, 1),
            events: vec![],
        };
        let projected = crate::view_model::commands::presentation::project(
            app.test_view_model(),
            app.context().repository(),
        );
        app.test_view_model_mut().install_commands(projected);
        let mut surface = crate::ui::FrameState::default();
        crate::ui::footer_bar::render(
            &mut term,
            app.test_view_model_mut(),
            &mut surface,
            100,
            Some(0),
        )
        .unwrap();
        let crate::ui::term::TermBackend::Test { buffer, .. } = term else {
            unreachable!()
        };
        let text = buffer.cells[..67]
            .iter()
            .map(|cell| cell.symbol.as_str())
            .collect();
        (
            text,
            surface
                .footer_hits()
                .iter()
                .map(|(_, _, op)| op.clone())
                .collect(),
        )
    }

    for index in 1..=4 {
        send_keys(&mut app, &mut ctx.term, &format!("g{index}"));
        let before = footer(&mut app).0;
        let group = app.page().current_group().unwrap();
        app.page_mut()
            .content
            .status_mut()
            .unwrap()
            .refresh_group(group);
        let after_refresh = footer(&mut app);
        assert_eq!(
            after_refresh.0, before,
            "Group {index}: refresh changed left hints"
        );
        assert!(
            after_refresh.1.iter().all(|op| matches!(
                op,
                Op::Quit
                    | Op::FocusRepository
                    | Op::OpenMenu(
                        crate::ops::command::Menu::Push | crate::ops::command::Menu::Fetch
                    )
            )) || index == 4
        );
        assert!(
            contextual_hints(app.test_view_model())
                .iter()
                .all(|hint| matches!(
                    hint.op,
                    Op::OpenMenu(
                        crate::ops::command::Menu::Push | crate::ops::command::Menu::Fetch
                    )
                ))
        );
        settle(&mut app, &mut ctx.term, |app| {
            app.page().status_label() == "Ready"
        });
        assert_eq!(
            footer(&mut app).0,
            before,
            "Group {index}: completion moved hints"
        );
    }
}

#[test]
fn active_search_has_a_themed_badge_reverse_navigation_and_escape_cancellation() {
    let mut ctx = TestContext::setup_clone_wide("responsive-search-footer");
    for name in ["match-one", "match-two"] {
        fs::write(ctx.dir.join(name), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    ctx.update(&mut app, crate::tests::helpers::keys("/match<enter>"));
    assert!(
        app.page().get_search_matcher().is_some(),
        "{} pending={:?}",
        ctx.redact_buffer(),
        app.test_view_model().pending_keys()
    );
    let first = app.page().get_selected_item().id;
    app.redraw_now(&mut ctx.term).unwrap();
    let row = app.test_frame().footer_row().unwrap();
    let crate::ui::term::TermBackend::Test { buffer, .. } = &ctx.term else {
        unreachable!()
    };
    let cells = &buffer.cells[(row * buffer.width) as usize..];
    assert_eq!(
        cells[..8]
            .iter()
            .map(|c| c.symbol.as_str())
            .collect::<String>(),
        " Search "
    );
    assert_eq!(
        cells[1].bg,
        crate::config::style::Style::from(&app.test_view_model().config().style.menu.key)
            .fg
            .unwrap()
    );
    send_keys(&mut app, &mut ctx.term, "n");
    let second = app.page().get_selected_item().id;
    assert_ne!(first, second);
    send_keys(&mut app, &mut ctx.term, "N");
    assert_eq!(app.page().get_selected_item().id, first);
    send_keys(&mut app, &mut ctx.term, "n<shift+n>");
    assert_eq!(app.page().get_selected_item().id, first);
    send_keys(&mut app, &mut ctx.term, "h<esc>");
    assert!(app.page().get_search_matcher().is_some());
    send_keys(&mut app, &mut ctx.term, "<esc>");
    assert!(!app.test_view_model().should_quit() && app.page().get_search_matcher().is_none());
    assert!(ctx.highlighted().is_empty());
    ctx.update(&mut app, crate::tests::helpers::keys("/match<enter>"));
    app.redraw_now(&mut ctx.term).unwrap();
    let row = app.test_frame().footer_row().unwrap();
    app.update(&mut ctx.term, Some(click(1, row))).unwrap();
    assert!(app.page().get_search_matcher().is_none());
}

#[test]
fn diff_mode_switches_context_lazily_and_space_remains_the_stage_binding() {
    let mut ctx = TestContext::setup_clone_wide("responsive-diff-context");
    let original = (0..80)
        .map(|n| format!("line_{n:03}\n"))
        .collect::<String>();
    fs::write(ctx.dir.join("context.txt"), &original).unwrap();
    run(&ctx.dir, &["git", "add", "context.txt"]);
    run(&ctx.dir, &["git", "commit", "-m", "context fixture"]);
    fs::write(
        ctx.dir.join("context.txt"),
        original.replace("line_040", "changed_040"),
    )
    .unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1ve");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Delta { .. }))
    });
    let text = |app: &Application| match &app.page().get_selected_item().data {
        ItemData::Delta { diff, .. } => diff.text.clone(),
        _ => panic!("Expected diff"),
    };
    assert!(!text(&app).contains("line_000"));
    send_keys(&mut app, &mut ctx.term, "vdf");
    assert!(app.page().full_diff());
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Delta { .. }))
    });
    assert!(text(&app).contains("line_000") && text(&app).contains("line_079"));
    send_keys(&mut app, &mut ctx.term, "s");
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().menu,
        crate::ops::command::Menu::Stash
    );
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    send_keys(&mut app, &mut ctx.term, "<esc>vdh");
    assert!(!app.page().full_diff());
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Delta { .. }))
    });
    assert!(!text(&app).contains("line_000"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("changed_040"));
}

#[test]
fn trailing_blank_mouse_click_does_not_select_or_fold_a_header() {
    let mut ctx = TestContext::setup_clone_wide("responsive-mouse-text-only");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let row = ctx
        .redact_buffer()
        .lines()
        .position(|line| line.contains("initial-file"))
        .unwrap() as u16;
    let selected = app.page().get_selected_item().id;
    app.update(&mut ctx.term, Some(click(110, row))).unwrap();
    assert_eq!(app.page().get_selected_item().id, selected);
    app.update(&mut ctx.term, Some(click(16, row))).unwrap();
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Delta { .. }))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let row = ctx
        .redact_buffer()
        .lines()
        .position(|line| line.contains("initial-file"))
        .unwrap() as u16;
    app.update(&mut ctx.term, Some(click(110, row))).unwrap();
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
}

#[test]
fn refs_enters_with_titles_then_batches_and_pages_without_changing_selection() {
    let mut ctx = TestContext::setup_clone_wide("responsive-async-refs");
    let repo = git2::Repository::open(&ctx.dir).unwrap();
    let oid = repo.head().unwrap().target().unwrap();
    let commit = repo.find_commit(oid).unwrap();
    for n in 0..700 {
        repo.branch(&format!("branch-{n:04}"), &commit, false)
            .unwrap();
    }
    repo.reference("refs/tags/example-tag", oid, false, "fixture")
        .unwrap();
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "vr");
    assert!(app.page().content.refs().is_some());
    app.redraw_now(&mut ctx.term).unwrap();
    let text = ctx.redact_buffer();
    for name in ["Branches", "Remotes", "Tags"] {
        assert!(text.contains(name));
    }
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(!app.page_mut().select_matching(|i| matches!(i, ItemData::Reference { kind: crate::repository::refs::Reference::Head(name), .. } if name == "branch-0600")));
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::RefsMore { group: 0 }))
    );
    send_keys(&mut app, &mut ctx.term, "<enter>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(|i| matches!(i, ItemData::Reference { kind: crate::repository::refs::Reference::Head(name), .. } if name == "branch-0300")));
    let selected = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "gr");
    assert_eq!(app.page().get_selected_item().id, selected);
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(app.page().get_selected_item().id, selected);
    assert!(app.page_mut().select_matching(|i| matches!(i, ItemData::Reference { kind: crate::repository::refs::Reference::Tag(name), .. } if name == "example-tag")));
}

#[test]
fn refs_numbers_match_group_keys_and_escape_cannot_quit_status() {
    let mut ctx = TestContext::setup_clone_wide("responsive-refs-numbers-safe-quit");
    let mut app = ctx.init_background_app();
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains("q Quit"));
    send_keys(&mut app, &mut ctx.term, "<esc><esc>");
    assert!(!app.test_view_model().should_quit() && app.test_view_model().pages().len() == 1);
    send_keys(&mut app, &mut ctx.term, "vr");
    app.redraw_now(&mut ctx.term).unwrap();
    let text = ctx.redact_buffer();
    for (index, name) in ["Branches", "Remotes", "Tags"].iter().enumerate() {
        assert!(text.contains(&format!("#{} {name}", index + 1)), "{text}");
        send_keys(&mut app, &mut ctx.term, &format!("g{}", index + 1));
        assert_eq!(app.page().current_group_name(), *name);
    }
    send_keys(&mut app, &mut ctx.term, "g");
    let text = ctx.redact_buffer();
    assert!(
        text.contains("<1> Branches") && text.contains("<2> Remotes") && text.contains("<3> Tags"),
        "{text}"
    );
    assert!(!text.contains("<4> Stashes") && !text.contains("<5> Recent commits"));
    send_keys(&mut app, &mut ctx.term, "<esc>");
    assert!(app.page().content.refs().is_some());
    send_keys(&mut app, &mut ctx.term, "<esc>");
    assert!(!app.test_view_model().should_quit() && app.test_view_model().pages().len() == 1);
    send_keys(&mut app, &mut ctx.term, "<esc>q");
    assert!(app.test_view_model().should_quit());
}

#[test]
fn branch_colors_match_file_headers_and_copy_targets_are_explicit() {
    let mut ctx = TestContext::setup_clone_wide("responsive-copy-ref-colors");
    let mut app = ctx.init_background_app();
    let style = &app.test_view_model().config().style;
    assert_eq!(
        crate::config::style::Style::from(&style.file_header),
        crate::config::style::Style::from(&style.branch)
    );
    assert_eq!(
        crate::config::style::Style::from(&style.file_header),
        crate::config::style::Style::from(&style.remote)
    );
    send_keys(&mut app, &mut ctx.term, "vr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    for remote in [false, true] {
        assert!(app.page_mut().select_matching(|data| if remote {
            matches!(
                data,
                ItemData::Reference {
                    kind: crate::repository::refs::Reference::Remote(_),
                    ..
                }
            )
        } else {
            matches!(
                data,
                ItemData::Reference {
                    kind: crate::repository::refs::Reference::Head(_),
                    ..
                }
            )
        }));
        let target = &app.page().get_selected_item().data;
        let ItemData::Reference { kind, .. } = target else {
            unreachable!()
        };
        assert_eq!(
            crate::ops::copy_hash::copy_text(target).unwrap().0,
            kind.shorthand()
        );
        assert!(
            contextual_hints(app.test_view_model())
                .iter()
                .any(|hint| hint.key == "y" && hint.title == "Copy branch")
        );
    }
    send_keys(&mut app, &mut ctx.term, "<esc>g4");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::Commit { .. }))
    });
    let target = &app.page().get_selected_item().data;
    let copied = crate::ops::copy_hash::copy_text(target).unwrap().0;
    assert_eq!(copied, run(&ctx.dir, &["git", "rev-parse", "HEAD"]).trim());
    assert!(
        contextual_hints(app.test_view_model())
            .iter()
            .any(|hint| hint.key == "y" && hint.title == "Copy hash")
    );
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains("y Copy hash"));
}

#[test]
fn graph_loads_in_background_pages_merge_history_and_returns_to_selected_ref() {
    let mut ctx = TestContext::setup_clone_wide("responsive-async-graph");
    let repo = git2::Repository::open(&ctx.dir).unwrap();
    let base = repo.head().unwrap().peel_to_commit().unwrap();
    let tree = base.tree().unwrap();
    let signature = git2::Signature::now("Graph test", "graph@example.invalid").unwrap();
    let side = repo
        .commit(None, &signature, &signature, "side branch", &tree, &[&base])
        .unwrap();
    repo.reference("refs/heads/topic", side, true, "fixture")
        .unwrap();
    let mut tip = base.id();
    for n in 0..300 {
        let parent = repo.find_commit(tip).unwrap();
        tip = repo
            .commit(
                None,
                &signature,
                &signature,
                &format!("graph-{n:03}"),
                &tree,
                &[&parent],
            )
            .unwrap();
    }
    let left = repo.find_commit(tip).unwrap();
    let right = repo.find_commit(side).unwrap();
    let merged = repo
        .commit(
            None,
            &signature,
            &signature,
            "merge branches",
            &tree,
            &[&left, &right],
        )
        .unwrap();
    let name = repo.head().unwrap().name().unwrap().to_owned();
    repo.reference(&name, merged, true, "fixture").unwrap();
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "vag");
    assert!(app.page().content.graph().is_some());
    assert!(ctx.redact_buffer().contains("#1 Commit graph"));
    send_keys(&mut app, &mut ctx.term, "g1");
    assert_eq!(app.page().current_group_name(), "Commit graph");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::Commit { graph, summary, .. } if summary == "merge branches" && graph.contains('◉'))));
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(
        ctx.redact_buffer().contains('╮')
            || ctx.redact_buffer().contains('┤')
            || ctx.redact_buffer().contains('┬'),
        "Missing graph merge connector"
    );
    assert!(!app.page_mut().select_matching(
        |data| matches!(data, ItemData::Commit { summary, .. } if summary == "graph-000")
    ));
    assert!(
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::GraphMore))
    );
    send_keys(&mut app, &mut ctx.term, "<enter>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(
        |data| matches!(data, ItemData::Commit { summary, .. } if summary == "graph-000")
    ));
    send_keys(&mut app, &mut ctx.term, "<esc>vr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::Reference { kind: crate::repository::refs::Reference::Head(name), .. } if name == "topic")));
    let selected = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "vg");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(
        |data| matches!(data, ItemData::Commit { summary, .. } if summary == "side branch")
    ));
    assert!(!app.page_mut().select_matching(
        |data| matches!(data, ItemData::Commit { summary, .. } if summary == "merge branches")
    ));
    send_keys(&mut app, &mut ctx.term, "<esc>");
    assert!(app.page().content.refs().is_some());
    assert_eq!(app.page().get_selected_item().id, selected);
}

#[test]
fn view_shortcuts_return_directly_to_status_and_reuse_the_refs_selection() {
    let mut ctx = TestContext::setup_clone_wide("responsive-direct-status-view");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1ve");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::Delta { .. }))
    });
    let status_selection = app.page().get_selected_item().id;
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    assert_eq!(
        app.test_view_model()
            .config()
            .bindings
            .shortcut(&Op::ShowRefs)
            .as_deref(),
        Some("v r")
    );
    send_keys(&mut app, &mut ctx.term, "vr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(|data| matches!(
        data,
        ItemData::Reference {
            kind: crate::repository::refs::Reference::Head(_),
            ..
        }
    )));
    let refs_selection = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "vg");
    assert_eq!(app.test_view_model().pages().len(), 3);
    send_keys(&mut app, &mut ctx.term, "vr");
    assert_eq!(app.test_view_model().pages().len(), 2);
    assert!(app.page().content.refs().is_some());
    assert_eq!(app.page().get_selected_item().id, refs_selection);
    send_keys(&mut app, &mut ctx.term, "vgvs");
    assert_eq!(app.test_view_model().pages().len(), 1);
    assert!(app.page().content.status().is_some());
    assert_eq!(app.page().get_selected_item().id, status_selection);
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "vs");
    assert_eq!(app.page().get_selected_item().id, status_selection);
}

#[test]
fn full_context_keeps_two_patch_hunks_and_block_actions_do_not_widen_scope() {
    let mut ctx = TestContext::setup_clone_wide("responsive-full-hunk-actions");
    let original = (0..100)
        .map(|n| format!("line_{n:03}\n"))
        .collect::<String>();
    fs::write(ctx.dir.join("two.txt"), &original).unwrap();
    run(&ctx.dir, &["git", "add", "two.txt"]);
    run(&ctx.dir, &["git", "commit", "-m", "two hunks"]);
    fs::write(
        ctx.dir.join("two.txt"),
        original
            .replace("line_020", "changed_020")
            .replace("line_080", "changed_080"),
    )
    .unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vdf]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    let ItemData::ChangeBlock {
        diff,
        file_i,
        block,
    } = &app.page().get_selected_item().data
    else {
        unreachable!()
    };
    assert_eq!(diff.file_diffs[*file_i].hunks.len(), 2);
    assert!(diff.text.contains("line_000") && diff.text.contains("line_099"));
    assert_eq!(block.hunk, 0);
    assert!(
        !diff
            .format_hunk_patch(*file_i, block.hunk)
            .contains("changed_080")
    );
    send_keys(&mut app, &mut ctx.term, "?zs");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached"]);
    assert!(staged.contains("changed_020") && !staged.contains("changed_080"));
    // Full-file staged presentation must unstage only its original hunk too.
    send_keys(&mut app, &mut ctx.term, "g2vdf]");
    settle(
        &mut app,
        &mut ctx.term,
        |app| matches!(&app.page().get_selected_item().data, ItemData::ChangeBlock { diff, .. } if matches!(diff.diff_type, crate::repository::diff::DiffType::IndexToTree)),
    );
    send_keys(&mut app, &mut ctx.term, "?zs");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    send_keys(&mut app, &mut ctx.term, "g1");
    assert!(ctx.redact_buffer().contains("#1 Changes"));
    send_keys(&mut app, &mut ctx.term, "]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "?zs");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|data| matches!(data, ItemData::HunkLine { diff, file_i, hunk_i, line_range, .. } if diff.hunk_content(*file_i, *hunk_i)[line_range.clone()].starts_with("+changed_080")))
    });
    ctx.update(&mut app, crate::tests::helpers::keys("?zd<esc>"));
    assert!(
        fs::read_to_string(ctx.dir.join("two.txt"))
            .unwrap()
            .contains("changed_080")
    );
    ctx.update(&mut app, crate::tests::helpers::keys("?zdy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let worktree = fs::read_to_string(ctx.dir.join("two.txt")).unwrap();
    assert!(
        worktree.contains("changed_020")
            && worktree.contains("line_080")
            && !worktree.contains("changed_080")
    );
    assert!(run(&ctx.dir, &["git", "diff"]).is_empty());
}

#[test]
fn review_navigation_crosses_lazy_files_and_selects_blocks_not_visual_lines() {
    let mut ctx = TestContext::setup_clone_wide("responsive-review-navigation");
    let content = (0..60)
        .map(|n| format!("line_{n:03}\n"))
        .collect::<String>();
    for name in ["a.txt", "b.txt"] {
        fs::write(ctx.dir.join(name), &content).unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "navigation"]);
    for name in ["a.txt", "b.txt"] {
        fs::write(
            ctx.dir.join(name),
            content
                .replace("line_010", "changed_010")
                .replace("line_045", "changed_045"),
        )
        .unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1");
    app.handle_op(Op::NextBlock, &mut ctx.term).unwrap();
    assert!(app.page().review_target_pending());
    app.handle_op(Op::ToggleStage, &mut ctx.term).unwrap();
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock {
                block: crate::repository::diff::ChangeBlock { hunk: 0, .. },
                ..
            }
        )
    });
    send_keys(&mut app, &mut ctx.term, "]");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::ChangeBlock {
            block: crate::repository::diff::ChangeBlock { hunk: 1, .. },
            ..
        }
    ));
    send_keys(&mut app, &mut ctx.term, "]");
    settle(
        &mut app,
        &mut ctx.term,
        |app| matches!(&app.page().get_selected_item().data, ItemData::ChangeBlock { diff, block, .. } if block.hunk == 0 && diff.text.contains("b.txt")),
    );
    send_keys(&mut app, &mut ctx.term, "[");
    settle(
        &mut app,
        &mut ctx.term,
        |app| matches!(&app.page().get_selected_item().data, ItemData::ChangeBlock { diff, block, .. } if block.hunk == 1 && diff.text.contains("a.txt")),
    );
    send_keys(&mut app, &mut ctx.term, "v]");
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::Delta { diff, .. } if diff.text.contains("b.txt"))
    );
    send_keys(&mut app, &mut ctx.term, "v[");
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::Delta { diff, .. } if diff.text.contains("a.txt"))
    );
}

#[test]
fn wrapped_long_unicode_line_scrolls_and_stages_as_one_logical_line() {
    let mut ctx = TestContext::setup_clone_wide("responsive-wrap-review");
    fs::write(ctx.dir.join("wrap.ts"), "const text = 'before';\n").unwrap();
    run(&ctx.dir, &["git", "add", "wrap.ts"]);
    run(&ctx.dir, &["git", "commit", "-m", "wrap"]);
    let long = format!(
        "const text = '{} tail_marker';\n",
        "中文 alpha beta ".repeat(90)
    );
    fs::write(ctx.dir.join("wrap.ts"), &long).unwrap();
    let mut app = ctx.init_background_app();
    if let crate::ui::term::TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = crate::ui::term::TestBuffer::new(44, 16);
    }
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|data| matches!(data, ItemData::HunkLine { diff, file_i, hunk_i, line_range, .. } if diff.hunk_content(*file_i, *hunk_i)[line_range.clone()].starts_with("+const")))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains('…'));
    let selected = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "vw");
    assert!(app.page().wrap_lines);
    assert_eq!(app.page().get_selected_item().id, selected);
    assert!(ctx.redact_buffer().contains('↪'), "{}", ctx.redact_buffer());
    for row in ctx
        .redact_buffer()
        .lines()
        .filter(|row| row.starts_with('↪'))
    {
        assert!(
            row.chars().skip(1).take(6).all(|ch| ch == ' '),
            "Continuation repeated line numbers: {row}"
        );
    }
    app.page_mut().scroll_view_down(14);
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains('↪') && ctx.redact_buffer().contains("alpha"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert_eq!(
        run(&ctx.dir, &["git", "show", ":wrap.ts"]),
        format!("const text = 'before';\n{long}")
    );
    let remaining = run(&ctx.dir, &["git", "diff"]);
    assert!(remaining.contains("-const text = 'before';") && !remaining.contains("+const text"));
}

#[test]
fn file_status_labels_have_distinct_colors_before_and_after_lazy_loading() {
    let mut ctx = TestContext::setup_clone_wide("responsive-status-colors");
    fs::write(ctx.dir.join("delete.txt"), "delete\n").unwrap();
    run(&ctx.dir, &["git", "add", "delete.txt"]);
    run(&ctx.dir, &["git", "commit", "-m", "status colors"]);
    fs::remove_file(ctx.dir.join("delete.txt")).unwrap();
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    fs::write(ctx.dir.join("added.txt"), "added\n").unwrap();
    run(&ctx.dir, &["git", "add", "added.txt"]);
    fs::write(ctx.dir.join("new.txt"), "untracked\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    app.redraw_now(&mut ctx.term).unwrap();
    fn foreground(ctx: &TestContext, label: &str) -> crate::config::style::Color {
        use unicode_width::UnicodeWidthStr;
        let crate::ui::term::TermBackend::Test { buffer, .. } = &ctx.term else {
            unreachable!()
        };
        for row in buffer.cells.chunks(buffer.width as usize) {
            let text = row
                .iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>();
            if let Some(at) = text.find(label) {
                return row[UnicodeWidthStr::width(&text[..at])].fg;
            }
        }
        panic!("Missing {label}: {}", ctx.redact_buffer())
    }

    assert_eq!(foreground(&ctx, "M "), crate::config::style::Color::Yellow);
    assert_eq!(foreground(&ctx, "D "), crate::config::style::Color::Red);
    assert_eq!(foreground(&ctx, "A "), crate::config::style::Color::Green);
    assert_eq!(foreground(&ctx, "? "), crate::config::style::Color::Green);
    for (code, name) in [
        ("M ", "initial-file"),
        ("D ", "delete.txt"),
        ("A ", "added.txt"),
        ("? ", "new.txt"),
    ] {
        let text = ctx.redact_buffer();
        let row = text
            .lines()
            .find(|line| line.contains(name) && line.contains(code))
            .unwrap();
        assert_eq!(
            row.find(name).unwrap() - row.find(code).unwrap(),
            2,
            "Status must occupy one cell plus one separator: {row}"
        );
    }
    assert!(app.page_mut().select_matching(
        |data| matches!(data, ItemData::LazyFile { key, .. } if key.path.ends_with("initial-file"))
    ));
    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|data| matches!(data, ItemData::Delta { diff, .. } if diff.text.contains("initial-file")))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert_eq!(foreground(&ctx, "M "), crate::config::style::Color::Yellow);
}

fn three_block_fixture(name: &str) -> TestContext {
    let ctx = TestContext::setup_clone_wide(name);
    let original = (1..=20)
        .map(|n| format!("line_{n:03}\n"))
        .collect::<String>();
    fs::write(ctx.dir.join("blocks.rs"), &original).unwrap();
    run(&ctx.dir, &["git", "add", "blocks.rs"]);
    run(
        &ctx.dir,
        &["git", "commit", "-m", "three blocks in one hunk"],
    );
    fs::write(
        ctx.dir.join("blocks.rs"),
        original
            .replace("line_005", "changed_005")
            .replace("line_008", "changed_008")
            .replace("line_011", "changed_011"),
    )
    .unwrap();
    ctx
}

fn selected_block_number(app: &Application) -> usize {
    let ItemData::ChangeBlock { block, .. } = &app.page().get_selected_item().data else {
        panic!("expected a selected block")
    };
    block.number
}

#[test]
fn continuous_blocks_have_visible_scope_and_stage_without_parent_fallback() {
    let mut ctx = three_block_fixture("responsive-three-block-stage");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    assert_eq!(selected_block_number(&app), 1);
    send_keys(&mut app, &mut ctx.term, "]]");
    assert_eq!(selected_block_number(&app), 3);
    send_keys(&mut app, &mut ctx.term, "[");
    assert_eq!(selected_block_number(&app), 2);
    let ItemData::ChangeBlock {
        diff,
        file_i,
        block,
    } = &app.page().get_selected_item().data
    else {
        unreachable!()
    };
    assert_eq!(diff.file_diffs[*file_i].hunks.len(), 1);
    assert_eq!((block.total, block.added, block.deleted), (3, 1, 1));
    assert_eq!(block.location(), "new L8–8");
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = ctx.redact_buffer();
    assert!(
        frame.contains("Block 2/3 · new L8–8 · +1 −1 · blocks.rs"),
        "{frame}"
    );
    assert!(
        frame
            .lines()
            .any(|line| line.contains("Block 2/3") && line.contains("Stage block"))
    );
    for (glyph, text) in [
        ("╭", "Block 2/3"),
        ("│", "-line_008"),
        ("╰", "+changed_008"),
    ] {
        assert!(
            frame
                .lines()
                .any(|line| line.contains(glyph) && line.contains(text)),
            "{frame}"
        );
    }
    assert!(
        !frame
            .lines()
            .any(|line| line.contains('│') && line.contains("changed_005"))
    );
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached"]);
    assert!(staged.contains("-line_008") && staged.contains("+changed_008"));
    assert!(!staged.contains("changed_005") && !staged.contains("changed_011"));
    assert_eq!(
        app.page().block_badge().as_deref(),
        Some("Block changed · [ / ]")
    );
    send_keys(&mut app, &mut ctx.term, "<space><space>?zsd");
    assert_eq!(run(&ctx.dir, &["git", "diff", "--cached"]), staged);
    assert!(!app.test_view_model().prompt().state.focused);
    // Explicitly leave the unavailable command scope, then choose the staged block.
    send_keys(&mut app, &mut ctx.term, "<esc>g2]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "?zs");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
}

#[test]
fn full_file_block_discard_confirms_exact_range_and_preserves_neighbours() {
    let mut ctx = three_block_fixture("responsive-three-block-discard");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vdf]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "]");
    assert_eq!(selected_block_number(&app), 2);
    let ItemData::ChangeBlock { diff, file_i, .. } = &app.page().get_selected_item().data else {
        unreachable!()
    };
    assert_eq!(diff.change_blocks(*file_i).len(), 3);
    // A line-local ? z d visibly promotes only its enclosing block.
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::HunkLine { diff, file_i, hunk_i, line_range, .. } if diff.hunk_content(*file_i, *hunk_i)[line_range.clone()].starts_with("+changed_008"))));
    ctx.update(&mut app, crate::tests::helpers::keys("?zd<esc>"));
    assert_eq!(selected_block_number(&app), 2);
    assert!(ctx.redact_buffer().contains("Block 2/3"));
    assert!(
        fs::read_to_string(ctx.dir.join("blocks.rs"))
            .unwrap()
            .contains("changed_008")
    );
    ctx.update(&mut app, crate::tests::helpers::keys("?zdy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let text = fs::read_to_string(ctx.dir.join("blocks.rs")).unwrap();
    assert!(
        text.contains("changed_005") && text.contains("line_008") && text.contains("changed_011")
    );
    assert!(!text.contains("changed_008"));
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
}

#[test]
fn wrapped_selected_block_closes_on_final_visual_row() {
    let mut ctx = three_block_fixture("responsive-block-wrap-gutter");
    let text = fs::read_to_string(ctx.dir.join("blocks.rs"))
        .unwrap()
        .replace(
            "changed_008",
            &format!("{} end_of_block", "long text ".repeat(25)),
        );
    fs::write(ctx.dir.join("blocks.rs"), text).unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "]vw");
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = ctx.redact_buffer();
    assert!(
        frame
            .lines()
            .any(|line| line.starts_with('╰') && line.contains("end_of_block")),
        "{frame}"
    );
    assert!(
        !frame
            .lines()
            .any(|line| line.starts_with('╰') && !line.contains("end_of_block")),
        "{frame}"
    );
}

#[test]
fn deletion_blocks_use_old_ranges_and_keep_no_newline_markers() {
    let text = "diff --git a/test.txt b/test.txt\nindex 1234567..abcdef0 100644\n--- a/test.txt\n+++ b/test.txt\n@@ -1,5 +1,4 @@\n first\n-removed\n middle\n keep\n-old tail\n\\ No newline at end of file\n+new tail\n\\ No newline at end of file\n".to_string();
    let diff = crate::repository::diff::SourceDiff {
        snapshot: None,
        file_diffs: crate::repository::diff::patch::Parser::new(&text)
            .parse_diff()
            .unwrap(),
        text,
        canonical: None,
        diff_type: crate::repository::diff::DiffType::WorkdirToIndex,
        commit: None,
    };
    let blocks = diff.change_blocks(0);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].location(), "old L2–2");
    assert_eq!((blocks[0].added, blocks[0].deleted), (0, 1));
    assert_eq!(blocks[1].location(), "new L4–4");
    assert_eq!(
        (blocks[1].added, blocks[1].deleted, blocks[1].lines.len()),
        (1, 1, 4)
    );
    let patch = diff.format_line_patch(
        0,
        0,
        blocks[1].lines.clone(),
        crate::repository::diff::PatchMode::Normal,
    );
    assert!(
        patch.contains("-old tail\n\\ No newline") && patch.contains("+new tail\n\\ No newline")
    );
    assert!(!patch.contains("-removed"));
}

#[test]
fn tsx_diff_keeps_syntax_colors_on_both_change_backgrounds() {
    use crate::config::style::Color;
    let mut ctx = TestContext::setup_clone_wide("responsive-tsx-syntax");
    let old = "const count: number = 2;\nconst view = <button title=\"old\">{count}</button>;\nexpect(count).toEqual([2, 2]);\n";
    let new = old
        .replace("= 2;", "= 3;")
        .replace("\"old\"", "\"new\"")
        .replace("[2, 2]", "[3, 3]");
    fs::write(ctx.dir.join("view.test.tsx"), old).unwrap();
    run(&ctx.dir, &["git", "add", "view.test.tsx"]);
    run(&ctx.dir, &["git", "commit", "-m", "tsx fixture"]);
    fs::write(ctx.dir.join("view.test.tsx"), new).unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(
        &mut app,
        &mut ctx.term,
        |app| matches!(&app.page().get_selected_item().data, ItemData::ChangeBlock { diff, .. } if diff.syntax.prepared().is_some_and(|h| !h.is_empty())),
    );
    for split in [false, true] {
        if split {
            send_keys(&mut app, &mut ctx.term, "vds");
        }
        app.redraw_now(&mut ctx.term).unwrap();
        let frame = app.test_frame().previous_frame().as_ref().unwrap();
        for (line_text, tokens) in [
            (
                "= 2;",
                vec![("const", Color::Magenta), ("2", Color::LightYellow)],
            ),
            (
                "= 3;",
                vec![("const", Color::Magenta), ("3", Color::LightYellow)],
            ),
            (
                "title=\"old\"",
                vec![
                    ("button", Color::LightBlue),
                    ("title", Color::Yellow),
                    ("old", Color::Yellow),
                ],
            ),
            (
                "title=\"new\"",
                vec![
                    ("button", Color::LightBlue),
                    ("title", Color::Yellow),
                    ("new", Color::Yellow),
                ],
            ),
            (
                "[2, 2]",
                vec![("toEqual", Color::LightBlue), ("2", Color::LightYellow)],
            ),
            (
                "[3, 3]",
                vec![("toEqual", Color::LightBlue), ("3", Color::LightYellow)],
            ),
        ] {
            let (row, text) = frame
                .cells
                .chunks(frame.width as usize)
                .find_map(|row| {
                    let text = row
                        .iter()
                        .map(|cell| cell.symbol.as_str())
                        .collect::<String>();
                    text.contains(line_text).then_some((row, text))
                })
                .unwrap_or_else(|| panic!("Missing {line_text}: {}", ctx.redact_buffer()));
            for (token, color) in tokens {
                let start_column = if split {
                    let match_column = unicode_width::UnicodeWidthStr::width(
                        &text[..text.find(line_text).unwrap()],
                    );
                    if match_column > frame.width as usize / 2 {
                        frame.width as usize / 2 + 7
                    } else {
                        7
                    }
                } else {
                    // Unified now has an Old/New gutter; numeric tokens must
                    // be located in source code, not in source coordinates.
                    text.find('│').map_or(0, |at| {
                        unicode_width::UnicodeWidthStr::width(&text[..at]) + 2
                    })
                };
                let start_byte = text
                    .char_indices()
                    .find(|(at, _)| {
                        unicode_width::UnicodeWidthStr::width(&text[..*at]) >= start_column
                    })
                    .unwrap()
                    .0;
                let token_byte = start_byte + text[start_byte..].find(token).unwrap();
                let column = unicode_width::UnicodeWidthStr::width(&text[..token_byte]);
                let cell = &row[column];
                assert_eq!(cell.fg, color, "{line_text}: {token}");
                assert_ne!(cell.bg, Color::Reset, "{line_text}: change background lost");
            }
        }
    }
}

#[test]
fn review_layout_defaults_to_unified_and_pairs_replacements_with_line_numbers() {
    let mut ctx = three_block_fixture("responsive-split-layout");
    let mut app = ctx.init_background_app();
    assert!(!app.page().side_by_side);
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        ) && app.page().status_label() == "Ready"
    });
    let block = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "vds");
    assert!(app.page().side_by_side);
    assert_eq!(app.page().get_selected_item().id, block);
    let frame = ctx.redact_buffer();
    let row = frame.lines().find(|row| row.contains("-line_005")).unwrap();
    assert!(row.contains("+changed_005"), "{frame}");
    assert!(
        row.contains("    5 -line_005") && row.contains("    5 +changed_005"),
        "{row}"
    );
    assert!(frame.contains("Side-by-side"));
    send_keys(&mut app, &mut ctx.term, "]]");
    assert_eq!(selected_block_number(&app), 3);
    send_keys(&mut app, &mut ctx.term, "[vdu");
    assert!(!app.page().side_by_side);
    assert_eq!(selected_block_number(&app), 2);
    assert!(
        !ctx.redact_buffer()
            .lines()
            .any(|row| row.contains("-line_008") && row.contains("+changed_008"))
    );
    send_keys(&mut app, &mut ctx.term, "vds<left><left>");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::Hunk { .. }
    ));
    send_keys(&mut app, &mut ctx.term, "<right>vdu");
    assert!(!app.page().side_by_side);
}

#[test]
fn split_mouse_and_keyboard_choose_original_side_and_line_stage_does_not_widen() {
    let mut ctx = three_block_fixture("responsive-split-line-stage");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "vds");
    let frame = app.test_frame().previous_frame().as_ref().unwrap();
    let (y, x) = frame
        .cells
        .chunks(frame.width as usize)
        .enumerate()
        .find_map(|(y, row)| {
            let text = row
                .iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>();
            text.find("-line_005")
                .map(|at| (y, unicode_width::UnicodeWidthStr::width(&text[..at])))
        })
        .unwrap();
    app.update(&mut ctx.term, Some(click(x as u16, y as u16)))
        .unwrap();
    let source_text = |app: &Application| {
        let ItemData::HunkLine {
            diff,
            file_i,
            hunk_i,
            line_range,
            ..
        } = &app.page().get_selected_item().data
        else {
            panic!("expected source line")
        };
        diff.hunk_content(*file_i, *hunk_i)[line_range.clone()].to_string()
    };
    assert!(source_text(&app).starts_with("-line_005"));
    assert!(app.page().review_layout_label().ends_with("Old"));
    send_keys(&mut app, &mut ctx.term, "vduvds");
    assert!(source_text(&app).starts_with("-line_005"));
    send_keys(&mut app, &mut ctx.term, "vd<right>");
    assert!(source_text(&app).starts_with("+changed_005"));
    assert!(app.page().review_layout_label().ends_with("New"));
    let line = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "vduvds");
    assert_eq!(app.page().get_selected_item().id, line);
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached"]);
    assert!(staged.contains("+changed_005") && !staged.contains("-line_005"));
    assert!(!staged.contains("changed_008") && !staged.contains("changed_011"));
    send_keys(&mut app, &mut ctx.term, "<space><space>");
    assert_eq!(run(&ctx.dir, &["git", "diff", "--cached"]), staged);
}

#[test]
fn split_full_file_block_actions_and_search_keep_canonical_scope() {
    let mut ctx = three_block_fixture("responsive-split-full-block");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vdfvds]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "]");
    assert_eq!(selected_block_number(&app), 2);
    ctx.update(
        &mut app,
        crate::tests::helpers::keys("/changed_008<enter><esc>"),
    );
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::HunkLine { .. }
    ));
    assert!(app.page().review_layout_label().ends_with("New"));
    send_keys(&mut app, &mut ctx.term, "?zs");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached"]);
    assert!(staged.contains("-line_008") && staged.contains("+changed_008"));
    assert!(!staged.contains("changed_005") && !staged.contains("changed_011"));
    send_keys(&mut app, &mut ctx.term, "g2vdf]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    send_keys(&mut app, &mut ctx.term, "?zs");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    ctx.update(&mut app, crate::tests::helpers::keys("?zd<esc>"));
    assert!(
        fs::read_to_string(ctx.dir.join("blocks.rs"))
            .unwrap()
            .contains("changed_005")
    );
    ctx.update(&mut app, crate::tests::helpers::keys("?zdy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let worktree = fs::read_to_string(ctx.dir.join("blocks.rs")).unwrap();
    assert!(
        !worktree.contains("changed_005")
            && worktree.contains("changed_008")
            && worktree.contains("changed_011")
    );
}

#[test]
fn split_wrap_and_hidden_text_search_keep_whole_source_line_operations() {
    let mut ctx = three_block_fixture("responsive-split-wrap");
    let long = format!("{} tail_marker", "中文 alpha ".repeat(35));
    let text = fs::read_to_string(ctx.dir.join("blocks.rs"))
        .unwrap()
        .replace("changed_005", &long);
    fs::write(ctx.dir.join("blocks.rs"), text).unwrap();
    let mut app = ctx.init_background_app();
    if let crate::ui::term::TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = crate::ui::term::TestBuffer::new(44, 14);
    }
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vds]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    assert!(ctx.redact_buffer().contains('…'));
    ctx.update(
        &mut app,
        crate::tests::helpers::keys("/tail_marker<enter><esc>"),
    );
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::HunkLine { .. }
    ));
    assert!(app.page().review_layout_label().ends_with("New"));
    send_keys(&mut app, &mut ctx.term, "vw");
    assert!(app.page().wrap_lines);
    app.page_mut().scroll_view_down(10);
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = app.test_frame().previous_frame().as_ref().unwrap();
    assert!(ctx.redact_buffer().contains("alpha"));
    let source_rows: Vec<_> = app
        .page()
        .viewport_rows()
        .filter(|&(index, _)| matches!(app.page().document()[index].data, ItemData::SplitLine(_)))
        .collect();
    assert!(!source_rows.is_empty());
    for (position, &(_, start)) in source_rows.iter().enumerate() {
        let end = source_rows
            .get(position + 1)
            .map_or(9, |&(_, row)| row)
            .min(9);
        for row in start..end {
            assert_eq!(
                frame.cells[row * frame.width as usize + 22].symbol,
                "│",
                "{}",
                ctx.redact_buffer()
            );
        }
    }
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let index = run(&ctx.dir, &["git", "show", ":blocks.rs"]);
    assert!(index.contains(&long) && index.contains("line_005"));
    assert!(!index.contains("changed_008") && !index.contains("changed_011"));
}

#[test]
fn split_unequal_replacements_leave_empty_cells_and_refresh_preserves_selection() {
    let mut ctx = three_block_fixture("responsive-split-unequal");
    let text = fs::read_to_string(ctx.dir.join("blocks.rs"))
        .unwrap()
        .replace("changed_005", "changed_005\nextra_added");
    fs::write(ctx.dir.join("blocks.rs"), text).unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vds]");
    settle(
        &mut app,
        &mut ctx.term,
        |app| matches!(&app.page().get_selected_item().data, ItemData::ChangeBlock { diff, .. } if diff.syntax.prepared().is_some_and(|h| !h.is_empty())),
    );
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::HunkLine { diff, file_i, hunk_i, line_range, .. } if diff.hunk_content(*file_i, *hunk_i)[line_range.clone()].starts_with("+extra_added"))));
    app.redraw_now(&mut ctx.term).unwrap();
    let selected = app.page().get_selected_item().id;
    assert!(app.page().review_layout_label().ends_with("New"));
    send_keys(&mut app, &mut ctx.term, "vd<left>");
    assert_eq!(app.page().get_selected_item().id, selected);
    let row = ctx
        .redact_buffer()
        .lines()
        .find(|line| line.contains("extra_added"))
        .unwrap()
        .to_string();
    assert!(
        row.chars()
            .take(60)
            .all(|ch| ch.is_whitespace() || ch == '│'),
        "{row}"
    );
    app.update_pages(false).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(app.page().get_selected_item().id, selected);
    assert!(app.page().side_by_side);
    send_keys(&mut app, &mut ctx.term, "vdu");
    assert_eq!(app.page().get_selected_item().id, selected);
}

#[test]
fn split_layout_switch_keeps_the_exact_occurrence_of_repeated_lines() {
    let mut ctx = three_block_fixture("responsive-split-repeated");
    let text = fs::read_to_string(ctx.dir.join("blocks.rs"))
        .unwrap()
        .replace("changed_005", "same")
        .replace("changed_008", "same")
        .replace("changed_011", "same");
    fs::write(ctx.dir.join("blocks.rs"), text).unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(
        &mut app,
        &mut ctx.term,
        |app| matches!(&app.page().get_selected_item().data, ItemData::ChangeBlock { diff, .. } if diff.syntax.prepared().is_some_and(|h| !h.is_empty())),
    );
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::HunkLine { diff, file_i, hunk_i, line_i, line_range, .. } if *line_i > 10 && diff.hunk_content(*file_i, *hunk_i)[line_range.clone()].starts_with("+same"))));
    let ItemData::HunkLine {
        line_i: original, ..
    } = app.page().get_selected_item().data
    else {
        unreachable!()
    };
    for _ in 0..2 {
        send_keys(&mut app, &mut ctx.term, "vdsvdu");
        let ItemData::HunkLine { line_i, .. } = app.page().get_selected_item().data else {
            unreachable!()
        };
        assert_eq!(line_i, original);
    }
}

#[test]
fn discard_escape_and_ctrl_c_release_confirmation_before_following_keys() {
    for (name, cancel) in [("escape", "<esc>"), ("ctrl-c", "<ctrl+c>")] {
        let mut ctx = three_block_fixture(&format!("review-safe-cancel-{name}"));
        let mut app = ctx.init_background_app();
        settle(&mut app, &mut ctx.term, |app| {
            app.page().status_label() == "Ready"
        });
        send_keys(&mut app, &mut ctx.term, "g1]");
        settle(&mut app, &mut ctx.term, |app| {
            matches!(
                app.page().get_selected_item().data,
                ItemData::ChangeBlock { .. }
            )
        });
        let before = fs::read(ctx.dir.join("blocks.rs")).unwrap();
        ctx.update(
            &mut app,
            crate::tests::helpers::keys(&format!("?zd{cancel}y")),
        );
        assert!(!app.test_view_model().prompt().state.focused);
        assert!(!app.test_view_model().command_running());
        assert_eq!(
            fs::read(ctx.dir.join("blocks.rs")).unwrap(),
            before,
            "{name} did not cancel"
        );
    }
}

#[test]
fn unified_disappearing_line_requires_reselection_before_repeated_space() {
    let mut ctx = three_block_fixture("review-unified-line-gap");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|data| matches!(data,ItemData::HunkLine {diff,file_i,hunk_i,line_range,..} if diff.hunk_content(*file_i,*hunk_i)[line_range.clone()].starts_with("+changed_005")))
    });
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(
        app.page()
            .block_badge()
            .unwrap()
            .starts_with("Line changed")
    );
    let first = run(&ctx.dir, &["git", "diff", "--cached"]);
    assert!(first.contains("+changed_005") && !first.contains("-line_005"));
    send_keys(&mut app, &mut ctx.term, "<space><space>?zsd");
    assert_eq!(run(&ctx.dir, &["git", "diff", "--cached"]), first);
    assert!(!app.test_view_model().prompt().state.focused);
}

#[test]
fn stale_patch_cannot_relocate_to_another_identical_context() {
    let mut ctx = TestContext::setup_clone_wide("review-stale-relocation");
    let original =
        "header\ncontext_a\ncontext_b\ncontext_c\nold\ncontext_d\ncontext_e\ncontext_f\n".repeat(2);
    fs::write(ctx.dir.join("repeat.txt"), &original).unwrap();
    run(&ctx.dir, &["git", "add", "repeat.txt"]);
    run(&ctx.dir, &["git", "commit", "-m", "repeated contexts"]);
    fs::write(
        ctx.dir.join("repeat.txt"),
        original.replacen("old", "new", 1),
    )
    .unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    let at = original.rfind("old").unwrap();
    let external = format!("{}new{}", &original[..at], &original[at + 3..]);
    fs::write(ctx.dir.join("repeat.txt"), &external).unwrap();
    ctx.update(&mut app, crate::tests::helpers::keys("?zdy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert_eq!(
        fs::read_to_string(ctx.dir.join("repeat.txt")).unwrap(),
        external
    );
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    // An explicit refresh and new selection make the valid current block usable.
    send_keys(&mut app, &mut ctx.term, "g1gr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    ctx.update(&mut app, crate::tests::helpers::keys("?zdy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert_eq!(
        fs::read_to_string(ctx.dir.join("repeat.txt")).unwrap(),
        original
    );
}

#[test]
fn complete_command_mode_remap_controls_panels_help_and_workflow_return() {
    let mut ctx = three_block_fixture("review-remapped-modes");
    let defaults = crate::config::background_test_bindings(&ctx.config().bindings);
    let mut menus = std::collections::BTreeMap::<
        crate::ops::command::Menu,
        std::collections::BTreeMap<Op, Vec<String>>,
    >::new();
    // Only Root is needed here; workflow Branch bindings retain their defaults.
    let mut root = std::collections::BTreeMap::<Op, Vec<String>>::new();
    for binding in defaults.list(&crate::ops::command::Menu::Root) {
        let mut raw = binding.raw.clone();
        let replacement = match raw.split('+').next() {
            Some("?") => Some("~"),
            Some("v") => Some("o"),
            Some("g") => Some("i"),
            Some("h") => Some("`"),
            _ => None,
        };
        if let Some(replacement) = replacement {
            raw.replace_range(..1, replacement);
        }
        root.entry(binding.op.clone()).or_default().push(raw);
    }
    menus.insert(crate::ops::command::Menu::Root, root);
    ctx.config().bindings = crate::ops::command::bindings::Bindings::try_from(menus).unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "i1ot");
    assert!(app.page().current_tree());
    send_keys(&mut app, &mut ctx.term, "~b");
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().menu,
        crate::ops::command::Menu::Branch
    );
    send_keys(&mut app, &mut ctx.term, "<backspace>");
    assert_eq!(
        *app.test_view_model().pending_keys(),
        vec![(KeyModifiers::NONE, crossterm::event::KeyCode::Char('~'))]
    );
    send_keys(&mut app, &mut ctx.term, "<esc>`");
    assert!(app.test_view_model().help_open());
    send_keys(&mut app, &mut ctx.term, "~");
    assert!(!app.test_view_model().help_open());
    assert_eq!(
        *app.test_view_model().pending_keys(),
        vec![(KeyModifiers::NONE, crossterm::event::KeyCode::Char('~'))]
    );
}

#[test]
fn backend_and_footer_switches_do_not_select_legacy_presentation() {
    let mut ctx = three_block_fixture("review-independent-ui-config");
    let path = ctx.dir.join(".git/review-config.toml");
    fs::write(&path,"[general]\nbackground_loading = false\nstatus_bar = false\nrefresh_on_file_change.enabled = false\n").unwrap();
    let config = std::sync::Arc::new(crate::config::init_config(Some(path)).unwrap());
    assert!(!config.general.legacy_ui);
    let repo = std::rc::Rc::new(git2::Repository::open(&ctx.dir).unwrap());
    let mut app =
        Application::new(repo, ctx.size, &crate::cli::Args::default(), config, true).unwrap();
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(app.page().content.status().is_none());
    assert!(ctx.redact_buffer().contains('▾'));
    send_keys(&mut app, &mut ctx.term, "h");
    assert!(app.test_view_model().help_open());
    send_keys(&mut app, &mut ctx.term, "<esc>g1]");
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::ChangeBlock { .. }
    ));
    send_keys(&mut app, &mut ctx.term, "vds");
    assert!(app.page().side_by_side);
    // Synchronous live sources are re-read by the command worker before writes.
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running()
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).contains("changed_005"));
}

#[test]
fn unified_line_numbers_map_source_coordinates_across_hunks_and_eof_markers() {
    let text = "diff --git a/test.txt b/test.txt\nindex 1234567..abcdef0 100644\n--- a/test.txt\n+++ b/test.txt\n@@ -9,3 +100,4 @@\n context\n-removed\n+added\n+extra\n tail\n\\ No newline at end of file\n@@ -999 +1000 @@\n-last\n+replacement\n".to_string();
    let diff = std::rc::Rc::new(crate::view_model::document::diff::DiffPresentation::from(
        crate::repository::diff::SourceDiff {
            snapshot: None,
            file_diffs: crate::repository::diff::patch::Parser::new(&text)
                .parse_diff()
                .unwrap(),
            text,
            canonical: None,
            diff_type: crate::repository::diff::DiffType::WorkdirToIndex,
            commit: None,
        },
    ));
    let rows = crate::view_model::document::create_diff_items(&diff, 0, 0, false, None, true)
        .filter_map(|item| match item.data {
            ItemData::HunkLine { numbers, .. } => Some((numbers.old, numbers.new, numbers.width)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows,
        vec![
            (Some(9), Some(100), 4),
            (Some(10), None, 4),
            (None, Some(101), 4),
            (None, Some(102), 4),
            (Some(11), Some(103), 4),
            (None, None, 4),
            (Some(999), None, 4),
            (None, Some(1000), 4),
        ]
    );
}

#[test]
fn unified_line_numbers_toggle_and_click_preserve_line_stage_scope() {
    let mut ctx = three_block_fixture("responsive-unified-numbers");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1]");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(
            app.page().get_selected_item().data,
            ItemData::ChangeBlock { .. }
        )
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = ctx.redact_buffer();
    assert!(frame.contains(" 5    │ -line_005"), "{frame}");
    assert!(frame.contains("    5 │ +changed_005"), "{frame}");
    assert!(frame.contains(" 6  6 │  line_006"), "{frame}");
    // Tree depth differs for context and changed rows. Both projections and
    // wrapping modes must still keep source columns at the same position.
    for keys in ["vt", "vw", "vwvl"] {
        send_keys(&mut app, &mut ctx.term, keys);
        let frame = ctx.redact_buffer();
        let columns = ["-line_005", "+changed_005", "line_006"].map(|code| {
            let row = frame.lines().find(|row| row.contains(code)).unwrap();
            unicode_width::UnicodeWidthStr::width(&row[..row.rfind('│').unwrap()])
        });
        // Also reject a uniformly aligned but deeply indented gutter.
        // One cursor column + two 2-digit fields + two spaces precede │.
        assert_eq!(
            columns, [7; 3],
            "Misaligned source gutter after {keys}: {frame}"
        );
    }
    let selected = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "vdn");
    assert!(!app.page().line_numbers);
    assert!(!ctx.redact_buffer().contains("│ +changed_005"));
    assert_eq!(app.page().get_selected_item().id, selected);
    send_keys(&mut app, &mut ctx.term, "vdn");
    assert!(app.page().line_numbers);
    let frame = ctx.redact_buffer();
    let (y, row) = frame
        .lines()
        .enumerate()
        .find(|(_, row)| row.contains("+changed_005"))
        .unwrap();
    let x = row.find('5').unwrap() as u16;
    app.update(&mut ctx.term, Some(click(x, y as u16))).unwrap();
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::HunkLine { numbers, .. } if numbers.old.is_none() && numbers.new == Some(5))
    );
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached"]);
    assert!(staged.contains("+changed_005"), "{staged}");
    assert!(
        !staged.contains("-line_005") && !staged.contains("changed_008"),
        "{staged}"
    );
}

#[test]
fn untracked_tree_synthesizes_tracked_ancestors_and_preserves_file_selection() {
    let mut ctx = TestContext::setup_clone_wide("responsive-untracked-tree");
    fs::create_dir_all(ctx.dir.join("src/ops")).unwrap();
    fs::write(ctx.dir.join("src/ops/tracked.rs"), "tracked\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "tracked ancestors"]);
    for path in ["src/file.rs", "src/ops/x.rs", "root.rs"] {
        fs::write(ctx.dir.join(path), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.ends_with("x.rs")))
    );
    let selected = app.page().get_selected_item().id;
    app.handle_op(Op::TreeMode, &mut ctx.term).unwrap();
    let projected = app.page().content.status().unwrap().items();
    let rows: Vec<_> = projected
        .iter()
        .filter_map(|i| match &i.data {
            ItemData::UntrackedDirectory { path, .. } | ItemData::Untracked(path) => {
                Some((path.to_string_lossy().to_string(), i.depth))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("root.rs".into(), 1),
            ("src".into(), 1),
            ("src/file.rs".into(), 2),
            ("src/ops".into(), 2),
            ("src/ops/x.rs".into(), 3)
        ]
    );
    assert_eq!(app.page().get_selected_item().id, selected);
    app.redraw_now(&mut ctx.term).unwrap();
    let text = ctx.redact_buffer();
    assert!(text.contains("x.rs"));
    assert!(!text.contains("src/ops/x.rs"), "{text}");
    app.handle_op(Op::ListMode, &mut ctx.term).unwrap();
    assert_eq!(app.page().get_selected_item().id, selected);
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains("src/ops/x.rs"));
    assert!(
        app.page()
            .content
            .status()
            .unwrap()
            .items()
            .iter()
            .filter(|i| matches!(i.data, ItemData::Untracked(_)))
            .all(|i| i.depth == 1)
    );
}

#[test]
fn untracked_tree_enumerates_unknown_descendants_lazily_and_nests_them() {
    let mut ctx = TestContext::setup_clone_wide("responsive-untracked-tree-lazy");
    fs::create_dir_all(ctx.dir.join("new-dir/nested/deeper")).unwrap();
    fs::write(ctx.dir.join("new-dir/nested/deeper/file.rs"), "new\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.starts_with("new-dir")))
    );
    app.handle_op(Op::TreeMode, &mut ctx.term).unwrap();
    assert!(
        !app.page()
            .content
            .status()
            .unwrap()
            .items()
            .iter()
            .any(|i| matches!(&i.data, ItemData::Untracked(p) if p.ends_with("file.rs")))
    );
    app.handle_op(Op::ToggleSection, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.ends_with("file.rs")))
    });
    assert_eq!(app.page().get_selected_item().depth, 4);
    let bg = app.page().content.status().unwrap();
    let rows = bg.items();
    let nested = rows.iter().find(|i| matches!(&i.data, ItemData::UntrackedDirectory { path, .. } if path.ends_with("nested"))).unwrap().data.clone();
    assert!(bg.target_current(&nested));
    app.page_mut()
        .content
        .status_mut()
        .unwrap()
        .refresh_group(crate::view_model::document::hash("unstaged_changes"));
    assert!(app.page().content.status().unwrap().target_current(&nested));
    app.page_mut()
        .content
        .status_mut()
        .unwrap()
        .refresh_group(crate::view_model::document::hash("untracked"));
    assert!(!app.page().content.status().unwrap().target_current(&nested));
}

#[test]
fn untracked_tree_directory_actions_preserve_tracked_and_outside_paths() {
    let mut ctx = TestContext::setup_clone_wide("responsive-untracked-tree-actions");
    fs::create_dir_all(ctx.dir.join("src/ops")).unwrap();
    fs::write(ctx.dir.join("src/ops/tracked"), "before\n").unwrap();
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "tracked sibling"]);
    fs::write(ctx.dir.join("src/ops/new"), "new\n").unwrap();
    fs::write(ctx.dir.join("outside"), "keep\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vt");
    assert!(app.page_mut().select_matching(
        |i| matches!(i, ItemData::UntrackedDirectory { path, .. } if path.ends_with("src"))
    ));
    let hints = contextual_hints(app.test_view_model());
    assert!(hints.iter().any(|h| h.title == "Add"));
    assert!(hints.iter().any(|h| h.title == "Delete"));
    app.handle_op(Op::Stage, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert_eq!(
        run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]),
        "src/ops/new\n"
    );
    run(&ctx.dir, &["git", "reset", "--quiet"]);
    send_keys(&mut app, &mut ctx.term, "g1");
    app.handle_op(Op::Refresh, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(
        |i| matches!(i, ItemData::UntrackedDirectory { path, .. } if path.ends_with("src"))
    ));
    ctx.update(&mut app, crate::tests::helpers::keys("dy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(!ctx.dir.join("src/ops/new").exists());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("src/ops/tracked")).unwrap(),
        "before\n"
    );
    assert!(ctx.dir.join("outside").exists());
}

#[test]
fn untracked_tree_delete_rejects_oversized_scope_before_confirmation_or_write() {
    let mut ctx = TestContext::setup_clone_wide("responsive-untracked-tree-delete-limit");
    fs::write(ctx.dir.join("keep"), "keep\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let target = ItemData::UntrackedDirectory {
        path: "scope".into(),
        paths: std::rc::Rc::new(
            (0..400)
                .map(|i| format!("scope/{i}-{}", "long".repeat(15)).into())
                .collect(),
        ),
    };
    let action = Op::Discard.implementation().get_action(&target).unwrap();
    // The test terminal has no confirmation events: rejection must come first.
    let error = app
        .execute_action(action, &mut ctx.term, &crate::ops::ActionContext::default())
        .unwrap_err();
    assert!(
        matches!(error, crate::error::Error::MutationRejected(message) if message.contains("smaller directory") && message.contains("No files were deleted"))
    );
    assert!(!app.test_view_model().command_running());
    assert_eq!(fs::read_to_string(ctx.dir.join("keep")).unwrap(), "keep\n");
}

#[test]
fn untracked_files_preview_inline_and_space_adds_only_the_selected_file() {
    let mut ctx = TestContext::setup_clone_wide("untracked-inline-preview");
    fs::write(
        ctx.dir.join("new.rs"),
        "fn greet() {\n    let answer = 42;\n}",
    )
    .unwrap();
    fs::write(ctx.dir.join("other.txt"), "keep untracked\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|d| matches!(d,ItemData::Untracked(p) if p.to_str()==Some("new.rs")))
    );
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(
        ctx.redact_buffer().contains("Space Add"),
        "{}",
        ctx.redact_buffer()
    );
    assert!(ctx.redact_buffer().contains("Preview"));
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<enter>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|d| matches!(d, ItemData::UntrackedLine { line_i: 2, .. }))
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = ctx.redact_buffer();
    assert!(
        frame.contains("fn greet()")
            && frame.contains("let answer = 42;")
            && frame.contains("3 │ }"),
        "{frame}"
    );
    let ItemData::UntrackedLine { preview, .. } = &app.page().get_selected_item().data else {
        unreachable!()
    };
    assert!(preview.highlights.is_some());
    assert!(frame.contains("Add file"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]);
    assert_eq!(staged.trim(), "new.rs");
    assert_eq!(
        run(&ctx.dir, &["git", "show", ":new.rs"]),
        "fn greet() {\n    let answer = 42;\n}"
    );
    assert!(ctx.dir.join("other.txt").exists());
}

#[test]
fn untracked_preview_is_lazy_and_binary_errors_leave_add_available() {
    let mut ctx = TestContext::setup_clone("untracked-binary-preview");
    fs::write(ctx.dir.join("binary.bin"), b"binary\0data").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(!ctx.redact_buffer().contains("Binary file;"));
    assert!(
        app.page_mut().select_matching(
            |d| matches!(d,ItemData::Untracked(p) if p.to_str()==Some("binary.bin"))
        )
    );
    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(
        ctx.redact_buffer().contains("Binary file;"),
        "{}",
        ctx.redact_buffer()
    );
    assert!(ctx.redact_buffer().contains("Space Add"));
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]).contains("binary.bin"));
}

#[test]
fn untracked_preview_add_rejects_content_changed_after_review() {
    let mut ctx = TestContext::setup_clone("untracked-preview-source-guard");
    fs::write(ctx.dir.join("new.rs"), "fn before() {}\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|d| matches!(d,ItemData::Untracked(p) if p.to_str()==Some("new.rs")))
    );
    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|d| matches!(d, ItemData::UntrackedLine { .. }))
    });
    fs::write(ctx.dir.join("new.rs"), "fn after() {}\n").unwrap();
    send_keys(&mut app, &mut ctx.term, "<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("new.rs")).unwrap(),
        "fn after() {}\n"
    );
}

#[test]
fn untracked_preview_handles_empty_encoding_limits_and_links_without_following_targets() {
    let ctx = TestContext::setup_clone("untracked-preview-read-policies");
    let context = crate::repository::RepositoryContext::open(&ctx.dir).unwrap();
    std::fs::write(ctx.dir.join("empty"), b"").unwrap();
    std::fs::write(ctx.dir.join("invalid"), [0xff, 0xfe]).unwrap();
    std::fs::write(ctx.dir.join("large"), vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    assert!(
        context
            .diff()
            .untracked_preview(std::path::Path::new("empty"), &cancel)
            .unwrap()
            .text
            .is_empty()
    );
    assert!(
        context
            .diff()
            .untracked_preview(std::path::Path::new("invalid"), &cancel)
            .unwrap_err()
            .contains("UTF-8")
    );
    assert!(
        context
            .diff()
            .untracked_preview(std::path::Path::new("large"), &cancel)
            .unwrap_err()
            .contains("budget")
    );
    assert!(
        context
            .diff()
            .untracked_preview(std::path::Path::new("../outside"), &cancel)
            .is_err()
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("missing-target", ctx.dir.join("link")).unwrap();
        let link = context
            .diff()
            .untracked_preview(std::path::Path::new("link"), &cancel)
            .unwrap();
        assert_eq!(link.text, "Symlink → missing-target");
    }
}

#[test]
fn merged_changes_bulk_discard_preserves_index_and_stage_uses_captured_paths() {
    let mut ctx = TestContext::setup_clone_wide("merged-changes-bulk-actions");
    fs::write(ctx.dir.join("initial-file"), "staged version\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    fs::write(ctx.dir.join("initial-file"), "worktree version\n").unwrap();
    fs::write(ctx.dir.join("new-file"), "new\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        ctx.redact_buffer()
            .lines()
            .any(|line| line.contains("? ") && line.contains("new-file"))
    );
    send_keys(&mut app, &mut ctx.term, "g1");
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::AllChanges(paths) if paths.tracked.len() == 1 && paths.untracked.len() == 1)
    );
    ctx.update(&mut app, crate::tests::helpers::keys("dy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert_eq!(
        fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
        "staged version\n"
    );
    assert_eq!(
        run(&ctx.dir, &["git", "show", ":initial-file"]),
        "staged version\n"
    );
    assert!(!ctx.dir.join("new-file").exists());
    fs::write(ctx.dir.join("initial-file"), "next worktree\n").unwrap();
    fs::write(ctx.dir.join("new-file"), "new again\n").unwrap();
    send_keys(&mut app, &mut ctx.term, "g1gr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1");
    // Capture first, then introduce an unrelated path: bulk Stage must not use git add .
    let action = Op::Stage
        .implementation()
        .get_action(&app.page().get_selected_item().data)
        .unwrap();
    fs::write(ctx.dir.join("not-selected"), "keep untracked\n").unwrap();
    app.execute_action(action, &mut ctx.term, &crate::ops::ActionContext::default())
        .unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    let staged = run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]);
    assert!(staged.contains("initial-file") && staged.contains("new-file"));
    assert!(!staged.contains("not-selected"));
    assert_eq!(
        run(&ctx.dir, &["git", "show", ":initial-file"]),
        "next worktree\n"
    );
}

#[test]
fn status_inline_graph_routes_merges_pages_and_retains_selection_during_refresh() {
    let mut ctx = TestContext::setup_clone_wide("status-inline-graph");
    run(&ctx.dir, &["git", "checkout", "-b", "side"]);
    crate::tests::helpers::commit(&ctx.dir, "side-file", "side\n");
    run(&ctx.dir, &["git", "checkout", "main"]);
    crate::tests::helpers::commit(&ctx.dir, "main-file", "main\n");
    run(
        &ctx.dir,
        &["git", "merge", "--no-ff", "-m", "merge side", "side"],
    );
    ctx.config().general.recent_commits_limit = 1;
    let mut app = ctx.init_background_app();
    assert!(ctx.redact_buffer().contains("#4 Graph (loading...)"));
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let rows = app.page().content.status().unwrap().items();
    let graphs: Vec<_> = rows
        .iter()
        .filter_map(|i| match &i.data {
            ItemData::Commit { graph, .. } => Some(graph),
            _ => None,
        })
        .collect();
    assert_eq!(graphs.len(), 1);
    assert!(graphs[0].contains('╮'), "merge lanes must render inline");
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::GraphMore))
    );
    app.handle_op(Op::Show, &mut ctx.term).unwrap();
    let selected = app.page().get_selected_item().id;
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(
        app.test_view_model().pages().len(),
        1,
        "load more must stay in Status"
    );
    assert_eq!(app.page().get_selected_item().id, selected);
    assert!(
        app.page()
            .content
            .status()
            .unwrap()
            .items()
            .iter()
            .filter(|i| matches!(i.data, ItemData::Commit { .. }))
            .count()
            >= 4
    );
    send_keys(&mut app, &mut ctx.term, "gr");
    assert_eq!(app.page().get_selected_item().id, selected);
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(app.page().get_selected_item().id, selected);
}

#[test]
fn merged_discard_preflights_clean_budget_before_restoring_any_tracked_file() {
    let mut ctx = TestContext::setup_clone("merged-discard-budget");
    fs::write(ctx.dir.join("initial-file"), "keep edits\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let target = ItemData::AllChanges(std::rc::Rc::new(crate::repository::status::ChangePaths {
        tracked: vec!["initial-file".into()],
        untracked: (0..400)
            .map(|i| format!("scope/{i}-{}", "long".repeat(15)).into())
            .collect(),
    }));
    let action = Op::Discard.implementation().get_action(&target).unwrap();
    let error = app
        .execute_action(action, &mut ctx.term, &crate::ops::ActionContext::default())
        .unwrap_err();
    assert!(error.to_string().contains("No files were deleted"));
    assert!(!app.test_view_model().command_running());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("initial-file")).unwrap(),
        "keep edits\n"
    );
}

#[test]
fn status_graph_defers_history_until_visible_or_selected() {
    let mut ctx = TestContext::setup_clone_wide("status-graph-viewport-demand");
    for i in 0..50 {
        fs::write(ctx.dir.join(format!("file-{i:02}")), "before\n").unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "many files"]);
    for i in 0..50 {
        fs::write(ctx.dir.join(format!("file-{i:02}")), "after\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        !app.page()
            .content
            .status()
            .unwrap()
            .items()
            .iter()
            .any(|i| matches!(i.data, ItemData::Commit { .. }))
    );
    send_keys(&mut app, &mut ctx.term, "g4");
    settle(&mut app, &mut ctx.term, |app| {
        app.page()
            .content
            .status()
            .unwrap()
            .items()
            .iter()
            .any(|i| matches!(i.data, ItemData::Commit { .. }))
    });
    assert_eq!(app.page().current_group_name(), "Graph");
    assert_eq!(app.test_view_model().pages().len(), 1);
}

#[test]
fn merged_unknown_nested_directory_never_captures_its_ancestor_or_siblings() {
    let mut ctx = TestContext::setup_clone_wide("merged-nested-unknown-scope");
    fs::create_dir_all(ctx.dir.join("new-dir/nested")).unwrap();
    fs::write(ctx.dir.join("new-dir/nested/selected"), "selected\n").unwrap();
    fs::write(ctx.dir.join("new-dir/sibling"), "keep\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.starts_with("new-dir")))
    );
    app.handle_op(Op::TreeMode, &mut ctx.term).unwrap();
    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(
            |i| matches!(i, ItemData::UntrackedDirectory { path, .. } if path.ends_with("nested")),
        )
    });
    let ItemData::UntrackedDirectory { paths, .. } = &app.page().get_selected_item().data else {
        unreachable!()
    };
    assert_eq!(
        paths.as_ref(),
        &[std::path::PathBuf::from("new-dir/nested/selected")]
    );
    ctx.update(&mut app, crate::tests::helpers::keys("dy"));
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(!ctx.dir.join("new-dir/nested/selected").exists());
    assert_eq!(
        fs::read_to_string(ctx.dir.join("new-dir/sibling")).unwrap(),
        "keep\n"
    );
}

#[test]
fn merged_enumerated_unknown_directories_revalidate_after_scoped_refresh() {
    let mut ctx = TestContext::setup_clone_wide("merged-unknown-refresh");
    fs::create_dir_all(ctx.dir.join("new-dir/nested")).unwrap();
    fs::write(ctx.dir.join("new-dir/nested/first"), "first\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        app.page_mut()
            .select_matching(|i| matches!(i, ItemData::Untracked(p) if p.starts_with("new-dir")))
    );
    app.handle_op(Op::TreeMode, &mut ctx.term).unwrap();
    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(
            |i| matches!(i, ItemData::UntrackedDirectory { path, .. } if path.ends_with("nested")),
        )
    });
    fs::write(ctx.dir.join("new-dir/nested/second"), "second\n").unwrap();
    send_keys(&mut app, &mut ctx.term, "g1gr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page()
            .content
            .status()
            .unwrap()
            .items()
            .iter()
            .any(|i| matches!(&i.data, ItemData::Untracked(p) if p.ends_with("second")))
    });
    assert!(app.page_mut().select_matching(
        |i| matches!(i, ItemData::UntrackedDirectory { path, .. } if path.ends_with("nested"))
    ));
    assert!(app.page().target_current());
    let ItemData::UntrackedDirectory { paths, .. } = &app.page().get_selected_item().data else {
        unreachable!()
    };
    assert_eq!(paths.len(), 2);
}

#[test]
fn synchronous_cli_group_numbers_keep_their_compatibility_order() {
    let mut ctx = TestContext::setup_clone_wide("sync-status-numbering");
    fs::write(ctx.dir.join("initial-file"), "stash this\n").unwrap();
    run(&ctx.dir, &["git", "stash", "push", "-m", "saved"]);
    fs::write(ctx.dir.join("initial-file"), "unstaged\n").unwrap();
    fs::write(ctx.dir.join("new-file"), "unknown\n").unwrap();
    ctx.config().general.legacy_ui = false;
    let mut app = ctx.init_app();
    app.redraw_now(&mut ctx.term).unwrap();
    let text = ctx.redact_buffer();
    for title in [
        "#1 Unstaged changes",
        "#3 Untracked files",
        "#4 Stashes",
        "#5 Recent commits",
    ] {
        assert!(text.contains(title), "{text}");
    }
}

#[test]
fn merged_tree_file_names_match_before_and_after_diff_loading_and_paths_remain_searchable() {
    let mut ctx = TestContext::setup_clone_wide("merged-tree-file-names");
    fs::create_dir(ctx.dir.join("folder")).unwrap();
    crate::tests::helpers::commit(&ctx.dir, "folder/existing.rs", "before\n");
    fs::write(ctx.dir.join("folder/existing.rs"), "after\n").unwrap();
    fs::write(ctx.dir.join("folder/new.rs"), "new\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g1vt");
    let assert_names = |ctx: &TestContext| {
        let text = ctx.redact_buffer();
        assert!(
            text.lines().any(|line| line.contains("M ")
                && line.contains("existing.rs")
                && !line.contains("folder/existing.rs")),
            "{text}"
        );
        assert!(
            text.lines().any(|line| line.contains("? ")
                && line.contains("new.rs")
                && !line.contains("folder/new.rs")),
            "{text}"
        );
    };
    assert_names(&ctx);
    ctx.update(
        &mut app,
        crate::tests::helpers::keys("/folder/existing.rs<enter>"),
    );
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::LazyFile { key, .. } if key.path.ends_with("existing.rs"))
    );
    send_keys(&mut app, &mut ctx.term, "<right>");
    settle(&mut app, &mut ctx.term, |app| {
        matches!(app.page().get_selected_item().data, ItemData::Delta { .. })
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert_names(&ctx);
}

#[test]
fn interaction_panels_keep_commands_out_of_footer_and_preserve_document() {
    let mut ctx = TestContext::setup_clone("interaction-panel-contract");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let selection = app.page().get_selected_item().id;
    let size = app.page().size();
    send_keys(&mut app, &mut ctx.term, "v");
    let frame = ctx.redact_buffer();
    let footer = frame.lines().nth(ctx.size.1 as usize - 1).unwrap();
    assert!(footer.contains("Esc Close"), "{frame}");
    assert!(
        !footer.contains("Tree") && !footer.contains("List"),
        "{frame}"
    );
    assert!(frame.contains("View ·") && frame.contains("File display"));
    app.update(&mut ctx.term, Some(click(0, 0))).unwrap();
    assert!(app.test_view_model().pending_keys().is_empty());
    assert_eq!(app.page().get_selected_item().id, selection);
    send_keys(&mut app, &mut ctx.term, "?p");
    assert!(ctx.redact_buffer().contains("Actions") && ctx.redact_buffer().contains("Arguments"));
    assert!(
        !ctx.redact_buffer()
            .lines()
            .nth(ctx.size.1 as usize - 1)
            .unwrap()
            .contains("Push")
    );
    send_keys(&mut app, &mut ctx.term, "-");
    assert!(ctx.redact_buffer().contains("[ ]"));
    send_keys(&mut app, &mut ctx.term, "n-");
    assert!(
        ctx.redact_buffer().contains("[x]"),
        "{}",
        ctx.redact_buffer()
    );
    send_keys(&mut app, &mut ctx.term, "<backspace><backspace>");
    assert!(
        app.test_view_model()
            .pending_menu()
            .as_ref()
            .is_none_or(|m| m.menu == crate::ops::command::Menu::Help)
    );
    assert!(
        !app.test_view_model().pending_keys().is_empty(),
        "Back returns to Commands"
    );
    send_keys(&mut app, &mut ctx.term, "<esc>p");
    app.update(&mut ctx.term, Some(click(0, 0))).unwrap();
    assert!(!app.test_view_model().workflow_panel_open());
    assert_eq!(app.page().get_selected_item().id, selection);
    assert_eq!(app.page().size(), size);
    assert!(!app.test_view_model().should_quit());
}

#[test]
fn input_overlay_preserves_document_and_footer_clicks_obey_focus() {
    use crate::view_model::prompt::{PromptData, PromptKind};
    let mut ctx = TestContext::setup_clone("input-overlay-contract");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    let before = ctx.redact_buffer().lines().next().unwrap().to_string();
    let selection = app.page().get_selected_item().id;
    app.test_view_model_mut().begin_prompt(PromptData {
        prompt_text: "Remote name".into(),
        kind: PromptKind::Input,
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert_eq!(ctx.redact_buffer().lines().next().unwrap(), before);
    assert!(ctx.redact_buffer().contains("Enter Submit"));
    send_keys(&mut app, &mut ctx.term, "AbC<backspace>");
    assert_eq!(app.test_view_model().prompt().state.value, "Ab");
    let close = app.test_frame().footer_key_hits()[0].0;
    let row = app.test_frame().footer_row().unwrap();
    app.update(&mut ctx.term, Some(click(close, row))).unwrap();
    assert_eq!(
        app.test_view_model().prompt().state.status,
        crate::view_model::text_input::Status::Aborted
    );
    app.test_view_model_mut().end_prompt();
    app.test_view_model_mut().begin_prompt(PromptData {
        prompt_text: "Discard selected file?".into(),
        kind: PromptKind::Confirmation,
    });
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(ctx.redact_buffer().contains("y Confirm"));
    assert!(!ctx.redact_buffer().contains("Enter Submit"));
    app.update(&mut ctx.term, Some(click(0, 0))).unwrap();
    assert_eq!(
        app.test_view_model().prompt().state.status,
        crate::view_model::text_input::Status::Aborted
    );
    assert_eq!(app.page().get_selected_item().id, selection);
    assert!(!app.test_view_model().should_quit());
}

#[test]
fn narrow_workflow_panel_scrolls_and_picker_keeps_selected_item_visible() {
    use crate::ui::term::{FrameBuffer, TermBackend};
    use crate::view_model::picker::{PickerData, PickerItem, PickerState};
    let mut ctx = TestContext::setup_clone("narrow-panel-contract");
    ctx.size = (48, 10);
    if let TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = FrameBuffer::new(48, 10);
    }
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "p");
    assert!(app.test_frame().workflow_panel().max_scroll() > 0);
    send_keys(&mut app, &mut ctx.term, "<pagedown>");
    assert!(app.test_frame().workflow_panel().scroll() > 0);
    send_keys(&mut app, &mut ctx.term, "<esc>");
    let items = (0..20)
        .map(|i| PickerItem::new(format!("remote-{i}"), PickerData::Item(i.to_string())))
        .collect();
    app.test_view_model_mut()
        .begin_picker(PickerState::new("Remote", items, false));
    send_keys(
        &mut app,
        &mut ctx.term,
        "<down><down><down><down><down><down><down><down>",
    );
    let frame = ctx.redact_buffer();
    assert!(frame.contains("remote-8"), "{frame}");
    assert!(frame.contains("Esc Cancel"), "{frame}");
    app.update(&mut ctx.term, Some(click(0, 0))).unwrap();
    assert_eq!(
        app.test_view_model().picker().as_ref().unwrap().status(),
        &crate::view_model::picker::PickerStatus::Cancelled
    );
}

fn resize_panel(ctx: &mut TestContext, app: &mut Application, size: (u16, u16)) {
    ctx.size = size;
    if let crate::ui::term::TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = crate::ui::term::FrameBuffer::new(size.0, size.1);
    }
    app.update(&mut ctx.term, Some(Event::Resize(size.0, size.1)))
        .unwrap();
}

#[test]
fn workflow_reflows_without_losing_arguments_prefix_or_document_selection() {
    let mut ctx = TestContext::setup_clone("workflow-responsive-reflow");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (160, 40));
    let selection = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "p");
    let frame = ctx.redact_buffer();
    assert!(
        frame
            .lines()
            .any(|r| r.contains("Actions") && r.contains("Arguments")),
        "{frame}"
    );
    assert!(frame.contains("<-n> [ ] Dry run"), "{frame}");
    assert!(!frame.contains("Workflow Panel"));
    let bounds = app.test_frame().key_hint_bounds();
    send_keys(&mut app, &mut ctx.term, "-");
    assert_eq!(
        app.test_frame().key_hint_bounds(),
        bounds,
        "Prefix must not replace the form"
    );
    assert!(ctx.redact_buffer().contains("Actions") && ctx.redact_buffer().contains("Arguments"));
    send_keys(&mut app, &mut ctx.term, "f");
    assert!(
        app.test_view_model().pending_menu().as_ref().unwrap().args["--force-with-lease"]
            .is_active()
    );
    resize_panel(&mut ctx, &mut app, (60, 28));
    let frame = ctx.redact_buffer();
    let actions = frame.lines().position(|r| r.contains("Actions")).unwrap();
    let arguments = frame.lines().position(|r| r.contains("Arguments")).unwrap();
    assert!(arguments > actions, "{frame}");
    send_keys(&mut app, &mut ctx.term, "-x");
    let args = &app.test_view_model().pending_menu().as_ref().unwrap().args;
    assert!(args["--force"].is_active());
    assert!(!args["--force-with-lease"].is_active());
    resize_panel(&mut ctx, &mut app, (160, 15));
    let frame = ctx.redact_buffer();
    assert!(frame.contains("Selected: --force"), "{frame}");
    send_keys(&mut app, &mut ctx.term, "-");
    let prefix = app.test_view_model().pending_keys().to_vec();
    resize_panel(&mut ctx, &mut app, (48, 10));
    assert_eq!(*app.test_view_model().pending_keys(), prefix);
    let before = app.test_frame().workflow_panel().scroll();
    send_keys(&mut app, &mut ctx.term, "<pagedown>");
    assert!(app.test_frame().workflow_panel().scroll() > before);
    assert!(ctx.redact_buffer().contains("Selected: --force"));
    send_keys(&mut app, &mut ctx.term, "<end>");
    let at_end = app.test_frame().workflow_panel().scroll();
    send_keys(&mut app, &mut ctx.term, "<pagedown>");
    assert_eq!(
        app.test_frame().workflow_panel().scroll(),
        at_end,
        "Scroll must not wrap"
    );
    assert_eq!(app.page().get_selected_item().id, selection);
    assert_eq!(app.page().size(), (48, 9));
    send_keys(&mut app, &mut ctx.term, "<esc><esc>p");
    assert!(!app.test_view_model().pending_menu().as_ref().unwrap().args["--force"].is_active());
}

#[test]
fn workflow_mouse_arguments_use_complete_binding_and_blank_space_is_inert() {
    let mut ctx = TestContext::setup_clone("workflow-responsive-mouse");
    let mut app = ctx.init_background_app();
    resize_panel(&mut ctx, &mut app, (160, 40));
    send_keys(&mut app, &mut ctx.term, "p-");
    let dry_run = app
        .test_frame()
        .workflow_panel()
        .hits()
        .iter()
        .find(|(_, _, _, op)| *op == Op::ToggleArg("--dry-run".into()))
        .cloned()
        .unwrap();
    app.update(&mut ctx.term, Some(click(dry_run.0, dry_run.2)))
        .unwrap();
    assert!(app.test_view_model().pending_keys().is_empty());
    assert!(app.test_view_model().pending_menu().as_ref().unwrap().args["--dry-run"].is_active());
    let (_, y, _, _) = app.test_frame().key_hint_bounds().unwrap();
    app.update(&mut ctx.term, Some(click(150, y + 2))).unwrap();
    assert!(
        app.test_view_model().workflow_panel_open(),
        "Empty panel space must not execute or close"
    );
    assert!(app.test_view_model().pending_menu().as_ref().unwrap().args["--dry-run"].is_active());
    assert!(!app.test_view_model().command_running());
    app.update(&mut ctx.term, Some(click(150, 0))).unwrap();
    assert!(!app.test_view_model().workflow_panel_open());
}

#[test]
fn workflow_target_details_keep_long_names_readable_in_small_terminals() {
    let mut ctx = TestContext::setup_clone("workflow-responsive-target");
    let branch = "feature/very-long-scope/readable-complete-destination-at-the-end";
    run(&ctx.dir, &["git", "checkout", "-b", branch]);
    let mut app = ctx.init_background_app();
    resize_panel(&mut ctx, &mut app, (48, 15));
    send_keys(&mut app, &mut ctx.term, "p");
    assert!(app.test_frame().workflow_panel().target_overflow());
    assert!(
        ctx.redact_buffer().contains("F2 Details"),
        "{}",
        ctx.redact_buffer()
    );
    send_keys(&mut app, &mut ctx.term, "<f2>");
    assert!(app.test_frame().workflow_panel().details());
    let frame = ctx.redact_buffer();
    assert!(frame.contains("Target details"), "{frame}");
    let prefix = app.test_view_model().pending_keys().to_vec();
    for size in [(80, 24), (160, 15), (32, 8), (8, 4), (0, 0), (48, 15)] {
        resize_panel(&mut ctx, &mut app, size);
        assert_eq!(*app.test_view_model().pending_keys(), prefix);
        assert!(app.test_frame().workflow_panel().details());
    }
}

#[test]
fn cancelling_argument_editor_returns_to_workflow_with_options_and_text_case_intact() {
    let mut ctx = TestContext::setup_clone("workflow-value-editor");
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "l");
    assert!(app.test_view_model().pending_menu().as_ref().unwrap().args["-n"].is_active());
    ctx.update(&mut app, crate::tests::helpers::keys("-gAbC<esc>"));
    assert!(app.test_view_model().workflow_panel_open());
    assert!(app.test_view_model().pending_menu().as_ref().unwrap().args["-n"].is_active());
    assert!(!app.test_view_model().pending_menu().as_ref().unwrap().args["--grep"].is_active());
    ctx.update(&mut app, crate::tests::helpers::keys("-gAbC<enter>"));
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().args["--grep"]
            .value_as_string()
            .as_deref(),
        Some("AbC")
    );
}

#[test]
fn group_panel_omits_redundant_heading_and_zero_focuses_current_branch() {
    let mut ctx = TestContext::setup_clone("group-overview-zero");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g3g");
    let frame = ctx.redact_buffer();
    assert!(frame.contains("Group · Stashes"), "{frame}");
    assert!(
        !frame
            .lines()
            .any(|r| r.trim_matches(['│', ' ', '|']) == "Groups"),
        "{frame}"
    );
    send_keys(&mut app, &mut ctx.term, "0");
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().menu,
        crate::ops::command::Menu::Repository
    );
}

#[test]
fn view_shows_diff_choices_directly_and_preserves_original_paths() {
    let mut ctx = TestContext::setup_clone("view-shallow-diff");
    fs::write(ctx.dir.join("initial-file"), "changed\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (160, 40));
    send_keys(&mut app, &mut ctx.term, "g1v");
    let frame = ctx.redact_buffer();
    assert!(
        frame.contains("Unified") && frame.contains("Side-by-side"),
        "{frame}"
    );
    assert!(!frame.contains("Diff mode ›"), "{frame}");
    send_keys(&mut app, &mut ctx.term, "p");
    assert!(app.page().side_by_side);
    send_keys(&mut app, &mut ctx.term, "vdu");
    assert!(!app.page().side_by_side);
    send_keys(&mut app, &mut ctx.term, "vo");
    assert!(app.page().full_diff());
    send_keys(&mut app, &mut ctx.term, "vdh");
    assert!(!app.page().full_diff());
}

#[test]
fn status_group_offers_current_branch_transfers_and_secondary_pages_use_escape_back() {
    let mut ctx = TestContext::setup_clone("status-transfer-entry");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g3");
    let hints = crate::view_model::commands::context_actions::display_hints(app.test_view_model());
    assert!(
        hints
            .iter()
            .any(|h| h.op == Op::OpenMenu(crate::ops::command::Menu::Push) && h.key == "p")
    );
    send_keys(&mut app, &mut ctx.term, "p");
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().menu,
        crate::ops::command::Menu::Push
    );
    let frame = ctx.redact_buffer();
    let target_row = frame.lines().position(|r| r.contains("Target:")).unwrap();
    let actions_row = frame.lines().position(|r| r.contains("Actions")).unwrap();
    assert!(
        actions_row > target_row + 1,
        "Source/Target must have breathing room: {frame}"
    );
    send_keys(&mut app, &mut ctx.term, "<esc>vr");
    let frame = ctx.redact_buffer();
    assert!(frame.contains("Esc Back"), "{frame}");
    assert!(!frame.contains("q Back"));
    send_keys(&mut app, &mut ctx.term, "<esc>");
    assert_eq!(app.test_view_model().pages().len(), 1);
    assert!(!app.test_view_model().should_quit());
    send_keys(&mut app, &mut ctx.term, "vrq");
    assert!(app.test_view_model().should_quit());
}

#[test]
fn repository_caption_survives_group_navigation_and_opens_details_without_moving_selection() {
    let mut ctx = TestContext::setup_clone("repository-fixed-caption");
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
            && app.test_view_model().repository_info().value.is_some()
    });
    assert!(!app.page().document().iter().any(|i| matches!(
        i.data,
        ItemData::Header(crate::view_model::document::item::SectionHeader::OnBranch(
            _
        ))
    )));
    send_keys(&mut app, &mut ctx.term, "g4");
    let frame = ctx.redact_buffer();
    let footer = frame.lines().nth(ctx.size.1 as usize - 1).unwrap();
    assert!(footer.contains("main"), "{frame}");
    send_keys(&mut app, &mut ctx.term, "g1");
    assert_eq!(app.page().current_group_name(), "Changes");
    let selection = app.page().get_selected_item().id;
    let branch = app
        .test_frame()
        .footer_hits()
        .iter()
        .find(|(_, _, op)| *op == Op::FocusRepository)
        .cloned()
        .unwrap();
    let footer_row = app.test_frame().footer_row().unwrap();
    app.update(&mut ctx.term, Some(click(branch.0, footer_row)))
        .unwrap();
    assert_eq!(app.page().get_selected_item().id, selection);
    assert_eq!(
        app.test_view_model().pending_menu().as_ref().unwrap().menu,
        crate::ops::command::Menu::Repository
    );
    assert!(ctx.redact_buffer().contains("╭ Repository"));
    assert!(ctx.redact_buffer().contains("Branch: main"));
}

#[test]
fn repository_transfer_captures_checked_out_branch_while_refs_selection_stays_independent() {
    let mut ctx = TestContext::setup_clone("repository-transfer-scope");
    run(&ctx.dir, &["git", "branch", "other"]);
    let mut app = ctx.init_background_app();
    send_keys(&mut app, &mut ctx.term, "vr");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(|data| matches!(data,ItemData::Reference { kind: crate::repository::refs::Reference::Head(name),.. } if name=="other"))
    });
    let selection = app.page().get_selected_item().id;
    send_keys(&mut app, &mut ctx.term, "g0p");
    assert!(
        matches!(app.test_view_model().action_target(),ItemData::Reference {kind: crate::repository::refs::Reference::Head(name),..} if name=="main")
    );
    assert_eq!(app.page().get_selected_item().id, selection);
    let frame = ctx.redact_buffer();
    assert!(frame.contains("Source: main"), "{frame}");
    send_keys(&mut app, &mut ctx.term, "<esc>p");
    assert!(
        app.test_view_model()
            .pending_menu()
            .as_ref()
            .unwrap()
            .target
            .is_none()
    );
    assert!(
        matches!(app.test_view_model().action_target(),ItemData::Reference {kind: crate::repository::refs::Reference::Head(name),..} if name=="other")
    );
}

#[test]
fn stash_and_commit_details_keep_group_shortcuts_without_extra_chrome() {
    let mut ctx = TestContext::setup_clone("detail-navigation-groups");
    fs::write(ctx.dir.join("initial-file"), "staged\n").unwrap();
    run(&ctx.dir, &["git", "add", "initial-file"]);
    fs::write(ctx.dir.join("initial-file"), "worktree\n").unwrap();
    fs::write(ctx.dir.join("new-file"), "new\n").unwrap();
    run(
        &ctx.dir,
        &["git", "stash", "push", "-u", "-m", "all scopes"],
    );
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::Stash { .. }))
    });
    send_keys(&mut app, &mut ctx.term, "<enter>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(app.page().size().1, ctx.size.1 - 1);
    send_keys(&mut app, &mut ctx.term, "g3");
    assert_eq!(app.page().current_group_name(), "Untracked");
    send_keys(&mut app, &mut ctx.term, "<esc>g4");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::Commit { .. }))
    });
    send_keys(&mut app, &mut ctx.term, "<enter>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert_eq!(app.page().size().1, ctx.size.1 - 1);
}

#[test]
fn sticky_group_titles_remain_visible_and_clicks_target_the_displayed_header() {
    let mut ctx = TestContext::setup_clone("sticky-groups");
    for i in 0..40 {
        fs::write(ctx.dir.join(format!("untracked-{i:02}")), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (100, 16));
    send_keys(&mut app, &mut ctx.term, "g1");
    let assert_titles = |app: &Application, ctx: &TestContext| {
        let body = ctx
            .redact_buffer()
            .lines()
            .take(app.page().size().1 as usize)
            .collect::<Vec<_>>()
            .join("\n");
        for title in ["#1 Changes", "#2 Staged changes", "#3 Stashes", "#4 Graph"] {
            assert_eq!(body.matches(title).count(), 1, "{body}");
        }
        let rows: Vec<_> = app.page().viewport_rows().collect();
        assert!(rows.windows(2).all(|pair| pair[0].1 < pair[1].1));
    };
    assert_titles(&app, &ctx);
    app.page_mut().scroll_view_down(15);
    app.redraw_now(&mut ctx.term).unwrap();
    assert_titles(&app, &ctx);
    assert!(
        ctx.redact_buffer()
            .lines()
            .next()
            .unwrap()
            .contains("#1 Changes")
    );
    let frame = ctx.redact_buffer();
    let row = frame
        .lines()
        .take(app.page().size().1 as usize)
        .position(|line| line.contains("#2 Staged changes"))
        .unwrap();
    let column = frame
        .lines()
        .nth(row)
        .unwrap()
        .chars()
        .position(|ch| ch == '#')
        .unwrap();
    assert_eq!(
        app.page()
            .viewport_rows()
            .find(|&(index, _)| matches!(app.page().document()[index].data, ItemData::AllStaged(_)))
            .unwrap()
            .1,
        row,
        "{frame}"
    );
    app.update(&mut ctx.term, Some(click(column as u16, row as u16)))
        .unwrap();
    assert_eq!(
        app.page().current_group_name(),
        "Staged",
        "{}",
        ctx.redact_buffer()
    );
    assert!(matches!(
        app.page().get_selected_item().data,
        ItemData::AllStaged(_)
    ));
    app.page_mut().scroll_view_up(100);
    app.redraw_now(&mut ctx.term).unwrap();
    assert_titles(&app, &ctx);
    resize_panel(&mut ctx, &mut app, (100, 7));
    assert_eq!(app.page().sticky_header_budget(), 0);
}

#[test]
fn status_top_spacing_and_group_clicks_are_stable_without_changing_folds() {
    let mut ctx = TestContext::setup_clone("status-group-spacing");
    fs::write(ctx.dir.join("new-file"), "new\n").unwrap();
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (100, 16));
    send_keys(&mut app, &mut ctx.term, "g1<left>");
    let id = app.page().get_selected_item().id;
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    assert!(
        ctx.redact_buffer()
            .lines()
            .next()
            .unwrap()
            .contains("#1 Changes")
    );
    app.update(&mut ctx.term, Some(click(4, 0))).unwrap();
    assert_eq!(app.page().get_selected_item().id, id);
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    send_keys(&mut app, &mut ctx.term, "<right>");
    app.update(&mut ctx.term, Some(click(4, 0))).unwrap();
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    app.update_pages(false).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(
        ctx.redact_buffer()
            .lines()
            .next()
            .unwrap()
            .contains("#1 Changes")
    );
    send_keys(&mut app, &mut ctx.term, "vr");
    assert!(
        ctx.redact_buffer()
            .lines()
            .next()
            .unwrap()
            .contains("#1 Branches")
    );
}

#[test]
fn refresh_preserves_document_anchor_when_selected_group_is_pinned() {
    let mut ctx = TestContext::setup_clone("pinned-group-refresh-anchor");
    for i in 0..80 {
        fs::write(ctx.dir.join(format!("untracked-{i:02}")), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (100, 16));
    send_keys(&mut app, &mut ctx.term, "g4");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g4");
    app.page_mut().scroll_view_up(30);
    app.redraw_now(&mut ctx.term).unwrap();
    let anchor = app.page().document()[app.page().scroll_anchor()].id;
    assert_eq!(app.page().current_group_name(), "Graph");
    assert_ne!(anchor, app.page().get_selected_item().id);
    // Insert before the anchor to exercise identity rather than index retention.
    fs::write(ctx.dir.join("aaa-new-file"), "new\n").unwrap();
    app.update_pages(false).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    for _ in 0..4 {
        app.update(&mut ctx.term, None).unwrap();
        assert_eq!(app.page().document()[app.page().scroll_anchor()].id, anchor);
    }
}

#[test]
fn wheel_burst_preserves_event_order_and_exact_scroll_distance() {
    let mut ctx = TestContext::setup_clone("wheel-burst-order");
    for i in 0..100 {
        fs::write(ctx.dir.join(format!("file-{i:03}")), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (100, 16));
    send_keys(&mut app, &mut ctx.term, "g1");
    let wheel = Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 10,
        row: 5,
        modifiers: KeyModifiers::NONE,
    });
    let reverse = Event::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 10,
        row: 5,
        modifiers: KeyModifiers::NONE,
    });
    let mut events = vec![wheel.clone(); 12];
    events.push(reverse);
    events.extend(crate::tests::helpers::keys("g2"));
    ctx.update(&mut app, events);
    assert_eq!(app.page().current_group_name(), "Staged");
    send_keys(&mut app, &mut ctx.term, "g1");
    ctx.update(&mut app, vec![wheel; 12]);
    // Header + 35 files account for the 36 document lines scrolled.
    assert!(
        matches!(&app.page().document()[app.page().scroll_anchor()].data,
        ItemData::Untracked(path) if path.to_string_lossy() == "file-035")
    );
}

#[test]
fn commit_scroll_pins_compact_identity_and_click_returns_to_full_metadata() {
    let mut ctx = TestContext::setup_clone("sticky-commit-identity");
    for i in 0..40 {
        fs::write(ctx.dir.join(format!("file-{i:02}.rs")), "fn main() {}\n").unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "Review many files 中文"]);
    let oid = run(&ctx.dir, &["git", "rev-parse", "HEAD"]);
    let oid = oid.trim();
    let mut app = ctx.init_background_app();
    resize_panel(&mut ctx, &mut app, (100, 16));
    send_keys(&mut app, &mut ctx.term, "g4");
    settle(&mut app, &mut ctx.term, |app| {
        app.page_mut().select_matching(
            |data| matches!(data, ItemData::Commit { oid: hash, .. } if hash == oid),
        )
    });
    send_keys(&mut app, &mut ctx.term, "<enter>");
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(ctx.redact_buffer().contains("Author:"));
    app.page_mut().scroll_view_down(18);
    app.redraw_now(&mut ctx.term).unwrap();
    let frame = ctx.redact_buffer();
    let top = frame.lines().next().unwrap();
    assert!(
        top.contains(&oid[..8]) && top.contains("Review many files 中文"),
        "{frame}"
    );
    assert!(!frame.contains("Author:"));
    assert_eq!(app.page().viewport_rows().next(), Some((0, 0)));
    // Tree/list projection must retain the commit identity and exact click target.
    send_keys(&mut app, &mut ctx.term, "vt");
    app.page_mut().scroll_view_down(4);
    app.redraw_now(&mut ctx.term).unwrap();
    assert!(
        ctx.redact_buffer()
            .lines()
            .next()
            .unwrap()
            .contains(&oid[..8])
    );
    app.update(&mut ctx.term, Some(click(4, 0))).unwrap();
    assert_eq!(app.page().cursor_index(), 0);
    assert!(ctx.redact_buffer().contains("Author:"));
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    resize_panel(&mut ctx, &mut app, (40, 4));
    assert_eq!(app.page().sticky_header_budget(), 0);
}

#[test]
fn sticky_titles_replace_tabs_without_reserving_a_navigation_row() {
    let mut ctx = TestContext::setup_clone("no-bottom-tabs");
    for i in 0..40 {
        fs::write(ctx.dir.join(format!("file-{i:02}")), "new\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    resize_panel(&mut ctx, &mut app, (100, 16));
    assert_eq!(app.page().size(), (100, 15));
    let frame = ctx.redact_buffer();
    assert!(
        frame.lines().nth(14).unwrap().contains("#4 Graph"),
        "{frame}"
    );
    assert!(!frame.contains("Groups <Tab>"));
    send_keys(&mut app, &mut ctx.term, "g1<tab>");
    assert_eq!(app.page().current_group_name(), "Staged");
    send_keys(&mut app, &mut ctx.term, "<backtab>");
    assert_eq!(app.page().current_group_name(), "Changes");
    send_keys(&mut app, &mut ctx.term, "g3");
    assert_eq!(app.page().current_group_name(), "Stashes");
    let size = app.page().size();
    send_keys(&mut app, &mut ctx.term, "v<esc>vr");
    assert_eq!(app.page().size(), size);
    send_keys(&mut app, &mut ctx.term, "g3");
    assert_eq!(app.page().current_group_name(), "Tags");
}

#[test]
fn legacy_semantic_focus_bindings_resolve_to_current_status_groups() {
    let mut ctx = TestContext::setup_clone("semantic-focus-bindings");
    let config_path = ctx.dir.join(".git/custom-bindings.toml");
    fs::write(&config_path,"[bindings.root]\nfocus_untracked=['ctrl+x']\nfocus_stashes=['ctrl+z']\nfocus_commits=['ctrl+o']\n").unwrap();
    ctx.config().bindings = crate::config::init_config(Some(config_path))
        .unwrap()
        .bindings;
    let mut app = ctx.init_background_app();
    for (key, group) in [
        ("<ctrl+x>", "Changes"),
        ("<ctrl+z>", "Stashes"),
        ("<ctrl+o>", "Graph"),
    ] {
        send_keys(&mut app, &mut ctx.term, key);
        assert_eq!(app.page().current_group_name(), group);
    }
}

#[test]
fn bulk_unstage_feedback_keeps_groups_visible_without_dismissing_the_log() {
    let mut ctx = TestContext::setup_clone("responsive-bulk-unstage-log");
    for i in 0..64 {
        fs::write(ctx.dir.join(format!("bulk-{i:03}.txt")), "before\n").unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    run(&ctx.dir, &["git", "commit", "-m", "bulk fixture"]);
    for i in 0..64 {
        fs::write(ctx.dir.join(format!("bulk-{i:03}.txt")), "after\n").unwrap();
    }
    run(&ctx.dir, &["git", "add", "."]);
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    send_keys(&mut app, &mut ctx.term, "g2<space>");
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    app.redraw_now(&mut ctx.term).unwrap();
    let screen = ctx.redact_buffer();
    for title in ["#1 Changes", "#2 Staged", "#3 Stashes", "#4 Graph"] {
        assert!(
            screen.contains(title),
            "Missing {title} after bulk Unstage:\n{screen}"
        );
    }
    assert!(screen.contains("earlier output hidden"), "{screen}");
    let separator = screen
        .lines()
        .position(|line| line.starts_with('─'))
        .unwrap();
    assert!(
        separator >= 12,
        "Command log consumed the document: {screen}"
    );
    let crate::view_model::feedback::CmdLogEntry::Cmd { out: Some(out), .. } =
        &*app.test_view_model().current_cmd_log().entries[0]
            .read()
            .unwrap()
    else {
        panic!("Missing captured output")
    };
    assert!(out.contains("bulk-000.txt") && out.contains("bulk-063.txt"));
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
}

#[test]
fn tree_search_repeats_visible_names_without_stopping_on_hidden_parent_paths() {
    for staged in [false, true] {
        let mut ctx = TestContext::setup_clone_wide(&format!("tree-search-visible-names-{staged}"));
        fs::create_dir_all(ctx.dir.join("application/nested")).unwrap();
        let paths = [
            "application/a.rs",
            "application/nested/b.rs",
            "application.rs",
        ];
        for path in paths {
            fs::write(ctx.dir.join(path), "before\n").unwrap();
        }
        run(&ctx.dir, &["git", "add", "."]);
        run(&ctx.dir, &["git", "commit", "-m", "search fixture"]);
        for path in paths {
            fs::write(ctx.dir.join(path), "after\n").unwrap();
        }
        if staged {
            run(&ctx.dir, &["git", "add", "."]);
        }
        let mut app = ctx.init_background_app();
        settle(&mut app, &mut ctx.term, |app| {
            app.page().status_label() == "Ready"
        });
        send_keys(
            &mut app,
            &mut ctx.term,
            if staged { "g2vt" } else { "g1vt" },
        );
        app.page_mut()
            .search(
                "application",
                crate::view_model::page::SearchDirection::Forward,
            )
            .unwrap();
        assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::ChangesDirectory { path, .. } | ItemData::Directory { path, .. } if path == std::path::Path::new("application"))));
        let directory = app.page().get_selected_item().id;
        send_keys(&mut app, &mut ctx.term, "n");
        assert!(
            matches!(&app.page().get_selected_item().data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("application.rs")),
            "Unexpected search target: {:?}",
            app.page().get_selected_item().data
        );
        let file = app.page().get_selected_item().id;
        for key in [
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('N'),
                KeyModifiers::NONE,
            ),
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('n'),
                KeyModifiers::SHIFT,
            ),
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('N'),
                KeyModifiers::SHIFT,
            ),
        ] {
            app.update(&mut ctx.term, Some(Event::Key(key))).unwrap();
            assert_eq!(app.page().get_selected_item().id, directory);
            send_keys(&mut app, &mut ctx.term, "n");
            assert_eq!(app.page().get_selected_item().id, file);
        }
        send_keys(&mut app, &mut ctx.term, "nN");
        assert_eq!(
            app.page().get_selected_item().id,
            file,
            "Forward wrap and reverse should return to the file"
        );
        app.page_mut()
            .search(
                "application/a.rs",
                crate::view_model::page::SearchDirection::Forward,
            )
            .unwrap();
        assert!(
            matches!(&app.page().get_selected_item().data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("application/a.rs"))
        );
        send_keys(&mut app, &mut ctx.term, "vl");
        app.page_mut()
            .search(
                "application",
                crate::view_model::page::SearchDirection::Forward,
            )
            .unwrap();
        let mut targets = std::collections::HashSet::new();
        for _ in 0..3 {
            targets.insert(app.page().get_selected_item().id);
            send_keys(&mut app, &mut ctx.term, "n");
        }
        assert_eq!(
            targets.len(),
            3,
            "List mode should search the displayed full paths"
        );
    }
}

#[test]
fn after_staging_clicking_the_fallback_file_reselects_and_toggles_it() {
    let mut ctx = TestContext::setup_clone_wide("stage-fallback-file-click");
    for path in ["a-stage", "b-keep"] {
        fs::write(ctx.dir.join(path), "original\n").unwrap();
    }
    run(&ctx.dir, &["git", "add", "a-stage", "b-keep"]);
    run(&ctx.dir, &["git", "commit", "-m", "two files"]);
    for path in ["a-stage", "b-keep"] {
        fs::write(ctx.dir.join(path), "changed\n").unwrap();
    }
    let mut app = ctx.init_background_app();
    settle(&mut app, &mut ctx.term, |app| {
        app.page().status_label() == "Ready"
    });
    assert!(app.page_mut().select_matching(|data| matches!(data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("a-stage"))));
    app.handle_op(Op::Stage, &mut ctx.term).unwrap();
    settle(&mut app, &mut ctx.term, |app| {
        !app.test_view_model().command_running() && app.page().status_label() == "Ready"
    });
    assert!(
        matches!(app.page().get_selected_item().data, ItemData::Raw(_)),
        "the disappeared file must not silently authorize a new target"
    );
    // Invalid selection still refuses another write until the user chooses a target.
    app.handle_op(Op::Stage, &mut ctx.term).unwrap();
    assert_eq!(
        run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]).trim(),
        "a-stage"
    );
    app.redraw_now(&mut ctx.term).unwrap();
    let text = ctx.redact_buffer();
    let (row, line) = text
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("b-keep"))
        .unwrap();
    let column =
        unicode_width::UnicodeWidthStr::width(&line[..line.find("b-keep").unwrap()]) as u16;
    let row = row as u16;
    app.update(&mut ctx.term, Some(click(column, row))).unwrap();
    assert!(
        matches!(&app.page().get_selected_item().data, ItemData::LazyFile { key, .. } if key.path == std::path::Path::new("b-keep"))
            || matches!(&app.page().get_selected_item().data, ItemData::Delta { diff, .. } if diff.text.contains("b-keep"))
    );
    assert!(!app.page().is_collapsed(app.page().get_selected_item()));
    app.update(&mut ctx.term, Some(click(column, row))).unwrap();
    assert!(app.page().is_collapsed(app.page().get_selected_item()));
    assert_eq!(
        run(&ctx.dir, &["git", "diff", "--cached", "--name-only"]).trim(),
        "a-stage"
    );
}

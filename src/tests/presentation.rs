//! Boundaries between application command projection and terminal painting.
use super::helpers::TestContext;
use crate::{
    ops::command::Menu, ops::command::Op, view_model::document::item::ItemData,
    view_model::menu::PendingMenu,
};

#[test]
fn command_projection_distinguishes_document_and_captured_workflow_targets() {
    let mut ctx = TestContext::setup_clone_wide("command-projection-targets");
    std::fs::write(ctx.dir.join("new-file"), "new\n").unwrap();
    let mut app = ctx.init_app();
    assert!(
        app.page_mut()
            .select_matching(|data| matches!(data, ItemData::Untracked(_)))
    );
    let mut pending = PendingMenu::init(Menu::Root);
    pending.target = Some(ItemData::Stash {
        message: "captured".into(),
        stash_ref: "stash@{0}".into(),
        id: 0,
    });
    app.test_view_model_mut().open_menu(pending);
    app.redraw_now(&mut ctx.term).unwrap();
    let stage = app.test_view_model().commands().get(&Op::Stage);
    assert!(stage.document_available);
    assert!(!stage.workflow_available);
}

#[test]
fn painting_uses_projected_workflow_data_after_context_shutdown() {
    let mut ctx = TestContext::setup_clone_wide("command-projection-pure-paint");
    let mut app = ctx.init_background_app();
    app.test_view_model_mut()
        .open_menu(PendingMenu::init(Menu::Push));
    app.redraw_now(&mut ctx.term).unwrap();
    app.test_view_model_mut()
        .test_commands_mut()
        .workflow_target = vec![
        "Source: captured source".into(),
        "Target: captured destination".into(),
    ];
    // Paint is given an already projected frame; it must not resolve endpoints
    // or start repository reads to replace these values.
    app.context().shutdown().unwrap();
    let frame = crate::ui::prepare_viewport(&ctx.term, app.test_view_model_mut()).unwrap();
    crate::ui::draw(
        &mut ctx.term,
        app.test_view_model_mut(),
        &mut crate::ui::FrameState::default(),
        frame,
    )
    .unwrap();
    let text = ctx.redact_buffer();
    assert!(text.contains("Source: captured source"), "{text}");
    assert!(text.contains("Target: captured destination"), "{text}");
}

#[test]
fn argument_prefixes_have_metadata_before_the_binding_is_complete() {
    use crossterm::event::{KeyCode, KeyModifiers};
    let mut ctx = TestContext::setup_clone_wide("command-projection-argument-prefix");
    let mut app = ctx.init_app();
    app.test_view_model_mut()
        .open_menu(PendingMenu::init(Menu::Log));
    app.test_view_model_mut()
        .replace_prefix(vec![(KeyModifiers::NONE, KeyCode::Char('-'))]);
    app.redraw_now(&mut ctx.term).unwrap();
    let pending = app.test_view_model().pending_menu().as_ref().unwrap();
    let arguments: Vec<_> = app
        .test_view_model()
        .config()
        .bindings
        .arg_list(pending.menu, &pending.args)
        .collect();
    assert!(!arguments.is_empty());
    for binding in arguments {
        assert!(
            app.test_view_model()
                .commands()
                .get(&binding.op)
                .workflow_available
        );
    }
}

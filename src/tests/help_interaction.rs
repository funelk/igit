use crate::{
    tests::helpers::{TestContext, keys},
    ui::term::{FrameBuffer, TermBackend},
};
use crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

#[test]
fn help_uses_visual_pages_pinned_controls_and_precise_close_hit() {
    let mut ctx = TestContext::setup_clone("help-visual-pages");
    ctx.size = (48, 10);
    if let TermBackend::Test { buffer, .. } = &mut ctx.term {
        *buffer = FrameBuffer::new(ctx.size.0, ctx.size.1);
    }
    let mut app = ctx.init_background_app();
    for event in keys("h") {
        app.update(&mut ctx.term, Some(event)).unwrap();
    }
    assert!(app.test_view_model().help_open());
    assert!(ctx.redact_buffer().contains("iGit Help"));
    assert!(ctx.redact_buffer().contains("File status: M modified"));
    assert!(ctx.redact_buffer().contains("Esc Close"));
    for event in keys("<pagedown>") {
        app.update(&mut ctx.term, Some(event)).unwrap();
    }
    assert_eq!(app.test_view_model().help_scroll(), 6);
    assert!(ctx.redact_buffer().contains("iGit Help"));
    for event in keys("<end>") {
        app.update(&mut ctx.term, Some(event)).unwrap();
    }
    assert!(
        ctx.redact_buffer().contains("Commands."),
        "{}",
        ctx.redact_buffer()
    );
    for event in keys("<home>") {
        app.update(&mut ctx.term, Some(event)).unwrap();
    }
    assert_eq!(app.test_view_model().help_scroll(), 0);
    let footer_row = app.test_frame().footer_row().unwrap();
    let click = |column| {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: footer_row,
            modifiers: KeyModifiers::NONE,
        })
    };
    app.update(&mut ctx.term, Some(click(ctx.size.0 - 1)))
        .unwrap();
    assert!(
        app.test_view_model().help_open(),
        "Unrelated footer space must not close Help"
    );
    let back = app.test_frame().footer_key_hits().first().unwrap().0;
    app.update(&mut ctx.term, Some(click(back))).unwrap();
    assert!(!app.test_view_model().help_open());
    assert!(!app.test_view_model().should_quit());
}

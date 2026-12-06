//! Page actions can execute without an Application; typed writes retain guards.
use super::helpers::{TestContext, run};
use crate::{
    ops::command::Op,
    ops::{Action, ActionContext},
    view_model::{
        document::{Item, item::ItemData},
        page::{DocumentLayout, PageViewModel},
    },
};
use std::{path::Path, rc::Rc, sync::Arc};

#[test]
fn page_actions_execute_with_only_a_page_model() {
    struct LogicalLayout;
    impl DocumentLayout for LogicalLayout {
        fn height(&self, _: &PageViewModel, _: usize) -> u16 {
            1
        }

        fn matches(&self, _: &PageViewModel, _: usize, _: &regex::Regex) -> bool {
            false
        }
    }
    let mut page = PageViewModel::new(
        Rc::new(LogicalLayout),
        Arc::new(crate::config::init_test_config().unwrap()),
        (80, 10),
        Box::new(|| {
            Ok((1..=3)
                .map(|id| Item {
                    id,
                    data: ItemData::Raw(id.to_string()),
                    ..Default::default()
                })
                .collect())
        }),
    )
    .unwrap();
    for (op, expected) in [(Op::MoveDown, 2), (Op::MoveBottom, 3), (Op::MoveTop, 1)] {
        let action = op
            .implementation()
            .get_action(&page.get_selected_item().data)
            .unwrap();
        let Action::Page(step) = action else {
            panic!("page navigation must not require the application host")
        };
        step(&mut page).unwrap();
        assert_eq!(page.get_selected_item().id, expected);
    }
}

#[test]
fn typed_edit_dispatch_rejects_a_stale_source_before_staging() {
    use crate::repository::{
        diff::preview::PreviewSnapshot, git::mutation::WriteGuard, operations::EditRequest,
    };
    let mut ctx = TestContext::setup_clone("typed-action-stale-write");
    let mut app = ctx.init_app();
    let path = Path::new("initial-file");
    let context = ActionContext {
        guard: Some(WriteGuard::Snapshot(Arc::new(
            PreviewSnapshot::capture(&ctx.dir, path, 1024).unwrap(),
        ))),
    };
    std::fs::write(ctx.dir.join(path), "external edit\n").unwrap();
    let action = Action::Edit(EditRequest::StageFile(path.into()));
    assert!(app.execute_action(action, &mut ctx.term, &context).is_err());
    assert!(run(&ctx.dir, &["git", "diff", "--cached"]).is_empty());
    assert_eq!(
        std::fs::read_to_string(ctx.dir.join(path)).unwrap(),
        "external edit\n"
    );
}

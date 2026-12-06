//! Project handler metadata once before painting; UI consumes values only.
use crate::{
    ops::command::Menu,
    ops::command::Op,
    view_model::{
        TuiViewModel,
        commands::{CommandInfo, CommandPresentation},
    },
};
use std::collections::BTreeSet;

pub(crate) fn project(state: &TuiViewModel, repository: &git2::Repository) -> CommandPresentation {
    let menu = state
        .pending_menu()
        .as_ref()
        .map_or(Menu::Root, |pending| pending.menu);
    let binding_menu = if menu == Menu::Help { Menu::Root } else { menu };
    // Project only the visible command surface. Root bindings can contain
    // network handlers whose labels read repository metadata; hidden workflows
    // must not incur that work on every normal document frame.
    let mut operations = BTreeSet::from([Op::Quit]);
    if state.config().general.legacy_ui || state.workflow_panel_open() {
        operations.extend(state.config().bindings.list(&menu).map(|b| b.op.clone()));
        // Argument prefixes also use the command panel while a multi-key
        // binding is incomplete; list() intentionally excludes those entries.
        operations.extend(
            state
                .config()
                .bindings
                .match_bindings(&binding_menu, &[])
                .map(|b| b.op.clone()),
        );
    } else if !state.pending_keys().is_empty() {
        let menu = if menu == Menu::Help { Menu::Root } else { menu };
        operations.extend(
            state
                .config()
                .bindings
                .match_bindings(&menu, state.pending_keys())
                .map(|b| b.op.clone()),
        );
    }
    let document = &state.page().get_selected_item().data;
    let workflow = state.action_target();
    let context = state.into();
    let entries = operations
        .into_iter()
        .map(|op| {
            let handler = op.clone().implementation();
            let document_available = handler.get_action(document).is_some();
            let workflow_available = if std::ptr::eq(document, workflow) {
                document_available
            } else {
                handler.get_action(workflow).is_some()
            };
            let info = CommandInfo {
                label: handler.display_in(&context, repository),
                targeted: handler.is_target_op(),
                document_available,
                workflow_available,
            };
            (op, info)
        })
        .collect();
    CommandPresentation {
        entries,
        context_actions: super::context_actions::display_hints(state),
        workflow_target: if state.workflow_panel_open() {
            target_lines(state, repository)
        } else {
            vec![]
        },
    }
}

fn target_lines(state: &TuiViewModel, repository: &git2::Repository) -> Vec<String> {
    use crate::ops::command::Menu;
    let pending = state.pending_menu().as_ref().unwrap();
    if pending.menu == Menu::Repository {
        return state.repository_info().lines();
    }
    if matches!(pending.menu, Menu::Push | Menu::Fetch) {
        let push = pending.menu == Menu::Push;
        let (branch, remote) = crate::ops::transfer_endpoints(&state.into(), repository, push);
        let remote = remote.unwrap_or_else(|| "choose remote".into());
        return if push {
            vec![format!("Source: {branch}"), format!("Target: {remote}")]
        } else {
            vec![format!("Source: {remote}"), format!("Target: {branch}")]
        };
    }
    if pending.menu == Menu::Commit {
        return vec!["Scope: complete index (all staged changes)".into()];
    }
    vec![format!("Scope: {}", state.page().current_group_name())]
}

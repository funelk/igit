//! Contextual business actions shared by footer rendering and normal-mode input.
use crate::view_model::commands::CommandHint as Hint;
use crate::{
    ops::command::Menu, ops::command::Op, view_model::TuiViewModel,
    view_model::document::item::ItemData,
};

// Keep the action layout stable while the same target is revalidated. Only
// availability changes; rendering must not fall back to unrelated base controls.
pub(crate) fn display_hints(state: &TuiViewModel) -> Vec<Hint> {
    let context = state.into();
    let page = state.page();
    let target = &page.get_selected_item().data;
    let current = page.target_current() && !state.command_running();
    let mut actions = Vec::new();
    let mut add = |title: &str, op: Op, menu: Menu, enabled: bool| {
        if op.clone().implementation().get_action(target).is_some()
            && let (Some(key), Some(keys)) = (
                state.config().bindings.shortcut_in(&menu, &op),
                state.config().bindings.first_keys(&menu, &op),
            )
        {
            actions.push(Hint {
                title: title.trim_end_matches('…').into(),
                key,
                keys,
                op,
                enabled,
            });
        }
    };
    match target {
        ItemData::GraphMore | ItemData::RefsMore { .. } => {
            add("Load more", Op::Show, Menu::Root, true)
        }
        ItemData::ChangeBlock { .. }
        | ItemData::Directory { .. }
        | ItemData::ChangesDirectory { .. }
        | ItemData::AllChanges(_)
        | ItemData::LazyFile { .. }
        | ItemData::Delta { .. }
        | ItemData::Untracked(_)
        | ItemData::UntrackedLine { .. }
        | ItemData::UntrackedDirectory { .. }
        | ItemData::Hunk { .. }
        | ItemData::HunkLine { .. }
        | ItemData::AllUnstaged(_)
        | ItemData::AllStaged(_)
        | ItemData::AllUntracked(_)
            if page.group_loaded_nonempty() =>
        {
            let mut title = Op::ToggleStage.implementation().display(&context);
            if matches!(target, ItemData::ChangeBlock { .. }) {
                title.push_str(" block");
            } else if matches!(target, ItemData::Hunk { .. }) {
                title.push_str(" hunk");
            } else if matches!(target, ItemData::HunkLine { .. }) {
                title.push_str(" line");
            }
            add(&title, Op::ToggleStage, Menu::Root, current);
            if matches!(target, ItemData::Untracked(path) if !crate::repository::status::is_directory_hint(path))
            {
                add("Preview", Op::Show, Menu::Root, true);
            }
            add(
                if matches!(
                    target,
                    ItemData::Untracked(_)
                        | ItemData::UntrackedDirectory { .. }
                        | ItemData::UntrackedLine { .. }
                ) {
                    if matches!(target, ItemData::UntrackedLine { .. }) {
                        "Delete file"
                    } else {
                        "Delete"
                    }
                } else if matches!(target, ItemData::Directory { staged: true, .. }) {
                    "Discard index/worktree…"
                } else if matches!(target, ItemData::ChangeBlock { .. }) {
                    "Discard block"
                } else if matches!(target, ItemData::Hunk { .. }) {
                    "Discard hunk"
                } else if matches!(target, ItemData::HunkLine { .. }) {
                    "Discard line"
                } else {
                    "Discard"
                },
                Op::Discard,
                Menu::Root,
                current,
            );
            if matches!(
                target,
                ItemData::ChangeBlock { .. } | ItemData::Hunk { .. } | ItemData::HunkLine { .. }
            ) {
                add("Prev block", Op::PreviousBlock, Menu::Root, true);
                add("Next block", Op::NextBlock, Menu::Root, true);
                if matches!(target, ItemData::HunkLine { .. })
                    && page.review_block_target().is_some()
                {
                    add(
                        &Op::ToggleStageBlock.implementation().display(&context),
                        Op::ToggleStageBlock,
                        Menu::Root,
                        current,
                    );
                    add("Discard block", Op::DiscardBlock, Menu::Root, current);
                }
            }
            if !matches!(
                target,
                ItemData::ChangeBlock { .. } | ItemData::Hunk { .. } | ItemData::HunkLine { .. }
            ) {
                add(
                    "Commit index…",
                    Op::OpenMenu(Menu::Commit),
                    Menu::Root,
                    current,
                );
                add(
                    "Stash scope…",
                    Op::OpenMenu(Menu::Stash),
                    Menu::Root,
                    current,
                );
            }
        }
        ItemData::Reference {
            kind: crate::repository::refs::Reference::Head(_),
            ..
        } => {
            add(
                "Push branch…",
                Op::OpenMenu(Menu::Push),
                Menu::Root,
                current,
            );
            add(
                "Fetch upstream…",
                Op::OpenMenu(Menu::Fetch),
                Menu::Root,
                current,
            );
            add("Show", Op::Show, Menu::Root, true);
            add("Copy branch", Op::CopyHash, Menu::Root, true);
        }
        ItemData::Reference {
            kind: crate::repository::refs::Reference::Remote(_),
            ..
        } => {
            add(
                "Fetch branch…",
                Op::OpenMenu(Menu::Fetch),
                Menu::Root,
                current,
            );
            add("Show", Op::Show, Menu::Root, true);
            add("Copy branch", Op::CopyHash, Menu::Root, true);
        }
        ItemData::Commit { .. } | ItemData::Reference { .. } => {
            add("Show", Op::Show, Menu::Root, true);
            add(
                &Op::CopyHash.implementation().display(&context),
                Op::CopyHash,
                Menu::Root,
                true,
            );
            add("Revert…", Op::OpenMenu(Menu::Revert), Menu::Root, current);
            add(
                "Reset HEAD…",
                Op::OpenMenu(Menu::Reset),
                Menu::Root,
                current,
            );
            add(
                "Cherry-pick…",
                Op::OpenMenu(Menu::CherryPick),
                Menu::Root,
                current,
            );
        }
        ItemData::Stash { .. } => {
            add("Show", Op::Show, Menu::Root, true);
            add("Apply…", Op::StashApply, Menu::Stash, current);
            add("Pop…", Op::StashPop, Menu::Stash, current);
            add("Drop…", Op::StashDrop, Menu::Stash, current);
        }
        ItemData::GroupTitle {
            name: "Stashes",
            count: Some(_),
        } => add(
            "Stash scope…",
            Op::OpenMenu(Menu::Stash),
            Menu::Root,
            current,
        ),
        ItemData::Error(_) => add("Retry", Op::Refresh, Menu::Root, !state.command_running()),
        _ => (),
    }
    // Status transfers address the current branch regardless of the selected group.
    // Keep established item shortcuts (notably stash Pop) when a key is occupied.
    if page.content.status().is_some()
        && !matches!(
            target,
            ItemData::Raw(_)
                | ItemData::Header(
                    crate::view_model::document::item::SectionHeader::OnBranch(_)
                        | crate::view_model::document::item::SectionHeader::NoBranch
                )
        )
    {
        for (title, menu) in [
            ("Push current branch", Menu::Push),
            ("Fetch current branch", Menu::Fetch),
        ] {
            let op = Op::OpenMenu(menu);
            if actions.iter().any(|h| h.op == op) {
                continue;
            }
            if let (Some(key), Some(keys)) = (
                state.config().bindings.shortcut(&op),
                state.config().bindings.first_keys(&Menu::Root, &op),
            ) && !actions.iter().any(|h| h.keys == keys)
            {
                actions.push(Hint {
                    title: title.into(),
                    key,
                    keys,
                    op,
                    enabled: !state.command_running(),
                });
            }
        }
    }
    actions
}

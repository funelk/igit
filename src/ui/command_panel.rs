//! A prefix-key overlay built from the same bindings that dispatch commands.
use crate::{ops::command::Menu, ops::command::Op, view_model::TuiViewModel};
use crossterm::event::{KeyCode, KeyModifiers};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandSection {
    Modes,
    Pages,
    Files,
    Diff,
    Folding,
    Groups,
    Actions,
}
impl CommandSection {
    pub const ALL: [Self; 7] = [
        Self::Modes,
        Self::Pages,
        Self::Files,
        Self::Diff,
        Self::Folding,
        Self::Groups,
        Self::Actions,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Modes => "Modes",
            Self::Pages => "Pages",
            Self::Files => "File display",
            Self::Diff => "Diff",
            Self::Folding => "Folding",
            Self::Groups => "Groups",
            Self::Actions => "Actions",
        }
    }
}
pub(crate) struct Hint {
    pub(crate) key: (KeyModifiers, KeyCode),
    pub(crate) label: String,
    pub(crate) enabled: bool,
    pub(crate) group: bool,
    pub(super) section: CommandSection,
    pub(crate) selected: bool,
}

pub(crate) fn hints(state: &TuiViewModel) -> Vec<Hint> {
    let menu = state.pending_menu().as_ref().map_or(Menu::Root, |m| {
        if m.menu == Menu::Help {
            Menu::Root
        } else {
            m.menu
        }
    });
    let prefix = state.pending_keys();
    let mut hints: Vec<Hint> = vec![];
    if state.config().bindings.is_mode_root(prefix, &Op::KeyMenu) {
        for action in state
            .commands()
            .context_actions
            .iter()
            .filter(|action| action.enabled)
            .cloned()
        {
            if let [key] = action.keys.as_slice() {
                hints.push(Hint {
                    key: *key,
                    label: action.title,
                    enabled: true,
                    group: false,
                    section: CommandSection::Actions,
                    selected: false,
                });
            }
        }
    }
    for binding in state.config().bindings.match_bindings(&menu, prefix) {
        // Prefer direct View aliases in the directory while retaining old key paths.
        if state.config().bindings.is_mode_root(prefix, &Op::ViewMenu)
            && binding.keys.len() > prefix.len() + 1
            && state
                .config()
                .bindings
                .match_bindings(&menu, prefix)
                .any(|b| b.op == binding.op && b.keys.len() == prefix.len() + 1)
        {
            continue;
        }
        let Some(&key) = binding.keys.get(prefix.len()) else {
            continue;
        };
        let focus_index = match binding.op {
            Op::FocusGroup1 => Some(0),
            Op::FocusGroup2 => Some(1),
            Op::FocusGroup3 => Some(2),
            Op::FocusGroup4 => Some(3),
            Op::FocusGroup5 => Some(4),
            _ => None,
        };
        if focus_index.is_some_and(|index| {
            state
                .pages()
                .last()
                .unwrap()
                .focus_group_name(index)
                .is_none()
        }) {
            continue;
        }
        let group = binding.keys.len() > prefix.len() + 1;
        let view_choice = matches!(binding.op, Op::TreeMode | Op::ListMode | Op::GroupFilesOnly);
        let diff_choice = matches!(binding.op, Op::DiffHunks | Op::DiffFull);
        let layout_choice = matches!(binding.op, Op::DiffUnified | Op::DiffSideBySide);
        let side_choice = matches!(binding.op, Op::DiffOldSide | Op::DiffNewSide);
        let enabled = (!layout_choice || state.page().wrap_supported())
            && (!side_choice || state.page().side_by_side)
            && (binding.op != Op::ToggleWrap || state.page().wrap_supported())
            && (!diff_choice || state.page().diff_mode_supported())
            && (!view_choice || state.page().view_supported())
            && state.commands().get(&binding.op).document_available;
        if let Some(hint) = hints.iter_mut().find(|h| h.key == key) {
            hint.enabled |= enabled;
            continue;
        }
        let label = if group {
            let mut child = prefix.to_vec();
            child.push(key);
            let ops: Vec<_> = state
                .config()
                .bindings
                .match_bindings(&menu, &child)
                .map(|b| &b.op)
                .collect();
            if ops.contains(&&Op::ViewMenu) {
                "View / folding".into()
            } else if ops.contains(&&Op::GroupMenu) {
                "Group".into()
            } else if ops.iter().any(|op| {
                matches!(
                    op,
                    Op::CollapseAll | Op::ExpandAll | Op::FilesOnly | Op::GraphAll
                )
            }) {
                "All groups".into()
            } else if ops.iter().any(|op| {
                matches!(
                    op,
                    Op::DiffHunks | Op::DiffFull | Op::DiffUnified | Op::DiffSideBySide
                )
            }) {
                "Diff mode".into()
            } else if ops
                .iter()
                .any(|op| matches!(op, Op::ToggleStageBlock | Op::DiscardBlock))
            {
                "Block actions".into()
            } else if ops.iter().any(|op| {
                matches!(
                    op,
                    Op::MoveUpLine | Op::MoveDownLine | Op::HalfPageUp | Op::HalfPageDown
                )
            }) {
                "Navigation".into()
            } else if ops
                .iter()
                .any(|op| matches!(op, Op::CollapseGroup | Op::ExpandGroup | Op::GroupFilesOnly))
            {
                "Current group".into()
            } else {
                "More commands".into()
            }
        } else if let Op::OpenMenu(menu) = binding.op {
            format!("{menu}")
        } else {
            state.commands().get(&binding.op).label.clone()
        };
        hints.push(Hint {
            key,
            label,
            enabled,
            group,
            section: section(&binding.op),
            selected: match binding.op {
                Op::TreeMode => state.page().current_tree(),
                Op::ListMode => !state.page().current_tree(),
                Op::DiffHunks => !state.page().full_diff(),
                Op::DiffFull => state.page().full_diff(),
                Op::DiffUnified => !state.page().side_by_side,
                Op::DiffSideBySide => state.page().side_by_side,
                _ => false,
            } && enabled
                && !group,
        });
    }
    hints
}

fn section(op: &Op) -> CommandSection {
    match op {
        Op::ShowStatus | Op::ShowRefs | Op::Graph | Op::GraphAll | Op::Blame => {
            CommandSection::Pages
        }
        Op::TreeMode | Op::ListMode | Op::ToggleWrap | Op::ToggleLineNumbers => {
            CommandSection::Files
        }
        Op::CollapseGroup
        | Op::ExpandGroup
        | Op::GroupFilesOnly
        | Op::CollapseAll
        | Op::ExpandAll
        | Op::FilesOnly
        | Op::ToggleSection => CommandSection::Folding,
        Op::DiffHunks
        | Op::DiffFull
        | Op::DiffUnified
        | Op::DiffSideBySide
        | Op::DiffOldSide
        | Op::DiffNewSide => CommandSection::Diff,
        Op::ViewMenu | Op::GroupMenu | Op::KeyMenu | Op::OpenMenu(_) => CommandSection::Modes,
        Op::NextGroup
        | Op::PrevGroup
        | Op::Refresh
        | Op::RefreshAll
        | Op::FocusRepository
        | Op::FocusGroup1
        | Op::FocusGroup2
        | Op::FocusGroup3
        | Op::FocusGroup4
        | Op::FocusGroup5 => CommandSection::Groups,
        _ => CommandSection::Actions,
    }
}

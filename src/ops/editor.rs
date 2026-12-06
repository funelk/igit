use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::view_model::groups::StatusGroup;
use crate::{view_model::document::item::ItemData, view_model::page::NavMode};

pub(crate) struct Quit;
impl OpTrait for Quit {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::Quit)
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        if state.legacy_ui {
            "Quit/Close"
        } else {
            "Quit"
        }
        .into()
    }
}

pub(crate) struct OpenMenu(pub crate::ops::command::Menu);
impl OpTrait for OpenMenu {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::OpenMenu(self.0))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Submenu".into()
    }
}

pub(crate) struct Refresh;
impl OpTrait for Refresh {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| page.refresh_group()))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Refresh".into()
    }
}

pub(crate) struct ToggleArg(pub String);
impl OpTrait for ToggleArg {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::ToggleArg(self.0.clone()))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        self.0.clone()
    }
}

pub(crate) struct ToggleSection;
impl OpTrait for ToggleSection {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        if target.is_section() {
            Some(Action::page(|page| {
                page.toggle_section()?;
                Ok(())
            }))
        } else {
            None
        }
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        if state.collapsed {
            "Unfold".into()
        } else {
            "Fold".into()
        }
    }
}

pub(crate) struct MoveUp;
impl OpTrait for MoveUp {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.select_previous(NavMode::Normal);
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Up".into()
    }
}

pub(crate) struct MoveDown;
impl OpTrait for MoveDown {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.select_next(NavMode::Normal);
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Down".into()
    }
}

pub(crate) struct MoveDownLine;
impl OpTrait for MoveDownLine {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.select_next(NavMode::IncludeSubLines);
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Down line".into()
    }
}

pub(crate) struct MoveUpLine;
impl OpTrait for MoveUpLine {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.select_previous(NavMode::IncludeSubLines);
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Up line".into()
    }
}

pub(crate) struct MoveToViewportLine(pub usize);
impl OpTrait for MoveToViewportLine {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        let viewport_line = self.0;
        Some(Action::page(move |page| {
            page.move_cursor_to_viewport_line(viewport_line);
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Move to line".into()
    }
}

pub(crate) struct MoveNextSection;
impl OpTrait for MoveNextSection {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            let depth = page.get_selected_item().depth;
            page.select_next(NavMode::Siblings { depth });
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Next section".into()
    }
}

pub(crate) struct MovePrevSection;
impl OpTrait for MovePrevSection {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            let depth = page.get_selected_item().depth;
            page.select_previous(NavMode::Siblings { depth });
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Prev section".into()
    }
}

pub(crate) struct MoveParentSection;
impl OpTrait for MoveParentSection {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            let depth = page.get_selected_item().depth.saturating_sub(1);
            page.select_previous(NavMode::Siblings { depth });
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Parent section".into()
    }
}

pub(crate) struct HalfPageUp;
impl OpTrait for HalfPageUp {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.scroll_view_half_page_up();
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Scroll half page up".into()
    }
}

pub(crate) struct HalfPageDown;
impl OpTrait for HalfPageDown {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.scroll_view_half_page_down();
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Scroll half page down".into()
    }
}

pub(crate) struct ScrollViewUp;
impl OpTrait for ScrollViewUp {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::ScrollView { down: false })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Scroll view up".into()
    }
}

pub(crate) struct ScrollViewDown;
impl OpTrait for ScrollViewDown {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::ScrollView { down: true })
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Scroll view down".into()
    }
}

pub(crate) struct MoveTop;
impl OpTrait for MoveTop {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.move_cursor_to_top();
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Top".into()
    }
}

pub(crate) struct MoveBottom;
impl OpTrait for MoveBottom {
    fn get_action(&self, _target: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.move_cursor_to_bottom();
            Ok(())
        }))
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Bottom".into()
    }
}

pub(crate) struct Fold(pub crate::view_model::page::FoldMode, pub bool);
impl OpTrait for Fold {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let (mode, group) = (self.0, self.1);
        Some(Action::page(move |page| {
            page.fold(mode, group);
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        match self.0 {
            crate::view_model::page::FoldMode::Files => "Files only".into(),
            mode => format!(
                "{} {}",
                if matches!(mode, crate::view_model::page::FoldMode::Collapsed) {
                    "Collapse"
                } else {
                    "Expand"
                },
                if self.1 { "group" } else { "all" }
            ),
        }
    }
}

/// Deprecated configuration alias. Prefer explicit TreeMode/ListMode actions;
/// retained for upstream custom keymaps.
pub(crate) struct ToggleTree;
impl OpTrait for ToggleTree {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.toggle_tree();
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Tree / List".into()
    }
}

pub(crate) struct KeyMenu;
impl OpTrait for KeyMenu {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::EnterMode(super::Op::KeyMenu))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Commands".into()
    }
}

pub(crate) struct SwitchGroup(pub bool);
impl OpTrait for SwitchGroup {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let previous = self.0;
        Some(Action::page(move |page| {
            page.switch_group(previous);
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        if self.0 {
            "Previous group"
        } else {
            "Next group"
        }
        .into()
    }
}
pub(crate) struct SetFold(pub bool);
impl OpTrait for SetFold {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let collapsed = self.0;
        Some(Action::page(move |page| {
            page.set_fold(collapsed);
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        if self.0 { "Collapse" } else { "Expand" }.into()
    }
}
pub(crate) struct ToggleStage;
impl OpTrait for ToggleStage {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let staged = match target {
            ItemData::AllStaged(_) => true,
            ItemData::LazyFile { key, .. } => key.is_staged(),
            ItemData::ChangeBlock { diff, .. } => {
                matches!(
                    diff.diff_type,
                    crate::repository::diff::DiffType::IndexToTree
                )
            }
            ItemData::Directory { staged, .. } => *staged,
            ItemData::Delta { diff, .. }
            | ItemData::Hunk { diff, .. }
            | ItemData::HunkLine { diff, .. } => {
                matches!(
                    diff.diff_type,
                    crate::repository::diff::DiffType::IndexToTree
                )
            }
            ItemData::AllChanges(_)
            | ItemData::ChangesDirectory { .. }
            | ItemData::AllUnstaged(_)
            | ItemData::AllUntracked(_)
            | ItemData::Untracked(_)
            | ItemData::UntrackedLine { .. }
            | ItemData::UntrackedDirectory { .. } => false,
            _ => return None,
        };
        if staged {
            super::unstage::Unstage.get_action(target)
        } else {
            super::stage::Stage.get_action(target)
        }
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        match state.selected {
            ItemData::UntrackedLine { .. } => "Add file",
            ItemData::Untracked(_)
            | ItemData::UntrackedDirectory { .. }
            | ItemData::AllUntracked(_) => "Add",
            ItemData::AllStaged(_) => "Unstage",
            ItemData::ChangeBlock { diff, .. }
                if matches!(
                    diff.diff_type,
                    crate::repository::diff::DiffType::IndexToTree
                ) =>
            {
                "Unstage"
            }
            ItemData::LazyFile { key, .. } if key.is_staged() => "Unstage",
            ItemData::Directory { staged: true, .. } => "Unstage",
            ItemData::Delta { diff, .. }
            | ItemData::Hunk { diff, .. }
            | ItemData::HunkLine { diff, .. }
                if matches!(
                    diff.diff_type,
                    crate::repository::diff::DiffType::IndexToTree
                ) =>
            {
                "Unstage"
            }
            _ => "Stage",
        }
        .into()
    }
}

pub(crate) struct ViewMenu;
impl OpTrait for ViewMenu {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::EnterMode(super::Op::ViewMenu))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "View Mode".into()
    }
}
pub(crate) struct TreeMode(pub bool);
impl OpTrait for TreeMode {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let tree = self.0;
        Some(Action::page(move |page| {
            page.set_tree(tree);
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        if self.0 { "Tree mode" } else { "List mode" }.into()
    }
}
pub(crate) struct FoldToggle;
impl OpTrait for FoldToggle {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            let collapse = !page.is_collapsed(page.get_selected_item());
            page.set_fold(collapse);
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Toggle".into()
    }
}

pub(crate) struct RefreshAll;
impl OpTrait for RefreshAll {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::RefreshAll)
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Refresh all groups".into()
    }
}
pub(crate) struct GroupMenu;
impl OpTrait for GroupMenu {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::EnterMode(super::Op::GroupMenu))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Group".into()
    }
}
pub(crate) struct FocusGroup(pub usize);
impl OpTrait for FocusGroup {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let index = self.0;
        Some(Action::page(move |page| {
            page.focus_group(index);
            Ok(())
        }))
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        state
            .groups
            .get(self.0)
            .copied()
            .flatten()
            .unwrap_or("Unavailable group")
            .into()
    }
}

pub(crate) struct DiffMode(pub bool);
impl OpTrait for DiffMode {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let full = self.0;
        Some(Action::page(move |page| {
            page.set_full_diff(full);
            Ok(())
        }))
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        let label = if self.0 {
            "Full-file diff"
        } else {
            "Hunk diff"
        };
        format!(
            "{label}{}",
            if state.full_diff == self.0 {
                " ✓"
            } else {
                ""
            }
        )
    }
}

/// Return to the existing status page instead of rebuilding it.
pub(crate) struct ShowStatus;
impl OpTrait for ShowStatus {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::ShowStatus)
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Status".into()
    }
}

pub(crate) struct ToggleLineNumbers;
impl OpTrait for ToggleLineNumbers {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.toggle_line_numbers();
            Ok(())
        }))
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        format!(
            "Unified line numbers: {}",
            if state.line_numbers { "On" } else { "Off" }
        )
    }
}

pub(crate) struct ToggleWrap;
impl OpTrait for ToggleWrap {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::page(|page| {
            page.toggle_wrap();
            Ok(())
        }))
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        format!(
            "Long lines: {}",
            if state.wrap_lines { "Wrap" } else { "Ellipsis" }
        )
    }
}
pub(crate) struct ReviewJump(pub bool, pub bool);
impl OpTrait for ReviewJump {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::ReviewJump {
            previous: self.0,
            file: self.1,
        })
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        format!(
            "{} {}",
            if self.0 { "Previous" } else { "Next" },
            if self.1 { "file" } else { "block" }
        )
    }
}
/// Explicit whole-hunk operations retain their scope. Block actions are
/// separate and must not widen that scope.
pub(crate) struct HunkAction(pub bool);
impl OpTrait for HunkAction {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        if !matches!(target, ItemData::Hunk { .. } | ItemData::HunkLine { .. }) {
            return None;
        }
        Some(Action::ReviewMutation {
            discard: self.0,
            hunk: true,
        })
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        if self.0 {
            "Discard hunk".into()
        } else {
            format!(
                "{} hunk",
                super::Op::ToggleStage.implementation().display(state)
            )
        }
    }
}

pub(crate) struct BlockAction(pub bool);
impl OpTrait for BlockAction {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        if !matches!(
            target,
            ItemData::ChangeBlock { .. } | ItemData::HunkLine { .. }
        ) {
            return None;
        }
        Some(Action::ReviewMutation {
            discard: self.0,
            hunk: false,
        })
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        if self.0 {
            "Discard block".into()
        } else {
            format!(
                "{} block",
                super::Op::ToggleStage.implementation().display(state)
            )
        }
    }
}

pub(crate) struct ReviewLayout(pub bool);
impl OpTrait for ReviewLayout {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let split = self.0;
        Some(Action::page(move |page| {
            if page.wrap_supported() {
                page.set_review_layout(split);
            }
            Ok(())
        }))
    }

    fn display(&self, state: &CommandContext<'_>) -> String {
        format!(
            "{}{}",
            if self.0 { "Side-by-side" } else { "Unified" },
            if state.side_by_side == self.0 {
                " ✓"
            } else {
                ""
            }
        )
    }
}

pub(crate) struct ReviewSide(pub bool);
impl OpTrait for ReviewSide {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let new = self.0;
        Some(Action::page(move |page| {
            if !new && !page.side_by_side {
                let depth = page.get_selected_item().depth.saturating_sub(1);
                page.select_previous(NavMode::Siblings { depth });
            } else {
                page.select_review_side(new);
            }
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        if self.0 { "New side" } else { "Old side" }.into()
    }
}

pub(crate) struct FocusRepository;
impl OpTrait for FocusRepository {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::OpenRepository)
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Repository info".into()
    }
}
pub(crate) struct RefreshRepository;
impl OpTrait for RefreshRepository {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        Some(Action::RefreshRepository)
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        "Refresh repository info".into()
    }
}

/// Compatibility bindings keep their semantic destination on either Status model.
pub(crate) struct FocusSemanticGroup(pub StatusGroup, pub StatusGroup);
impl OpTrait for FocusSemanticGroup {
    fn get_action(&self, _: &ItemData) -> Option<Action> {
        let (legacy, modern) = (self.0, self.1);
        Some(Action::page(move |page| {
            page.focus_semantic_group(legacy, modern);
            Ok(())
        }))
    }

    fn display(&self, _: &CommandContext<'_>) -> String {
        self.1.label().into()
    }
}

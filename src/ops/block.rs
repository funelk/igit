//! Exact continuous change ranges, with frozen scope and fresh-preview checks.
use crate::repository::operations::{PatchOperation, PatchSelection};
use crate::{Action, repository::diff::DiffType, view_model::document::item::ItemData};
#[derive(Clone, Copy)]
pub(crate) enum Mutation {
    Stage,
    Unstage,
    Discard,
}
pub(crate) fn action(target: &ItemData, mutation: Mutation) -> Option<Action> {
    let ItemData::ChangeBlock {
        diff,
        file_i,
        block,
    } = target
    else {
        return None;
    };
    let staged = matches!(diff.diff_type, DiffType::IndexToTree);
    if block.lines.is_empty() {
        return None;
    }
    let selection = PatchSelection::Lines {
        file: *file_i,
        hunk: block.hunk,
        lines: block.lines.clone(),
    };
    let header = &diff.file_diffs[*file_i].header;
    let path = if matches!(
        header.status,
        crate::repository::diff::patch::Status::Deleted
    ) {
        header.old_file.fmt(&diff.text)
    } else {
        header.new_file.fmt(&diff.text)
    };
    let label = format!(
        "{} · {}",
        block.label(),
        crate::utils::display::display_text(&path)
    );
    let source = diff.clone();
    let operation = match mutation {
        Mutation::Stage => PatchOperation::Stage,
        Mutation::Unstage => PatchOperation::Unstage,
        Mutation::Discard if staged => PatchOperation::DiscardIndexAndWorktree,
        Mutation::Discard => PatchOperation::DiscardWorktree,
    };
    Some(Action::Block {
        source,
        selection,
        operation,
        label,
    })
}

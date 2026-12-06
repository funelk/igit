use super::OpTrait;
use crate::ops::CommandContext;
use crate::repository::operations::{EditRequest, PatchOperation, PatchSelection};
use crate::{Action, view_model::document::item::ItemData};

pub(crate) struct Apply;
impl OpTrait for Apply {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let action = match target {
            ItemData::LazyFile { key, .. } => {
                super::load_file_action(key.clone(), super::Op::Apply)
            }
            ItemData::Stash { stash_ref, .. } => apply_stash(stash_ref.clone()),
            ItemData::Delta { diff, file_i, .. } => Action::Patch {
                source: diff.clone(),
                selection: PatchSelection::File(*file_i),
                operation: PatchOperation::Apply,
            },
            ItemData::Hunk {
                diff,
                file_i,
                hunk_i,
            } => Action::Patch {
                source: diff.clone(),
                selection: PatchSelection::Hunk {
                    file: *file_i,
                    hunk: *hunk_i,
                },
                operation: PatchOperation::Apply,
            },
            ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                ..
            } => Action::Patch {
                source: diff.clone(),
                selection: PatchSelection::Lines {
                    file: *file_i,
                    hunk: *hunk_i,
                    lines: *line_i..*line_i + 1,
                },
                operation: PatchOperation::Apply,
            },
            _ => return None,
        };

        Some(action)
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Apply".into()
    }
}

fn apply_stash(reference: String) -> Action {
    Action::Edit(EditRequest::ApplyStash(reference))
}

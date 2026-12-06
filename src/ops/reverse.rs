use super::OpTrait;
use crate::ops::CommandContext;
use crate::repository::operations::{PatchOperation, PatchSelection};
use crate::{Action, view_model::document::item::ItemData};

pub(crate) struct Reverse;
impl OpTrait for Reverse {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        let action = match target {
            ItemData::LazyFile { key, .. } => {
                super::load_file_action(key.clone(), super::Op::Reverse)
            }
            ItemData::Delta { diff, file_i, .. } => Action::Patch {
                source: diff.clone(),
                selection: PatchSelection::File(*file_i),
                operation: PatchOperation::Reverse,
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
                operation: PatchOperation::Reverse,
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
                operation: PatchOperation::Reverse,
            },
            _ => return None,
        };

        Some(action)
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Reverse".into()
    }
}

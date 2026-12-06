use super::OpTrait;
use crate::ops::CommandContext;
use crate::repository::operations::{EditRequest, PatchOperation, PatchSelection, PathOperation};
use crate::{Action, repository::diff::patch::Status, view_model::document::item::ItemData};
use std::path::PathBuf;

pub(crate) struct Unstage;
impl OpTrait for Unstage {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        if matches!(target, ItemData::ChangeBlock { .. }) {
            return super::block::action(target, super::block::Mutation::Unstage);
        }
        let action = match target {
            ItemData::LazyFile { key, .. } => unstage_file(key.path.clone()),
            ItemData::Directory {
                paths,
                staged: true,
                ..
            } => Action::Paths {
                operation: PathOperation::Unstage,
                paths: paths.clone(),
            },
            ItemData::AllStaged(_) => unstage_staged(),
            ItemData::Delta { diff, file_i, .. } => {
                let diff_header = &diff.file_diffs[*file_i].header;
                let file_path = match diff_header.status {
                    Status::Deleted => &diff_header.old_file,
                    _ => &diff_header.new_file,
                };

                unstage_file(file_path.fmt(&diff.text).into_owned().into())
            }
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
                operation: PatchOperation::Unstage,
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
                operation: PatchOperation::Unstage,
            },
            _ => return None,
        };

        Some(action)
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Unstage".into()
    }
}

fn unstage_staged() -> Action {
    Action::Edit(EditRequest::UnstageAll)
}

fn unstage_file(file: PathBuf) -> Action {
    Action::Edit(EditRequest::UnstageFile(file))
}

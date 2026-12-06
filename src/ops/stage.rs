use super::OpTrait;
use crate::ops::CommandContext;
use crate::repository::operations::{EditRequest, PatchOperation, PatchSelection, PathOperation};
use crate::{
    Action, repository::diff::patch::Status, view_model::document::diff::DiffPresentation,
    view_model::document::item::ItemData,
};
use std::{ffi::OsString, rc::Rc};

pub(crate) struct Stage;
impl OpTrait for Stage {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        if matches!(target, ItemData::ChangeBlock { .. }) {
            return super::block::action(target, super::block::Mutation::Stage);
        }
        let action = match target {
            ItemData::LazyFile { key, .. } => stage_file(key.path.clone().into_os_string()),
            ItemData::Directory {
                paths,
                staged: false,
                ..
            } => stage_shared_paths(paths.clone()),
            ItemData::UntrackedDirectory { paths, .. } => stage_shared_paths(paths.clone()),
            ItemData::AllChanges(paths) | ItemData::ChangesDirectory { paths, .. } => {
                stage_changes(paths.clone())
            }
            ItemData::AllUnstaged(_) => stage_unstaged(),
            ItemData::AllUntracked(untracked) => stage_untracked(untracked.clone()),
            ItemData::UntrackedLine { preview, .. } => {
                stage_file(preview.file.path.clone().into_os_string())
            }
            ItemData::Untracked(u) => stage_file(u.into()),
            ItemData::Delta { diff, file_i, .. } => {
                let diff_header = &diff.file_diffs[*file_i].header;
                let file_path = match diff_header.status {
                    Status::Deleted => &diff_header.old_file,
                    _ => &diff_header.new_file,
                };
                stage_file(file_path.fmt(&diff.text).into_owned().into())
            }
            ItemData::Hunk {
                diff,
                file_i,
                hunk_i,
            } => stage_patch(Rc::clone(diff), *file_i, *hunk_i),
            ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                ..
            } => stage_line(Rc::clone(diff), *file_i, *hunk_i, *line_i),
            _ => return None,
        };

        Some(action)
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Stage".into()
    }
}

fn stage_changes(paths: Rc<crate::repository::status::ChangePaths>) -> Action {
    Action::StageChanges(paths)
}

fn stage_shared_paths(paths: Rc<Vec<std::path::PathBuf>>) -> Action {
    Action::Paths {
        operation: PathOperation::Stage,
        paths,
    }
}

fn stage_unstaged() -> Action {
    Action::Edit(EditRequest::StageTracked)
}

fn stage_untracked(paths: Vec<std::path::PathBuf>) -> Action {
    Action::Edit(EditRequest::Paths {
        operation: PathOperation::Stage,
        paths,
    })
}

fn stage_file(file: OsString) -> Action {
    Action::Edit(EditRequest::StageFile(file.into()))
}

fn stage_patch(diff: Rc<DiffPresentation>, file: usize, hunk: usize) -> Action {
    Action::Patch {
        source: diff,
        selection: PatchSelection::Hunk { file, hunk },
        operation: PatchOperation::Stage,
    }
}

fn stage_line(diff: Rc<DiffPresentation>, file: usize, hunk: usize, line: usize) -> Action {
    Action::Patch {
        source: diff,
        selection: PatchSelection::Lines {
            file,
            hunk,
            lines: line..line + 1,
        },
        operation: PatchOperation::Stage,
    }
}

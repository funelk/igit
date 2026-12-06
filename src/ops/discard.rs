//! Capture destructive scopes; confirmation/execution belongs to Application.
use super::{Action, OpTrait};
use crate::ops::CommandContext;
use crate::{
    repository::{
        operations::PatchSelection,
        refs::Reference as Ref,
        status::{ChangePaths, FileKey},
    },
    view_model::document::{diff::DiffPresentation, item::ItemData},
};
use std::{path::PathBuf, rc::Rc};

pub(crate) enum DiscardRequest {
    Changes(Rc<ChangePaths>),
    File(FileKey),
    Directory {
        path: PathBuf,
        paths: Rc<Vec<PathBuf>>,
        staged: bool,
    },
    Branch(String),
    CleanFile(PathBuf),
    CleanDirectory {
        path: PathBuf,
        paths: Rc<Vec<PathBuf>>,
    },
    Patch {
        source: Rc<DiffPresentation>,
        selection: PatchSelection,
    },
}

pub(crate) struct Discard;
impl OpTrait for Discard {
    fn get_action(&self, target: &ItemData) -> Option<Action> {
        if matches!(target, ItemData::ChangeBlock { .. }) {
            return super::block::action(target, super::block::Mutation::Discard);
        }
        let request = match target {
            ItemData::AllChanges(paths) | ItemData::ChangesDirectory { paths, .. } => {
                DiscardRequest::Changes(paths.clone())
            }
            ItemData::LazyFile { key, .. } => DiscardRequest::File(key.clone()),
            ItemData::Directory {
                path,
                paths,
                staged,
            } => DiscardRequest::Directory {
                path: path.clone(),
                paths: paths.clone(),
                staged: *staged,
            },
            ItemData::Reference {
                kind: Ref::Head(branch),
                ..
            } => DiscardRequest::Branch(branch.clone()),
            ItemData::UntrackedLine { preview, .. } => {
                DiscardRequest::CleanFile(preview.file.path.clone())
            }
            ItemData::Untracked(file) => DiscardRequest::CleanFile(file.clone()),
            ItemData::UntrackedDirectory { path, paths } => DiscardRequest::CleanDirectory {
                path: path.clone(),
                paths: paths.clone(),
            },
            ItemData::Delta { diff, file_i, .. } => DiscardRequest::Patch {
                source: diff.clone(),
                selection: PatchSelection::File(*file_i),
            },
            ItemData::Hunk {
                diff,
                file_i,
                hunk_i,
            } => DiscardRequest::Patch {
                source: diff.clone(),
                selection: PatchSelection::Hunk {
                    file: *file_i,
                    hunk: *hunk_i,
                },
            },
            ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                ..
            } => DiscardRequest::Patch {
                source: diff.clone(),
                selection: PatchSelection::Lines {
                    file: *file_i,
                    hunk: *hunk_i,
                    lines: *line_i..*line_i + 1,
                },
            },
            _ => return None,
        };
        Some(Action::Discard(request))
    }

    fn is_target_op(&self) -> bool {
        true
    }

    fn display(&self, _state: &CommandContext<'_>) -> String {
        "Discard".into()
    }
}

#[cfg(test)]
mod tests {
    use super::{Discard, ItemData, Rc};
    use crate::ops::OpTrait;
    use crate::{application::Application, config::ConfirmDiscardOption, ops::ActionContext};
    use crate::{
        cli::Args,
        config,
        ui::term::{FrameBuffer, TermBackend},
    };
    use std::{fs, process::Command, sync::Arc};

    #[test]
    fn directory_never_confirmation_keeps_exact_selected_paths() {
        for staged in [false, true] {
            let dir = temp_dir::TempDir::new().unwrap();
            let git = |args: &[&str]| {
                let result = Command::new("git")
                    .current_dir(dir.path())
                    .args(args)
                    .output()
                    .unwrap();
                assert!(
                    result.status.success(),
                    "{}",
                    String::from_utf8_lossy(&result.stderr)
                );
                result.stdout
            };
            git(&["init", "--quiet"]);
            fs::create_dir(dir.path().join("scope")).unwrap();
            for path in ["scope/selected", "scope/unselected"] {
                fs::write(dir.path().join(path), "original\n").unwrap();
            }
            git(&["add", "."]);
            git(&[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--quiet",
                "-m",
                "initial",
            ]);
            fs::write(dir.path().join("scope/selected"), "changed\n").unwrap();
            if staged {
                git(&["add", "scope/selected"]);
                fs::write(dir.path().join("scope/selected"), "later unstaged edit\n").unwrap();
            }
            fs::write(dir.path().join("scope/unselected"), "unrelated edit\n").unwrap();
            let mut config = config::init_test_config().unwrap();
            config.general.confirm_discard = ConfirmDiscardOption::Never;
            let repo = Rc::new(git2::Repository::open(dir.path()).unwrap());
            let mut app =
                Application::new(repo, (80, 20), &Args::default(), Arc::new(config), false)
                    .unwrap();
            let mut term = TermBackend::Test {
                buffer: FrameBuffer::new(80, 20),
                events: vec![],
            };
            let target = ItemData::Directory {
                path: "scope".into(),
                staged,
                paths: Rc::new(vec!["scope/selected".into()]),
            };
            let action = Discard.get_action(&target).unwrap();
            // No input events: an unwanted confirmation would fail with NoMoreEvents.
            app.execute_action(action, &mut term, &ActionContext::default())
                .unwrap();
            app.update(&mut term, None).unwrap();
            assert_eq!(
                fs::read(dir.path().join("scope/selected")).unwrap(),
                b"original\n"
            );
            assert_eq!(
                fs::read(dir.path().join("scope/unselected")).unwrap(),
                b"unrelated edit\n"
            );
            assert!(git(&["diff", "--cached", "--name-only"]).is_empty());
            assert!(!app.test_view_model().prompt().state.focused);
        }
    }
}

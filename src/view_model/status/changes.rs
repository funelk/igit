//! Direct Status projection. No intermediate legacy groups or second merge pass.
use super::{
    BTreeMap, FileKey, HashSet, Item, ItemData, PathBuf, Rc, StatusViewModel, display_text,
    is_directory, items,
};
use crate::repository::status::{ChangePaths, FileScope};
use crate::view_model::document::{DocumentChange, SubtreePatch};
use crate::view_model::groups::StatusGroup;
impl StatusViewModel {
    fn file_items(&self, key: &FileKey, code: char, depth: usize) -> Vec<Item> {
        if key.is_untracked() {
            let id = items::hash(("untracked", &key.path));
            let mut nodes = vec![Item {
                id,
                depth,
                default_collapsed: true,
                data: ItemData::Untracked(key.path.clone()),
                ..Item::default()
            }];
            if is_directory(&key.path) {
                if !self.directories.get(&key.path).is_some_and(|v| v.is_ok()) {
                    nodes.push(Item {
                        id: items::hash((id, "placeholder")),
                        depth: depth + 1,
                        unselectable: true,
                        data: ItemData::Raw(
                            self.directories
                                .get(&key.path)
                                .and_then(|v| v.as_ref().err())
                                .cloned()
                                .unwrap_or_else(|| "Expand to enumerate untracked files...".into()),
                        ),
                        ..Item::default()
                    });
                }
            } else {
                match self.previews.get(&key.path) {
                    Some(Ok(preview)) if !preview.lines.is_empty() => {
                        nodes.extend((0..preview.lines.len()).map(|line_i| Item {
                            id: items::hash((
                                id,
                                "preview",
                                line_i,
                                &preview.file.text[preview.lines[line_i].clone()],
                            )),
                            depth: depth + 1,
                            data: ItemData::UntrackedLine {
                                preview: preview.clone(),
                                line_i,
                            },
                            ..Item::default()
                        }));
                    }
                    cached => nodes.push(Item {
                        id: items::hash((id, "preview-loading")),
                        depth: depth + 1,
                        unselectable: true,
                        data: ItemData::Raw(match cached {
                            Some(Ok(_)) => "(Empty file)".into(),
                            Some(Err(e)) => e.clone(),
                            None => "Loading file preview…".into(),
                        }),
                        ..Item::default()
                    }),
                }
            }
            return nodes;
        }
        let id = key.id();
        if let Some(Ok(diff)) = self.cache.get(key)
            && !diff.file_diffs.is_empty()
        {
            let mut nodes: Vec<_> =
                items::create_diff_items(diff, id, depth, true, None, true).collect();
            nodes[0].id = id;
            return nodes;
        }
        vec![
            Item {
                id,
                depth,
                default_collapsed: true,
                data: ItemData::LazyFile {
                    key: key.clone(),
                    code,
                },
                ..Item::default()
            },
            Item {
                id: items::hash((id, "placeholder")),
                depth: depth + 1,
                unselectable: true,
                data: ItemData::Raw(match self.cache.get(key) {
                    Some(Err(e)) => e.clone(),
                    Some(Ok(_)) => "No diff (file changed externally); Refresh to reconcile".into(),
                    None if self.stale => "Refreshing status...".into(),
                    None => "Loading diff...".into(),
                }),
                ..Item::default()
            },
        ]
    }

    pub(super) fn project_items(&self) -> Vec<Item> {
        let mut output = Vec::new();
        if let Some(error) = &self.error {
            output.push(Item {
                data: ItemData::Error(error.clone()),
                ..Item::default()
            });
        }
        if let Some(op) = self.extras.as_ref().and_then(|e| e.operation.as_ref()) {
            let label = match op {
                crate::repository::operations::RepositoryOperation::Rebase => "Rebase in progress",
                crate::repository::operations::RepositoryOperation::RebaseApply => {
                    "Rebase/apply in progress"
                }
                crate::repository::operations::RepositoryOperation::Merge => "Merge in progress",
                crate::repository::operations::RepositoryOperation::CherryPick => {
                    "Cherry-pick in progress"
                }
                crate::repository::operations::RepositoryOperation::Revert => "Revert in progress",
            };
            output.push(Item {
                id: items::hash("operation"),
                data: ItemData::Raw(label.into()),
                ..Item::default()
            });
        }
        let paths = Rc::new(ChangePaths {
            tracked: self
                .snapshot
                .entries
                .iter()
                .filter(|e| e.xy[1] != b'.')
                .map(|e| e.path.clone())
                .collect(),
            untracked: self.snapshot.untracked.clone(),
        });
        output.push(Item {
            id: StatusGroup::Changes.id(),
            data: if self.tracked_ready && self.untracked_ready {
                ItemData::AllChanges(paths.clone())
            } else {
                ItemData::GroupTitle {
                    name: "Changes",
                    count: None,
                }
            },
            ..Item::default()
        });
        let mut changes = BTreeMap::<PathBuf, (FileScope, char)>::new();
        for entry in self.snapshot.entries.iter().filter(|e| e.xy[1] != b'.') {
            changes.insert(
                entry.path.clone(),
                (FileScope::Unstaged, entry.xy[1] as char),
            );
        }
        for path in &self.snapshot.untracked {
            if let Some(Ok(children)) = self.directories.get(path) {
                for child in children {
                    changes.insert(child.clone(), (FileScope::Untracked, '?'));
                }
            } else {
                changes.insert(path.clone(), (FileScope::Untracked, '?'));
            }
        }
        self.append_files(&mut output, changes, false);
        output.push(items::blank_line());
        let staged: BTreeMap<_, _> = self
            .snapshot
            .entries
            .iter()
            .filter(|e| e.xy[0] != b'.')
            .map(|e| (e.path.clone(), (FileScope::Staged, e.xy[0] as char)))
            .collect();
        output.push(Item {
            id: StatusGroup::Staged.id(),
            data: if self.tracked_ready {
                ItemData::AllStaged(staged.len())
            } else {
                ItemData::GroupTitle {
                    name: "Staged changes",
                    count: None,
                }
            },
            ..Item::default()
        });
        self.append_files(&mut output, staged, true);
        output.push(items::blank_line());
        output.push(Item {
            id: StatusGroup::Stashes.id(),
            data: ItemData::GroupTitle {
                name: "Stashes",
                count: self.extras.as_ref().map(|e| e.stashes.len()),
            },
            ..Item::default()
        });
        if let Some(extras) = &self.extras {
            for (i, stash) in extras.stashes.iter().enumerate() {
                output.push(Item {
                    id: items::hash(&stash.reference),
                    depth: 1,
                    data: ItemData::Stash {
                        message: display_text(&stash.message),
                        stash_ref: stash.reference.clone(),
                        id: i,
                    },
                    ..Item::default()
                });
            }
        }
        output.push(items::blank_line());
        output.extend(self.graph.inline_items());
        output
    }

    fn append_files(
        &self,
        output: &mut Vec<Item>,
        files: BTreeMap<PathBuf, (FileScope, char)>,
        staged: bool,
    ) {
        let tree = self.tree_for(items::hash(if staged {
            "staged_changes"
        } else {
            "changes"
        }));
        let mut scopes = BTreeMap::<PathBuf, ChangePaths>::new();
        if tree {
            for (path, (scope, _)) in &files {
                for dir in path
                    .ancestors()
                    .skip(1)
                    .filter(|p| !p.as_os_str().is_empty())
                {
                    let captured = scopes.entry(dir.to_path_buf()).or_default();
                    if *scope == FileScope::Untracked {
                        captured.untracked.push(path.clone());
                    } else {
                        captured.tracked.push(path.clone());
                    }
                }
            }
        }
        let mut emitted = HashSet::new();
        for (path, (scope, code)) in files {
            let mut depth = 1;
            if tree {
                for dir in path
                    .ancestors()
                    .skip(1)
                    .filter(|p| !p.as_os_str().is_empty())
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    if emitted.insert(dir.to_path_buf()) {
                        let scope = Rc::new(scopes.remove(dir).unwrap_or_default());
                        let id = if staged {
                            items::hash(("directory", true, dir))
                        } else {
                            items::hash(("changes-directory", dir))
                        };
                        let data = if scope.untracked.is_empty() {
                            ItemData::Directory {
                                path: dir.into(),
                                staged,
                                paths: Rc::new(scope.tracked.clone()),
                            }
                        } else if scope.tracked.is_empty() {
                            ItemData::UntrackedDirectory {
                                path: dir.into(),
                                paths: Rc::new(scope.untracked.clone()),
                            }
                        } else {
                            ItemData::ChangesDirectory {
                                path: dir.into(),
                                paths: scope,
                            }
                        };
                        output.push(Item {
                            id,
                            depth,
                            data,
                            ..Item::default()
                        });
                    }
                    depth += 1;
                }
            }
            output.extend(self.file_items(&FileKey { path, scope }, code, depth));
        }
    }

    pub(crate) fn take_document_update(&mut self) -> DocumentChange {
        if std::mem::take(&mut self.structure_changed) {
            self.changed_files.clear();
            self.graph_changed = false;
            return DocumentChange::Replace(self.project_items());
        }
        let mut patches = Vec::new();
        for key in std::mem::take(&mut self.changed_files) {
            let id = if key.is_untracked() {
                items::hash(("untracked", &key.path))
            } else {
                key.id()
            };
            let code = self
                .snapshot
                .entries
                .iter()
                .find(|entry| entry.path == key.path)
                .map_or('?', |entry| entry.xy[usize::from(!key.is_staged())] as char);
            patches.push(SubtreePatch {
                root: id,
                items: self.file_items(&key, code, 1),
            });
        }
        if std::mem::take(&mut self.graph_changed) {
            patches.push(SubtreePatch {
                root: StatusGroup::Graph.id(),
                items: self.graph.inline_items(),
            });
        }
        if patches.is_empty() {
            DocumentChange::Unchanged
        } else {
            DocumentChange::Subtrees(patches)
        }
    }
}

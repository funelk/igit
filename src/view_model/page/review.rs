//! Review selection, scoped navigation and deferred preview requests.
use super::{ItemData, PageViewModel, Scroll};

#[derive(Clone, Copy)]
pub(super) enum SelectionChange {
    Block,
    Line,
    Hunk,
    File,
    Directory,
    Other,
}
impl std::fmt::Display for SelectionChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Block => "Block",
            Self::Line => "Line",
            Self::Hunk => "Hunk",
            Self::File => "File",
            Self::Directory => "Directory",
            Self::Other => "Selection",
        })
    }
}

#[derive(Clone)]
pub(super) enum PendingReview {
    Status {
        key: crate::repository::status::FileKey,
        previous: bool,
        desired: Option<usize>,
    },
    Detail {
        id: u64,
        previous: bool,
    },
}

impl PageViewModel {
    pub(crate) fn wrap_supported(&self) -> bool {
        self.content.status().is_some()
            || self.content.detail().is_some()
            || self
                .document
                .items
                .iter()
                .any(|item| matches!(item.data, ItemData::Delta { .. } | ItemData::Hunk { .. }))
    }

    pub(crate) fn toggle_wrap(&mut self) {
        self.wrap_lines = !self.wrap_lines;
        self.invalidate();
        self.viewport.scroll.offset = 0;
        self.clamp_scroll();
    }

    pub(crate) fn toggle_line_numbers(&mut self) {
        self.line_numbers = !self.line_numbers;
        self.invalidate();
        self.viewport.scroll.offset = 0;
        self.clamp_scroll();
    }

    pub(crate) fn review_target_pending(&self) -> bool {
        self.pending_review.is_some()
    }

    pub(crate) fn cancel_review_jump(&mut self) {
        self.pending_review = None;
    }

    pub(crate) fn review_block_target(&self) -> Option<ItemData> {
        match &self.get_selected_item().data {
            ItemData::ChangeBlock { .. } => Some(self.get_selected_item().data.clone()),
            ItemData::HunkLine {
                file_i,
                hunk_i,
                line_i,
                diff,
                ..
            } => self.document.items[..=self.navigation.cursor]
                .iter()
                .rev()
                .find_map(|item| match &item.data {
                    ItemData::ChangeBlock {
                        file_i: file,
                        block,
                        diff: source,
                    } if file == file_i
                        && block.hunk == *hunk_i
                        && block.lines.contains(line_i)
                        && std::rc::Rc::ptr_eq(source, diff) =>
                    {
                        Some(item.data.clone())
                    }
                    _ => None,
                }),
            _ => None,
        }
    }

    pub(crate) fn focus_review_block(&mut self) {
        let Some(ItemData::ChangeBlock {
            diff,
            file_i,
            block,
        }) = self.review_block_target()
        else {
            return;
        };
        if let Some(index) = self.document.items.iter().position(|item| matches!(&item.data, ItemData::ChangeBlock { diff: source, file_i: file, block: candidate } if *file == file_i && candidate.hunk == block.hunk && candidate.lines == block.lines && std::rc::Rc::ptr_eq(source, &diff))) { self.review_focus(index); }
    }

    pub(crate) fn block_badge(&self) -> Option<String> {
        if let ItemData::ChangeBlock { block, .. } = &self.get_selected_item().data {
            Some(format!("Block {}/{}", block.number, block.total))
        } else if self.navigation.gap
            && let Some(reason) = self.navigation.gap_reason
        {
            Some(format!("{reason} changed · [ / ]"))
        } else {
            None
        }
    }

    pub(crate) fn review_hunk_target(&self) -> Option<ItemData> {
        match &self.get_selected_item().data {
            ItemData::ChangeBlock {
                diff,
                file_i,
                block,
            } => Some(ItemData::Hunk {
                diff: diff.clone(),
                file_i: *file_i,
                hunk_i: block.hunk,
            }),
            ItemData::Hunk { .. } => Some(self.get_selected_item().data.clone()),
            ItemData::HunkLine {
                diff,
                file_i,
                hunk_i,
                line_i,
                ..
            } if diff.canonical_line(*file_i, *hunk_i, *line_i).is_some() => Some(ItemData::Hunk {
                diff: diff.clone(),
                file_i: *file_i,
                hunk_i: *hunk_i,
            }),
            _ => None,
        }
    }

    pub(super) fn review_focus(&mut self, index: usize) {
        self.navigation.cursor = index;
        self.navigation.gap = false;
        let mut depth = usize::MAX;
        for i in (0..=index).rev() {
            let item = &self.document.items[i];
            if item.depth < depth {
                self.folding.set_override(item.id, false);
                depth = item.depth;
            }
            if depth == 0 {
                break;
            }
        }
        self.invalidate();
        let mut anchor = index;
        if let ItemData::Hunk {
            diff,
            file_i,
            hunk_i,
        } = &self.document.items[index].data
            && let Some(canonical) = &diff.canonical
        {
            let prefix = canonical.file_diffs[*file_i].hunks[*hunk_i]
                .header
                .old_line_start
                .saturating_sub(
                    diff.file_diffs[*file_i].hunks[*hunk_i]
                        .header
                        .old_line_start,
                ) as usize;
            if prefix > 0 {
                anchor = (index + 1 + prefix).min(self.document.items.len() - 1);
            }
        }
        self.viewport.scroll = Scroll {
            item_anchor: anchor,
            offset: 0,
        };
        self.clamp_scroll();
    }

    pub(crate) fn review_jump(&mut self, previous: bool, files: bool) -> bool {
        self.pending_review = None;
        if !files && let ItemData::DetailFile { id, .. } = self.get_selected_item().data {
            self.review_focus(self.navigation.cursor);
            self.pending_review = Some(PendingReview::Detail { id, previous });
            return true;
        }
        let start = (0..=self.navigation.cursor)
            .rev()
            .find(|&i| self.document.items[i].depth == 0)
            .unwrap_or(0);
        let end = (self.navigation.cursor + 1..self.document.items.len())
            .find(|&i| self.document.items[i].depth == 0)
            .unwrap_or(self.document.items.len());
        let is_file = |data: &ItemData| {
            matches!(
                data,
                ItemData::Delta { .. } | ItemData::LazyFile { .. } | ItemData::DetailFile { .. }
            ) || matches!(data, ItemData::Untracked(p) if !crate::repository::status::is_directory_hint(p))
        };
        let base = if files {
            (start..=self.navigation.cursor)
                .rev()
                .find(|&i| is_file(&self.document.items[i].data))
                .unwrap_or(self.navigation.cursor)
        } else {
            (start..=self.navigation.cursor)
                .rev()
                .find(|&i| matches!(self.document.items[i].data, ItemData::ChangeBlock { .. }))
                .filter(|&i| {
                    (i..=self.navigation.cursor)
                        .all(|j| self.document.items[j].depth >= self.document.items[i].depth)
                })
                .unwrap_or(self.navigation.cursor)
        };
        let candidates: Vec<_> = if previous {
            (start..base).rev().collect()
        } else {
            (base + 1..end).collect()
        };
        for i in candidates {
            let data = &self.document.items[i].data;
            if files && is_file(data) {
                self.review_focus(i);
                return true;
            }
            if !files {
                if let ItemData::ChangeBlock { diff, block, .. } = data {
                    let request = self
                        .content
                        .status()
                        .filter(|bg| !bg.cache_is_current(diff))
                        .and_then(|bg| bg.key_for_diff(diff))
                        .map(|key| (key, block.number - 1));
                    if let Some((key, hunk)) = request {
                        let file = self
                            .document
                            .items
                            .iter()
                            .position(|item| item.id == key.id())
                            .unwrap_or(i);
                        self.review_focus(file);
                        self.pending_review = Some(PendingReview::Status {
                            key,
                            previous,
                            desired: Some(hunk),
                        });
                    } else {
                        self.review_focus(i);
                    }
                    return true;
                }
                if let ItemData::DetailFile { id, .. } = data {
                    let id = *id;
                    self.review_focus(i);
                    self.pending_review = Some(PendingReview::Detail { id, previous });
                    return true;
                }
                if let ItemData::LazyFile { key, .. } = data {
                    let key = key.clone();
                    self.review_focus(i);
                    self.pending_review = Some(PendingReview::Status {
                        key,
                        previous,
                        desired: None,
                    });
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn resolve_review_jump(&mut self) {
        let Some(request) = self.pending_review.clone() else {
            return;
        };
        let (key, id, previous, desired) = match request {
            PendingReview::Status {
                key,
                previous,
                desired,
            } => {
                let id = key.id();
                (Some(key), id, previous, desired)
            }
            PendingReview::Detail { id, previous } => (None, id, previous, None),
        };
        let Some(file) = self.document.items.iter().position(|item| item.id == id) else {
            self.pending_review = None;
            return;
        };
        if self.content.status().is_some_and(|bg| {
            key.as_ref()
                .is_some_and(|key| bg.action_diff(key).is_none())
        }) {
            return;
        }
        if self
            .content
            .detail()
            .is_some_and(|detail| detail.failed(id))
        {
            self.pending_review = None;
            return;
        }
        if matches!(
            self.document.items[file].data,
            ItemData::LazyFile { .. } | ItemData::DetailFile { .. }
        ) {
            if self.content.status().is_some_and(|bg| {
                key.as_ref()
                    .is_some_and(|key| bg.action_diff(key).is_some())
            }) {
                self.pending_review = None;
            }
            return;
        }
        let end = (file + 1..self.document.items.len())
            .find(|&i| self.document.items[i].depth <= self.document.items[file].depth)
            .unwrap_or(self.document.items.len());
        let hunks: Vec<_> = (file + 1..end)
            .filter(|&i| matches!(self.document.items[i].data, ItemData::ChangeBlock { .. }))
            .collect();
        self.pending_review = None;
        let index = desired
            .and_then(|index| hunks.get(index.min(hunks.len().saturating_sub(1))))
            .or_else(|| {
                if previous {
                    hunks.last()
                } else {
                    hunks.first()
                }
            });
        if let Some(index) = index {
            self.review_focus(*index);
        }
    }
}
